//! Drawings that follow from rules, from flat faces and wires, and from a look at a whole part

use std::sync::Arc;

use crate::parametric::{Dim, DimPoint2, Outline, ScopeTag, SketchRecipe};
use feruscad_kernel::{self as kernel, SketchError};
use feruscad_units::{Angle, Length};

use crate::drawing::{Drawing, Loop};
use crate::face::Faces;
use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::path::Path;
use crate::place::Plane;
use crate::point::{Point2, Point3};
use crate::solid::Solid;
use crate::wire::{Wire, in_mm};

/// A point of a [`Sketch`]. Another sketch refuses it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin(kernel::Pin);

/// What has to hold between the points of a [`Sketch`]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SketchRule {
    /// The point lies there
    At(Pin, Point2),
    /// Both points have the same height
    Horizontal(Pin, Pin),
    /// One point is right above the other
    Vertical(Pin, Pin),
    /// Both points are this far apart
    Distance(Pin, Pin, Length),
    /// The first point lies on the endless line through both others
    OnLine(Pin, [Pin; 2]),
    /// The points of one pair are as far apart as those of the other
    EqualLength([Pin; 2], [Pin; 2]),
    /// The way from the first to the second point of one pair turns counterclockwise by this angle to
    /// that of the other pair
    Angle([Pin; 2], [Pin; 2], Angle),
}

/// A [`SketchRule`] whose place, length or angle can be a formula, for [`Sketch::require_dim`]
#[derive(Clone, Debug, PartialEq)]
pub enum DimSketchRule {
    /// The point is at this place
    At(Pin, DimPoint2),
    /// Two points have the same height
    Horizontal(Pin, Pin),
    /// Two points are right above each other
    Vertical(Pin, Pin),
    /// Two points are so far apart
    Distance(Pin, Pin, Dim<Length>),
    /// A point lies on the line through two others
    OnLine(Pin, [Pin; 2]),
    /// Two lines are equally long
    EqualLength([Pin; 2], [Pin; 2]),
    /// The angle between two lines, as in [`SketchRule::Angle`]
    Angle([Pin; 2], [Pin; 2], Dim<Angle>),
}

impl DimSketchRule {
    /// The rule with the parameters as they were declared
    pub fn value(&self) -> SketchRule {
        match self {
            Self::At(pin, place) => SketchRule::At(*pin, place.value()),
            &Self::Horizontal(a, b) => SketchRule::Horizontal(a, b),
            &Self::Vertical(a, b) => SketchRule::Vertical(a, b),
            Self::Distance(a, b, length) => SketchRule::Distance(*a, *b, length.value()),
            &Self::OnLine(pin, line) => SketchRule::OnLine(pin, line),
            &Self::EqualLength(one, other) => SketchRule::EqualLength(one, other),
            Self::Angle(one, other, angle) => SketchRule::Angle(*one, *other, angle.value()),
        }
    }

    pub(crate) fn tag(&self) -> ScopeTag {
        match self {
            Self::At(_, place) => place.tag(),
            Self::Distance(_, _, length) => length.tag(),
            Self::Angle(_, _, angle) => angle.tag(),
            Self::Horizontal(..)
            | Self::Vertical(..)
            | Self::OnLine(..)
            | Self::EqualLength(..) => ScopeTag::Literal,
        }
    }
}

impl From<SketchRule> for DimSketchRule {
    fn from(rule: SketchRule) -> Self {
        match rule {
            SketchRule::At(pin, place) => Self::At(pin, place.into()),
            SketchRule::Horizontal(a, b) => Self::Horizontal(a, b),
            SketchRule::Vertical(a, b) => Self::Vertical(a, b),
            SketchRule::Distance(a, b, length) => Self::Distance(a, b, length.into()),
            SketchRule::OnLine(pin, line) => Self::OnLine(pin, line),
            SketchRule::EqualLength(one, other) => Self::EqualLength(one, other),
            SketchRule::Angle(one, other, angle) => Self::Angle(one, other, angle.into()),
        }
    }
}

