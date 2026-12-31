//! Straight ways of parts into their places and out of them, past others that stay

use std::fmt;
use std::sync::Arc;

use super::{Approach, Motion, MotionError, PartMove};
use crate::affine::Affine;
use crate::error::{ShapeError, ShapeErrorKind};
use crate::plane::{Axis, Direction, Plane};
use crate::solid::Solid;
use crate::tolerance::REACH;

/// How deep a part may go into one that it slides along, in mm. The facets of round faces that touch
/// reach into each other by about half as much
const DEEP: f64 = 0.02;

/// How much deeper than in its place a pressed part may be on the way there, as a share. A ball in
/// what two parts share is found to within a tenth
const PRESSED: f64 = 1.25;

/// A stop that shows this soon after the first contact began there, in mm. After a longer way the
/// part slid along the other one first
const HEAD_ON: f64 = 0.1;

/// A part in its place among others
#[derive(Clone, Debug)]
pub struct Seated<'a> {
    /// Its name
    pub name: &'a str,
    /// Its shape in its place
    pub solid: Arc<Solid>,
}

/// How a part sits in another one once both are in their places
#[derive(Clone, Copy, Debug)]
pub enum Seat {
    /// They touch at most
    Loose,
    /// All of it may be as deep in the other one as it is in the end
    Pressed,
    /// Only its thread may
    Threaded {
        /// Where the thread ends. What lies ahead of this plane touches at most
        end: Plane,
    },
}

/// A stretch of a straight way through the place of a part, which it reaches at 0
#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    along: Direction,
    from: f64,
    to: f64,
}

impl Stroke {
    /// The way that a part goes, and where on it the part starts and ends, in mm from its place
    ///
    /// The end is ahead of the start. A part that comes back goes the other way
    pub fn new(along: Direction, [from, to]: [f64; 2]) -> Result<Self, MotionError> {
        let is_ahead = from < to;
        if !is_ahead {
            return Err(MotionError::BadRange);
        }
        Ok(Self { along, from, to })
    }
}

/// A tool that goes straight onto a seated screw, and turns there if it has a handle
#[derive(Clone, Debug)]
pub struct ToolPath {
    /// The room for the tool over the head, in its place
    pub room: Arc<Solid>,
    /// The line of the screw, out of its head
    pub axis: Axis,
    /// The handle, which the tool may not have
    pub handle: Option<ToolHandle>,
}

/// What turns with a tool
#[derive(Clone, Debug)]
pub struct ToolHandle {
    /// Its shape in the coordinates of the screw
    pub shape: Arc<Solid>,
    /// The place of the screw
    pub place: Affine,
    /// How far it turns around the screw, in degrees
    pub turn: f64,
}

/// A part of the way of a tool
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolPhase {
    /// The tool goes onto the head
    Tool,
    /// The handle comes from outside
    Handle,
    /// The handle turns
    Swing,
    /// The handle goes back out from where it turned to
    Withdrawal,
}

/// Why a tool does not reach a screw
#[derive(Clone, Debug, PartialEq)]
pub struct ToolBlocked {
    /// When it happens
    pub phase: ToolPhase,
    /// [`MotionError::Collision`] with the part in the way, or why nobody knows
    pub error: MotionError,
}

impl fmt::Display for ToolPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Tool => "tool approach",
            Self::Handle => "handle approach",
            Self::Swing => "handle swing",
            Self::Withdrawal => "handle withdrawal",
        })
    }
}

impl fmt::Display for ToolBlocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { phase, error } = self;
        match error {
            MotionError::Collision(hit) => write!(f, "{} blocks the {phase}", hit.second),
            error => write!(f, "cannot establish {phase}: {error}"),
        }
    }
}

impl std::error::Error for ToolBlocked {}

impl Seat {
    /// The pieces of the moving part, each with how deep it may go into the other one on the way
    fn pieces(
        self,
        moving: &Arc<Solid>,
        other: &Solid,
    ) -> Result<Vec<(Arc<Solid>, f64)>, ShapeError> {
        let pressed = |solid: Arc<Solid>| {
            let deep = depth_in_place(&solid, other);
            (solid, deep)
        };
        Ok(match self {
            Self::Loose => vec![(Arc::clone(moving), DEEP)],
            Self::Pressed => vec![pressed(Arc::clone(moving))],
            Self::Threaded { end } => {
                let halves = moving.halved(end)?;
                let half = |own: Option<Solid>| own.map(Arc::new).ok_or(ShapeErrorKind::Nothing);
                vec![(half(halves.front)?, DEEP), pressed(half(halves.back)?)]
            }
        })
    }
}

