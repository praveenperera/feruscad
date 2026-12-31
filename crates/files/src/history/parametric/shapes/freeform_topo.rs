//! Curves and surfaces in space, shapes by distance, and queries for found features.
use super::terms::*;
use super::*;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

plain! { NodeId, LatticeKind, FoundShape, SurfaceSide }

/// The side of a surface where its wall is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceSide {
    /// In front of the surface.
    Front,
    /// Behind the surface.
    Back,
    /// Centered on the surface.
    Middle,
}

/// The number of an earlier node of an [`ImplicitGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub usize);

/// A surface that repeats without end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "these are the names of the surfaces")]
pub enum LatticeKind {
    Gyroid,
    SchwarzP,
    Diamond,
}

impl From<k::LatticeSurface> for LatticeKind {
    fn from(surface: k::LatticeSurface) -> Self {
        match surface {
            k::LatticeSurface::Gyroid => Self::Gyroid,
            k::LatticeSurface::SchwarzP => Self::SchwarzP,
            k::LatticeSurface::Diamond => Self::Diamond,
        }
    }
}

impl From<LatticeKind> for k::LatticeSurface {
    fn from(kind: LatticeKind) -> Self {
        match kind {
            LatticeKind::Gyroid => Self::Gyroid,
            LatticeKind::SchwarzP => Self::SchwarzP,
            LatticeKind::Diamond => Self::Diamond,
        }
    }
}

/// The kind of a feature that a query asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names follow the kernel")]
pub enum FoundShape {
    Hole,
    Slot,
    Pocket,
    Boss,
    Post,
    Round,
    Chamfer,
    Ball,
}

impl From<FoundShape> for k::FeatureShape {
    fn from(shape: FoundShape) -> Self {
        match shape {
            FoundShape::Hole => Self::Hole,
            FoundShape::Slot => Self::Slot,
            FoundShape::Pocket => Self::Pocket,
            FoundShape::Boss => Self::Boss,
            FoundShape::Post => Self::Post,
            FoundShape::Round => Self::Round,
            FoundShape::Chamfer => Self::Chamfer,
            FoundShape::Ball => Self::Ball,
        }
    }
}

/// Damaged triangles that a repair starts from. No parameter changes them.
///
/// In an archive they are the bits of their coordinates as hexadecimal digits.
#[derive(Clone, Debug, PartialEq)]
pub struct FixedTriangles(Arc<[[V3; 3]]>);

/// The hexadecimal digits of a number of 64 bits, and those of a triangle.
const NUMBER_DIGITS: usize = 16;
const TRIANGLE_DIGITS: usize = 9 * NUMBER_DIGITS;

impl FixedTriangles {
    /// Takes over the triangles as they are. A repair checks them.
    pub fn new(triangles: impl Into<Arc<[[V3; 3]]>>) -> Self {
        Self(triangles.into())
    }

    /// The corners of each triangle.
    pub fn places(&self) -> &[[V3; 3]] {
        &self.0
    }

    fn parse(text: &str) -> Option<Self> {
        let digits = text.as_bytes();
        let is_digit = |d: &u8| matches!(d, b'0'..=b'9' | b'a'..=b'f');
        if digits.is_empty()
            || !digits.len().is_multiple_of(TRIANGLE_DIGITS)
            || !digits.iter().all(is_digit)
        {
            return None;
        }
        let numbers = digits.chunks(NUMBER_DIGITS).map(|digits| {
            let bits = u64::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
            Some(f64::from_bits(bits)).filter(|x| x.is_finite())
        });
        let numbers = numbers.collect::<Option<Vec<f64>>>()?;
        let points = numbers.as_chunks().0.iter().map(|&[x, y, z]| v3(x, y, z));
        let points = points.collect::<Vec<V3>>();
        Some(Self::new(points.as_chunks().0))
    }
}

impl Serialize for FixedTriangles {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        let numbers = self.0.iter().flatten().flat_map(|p| [p.x, p.y, p.z]);
        let text: String = numbers.map(|x| format!("{:016x}", x.to_bits())).collect();
        out.serialize_str(&text)
    }
}

impl<'de> Deserialize<'de> for FixedTriangles {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(from)?).ok_or_else(|| {
            serde::de::Error::custom("triangles need nine finite numbers of 16 hexadecimal digits")
        })
    }
}

