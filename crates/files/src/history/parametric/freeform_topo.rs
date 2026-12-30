//! Free-form solids, repairs and edits of found features.
//!
//! One set of recipe types serves the model, the archive and the kernel. [`Terms`] says what a
//! size, a sketch or a nested solid is in each of them, and [`Translate`] takes a recipe from one to
//! the next. The macros derive that walk and the walk over all formulas from the same list of
//! fields, so neither can miss one that the other has.
use super::*;
use crate::parametric::{PlannedDirection, SurfaceSide};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use std::fmt::Debug;

/// What the leaves of a recipe are made of.
pub trait Terms: Clone + Debug + PartialEq {
    /// A length, an angle or a plain number.
    type Size: Clone + Debug + PartialEq;
    /// A plane in space.
    type Plane: Clone + Debug + PartialEq;
    /// A drawing on a plane.
    type Section: Clone + Debug + PartialEq;
    /// A drawing in its own coordinates.
    type Outline: Clone + Debug + PartialEq;
    /// A direction.
    type Way: Clone + Debug + PartialEq;
    /// A rigid motion.
    type Motion: Clone + Debug + PartialEq;
    /// A solid that is built from its own recipe.
    type Stock: Clone + Debug + PartialEq;
    /// A finished solid from a file.
    type Seed: Clone + Debug + PartialEq;
    /// The cells of a grid.
    type Sampling: Clone + Debug + PartialEq;
}

/// Terms that an archive can hold.
pub trait WrittenTerms:
    Terms<
        Size: Serialize + DeserializeOwned,
        Plane: Serialize + DeserializeOwned,
        Section: Serialize + DeserializeOwned,
        Outline: Serialize + DeserializeOwned,
        Way: Serialize + DeserializeOwned,
        Motion: Serialize + DeserializeOwned,
        Stock: Serialize + DeserializeOwned,
        Seed: Serialize + DeserializeOwned,
        Sampling: Serialize + DeserializeOwned,
    >
{
}

/// The terms of a [`ParametricModel`](crate::parametric::ParametricModel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planned;

impl Terms for Planned {
    type Size = Formula;
    type Plane = PlannedPlane;
    type Section = PlannedSection;
    type Outline = PlannedSketch;
    type Way = PlannedDirection;
    type Motion = PlannedTransform;
    type Stock = Operand;
    type Seed = Arc<Solid>;
    type Sampling = PlannedSampling;
}

/// What a size measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Measure {
    /// A length above zero.
    Positive,
    /// A length of either sign.
    Length,
    /// An angle.
    Angle,
    /// A number without a unit.
    Number,
}

/// Takes the leaves of a recipe from one set of terms to another.
pub trait Translate<A: Terms, B: Terms> {
    /// Why a leaf has no counterpart.
    type Error;
    /// A length, angle or number. The label is the name of its field.
    fn size(
        &mut self,
        measure: Measure,
        label: &'static str,
        size: A::Size,
    ) -> Result<B::Size, Self::Error>;
    /// A plane.
    fn plane(&mut self, plane: A::Plane) -> Result<B::Plane, Self::Error>;
    /// A drawing on a plane.
    fn section(&mut self, section: A::Section) -> Result<B::Section, Self::Error>;
    /// A drawing in its own coordinates.
    fn outline(&mut self, outline: A::Outline) -> Result<B::Outline, Self::Error>;
    /// A direction.
    fn way(&mut self, way: A::Way) -> Result<B::Way, Self::Error>;
    /// A rigid motion.
    fn motion(&mut self, motion: A::Motion) -> Result<B::Motion, Self::Error>;
    /// A nested solid.
    fn stock(&mut self, stock: A::Stock) -> Result<B::Stock, Self::Error>;
    /// A finished solid.
    fn seed(&mut self, seed: A::Seed) -> Result<B::Seed, Self::Error>;
    /// The cells of a grid.
    fn sampling(&mut self, sampling: A::Sampling) -> Result<B::Sampling, Self::Error>;
}

/// A part of a recipe that can change its terms.
pub trait Term<A: Terms, B: Terms>: std::marker::Sized {
    /// The same part in the other terms.
    type Out;
    /// Translates every leaf and keeps the structure.
    fn translate<L: Translate<A, B>>(
        self,
        label: &'static str,
        by: &mut L,
    ) -> Result<Self::Out, L::Error>;
}