impl Seated<'_> {
    /// The first part that this one runs into on its way, or a proof for the whole way that it is
    /// none of them
    ///
    /// `seat` tells how this one sits in each of the others, which stay where they are
    pub fn first_in_way<E: From<MotionError>>(
        &self,
        there: &[Seated<'_>],
        way: Stroke,
        seat: impl Fn(&Seated<'_>) -> Result<Seat, E>,
    ) -> Result<Option<Approach>, E> {
        let slide = PartMove::Slide {
            along: way.along,
            ratio: 1.0,
        };
        let mut first: Option<Approach> = None;
        let mut unproven: Option<(f64, MotionError)> = None;
        for other in there {
            let pieces = seat(other)?.pieces(&self.solid, &other.solid);
            for (solid, deep) in pieces.map_err(MotionError::from)? {
                // a later pair only matters where it is in the way sooner. That can show up to `HEAD_ON` after the first
                // contact of the pair before it, as a sink counts from the contact that began it
                let known = first.as_ref().map(|hit| hit.value);
                if known.is_some_and(|at| at <= way.from) {
                    break;
                }
                let until = known.map_or(way.to, |at| way.to.min(at + HEAD_ON));
                let sweep = Motion::new(way.from, until)?
                    .with_part(self.name, solid, &[slide])?
                    .with_part(other.name, Arc::clone(&other.solid), &[])?;
                let sink = match sweep.sinks(self.name, other.name, deep) {
                    // another part may still be in the way before the proof runs out
                    Err(error @ MotionError::Unproven { value, .. }) => {
                        if unproven.as_ref().is_none_or(|(at, _)| value < *at) {
                            unproven = Some((value, error));
                        }
                        continue;
                    }
                    sink => sink?,
                };
                let Some(sink) = sink else { continue };
                // the sink shows a little after the contact that begins it
                let contact = sweep
                    .collisions()
                    .ok()
                    .and_then(|all| all.into_iter().next());
                let hit = contact
                    .filter(|c| (0.0..=HEAD_ON).contains(&(sink.value - c.value)))
                    .unwrap_or(sink);
                if known.is_none_or(|at| hit.value < at) {
                    first = Some(hit);
                }
            }
        }
        match unproven {
            Some((value, error)) if first.as_ref().is_none_or(|hit| value < hit.value) => {
                Err(error.into())
            }
            _ => Ok(first),
        }
    }
}

impl ToolPath {
    /// Whether the tool gets onto the screw while the parts around it stay where they are
    ///
    /// The screw itself is only in the way of the handle, as the room for the tool goes around its
    /// head
    pub fn check(&self, screw: &Seated<'_>, there: &[Seated<'_>]) -> Result<(), ToolBlocked> {
        let in_phase = |phase| move |error: MotionError| ToolBlocked { phase, error };
        let back = self.axis.direction;
        let slide = |phase, shape: &Arc<Solid>, there: &[Seated<'_>]| {
            let step = PartMove::Slide {
                along: back,
                ratio: 1.0,
            };
            let end = way_out(shape, there, back).max(0.0) + 1.0;
            sweep_tool(shape, there, step, end).map_err(in_phase(phase))
        };
        slide(ToolPhase::Tool, &self.room, there)?;
        let Some(ToolHandle { shape, place, turn }) = &self.handle else {
            return Ok(());
        };
        let there = &[there, std::slice::from_ref(screw)].concat();
        let moved = |phase, solid: &Solid, by| match solid.moved(by) {
            Ok(solid) => Ok(Arc::new(solid)),
            Err(e) => Err(in_phase(phase)(e.into())),
        };
        let start = moved(ToolPhase::Handle, shape, *place)?;
        slide(ToolPhase::Handle, &start, there)?;
        let swing = PartMove::Turn {
            around: self.axis,
            ratio: 1.0,
        };
        sweep_tool(&start, there, swing, *turn).map_err(in_phase(ToolPhase::Swing))?;
        let end = moved(
            ToolPhase::Withdrawal,
            &start,
            Affine::turn(*turn, self.axis),
        )?;
        slide(ToolPhase::Withdrawal, &end, there)
    }
}

/// How far a solid has to go `back` until it is past all of the others, in mm. It is below 0 when it
/// is past them already
pub fn way_out(solid: &Solid, there: &[Seated<'_>], back: Direction) -> f64 {
    let along = |p: &crate::vector::V3| p.dot(back.vector());
    let low = solid.points().iter().map(along);
    let high = there.iter().flat_map(|other| other.solid.points());
    high.map(along).fold(f64::NEG_INFINITY, f64::max) - low.fold(f64::INFINITY, f64::min)
}

/// Installed parts may touch each other. Compares only the tool with each of them, and keeps the
/// first certain hit
fn sweep_tool(
    tool: &Arc<Solid>,
    there: &[Seated<'_>],
    step: PartMove,
    end: f64,
) -> Result<(), MotionError> {
    let mut first: Option<Approach> = None;
    let mut unresolved = None;
    for part in there {
        let result = Motion::new(0.0, end)
            .and_then(|sweep| sweep.with_part("tool envelope", Arc::clone(tool), &[step]))
            .and_then(|sweep| sweep.with_part(part.name, Arc::clone(&part.solid), &[]))
            .and_then(|sweep| sweep.check_gap(0.0));
        match result {
            Ok(()) => {}
            Err(MotionError::Collision(hit)) => {
                // signed turns can run backwards. Several obstacles may already be inside
                // the seated driver's long envelope, so break ties by distance along its axis
                let earlier = |previous: &Approach| {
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

/// How deep two pressed parts may be in each other on the way, by how deep they are in the end
fn depth_in_place(one: &Solid, other: &Solid) -> f64 {
    let shared = one.intersect(other).ok();
    let ball = shared.and_then(|s| s.widest_ball_within(f64::INFINITY));
    ball.map_or(DEEP, |b| (2.0 * b.radius * PRESSED).clamp(DEEP, REACH))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxPosition, block, v3};

    #[test]
    fn parts_pressed_at_the_size_of_the_world_go_no_deeper_than_the_engine_takes() {
        let cube = |side: f64| {
            let middle = BoxPosition::Center(v3(0.0, 0.0, 0.0));
            block(v3(side, side, side), middle).unwrap()
        };
        let deep = |side| depth_in_place(&cube(side), &cube(side));
        assert!((deep(10.0) - 10.0 * PRESSED).abs() < 1.5);
        assert_eq!(deep(1.8 * REACH), REACH);
    }
}
