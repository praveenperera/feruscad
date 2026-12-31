//! Curved outlines, composite wires, list booleans and split seams.
//!
//! Every shape here is a [`SurfaceSolid`](super::SurfaceSolid) recipe. The types with private
//! fields check their structure when they are made, so a rebuild only meets bad numbers.
use super::*;
pub use crate::parametric::formula::printer::{FitClass, PlannedPrinter, PrinterDerived};
use crate::parametric::{
    Boolean, CardinalAxis, FormulaError, PlannedDirection, PlannedPart, Rebuilt,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Most cuts through one part, as in the SDK.
pub const MAX_SEAMS: usize = 20;
const MAX_JOINTS: usize = 100;

/// Why the pieces of a recipe do not fit together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum RecipeFault {
    /// Nothing follows the start of an outline.
    #[error("an outline needs at least one stroke after its start")]
    EmptyOutline,
    /// The first stroke continues or rounds a stroke that is not there.
    #[error("a tangent arc or a rounded corner needs a stroke before it")]
    NoStrokeBefore,
    /// A wire without strokes, or a stroke with fewer than two points.
    #[error("a wire needs at least one stroke, and each line or curve two points")]
    ShortWire,
    /// Too few outlines for a sweep or a loft.
    #[error("a sweep between outlines and a loft of wires need at least two of them")]
    TooFewSections,
    /// Rows of different lengths, or too few of them.
    #[error("control rings need at least two rows of the same three or more points")]
    UnevenGrid,
    /// A degree outside of what the kernel takes.
    #[error("the degree of a control surface goes from 1 to 9")]
    Degree,
    /// A boolean without tools.
    #[error("a list of tools needs at least one of them")]
    NoTools,
    /// A choice without options.
    #[error("a choice between joints needs at least one option")]
    NoOptions,
    /// A split without seams, or with too many of them.
    #[error("a split part has 1 to {MAX_SEAMS} seams")]
    SeamCount,
    /// A run in millimetres has no share of a path without a length.
    #[error("a sweep path of no length has no shares")]
    NoLength,
}

fn mapped<F, R, E, const N: usize>(
    own: &[F; N],
    f: &impl Fn(&F) -> Result<R, E>,
) -> Result<[R; N], E> {
    let all: Vec<R> = own.iter().map(f).collect::<Result<_, _>>()?;
    Ok(all
        .try_into()
        .unwrap_or_else(|_| unreachable!("the count stays the same")))
}

/// One stroke of the pen from where the last one ended.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PathStroke<F> {
    /// A straight line to a point.
    Line([F; 2]),
    /// A circular arc through a point to another.
    Arc {
        /// On the way.
        through: [F; 2],
        /// Where it ends.
        to: [F; 2],
    },
    /// A circular arc that goes on in the direction of the pen.
    TangentArc([F; 2]),
    /// A cubic Bezier curve.
    Curve {
        /// The control point that it leaves toward.
        leave: [F; 2],
        /// The control point that it arrives from.
        arrive: [F; 2],
        /// Where it ends.
        to: [F; 2],
    },
    /// Round the corner between the last two strokes with this radius.
    Round(F),
}

impl<F> PathStroke<F> {
    /// Convert every size without changing the kind of the stroke.
    pub fn try_map<R, E>(&self, f: impl Fn(&F) -> Result<R, E>) -> Result<PathStroke<R>, E> {
        Ok(match self {
            Self::Line(to) => PathStroke::Line(mapped(to, &f)?),
            Self::Arc { through, to } => PathStroke::Arc {
                through: mapped(through, &f)?,
                to: mapped(to, &f)?,
            },
            Self::TangentArc(to) => PathStroke::TangentArc(mapped(to, &f)?),
            Self::Curve { leave, arrive, to } => PathStroke::Curve {
                leave: mapped(leave, &f)?,
                arrive: mapped(arrive, &f)?,
                to: mapped(to, &f)?,
            },
            Self::Round(radius) => PathStroke::Round(f(radius)?),
        })
    }
}

impl PathStroke<Formula> {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let points: Vec<&[Formula; 2]> = match self {
            Self::Line(to) | Self::TangentArc(to) => vec![to],
            Self::Arc { through, to } => vec![through, to],
            Self::Curve { leave, arrive, to } => vec![leave, arrive, to],
            Self::Round(radius) => return vec![Sized::positive("radius", radius)],
        };
        points
            .into_iter()
            .flat_map(|p| lengths("outline", p))
            .collect()
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Line(to) | Self::TangentArc(to) => to.iter_mut().collect(),
            Self::Arc { through, to } => through.iter_mut().chain(to).collect(),
            Self::Curve { leave, arrive, to } => leave.iter_mut().chain(arrive).chain(to).collect(),
            Self::Round(radius) => vec![radius],
        }
    }
}

/// A closed outline of lines, arcs and Bezier curves.
///
/// A straight line goes back to the start unless the last stroke ends there.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvedOutline {
    start: [Formula; 2],
    strokes: Vec<PathStroke<Formula>>,
}

impl CurvedOutline {
    /// Strokes from a start in drawing order.
    pub fn new(
        start: [Formula; 2],
        strokes: Vec<PathStroke<Formula>>,
    ) -> Result<Self, RecipeFault> {
        match strokes.first() {
            None => Err(RecipeFault::EmptyOutline),
            Some(PathStroke::TangentArc(_) | PathStroke::Round(_)) => {
                Err(RecipeFault::NoStrokeBefore)
            }
            Some(_) => Ok(Self { start, strokes }),
        }
    }
    /// Where the pen starts.
    pub fn start(&self) -> &[Formula; 2] {
        &self.start
    }
    /// Its strokes in drawing order.
    pub fn strokes(&self) -> &[PathStroke<Formula>] {
        &self.strokes
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all: Vec<_> = lengths("outline", &self.start).collect();
        all.extend(self.strokes.iter().flat_map(PathStroke::sizes));
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all: Vec<_> = self.start.iter_mut().collect();
        all.extend(self.strokes.iter_mut().flat_map(PathStroke::formulas_mut));
        all
    }
}

