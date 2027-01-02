//! What a native file needs to know about a part: sketches with rules, named sizes with formulas,
//! and a timeline
//!
//! Ids are only made by the lists that hold what they name, and a curve or rule is added to the
//! sketch that made its points, so a recipe cannot name something that is missing. A sketch is only
//! added when its rules leave nothing open, and a step with sizes that fit it. An edit checks all of
//! them again

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::num::NonZeroU32;

use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::{Boolean, Origin};
use feruscad_kernel::{Placement, trig};

use super::domain::{self, Known};
use super::formula::{Formula, Kind, NameError, ParameterName, Quantity};
use super::meaning::Meanings;
use super::range::{Range, Side};
use super::solve::solved;
use super::source_words::{self, Said};
use super::tolerance::SPECK;

#[path = "loft.rs"]
mod loft;

/// How many copies a pattern can have
const MOST: f64 = 2000.0;

/// A size in mm above 0 and finite
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Size(f64);

impl Size {
    /// Fails for 0, a negative number or one that is not finite
    pub fn new(mm: f64) -> Result<Self> {
        if !(mm.is_finite() && mm > 0.0) {
            bail!("{mm} is no size");
        }
        Ok(Self(mm))
    }

    /// The number of mm
    pub fn mm(self) -> f64 {
        self.0
    }
}

/// A size that a person changes by its name, or that follows others
#[derive(Clone, Debug, PartialEq)]
pub struct NamedSize {
    name: ParameterName,
    value: f64,
    kind: Kind,
    formula: Formula,
    origin: Origin,
    /// The values that it can have for sizes that the source accepts
    range: Range,
    /// The values that it can have for anything that a person enters in Fusion
    range_of_any_sizes: Range,
}

impl NamedSize {
    /// The name that the parameter list shows
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// The value now, in mm or degrees
    pub fn value(&self) -> f64 {
        self.value
    }

    /// What it counts
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Where its value comes from
    pub fn formula(&self) -> &Formula {
        &self.formula
    }

    /// Where the knowledge about it comes from
    pub fn origin(&self) -> Origin {
        self.origin
    }
}

/// A signed amount that stays on one side of 0 whatever a person enters for the sizes of the source.
/// Only [`Recipe::sided`] makes one, from the bounds that the source declares
#[derive(Clone, Debug, PartialEq)]
pub struct Sided {
    side: Side,
    size: Formula,
}

impl Sided {
    /// The side that it stays on
    pub fn side(&self) -> Side {
        self.side
    }

    /// The amount without its sign, which is above 0
    pub fn size(&self) -> &Formula {
        &self.size
    }

    /// Gives the amount without its sign away
    pub fn into_size(self) -> Formula {
        self.size
    }
}

/// A signed amount that follows from sizes and has no name of its own
#[derive(Clone, Debug, PartialEq)]
pub struct Stated {
    formula: Formula,
    value: f64,
}

impl Stated {
    /// Where its value comes from
    pub fn formula(&self) -> &Formula {
        &self.formula
    }

    /// The value now, in mm or degrees
    pub fn value(&self) -> f64 {
        self.value
    }

    /// The value as a number of things, of which there is at least one
    pub fn count(&self) -> Result<NonZeroU32> {
        let is_whole = self.value.fract() == 0.0 && (1.0..=MOST).contains(&self.value);
        ensure!(is_whole, "{} is no number of copies", self.value);
        let count: u32 = format!("{:.0}", self.value).parse()?;
        NonZeroU32::new(count).ok_or_eyre("a pattern has no copy")
    }
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(usize);

        impl $name {
            /// Its place in the list that holds it
            pub fn index(self) -> usize {
                self.0
            }
        }
    )*};
}

ids! {
    /// A [`NamedSize`] of a [`Recipe`]
    SizeId,
    /// A point of a [`Sketch`]
    PointId,
    /// A [`Curve`] of a [`Sketch`]
    CurveId,
    /// A [`Sketch`] of a [`Recipe`]
    SketchId,
    /// A body of a [`Recipe`], which one extrusion or revolution made
    BodyId,
}

/// A curve between points of the same sketch
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// A straight line
    Line {
        /// Where it starts
        start: PointId,
        /// Where it ends
        end: PointId,
    },
    /// A part of a circle, counterclockwise from its start to its end
    Arc {
        /// The middle of the circle
        center: PointId,
        /// Where it starts
        start: PointId,
        /// Where it ends
        end: PointId,
    },
    /// A whole circle
    Circle {
        /// Its middle
        center: PointId,
        /// Its radius in mm now
        radius: Size,
    },
}

impl Curve {
    /// Where it starts and ends, or nothing for a circle
    pub fn ends(self) -> Option<[PointId; 2]> {
        match self {
            Self::Line { start, end } | Self::Arc { start, end, .. } => Some([start, end]),
            Self::Circle { .. } => None,
        }
    }

    /// The middle of its circle, or nothing for a line
    pub fn center(self) -> Option<PointId> {
        match self {
            Self::Arc { center, .. } | Self::Circle { center, .. } => Some(center),
            Self::Line { .. } => None,
        }
    }
}

/// Something that a rule holds in place
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The origin of the sketch
    Origin,
    /// A point
    Point(PointId),
    /// A curve
    Curve(CurveId),
}

