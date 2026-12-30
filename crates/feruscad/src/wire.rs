//! Curves in space, as outlines and as paths

use std::sync::Arc;

use feruscad_files::parametric::freeform_topo::Wiring;
use feruscad_kernel::{self as kernel, Hand, ShapeError, Tolerance, TurnOptions, V3};
use feruscad_units::Length;

use crate::fault::{Fault, InStep, Result};
use crate::parametric::freeform_topo::{self as free, Recorded};
use crate::parametric::{DimPoint3, ScopeTag};
use crate::place::{Axis, Direction, Move};
use crate::point::Point3;

#[derive(Clone, Debug)]
pub(crate) enum WireRecipe {
    Literal,
    Lines(Vec<DimPoint3>),
    Arc(Box<[DimPoint3; 3]>),
    /// Curves that only a free-form step can hold
    Curves(Arc<Wiring<Recorded>>),
    Unsupported,
}

impl WireRecipe {
    pub(crate) fn tag(&self) -> ScopeTag {
        let points: &[_] = match self {
            Self::Lines(points) => points,
            Self::Arc(points) => &points[..],
            Self::Curves(own) => return free::curves_tag(own),
            _ => &[],
        };
        ScopeTag::all(points.iter().map(DimPoint3::tag))
    }

    fn can_evaluate(&self) -> bool {
        !matches!(self, Self::Unsupported) && self.tag() == ScopeTag::Literal
    }
}

/// A chain of lines and curves in space, open or closed, such as the outline of a sail or a rib
/// that a surface follows, or the path of a sweep
///
/// [`Path::on`](crate::Path::on) and [`Loop::on`](crate::Loop::on) lay a drawing on a plane
#[derive(Clone, Debug)]
pub struct Wire(pub(crate) kernel::Wire, pub(crate) WireRecipe);

impl PartialEq for Wire {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Wire {
    pub(crate) fn of_kernel(wire: kernel::Wire) -> Self {
        Self(wire, WireRecipe::Literal)
    }

    fn made(made: std::result::Result<kernel::Wire, ShapeError>, step: &str) -> Result<Self> {
        made.step(step).map(Self::of_kernel)
    }

    fn recorded(self, recipe: WireRecipe) -> Self {
        Self(self.0, recipe)
    }

    /// Straight lines from point to point. Repeat the first point at the end to close it
    pub fn lines(points: &[Point3]) -> Result<Self> {
        Self::made(kernel::Wire::lines(&in_mm(points)), "lines")
    }

    /// Straight lines through points with formula-driven coordinates.
    pub fn lines_dim(points: &[DimPoint3]) -> Result<Self> {
        let recipe = WireRecipe::Lines(points.to_vec());
        recipe.tag().unmixed().step("lines")?;
        let points = points.iter().map(|p| p.value().into()).collect::<Vec<_>>();
        Ok(Self(kernel::Wire::lines(&points).step("lines")?, recipe))
    }

    /// An arc of a circle through a point on its way to another
    pub fn arc(
        from: impl Into<Point3>,
        through: impl Into<Point3>,
        to: impl Into<Point3>,
    ) -> Result<Self> {
        Self::arc_dim(from.into(), through.into(), to.into())
    }

    /// A circular arc with three formula-driven points.
    pub fn arc_dim(
        from: impl Into<DimPoint3>,
        through: impl Into<DimPoint3>,
        to: impl Into<DimPoint3>,
    ) -> Result<Self> {
        let points = [from.into(), through.into(), to.into()];
        let [a, b, c] = points.each_ref().map(|p| p.value().into());
        let recipe = WireRecipe::Arc(Box::new(points));
        recipe.tag().unmixed().step("arc")?;
        Ok(Self(
            kernel::Wire::arc_through(a, b, c).step("arc")?,
            recipe,
        ))
    }

    /// A full circle. The axis goes through its center
    pub fn circle(radius: Length, around: impl Into<Axis>) -> Result<Self> {
        let axis = around.into();
        let options = TurnOptions {
            at: axis.through.into(),
            axis: axis.direction.0,
            ..TurnOptions::default()
        };
        let made = Self::made(kernel::Wire::circle(radius.in_mm(), options), "circle")?;
        Ok(made.recorded(free::circle(radius, axis)))
    }

    /// An arc of a circle that leaves a point in a direction, on its way to another
    pub fn tangent_arc(
        from: impl Into<Point3>,
        leave: Direction,
        to: impl Into<Point3>,
    ) -> Result<Self> {
        let (from, to) = (from.into(), to.into());
        let made = kernel::Wire::tangent_arc(from.into(), leave.0, to.into());
        let recipe = free::tangent_arc(from, leave, to);
        Ok(Self::made(made, "tangent arc")?.recorded(recipe))
    }

