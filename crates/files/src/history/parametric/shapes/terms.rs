//! The leaves of a solid recipe in the model, in an archive and in the kernel.
//!
//! One set of recipe types serves all three. [`Terms`] says what a size, a sketch or a nested solid
//! is in each of them, and [`Translate`] takes a recipe from one to the next. The macros derive that
//! walk and the walk over all formulas from the same list of fields, so neither can miss one that
//! the other has.
use super::sampling::PlannedSampling;
use super::solid_op::{PlannedSolid, SolidRecipe};
use super::surface_detail::PlannedHeightMap;
use super::*;
use crate::parametric::{
    Boolean, PatternLayout, PlannedArea, PlannedDirection, PlannedDrawing, PlannedDrillHead,
    PlannedEdgeFilter, Support,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeSet;
use std::fmt::Debug;

macro_rules! terms {
    ($( $(#[$doc:meta])* $name:ident by $method:ident = $planned:ty => $evaluated:ty; )+) => {
        /// What the leaves of a recipe are made of.
        pub trait Terms: Clone + Debug + PartialEq {
            /// A length, an angle or a plain number.
            type Size: Clone + Debug + PartialEq;
            $( $(#[$doc])* type $name: Clone + Debug + PartialEq; )+
        }

        /// Terms that an archive can hold.
        pub trait WrittenTerms: Terms<
            Size: Serialize + DeserializeOwned,
            $( $name: Serialize + DeserializeOwned, )+
        > {}

        impl Terms for Planned {
            type Size = Formula;
            $( type $name = $planned; )+
        }

        impl Terms for Evaluated {
            type Size = f64;
            $( type $name = $evaluated; )+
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
            $( $(#[$doc])* fn $method(&mut self, own: A::$name) -> Result<B::$name, Self::Error>; )+
        }
    };
}

/// The terms of a [`ParametricModel`](crate::parametric::ParametricModel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planned;

/// The terms of the kernel, for one set of parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Evaluated;

terms! {
    /// A plane in space.
    Plane by plane = PlannedPlane => Plane;
    /// A drawing on a plane.
    Area by area = PlannedArea => k::Sheet;
    /// A drawing in its own coordinates.
    Outline by outline = PlannedDrawing => k::Drawing;
    /// A direction.
    Way by way = PlannedDirection => Direction;
    /// A rigid motion.
    Motion by motion = PlannedTransform => k::Placement;
    /// A solid from the features that CAD files have.
    Stock by stock = Operand => Arc<Solid>;
    /// A finished solid from a file.
    Seed by seed = Arc<Solid> => Arc<Solid>;
    /// The cells of a grid.
    Sampling by sampling = PlannedSampling => k::Sampling;
    /// Another solid operation.
    Inner by inner = Box<PlannedSolid> => Arc<Solid>;
    /// A solid with steps of its own.
    Recipe by recipe = Box<SolidRecipe> => Arc<Solid>;
    /// A face by the feature that made it.
    Face by face = FaceName => FaceName;
    /// Conditions that choose edges.
    Edges by edges = Vec<PlannedEdgeFilter> => k::EdgeFinder;
    /// A plane or a flat face that a tool stands on.
    Rest by rest = Support => Support;
    /// The mouth of a drilled hole.
    Head by head = PlannedDrillHead => k::DrillHead;
    /// The places of copies.
    Layout by layout = PatternLayout => Vec<Affine>;
    /// Rows of heights.
    Heights by heights = PlannedHeightMap => Arc<k::HeightMap>;
    /// The name of an earlier step.
    Named by named = Key => Key;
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
    /// A whole number from 1 on.
    Count,
    /// A size whose owner checks it.
    Owned,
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
pub(super) enum Leaf<'a> {
    Sketch(&'a PlannedSketch),
    Stock(&'a Operand),
    Recipe(&'a SolidRecipe),
    /// A finished solid from a file
    Seed,
    /// Finished faces that no parameter changes
    Fixed,
}

pub(super) trait Walk {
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
        impl From<Formula> for $name<Planned> {
            fn from(size: Formula) -> Self {
                Self(size)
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
    /// A whole number from 1 on.
    Count as Count;
}

leaf! {
    /// A plane.
    On(Plane) by plane;
    /// A drawing on a plane.
    Area(Area) by area;
    /// A drawing in its own coordinates.
    Outline(Outline) by outline;
    /// A direction.
    Way(Way) by way;
    /// A rigid motion.
    Motion(Motion) by motion;
    /// A solid from the features that CAD files have.
    Stock(Stock) by stock;
    /// A finished solid from a file. An edit keeps it as it is.
    Seed(Seed) by seed;
    /// The cells of a grid.
    Cells(Sampling) by sampling;
    /// Another solid operation.
    Inner(Inner) by inner;
    /// A solid with steps of its own.
    Recipe(Recipe) by recipe;
    /// A face by the feature that made it.
    Face(Face) by face;
    /// Conditions that choose edges.
    Edges(Edges) by edges;
    /// A plane or a flat face that a tool stands on.
    Rest(Rest) by rest;
    /// The mouth of a drilled hole.
    Head(Head) by head;
    /// The places of copies.
    Layout(Layout) by layout;
    /// Rows of heights.
    Heights(Heights) by heights;
    /// The name of an earlier step.
    Named(Named) by named;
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

impl From<PlannedSolid> for Inner<Planned> {
    fn from(solid: PlannedSolid) -> Self {
        Self(Box::new(solid))
    }
}

macro_rules! walk_leaf {
    ($( $name:ident $( |$own:ident, $all:ident| $leaves:expr )?; )+) => { $(
        impl Walk for $name<Planned> {
            fn leaves<'a>(&'a self, _out: &mut Vec<Leaf<'a>>) {
                $( let ($own, $all) = (&self.0, _out); $leaves; )?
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
    Rest;
    Head;
    Layout;
    Heights;
    Area |own, all| all.extend(own.drawing.sketches().into_iter().map(Leaf::Sketch));
    Outline |own, all| all.extend(own.sketches().into_iter().map(Leaf::Sketch));
    Stock |own, all| all.push(Leaf::Stock(own));
    Recipe |own, all| all.push(Leaf::Recipe(own));
}

impl Walk for Inner<Planned> {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        self.0.leaves(out);
    }
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        self.0.formulas(out);
    }
}

impl Walk for Seed<Planned> {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        out.push(Leaf::Seed);
    }
    fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
}

impl Walk for Face<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
}

impl Walk for Named<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, _: &mut Vec<&'a mut Formula>) {}
}

impl Walk for Edges<Planned> {
    fn leaves<'a>(&'a self, _: &mut Vec<Leaf<'a>>) {}
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        for rule in &mut self.0 {
            match rule {
                PlannedEdgeFilter::At(at) => out.extend(at),
                PlannedEdgeFilter::Along(way) => out.extend(way.formulas_mut()),
                _ => {}
            }
        }
    }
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

impl<A: Terms, B: Terms, X: Term<A, B>> Term<A, B> for Box<X> {
    type Out = Box<X::Out>;
    fn translate<L: Translate<A, B>>(
        self,
        label: &'static str,
        by: &mut L,
    ) -> Result<Self::Out, L::Error> {
        (*self).translate(label, by).map(Box::new)
    }
}

impl<X: Walk> Walk for Box<X> {
    fn leaves<'a>(&'a self, out: &mut Vec<Leaf<'a>>) {
        (**self).leaves(out);
    }
    fn formulas<'a>(&'a mut self, out: &mut Vec<&'a mut Formula>) {
        (**self).formulas(out);
    }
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
pub(super) use plain;

plain! { bool, usize, Boolean }

/// A choice of the kernel with a name in an archive.
macro_rules! mirror {
    ($( $(#[$doc:meta])* $name:ident { $( $variant:ident ),+ $(,)? } )+) => { $(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        #[expect(missing_docs, reason = "the names are those of the kernel")]
        pub enum $name { $( $variant ),+ }
        impl From<k::$name> for $name {
            fn from(own: k::$name) -> Self {
                match own { $( k::$name::$variant => Self::$variant ),+ }
            }
        }
        impl From<$name> for k::$name {
            fn from(own: $name) -> Self {
                match own { $( $name::$variant => Self::$variant ),+ }
            }
        }
    )+ };
}
pub(super) use mirror;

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

        impl<T: Terms> $name<T> {
            /// Its name in an archive.
            pub fn kind(&self) -> &'static str {
                match self {
                    $( Self::$variant { .. } => stringify!($variant) ),+
                }
            }
        }
    )+ };
}
pub(super) use choices;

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
pub(super) use records;

/// Resolves every leaf without building a solid.
pub(super) struct Checked<'a> {
    pub(super) model: &'a ModelParts,
    pub(super) name: &'a Key,
    /// The features whose faces it can name, for a step of a recipe
    pub(super) known: Option<&'a BTreeSet<&'a str>>,
}

impl Checked<'_> {
    pub(super) fn sizes(&self, sizes: Vec<Sized<'_>>) -> Result<(), ModelError> {
        self.model.check_sizes(self.name.as_str(), sizes)
    }

    pub(super) fn invalid(&self, why: &'static str) -> ModelError {
        ModelError::InvalidShape {
            feature: self.name.clone(),
            why,
        }
    }

    fn known_face(&self, face: &FaceName) -> Result<(), ModelError> {
        match self.known {
            Some(known) if !known.contains(face.feature_name()) => Err(ModelError::NotYet {
                feature: self.name.clone(),
                face: face.clone(),
            }),
            _ => Ok(()),
        }
    }
}

impl Translate<Planned, Planned> for Checked<'_> {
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
            Measure::Count => {
                let found = self.model.parameters.integer(&size, 1..=i32::MAX);
                found.map_err(|why| formula_error(self.name.as_str(), why))?;
                return Ok(size);
            }
            Measure::Owned => return Ok(size),
        };
        self.sizes(vec![sized])?;
        Ok(size)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Result<PlannedPlane, ModelError> {
        self.sizes(plane.sizes())?;
        Ok(plane)
    }
    fn area(&mut self, area: PlannedArea) -> Result<PlannedArea, ModelError> {
        self.sizes(area.on.sizes())?;
        area.drawing.check(self.name, self.model)?;
        Ok(area)
    }
    fn outline(&mut self, outline: PlannedDrawing) -> Result<PlannedDrawing, ModelError> {
        outline.check(self.name, self.model)?;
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
        self.sizes(stock.sizes())?;
        match &stock {
            Operand::Construction(body) => {
                if matches!(body.first.work, FirstWork::Imported(_)) {
                    return Err(ModelError::ImportedTool(self.name.clone()));
                }
                self.model.check_body(body.name.as_str(), body)?;
            }
            Operand::Shape(shape) => {
                if let Some(sketch) = shape.sketch() {
                    self.sizes(sketch.sizes())?;
                }
                self.model.check_shape(self.name, shape)?;
            }
            Operand::Mechanical(own) => own.check(self.name.as_str(), &self.model.parameters)?,
            Operand::Prism { sketch, .. } => self.sizes(sketch.sizes())?,
        }
        Ok(stock)
    }
    fn seed(&mut self, seed: Arc<Solid>) -> Result<Arc<Solid>, ModelError> {
        Ok(seed)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Result<PlannedSampling, ModelError> {
        sampling.resolve(&self.model.parameters, self.name)?;
        Ok(sampling)
    }
    fn inner(&mut self, inner: Box<PlannedSolid>) -> Result<Box<PlannedSolid>, ModelError> {
        let mut leaves = Checked {
            known: None,
            ..*self
        };
        inner.checked(&mut leaves).map(Box::new)
    }
    fn recipe(&mut self, recipe: Box<SolidRecipe>) -> Result<Box<SolidRecipe>, ModelError> {
        recipe.check(&self.model.parameters)?;
        Ok(recipe)
    }
    fn face(&mut self, face: FaceName) -> Result<FaceName, ModelError> {
        self.known_face(&face)?;
        Ok(face)
    }
    fn edges(
        &mut self,
        edges: Vec<PlannedEdgeFilter>,
    ) -> Result<Vec<PlannedEdgeFilter>, ModelError> {
        for rule in &edges {
            match rule {
                PlannedEdgeFilter::At(at) => self.sizes(lengths("at", at).collect())?,
                PlannedEdgeFilter::Along(way) => self.sizes(way.sizes())?,
                _ => {}
            }
        }
        Ok(edges)
    }
    fn rest(&mut self, rest: Support) -> Result<Support, ModelError> {
        match &rest {
            Support::Plane(plane) => self.sizes(plane.sizes())?,
            Support::Face(face) => self.known_face(face)?,
            Support::FaceOffset { face, offset } => {
                self.known_face(face)?;
                self.sizes(vec![Sized::length("offset", offset)])?;
            }
        }
        Ok(rest)
    }
    fn head(&mut self, head: PlannedDrillHead) -> Result<PlannedDrillHead, ModelError> {
        self.sizes(head.sizes())?;
        Ok(head)
    }
    fn layout(&mut self, layout: PatternLayout) -> Result<PatternLayout, ModelError> {
        self.sizes(layout.sizes())?;
        let counts = layout.counts(&self.model.parameters);
        counts.map_err(|why| formula_error(self.name.as_str(), why))?;
        Ok(layout)
    }
    fn heights(&mut self, heights: PlannedHeightMap) -> Result<PlannedHeightMap, ModelError> {
        heights.resolve(&self.model.parameters, self.name)?;
        Ok(heights)
    }
    fn named(&mut self, name: Key) -> Result<Key, ModelError> {
        if self
            .known
            .is_some_and(|known| known.contains(name.as_str()))
        {
            return Ok(name);
        }
        Err(ModelError::Missing {
            by: self.name.to_string(),
            name: name.to_string(),
        })
    }
}

pub(super) struct Evaluation<'a> {
    pub(super) build: &'a Build<'a>,
    pub(super) states: &'a mut Vec<SketchState>,
}

impl Translate<Planned, Evaluated> for Evaluation<'_> {
    type Error = RebuildError;

    fn size(&mut self, _: Measure, _: &'static str, size: Formula) -> Result<f64, RebuildError> {
        self.build.value(&size)
    }
    fn plane(&mut self, plane: PlannedPlane) -> Result<Plane, RebuildError> {
        self.build.plane(&plane)
    }
    fn area(&mut self, area: PlannedArea) -> Result<k::Sheet, RebuildError> {
        let plane = self.build.plane(&area.on)?;
        let drawing = self.build.drawing(&area.drawing, plane, self.states)?;
        Ok(drawing.on(plane))
    }
    fn outline(&mut self, outline: PlannedDrawing) -> Result<k::Drawing, RebuildError> {
        let plane = self.build.plane(&PlannedPlane::xy())?;
        self.build.drawing(&outline, plane, self.states)
    }
    fn way(&mut self, way: PlannedDirection) -> Result<Direction, RebuildError> {
        way.resolve(self.build.parameters)
            .map_err(|e| self.build.step.frame(e))
    }
    fn motion(&mut self, motion: PlannedTransform) -> Result<k::Placement, RebuildError> {
        let place = motion.resolve(self.build.parameters);
        place.map_err(|e| self.build.step.frame(e))
    }
    fn stock(&mut self, stock: Operand) -> Result<Arc<Solid>, RebuildError> {
        self.build.input(&stock, self.states)
    }
    fn seed(&mut self, seed: Arc<Solid>) -> Result<Arc<Solid>, RebuildError> {
        Ok(seed)
    }
    fn sampling(&mut self, sampling: PlannedSampling) -> Result<k::Sampling, RebuildError> {
        let found = sampling.resolve(self.build.parameters, self.build.step.name);
        found.map_err(|e| self.build.failure(e))
    }
    fn inner(&mut self, inner: Box<PlannedSolid>) -> Result<Arc<Solid>, RebuildError> {
        self.build.solid_op(*inner, self.states)
    }
    fn recipe(&mut self, recipe: Box<SolidRecipe>) -> Result<Arc<Solid>, RebuildError> {
        let grown = recipe.grown(self.build.step.part, self.build.parameters);
        let (mut growing, _) = grown?;
        self.states.append(&mut growing.sketches);
        Ok(growing.solid)
    }
    fn face(&mut self, face: FaceName) -> Result<FaceName, RebuildError> {
        Ok(face)
    }
    fn edges(&mut self, edges: Vec<PlannedEdgeFilter>) -> Result<k::EdgeFinder, RebuildError> {
        self.build.edge_finder(&edges)
    }
    fn rest(&mut self, rest: Support) -> Result<Support, RebuildError> {
        Ok(rest)
    }
    fn head(&mut self, head: PlannedDrillHead) -> Result<k::DrillHead, RebuildError> {
        self.build.step.drill_head(self.build.parameters, &head)
    }
    fn layout(&mut self, layout: PatternLayout) -> Result<Vec<Affine>, RebuildError> {
        let maps = layout.maps(self.build.parameters);
        maps.map(|maps| maps.into_iter().collect())
            .map_err(|e| self.build.step.frame(e))
    }
    fn heights(&mut self, heights: PlannedHeightMap) -> Result<Arc<k::HeightMap>, RebuildError> {
        let found = heights.resolve(self.build.parameters, self.build.step.name);
        found.map_err(|e| self.build.failure(e))
    }
    fn named(&mut self, name: Key) -> Result<Key, RebuildError> {
        Ok(name)
    }
}