choices! {
    /// A piece of a curve in space.
    Curve {
        Lines { points: Vec<Point<T>> },
        Through { points: Vec<Point<T>> },
        Ring { points: Vec<Point<T>> },
        Bezier { points: Vec<Point<T>> },
        Arc { from: Point<T>, middle: Point<T>, to: Point<T> },
        Tangent { from: Point<T>, leave: Way<T>, to: Point<T> },
        Bent { corners: Vec<Point<T>>, radius: Positive<T> },
        Circle { center: Point<T>, axis: Way<T>, radius: Positive<T> },
        Ellipse {
            center: Point<T>,
            axis: Way<T>,
            start: Way<T>,
            along_start: Positive<T>,
            across_start: Positive<T>,
            from: Turn<T>,
            to: Turn<T>,
        },
        Helix {
            center: Point<T>,
            axis: Way<T>,
            radius: Positive<T>,
            pitch: Positive<T>,
            height: Positive<T>,
            left_handed: bool,
        },
        Loop { area: Area<T> },
        Drawn { plane: On<T>, start: Spot<T>, steps: Vec<PathStep<T>> },
    }

    /// How a loft leaves or reaches an outline.
    LoftBorder {
        Free {},
        Along { way: Way<T> },
        Leaning { angle: Turn<T> },
        Point { tip: Point<T> },
        Round { tip: Point<T> },
    }

    /// How an outline turns with its path.
    PathFrame {
        Steady {},
        Bending {},
        Upright { way: Way<T> },
        Toward { path: Wiring<T> },
    }

    /// How an outline turns on top of its frame.
    PathTwist {
        None {},
        Total { angle: Turn<T> },
        Eased { angle: Turn<T> },
        TurnEvery { length: Distance<T> },
        Stops { stops: Vec<TurnStop<T>> },
        EvenStops { stops: Vec<TurnStop<T>> },
    }

    /// How an outline grows on its way.
    PathSize {
        Same {},
        To { end: Number<T> },
        EasedTo { end: Number<T> },
        Stops { stops: Vec<ScaleStop<T>> },
        EvenStops { stops: Vec<ScaleStop<T>> },
        WidthTo { path: Wiring<T> },
        ReachTo { path: Wiring<T> },
        Guides {
            right: Option<Wiring<T>>,
            left: Option<Wiring<T>>,
            top: Option<Wiring<T>>,
            bottom: Option<Wiring<T>>,
        },
    }

    /// A smooth surface before it becomes a solid.
    Surface {
        Through { rows: Vec<Vec<Point<T>>>, closed_rows: bool, closed_columns: bool },
        Near {
            rows: Vec<Vec<Point<T>>>,
            within: Positive<T>,
            closed_rows: bool,
            closed_columns: bool,
        },
        Controls {
            rows: Vec<Vec<Point<T>>>,
            degree_along: usize,
            degree_up: usize,
            weights: Option<Vec<Vec<Number<T>>>>,
            knots_along: Option<Vec<Number<T>>>,
            knots_up: Option<Vec<Number<T>>>,
            closed_rows: bool,
            closed_columns: bool,
        },
        Loft {
            outlines: Vec<Wiring<T>>,
            start: LoftBorder<T>,
            end: LoftBorder<T>,
            start_pull: Number<T>,
            end_pull: Number<T>,
            guides: Vec<Wiring<T>>,
            bulge: Distance<T>,
        },
        Sweep { outline: Outline<T>, along: SurfacePath<T> },
        SweepBetween { stops: Vec<OutlineStop<T>>, along: SurfacePath<T> },
        Patch {
            outline: Wiring<T>,
            points: Vec<Point<T>>,
            guides: Vec<Wiring<T>>,
            facing: Option<Way<T>>,
        },
    }

    /// How a surface becomes a solid.
    Closing {
        Wall { thickness: Positive<T>, side: SurfaceSide },
        DownTo { floor: On<T> },
        Filled {},
    }

    /// A length that may change from place to place.
    Graded {
        Level { length: Distance<T> },
        Along { through: Point<T>, axis: Way<T>, ramp: Ramp<T> },
        Around { through: Point<T>, axis: Way<T>, ramp: Ramp<T> },
        AwayFrom { shape: NodeId, ramp: Ramp<T> },
    }

    /// A shape given by the distance to its surface.
    ImplicitNode {
        Sphere { radius: Positive<T> },
        Block { width: Positive<T>, depth: Positive<T>, height: Positive<T> },
        RoundedBlock {
            width: Positive<T>,
            depth: Positive<T>,
            height: Positive<T>,
            radius: Positive<T>,
        },
        Cylinder { radius: Positive<T>, height: Positive<T> },
        Cone { radius: Positive<T>, height: Positive<T> },
        Capsule { from: Point<T>, to: Point<T>, radius: Positive<T> },
        Torus { ring: Positive<T>, tube: Positive<T> },
        HalfSpace { plane: On<T> },
        Sweep { path: Vec<Point<T>>, profile: NodeId, closed: bool },
        Lattice { kind: LatticeKind, period: Graded<T>, wall: Graded<T> },
        Struts { period: Positive<T>, radius: Graded<T> },
        Join { a: NodeId, b: NodeId },
        SmoothJoin { a: NodeId, b: NodeId, width: Graded<T> },
        Cut { base: NodeId, tool: NodeId },
        SmoothCut { base: NodeId, tool: NodeId, width: Distance<T> },
        Common { a: NodeId, b: NodeId },
        SmoothCommon { a: NodeId, b: NodeId, width: Distance<T> },
        Offset { shape: NodeId, distance: Graded<T> },
        Wall { shape: NodeId, half: Graded<T> },
        Moved { shape: NodeId, by: Motion<T> },
        Mapped { shape: NodeId, x: Axis3<T>, y: Axis3<T>, z: Axis3<T>, to: Point<T> },
    }

    /// One condition on a feature.
    FeatureRule {
        Is { shape: FoundShape },
        Radius { radius: Positive<T> },
        Along { way: Way<T>, off: Turn<T> },
        At { place: Point<T> },
        Within { a: Point<T>, b: Point<T> },
        Through { through: bool },
        Any { of: Vec<FeatureQuery<T>> },
        Not { query: FeatureQuery<T> },
    }

    /// Which of the features that fit a query is meant.
    FeaturePick {
        Only {},
        Nearest { place: Point<T> },
        Listed { index: usize, count: usize },
    }

    /// What an edit does to a feature.
    FeatureChange {
        Move { by: Point<T> },
        Resize { radius: Positive<T> },
        Sharp {},
        Round { radius: Positive<T> },
        Chamfer { size: Positive<T> },
    }
}