impl From<SketchRule> for kernel::SketchRule {
    fn from(rule: SketchRule) -> Self {
        match rule {
            SketchRule::At(pin, place) => Self::At {
                pin: pin.0,
                place: place.into(),
            },
            SketchRule::Horizontal(a, b) => Self::Horizontal { a: a.0, b: b.0 },
            SketchRule::Vertical(a, b) => Self::Vertical { a: a.0, b: b.0 },
            SketchRule::Distance(a, b, length) => Self::Distance {
                a: a.0,
                b: b.0,
                length: length.in_mm(),
            },
            SketchRule::OnLine(pin, [a, b]) => Self::OnLine {
                pin: pin.0,
                a: a.0,
                b: b.0,
            },
            SketchRule::EqualLength([a, b], [c, d]) => Self::EqualLength {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
            },
            SketchRule::Angle([a, b], [c, d], angle) => Self::Angle {
                a: a.0,
                b: b.0,
                c: c.0,
                d: d.0,
                degrees: angle.in_degrees(),
            },
        }
    }
}

/// Points near the places where they are expected, with rules for where they really are
///
/// ```
/// use feruscad::{ConstraintStatus, Loop, Point2, Sketch, SketchRule, mm};
///
/// # fn main() -> feruscad::Result<()> {
/// let at = |x, y| Point2::new(mm(x), mm(y));
/// let mut sketch = Sketch::new();
/// let [a, b, tip] = [at(0.0, 0.0), at(30.0, 0.0), at(15.0, 20.0)].map(|p| sketch.pin(p));
/// sketch.require(SketchRule::At(a, Point2::ORIGIN));
/// sketch.require(SketchRule::Horizontal(a, b));
/// sketch.require(SketchRule::Distance(a, b, mm(30.0)));
/// sketch.require(SketchRule::Distance(a, tip, mm(18.0)));
/// sketch.require(SketchRule::Distance(b, tip, mm(24.0)));
/// let solved = sketch.solve()?;
/// assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
/// let corners = [solved.place(a)?, solved.place(b)?, solved.place(tip)?];
/// // sides of 18, 24 and 30 mm have a right angle between the first two
/// assert!((Loop::polygon(&corners)?.area().in_mm2() - 216.0).abs() < 1e-6);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, Default)]
pub struct Sketch(kernel::Sketch, SketchRecipe);

impl Sketch {
    /// An empty sketch
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a point near the place where it is expected. With several solutions the one near these
    /// places is found
    pub fn pin(&mut self, near: impl Into<Point2>) -> Pin {
        let near = near.into();
        let pin = Pin(self.0.pin(near.into()));
        self.1.pins.push((pin, near));
        pin
    }

    /// Adds a rule
    pub fn require(&mut self, rule: SketchRule) {
        self.require_dim(rule);
    }

    /// Adds a rule with sizes that can be formulas. [`solve`](Self::solve) refuses a mix of scopes
    pub fn require_dim(&mut self, rule: impl Into<DimSketchRule>) {
        let rule = rule.into();
        self.0.require(rule.value().into());
        self.1.rules.push(rule);
    }

    /// Moves the points until all rules hold
    ///
    /// Works for up to a few dozen points. The fault of rules that contradict each other names the
    /// one that is farthest from being met
    pub fn solve(&self) -> Result<SolvedSketch> {
        self.1.tag().unmixed().step("sketch")?;
        self.0
            .solve()
            .map(|solved| SolvedSketch(solved, Arc::new(self.1.clone())))
            .map_err(|e| Fault::of_sketch(&e))
    }
}

/// Places that meet all rules of a [`Sketch`]
#[derive(Clone, Debug)]
pub struct SolvedSketch(kernel::Solved, Arc<SketchRecipe>);