/// How a distance is measured
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    /// The shortest way
    Shortest,
    /// Along x
    X,
    /// Along y
    Y,
}

/// Something that stays true when a size changes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Two points in one place, or a point on a curve
    Coincident(Part, Part),
    /// A line along x
    Horizontal(CurveId),
    /// A line along y
    Vertical(CurveId),
    /// Two points as high as each other
    Level(Part, Part),
    /// Two points of which one is straight above the other
    Plumb(Part, Part),
    /// Two lines with one direction
    Parallel(CurveId, CurveId),
    /// Two lines at a right angle
    Perpendicular(CurveId, CurveId),
    /// Two lines with one length
    SameLength(CurveId, CurveId),
    /// A driving distance
    Distance(Part, Part, Along, SizeId),
    /// The driving radius of an arc or circle
    Radius(CurveId, SizeId),
    /// The driving angle from the direction of one line to that of another, counterclockwise and
    /// below half a turn. A line points from its start to its end
    Angle(CurveId, CurveId, SizeId),
}

impl Rule {
    /// The size that drives the rule
    pub fn size(&self) -> Option<SizeId> {
        match *self {
            Self::Distance(_, _, _, size) | Self::Radius(_, size) | Self::Angle(_, _, size) => {
                Some(size)
            }
            Self::Coincident(..)
            | Self::Horizontal(_)
            | Self::Vertical(_)
            | Self::Level(..)
            | Self::Plumb(..)
            | Self::Parallel(..)
            | Self::Perpendicular(..)
            | Self::SameLength(..) => None,
        }
    }

    /// What the rule is about
    pub fn parts(&self) -> Vec<Part> {
        match *self {
            Self::Coincident(a, b)
            | Self::Level(a, b)
            | Self::Plumb(a, b)
            | Self::Distance(a, b, ..) => vec![a, b],
            Self::Parallel(a, b)
            | Self::Perpendicular(a, b)
            | Self::SameLength(a, b)
            | Self::Angle(a, b, _) => vec![Part::Curve(a), Part::Curve(b)],
            Self::Horizontal(own) | Self::Vertical(own) | Self::Radius(own, _) => {
                vec![Part::Curve(own)]
            }
        }
    }
}

/// Points, curves and rules on the XY plane or on one parallel to it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch {
    points: Vec<[f64; 2]>,
    curves: Vec<Curve>,
    /// The curves that only rules use
    guides: BTreeSet<CurveId>,
    rules: Vec<Rule>,
}

impl Sketch {
    /// Adds a point at its place now
    pub fn point(&mut self, x: f64, y: f64) -> PointId {
        self.points.push([x, y]);
        PointId(self.points.len() - 1)
    }

    /// Adds a curve
    pub fn curve(&mut self, curve: Curve) -> CurveId {
        self.curves.push(curve);
        CurveId(self.curves.len() - 1)
    }

    /// Adds a curve that helps to place others and is no part of a region
    pub fn guide(&mut self, curve: Curve) -> CurveId {
        let id = self.curve(curve);
        self.guides.insert(id);
        id
    }

    /// Whether a curve only helps to place others
    pub fn is_guide(&self, curve: CurveId) -> bool {
        self.guides.contains(&curve)
    }

    /// Adds the lines from each point to the next, and from the last to the first
    pub fn polygon<const N: usize>(&mut self, corners: [PointId; N]) -> [CurveId; N] {
        std::array::from_fn(|i| {
            self.curve(Curve::Line {
                start: corners[i],
                end: corners[(i + 1) % N],
            })
        })
    }

    /// Adds rules
    pub fn rules(&mut self, rules: impl IntoIterator<Item = Rule>) {
        self.rules.extend(rules);
    }

    /// Where all points are now
    pub fn points(&self) -> impl Iterator<Item = (PointId, [f64; 2])> {
        self.points
            .iter()
            .enumerate()
            .map(|(i, &p)| (PointId(i), p))
    }

    /// The same curves and rules with the points and circles in other places
    pub fn moved(
        &self,
        place: impl Fn(PointId) -> Result<[f64; 2]>,
        radius: impl Fn(CurveId) -> Result<Size>,
    ) -> Result<Self> {
        let points = (0..self.points.len()).map(|i| place(PointId(i)));
        let curves = self.curves().map(|(id, curve)| {
            Ok(match curve {
                Curve::Circle { center, .. } => Curve::Circle {
                    center,
                    radius: radius(id)?,
                },
                Curve::Line { .. } | Curve::Arc { .. } => curve,
            })
        });
        Ok(Self {
            points: points.collect::<Result<_>>()?,
            curves: curves.collect::<Result<_>>()?,
            guides: self.guides.clone(),
            rules: self.rules.clone(),
        })
    }

    /// The curve with an id
    pub fn curve_of(&self, id: CurveId) -> Curve {
        self.curves[id.0]
    }

    /// Where a point is now
    pub fn place(&self, point: PointId) -> [f64; 2] {
        self.points[point.0]
    }

    /// A circular arc as it is now
    pub fn arc(&self, [center, start, end]: [PointId; 3]) -> Arc {
        let [cx, cy] = self.place(center);
        let around = |point| {
            let [x, y] = self.place(point);
            (x - cx, y - cy)
        };
        let ((x, y), (u, v)) = (around(start), around(end));
        let [from, to] = [trig::atan2(y, x), trig::atan2(v, u)];
        Arc {
            center: [cx, cy],
            radius: trig::hypot(x, y),
            from,
            to: if to > from { to } else { to + TAU },
        }
    }