records! {
    /// A chain of curves that meet end to end.
    Wiring { pieces: Vec<Curve<T>> }

    /// A point of a drawing.
    Spot { x: Distance<T>, y: Distance<T> }

    /// A line to a point, or an arc through another one on the way.
    PathStep { through: Option<Spot<T>>, to: Spot<T> }

    /// The turn at a share of the way.
    TurnStop { share: Number<T>, angle: Turn<T> }

    /// The size at a share of the way.
    ScaleStop { share: Number<T>, x: Number<T>, y: Number<T> }

    /// An outline at a share of the way.
    OutlineStop { share: Number<T>, outline: Outline<T> }

    /// The path of a surface sweep and what the outline does on it.
    SurfacePath {
        path: Wiring<T>,
        frame: PathFrame<T>,
        up: Way<T>,
        twist: PathTwist<T>,
        size: PathSize<T>,
        bulge: Distance<T>,
    }

    /// A straight change between two distances.
    Ramp { from: Distance<T>, to: Distance<T>, first: Distance<T>, last: Distance<T> }

    /// Where a map takes one of the axes, in lengths of that axis.
    Axis3 { x: Number<T>, y: Number<T>, z: Number<T> }

    /// A round bar of a frame.
    FrameBar { from: Point<T>, to: Point<T>, radius: Positive<T> }

    /// A description of features. All of its rules have to hold.
    FeatureQuery { rules: Vec<FeatureRule<T>> }
}

/// Shapes that build on earlier ones. The last one is the result, and a shape that is used twice is
/// there once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "Vec<ImplicitNode<T>>",
    into = "Vec<ImplicitNode<T>>",
    bound = "T: WrittenTerms"
)]
pub struct ImplicitGraph<T: Terms>(Vec<ImplicitNode<T>>);

/// Why a list of nodes is no [`ImplicitGraph`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImplicitGraphError {
    /// It has no shape.
    #[error("an implicit solid needs a shape")]
    Empty,
    /// A shape builds on itself, on a later one or on none.
    #[error("implicit shape {0} refers to one that does not come before it")]
    Forward(usize),
}

impl<T: Terms> Graded<T> {
    fn shape_mut(&mut self) -> Option<&mut NodeId> {
        match self {
            Self::AwayFrom { shape, .. } => Some(shape),
            Self::Level { .. } | Self::Along { .. } | Self::Around { .. } => None,
        }
    }
}

impl<T: Terms> ImplicitNode<T> {
    /// The nodes that it builds on.
    pub fn inputs_mut(&mut self) -> Vec<&mut NodeId> {
        match self {
            Self::Sphere { .. }
            | Self::Block { .. }
            | Self::RoundedBlock { .. }
            | Self::Cylinder { .. }
            | Self::Cone { .. }
            | Self::Capsule { .. }
            | Self::Torus { .. }
            | Self::HalfSpace { .. } => vec![],
            Self::Sweep { profile, .. } => vec![profile],
            Self::Lattice { period, wall, .. } => (period.shape_mut().into_iter())
                .chain(wall.shape_mut())
                .collect(),
            Self::Struts { radius, .. } => radius.shape_mut().into_iter().collect(),
            Self::Join { a, b }
            | Self::Common { a, b }
            | Self::SmoothCommon { a, b, .. }
            | Self::Cut { base: a, tool: b }
            | Self::SmoothCut {
                base: a, tool: b, ..
            } => vec![a, b],
            Self::SmoothJoin { a, b, width } => {
                [a, b].into_iter().chain(width.shape_mut()).collect()
            }
            Self::Offset {
                shape,
                distance: by,
            }
            | Self::Wall { shape, half: by } => {
                std::iter::once(shape).chain(by.shape_mut()).collect()
            }
            Self::Moved { shape, .. } | Self::Mapped { shape, .. } => vec![shape],
        }
    }
}

impl<T: Terms> ImplicitGraph<T> {
    /// Takes nodes in an order in which each only builds on earlier ones.
    pub fn new(mut nodes: Vec<ImplicitNode<T>>) -> Result<Self, ImplicitGraphError> {
        if nodes.is_empty() {
            return Err(ImplicitGraphError::Empty);
        }
        let mut all = nodes.iter_mut().enumerate();
        match all.position(|(i, node)| node.inputs_mut().iter().any(|input| input.0 >= i)) {
            Some(i) => Err(ImplicitGraphError::Forward(i)),
            None => Ok(Self(nodes)),
        }
    }