/// A leaf that is more than a size.
enum Leaf<'a> {
    Sketch(&'a PlannedSketch),
    Stock(&'a Operand),
}

trait Walk {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>);
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>);
}

macro_rules! leaf {
    ($( $(#[$doc:meta])* $name:ident($inner:ident) by $method:ident; )+) => { $(
        leaf!(@type $(#[$doc])* $name $inner);
        impl<A: Terms, B: Terms> Term<A, B> for $name<A> {
            type Out = $name<B>;
            fn translate<L: Translate<A, B>>(
                self,
                _: &'static str,
                by: &mut L,
            ) -> Result<$name<B>, L::Error> {
                by.$method(self.0).map($name)
            }
        }
    )+ };
    (sizes: $( $(#[$doc:meta])* $name:ident as $measure:ident; )+) => { $(
        leaf!(@type $(#[$doc])* $name Size);
        impl<A: Terms, B: Terms> Term<A, B> for $name<A> {
            type Out = $name<B>;
            fn translate<L: Translate<A, B>>(
                self,
                label: &'static str,
                by: &mut L,
            ) -> Result<$name<B>, L::Error> {
                by.size(Measure::$measure, label, self.0).map($name)
            }
        }
        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                out.push(&mut self.0);
            }
        }
    )+ };
    (@type $(#[$doc:meta])* $name:ident $inner:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(transparent, bound = "T: WrittenTerms")]
        pub struct $name<T: Terms>(pub T::$inner);
    };
}

leaf! { sizes:
    /// A length above zero.
    Positive as Positive;
    /// A length of either sign.
    Distance as Length;
    /// An angle.
    Turn as Angle;
    /// A number without a unit.
    Number as Number;
}

leaf! {
    /// A plane.
    On(Plane) by plane;
    /// A drawing on a plane.
    Section(Section) by section;
    /// A drawing in its own coordinates.
    Outline(Outline) by outline;
    /// A direction.
    Way(Way) by way;
    /// A rigid motion.
    Motion(Motion) by motion;
    /// A solid with a recipe of its own.
    Nested(Stock) by stock;
    /// A finished solid from a file. An edit keeps it as it is.
    Seed(Seed) by seed;
    /// The cells of a grid.
    Cells(Sampling) by sampling;
}

/// A point in part coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent, bound = "T: WrittenTerms")]
pub struct Point<T: Terms>(pub [T::Size; 3]);

impl<A: Terms, B: Terms> Term<A, B> for Point<A> {
    type Out = Point<B>;
    fn translate<L: Translate<A, B>>(
        self,
        label: &'static str,
        by: &mut L,
    ) -> Result<Point<B>, L::Error> {
        let [x, y, z] = self.0;
        let mut size = |f| by.size(Measure::Length, label, f);
        Ok(Point([size(x)?, size(y)?, size(z)?]))
    }
}

impl Walk for Point<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        out.extend(&mut self.0);
    }
}

macro_rules! walk_leaf {
    ($( $name:ident $(: $leaf:expr)?; )+) => { $(
        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, _out: &mut Vec<Leaf<'a>>) {
                $( _out.push($leaf(&self.0)); )?
            }
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                out.extend(self.0.formulas_mut());
            }
        }
    )+ };
}

walk_leaf! {
    On;
    Way;
    Motion;
    Cells;
    Outline: Leaf::Sketch;
    Nested: Leaf::Stock;
}

impl Walk for Section<Planned> {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        out.push(Leaf::Sketch(&self.0.sketch));
    }
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        out.extend(self.0.on.formulas_mut());
        out.extend(self.0.sketch.formulas_mut());
    }
}

impl Walk for Seed<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
}

macro_rules! container {
    ($( $name:ident by $collect:ident; )+) => { $(
        impl<A: Terms, B: Terms, X: Term<A, B>> Term<A, B> for $name<X> {
            type Out = $name<X::Out>;
            fn translate<L: Translate<A, B>>(
                self,
                label: &'static str,
                by: &mut L,
            ) -> Result<Self::Out, L::Error> {
                self.into_iter().map(|x| x.translate(label, by)).$collect()
            }
        }
        impl<X: Walk> Walk for $name<X> {
            fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
                self.iter().for_each(|x| x.leaves(out));
            }
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                self.iter_mut().for_each(|x| x.formulas(out));
            }
        }
    )+ };
}

