//! Writes the ready-made shapes of machine parts

use eyre::{OptionExt, Result, bail};
use feruscad_files::parametric::{Formula, Key, PlannedDirection, PlannedMechanical, PlannedPlane};
use feruscad_kernel::{Direction, Placement, Plane, v3};

use super::Translation;
use super::gear;
use super::grow::Grown;
use super::place::{Frame, Laid};
use super::spring::Spring;
use super::thread::Thread;
use super::turned::laying;

/// How close the direction of a plane is to the upright when the source counts the plane as level
const LEVEL: f64 = 1e-4;

/// Fails for a shape that no steps of the file can make
pub(super) fn supported(own: &PlannedMechanical) -> Result<()> {
    match own {
        PlannedMechanical::Gear(own) => gear::supported(own),
        PlannedMechanical::ThreadedRod { .. } | PlannedMechanical::ThreadCutter { .. } => Ok(()),
        PlannedMechanical::Spring { .. } => {
            bail!(
                "a spring is only supported as a part of its own, not in a combination with others"
            )
        }
    }
}

/// The x of a plane that states none, as the source has it
fn rightward(normal: Direction) -> Result<Direction> {
    let right = Direction::Z.vector().cross(normal.vector());
    Ok(if right.len() < LEVEL {
        Direction::X
    } else {
        Direction::new(right)?
    })
}

impl Translation<'_> {
    /// A machine part as a body, in a frame
    pub(super) fn mechanical(
        &mut self,
        name: &Key,
        own: &PlannedMechanical,
        beside: Frame,
    ) -> Result<Grown> {
        if let Some(spring) = Spring::of(own) {
            return self.sprung(name, &spring, beside);
        }
        supported(own)?;
        if let PlannedMechanical::Gear(own) = own {
            return self.geared(name, own, beside);
        }
        let thread = Thread::of(own).ok_or_eyre("the shape is unsupported")?;
        self.threaded(name, &thread, beside)
    }

    /// Lays a plane of a machine part on the ground, and gives the frame that puts it back. Tries the
    /// place of the source first
    pub(super) fn placed_on(
        &mut self,
        on: &PlannedPlane,
        beside: Frame,
        is_fit: impl Fn(&Laid) -> bool,
    ) -> Result<Option<(Laid, Frame)>> {
        let plane = self.datum(on)?;
        let origin = self.origin(on, plane.normal())?;
        for turn in [beside.turn, Placement::STILL, laying(plane)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            let at = frame.place(&origin)?;
            let laid = Laid::new(plane, &frame, at, &self.recipe)?;
            if let Some(laid) = laid.filter(&is_fit) {
                return Ok(Some((laid, frame)));
            }
        }
        Ok(None)
    }

    /// A plane of the source now
    fn datum(&self, on: &PlannedPlane) -> Result<Plane> {
        let place = |[x, y, z]: &[Formula; 3]| {
            Ok::<_, eyre::Report>(v3(self.value(x)?, self.value(y)?, self.value(z)?))
        };
        let direction = |own: &PlannedDirection| -> Result<Direction> {
            Ok(match own {
                PlannedDirection::Cardinal(axis) => axis.direction(),
                PlannedDirection::Vector(way) => Direction::new(place(way)?)?,
            })
        };
        Ok(match on {
            PlannedPlane::Canonical { plane, offset } => {
                let far = match offset {
                    Some(own) => self.value(own)?,
                    None => 0.0,
                };
                Plane::named(*plane, far)?
            }
            PlannedPlane::Facing(own) => {
                let (at, normal) = (place(&own.origin)?, direction(&own.normal)?);
                let x = match &own.x {
                    Some(x) => direction(x)?,
                    None => rightward(normal)?,
                };
                Plane::new(at, x, normal)?
            }
            PlannedPlane::Axial { origin, normal } => {
                let (at, normal) = (place(origin)?, direction(normal)?);
                if normal.vector().z == 1.0 {
                    Plane::new(at, Direction::X, normal)?
                } else {
                    Plane::facing(at, normal)?
                }
            }
        })
    }
}