    /// The nodes, with the result at the end.
    pub fn nodes(&self) -> &[ImplicitNode<T>] {
        &self.0
    }
}

impl<T: Terms> TryFrom<Vec<ImplicitNode<T>>> for ImplicitGraph<T> {
    type Error = ImplicitGraphError;
    fn try_from(nodes: Vec<ImplicitNode<T>>) -> Result<Self, ImplicitGraphError> {
        Self::new(nodes)
    }
}

impl<T: Terms> From<ImplicitGraph<T>> for Vec<ImplicitNode<T>> {
    fn from(graph: ImplicitGraph<T>) -> Self {
        graph.0
    }
}

impl<A: Terms, B: Terms> Term<A, B> for ImplicitGraph<A> {
    type Out = ImplicitGraph<B>;
    fn translate<L: Translate<A, B>>(
        self,
        label: &'static str,
        by: &mut L,
    ) -> Result<ImplicitGraph<B>, L::Error> {
        self.0.translate(label, by).map(ImplicitGraph)
    }
}

impl Walk for ImplicitGraph<Planned> {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        self.0.leaves(out);
    }
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        self.0.formulas(out);
    }
}

fn is_grid<X>(rows: &[Vec<X>]) -> bool {
    rows.len() >= 2 && rows[0].len() >= 2 && rows.iter().all(|row| row.len() == rows[0].len())
}

impl<A: Terms, B: Terms> Term<A, B> for FixedTriangles {
    type Out = Self;
    fn translate<L: Translate<A, B>>(self, _: &'static str, _: &mut L) -> Result<Self, L::Error> {
        Ok(self)
    }
}

impl Walk for FixedTriangles {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        out.push(Leaf::Fixed);
    }
    fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
}

impl From<Vec<Curve<Planned>>> for Wiring<Planned> {
    fn from(pieces: Vec<Curve<Planned>>) -> Self {
        Self { pieces }
    }
}

impl Surface<Planned> {
    /// A smooth surface through closed outlines, with the usual pull and bulge of the kernel.
    pub fn loft(outlines: Vec<Wiring<Planned>>, ends: [LoftBorder<Planned>; 2]) -> Self {
        let usual = k::GuidedLoftOptions::default();
        let [start, end] = ends;
        Self::Loft {
            outlines,
            start,
            end,
            start_pull: Number(Formula::number(usual.start_pull)),
            end_pull: Number(Formula::number(usual.end_pull)),
            guides: vec![],
            bulge: Distance(Formula::mm(usual.bulge)),
        }
    }
}

impl<T: Terms> Wiring<T> {
    pub(super) const SHORT: &str = "a wire needs a curve, and a curve through points two points";

    pub(super) fn is_short(&self) -> bool {
        let is_short = |own: &Curve<T>| matches!(own, Curve::Lines { points } | Curve::Through { points } if points.len() < 2);
        self.pieces.is_empty() || self.pieces.iter().any(is_short)
    }
}

impl<T: Terms> Surface<T> {
    pub(super) fn fault(&self) -> Option<&'static str> {
        match self {
            Self::Through { rows, .. } | Self::Near { rows, .. } => {
                (!is_grid(rows)).then_some("a surface needs a rectangular grid of points")
            }
            Self::Controls {
                rows,
                weights,
                degree_along,
                degree_up,
                closed_rows,
                closed_columns,
                ..
            } => {
                let is_alike = |weights: &Vec<Vec<_>>| {
                    weights.len() == rows.len()
                        && weights.iter().zip(rows).all(|(w, r)| w.len() == r.len())
                };
                if !is_grid(rows) || !weights.as_ref().is_none_or(is_alike) {
                    return Some("control points and weights need the same rectangular grid");
                }
                let fits = |is_closed: bool, degree: usize, points: usize| {
                    (1..=9).contains(&degree) && points > if is_closed { 2 } else { degree }
                };
                (!fits(*closed_rows, *degree_along, rows[0].len())
                    || !fits(*closed_columns, *degree_up, rows.len()))
                .then_some(
                    "a degree from 1 to 9 needs one more point than that, and a ring three points",
                )
            }
            Self::Loft { outlines, .. } if outlines.iter().any(Wiring::is_short) => {
                Some(Wiring::<T>::SHORT)
            }
            Self::Loft {
                outlines,
                start,
                end,
                ..
            } => {
                let has_tip = |own: &LoftBorder<T>| {
                    matches!(own, LoftBorder::Point { .. } | LoftBorder::Round { .. })
                };
                (outlines.is_empty() || outlines.len() == 1 && !has_tip(start) && !has_tip(end))
                    .then_some("loft needs two sections or a section and a tip")
            }
            Self::SweepBetween { stops, .. } => {
                (stops.len() < 2).then_some("a sweep between outlines needs two of them")
            }
            Self::Sweep { .. } | Self::Patch { .. } => None,
        }
    }
}