/// Turns the at most one item of an option back into one.
trait Single<X, E> {
    fn single(self) -> Result<Option<X>, E>;
}

impl<X, E, I: Iterator<Item = Result<X, E>>> Single<X, E> for I {
    fn single(mut self) -> Result<Option<X>, E> {
        self.next().transpose()
    }
}

container! {
    Vec by collect;
    Option by single;
}

macro_rules! plain {
    ($($ty:ty),+ $(,)?) => { $(
        impl<A: Terms, B: Terms> Term<A, B> for $ty {
            type Out = Self;
            fn translate<L: Translate<A, B>>(
                self,
                _: &'static str,
                _: &mut L,
            ) -> Result<Self, L::Error> {
                Ok(self)
            }
        }
        impl Walk for $ty {
            fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
            fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
        }
    )+ };
}

plain! {
    bool,
    usize,
    NodeId,
    LatticeKind,
    FoundShape,
    FixedTriangles,
    SurfaceSide,
}

macro_rules! choices {
    ($(
        $(#[$doc:meta])*
        $name:ident {
            $( $variant:ident { $( $field:ident: $kind:ty ),* $(,)? } ),+ $(,)?
        }
    )+) => { $(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case", deny_unknown_fields, bound = "T: WrittenTerms")]
        #[expect(missing_docs, reason = "fields follow the kernel operations")]
        pub enum $name<T: Terms> {
            $( $variant { $( $field: $kind ),* } ),+
        }

        impl<A: Terms, B: Terms> Term<A, B> for $name<A> {
            type Out = $name<B>;
            fn translate<L: Translate<A, B>>(
                self,
                _: &'static str,
                by: &mut L,
            ) -> Result<$name<B>, L::Error> {
                Ok(match self {
                    $( Self::$variant { $( $field ),* } => $name::$variant {
                        $( $field: $field.translate(stringify!($field), &mut *by)? ),*
                    } ),+
                })
            }
        }

        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
                match self {
                    $( Self::$variant { $( $field ),* } => { $( $field.leaves(&mut *out); )* } ),+
                }
            }
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                match self {
                    $( Self::$variant { $( $field ),* } => { $( $field.formulas(&mut *out); )* } ),+
                }
            }
        }
    )+ };
}