    /// All curves
    pub fn curves(&self) -> impl Iterator<Item = (CurveId, Curve)> {
        self.curves
            .iter()
            .enumerate()
            .map(|(i, &c)| (CurveId(i), c))
    }

    /// All rules
    pub fn all_rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The point before a corner between two lines, the corner, and the point after it
    pub fn corner(&self, corner: PointId) -> Result<[[f64; 2]; 3]> {
        let mut around = [None; 2];
        for (_, curve) in self.curves().filter(|(id, _)| !self.is_guide(*id)) {
            match curve {
                Curve::Line { start, end } if end == corner => around[0] = Some(start),
                Curve::Line { start, end } if start == corner => around[1] = Some(end),
                _ => {}
            }
        }
        let [Some(before), Some(after)] = around else {
            bail!("point {} is no corner between two lines", corner.0);
        };
        Ok([before, corner, after].map(|point| self.place(point)))
    }
}

/// The numbers of a circular arc that runs counterclockwise, in mm and radians
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    /// The middle of its circle
    pub center: [f64; 2],
    /// Its radius
    pub radius: f64,
    /// The angle from x at which it starts
    pub from: f64,
    /// The angle at which it ends, which is above that of the start
    pub to: f64,
}

impl Arc {
    /// The place at half of its way
    pub fn middle(&self) -> [f64; 2] {
        let (sin, cos) = trig::sin_cos(f64::midpoint(self.from, self.to));
        [
            self.radius.mul_add(cos, self.center[0]),
            self.radius.mul_add(sin, self.center[1]),
        ]
    }
}

/// One entry of the timeline
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Puts a plane parallel to the ground for the sketch that comes next
    Plane {
        /// The sketch that lies on it
        sketch: SketchId,
        /// How far above the ground it is
        level: Stated,
    },
    /// Draws a sketch
    Sketch(SketchId),
    /// Extrudes the filled region of a sketch upward to a new body
    Extrude {
        /// The body that it makes
        body: BodyId,
        /// What is extruded
        sketch: SketchId,
        /// How far above the sketch it starts, or nothing for one that starts on the sketch
        start: Option<Stated>,
        /// How far
        height: SizeId,
    },
    /// Turns the filled region of a sketch all the way around a line of the sketch to a new body
    Revolve {
        /// The body that it makes
        body: BodyId,
        /// What is turned
        sketch: SketchId,
        /// The line that it turns around
        axis: CurveId,
    },
    /// Extrudes the region of a sketch upward from a level, and uses that on a body
    Raised {
        /// The body
        body: BodyId,
        /// The region
        sketch: SketchId,
        /// How far above the sketch it starts, or nothing for one that starts on the sketch
        start: Option<Stated>,
        /// How far it goes up from there
        depth: SizeId,
        /// The angle by which its walls lean outward on the way up
        lean: Option<Stated>,
        /// What happens to the material of both
        op: Boolean,
    },
    /// Turns the region of a sketch all the way around a line of the sketch, and uses that on a body
    Turned {
        /// The body
        body: BodyId,
        /// The region
        sketch: SketchId,
        /// The line that it turns around
        axis: CurveId,
        /// What happens to the material of both
        op: Boolean,
    },
    /// Sweeps the region of a sketch up along an upright edge of a body while it turns around that edge,
    /// and joins it with the body
    Swept {
        /// The body
        body: BodyId,
        /// The region, on the level where the edge starts
        sketch: SketchId,
        /// The corner of the body whose upright edge is the way
        corner: PointId,
        /// How far it turns on the way, counterclockwise as seen from above
        twist: Stated,
    },
    /// Repeats the cut or addition right before it around the middle of an upright circle,
    /// counterclockwise
    Around {
        /// The body
        body: BodyId,
        /// The sketch of what it repeats
        sketch: SketchId,
        /// A circle of that sketch
        circle: CurveId,
        /// How many there are with the first one
        count: Stated,
        /// The angle from the first one to the last one, or nothing for a full turn with even gaps
        turn: Option<Stated>,
    },
    /// Drills upward through everything
    Hole {
        /// The body
        body: BodyId,
        /// The sketch with the point
        sketch: SketchId,
        /// The middle of the hole
        center: PointId,
        /// How wide
        diameter: SizeId,
    },
    /// Rounds the upright edges that a body has from corners of its sketch
    Fillet {
        /// The body
        body: BodyId,
        /// The corners whose edges are rounded
        corners: Vec<PointId>,
        /// The radius
        radius: SizeId,
    },
    /// Cuts the upright edges off that a body has from corners of its sketch
    Chamfer {
        /// The body
        body: BodyId,
        /// The corners whose edges are cut off
        corners: Vec<PointId>,
        /// How far the flat goes on both faces
        size: SizeId,
    },
    /// Turns and shifts a body as a whole by fixed amounts
    Move {
        /// The body
        body: BodyId,
        /// Where it goes from its place before, in mm
        by: Placement,
    },
    /// Fills the space between the regions of two parallel sketches with straight walls, and uses that
    /// on a body
    Loft {
        /// The body
        body: BodyId,
        /// Where it goes from and to
        sections: [SketchId; 2],
        /// What happens to the material of both
        op: Boolean,
    },
    /// Uses a second body up on another one
    Combine {
        /// The body that stays
        body: BodyId,
        /// The body that is used up
        tool: BodyId,
        /// What happens to the material of both
        op: Boolean,
    },
}