/// The outline of a sweep stop.
#[derive(Clone, Debug, PartialEq)]
pub enum SweepOutline {
    /// A solved sketch, which may have holes.
    Sketch(PlannedSketch),
    /// Lines, arcs and Bezier curves.
    Curved(CurvedOutline),
}

/// A part of a wire in space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireStroke<F, D> {
    /// Straight lines from point to point.
    Lines(Vec<[F; 3]>),
    /// A smooth curve through all points.
    Through(Vec<[F; 3]>),
    /// A circular arc from the first point through the second to the third.
    Arc([[F; 3]; 3]),
    /// A circular arc that leaves its start in a direction.
    TangentArc {
        /// Its start.
        from: [F; 3],
        /// The direction at the start.
        leave: D,
        /// Its end.
        to: [F; 3],
    },
}

impl<F, D> WireStroke<F, D> {
    /// Convert all sizes and directions without changing the kind of the stroke.
    pub fn try_map<R, S, E>(
        &self,
        f: impl Fn(&F) -> Result<R, E>,
        d: impl Fn(&D) -> Result<S, E>,
    ) -> Result<WireStroke<R, S>, E> {
        let row = |points: &[[F; 3]]| {
            points
                .iter()
                .map(|p| mapped(p, &f))
                .collect::<Result<_, _>>()
        };
        Ok(match self {
            Self::Lines(points) => WireStroke::Lines(row(points)?),
            Self::Through(points) => WireStroke::Through(row(points)?),
            Self::Arc(points) => WireStroke::Arc(mapped(points, &|p| mapped(p, &f))?),
            Self::TangentArc { from, leave, to } => WireStroke::TangentArc {
                from: mapped(from, &f)?,
                leave: d(leave)?,
                to: mapped(to, &f)?,
            },
        })
    }
}

type PlannedStroke = WireStroke<Formula, PlannedDirection>;

/// Strokes that meet end to end, in any order.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositeWire(Vec<PlannedStroke>);

impl CompositeWire {
    /// One wire from strokes that meet.
    pub fn new(strokes: Vec<PlannedStroke>) -> Result<Self, RecipeFault> {
        let short = |s: &PlannedStroke| matches!(s, WireStroke::Lines(p) | WireStroke::Through(p) if p.len() < 2);
        if strokes.is_empty() || strokes.iter().any(short) {
            return Err(RecipeFault::ShortWire);
        }
        Ok(Self(strokes))
    }
    /// Its strokes in authored order.
    pub fn strokes(&self) -> &[PlannedStroke] {
        &self.0
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = vec![];
        for stroke in &self.0 {
            match stroke {
                WireStroke::Lines(p) | WireStroke::Through(p) => {
                    all.extend(lengths("wire", p.as_flattened()))
                }
                WireStroke::Arc(p) => all.extend(lengths("wire", p.as_flattened())),
                WireStroke::TangentArc { from, leave, to } => {
                    all.extend(lengths("wire", from));
                    all.extend(leave.sizes());
                    all.extend(lengths("wire", to));
                }
            }
        }
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        for stroke in &mut self.0 {
            match stroke {
                WireStroke::Lines(p) | WireStroke::Through(p) => all.extend(p.as_flattened_mut()),
                WireStroke::Arc(p) => all.extend(p.as_flattened_mut()),
                WireStroke::TangentArc { from, leave, to } => {
                    all.extend(from);
                    all.extend(leave.formulas_mut());
                    all.extend(to);
                }
            }
        }
        all
    }
}

/// An outline at a place along a sweep.
///
/// The place is `share + run / length of the path`, so a collar can keep its length in millimetres
/// although no formula gives the length of a bent path.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepStation {
    /// Share of the way, from 0 to 1.
    pub share: Formula,
    /// Signed length along the path from that share.
    pub run: Formula,
    /// The outline there.
    pub outline: SweepOutline,
}

/// How outlines change from stop to stop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StationChange<F> {
    /// On smooth curves that may swing past the outlines by the bulge, or by the kernel default.
    Smooth(Option<F>),
    /// Straight, with a crease at each stop.
    Straight,
    /// Slowly near every stop.
    Eased,
}

/// What a sweep leaves of the inside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StationWall<F> {
    /// All of it.
    Solid,
    /// A wall inside the outline.
    Inside(F),
    /// A wall around the outline.
    Outside(F),
}

/// Outlines that change on the way along a composite wire.
#[derive(Clone, Debug, PartialEq)]
pub struct StationSweep {
    stations: Vec<SweepStation>,
    /// The way of the sketch origin.
    pub path: CompositeWire,
    /// Between the stops.
    pub change: StationChange<Formula>,
    /// Where sketch y points at the start, which is +Z without a direction.
    pub up: Option<PlannedDirection>,
    /// The wall that stays.
    pub wall: StationWall<Formula>,
}