macro_rules! records {
    ($(
        $(#[$doc:meta])*
        $name:ident { $( $field:ident: $kind:ty ),+ $(,)? }
    )+) => { $(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields, bound = "T: WrittenTerms")]
        #[expect(missing_docs, reason = "fields follow the kernel operations")]
        pub struct $name<T: Terms> {
            $( pub $field: $kind ),+
        }

        impl<A: Terms, B: Terms> Term<A, B> for $name<A> {
            type Out = $name<B>;
            fn translate<L: Translate<A, B>>(
                self,
                _: &'static str,
                by: &mut L,
            ) -> Result<$name<B>, L::Error> {
                Ok($name { $( $field: self.$field.translate(stringify!($field), by)? ),+ })
            }
        }

        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
                $( self.$field.leaves(out); )+
            }
            fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
                $( self.$field.formulas(out); )+
            }
        }
    )+ };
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
        Loop { section: Section<T> },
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

    /// The solid that a step starts from.
    Base {
        Solid { solid: Nested<T> },
        Imported { solid: Seed<T> },
    }

    /// What a repair works on.
    Damaged {
        Solid { base: Base<T> },
        Triangles { triangles: FixedTriangles },
    }

    /// A solid from free-form surfaces, distances, trimmed bars or a repair.
    FreeformBody {
        Stock { base: Base<T> },
        ShapedExtrude {
            section: Section<T>,
            height: Positive<T>,
            twist: Turn<T>,
            end_scale: Number<T>,
            eased: bool,
            taper: Turn<T>,
            back: Distance<T>,
        },
        Surface { surface: Surface<T>, closing: Closing<T> },
        Implicit { shape: ImplicitGraph<T>, sampling: Cells<T> },
        TrimFrame {
            bars: Vec<FrameBar<T>>,
            ball: Option<Positive<T>>,
            several: bool,
            trim: Base<T>,
        },
        VoxelRepair { input: Damaged<T>, sampling: Cells<T>, leave_out_thin: bool },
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

    /// An edit of the solid before it.
    FreeformEdit {
        Feature { query: FeatureQuery<T>, pick: FeaturePick<T>, change: FeatureChange<T> },
        VoxelRepair { sampling: Cells<T>, leave_out_thin: bool },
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

impl<T: Terms> Surface<T> {
    fn fault(&self) -> Option<&'static str> {
        match self {
            Self::Through { rows, .. } | Self::Near { rows, .. } => {
                (!is_grid(rows)).then_some("a surface needs a rectangular grid of points")
            }
            Self::Controls { rows, weights, .. } => {
                let is_alike = |weights: &Vec<Vec<_>>| {
                    weights.len() == rows.len()
                        && weights.iter().zip(rows).all(|(w, r)| w.len() == r.len())
                };
                (!is_grid(rows) || !weights.as_ref().is_none_or(is_alike))
                    .then_some("control points and weights need the same rectangular grid")
            }
            Self::Loft { outlines, .. } => outlines
                .is_empty()
                .then_some("a loft needs at least one outline"),
            Self::SweepBetween { stops, .. } => {
                (stops.len() < 2).then_some("a sweep between outlines needs two of them")
            }
            Self::Sweep { .. } | Self::Patch { .. } => None,
        }
    }
}

impl<T: Terms> FeatureQuery<T> {
    fn has_empty_choice(&self) -> bool {
        self.rules.iter().any(|rule| match rule {
            FeatureRule::Any { of } => of.is_empty() || of.iter().any(Self::has_empty_choice),
            FeatureRule::Not { query } => query.has_empty_choice(),
            _ => false,
        })
    }
}

/// Resolves every leaf without building a solid.
struct Checked<'a, I> {
    model: &'a ModelParts,
    name: &'a Key,
    input: &'a I,
}

impl<I> Checked<'_, I> {
    fn sizes(&self, sizes: Vec<Sized<'_>>) -> Result<(), ModelError> {
        self.model.check_sizes(self.name.as_str(), sizes)
    }
}

