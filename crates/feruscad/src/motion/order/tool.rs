//! The space a tool needs while the other parts of a step stay put

use std::sync::Arc;

use feruscad_kernel::{self as kernel, MotionError, Seat, Seated, ToolHandle, ToolPath};
use feruscad_units::{Angle, Length};

use super::{InsertStep, bad};
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::hardware::FastenerInstall;
use crate::item::PartItem;
use crate::motion::rule::is_equal;
use crate::part::Part;
use crate::place::{Axis, Direction};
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
    pub(super) fn check_screw(&self, screw: &Seated<'_>, there: &[Seated<'_>]) -> Result<()> {
        if !is_equal(self.install.solid()?.kernel(), &screw.solid) {
            return Err(bad(
                FaultCode::WrongSolid,
                screw.name,
                "the screw differs from the specified installation",
            ));
        }
        self.check_stack(there)
    }

    pub(super) fn check_stack(&self, there: &[Seated<'_>]) -> Result<()> {
        if let Some(name) = self
            .install
            .stack()
            .iter()
            .find(|name| !there.iter().any(|p| p.name == name.as_str()))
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
    pub(super) fn threaded_seat(&self, screw: &Seated<'_>, other: &Seated<'_>) -> Result<Seat> {
        if self.install.thread_owner()?.as_str() != other.name {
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
            (Some(head), Some(thread)) => Ok(Seat::Threaded {
                head: Arc::new(head),
                thread: Arc::new(thread),
            }),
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

    fn path(&self) -> Result<ToolPath> {
        let Self { install, handle } = self;
        let place = install.place()?.0;
        Ok(ToolPath {
            room: install.tool_room()?.0,
            axis: axis(install)?.into(),
            handle: handle.as_ref().map(|handle| ToolHandle {
                shape: Arc::clone(&handle.shape.0),
                place,
                turn: handle.turn.in_degrees(),
            }),
        })
    }

    pub(super) fn obstruction(
        &self,
        screw: &Seated<'_>,
        there: &[Seated<'_>],
        phase: &str,
    ) -> Option<Answer> {
        let (place, verdict, why) = match self.path().map(|path| path.check(screw, there)) {
            Ok(Ok(())) => return None,
            Ok(Err(blocked)) => match &blocked.error {
                MotionError::Collision(hit) => (
                    Some(hit.place.into()),
                    Verdict::Fails(Basis::Bounded),
                    blocked.to_string(),
                ),
                _ => (None, Verdict::NotClear, blocked.to_string()),
            },
            Err(fault) => (None, Verdict::NotClear, fault.to_string()),
        };
        let text = format!("{phase}, {}: {why}", screw.name);
        Some(Answer {
            place,
            ..Answer::new(Subject::AssemblyOrder, verdict, text)
        })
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