impl StationSweep {
    /// A solid sweep on smooth curves, which the public fields change.
    pub fn new(stations: Vec<SweepStation>, path: CompositeWire) -> Result<Self, RecipeFault> {
        if stations.len() < 2 {
            return Err(RecipeFault::TooFewSections);
        }
        Ok(Self {
            stations,
            path,
            change: StationChange::Smooth(None),
            up: None,
            wall: StationWall::Solid,
        })
    }
    /// The outlines in the order of the way.
    pub fn stations(&self) -> &[SweepStation] {
        &self.stations
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = self.path.sizes();
        for station in &self.stations {
            all.extend(numbers("share", std::slice::from_ref(&station.share)));
            all.push(Sized::length("run", &station.run));
            match &station.outline {
                SweepOutline::Sketch(s) => all.extend(s.sizes()),
                SweepOutline::Curved(c) => all.extend(c.sizes()),
            }
        }
        if let StationChange::Smooth(Some(bulge)) = &self.change {
            all.push(Sized::length("bulge", bulge));
        }
        all.extend(self.up.iter().flat_map(PlannedDirection::sizes));
        if let StationWall::Inside(wall) | StationWall::Outside(wall) = &self.wall {
            all.push(Sized::positive("wall", wall));
        }
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.path.formulas_mut();
        for station in &mut self.stations {
            all.extend([&mut station.share, &mut station.run]);
            match &mut station.outline {
                SweepOutline::Sketch(s) => all.extend(s.formulas_mut()),
                SweepOutline::Curved(c) => all.extend(c.formulas_mut()),
            }
        }
        if let StationChange::Smooth(Some(bulge)) = &mut self.change {
            all.push(bulge);
        }
        all.extend(self.up.iter_mut().flat_map(PlannedDirection::formulas_mut));
        if let StationWall::Inside(wall) | StationWall::Outside(wall) = &mut self.wall {
            all.push(wall);
        }
        all
    }
}

/// A smooth surface through closed wires, filled between its first and last one.
#[derive(Clone, Debug, PartialEq)]
pub struct WireLoft(Vec<CompositeWire>);

impl WireLoft {
    /// Wires in the order of the loft.
    pub fn new(wires: Vec<CompositeWire>) -> Result<Self, RecipeFault> {
        if wires.len() < 2 {
            return Err(RecipeFault::TooFewSections);
        }
        Ok(Self(wires))
    }
    /// The outlines in order.
    pub fn wires(&self) -> &[CompositeWire] {
        &self.0
    }
}

/// Closed rows of control points of a NURBS surface, with flat lids on the first and last row.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlRings {
    rows: Vec<Vec<[Formula; 3]>>,
    along: u8,
    up: u8,
}

impl ControlRings {
    /// Rows of the same number of points with the degrees within a row and from row to row.
    pub fn new(rows: Vec<Vec<[Formula; 3]>>, along: u8, up: u8) -> Result<Self, RecipeFault> {
        let width = rows.first().map_or(0, Vec::len);
        if rows.len() < 2 || width < 3 || rows.iter().any(|row| row.len() != width) {
            return Err(RecipeFault::UnevenGrid);
        }
        if ![along, up].iter().all(|degree| (1..=9).contains(degree)) {
            return Err(RecipeFault::Degree);
        }
        Ok(Self { rows, along, up })
    }
    /// Control points row by row.
    pub fn rows(&self) -> &[Vec<[Formula; 3]>] {
        &self.rows
    }
    /// The degrees within a row and from row to row.
    pub fn degrees(&self) -> [u8; 2] {
        [self.along, self.up]
    }
}

/// What a list of tools does to the first solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListBoolean {
    /// Join all of them.
    Join,
    /// Cut all of them out.
    Cut,
}

impl From<ListBoolean> for Boolean {
    fn from(own: ListBoolean) -> Self {
        match own {
            ListBoolean::Join => Self::Join,
            ListBoolean::Cut => Self::Cut,
        }
    }
}

/// Many tools in one step. A chain of single booleans would exceed the nesting limit.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolList {
    base: SurfaceSolid,
    op: ListBoolean,
    tools: Vec<SurfaceSolid>,
}

impl ToolList {
    /// Apply at least one tool to the base.
    pub fn new(
        base: SurfaceSolid,
        op: ListBoolean,
        tools: Vec<SurfaceSolid>,
    ) -> Result<Self, RecipeFault> {
        if tools.is_empty() {
            return Err(RecipeFault::NoTools);
        }
        Ok(Self { base, op, tools })
    }
    /// The solid that the tools change.
    pub fn base(&self) -> &SurfaceSolid {
        &self.base
    }
    /// What the tools do.
    pub fn op(&self) -> ListBoolean {
        self.op
    }
    /// Tools in authored order.
    pub fn tools(&self) -> &[SurfaceSolid] {
        &self.tools
    }
}

/// One of several options, named by a formula that gives its index from 0.
///
/// A lookup table of an authored choice makes a good index, since the edit of the choice then
/// moves the index as well.
#[derive(Clone, Debug, PartialEq)]
pub struct Picked<T> {
    /// Index of the option.
    pub index: Formula,
    options: Vec<T>,
}

impl<T> Picked<T> {
    /// Options in index order.
    pub fn new(index: Formula, options: Vec<T>) -> Result<Self, RecipeFault> {
        if options.is_empty() {
            return Err(RecipeFault::NoOptions);
        }
        Ok(Self { index, options })
    }
    /// The only option there is.
    pub fn always(option: T) -> Self {
        Self {
            index: Formula::number(0.),
            options: vec![option],
        }
    }
    /// All options in index order.
    pub fn options(&self) -> &[T] {
        &self.options
    }
    fn chosen(&self, p: &Parameters) -> Result<&T, SplitFault> {
        let last = i32::try_from(self.options.len() - 1).unwrap_or(i32::MAX);
        let index = p.integer(&self.index, 0..=last)?;
        Ok(&self.options[index as usize])
    }
}

/// What lines up both sides of a seam. The sizes are those of the SDK joints.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[expect(missing_docs, reason = "the sizes follow the SDK")]
pub enum SeamJoint<F, D> {
    /// Flat faces for glue.
    Flat,
    /// Round pins square to the cut.
    Pins {
        diameter: F,
        depth: F,
        count: F,
        wall: F,
        gap: FitClass,
        upright_holes: bool,
        fixed: bool,
    },
    /// Tails that slide in along the cut.
    Dovetails {
        slide: D,
        width: F,
        depth: F,
        count: F,
        wall: F,
        gap: FitClass,
    },
}