impl<I: Fn(&Operand) -> Result<(), ModelError>> Translate<Planned, Planned> for Checked<'_, I> {
    type Error = ModelError;

    fn size(
        &mut self,
        measure: Measure,
        label: &'static str,
        size: Formula,
    ) -> Result<Formula, ModelError> {
        let sized = match measure {
            Measure::Positive => Sized::positive(label, &size),
            Measure::Length => Sized::length(label, &size),
            Measure::Angle => Sized::angle(label, &size),
            Measure::Number => Sized {
                positive: false,
                label,
                formula: &size,
                dimension: Dimension::NONE,
            },
        };
        self.sizes(vec![sized])?;
        Ok(size)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Result<PlannedPlane, ModelError> {
        self.sizes(plane.sizes())?;
        Ok(plane)
    }
    fn section(&mut self, section: PlannedSection) -> Result<PlannedSection, ModelError> {
        self.sizes(section.on.sizes())?;
        self.sizes(section.sketch.sizes())?;
        Ok(section)
    }
    fn outline(&mut self, outline: PlannedSketch) -> Result<PlannedSketch, ModelError> {
        self.sizes(outline.sizes())?;
        Ok(outline)
    }
    fn way(&mut self, way: PlannedDirection) -> Result<PlannedDirection, ModelError> {
        self.sizes(way.sizes())?;
        Ok(way)
    }
    fn motion(&mut self, motion: PlannedTransform) -> Result<PlannedTransform, ModelError> {
        motion.check_rigid(self.name)?;
        self.sizes(motion.sizes())?;
        Ok(motion)
    }
    fn stock(&mut self, stock: Operand) -> Result<Operand, ModelError> {
        (self.input)(&stock)?;
        Ok(stock)
    }
    fn seed(&mut self, seed: Arc<Solid>) -> Result<Arc<Solid>, ModelError> {
        Ok(seed)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Result<PlannedSampling, ModelError> {
        sampling.resolve(&self.model.parameters, self.name)?;
        Ok(sampling)
    }
}

impl<T: Terms> Base<T> {
    fn imported(&self) -> Option<&T::Seed> {
        match self {
            Self::Imported { solid } => Some(&solid.0),
            Self::Solid { .. } => None,
        }
    }
    fn imported_mut(&mut self) -> Option<&mut T::Seed> {
        match self {
            Self::Imported { solid } => Some(&mut solid.0),
            Self::Solid { .. } => None,
        }
    }
}

impl<T: Terms> FreeformBody<T> {
    /// The one solid of a body that can come from a file.
    pub fn imported(&self) -> Option<&T::Seed> {
        match self {
            Self::Stock { base }
            | Self::TrimFrame { trim: base, .. }
            | Self::VoxelRepair {
                input: Damaged::Solid { base },
                ..
            } => base.imported(),
            Self::VoxelRepair {
                input: Damaged::Triangles { .. },
                ..
            }
            | Self::ShapedExtrude { .. }
            | Self::Surface { .. }
            | Self::Implicit { .. } => None,
        }
    }

    /// The imported solid, to put another one in its place.
    pub fn imported_mut(&mut self) -> Option<&mut T::Seed> {
        match self {
            Self::Stock { base }
            | Self::TrimFrame { trim: base, .. }
            | Self::VoxelRepair {
                input: Damaged::Solid { base },
                ..
            } => base.imported_mut(),
            Self::VoxelRepair {
                input: Damaged::Triangles { .. },
                ..
            }
            | Self::ShapedExtrude { .. }
            | Self::Surface { .. }
            | Self::Implicit { .. } => None,
        }
    }

    /// Whether some of it came as finished faces, which no parameter changes.
    pub(super) fn has_fixed_faces(&self) -> bool {
        let is_scan = matches!(
            self,
            Self::VoxelRepair {
                input: Damaged::Triangles { .. },
                ..
            }
        );
        is_scan || self.imported().is_some()
    }
}

impl FreeformBody<Planned> {
    /// The finished solid that this body is, if it comes from a file.
    pub(super) fn seed(&self) -> Option<&Arc<Solid>> {
        match self {
            Self::Stock { base } => base.imported(),
            _ => None,
        }
    }

    /// Every drawing and every nested solid in it.
    pub fn sketches_and_stocks(&self) -> (Vec<&PlannedSketch>, Vec<&Operand>) {
        let mut leaves = vec![];
        self.leaves(&mut leaves);
        let mut all = (vec![], vec![]);
        for leaf in leaves {
            match leaf {
                Leaf::Sketch(sketch) => all.0.push(sketch),
                Leaf::Stock(stock) => all.1.push(stock),
            }
        }
        all
    }

    pub(super) fn inputs<'a>(
        &'a self,
        name: &'a Key,
        rules: &mut Vec<Constraint<'a>>,
        inputs: &mut Vec<&'a Operand>,
    ) {
        let (sketches, stocks) = self.sketches_and_stocks();
        let own = sketches.into_iter().flat_map(PlannedSketch::rules);
        rules.extend(own.map(|rule| (name, Origin::Authored, rule)));
        inputs.extend(stocks);
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        self.formulas(&mut all);
        all
    }

    pub(super) fn check(
        &self,
        model: &ModelParts,
        name: &Key,
        input: &impl Fn(&Operand) -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let fault = match self {
            Self::Surface { surface, .. } => surface.fault(),
            Self::TrimFrame { bars, .. } => {
                bars.is_empty().then_some("a frame needs at least one bar")
            }
            Self::VoxelRepair {
                input: Damaged::Triangles { triangles },
                ..
            } => triangles
                .places()
                .is_empty()
                .then_some("a repair needs triangles"),
            _ => None,
        };
        if let Some(why) = fault {
            return Err(ModelError::InvalidShape {
                feature: name.clone(),
                why,
            });
        }
        let mut leaves = Checked { model, name, input };
        self.clone().translate("", &mut leaves).map(drop)
    }
}