impl<T: Terms> FeatureQuery<T> {
    pub(super) fn has_empty_choice(&self) -> bool {
        self.rules.iter().any(|rule| match rule {
            FeatureRule::Any { of } => of.is_empty() || of.iter().any(Self::has_empty_choice),
            FeatureRule::Not { query } => query.has_empty_choice(),
            _ => false,
        })
    }
}

/// Why the kernel refused an evaluated recipe, in its words.
pub(super) struct Refused(pub(super) String);

impl<E: std::error::Error> From<E> for Refused {
    fn from(e: E) -> Self {
        Self(e.to_string())
    }
}

pub(super) type Made<X> = Result<X, Refused>;

pub(super) fn at(p: &Point<Evaluated>) -> V3 {
    let [x, y, z] = p.0;
    v3(x, y, z)
}

pub(super) fn places(points: &[Point<Evaluated>]) -> Vec<V3> {
    points.iter().map(at).collect()
}

fn grid(rows: &[Vec<Point<Evaluated>>]) -> Vec<Vec<V3>> {
    rows.iter().map(|row| places(row)).collect()
}

fn ends(rows: bool, columns: bool) -> k::SurfaceOptions {
    let end = |is_closed| {
        if is_closed {
            k::LineEnds::Ring
        } else {
            k::LineEnds::Open
        }
    };
    k::SurfaceOptions {
        rows: end(rows),
        columns: end(columns),
    }
}

fn around(center: &Point<Evaluated>, axis: &Way<Evaluated>) -> k::TurnOptions {
    k::TurnOptions {
        at: at(center),
        axis: axis.0,
        x: None,
    }
}

impl Curve<Evaluated> {
    fn wire(&self) -> Made<Wire> {
        Ok(match self {
            Self::Lines { points } => Wire::lines(&places(points))?,
            Self::Through { points } => Wire::through(&places(points))?,
            Self::Ring { points } => Wire::ring_through(&places(points))?,
            Self::Bezier { points } => Wire::bezier(&places(points))?,
            Self::Arc { from, middle, to } => Wire::arc_through(at(from), at(middle), at(to))?,
            Self::Tangent { from, leave, to } => Wire::tangent_arc(at(from), leave.0, at(to))?,
            Self::Bent { corners, radius } => Wire::bent(&places(corners), radius.0)?,
            Self::Circle {
                center,
                axis,
                radius,
            } => Wire::circle(radius.0, around(center, axis))?,
            Self::Ellipse {
                center,
                axis,
                start,
                along_start,
                across_start,
                from,
                to,
            } => Wire::ellipse_arc(
                along_start.0,
                across_start.0,
                from.0,
                to.0,
                k::TurnOptions {
                    x: Some(start.0),
                    ..around(center, axis)
                },
            )?,
            Self::Helix {
                center,
                axis,
                radius,
                pitch,
                height,
                left_handed,
            } => {
                let hand = if *left_handed {
                    k::Hand::Left
                } else {
                    k::Hand::Right
                };
                Wire::helix(pitch.0, height.0, radius.0, hand, around(center, axis))?
            }
            Self::Loop { area } => {
                let [profile] = area.0.drawing().profiles() else {
                    return Err(Refused("an outline needs one closed area".into()));
                };
                let [outline] = profile.loops() else {
                    return Err(Refused("an outline has no holes".into()));
                };
                outline.on(area.0.plane())
            }
            Self::Drawn {
                plane,
                start,
                steps,
            } => {
                let spot = |own: &Spot<Evaluated>| v2(own.x.0, own.y.0);
                let mut path = k::Path::start(spot(start))?;
                for PathStep { through, to } in steps {
                    match through {
                        Some(through) => path.arc_through(spot(through), spot(to))?,
                        None => path.line_to(spot(to))?,
                    };
                }
                path.on(plane.0)?
            }
        })
    }
}

impl Wiring<Evaluated> {
    pub(super) fn wire(&self) -> Made<Wire> {
        if let [only] = self.pieces.as_slice() {
            return only.wire();
        }
        let wires = self.pieces.iter().map(Curve::wire);
        Ok(Wire::joined(&wires.collect::<Made<Vec<_>>>()?)?)
    }
}

fn wires(all: &[Wiring<Evaluated>]) -> Made<Vec<Wire>> {
    all.iter().map(Wiring::wire).collect()
}

impl LoftBorder<Evaluated> {
    fn end(&self) -> k::LoftEnd {
        match self {
            Self::Free {} => k::LoftEnd::Free,
            Self::Along { way } => k::LoftEnd::Along(way.0),
            Self::Leaning { angle } => k::LoftEnd::Leaning(angle.0),
            Self::Point { tip } => k::LoftEnd::Point(at(tip)),
            Self::Round { tip } => k::LoftEnd::Round(at(tip)),
        }
    }
}

impl PathFrame<Evaluated> {
    pub(super) fn kernel(&self) -> Made<k::SweepFrame> {
        Ok(match self {
            Self::Steady {} => k::SweepFrame::Steady,
            Self::Bending {} => k::SweepFrame::Bending,
            Self::Upright { way } => k::SweepFrame::Upright(way.0),
            Self::Toward { path } => k::SweepFrame::Toward(path.wire()?),
        })
    }
}