/// What reports call a step, by its place among all steps
pub fn step_name(index: usize) -> String {
    format!("step-{}", index + 1)
}

impl Step {
    /// The size that sets how far or how wide the step goes
    pub fn size(&self) -> Option<SizeId> {
        match *self {
            Self::Plane { .. }
            | Self::Sketch(_)
            | Self::Revolve { .. }
            | Self::Turned { .. }
            | Self::Swept { .. }
            | Self::Around { .. }
            | Self::Move { .. }
            | Self::Loft { .. }
            | Self::Combine { .. } => None,
            Self::Extrude { height: size, .. }
            | Self::Raised { depth: size, .. }
            | Self::Hole { diameter: size, .. }
            | Self::Fillet { radius: size, .. }
            | Self::Chamfer { size, .. } => Some(size),
        }
    }

    /// How far above its sketch the step starts, or nothing for one that starts on the sketch
    pub fn start(&self) -> Option<&Stated> {
        match self {
            Self::Extrude { start, .. } | Self::Raised { start, .. } => start.as_ref(),
            _ => None,
        }
    }

    /// The amounts of the step that have no name of their own
    pub fn stated(&self) -> impl Iterator<Item = &Stated> {
        let others = match self {
            Self::Raised { lean, .. } => [lean.as_ref(), None],
            Self::Plane { level, .. } => [Some(level), None],
            Self::Swept { twist, .. } => [Some(twist), None],
            Self::Around { count, turn, .. } => [Some(count), turn.as_ref()],
            Self::Sketch(_)
            | Self::Extrude { .. }
            | Self::Revolve { .. }
            | Self::Turned { .. }
            | Self::Hole { .. }
            | Self::Fillet { .. }
            | Self::Chamfer { .. }
            | Self::Move { .. }
            | Self::Loft { .. }
            | Self::Combine { .. } => [None, None],
        };
        self.start().into_iter().chain(others.into_iter().flatten())
    }

    /// The body that the step makes or changes
    pub fn body(&self) -> Option<BodyId> {
        match *self {
            Self::Plane { .. } | Self::Sketch(_) => None,
            Self::Extrude { body, .. }
            | Self::Revolve { body, .. }
            | Self::Raised { body, .. }
            | Self::Turned { body, .. }
            | Self::Swept { body, .. }
            | Self::Around { body, .. }
            | Self::Hole { body, .. }
            | Self::Fillet { body, .. }
            | Self::Chamfer { body, .. }
            | Self::Move { body, .. }
            | Self::Loft { body, .. }
            | Self::Combine { body, .. } => Some(body),
        }
    }

    /// The body that the step makes
    pub fn made(&self) -> Option<BodyId> {
        match *self {
            Self::Extrude { body, .. } | Self::Revolve { body, .. } => Some(body),
            _ => None,
        }
    }

    /// The sketch that the step draws with, which is the first one of a loft
    pub fn sketch(&self) -> Option<SketchId> {
        match *self {
            Self::Extrude { sketch, .. }
            | Self::Revolve { sketch, .. }
            | Self::Raised { sketch, .. }
            | Self::Turned { sketch, .. }
            | Self::Swept { sketch, .. }
            | Self::Around { sketch, .. }
            | Self::Hole { sketch, .. } => Some(sketch),
            Self::Loft {
                sections: [sketch, _],
                ..
            } => Some(sketch),
            Self::Plane { .. }
            | Self::Sketch(_)
            | Self::Fillet { .. }
            | Self::Chamfer { .. }
            | Self::Move { .. }
            | Self::Combine { .. } => None,
        }
    }
}

/// The step of the source that a step comes from
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// Who came up with it
    pub origin: Origin,
    /// Its place in the chain of the source, counted from 0 for the first one
    pub stage: usize,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            origin: Origin::Authored,
            stage: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    step: Step,
    source: Source,
}

/// What Fusion calls the parameters of the source
///
/// Fusion reads some names as a function, a constant or a unit. Such a parameter gets another name,
/// which no other parameter has
#[derive(Clone, Debug, Default, PartialEq)]
struct SourceNames {
    /// The names in the file of those that Fusion cannot read
    renamed: BTreeMap<String, ParameterName>,
    /// Those that mean the same in a new line of the source
    known: BTreeSet<String>,
}

impl SourceNames {
    /// The names for all parameters of the source, given all names that are in use
    fn new<'a>(
        names: impl Iterator<Item = &'a str>,
        known: impl Iterator<Item = &'a str>,
        taken: &mut BTreeSet<String>,
    ) -> Result<Self, NameError> {
        let mut own = BTreeMap::new();
        for name in names {
            let Err(NameError::Reserved(_)) = name.parse::<ParameterName>() else {
                continue;
            };
            let mut free = format!("{name}_value");
            let mut number = 2;
            while !taken.insert(free.to_ascii_lowercase()) {
                free = format!("{name}_value_{number}");
                number += 1;
            }
            own.insert(name.to_owned(), free.parse()?);
        }
        Ok(Self {
            renamed: own,
            known: known.map(str::to_owned).collect(),
        })
    }

    fn of<'a>(&'a self, source: &'a str) -> &'a str {
        self.renamed
            .get(source)
            .map_or(source, ParameterName::as_str)
    }

    fn source_of<'a>(&'a self, name: &'a str) -> &'a str {
        let mut all = self.renamed.iter();
        all.find(|(_, own)| own.as_str() == name)
            .map_or(name, |(source, _)| source)
    }
}

