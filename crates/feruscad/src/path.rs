//! Outlines that are still open

use feruscad_kernel as kernel;
use feruscad_units::{Angle, Length};

use crate::drawing::Loop;
use crate::fault::{InStep, Result};
use crate::parametric::{DimPoint2, PathRecipe, ProfileRecipe, freeform_topo};
use crate::place::Plane;
use crate::point::Point2;
use crate::wire::{Wire, WireRecipe};

/// An open row of lines and curves. [`Path::close`] makes a [`Loop`] of it, which can become a
/// solid
#[derive(Clone, Debug)]
pub struct Path(pub(crate) kernel::Path, Option<PathRecipe>);

impl PartialEq for Path {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl From<kernel::Path> for Path {
    fn from(path: kernel::Path) -> Self {
        Self(path, None)
    }
}

impl Path {
    /// Starts at a point
    pub fn start(at: impl Into<Point2>) -> Result<Self> {
        Self::start_dim(at.into())
    }

    /// Start at a point whose coordinates may be formulas.
    pub fn start_dim(at: impl Into<DimPoint2>) -> Result<Self> {
        let start = at.into();
        start.tag().unmixed().step("path")?;
        Ok(Self(
            kernel::Path::start(start.value().into()).step("path")?,
            Some(PathRecipe {
                start,
                segments: vec![],
            }),
        ))
    }

    /// The path after one more step of the pen
    fn drawn(
        &self,
        name: &str,
        step: impl FnOnce(&mut kernel::Path) -> std::result::Result<(), kernel::ShapeError>,
    ) -> Result<Self> {
        let mut path = self.0.clone();
        step(&mut path).step(name)?;
        // A curve or corner edit cannot be reconstructed from line and arc commands.
        Ok(Self(path, None))
    }

    /// A straight line to a point
    pub fn line(&self, to: impl Into<Point2>) -> Result<Self> {
        self.line_dim(to.into())
    }

    /// A line to a formula-driven point.
    pub fn line_dim(&self, to: impl Into<DimPoint2>) -> Result<Self> {
        self.segment(None, to.into())
    }

    /// An arc of a circle through a point on its way to another
    pub fn arc(&self, through: impl Into<Point2>, to: impl Into<Point2>) -> Result<Self> {
        self.arc_dim(through.into(), to.into())
    }

    /// A circular arc through two formula-driven points.
    pub fn arc_dim(&self, through: impl Into<DimPoint2>, to: impl Into<DimPoint2>) -> Result<Self> {
        self.segment(Some(through.into()), to.into())
    }

    fn segment(&self, through: Option<DimPoint2>, to: DimPoint2) -> Result<Self> {
        let mut next = self.clone();
        let end = to.value().into();
        if let Some(p) = &through {
            next.0.arc_through(p.value().into(), end).step("arc")?;
        } else {
            next.0.line_to(end).step("line")?;
        }
        if let Some(path) = &mut next.1 {
            path.segments.push((through, to));
            path.tag().unmixed().step("path")?;
        }
        Ok(next)
    }

    /// An arc of a circle that goes on in the direction where the pen came from
    pub fn tangent_arc(&self, to: impl Into<Point2>) -> Result<Self> {
        let to = to.into().into();
        self.drawn("arc", |p| p.tangent_arc_to(to).map(drop))
    }

    /// A smooth curve that leaves toward `a` and arrives from `b`
    pub fn curve(
        &self,
        a: impl Into<Point2>,
        b: impl Into<Point2>,
        to: impl Into<Point2>,
    ) -> Result<Self> {
        let (a, b, to) = (a.into().into(), b.into().into(), to.into().into());
        self.drawn("curve", |p| p.cubic_to(a, b, to).map(drop))
    }

    /// Rounds the corner between the last two edges
    pub fn round(&self, radius: Length) -> Result<Self> {
        self.drawn("round", |p| {
            p.cut_corner(kernel::CornerCut::Round(radius.in_mm()))
                .map(drop)
        })
    }

    /// Where the pen is
    pub fn end(&self) -> Point2 {
        self.0.place().into()
    }

    /// The direction where the pen goes, counterclockwise from +x
    pub fn heading(&self) -> Angle {
        Angle::degrees(self.0.pen_angle())
    }

    /// Lays it on a plane in space
    pub fn on(&self, plane: Plane) -> Result<Wire> {
        let wire = self.0.on(plane.0).step("path on a plane")?;
        let Some(path) = &self.1 else {
            return Ok(Wire(wire, WireRecipe::Unsupported));
        };
        let point = |p: &DimPoint2| crate::DimPoint3::from(plane.origin()) + p.on(plane.0);
        let recipe = match &path.segments[..] {
            [(Some(via), to)] => WireRecipe::Arc(Box::new([&path.start, via, to].map(point))),
            segments if segments.iter().all(|(via, _)| via.is_none()) => {
                let points = std::iter::once(&path.start).chain(segments.iter().map(|(_, to)| to));
                WireRecipe::Lines(points.map(point).collect())
            }
            _ => freeform_topo::drawn(path, plane),
        };
        Ok(Wire(wire, recipe))
    }

    /// Goes back to the start in a straight line, unless the pen is there already
    ///
    /// This is the place where an outline that crosses or touches itself is refused
    pub fn close(&self) -> Result<Loop> {
        let outline = Loop::of_kernel(self.0.clone().close().step("close")?, "close")?;
        Ok(match &self.1 {
            Some(recipe) => outline.authored(ProfileRecipe::Path(recipe.clone()).outline()),
            None => outline,
        })
    }
}