impl PathTwist<Evaluated> {
    pub(super) fn kernel(&self) -> k::SweepTwist {
        let turns = |stops: &[TurnStop<Evaluated>]| {
            let stop = |s: &TurnStop<Evaluated>| k::TwistStop {
                at: s.share.0,
                degrees: s.angle.0,
            };
            stops.iter().map(stop).collect()
        };
        match self {
            Self::None {} => k::SweepTwist::None,
            Self::Total { angle } => k::SweepTwist::Total(angle.0),
            Self::Eased { angle } => k::SweepTwist::Eased(angle.0),
            Self::TurnEvery { length } => k::SweepTwist::PerMm(360. / length.0),
            Self::Stops { stops } => k::SweepTwist::Stops(turns(stops)),
            Self::EvenStops { stops } => k::SweepTwist::EvenStops(turns(stops)),
        }
    }
}

impl PathSize<Evaluated> {
    fn kernel(&self) -> Made<k::SweepSize> {
        let scales = |stops: &[ScaleStop<Evaluated>]| {
            let stop = |s: &ScaleStop<Evaluated>| k::SizeStop {
                at: s.share.0,
                x: s.x.0,
                y: s.y.0,
            };
            stops.iter().map(stop).collect()
        };
        let guide = |wire: &Option<Wiring<_>>| wire.as_ref().map(Wiring::wire).transpose();
        Ok(match self {
            Self::Same {} => k::SweepSize::Same,
            Self::To { end } => k::SweepSize::To(end.0),
            Self::EasedTo { end } => k::SweepSize::EasedTo(end.0),
            Self::Stops { stops } => k::SweepSize::Stops(scales(stops)),
            Self::EvenStops { stops } => k::SweepSize::EvenStops(scales(stops)),
            Self::WidthTo { path } => k::SweepSize::WidthTo(path.wire()?),
            Self::ReachTo { path } => k::SweepSize::ReachTo(path.wire()?),
            Self::Guides {
                right,
                left,
                top,
                bottom,
            } => k::SweepSize::Guides(k::SweepGuides {
                right: guide(right)?,
                left: guide(left)?,
                top: guide(top)?,
                bottom: guide(bottom)?,
            }),
        })
    }
}

impl SurfacePath<Evaluated> {
    fn options(&self) -> Made<k::SurfaceSweepOptions> {
        Ok(k::SurfaceSweepOptions {
            frame: self.frame.kernel()?,
            up: self.up.0,
            twist: self.twist.kernel(),
            size: self.size.kernel()?,
            bulge: self.bulge.0,
            tolerance: Tolerance::STANDARD,
        })
    }
}

fn single(drawing: &k::Drawing) -> Made<&k::Profile> {
    match drawing.profiles() {
        [only] => Ok(only),
        _ => Err(Refused(
            "sweep needs a single connected profile at each stop".into(),
        )),
    }
}

/// A surface or a patch, which close the same way.
enum Skin {
    Surface(k::FreeSurface),
    Patch(k::FreePatch),
}

impl Surface<Evaluated> {
    fn skin(&self) -> Made<Skin> {
        let numbers = |all: &[Number<Evaluated>]| all.iter().map(|x| x.0).collect::<Vec<_>>();
        Ok(Skin::Surface(match self {
            Self::Through {
                rows,
                closed_rows,
                closed_columns,
            } => k::FreeSurface::through(&grid(rows), ends(*closed_rows, *closed_columns))?,
            Self::Near {
                rows,
                within,
                closed_rows,
                closed_columns,
            } => {
                let ends = ends(*closed_rows, *closed_columns);
                k::FreeSurface::near_points(&grid(rows), within.0, ends)?
            }
            Self::Controls {
                rows,
                degree_along,
                degree_up,
                weights,
                knots_along,
                knots_up,
                closed_rows,
                closed_columns,
            } => {
                let weights = weights.as_ref();
                let options = k::ControlOptions {
                    degree_along: *degree_along,
                    degree_up: *degree_up,
                    weights: weights.map(|rows| rows.iter().map(|row| numbers(row)).collect()),
                    ends: ends(*closed_rows, *closed_columns),
                    knots_along: knots_along.as_deref().map(numbers),
                    knots_up: knots_up.as_deref().map(numbers),
                };
                k::FreeSurface::from_controls(&grid(rows), &options)?
            }
            Self::Loft {
                outlines,
                start,
                end,
                start_pull,
                end_pull,
                guides,
                bulge,
            } => {
                let options = k::GuidedLoftOptions {
                    start: start.end(),
                    end: end.end(),
                    start_pull: start_pull.0,
                    end_pull: end_pull.0,
                    guides: wires(guides)?,
                    bulge: bulge.0,
                };
                k::FreeSurface::loft(&wires(outlines)?, &options)?
            }
            Self::Sweep { outline, along } => {
                let outline = single(&outline.0)?;
                k::FreeSurface::sweep(&outline.loops()[0], &along.path.wire()?, &along.options()?)?
            }
            Self::SweepBetween { stops, along } => {
                let stop = |s: &OutlineStop<Evaluated>| {
                    Ok(k::SweepStop {
                        at: s.share.0,
                        profile: single(&s.outline.0)?.clone(),
                    })
                };
                let stops = stops.iter().map(stop).collect::<Made<Vec<_>>>()?;
                k::FreeSurface::sweep_between(&stops, &along.path.wire()?, &along.options()?)?
            }
            Self::Patch {
                outline,
                points,
                guides,
                facing,
            } => {
                let options = k::PatchOptions {
                    points: places(points),
                    guides: wires(guides)?,
                    facing: facing.as_ref().map(|way| way.0),
                };
                return Ok(Skin::Patch(k::FreePatch::across(
                    &outline.wire()?,
                    &options,
                )?));
            }
        }))
    }