impl<F, D> SeamJoint<F, D> {
    /// Convert all sizes and directions without changing the kind of the joint.
    pub fn try_map<R, S, E>(
        &self,
        f: impl Fn(&F) -> Result<R, E>,
        d: impl Fn(&D) -> Result<S, E>,
    ) -> Result<SeamJoint<R, S>, E> {
        Ok(match self {
            Self::Flat => SeamJoint::Flat,
            Self::Pins {
                diameter,
                depth,
                count,
                wall,
                gap,
                upright_holes,
                fixed,
            } => SeamJoint::Pins {
                diameter: f(diameter)?,
                depth: f(depth)?,
                count: f(count)?,
                wall: f(wall)?,
                gap: *gap,
                upright_holes: *upright_holes,
                fixed: *fixed,
            },
            Self::Dovetails {
                slide,
                width,
                depth,
                count,
                wall,
                gap,
            } => SeamJoint::Dovetails {
                slide: d(slide)?,
                width: f(width)?,
                depth: f(depth)?,
                count: f(count)?,
                wall: f(wall)?,
                gap: *gap,
            },
        })
    }

    /// How much longer than its share of the length the joint makes a piece, if it does.
    pub fn reach(&self) -> Option<&F> {
        match self {
            Self::Dovetails { depth, .. }
            | Self::Pins {
                depth, fixed: true, ..
            } => Some(depth),
            _ => None,
        }
    }
}

/// A joint whose sizes follow parameters.
pub type PlannedJoint = SeamJoint<Formula, PlannedDirection>;
/// A joint with the sizes of now.
pub type ResolvedJoint = SeamJoint<f64, Direction>;

impl PlannedJoint {
    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Flat => vec![],
            Self::Pins {
                diameter: across,
                depth,
                count,
                wall,
                ..
            }
            | Self::Dovetails {
                width: across,
                depth,
                count,
                wall,
                ..
            } => {
                let mut all = vec![
                    Sized::positive("joint size", across),
                    Sized::positive("joint depth", depth),
                    Sized::positive("joint wall", wall),
                ];
                all.extend(numbers("joint count", std::slice::from_ref(count)));
                if let Self::Dovetails { slide, .. } = self {
                    all.extend(slide.sizes());
                }
                all
            }
        }
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Flat => vec![],
            Self::Pins {
                diameter,
                depth,
                count,
                wall,
                ..
            } => vec![diameter, depth, count, wall],
            Self::Dovetails {
                slide,
                width,
                depth,
                count,
                wall,
                ..
            } => {
                let mut all = slide.formulas_mut();
                all.extend([width, depth, count, wall]);
                all
            }
        }
    }
    fn resolved(&self, p: &Parameters) -> Result<ResolvedJoint, SplitFault> {
        let joint = self.try_map(
            |f| Ok::<_, SplitFault>(p.value_of(f)?.value),
            |d| Ok(d.resolve(p)?),
        )?;
        let (SeamJoint::Pins {
            diameter: across,
            depth,
            count,
            wall,
            ..
        }
        | SeamJoint::Dovetails {
            width: across,
            depth,
            count,
            wall,
            ..
        }) = &joint
        else {
            return Ok(joint);
        };
        if ![across, depth]
            .iter()
            .all(|size| (1.0..=1000.).contains(*size))
        {
            return Err(SplitFault::Seams(
                "the sizes of a joint go from 1 to 1000 mm",
            ));
        }
        if !(0.1..=1000.).contains(wall) {
            return Err(SplitFault::Seams(
                "the wall around a joint goes from 0.1 to 1000 mm",
            ));
        }
        if count.fract() != 0. || !(1.0..=MAX_JOINTS as f64).contains(count) {
            return Err(SplitFault::Seams("a joint has 1 to 100 at each place"));
        }
        Ok(joint)
    }
}

/// A plane that cuts a part in two, with its joint.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSeam {
    /// The piece in front of it goes on behind it.
    pub plane: PlannedPlane,
    /// What lines both sides up.
    pub joint: Picked<PlannedJoint>,
}

/// The motion of a seam from the start to the end of a part.
#[derive(Clone, Debug, PartialEq)]
pub enum SeamSpan {
    /// Around a world axis through the origin.
    Turned {
        /// Signed axis.
        axis: CardinalAxis,
        /// Angles at the start and at the end.
        angles: [Formula; 2],
    },
    /// Along a line.
    Shifted([[Formula; 3]; 2]),
}

/// Where a part is cut.
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedSeams {
    /// One after the other.
    Listed(Vec<PlannedSeam>),
    /// Cuts into a number of pieces that all take the same share of a span.
    Even {
        /// How many pieces, which is one more than the seams. A part in one piece is not cut.
        pieces: Formula,
        /// The seam before its motion.
        seam: Box<PlannedSeam>,
        /// From the start to the end of the part.
        span: Box<SeamSpan>,
    },
}

/// Seams of a part that is cut into pieces for the bed.
///
/// The solid of the part stays whole, as in the SDK before a design cuts it for its printer. The
/// seams of a rebuild say where, see [`Rebuilt::split`].
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSplit {
    seams: PlannedSeams,
    /// Longest unsupported reach for each choice, where the model sets one.
    pub most_reach: Option<Picked<Option<Formula>>>,
}

/// A seam with the numbers of now.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSeam {
    /// The cut in part coordinates.
    pub plane: Plane,
    /// Its joint.
    pub joint: ResolvedJoint,
}

/// All seams of a rebuilt part.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSplit {
    /// From the outside in, as the last one goes together first.
    pub seams: Vec<ResolvedSeam>,
    /// Longest unsupported reach, if the model sets it for the current choice.
    pub most_reach: Option<f64>,
}