    /// Straight lines from corner to corner with an arc of this radius at every one of them, as a
    /// tube or a handle is bent
    ///
    /// Repeat the first corner at the end to close it. Then it is rounded there too. The fault of a
    /// piece without room for the arcs at its ends says how long it would have to be
    pub fn bent(corners: &[Point3], radius: Length) -> Result<Self> {
        let recipe = free::bent(corners, radius);
        let corners = in_mm(corners);
        kernel::Wire::bent(&corners, radius.in_mm())
            .map(|wire| Self(wire, recipe))
            .map_err(|e| {
                let sharp = kernel::Wire::lines(&corners).ok();
                Fault::of_sweep("bent path", e, sharp.as_ref())
            })
    }

    /// A screw line that climbs by `pitch` with each turn, up to `height` above where the axis
    /// starts
    pub fn helix(
        radius: Length,
        pitch: Length,
        height: Length,
        hand: Hand,
        around: impl Into<Axis>,
    ) -> Result<Self> {
        let axis = around.into();
        let options = TurnOptions {
            at: axis.through.into(),
            axis: axis.direction.0,
            ..TurnOptions::default()
        };
        let made =
            kernel::Wire::helix(pitch.in_mm(), height.in_mm(), radius.in_mm(), hand, options);
        let recipe = free::helix(radius, pitch, height, hand, axis);
        Ok(Self::made(made, "helix")?.recorded(recipe))
    }

    /// A curve that leaves the first point towards the second one and arrives at the last one from
    /// the one before it, as drawing programs have it (Bezier)
    pub fn bezier(points: &[Point3]) -> Result<Self> {
        let made = Self::made(kernel::Wire::bezier(&in_mm(points)), "Bezier curve")?;
        Ok(made.recorded(free::bezier(points)))
    }

    /// The curve that a function draws. The function gets how far along it is, from 0 to 1
    ///
    /// It has to be smooth. At a corner, make a wire for each side and use [`Wire::joined`]
    pub fn along(place: impl Fn(f64) -> Point3) -> Result<Self> {
        let made = kernel::Wire::along(0.0, 1.0, Tolerance::STANDARD, |t| place(t).into());
        Self::made(made, "curve of a function")
    }

    /// A smooth curve through all points in their order
    pub fn through(points: &[Point3]) -> Result<Self> {
        let made = Self::made(kernel::Wire::through(&in_mm(points)), "curve")?;
        Ok(made.recorded(free::through(points)))
    }

    /// A smooth ring through at least three points. Do not repeat the first one
    pub fn ring_through(points: &[Point3]) -> Result<Self> {
        let made = Self::made(kernel::Wire::ring_through(&in_mm(points)), "ring")?;
        Ok(made.recorded(free::ring(points)))
    }

    /// One wire from several that meet end to end, in any order
    pub fn joined(wires: &[Self]) -> Result<Self> {
        let made = kernel::Wire::joined(wires.iter().map(|w| &w.0));
        Ok(Self::made(made, "joined wires")?.recorded(free::joined(wires)))
    }

    /// Moves, turns, mirrors or stretches it
    pub fn moved(&self, by: impl Into<Move>) -> Result<Self> {
        let mut wire = Self::made(self.0.moved(by.into().0), "move")?;
        if !self.1.can_evaluate() {
            wire.1 = WireRecipe::Unsupported;
        }
        Ok(wire)
    }

    /// Whether it ends where it starts
    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    /// Where it starts
    pub fn start(&self) -> Point3 {
        self.0.first_place().into()
    }

    /// Where it ends
    pub fn end(&self) -> Point3 {
        self.0.last_place().into()
    }

    /// The point at a part of the way, from 0 at its start to 1 at its end
    pub fn at(&self, part: f64) -> Result<Point3> {
        self.0.at(part).step("place on a path").map(Point3::from)
    }

    /// The direction that it has at a part of the way
    pub fn direction(&self, part: f64) -> Result<Direction> {
        let way = self.0.tangent(part).step("direction of a path");
        way.map(Direction)
    }

    /// The same from its end to its start
    #[must_use]
    pub fn reversed(&self) -> Self {
        let mut recipe = self.1.clone();
        match &mut recipe {
            WireRecipe::Lines(points) => points.reverse(),
            WireRecipe::Arc(points) => points.reverse(),
            WireRecipe::Curves(_) if self.1.can_evaluate() => recipe = WireRecipe::Literal,
            WireRecipe::Curves(_) => recipe = WireRecipe::Unsupported,
            WireRecipe::Literal | WireRecipe::Unsupported => {}
        }
        Self(self.0.reversed(), recipe)
    }

    /// Its length along all curves
    pub fn length(&self) -> Length {
        Length::mm(self.0.length())
    }
}

pub(crate) fn in_mm(points: &[Point3]) -> Vec<V3> {
    points.iter().map(|&p| p.into()).collect()
}

/// Copies of the wires, for options of the kernel that keep theirs
pub(crate) fn copied(wires: &[Wire]) -> Vec<kernel::Wire> {
    wires.iter().map(|w| w.0.clone()).collect()
}