    pub(super) fn closed(&self, closing: &Closing<Evaluated>) -> Made<Solid> {
        let t = Tolerance::STANDARD;
        let side = |side: &SurfaceSide| match side {
            SurfaceSide::Front => k::WallSide::Front,
            SurfaceSide::Back => k::WallSide::Back,
            SurfaceSide::Middle => k::WallSide::Middle,
        };
        Ok(match (self.skin()?, closing) {
            (
                Skin::Surface(s),
                Closing::Wall {
                    thickness,
                    side: to,
                },
            ) => s.with_thickness(thickness.0, side(to), t)?,
            (
                Skin::Patch(p),
                Closing::Wall {
                    thickness,
                    side: to,
                },
            ) => p.with_thickness(thickness.0, side(to), t)?,
            (Skin::Surface(s), Closing::DownTo { floor }) => s.down_to(floor.0, t)?,
            (Skin::Patch(p), Closing::DownTo { floor }) => p.down_to(floor.0, t)?,
            (Skin::Surface(s), Closing::Filled {}) => s.filled(t)?,
            (Skin::Patch(p), Closing::Filled {}) => p.filled(t)?,
        })
    }
}

impl From<&Ramp<Evaluated>> for k::Ramp {
    fn from(ramp: &Ramp<Evaluated>) -> Self {
        Self {
            from: ramp.from.0,
            to: ramp.to.0,
            first: ramp.first.0,
            last: ramp.last.0,
        }
    }
}

impl Graded<Evaluated> {
    fn kernel(&self, known: &[k::Implicit]) -> Made<k::Graded> {
        let line = |through: &Point<_>, axis: &Way<_>| Axis {
            through: at(through),
            direction: axis.0,
        };
        Ok(match self {
            Self::Level { length } => k::Graded::constant(length.0)?,
            Self::Along {
                through,
                axis,
                ramp,
            } => k::Graded::along(line(through, axis), ramp.into())?,
            Self::Around {
                through,
                axis,
                ramp,
            } => k::Graded::around(line(through, axis), ramp.into())?,
            Self::AwayFrom { shape, ramp } => {
                let k::Ramp {
                    from,
                    to,
                    first,
                    last,
                } = ramp.into();
                let slope = (last - first) / (to - from);
                k::Graded::distance(&known[shape.0], slope, first - slope * from)?
                    .clamped(first.min(last), first.max(last))?
            }
        })
    }
}

impl ImplicitNode<Evaluated> {
    fn kernel(&self, known: &[k::Implicit]) -> Made<k::Implicit> {
        use k::Implicit as I;
        let of = |id: &NodeId| &known[id.0];
        Ok(match self {
            Self::Sphere { radius } => I::sphere(radius.0)?,
            Self::Block {
                width,
                depth,
                height,
            } => I::block(v3(width.0, depth.0, height.0))?,
            Self::RoundedBlock {
                width,
                depth,
                height,
                radius,
            } => I::rounded_block(v3(width.0, depth.0, height.0), radius.0)?,
            Self::Cylinder { radius, height } => I::cylinder(radius.0, height.0)?,
            Self::Cone { radius, height } => I::cone(radius.0, height.0)?,
            Self::Capsule { from, to, radius } => I::capsule(at(from), at(to), radius.0)?,
            Self::Torus { ring, tube } => I::torus(ring.0, tube.0)?,
            Self::HalfSpace { plane } => I::half_space(plane.0),
            Self::Sweep {
                path,
                profile,
                closed,
            } => {
                let ends = if *closed {
                    k::PathEnds::Closed
                } else {
                    k::PathEnds::Open
                };
                I::sweep(&places(path), of(profile), ends)?
            }
            Self::Lattice { kind, period, wall } => I::lattice(
                (*kind).into(),
                &period.kernel(known)?,
                &k::LatticeWall::Thick(wall.kernel(known)?),
            )?,
            Self::Struts { period, radius } => I::struts(period.0, &radius.kernel(known)?)?,
            Self::Join { a, b } => of(a).union(of(b)),
            Self::SmoothJoin { a, b, width } => {
                of(a).smooth_union_by(of(b), &width.kernel(known)?)?
            }
            Self::Cut { base, tool } => of(base).cut(of(tool)),
            Self::SmoothCut { base, tool, width } => of(base).smooth_cut(of(tool), width.0)?,
            Self::Common { a, b } => of(a).intersect(of(b)),
            Self::SmoothCommon { a, b, width } => of(a).smooth_intersect(of(b), width.0)?,
            Self::Offset { shape, distance } => of(shape).offset_by(&distance.kernel(known)?),
            Self::Wall { shape, half } => of(shape).onion_by(&half.kernel(known)?)?,
            Self::Moved { shape, by } => of(shape).moved(by.0.map())?,
            Self::Mapped { shape, x, y, z, to } => {
                let axis = |a: &Axis3<Evaluated>| v3(a.x.0, a.y.0, a.z.0);
                of(shape).moved(Affine {
                    x: axis(x),
                    y: axis(y),
                    z: axis(z),
                    origin: at(to),
                })?
            }
        })
    }
}

