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
    /// The installation checked by a driven step.
    pub fn installation(&self) -> Option<&FastenerInstall> {
        self.tool.as_ref().map(|t| &t.install)
    }

    /// The additional handle sweep, if requested.
    pub fn handle(&self) -> Option<(&Solid, Angle)> {
        self.tool
            .as_ref()?
            .handle
            .as_ref()
            .map(|h| (&h.shape, h.turn))
    }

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
        install.check_no_exclusions()?;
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
    pub(super) fn check_screw(&self, screw: &Placed<'_>, there: &[Placed<'_>]) -> Result<()> {
        if !is_equal(self.install.solid()?.kernel(), &screw.solid) {
            return Err(bad(
                FaultCode::WrongSolid,
                screw.name,
                "the screw differs from the specified installation",
            ));
        }
        self.check_stack(there)
    }

    pub(super) fn check_stack(&self, there: &[Placed<'_>]) -> Result<()> {
        if let Some(name) = self
            .install
            .stack()
            .iter()
            .find(|name| !there.iter().any(|p| p.name == *name))
        {
            return Err(bad(
                FaultCode::UnknownPart,
                name,
                "the stack part is absent. Fit the stack first and leave out manual exclusions",
            ));
        }
        Ok(())
    }

    /// Keep the head and any plain shank outside the thread allowance, even for an inclined screw
    pub(super) fn split_thread(
        &self,
        screw: &Placed<'_>,
        other: &Placed<'_>,
    ) -> Result<[kernel::Solid; 2]> {
        if self.install.thread_owner()? != other.name {
            return Err(bad(
                FaultCode::BadOptions,
                other.name,
                "only the thread owner can engage the screw",
            ));
        }
        let fastener = self.install.fastener();
        let axis = axis(&self.install)?;
        let end = axis.through + axis.direction * (fastener.thread_length() - fastener.length());
        let halves = kernel::Plane::facing(end.into(), axis.direction.0)
            .and_then(|plane| screw.solid.halved(plane))
            .map_err(|e| Fault::of_shape("separate the screw thread", e))?;
        match (halves.front, halves.back) {
            (Some(head), Some(thread)) => Ok([head, thread]),
            _ => Err(bad(
                FaultCode::Unclear,
                screw.name,
                "cannot separate the head from the thread",
            )),
        }
    }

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
        let axis = axis(install).map_err(missed)?;
        let sweep =
            |phase: &str, shape: &Solid, obstacles: &[Placed<'_>], step: PartMove, end: f64| {
                sweep_tool(shape, obstacles, step, end).map_err(|e| match e {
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

/// Installed parts may touch each other. Compare only tool pairs and keep the first definite hit
fn sweep_tool(
    shape: &Solid,
    obstacles: &[Placed<'_>],
    step: PartMove,
    end: f64,
) -> std::result::Result<(), MotionError> {
    let mut first: Option<kernel::Approach> = None;
    let mut unresolved = None;
    for part in obstacles {
        let result = Sweep::new(0.0, end)
            .and_then(|s| s.with_part("tool envelope", Arc::clone(&shape.0), &[step]))
            .and_then(|s| s.with_part(part.name.as_str(), Arc::clone(&part.solid), &[]))
            .and_then(|s| s.check_gap(0.0));
        match result {
            Ok(()) => {}
            Err(MotionError::Collision(hit)) => {
                // signed turns can run backwards. Several obstacles may already be inside
                // the seated driver's long envelope, so break ties by distance along its axis
                let earlier = |previous: &kernel::Approach| {
                    hit.value.abs() < previous.value.abs()
                        || (hit.value == previous.value
                            && matches!(step, PartMove::Slide { along, .. }
                            if (hit.place - previous.place).dot(along.vector()) < 0.0))
                };
                if first.as_ref().is_none_or(earlier) {
                    first = Some(hit);
                }
            }
            Err(e) => unresolved = Some(e),
        }
    }
    match first {
        Some(hit) => Err(MotionError::Collision(hit)),
        None => unresolved.map_or(Ok(()), Err),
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