/// Why the seams have no places.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum SplitFault {
    /// A size without a value.
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// A plane or direction that the kernel refuses.
    #[error(transparent)]
    Shape(#[from] k::ShapeError),
    /// A joint or a number of pieces outside of its range.
    #[error("{0}")]
    Seams(&'static str),
}

impl From<crate::parametric::frame::FrameError> for SplitFault {
    fn from(own: crate::parametric::frame::FrameError) -> Self {
        use crate::parametric::frame::FrameError;
        match own {
            FrameError::Formula(why) => Self::Formula(why),
            FrameError::Shape(why) => Self::Shape(why),
        }
    }
}

impl SeamSpan {
    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Turned { angles, .. } => {
                angles.iter().map(|a| Sized::angle("angle", a)).collect()
            }
            Self::Shifted(ends) => lengths("shift", ends.as_flattened()).collect(),
        }
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Turned { angles, .. } => angles.iter_mut().collect(),
            Self::Shifted(ends) => ends.as_flattened_mut().iter_mut().collect(),
        }
    }
    fn at(&self, share: f64, p: &Parameters) -> Result<Affine, SplitFault> {
        let between = |a: &Formula, b: &Formula| -> Result<f64, SplitFault> {
            let (a, b) = (p.value_of(a)?.value, p.value_of(b)?.value);
            Ok(a + (b - a) * share)
        };
        Ok(match self {
            Self::Turned {
                axis,
                angles: [a, b],
            } => Affine::turn(
                between(a, b)?,
                Axis {
                    direction: axis.direction(),
                    ..Default::default()
                },
            ),
            Self::Shifted([[ax, ay, az], [bx, by, bz]]) => {
                Affine::shift(v3(between(ax, bx)?, between(ay, by)?, between(az, bz)?))
            }
        })
    }
}

impl PlannedSeam {
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = self.plane.sizes();
        all.extend(numbers("joint", std::slice::from_ref(&self.joint.index)));
        all.extend(self.joint.options.iter().flat_map(PlannedJoint::sizes));
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.plane.formulas_mut();
        all.push(&mut self.joint.index);
        all.extend(
            self.joint
                .options
                .iter_mut()
                .flat_map(PlannedJoint::formulas_mut),
        );
        all
    }
    fn resolved(&self, p: &Parameters) -> Result<ResolvedSeam, SplitFault> {
        Ok(ResolvedSeam {
            plane: self.plane.resolve(p)?,
            joint: self.joint.chosen(p)?.resolved(p)?,
        })
    }
}

impl PlannedSplit {
    /// Seams without a reach of their own.
    pub fn new(seams: PlannedSeams) -> Result<Self, RecipeFault> {
        if let PlannedSeams::Listed(all) = &seams
            && !(1..=MAX_SEAMS).contains(&all.len())
        {
            return Err(RecipeFault::SeamCount);
        }
        Ok(Self {
            seams,
            most_reach: None,
        })
    }
    /// Where the part is cut.
    pub fn seams(&self) -> &PlannedSeams {
        &self.seams
    }

    /// Pin fits needed by numbered walls across all choices. Dovetail walls cannot be replayed.
    pub fn pin_fits(&self) -> Option<Vec<(FitClass, bool)>> {
        let seams = match self.seams() {
            PlannedSeams::Listed(all) => all.as_slice(),
            PlannedSeams::Even { seam, .. } => std::slice::from_ref(seam.as_ref()),
        };
        let mut fits = Vec::new();
        for joint in seams.iter().flat_map(|seam| seam.joint.options()) {
            match joint {
                SeamJoint::Flat => {}
                SeamJoint::Dovetails { .. } => return None,
                SeamJoint::Pins {
                    gap, upright_holes, ..
                } => {
                    let fit = (*gap, *upright_holes);
                    if !fits.contains(&fit) {
                        fits.push(fit);
                    }
                }
            }
        }
        Some(fits)
    }
    fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = match &self.seams {
            PlannedSeams::Listed(all) => all.iter().flat_map(PlannedSeam::sizes).collect(),
            PlannedSeams::Even { pieces, seam, span } => {
                let mut all = seam.sizes();
                all.extend(numbers("pieces", std::slice::from_ref(pieces)));
                all.extend(span.sizes());
                all
            }
        };
        if let Some(reach) = &self.most_reach {
            all.extend(numbers("most_reach", std::slice::from_ref(&reach.index)));
            let limits = reach.options.iter().flatten();
            all.extend(limits.map(|f| Sized::length("most_reach", f)));
        }
        all
    }
    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = match &mut self.seams {
            PlannedSeams::Listed(all) => {
                all.iter_mut().flat_map(PlannedSeam::formulas_mut).collect()
            }
            PlannedSeams::Even { pieces, seam, span } => {
                let mut all = seam.formulas_mut();
                all.push(pieces);
                all.extend(span.formulas_mut());
                all
            }
        };
        if let Some(reach) = &mut self.most_reach {
            all.push(&mut reach.index);
            all.extend(reach.options.iter_mut().flatten());
        }
        all
    }
    /// The seams for the current parameters.
    pub fn resolved(&self, p: &Parameters) -> Result<ResolvedSplit, SplitFault> {
        let seams = match &self.seams {
            PlannedSeams::Listed(all) => all
                .iter()
                .map(|s| s.resolved(p))
                .collect::<Result<_, _>>()?,
            PlannedSeams::Even { pieces, seam, span } => {
                let pieces = p.integer(pieces, 1..=MAX_SEAMS as i32 + 1)?;
                let seam = seam.resolved(p)?;
                (1..pieces)
                    .map(|i| {
                        let by = span.at(f64::from(i) / f64::from(pieces), p)?;
                        Ok(ResolvedSeam {
                            plane: seam.plane.moved(by)?,
                            joint: seam.joint.clone(),
                        })
                    })
                    .collect::<Result<_, SplitFault>>()?
            }
        };
        let most_reach = match &self.most_reach {
            Some(reach) => match reach.chosen(p)? {
                Some(f) => Some(p.value_of(f)?.value),
                None => None,
            },
            None => None,
        };
        if most_reach.is_some_and(|reach| reach < 0.) {
            return Err(SplitFault::Seams("the longest reach is not below zero"));
        }
        Ok(ResolvedSplit { seams, most_reach })
    }
}