impl ImplicitGraph<Evaluated> {
    pub(super) fn kernel(&self) -> Made<k::Implicit> {
        let mut known = Vec::with_capacity(self.0.len());
        for node in &self.0 {
            let shape = node.kernel(&known)?;
            known.push(shape);
        }
        Ok(known.pop().ok_or(ImplicitGraphError::Empty)?)
    }
}

/// Bars that end at the very same place share a point, as the SDK joins them.
pub(super) fn frame(
    bars: &[FrameBar<Evaluated>],
    ball: Option<f64>,
    several: bool,
    trim: Option<&Solid>,
) -> Made<Solid> {
    let mut points: Vec<V3> = vec![];
    let mut number = |p: V3| {
        points.iter().position(|own| *own == p).unwrap_or_else(|| {
            points.push(p);
            points.len() - 1
        })
    };
    let pairs = bars
        .iter()
        .map(|bar| (number(at(&bar.from)), number(at(&bar.to))));
    let pairs: Vec<_> = pairs.collect();
    let radii: Vec<_> = bars.iter().map(|bar| bar.radius.0).collect();
    let options = k::FrameOptions {
        ball,
        trim,
        bodies: if several {
            k::FrameBodies::Several
        } else {
            k::FrameBodies::One
        },
        tolerance: Tolerance::STANDARD,
    };
    let radii = k::BarRadius::Each(&radii);
    Ok(k::frame(&points, &pairs, radii, &options)?)
}

pub(super) fn repaired(mesh: &k::Mesh, sampling: k::Sampling, leave_out_thin: bool) -> Made<Solid> {
    let thin = if leave_out_thin {
        k::ThinParts::LeaveOut
    } else {
        k::ThinParts::Refuse
    };
    Ok(mesh.voxel_repair(sampling, thin)?)
}

impl FeatureQuery<Evaluated> {
    fn finder(&self) -> k::FeatureFinder {
        let narrowed = |finder: k::FeatureFinder, rule: &FeatureRule<Evaluated>| match rule {
            FeatureRule::Is { shape } => finder.with(k::FeatureRule::Is((*shape).into())),
            FeatureRule::Radius { radius } => finder.with_radius(radius.0),
            FeatureRule::Along { way, off } => finder.along(way.0, off.0),
            FeatureRule::At { place } => finder.at(at(place)),
            FeatureRule::Within { a, b } => finder.within(at(a), at(b)),
            FeatureRule::Through { through: true } => finder.through(),
            FeatureRule::Through { through: false } => finder.blind(),
            FeatureRule::Any { of } => finder.any_of(of.iter().map(Self::finder).collect()),
            FeatureRule::Not { query } => finder.not(query.finder()),
        };
        self.rules.iter().fold(k::FeatureFinder::new(), narrowed)
    }
    /// The solid with another place or size of the feature that fits.
    pub(super) fn changed(
        &self,
        base: &Solid,
        pick: &FeaturePick<Evaluated>,
        change: &FeatureChange<Evaluated>,
    ) -> Made<Solid> {
        let topology = base.topology()?;
        let features = topology.features();
        let finder = self.finder();
        let feature = match pick {
            FeaturePick::Only {} => features.one(&finder)?,
            FeaturePick::Nearest { place } => features.nearest(&finder, at(place))?,
            FeaturePick::Listed { index, count } => {
                let found = features.find(&finder)?;
                let found = found.as_slice();
                if found.len() != *count {
                    return Err(Refused(format!(
                        "{} features fit \"{finder}\", but the edit was chosen from {count}",
                        found.len()
                    )));
                }
                found[*index]
            }
        };
        Ok(match change {
            FeatureChange::Move { by } => base.move_feature(feature, at(by))?,
            FeatureChange::Resize { radius } => base.resize_feature(feature, 2. * radius.0)?,
            FeatureChange::Sharp {} => base.change_edge(feature, k::EdgeFinish::Sharp)?,
            FeatureChange::Round { radius } => {
                base.change_edge(feature, k::EdgeFinish::Round(radius.0))?
            }
            FeatureChange::Chamfer { size } => {
                base.change_edge(feature, k::EdgeFinish::Bevel(size.0))?
            }
        })
    }
}