impl SolvedSketch {
    /// A closed outline that retains the original guesses and constraints.
    pub fn polygon(&self, pins: &[Pin]) -> Result<Loop> {
        let points = pins
            .iter()
            .map(|&p| self.place(p))
            .collect::<Result<Vec<_>>>()?;
        Ok(Loop::polygon(&points)?.authored(Outline::Solved(self.1.clone(), pins.to_vec())))
    }

    /// An outer polygon and its holes, all driven by the same sketch.
    pub fn with_holes(&self, outer: &[Pin], holes: &[&[Pin]]) -> Result<Drawing> {
        let outline = self.polygon(outer)?;
        let holes = holes
            .iter()
            .map(|pins| self.polygon(pins))
            .collect::<Result<Vec<_>>>()?;
        outline.with_holes(&holes)
    }

    /// Where a point ended up
    pub fn place(&self, pin: Pin) -> Result<Point2> {
        self.0
            .place(pin.0)
            .map(Point2::from)
            .map_err(|e| Fault::of_sketch(&e))
    }

    /// In how many ways the points can still move. 0 means that the rules fix all of them
    pub fn freedom(&self) -> usize {
        self.0.freedom()
    }

    /// Local constraint status at the solved positions
    pub fn status(&self) -> kernel::ConstraintStatus {
        self.0.status()
    }
}

impl Fault {
    fn of_sketch(e: &SketchError) -> Self {
        let fault = |code| Self::new(code, "sketch", e.to_string());
        match *e {
            SketchError::OutOfReach => fault(FaultCode::OutOfReach),
            SketchError::NonPositiveRadius => fault(FaultCode::BadSize),
            SketchError::UnknownPin => fault(FaultCode::WrongSketch),
            SketchError::OverBudget(limit) => Self::of_shape("sketch", limit.into()),
            SketchError::Conflict { rule, .. } => Self::new(
                FaultCode::Conflict,
                "sketch",
                format!("the rules contradict each other: {}", unmet(rule)),
            )
            .hint("take a rule out, or start with points that are nearer to where they belong"),
        }
    }
}

/// The rule that cannot be met, in words
fn unmet(rule: kernel::SketchRule) -> String {
    use kernel::SketchRule as Rule;
    match rule {
        Rule::At { place, .. } => {
            format!("a point cannot be at {}", Point2::from(place))
        }
        Rule::Horizontal { .. } => "two points cannot have the same height".into(),
        Rule::Vertical { .. } => "two points cannot be right above each other".into(),
        Rule::Distance { length, .. } => {
            format!("two points cannot be {} apart", Length::mm(length))
        }
        Rule::OnLine { .. } => "a point cannot lie on the line through two others".into(),
        Rule::EqualLength { .. } => "two lengths cannot be equal".into(),
        Rule::DistanceX { offset, .. } => {
            format!("horizontal offset cannot be {}", Length::mm(offset))
        }
        Rule::DistanceY { offset, .. } => {
            format!("vertical offset cannot be {}", Length::mm(offset))
        }
        Rule::Parallel { .. } => "two lines cannot be parallel".into(),
        Rule::Perpendicular { .. } => "two lines cannot be perpendicular".into(),
        Rule::Midpoint { .. } => "a point cannot lie halfway between two others".into(),
        Rule::Symmetric { .. } => "two points cannot be reflections across the axis".into(),
        Rule::PointOnCircle { .. } => "a point cannot lie on the circle".into(),
        Rule::TangentLineCircle { .. } => "a line cannot touch the circle tangentially".into(),
        Rule::Angle { degrees, .. } => {
            format!(
                "two ways cannot have {} between them",
                Angle::degrees(degrees)
            )
        }
    }
}