impl PlannedPart {
    /// The seams of a part that is cut into pieces.
    pub fn planned_split(&self) -> Option<&PlannedSplit> {
        let (solid,) = self.wave2e_body()?.first.as_surface_solid()?;
        match solid.as_ref() {
            SurfaceSolid::Curved(curved) => match curved.as_ref() {
                CurvedSolid::Split { split, .. } => Some(split),
                _ => None,
            },
            _ => None,
        }
    }
}

impl SurfaceSolid {
    fn is_split(&self) -> bool {
        matches!(self, Self::Curved(own) if matches!(own.as_ref(), CurvedSolid::Split { .. }))
    }
    fn holds_split(&self) -> bool {
        self.children()
            .any(|child| child.is_split() || child.holds_split())
    }
}

impl PlannedPart {
    /// Refuses seams that [`Rebuilt::split`] would not find.
    pub(in crate::history::parametric) fn check_split(&self) -> Result<(), ModelError> {
        let is_alone = self.body_count() == 1;
        for (_, body) in self.recipes() {
            let Some((solid,)) = body.first.as_surface_solid() else {
                continue;
            };
            if solid.holds_split() || solid.is_split() && !is_alone {
                return Err(ModelError::InvalidShape {
                    feature: body.name.clone(),
                    why: "only the whole solid of a part with one body can have seams",
                });
            }
        }
        Ok(())
    }
}

impl Rebuilt {
    /// The seams of a part with the sizes of this rebuild, or nothing for a part without a split.
    pub fn split(&self, part: &Key) -> Result<Option<ResolvedSplit>, SplitFault> {
        let model = self.model();
        let part = model.parts().iter().find(|p| p.name == *part);
        part.and_then(PlannedPart::planned_split)
            .map(|split| split.resolved(model.parameters()))
            .transpose()
    }
}

/// Solids from curved outlines and composite wires, and edits that need whole lists.
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "fields follow the kernel operations")]
pub enum CurvedSolid {
    /// Turn an outline around an axis in its plane, given in sketch coordinates.
    Revolve {
        on: PlannedPlane,
        outline: CurvedOutline,
        axis_origin: [Formula; 2],
        axis_dir: [Formula; 2],
        angle: Formula,
    },
    /// A straight prism.
    Extrude {
        on: PlannedPlane,
        outline: CurvedOutline,
        height: Formula,
    },
    /// Outlines that change along a wire.
    Sweep(Box<StationSweep>),
    /// The solid inside a loft through closed wires.
    Loft(WireLoft),
    /// The solid inside rings of control points.
    Controls(ControlRings),
    /// The ridge of a thread, with the usual sizes of the kernel where one is left out.
    Ridge {
        radius: Formula,
        pitch: Formula,
        height: Formula,
        depth: Option<Formula>,
        half_width: Option<Formula>,
        crest: Formula,
        is_left: bool,
        is_inward: bool,
    },
    /// Many tools in one step.
    Tools(Box<ToolList>),
    /// Round or chamfer all edges that lie wholly in a box.
    FinishWithin {
        base: Box<SurfaceSolid>,
        corners: [[Formula; 3]; 2],
        finish: SurfaceFinish,
        size: Formula,
    },
    /// The whole solid of a part that seams cut into pieces.
    Split {
        whole: Box<SurfaceSolid>,
        split: Box<PlannedSplit>,
    },
}

impl CurvedSolid {
    pub(super) fn children(&self) -> Vec<&SurfaceSolid> {
        match self {
            Self::Tools(list) => std::iter::once(&list.base).chain(&list.tools).collect(),
            Self::FinishWithin { base, .. } => vec![base],
            Self::Split { whole, .. } => vec![whole],
            _ => vec![],
        }
    }