impl FreeformEdit<Planned> {
    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = vec![];
        self.formulas(&mut all);
        all
    }

    pub(super) fn check(&self, model: &ModelParts, name: &Key) -> Result<(), ModelError> {
        let fault = match self {
            Self::Feature { query, .. } if query.has_empty_choice() => {
                Some("a choice between feature queries needs at least one")
            }
            Self::Feature {
                pick: FeaturePick::Listed { index, count },
                ..
            } if index >= count => Some("the feature is past the end of its list"),
            _ => None,
        };
        if let Some(why) = fault {
            return Err(ModelError::InvalidShape {
                feature: name.clone(),
                why,
            });
        }
        let mut leaves = Checked {
            model,
            name,
            input: &|_: &Operand| Ok(()),
        };
        self.clone().translate("", &mut leaves).map(drop)
    }
}

/// The terms of the kernel, for one set of parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Evaluated;

impl Terms for Evaluated {
    type Size = f64;
    type Plane = Plane;
    type Section = k::Sheet;
    type Outline = k::Profile;
    type Way = Direction;
    type Motion = Affine;
    type Stock = Arc<Solid>;
    type Seed = Arc<Solid>;
    type Sampling = k::Sampling;
}

struct Evaluation<'a> {
    build: &'a Build<'a>,
    states: &'a mut Vec<SketchState>,
}