impl Loop {
    /// A smooth outline close by points in their order, such as those of a scanner
    ///
    /// `noise` is how far a point typically is off. Details larger than that stay and the rest goes.
    /// Corners become round. Needs at least 6 points
    pub fn near_points(points: &[Point2], noise: Length) -> Result<Self> {
        let made = kernel::Loop::near_points(&flat(points), noise.in_mm());
        Self::of_kernel(made.step("outline near points")?, "outline near points")
    }
}

impl Path {
    /// A smooth curve close by points, which ends exactly at the last one
    ///
    /// `noise` works as in [`Loop::near_points`]. Draw one such curve per side to keep the corners of
    /// an outline
    pub fn near_points(&self, points: &[Point2], noise: Length) -> Result<Self> {
        let mut path = self.0.clone();
        path.near_points(&flat(points), noise.in_mm())
            .step("curve near points")?;
        Ok(path.into())
    }
}

fn flat(points: &[Point2]) -> Vec<kernel::V2> {
    points.iter().map(|&p| p.into()).collect()
}

impl Wire {
    /// A smooth curve in space close by points, from the first one to the last
    ///
    /// `noise` works as in [`Loop::near_points`]. Both ends stay exactly where they are
    pub fn near_points(points: &[Point3], noise: Length) -> Result<Self> {
        let made = kernel::Wire::near_points(&in_mm(points), noise.in_mm());
        made.step("curve near points").map(Self::of_kernel)
    }

    /// A smooth ring in space close by points, as [`Loop::near_points`] draws it
    pub fn ring_near_points(points: &[Point3], noise: Length) -> Result<Self> {
        let made = kernel::Wire::ring_near_points(&in_mm(points), noise.in_mm());
        made.step("ring near points").map(Self::of_kernel)
    }

    /// The flat area inside of a closed wire, and the plane that it lies on
    ///
    /// The plane faces the side from which the wire runs counterclockwise
    pub fn area_inside(&self) -> Result<(Drawing, Plane)> {
        self.0.sheet().step("area inside of a wire").map(on_plane)
    }
}

impl Drawing {
    /// All outlines as the `d` attribute of a `path` element of an SVG file, in mm
    ///
    /// Arcs stay arcs. SVG counts y downward, so y changes its sign and the picture looks the same
    pub fn svg_path(&self) -> String {
        self.0.svg_path()
    }
}

impl Solid {
    /// The outline of the whole part as somebody sees it who looks at the plane from the front
    ///
    /// Everything counts that lies in front of the plane or behind it, so the part fits straight into
    /// a pocket of this shape, whatever undercuts it has. Leave a gap with [`Drawing::offset`]. Holes
    /// that go all the way through stay open
    ///
    /// ```
    /// use feruscad::{Plane, Point3, Solid, mm};
    ///
    /// # fn main() -> feruscad::Result<()> {
    /// let stem = Solid::cylinder(mm(3.0), mm(20.0), Point3::ORIGIN)?;
    /// let cap = Solid::block(mm(10.0), mm(10.0), mm(2.0), Point3::ORIGIN)?;
    /// let seen = stem.join(&cap)?.shadow(Plane::ground())?;
    /// assert!((seen.area().in_mm2() - 100.0).abs() < 1e-9);
    /// # Ok(())
    /// # }
    /// ```
    pub fn shadow(&self, plane: Plane) -> Result<Drawing> {
        let seen = self.0.shadow(plane.0).step("shadow")?;
        Ok(seen.drawing().clone().into())
    }

    /// The outline of flat faces, and the plane that they lie on
    ///
    /// The plane looks out of the solid, and its origin is the middle of the faces. Several faces have
    /// to lie in one plane
    pub fn outline(&self, faces: impl Into<Faces>) -> Result<(Drawing, Plane)> {
        let sheet = self.0.sheet(&faces.into().0);
        sheet.step("outline of faces").map(on_plane)
    }
}

fn on_plane(sheet: kernel::Sheet) -> (Drawing, Plane) {
    (sheet.drawing().clone().into(), Plane(sheet.plane()))
}