    pub(super) fn sketches(&self) -> Vec<&PlannedSketch> {
        let Self::Sweep(sweep) = self else {
            return vec![];
        };
        let own = sweep.stations.iter().filter_map(|s| match &s.outline {
            SweepOutline::Sketch(sketch) => Some(sketch),
            SweepOutline::Curved(_) => None,
        });
        own.collect()
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Revolve {
                on,
                outline,
                axis_origin,
                axis_dir,
                angle,
            } => {
                let mut all = on.formulas_mut();
                all.extend(outline.formulas_mut());
                all.extend(axis_origin);
                all.extend(axis_dir);
                all.push(angle);
                all
            }
            Self::Extrude {
                on,
                outline,
                height,
            } => {
                let mut all = on.formulas_mut();
                all.extend(outline.formulas_mut());
                all.push(height);
                all
            }
            Self::Sweep(sweep) => sweep.formulas_mut(),
            Self::Loft(loft) => loft
                .0
                .iter_mut()
                .flat_map(CompositeWire::formulas_mut)
                .collect(),
            Self::Controls(grid) => grid.rows.iter_mut().flatten().flatten().collect(),
            Self::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                ..
            } => {
                let mut all = vec![radius, pitch, height, crest];
                all.extend(depth);
                all.extend(half_width);
                all
            }
            Self::Tools(list) => {
                let mut all = list.base.formulas_mut();
                all.extend(list.tools.iter_mut().flat_map(SurfaceSolid::formulas_mut));
                all
            }
            Self::FinishWithin {
                base,
                corners,
                size,
                ..
            } => {
                let mut all = base.formulas_mut();
                all.extend(corners.as_flattened_mut());
                all.push(size);
                all
            }
            Self::Split { whole, split } => {
                let mut all = whole.formulas_mut();
                all.extend(split.formulas_mut());
                all
            }
        }
    }

    fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Revolve {
                on,
                outline,
                axis_origin,
                axis_dir,
                angle,
            } => {
                let mut all = on.sizes();
                all.extend(outline.sizes());
                all.extend(lengths("axis_origin", axis_origin));
                all.extend(numbers("axis_dir", axis_dir));
                all.push(Sized::angle("angle", angle));
                all
            }
            Self::Extrude {
                on,
                outline,
                height,
            } => {
                let mut all = on.sizes();
                all.extend(outline.sizes());
                all.push(Sized::length("height", height));
                all
            }
            Self::Sweep(sweep) => sweep.sizes(),
            Self::Loft(loft) => loft.0.iter().flat_map(CompositeWire::sizes).collect(),
            Self::Controls(grid) => {
                let rows = grid.rows.iter();
                rows.flat_map(|row| lengths("control", row.as_flattened()))
                    .collect()
            }
            Self::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                ..
            } => {
                let mut all = vec![
                    Sized::positive("radius", radius),
                    Sized::positive("pitch", pitch),
                    Sized::positive("height", height),
                    Sized::length("crest", crest),
                ];
                all.extend(depth.iter().map(|f| Sized::positive("depth", f)));
                all.extend(half_width.iter().map(|f| Sized::positive("half_width", f)));
                all
            }
            Self::Tools(_) => vec![],
            Self::FinishWithin { corners, size, .. } => {
                let mut all: Vec<_> = lengths("corner", corners.as_flattened()).collect();
                all.push(Sized::positive("size", size));
                all
            }
            Self::Split { split, .. } => split.sizes(),
        }
    }

    pub(super) fn check(&self, model: &ModelParts, name: &Key) -> Result<(), ModelError> {
        model.check_sizes(name.as_str(), self.sizes())?;
        if let Self::Split { split, .. } = self {
            split.resolved(&model.parameters).map_err(|e| match e {
                SplitFault::Formula(why) => formula_error(name.as_str(), why),
                SplitFault::Seams(why) => ModelError::InvalidShape {
                    feature: name.clone(),
                    why,
                },
                SplitFault::Shape(_) => ModelError::InvalidShape {
                    feature: name.clone(),
                    why: "a seam needs a plane with a direction",
                },
            })?;
        }
        Ok(())
    }
}