/// How a sketch became a body
#[derive(Clone, Debug, PartialEq)]
enum Growth {
    /// Upward from a level over a height
    Upward {
        start: Option<Stated>,
        height: SizeId,
    },
    /// All the way around an axis in the plane of the sketch
    Around,
}

/// What a recipe is made for
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Use {
    /// A file, whose equations have to work for all sizes that the source accepts
    #[default]
    File,
    /// The bodies for one set of values. The equations come from a file or from another recipe, and
    /// neither states the limits that proved their divisors
    Replay,
}

/// Named sizes, sketches and the steps that use them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    // keep unreferenced names free without evaluating their formulas
    taken: BTreeSet<String>,
    names: SourceNames,
    sizes: Vec<NamedSize>,
    /// What the sizes mean, and the bounds of formulas that are not the name of a size
    meanings: Meanings,
    sketches: Vec<Sketch>,
    /// How far above the ground the plane of a sketch is. The others lie on the ground
    planes: BTreeMap<SketchId, Stated>,
    /// The sketch of each body and how it grew
    bodies: Vec<(SketchId, Growth)>,
    /// The sketches, extrusions and revolutions, which make the bodies
    base: Vec<Entry>,
    /// The steps that change a body. They come after all others, as only so the file can hold them
    items: Vec<Entry>,
    /// What the next steps come from
    source: Source,
    use_as: Use,
}

impl Known for Recipe {
    fn range(&self, formula: &Formula) -> Range {
        Self::range(self, formula)
    }

    fn range_of_any_sizes(&self, formula: &Formula) -> Range {
        let of = |id: SizeId| self.sizes[id.0].range_of_any_sizes;
        formula.range(&of, &Meanings::default())
    }

    fn is_distance(&self, formula: &Formula) -> bool {
        self.meanings.is_distance(formula)
    }

    fn is_multiple(&self, formula: &Formula, other: &Formula) -> Option<f64> {
        self.meanings.multiple(formula, other)
    }

    fn words(&self, formula: &Formula) -> String {
        Self::words(self, formula)
    }

    fn amount_now(&self, formula: &Formula) -> Option<Quantity> {
        Self::amount_now(self, formula).ok()
    }

    fn source_words(&self, formula: &Formula) -> Option<String> {
        source_words::of(formula, &|id| {
            let own = &self.sizes[id.0];
            let source = self.names.source_of(own.name());
            if own.origin == Origin::Authored && self.names.known.contains(source) {
                Said::Name(source)
            } else if own.formula.is_fixed() {
                Said::Nothing
            } else {
                Said::Formula(&own.formula)
            }
        })
    }
}

impl Recipe {
    /// A recipe that computes bodies for one set of values, and that no file can hold
    pub fn replay() -> Self {
        Self {
            use_as: Use::Replay,
            ..Self::default()
        }
    }

    /// Fails when a file cannot hold the recipe
    pub fn check_is_for_file(&self) -> Result<()> {
        ensure!(self.use_as == Use::File, "a replay is no recipe of a file");
        Ok(())
    }

