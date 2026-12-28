//! The space a tool needs while the other parts of a step stay put

use std::sync::Arc;

use feruscad_kernel::{self as kernel, Motion as Sweep, MotionError, PartMove};
use feruscad_units::{Angle, Length};

use super::{InsertStep, Placed, bad, outside};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::hardware::FastenerInstall;
use crate::item::PartItem;
use crate::motion::rule::is_equal;
use crate::part::Part;
use crate::place::{Axis, Direction, Move};
use crate::report::{Answer, Basis, Subject, Verdict};
use crate::require::PartFit;
use crate::solid::Solid;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tool {
    install: FastenerInstall,
    handle: Option<Handle>,
}

#[derive(Clone, Debug)]
struct Handle {
    shape: Solid,
    turn: Angle,
}

impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        self.turn == other.turn && is_equal(self.shape.kernel(), other.shape.kernel())
    }
}

impl InsertStep {
    /// A driven screw and the fit for its thread in the last part of the stack
    ///
    /// Use for the standard thread hole made by [crate::Fastener::hole] with a grip.
    /// Pass the fit to [crate::Design::new] so the assembly sweep and the static overlap
    /// check both account for the thread crests. Check engagement with the installation
    /// requirement as well
    pub fn threaded(
        part: &Part,
        install: FastenerInstall,
        distance: Length,
    ) -> Result<(Self, PartFit)> {
        let tapped = PartItem::whole(install.thread_owner()?.clone());
        let size = install.fastener().size();
        let overlap = (size.diameter() - size.thread_hole()) * 0.5;
        let fit = PartFit::press_by(tapped, part, overlap)?;
        Ok((Self::driven(part, install, distance)?, fit))
    }

    /// Inserts the modeled screw along its axis and checks access from outside to its seated head
    ///
    /// Use an installation without exclusions. The order supplies the obstacles, and the
    /// fastener supplies the tool envelope. The screw must match the placed installation.
    /// For a modeled screw in a standard thread hole, use [Self::threaded]
    pub fn driven(part: &Part, install: FastenerInstall, distance: Length) -> Result<Self> {
        let axis = axis(&install)?;
        let mut step = Self::new(part, -axis.direction, distance)?;
        step.tool = Some(Box::new(Tool {
            install,
            handle: None,
        }));
        Ok(step)
    }

    /// Adds a handle to a driven step, in screw coordinates with +Z out of the head
    ///
    /// Checks its straight approach, signed turn about the screw and straight withdrawal.
    /// Removal reverses that path
    pub fn with_handle(mut self, shape: &Solid, turn: Angle) -> Result<Self> {
        let name = &self.part_name;
        let Some(tool) = &mut self.tool else {
            return Err(bad(
                FaultCode::BadOptions,
                name,
                "a handle needs a driven step",
            ));
        };
        if tool.handle.is_some() {
            return Err(bad(
                FaultCode::BadOptions,
                name,
                "the tool already has a handle",
            ));
        }
        let angle = turn.in_degrees().abs();
        if !(angle > 0.0 && angle <= 360.0) {
            return Err(bad(
                FaultCode::OutOfRange,
                name,
                "the handle must turn by more than zero and at most one revolution",
            ));
        }
        tool.handle = Some(Handle {
            shape: shape.clone(),
            turn,
        });
        Ok(self)
    }
}

fn axis(install: &FastenerInstall) -> Result<Axis> {
    let frame = kernel::Placement::new(install.place()?.0)
        .map_err(|e| Fault::new(FaultCode::BadMove, "tool", e.to_string()))?;
    Ok(Axis {
        through: frame.map().origin.into(),
        direction: Direction(frame.direction(kernel::Direction::Z)),
    })
}

impl Tool {
    pub(super) fn scope(&self) -> String {
        match &self.handle {
            None => "Tool approach clear".into(),
            Some(h) => format!("Tool approach, {} swing and withdrawal clear", h.turn),
        }
    }

    pub(super) fn obstruction(
        &self,
        screw: &Placed<'_>,
        there: &[Placed<'_>],
        phase: &str,
    ) -> Option<Answer> {
        let mut answer = match self.check(screw, there) {
            Ok(()) => return None,
            Err(answer) => *answer,
        };
        answer.text = format!("{phase}, {}: {}", screw.name, answer.text);
        Some(answer)
    }

    fn check(
        &self,
        screw: &Placed<'_>,
        there: &[Placed<'_>],
    ) -> std::result::Result<(), Box<Answer>> {
        let unclear = |reason: String| {
            Box::new(Answer::new(
                Subject::AssemblyOrder,
                Verdict::NotClear,
                reason,
            ))
        };
        let missed = |e: Fault| unclear(e.to_string());
        let install = &self.install;
        if !is_equal(install.solid().map_err(missed)?.kernel(), &screw.solid) {
            return Err(unclear(
                "the screw differs from the specified installation".into(),
            ));
        }
        if let Some(name) = install
            .names()
            .find(|name| !there.iter().any(|p| p.name == *name))
        {
            return Err(unclear(format!(
                "{name} is absent. Fit the stack first and leave out manual exclusions"
            )));
        }
        let axis = axis(install).map_err(missed)?;
        let sweep =
            |phase: &str, shape: &Solid, obstacles: &[Placed<'_>], step: PartMove, end: f64| {
                // installed parts may be pressed together, so only compare the tool with each one
                obstacles
                    .iter()
                    .try_for_each(|p| {
                        Sweep::new(0.0, end)?
                            .with_part("tool envelope", Arc::clone(&shape.0), &[step])?
                            .with_part(p.name.as_str(), Arc::clone(&p.solid), &[])?
                            .check_gap(0.0)
                    })
                    .map_err(|e| match e {
                        MotionError::Collision(hit) => Box::new(Answer {
                            place: Some(hit.place.into()),
                            ..Answer::new(
                                Subject::AssemblyOrder,
                                Verdict::Fails(Basis::Bounded),
                                format!("{} blocks the {phase}", hit.second),
                            )
                        }),
                        other => unclear(format!("cannot establish {phase}: {other}")),
                    })
            };
        let slide = |phase, shape: &Solid, obstacles: &[Placed<'_>]| {
            let distance = outside(shape.kernel(), obstacles, axis.direction).max(0.0) + 1.0;
            let step = PartMove::Slide {
                along: axis.direction.0,
                ratio: 1.0,
            };
            sweep(phase, shape, obstacles, step, distance)
        };
        // the socket envelope includes the head by construction
        slide(
            "tool approach",
            &install.tool_room().map_err(missed)?,
            there,
        )?;
        if let Some(handle) = &self.handle {
            let mut obstacles = there.to_vec();
            obstacles.push(screw.clone());
            let start = handle
                .shape
                .moved(install.place().map_err(missed)?)
                .map_err(missed)?;
            slide("handle approach", &start, &obstacles)?;
            let turn = PartMove::Turn {
                around: axis.into(),
                ratio: 1.0,
            };
            sweep(
                "handle swing",
                &start,
                &obstacles,
                turn,
                handle.turn.in_degrees(),
            )?;
            let end = start.moved(Move::turn(handle.turn, axis)).map_err(missed)?;
            slide("handle withdrawal", &end, &obstacles)?;
        }
        Ok(())
    }
}

impl Digested for Tool {
    fn digest_into(&self, d: &mut Digester) {
        let Self { install, handle } = self;
        d.all(&[install, handle]);
    }
}

impl Digested for Handle {
    fn digest_into(&self, d: &mut Digester) {
        let Self { shape, turn } = self;
        d.all(&[shape, turn]);
    }
}