impl Build<'_> {
    fn composite_wire(&self, wire: &CompositeWire) -> Result<Wire, RebuildError> {
        let strokes = wire
            .strokes()
            .iter()
            .map(|stroke| {
                let numbers = stroke.try_map(
                    |f| self.value(f),
                    |d| d.resolve(self.parameters).map_err(|e| self.step.frame(e)),
                )?;
                let at = |[x, y, z]: [f64; 3]| v3(x, y, z);
                match numbers {
                    WireStroke::Lines(p) => Wire::lines(&p.into_iter().map(at).collect::<Vec<_>>()),
                    WireStroke::Through(p) => {
                        Wire::through(&p.into_iter().map(at).collect::<Vec<_>>())
                    }
                    WireStroke::Arc([a, b, c]) => Wire::arc_through(at(a), at(b), at(c)),
                    WireStroke::TangentArc { from, leave, to } => {
                        Wire::tangent_arc(at(from), leave, at(to))
                    }
                }
                .map_err(self.step.shape())
            })
            .collect::<Result<Vec<_>, _>>()?;
        match strokes.as_slice() {
            [only] => Ok(only.clone()),
            all => Wire::joined(all).map_err(self.step.shape()),
        }
    }

    fn curved_outline(&self, outline: &CurvedOutline) -> Result<k::Profile, RebuildError> {
        let at = |[x, y]: [f64; 2]| v2(x, y);
        let mut path = k::Path::start(at(mapped(&outline.start, &|f| self.value(f))?))
            .map_err(self.step.shape())?;
        for stroke in &outline.strokes {
            match stroke.try_map(|f| self.value(f))? {
                PathStroke::Line(to) => path.line_to(at(to)),
                PathStroke::Arc { through, to } => path.arc_through(at(through), at(to)),
                PathStroke::TangentArc(to) => path.tangent_arc_to(at(to)),
                PathStroke::Curve { leave, arrive, to } => {
                    path.cubic_to(at(leave), at(arrive), at(to))
                }
                PathStroke::Round(radius) => path.cut_corner(k::CornerCut::Round(radius)),
            }
            .map_err(self.step.shape())?;
        }
        path.close()
            .and_then(k::Profile::new)
            .map_err(self.step.shape())
    }

    fn curved_sheet(
        &self,
        on: &PlannedPlane,
        outline: &CurvedOutline,
    ) -> Result<k::Sheet, RebuildError> {
        let drawing: k::Drawing = self.curved_outline(outline)?.into();
        Ok(drawing.on(self.plane(on)?))
    }

    fn station_sweep(
        &self,
        sweep: &StationSweep,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let path = self.composite_wire(&sweep.path)?;
        let length = path.length();
        if length <= 0. {
            return Err(self.failure(RecipeFault::NoLength));
        }
        let mut stops = Vec::with_capacity(sweep.stations.len());
        for station in &sweep.stations {
            let profile = match &station.outline {
                SweepOutline::Sketch(sketch) => {
                    self.profile(&self.sheet(&PlannedPlane::xy(), sketch, states)?)?
                }
                SweepOutline::Curved(outline) => self.curved_outline(outline)?,
            };
            stops.push(k::SweepStop {
                at: self.value(&station.share)? + self.value(&station.run)? / length,
                profile,
            });
        }
        let change = match &sweep.change {
            StationChange::Smooth(None) => k::SweepChange::SMOOTH,
            StationChange::Smooth(Some(bulge)) => k::SweepChange::Smooth {
                bulge: self.value(bulge)?,
            },
            StationChange::Straight => k::SweepChange::Straight,
            StationChange::Eased => k::SweepChange::Eased,
        };
        let mut options = k::SweepOptions {
            wall: match &sweep.wall {
                StationWall::Solid => k::SweepWall::Solid,
                StationWall::Inside(wall) => k::SweepWall::Inside(self.value(wall)?),
                StationWall::Outside(wall) => k::SweepWall::Outside(self.value(wall)?),
            },
            ..Default::default()
        };
        if let Some(up) = &sweep.up {
            options.up = up
                .resolve(self.parameters)
                .map_err(|e| self.step.frame(e))?;
        }
        k::sweep_between(&stops, &path, change, &options).map_err(|e| self.failure(e))
    }

    pub(super) fn curved_solid(
        &self,
        body: &CurvedSolid,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let t = Tolerance::STANDARD;
        match body {
            CurvedSolid::Revolve {
                on,
                outline,
                axis_origin,
                axis_dir,
                angle,
            } => {
                let sheet = self.curved_sheet(on, outline)?;
                let at = |p: &[Formula; 2]| -> Result<_, RebuildError> {
                    Ok(v2(self.value(&p[0])?, self.value(&p[1])?))
                };
                let plane = sheet.plane();
                let through = plane.to_world(at(axis_origin)?);
                let along = plane.to_world(at(axis_dir)?) - plane.origin();
                let axis = Axis {
                    through,
                    direction: Direction::new(along).map_err(self.step.shape())?,
                };
                sheet
                    .revolve(axis, self.value(angle)?, t)
                    .map_err(self.step.shape())
            }
            CurvedSolid::Extrude {
                on,
                outline,
                height,
            } => self
                .curved_sheet(on, outline)?
                .extrude(self.value(height)?, t)
                .map_err(self.step.shape()),
            CurvedSolid::Sweep(sweep) => self.station_sweep(sweep, states),
            CurvedSolid::Loft(loft) => {
                let wires = loft
                    .wires()
                    .iter()
                    .map(|w| self.composite_wire(w))
                    .collect::<Result<Vec<_>, _>>()?;
                k::FreeSurface::loft(&wires, &Default::default())
                    .and_then(|surface| surface.filled(t))
                    .map_err(|e| self.failure(e))
            }
            CurvedSolid::Controls(grid) => {
                let rows = grid
                    .rows
                    .iter()
                    .map(|row| row.iter().map(|p| self.point(p)).collect())
                    .collect::<Result<Vec<Vec<_>>, _>>()?;
                k::FreeSurface::from_controls(
                    &rows,
                    &k::ControlOptions {
                        degree_along: grid.along.into(),
                        degree_up: grid.up.into(),
                        ends: k::SurfaceOptions {
                            rows: k::LineEnds::Ring,
                            columns: k::LineEnds::Open,
                        },
                        ..Default::default()
                    },
                )
                .and_then(|surface| surface.filled(t))
                .map_err(|e| self.failure(e))
            }
            CurvedSolid::Ridge {
                radius,
                pitch,
                height,
                depth,
                half_width,
                crest,
                is_left,
                is_inward,
            } => {
                let optional = |f: &Option<Formula>| f.as_ref().map(|f| self.value(f)).transpose();
                k::thread_ridge(
                    self.value(radius)?,
                    self.value(pitch)?,
                    self.value(height)?,
                    &k::RidgeOptions {
                        depth: optional(depth)?,
                        half_width: optional(half_width)?,
                        crest: self.value(crest)?,
                        hand: if *is_left {
                            k::Hand::Left
                        } else {
                            k::Hand::Right
                        },
                        inward: *is_inward,
                        tolerance: t,
                    },
                )
                .map_err(|e| self.failure(e))
            }
            CurvedSolid::Tools(list) => {
                let base = self.surface_solid(&list.base, states)?;
                let mut tools = Vec::with_capacity(list.tools.len());
                for tool in &list.tools {
                    tools.push(self.surface_solid(tool, states)?);
                }
                match list.op {
                    ListBoolean::Cut => base.cut_all(&tools.iter().collect::<Vec<_>>()),
                    ListBoolean::Join => {
                        Solid::join_all(&std::iter::once(&base).chain(&tools).collect::<Vec<_>>())
                    }
                }
                .map_err(self.step.shape())
            }
            CurvedSolid::FinishWithin {
                base,
                corners: [low, high],
                finish,
                size,
            } => {
                let solid = self.surface_solid(base, states)?;
                let finder = k::EdgeFinder::new().within(self.point(low)?, self.point(high)?);
                let topology = solid.topology().map_err(|e| self.failure(e))?;
                let found = topology.find_edges(&finder).map_err(|e| self.failure(e))?;
                if found.count() == 0 {
                    return Err(self.failure("no edges lie in the box"));
                }
                let edges = topology
                    .pick_edges(found.as_slice().iter().copied())
                    .map_err(|e| self.failure(e))?;
                let size = self.value(size)?;
                match finish {
                    SurfaceFinish::Fillet => solid.fillet(&edges, size, t),
                    SurfaceFinish::Chamfer => {
                        solid.chamfer(&edges, k::ChamferSize::Even(size), None)
                    }
                }
                .map_err(|e| self.failure(e))
            }
            CurvedSolid::Split { whole, split } => {
                split
                    .resolved(self.parameters)
                    .map_err(|e| self.failure(e))?;
                self.surface_solid(whole, states)
            }
        }
    }
}