    /// Reserve source names before allocating any local dimensions. The known ones mean the same in a
    /// new line of the source
    pub fn with_names<'a>(
        names: impl Iterator<Item = &'a str> + Clone,
        known: impl Iterator<Item = &'a str>,
    ) -> Result<Self> {
        let mut taken = names.clone().map(str::to_ascii_lowercase).collect();
        Ok(Self {
            names: SourceNames::new(names, known, &mut taken)?,
            taken,
            ..Self::default()
        })
    }

    /// Adds the size of a parameter of the source under the name that Fusion can read
    pub fn add_parameter(&mut self, source: &str, formula: Formula) -> Result<SizeId> {
        let name = self.names.of(source).to_owned();
        self.add_size(&name, formula)
    }

    /// The size of a parameter of the source
    pub fn parameter(&self, source: &str) -> Option<SizeId> {
        self.find(self.names.of(source))
    }

    /// Source names and generated names already assigned, folded for comparison
    pub fn taken(&self) -> &BTreeSet<String> {
        &self.taken
    }

    /// Adds a size with a formula of sizes that this recipe has
    pub fn add_size(&mut self, name: &str, formula: Formula) -> Result<SizeId> {
        let name = name.parse::<ParameterName>()?;
        if let Some(s) = self
            .sizes
            .iter()
            .find(|s| s.name().eq_ignore_ascii_case(name.as_str()))
        {
            return Err(NameError::Conflict(s.name().into(), name.as_str().into()).into());
        }
        let (value, kind) = self.value(name.as_str(), &formula)?;
        self.check_domain(&formula)?;
        // a person can enter anything for a number that stands alone
        let [range, range_of_any_sizes] = if formula.is_fixed() {
            [Range::ANY; 2]
        } else {
            [self.range(&formula), self.range_of_any_sizes(&formula)]
        };
        self.taken.insert(name.as_str().to_ascii_lowercase());
        let id = SizeId(self.sizes.len());
        self.meanings.add_size(id, &formula);
        self.sizes.push(NamedSize {
            name,
            value,
            kind,
            formula,
            origin: Origin::Authored,
            range,
            range_of_any_sizes,
        });
        Ok(id)
    }

    /// States that the last size was not written by a person but comes from somewhere else
    pub fn last_size_is(&mut self, origin: Origin) -> Result<()> {
        let last = self.sizes.last_mut();
        let last = last.ok_or_eyre("the recipe has no size")?;
        last.origin = origin;
        if origin == Origin::Generated && last.formula.is_fixed() {
            last.range = Range::point(last.value);
            last.range_of_any_sizes = last.range;
        }
        Ok(())
    }

    fn value(&self, name: &str, formula: &Formula) -> Result<(f64, Kind)> {
        let of = |id: SizeId| (self.sizes[id.0].value, self.sizes[id.0].kind);
        let (value, kind) = formula.value(&of).wrap_err(format!("the size {name}"))?;

        Ok((value, kind))
    }

    /// Adds a sketch as the next step, with its points moved to where its rules want them. Fails when
    /// the rules contradict each other or leave anything open
    pub fn sketch(&mut self, sketch: Sketch) -> Result<SketchId> {
        self.sketch_at(sketch, None)
    }

    /// Adds a sketch like [`Self::sketch`] on a plane of its own at a level, or on the ground
    pub fn sketch_at(&mut self, sketch: Sketch, level: Option<Stated>) -> Result<SketchId> {
        self.check_rules(&sketch)?;
        let sketch = solved(&sketch, self)?;
        let id = SketchId(self.sketches.len());
        self.sketches.push(sketch);
        if let Some(level) = level {
            self.planes.insert(id, level.clone());
            self.add_base(Step::Plane { sketch: id, level });
        }
        self.add_base(Step::Sketch(id));
        Ok(id)
    }

    /// How far above the ground the plane of a sketch is, or nothing for the ground itself
    pub fn plane_of(&self, sketch: SketchId) -> Option<&Stated> {
        self.planes.get(&sketch)
    }

    /// Fails for a sketch that does not lie on the ground
    fn grounded(&self, sketch: SketchId) -> Result<()> {
        ensure!(
            self.plane_of(sketch).is_none(),
            "a sketch above the ground only makes something that turns"
        );
        Ok(())
    }

    /// Adds an extrusion to a new body as the next step
    pub fn extrude(
        &mut self,
        sketch: SketchId,
        start: Option<Stated>,
        height: SizeId,
    ) -> Result<BodyId> {
        self.length(height)?;
        self.grounded(sketch)?;
        let body = BodyId(self.bodies.len());
        let growth = Growth::Upward {
            start: start.clone(),
            height,
        };
        self.bodies.push((sketch, growth));
        self.add_base(Step::Extrude {
            body,
            sketch,
            start,
            height,
        });
        Ok(body)
    }

    /// Adds a full turn around a line of the sketch to a new body as the next step
    pub fn revolve(&mut self, sketch: SketchId, axis: CurveId) -> Result<BodyId> {
        ensure!(
            matches!(self.sketch_of(sketch).curve_of(axis), Curve::Line { .. }),
            "a body turns around a line"
        );
        self.grounded(sketch)?;
        let body = BodyId(self.bodies.len());
        self.bodies.push((sketch, Growth::Around));
        self.add_base(Step::Revolve { body, sketch, axis });
        Ok(body)
    }

    /// Adds a pocket as the next step
    pub fn pocket(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        start: Option<Stated>,
        depth: SizeId,
        lean: Option<Stated>,
    ) -> Result<()> {
        self.raised(body, sketch, (start, depth, lean), Boolean::Cut)
    }

    /// Extrudes the region of a sketch from a level over a depth, with walls that may lean, and uses
    /// that on a body as the next step
    pub fn raised(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        (start, depth, lean): (Option<Stated>, SizeId, Option<Stated>),
        op: Boolean,
    ) -> Result<()> {
        self.length(depth)?;
        self.grounded(sketch)?;
        self.present(body)?;
        self.add(Step::Raised {
            body,
            sketch,
            start,
            depth,
            lean,
            op,
        });
        Ok(())
    }

    /// Uses a full turn around a line of a sketch on a body as the next step
    pub fn turned(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        axis: CurveId,
        op: Boolean,
    ) -> Result<()> {
        ensure!(
            matches!(self.sketch_of(sketch).curve_of(axis), Curve::Line { .. }),
            "a region turns around a line"
        );
        self.present(body)?;
        self.add(Step::Turned {
            body,
            sketch,
            axis,
            op,
        });
        Ok(())
    }

    /// Sweeps the region of a sketch along the upright edge over a corner of a body, and joins it with
    /// the body as the next step
    pub fn swept(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        corner: PointId,
        twist: Stated,
    ) -> Result<()> {
        self.present(body)?;
        self.sketch_of_body(body).corner(corner)?;
        let [low, _] = self.levels(body)?;
        let level = self.plane_of(sketch).map_or(0.0, Stated::value);
        ensure!(
            (level - low).abs() < SPECK,
            "a region at {level} mm is swept along an edge that starts at {low} mm"
        );
        ensure!(
            twist.value() != 0.0,
            "a region that does not turn needs no sweep"
        );
        self.add(Step::Swept {
            body,
            sketch,
            corner,
            twist,
        });
        Ok(())
    }

    /// Repeats the last step, which has to cut or add something, around the middle of a circle of its
    /// sketch
    pub fn around(&mut self, circle: CurveId, count: Stated, turn: Option<Stated>) -> Result<()> {
        let last = self.items.last().map(|entry| &entry.step);
        let Some(
            &(Step::Raised {
                body,
                sketch,
                op: Boolean::Cut | Boolean::Join,
                ..
            }
            | Step::Turned {
                body,
                sketch,
                op: Boolean::Cut | Boolean::Join,
                ..
            }),
        ) = last
        else {
            bail!("a pattern repeats a cut or an addition, and neither is right before it");
        };
        ensure!(
            matches!(
                self.sketch_of(sketch).curve_of(circle),
                Curve::Circle { .. }
            ),
            "a pattern goes around a circle"
        );
        count.count()?;
        self.add(Step::Around {
            body,
            sketch,
            circle,
            count,
            turn,
        });
        Ok(())
    }

    /// Adds a fixed motion as the next step
    pub fn motion(&mut self, body: BodyId, by: Placement) -> Result<()> {
        self.present(body)?;
        self.add(Step::Move { body, by });
        Ok(())
    }

    /// Fails for a body that a step has used up
    fn present(&self, body: BodyId) -> Result<()> {
        ensure!(
            !self.is_used_up(body),
            "a step changes a body that is used up"
        );
        Ok(())
    }

    /// Adds a step that uses a body up on another one
    pub fn combine(&mut self, body: BodyId, tool: BodyId, op: Boolean) -> Result<()> {
        ensure!(body != tool, "a body cannot be its own tool");
        self.present(body)?;
        self.present(tool)?;
        self.add(Step::Combine { body, tool, op });
        Ok(())
    }

    /// Adds a hole through everything as the next step
    pub fn hole(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
    ) -> Result<()> {
        self.length(diameter)?;
        self.grounded(sketch)?;
        self.present(body)?;
        self.add(Step::Hole {
            body,
            sketch,
            center,
            diameter,
        });
        Ok(())
    }

    /// Adds a fillet as the next step
    pub fn fillet(&mut self, body: BodyId, corners: Vec<PointId>, radius: SizeId) -> Result<()> {
        self.length(radius)?;
        self.present(body)?;
        self.add(Step::Fillet {
            body,
            corners,
            radius,
        });
        Ok(())
    }

    /// Adds a chamfer as the next step
    pub fn chamfer(&mut self, body: BodyId, corners: Vec<PointId>, size: SizeId) -> Result<()> {
        self.length(size)?;
        self.present(body)?;
        self.add(Step::Chamfer {
            body,
            corners,
            size,
        });
        Ok(())
    }

    fn add(&mut self, step: Step) {
        let source = self.source;
        self.items.push(Entry { step, source });
    }

    fn add_base(&mut self, step: Step) {
        let source = self.source;
        self.base.push(Entry { step, source });
    }

    /// States where the steps that are added from now on come from
    pub fn next_steps_are(&mut self, source: Source) {
        self.source = source;
    }

    /// How many steps change a body so far
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// A signed amount with a formula of sizes that this recipe has
    pub fn stated(&self, formula: Formula, kind: Kind) -> Result<Stated> {
        let (value, found) = self.value("of a step", &formula)?;
        self.check_domain(&formula)?;
        ensure!(found == kind, "{} is no {kind:?}", self.words(&formula));
        Ok(Stated { formula, value })
    }

    /// Whether a formula has a value now, whatever it counts, such as an area
    pub fn has_value(&self, formula: &Formula) -> bool {
        self.amount_now(formula)
            .is_ok_and(|own| own.value.is_finite())
    }

    fn amount_now(&self, formula: &Formula) -> Result<Quantity> {
        formula.quantity(&|id| (self.sizes[id.0].value, self.sizes[id.0].kind))
    }

    /// What a formula counts
    pub fn kind_of(&self, formula: &Formula) -> Result<Kind> {
        Ok(self.value("of a part", formula)?.1)
    }

    /// All values that a formula can have for sizes that the source accepts
    pub fn range(&self, formula: &Formula) -> Range {
        formula.range(&|id| self.sizes[id.0].range, &self.meanings)
    }

    /// A length or an angle with the side of 0 that it stays on for all sizes that the source accepts,
    /// or nothing when the source does not say that it stays on one
    pub fn sided(&self, formula: &Formula) -> Option<Sided> {
        let side = self.range(formula).side()?;
        let size = match side {
            Side::Above => formula.clone(),
            Side::Below => formula.clone().negated(),
        };
        Some(Sided { side, size })
    }

    /// Notes bounds that a formula never leaves, as the source refuses an edit that would do that.
    /// Gives false and notes nothing when it is out of them now
    pub fn declare(&mut self, formula: Formula, bounds: Range) -> Result<bool> {
        let value = self.amount_now(&formula)?.value;
        if !bounds.holds(value) {
            return Ok(false);
        }
        if formula.is_fixed() {
            return Ok(true);
        }
        if let Some((id, times)) = formula.times_a_size()? {
            let own = &mut self.sizes[id.0];
            own.range = own.range.and(bounds * Range::point(1.0 / times));
        }
        self.meanings.note(&formula, bounds);
        // each size comes after those that it follows
        for place in 0..self.sizes.len() {
            if !self.sizes[place].formula.is_fixed() {
                let range = self.range(&self.sizes[place].formula);
                self.sizes[place].range = self.sizes[place].range.and(range);
            }
        }
        Ok(true)
    }

    fn check_domain(&self, formula: &Formula) -> Result<()> {
        if self.use_as == Use::Replay {
            return Ok(());
        }
        domain::check(formula, self)
    }

    /// All sizes
    pub fn sizes(&self) -> impl Iterator<Item = (SizeId, &NamedSize)> {
        self.sizes.iter().enumerate().map(|(i, s)| (SizeId(i), s))
    }

    /// The size with a name
    pub fn find(&self, name: &str) -> Option<SizeId> {
        self.sizes()
            .find(|(_, s)| s.name() == name)
            .map(|(id, _)| id)
    }

    /// The named size with an id
    pub fn named(&self, id: SizeId) -> &NamedSize {
        &self.sizes[id.0]
    }

    /// A size as a length above 0
    pub fn length(&self, id: SizeId) -> Result<Size> {
        let NamedSize {
            name, value, kind, ..
        } = self.named(id);
        ensure!(*kind == Kind::Length, "{name} is no length");
        ensure!(*value > 0.0, "{name} is 0, and a length is needed");
        Size::new(*value)
    }

    /// A size as an angle in degrees between 0 and half a turn
    pub fn angle(&self, id: SizeId) -> Result<f64> {
        let NamedSize {
            name, value, kind, ..
        } = self.named(id);
        ensure!(*kind == Kind::Angle, "{name} is no angle");
        ensure!(
            *value > 0.0 && *value < 180.0,
            "{name} is no angle between two lines"
        );
        Ok(*value)
    }

    /// The root of a plain number or of an area
    pub fn root(&self, of: Formula) -> Result<Formula> {
        of.root(&|id| (self.sizes[id.0].value, self.sizes[id.0].kind))
    }

    /// How a size is computed, in the words that a person would type
    pub fn equation(&self, id: SizeId) -> String {
        self.words(&self.named(id).formula)
    }

    /// A formula in the words that a person would type
    pub fn words(&self, formula: &Formula) -> String {
        formula.text(&|id| self.sizes[id.0].name().to_owned())
    }

    /// The sketch with an id
    pub fn sketch_of(&self, id: SketchId) -> &Sketch {
        &self.sketches[id.0]
    }

    /// The sketch of a body
    pub fn sketch_of_body(&self, id: BodyId) -> &Sketch {
        self.sketch_of(self.bodies[id.0].0)
    }

    /// The levels in mm between which the extrusion of a body goes now
    pub fn levels(&self, id: BodyId) -> Result<[f64; 2]> {
        let Growth::Upward { start, height } = &self.bodies[id.0].1 else {
            bail!("a revolved body has no upright edges");
        };
        let low = start.as_ref().map_or(0.0, Stated::value);
        Ok([low, low + self.length(*height)?.mm()])
    }

    /// All bodies
    pub fn bodies(&self) -> impl ExactSizeIterator<Item = BodyId> {
        (0..self.bodies.len()).map(BodyId)
    }

    /// Whether a step uses a body up
    pub fn is_used_up(&self, id: BodyId) -> bool {
        let mut steps = self.items.iter().map(|entry| &entry.step);
        steps.any(|step| matches!(step, Step::Combine { tool, .. } if *tool == id))
    }

    /// The sketches, extrusions and revolutions, which come first
    pub fn base(&self) -> impl Iterator<Item = &Step> + Clone {
        self.base.iter().map(|entry| &entry.step)
    }

    /// The steps that change a body, each with where it comes from
    pub fn items(&self) -> impl Iterator<Item = (&Step, Source)> + Clone {
        self.items.iter().map(|entry| (&entry.step, entry.source))
    }

    /// The timeline
    pub fn steps(&self) -> impl Iterator<Item = &Step> + Clone {
        self.entries().map(|entry| &entry.step)
    }

    /// The formulas of all sizes and steps, which the file writes as equations, with the name of the
    /// size or step
    pub fn equations(&self) -> impl Iterator<Item = (String, &Formula)> {
        let sizes = self
            .sizes
            .iter()
            .map(|s| (s.name().to_owned(), s.formula()));
        let steps = self
            .steps()
            .enumerate()
            .flat_map(|(i, step)| step.stated().map(move |own| (step_name(i), own.formula())));
        sizes.chain(steps)
    }

    /// Where each step comes from
    pub fn sources(&self) -> impl Iterator<Item = Source> {
        self.entries().map(|entry| entry.source)
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> + Clone {
        self.base.iter().chain(&self.items)
    }

    fn check_rules(&self, sketch: &Sketch) -> Result<()> {
        for rule in &sketch.rules {
            match (rule, rule.size()) {
                (Rule::Angle(..), Some(size)) => drop(self.angle(size)?),
                (_, Some(size)) => drop(self.length(size)?),
                (_, None) => {}
            }
        }
        Ok(())
    }
}