impl Translate<Planned, Evaluated> for Evaluation<'_> {
    type Error = RebuildError;

    fn size(&mut self, _: Measure, _: &'static str, size: Formula) -> Result<f64, RebuildError> {
        self.build.value(&size)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Result<Plane, RebuildError> {
        self.build.plane(&plane)
    }
    fn section(&mut self, section: PlannedSection) -> Result<k::Sheet, RebuildError> {
        self.build.sheet(&section.on, &section.sketch, self.states)
    }
    fn outline(&mut self, outline: PlannedSketch) -> Result<k::Profile, RebuildError> {
        let on = PlannedPlane::xy();
        self.build
            .profile(&self.build.sheet(&on, &outline, self.states)?)
    }
    fn way(&mut self, way: PlannedDirection) -> Result<Direction, RebuildError> {
        way.resolve(self.build.parameters)
            .map_err(|e| self.build.step.frame(e))
    }
    fn motion(&mut self, motion: PlannedTransform) -> Result<Affine, RebuildError> {
        let place = motion.resolve(self.build.parameters);
        place.map(|p| p.map()).map_err(|e| self.build.step.frame(e))
    }
    fn stock(&mut self, stock: Operand) -> Result<Arc<Solid>, RebuildError> {
        self.build.input(&stock, self.states)
    }
    fn seed(&mut self, seed: Arc<Solid>) -> Result<Arc<Solid>, RebuildError> {
        Ok(seed)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Result<k::Sampling, RebuildError> {
        self.build.sampling(&sampling)
    }
}

/// Why the kernel refused an evaluated recipe, in its words.
struct Refused(String);

impl<E: std::error::Error> From<E> for Refused {
    fn from(e: E) -> Self {
        Self(e.to_string())
    }
}

type Made<X> = Result<X, Refused>;

fn at(p: &Point<Evaluated>) -> V3 {
    let [x, y, z] = p.0;
    v3(x, y, z)
}

fn places(points: &[Point<Evaluated>]) -> Vec<V3> {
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
            Self::Loop { section } => {
                let [profile] = section.0.drawing().profiles() else {
                    return Err(Refused("an outline needs one closed area".into()));
                };
                let [outline] = profile.loops() else {
                    return Err(Refused("an outline has no holes".into()));
                };
                outline.on(section.0.plane())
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
    fn wire(&self) -> Made<Wire> {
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

impl PathTwist<Evaluated> {
    fn kernel(&self) -> k::SweepTwist {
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
            frame: match &self.frame {
                PathFrame::Steady {} => k::SweepFrame::Steady,
                PathFrame::Bending {} => k::SweepFrame::Bending,
                PathFrame::Upright { way } => k::SweepFrame::Upright(way.0),
                PathFrame::Toward { path } => k::SweepFrame::Toward(path.wire()?),
            },
            up: self.up.0,
            twist: self.twist.kernel(),
            size: self.size.kernel()?,
            bulge: self.bulge.0,
            tolerance: Tolerance::STANDARD,
        })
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
                let path = along.path.wire()?;
                k::FreeSurface::sweep(&outline.0.loops()[0], &path, &along.options()?)?
            }
            Self::SweepBetween { stops, along } => {
                let stop = |s: &OutlineStop<Evaluated>| k::SweepStop {
                    at: s.share.0,
                    profile: s.outline.0.clone(),
                };
                let stops: Vec<_> = stops.iter().map(stop).collect();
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

    fn closed(&self, closing: &Closing<Evaluated>) -> Made<Solid> {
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
            Self::Moved { shape, by } => of(shape).moved(by.0)?,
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
    fn kernel(&self) -> Made<k::Implicit> {
        let mut known = Vec::with_capacity(self.0.len());
        for node in &self.0 {
            let shape = node.kernel(&known)?;
            known.push(shape);
        }
        Ok(known.pop().ok_or(ImplicitGraphError::Empty)?)
    }
}

impl Base<Evaluated> {
    fn solid(&self) -> &Solid {
        match self {
            Self::Solid { solid } => &solid.0,
            Self::Imported { solid } => &solid.0,
        }
    }
}

/// Bars that end at the very same place share a point, as the SDK joins them.
fn frame(
    bars: &[FrameBar<Evaluated>],
    ball: Option<f64>,
    several: bool,
    trim: &Solid,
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
        trim: Some(trim),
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

fn repaired(mesh: &k::Mesh, sampling: k::Sampling, leave_out_thin: bool) -> Made<Solid> {
    let thin = if leave_out_thin {
        k::ThinParts::LeaveOut
    } else {
        k::ThinParts::Refuse
    };
    Ok(mesh.voxel_repair(sampling, thin)?)
}

impl FreeformBody<Evaluated> {
    fn solid(&self) -> Made<Solid> {
        match self {
            Self::Stock { base } => Ok(base.solid().clone()),
            Self::ShapedExtrude {
                section,
                height,
                twist,
                end_scale,
                eased,
                taper,
                back,
            } => {
                let options = k::ExtrudeOptions {
                    twist: twist.0,
                    end_scale: end_scale.0,
                    law: if *eased {
                        k::ScaleLaw::SCurve
                    } else {
                        k::ScaleLaw::Linear
                    },
                    taper: taper.0,
                    back: back.0,
                    tolerance: Tolerance::STANDARD,
                };
                Ok(section.0.extrude_shaped(height.0, &options)?)
            }
            Self::Surface { surface, closing } => surface.closed(closing),
            Self::Implicit { shape, sampling } => Ok(shape.kernel()?.to_solid(sampling.0)?),
            Self::TrimFrame {
                bars,
                ball,
                several,
                trim,
            } => frame(bars, ball.as_ref().map(|r| r.0), *several, trim.solid()),
            Self::VoxelRepair {
                input,
                sampling,
                leave_out_thin,
            } => {
                let mesh = match input {
                    Damaged::Solid { base } => base.solid().to_mesh(),
                    Damaged::Triangles { triangles } => k::Mesh::from_places(triangles.places())?,
                };
                repaired(&mesh, sampling.0, *leave_out_thin)
            }
        }
    }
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
}

impl FreeformEdit<Evaluated> {
    fn solid(&self, base: &Solid) -> Made<Solid> {
        let (query, pick, change) = match self {
            Self::VoxelRepair {
                sampling,
                leave_out_thin,
            } => return repaired(&base.to_mesh(), sampling.0, *leave_out_thin),
            Self::Feature {
                query,
                pick,
                change,
            } => (query, pick, change),
        };
        let topology = base.topology()?;
        let features = topology.features();
        let finder = query.finder();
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

impl Build<'_> {
    pub(super) fn freeform(
        &self,
        body: &FreeformBody<Planned>,
        states: &mut Vec<SketchState>,
    ) -> Result<Solid, RebuildError> {
        let mut leaves = Evaluation {
            build: self,
            states,
        };
        let body = body.clone().translate("", &mut leaves)?;
        body.solid().map_err(|Refused(why)| self.failure(why))
    }

    pub(super) fn freeform_edit(
        &self,
        edit: &FreeformEdit<Planned>,
        base: &Solid,
    ) -> Result<Solid, RebuildError> {
        let mut leaves = Evaluation {
            build: self,
            states: &mut vec![],
        };
        let edit = edit.clone().translate("", &mut leaves)?;
        edit.solid(base).map_err(|Refused(why)| self.failure(why))
    }
}
