//! What a program that ran remembers of the solids it made with the kernel.
//!
//! A step records its arguments in the same recipe types that the model has, with [`Recorded`]
//! terms. So lowering only translates leaves and cannot lose an option.
use std::convert::Infallible;

use feruscad_files::parametric::terms::{
    Area, Cells, Count, Distance, Inner, Measure, Number, On, Outline as Laid, Planned, Point,
    Positive, Seed, Term, Terms, Translate, Turn,
};
use feruscad_files::parametric::{
    PatternLayout, PlannedArea, PlannedDrawing, PlannedEdgeFilter, PlannedSampling, PlannedSolid,
    SolidOp, SolidRecipe, Words, surface_detail,
};
use feruscad_kernel as kernel;

use super::*;
use crate::field::{Resolution, Sampling};
use crate::parametric::{DrawingRecipe, EdgeFilter, Outline, ScopeTag};
use crate::{Angle, DimPlane, HeightMap, Name, Solid};

/// The arguments of a step, or why the model cannot hold them
pub(crate) type Record<T> = std::result::Result<T, &'static str>;

/// The terms of a program that ran
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recorded;

impl Terms for Recorded {
    type Size = Given;
    type Plane = Shared<DimPlane>;
    type Area = Shared<Drawn>;
    type Outline = Shared<DrawingRecipe>;
    type Way = crate::Direction;
    type Motion = Travel;
    /// Solids of classic features are inputs of a step, so an operation never holds one itself
    type Stock = Infallible;
    type Seed = Arc<kernel::Solid>;
    type Sampling = Spacing;
    type Inner = Within;
    type Recipe = NamedSolid;
    type Face = FaceOrigin;
    type Edges = EdgeOrigin;
    type Rest = Shared<DimPlane>;
    type Head = Infallible;
    type Layout = Infallible;
    type Heights = HeightMap;
    /// How many edits before this one it was
    type Named = usize;
}

/// A solid operation of a program that ran
pub(crate) type RecordedOp = SolidOp<Recorded>;

/// A number that a program gave, in mm, degrees or without a unit
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Given {
    /// One of many in a table, or the outcome of a function. It gets no parameter
    Fixed(f64),
    /// A size that gets a parameter. Clones are the same size, so they share it
    Size(Arc<f64>),
    /// The same with a name and a unit of its own, for sizes whose field has none
    Named(&'static str, Measure, Arc<f64>),
    /// A length with a formula
    Length(Dim<Length>),
    /// An angle with a formula
    Angle(Dim<Angle>),
    /// A number with a formula
    Number(Dim<f64>),
}

/// Something that has parameters at its address, so that all of its users share them
#[derive(Debug)]
pub(crate) struct Shared<T>(Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> From<Arc<T>> for Shared<T> {
    fn from(own: Arc<T>) -> Self {
        Self(own)
    }
}

/// A drawing where it lies in space
#[derive(Debug)]
pub(crate) struct Drawn {
    drawing: Arc<DrawingRecipe>,
    plane: Plane,
}

/// A rigid motion
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Travel {
    Shift([Given; 3]),
    Placed(PlannedTransform),
}

/// The cells of a grid
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spacing {
    detail: Detail,
    padding: Option<Given>,
}

#[derive(Clone, Debug, PartialEq)]
enum Detail {
    Cell(Given),
    Across(Given),
}

/// A solid inside of another operation
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Within {
    /// One of the solids that the step got, by its place among them
    Tool(usize),
    /// A solid from a file, as it is
    Imported(Arc<kernel::Solid>),
    /// Another operation of the same step
    Op(Box<RecordedOp>),
}

/// A solid with a name of its own, such as the body of a part
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NamedSolid {
    pub(super) name: Name,
    pub(super) solid: Within,
}

pub(super) fn given(x: f64) -> Given {
    Given::Size(Arc::new(x))
}

pub(super) fn long(length: Length) -> Positive<Recorded> {
    Positive(given(length.in_mm()))
}

pub(super) fn far(length: Length) -> Distance<Recorded> {
    Distance(given(length.in_mm()))
}

pub(super) fn turn(angle: Angle) -> Turn<Recorded> {
    Turn(given(angle.in_degrees()))
}

pub(super) fn number(x: f64) -> Number<Recorded> {
    Number(given(x))
}

pub(super) fn count(n: usize) -> Count<Recorded> {
    Count(given(n as f64))
}

pub(super) fn fixed(x: f64) -> Number<Recorded> {
    Number(Given::Fixed(x))
}

pub(super) fn still(length: Length) -> Given {
    Given::Fixed(length.in_mm())
}

pub(super) fn point(at: Point3) -> Point<Recorded> {
    let V3 { x, y, z } = at.into();
    Point([x, y, z].map(given))
}

pub(super) fn points(all: &[Point3]) -> Vec<Point<Recorded>> {
    all.iter().copied().map(point).collect()
}

pub(super) fn fixed_point(V3 { x, y, z }: V3) -> Point<Recorded> {
    Point([x, y, z].map(Given::Fixed))
}

pub(super) fn driven(size: &Dim<Length>) -> Given {
    if size.is_literal() {
        given(size.value().in_mm())
    } else {
        Given::Length(size.clone())
    }
}

pub(super) fn driven_turn(angle: &Dim<Angle>) -> Turn<Recorded> {
    Turn(if angle.is_literal() {
        given(angle.value().in_degrees())
    } else {
        Given::Angle(angle.clone())
    })
}

pub(super) fn driven_count(count: &Dim<f64>) -> Count<Recorded> {
    Count(if count.is_literal() {
        given(count.value())
    } else {
        Given::Number(count.clone())
    })
}

pub(super) fn driven_point(at: &DimPoint3) -> Point<Recorded> {
    Point([&at.x, &at.y, &at.z].map(driven))
}

/// A place whose plain numbers get no parameters
pub(super) fn held_point(at: &DimPoint3) -> Point<Recorded> {
    Point([&at.x, &at.y, &at.z].map(|size| Given::Length(size.clone())))
}

pub(super) fn on(plane: crate::Plane) -> On<Recorded> {
    On(Arc::new(DimPlane::from(plane)).into())
}

pub(super) fn area(drawing: impl Into<Arc<DrawingRecipe>>, plane: crate::Plane) -> Area<Recorded> {
    let (drawing, plane) = (drawing.into(), plane.0);
    Area(Arc::new(Drawn { drawing, plane }).into())
}

pub(super) fn outline(drawing: &Arc<DrawingRecipe>) -> Laid<Recorded> {
    Laid(Arc::clone(drawing).into())
}

/// The solid that a step got at this place
pub(super) fn tool(place: usize) -> Inner<Recorded> {
    Inner(Within::Tool(place))
}

fn spacing(own: Sampling, size: impl Fn(f64) -> Given) -> Cells<Recorded> {
    Cells(Spacing {
        detail: match own.1 {
            Resolution::Cell(cell) => Detail::Cell(size(cell.in_mm())),
            Resolution::Across(cells) => Detail::Across(size(cells as f64)),
        },
        padding: own.2.map(|cells| size(cells as f64)),
    })
}

pub(super) fn sampling(own: Sampling) -> Cells<Recorded> {
    spacing(own, given)
}

/// A grid without parameters
pub(super) fn fixed_sampling(own: Sampling) -> Cells<Recorded> {
    spacing(own, Given::Fixed)
}

/// The scopes behind the formulas of a recipe
struct Tags(ScopeTag);

type Seen<T> = std::result::Result<T, Infallible>;

impl Tags {
    fn seen<T>(&mut self, own: T, tag: ScopeTag) -> Seen<T> {
        self.0 = self.0.with(tag);
        Ok(own)
    }
}

pub(super) fn tag_of<T: Term<Recorded, Recorded> + Clone>(own: &T) -> ScopeTag {
    let mut tags = Tags(ScopeTag::Literal);
    let Ok(_) = own.clone().translate("", &mut tags);
    tags.0
}

impl Translate<Recorded, Recorded> for Tags {
    type Error = Infallible;

    fn size(&mut self, _: Measure, _: &'static str, size: Given) -> Seen<Given> {
        let tag = match &size {
            Given::Length(own) => own.tag(),
            Given::Angle(own) => own.tag(),
            Given::Number(own) => own.tag(),
            Given::Fixed(_) | Given::Size(_) | Given::Named(..) => ScopeTag::Literal,
        };
        self.seen(size, tag)
    }
    fn plane(&mut self, own: Shared<DimPlane>) -> Seen<Shared<DimPlane>> {
        let tag = own.0.height.as_ref().map_or(ScopeTag::Literal, Dim::tag);
        self.seen(own, tag)
    }
    fn area(&mut self, own: Shared<Drawn>) -> Seen<Shared<Drawn>> {
        let tag = own.0.drawing.tag();
        self.seen(own, tag)
    }
    fn outline(&mut self, own: Shared<DrawingRecipe>) -> Seen<Shared<DrawingRecipe>> {
        let tag = own.0.tag();
        self.seen(own, tag)
    }
    fn way(&mut self, own: crate::Direction) -> Seen<crate::Direction> {
        Ok(own)
    }
    fn motion(&mut self, own: Travel) -> Seen<Travel> {
        Ok(own)
    }
    fn stock(&mut self, own: Infallible) -> Seen<Infallible> {
        match own {}
    }
    fn seed(&mut self, own: Arc<kernel::Solid>) -> Seen<Arc<kernel::Solid>> {
        Ok(own)
    }
    fn sampling(&mut self, own: Spacing) -> Seen<Spacing> {
        Ok(own)
    }
    fn inner(&mut self, own: Within) -> Seen<Within> {
        Ok(match own {
            Within::Op(op) => Within::Op(op.translate("", self)?),
            Within::Tool(_) | Within::Imported(_) => own,
        })
    }
    fn recipe(&mut self, own: NamedSolid) -> Seen<NamedSolid> {
        let solid = self.inner(own.solid)?;
        Ok(NamedSolid { solid, ..own })
    }
    fn face(&mut self, own: FaceOrigin) -> Seen<FaceOrigin> {
        Ok(own)
    }
    fn edges(&mut self, own: EdgeOrigin) -> Seen<EdgeOrigin> {
        let tag = match &own {
            EdgeOrigin::Filter(rules) => ScopeTag::all(rules.iter().map(|rule| match rule {
                EdgeFilter::At(place) => place.tag(),
                _ => ScopeTag::Literal,
            })),
            EdgeOrigin::Named(_) | EdgeOrigin::Geometric => ScopeTag::Literal,
        };
        self.seen(own, tag)
    }
    fn rest(&mut self, own: Shared<DimPlane>) -> Seen<Shared<DimPlane>> {
        self.plane(own)
    }
    fn head(&mut self, own: Infallible) -> Seen<Infallible> {
        match own {}
    }
    fn layout(&mut self, own: Infallible) -> Seen<Infallible> {
        match own {}
    }
    fn heights(&mut self, own: HeightMap) -> Seen<HeightMap> {
        Ok(own)
    }
    fn named(&mut self, own: usize) -> Seen<usize> {
        Ok(own)
    }
}

/// A recorded step with the scope that its formulas need
#[derive(Clone, Debug)]
pub(crate) struct Recording<T> {
    recipe: Record<T>,
    tag: ScopeTag,
}

impl<T: Term<Recorded, Recorded> + Clone> Recording<T> {
    pub(super) fn new(recipe: Record<T>) -> Self {
        let tag = recipe.as_ref().map_or(ScopeTag::Literal, tag_of);
        Self { recipe, tag }
    }
}

impl<T> Recording<T> {
    pub(crate) fn tag(&self) -> ScopeTag {
        self.tag
    }

    pub(crate) fn recipe(&self) -> Record<&T> {
        self.recipe.as_ref().map_err(|&why| why)
    }
}

impl Solid {
    /// Keeps the operation that made it out of these solids
    pub(crate) fn of_op(self, op: impl Into<Recording<RecordedOp>>, tools: &[&Self]) -> Self {
        let tools = tools.iter().map(|tool| tool.recipe().clone()).collect();
        self.with_recipe(Recipe::Op {
            op: Box::new(op.into()),
            tools,
        })
    }
}

impl<T: Term<Recorded, Recorded> + Clone> From<T> for Recording<T> {
    fn from(own: T) -> Self {
        Self::new(Ok(own))
    }
}

/// Whose faces a step can name
pub(super) enum Faces<'a> {
    /// Those of the solids that an operation puts together
    OfInputs(Names),
    /// Those of the solid before an edit. Any other solid only shows where a skin is, and none of its
    /// faces are in the part
    OfStock(&'a Names),
}

/// Translates the leaves of one step into those of the model
pub(super) struct Lowering<'p, 's> {
    pub(super) plan: &'p mut Plan<'s>,
    pub(super) tools: &'p [Arc<Recipe>],
    pub(super) name: &'p Key,
    pub(super) faces: Faces<'p>,
    /// The names of the stock and of all edits before this one
    pub(super) earlier: &'p [Key],
}

/// A drawing in its own coordinates, where a formula can move it
fn planned_drawing(own: &DrawingRecipe, sizes: &mut Dimensions) -> Result<PlannedDrawing> {
    let (shift, drawing) = match &*own.outer.outline {
        Outline::Text(text, font, size) if own.holes.is_empty() => {
            let text = PlannedDrawing::Text {
                font: sizes.font(font)?,
                words: Words::Fixed(text.clone()),
                size: sizes.size(&*own.outer.outline, "text_size", size),
                align: Default::default(),
            };
            (own.outer.shift.clone(), text)
        }
        _ => {
            let (shift, drawing) = own.anchored()?;
            (shift, drawing.sketch(sizes)?.into())
        }
    };
    if shift == Point2::ORIGIN.into() {
        return Ok(drawing);
    }
    Ok(PlannedDrawing::Moved {
        base: Box::new(drawing),
        by: Box::new([exact(&shift.x), exact(&shift.y)]),
    })
}

fn level(plane: &Plane, height: Option<&Dim<Length>>, sizes: &mut Dimensions) -> PlannedPlane {
    shapes::section_plane(plane, height, [Formula::mm(0.), Formula::mm(0.)], sizes)
}

impl Translate<Recorded, Planned> for Lowering<'_, '_> {
    type Error = Error;

    fn size(&mut self, measure: Measure, label: &'static str, size: Given) -> Result<Formula> {
        let sizes = &mut *self.plan.sizes;
        let (measure, label, size) = match size {
            Given::Length(own) => return Ok(exact(&own)),
            Given::Angle(own) => return Ok(exact(&own)),
            Given::Number(own) => return Ok(exact(&own)),
            Given::Fixed(x) => {
                return match measure {
                    Measure::Positive | Measure::Length => Ok(Formula::mm(x)),
                    Measure::Angle => Ok(Formula::degrees(x)),
                    Measure::Number | Measure::Count => Ok(Formula::number(x)),
                    Measure::Owned => Err(no_unit(label)),
                };
            }
            Given::Named(label, measure, size) => (measure, label, size),
            Given::Size(size) => (measure, label, size),
        };
        match measure {
            Measure::Positive | Measure::Length => {
                Ok(sizes.size(&*size, label, &Dim::fixed(Length::mm(*size))))
            }
            Measure::Angle => Ok(sizes.size(&*size, label, &Dim::fixed(Angle::degrees(*size)))),
            Measure::Number | Measure::Count => Ok(sizes.size(&*size, label, &Dim::fixed(*size))),
            Measure::Owned => Err(no_unit(label)),
        }
    }

    fn plane(&mut self, own: Shared<DimPlane>) -> Result<PlannedPlane> {
        let DimPlane { plane, height } = &*own.0;
        Ok(level(&plane.0, height.as_ref(), self.plan.sizes))
    }

    fn area(&mut self, own: Shared<Drawn>) -> Result<PlannedArea> {
        let Drawn { drawing, plane } = &*own.0;
        Ok(PlannedArea {
            on: level(plane, None, self.plan.sizes),
            drawing: planned_drawing(drawing, self.plan.sizes)?,
        })
    }

    fn outline(&mut self, own: Shared<DrawingRecipe>) -> Result<PlannedDrawing> {
        planned_drawing(&own.0, self.plan.sizes)
    }

    fn way(&mut self, way: crate::Direction) -> Result<PlannedDirection> {
        Ok(direction(way))
    }

    fn motion(&mut self, by: Travel) -> Result<PlannedTransform> {
        let [x, y, z] = match by {
            Travel::Placed(own) => return Ok(own),
            Travel::Shift(by) => by,
        };
        let mut size = |own| self.size(Measure::Length, "by", own);
        Ok(PlannedTransform::Translate([size(x)?, size(y)?, size(z)?]))
    }

    fn stock(&mut self, own: Infallible) -> Result<Operand> {
        match own {}
    }

    fn seed(&mut self, seed: Arc<kernel::Solid>) -> Result<Arc<kernel::Solid>> {
        Ok(seed)
    }

    fn sampling(&mut self, own: Spacing) -> Result<PlannedSampling> {
        let padding = own
            .padding
            .map(|cells| self.size(Measure::Count, "padding", cells))
            .transpose()?;
        Ok(match own.detail {
            Detail::Cell(size) => PlannedSampling::Cell {
                size: self.size(Measure::Positive, "cell", size)?,
                padding,
            },
            Detail::Across(cells) => PlannedSampling::Across {
                cells: self.size(Measure::Count, "cells", cells)?,
                padding,
            },
        })
    }

    fn inner(&mut self, own: Within) -> Result<Box<PlannedSolid>> {
        let place = match own {
            Within::Imported(solid) => {
                let solid = Seed(solid);
                return Ok(Box::new(PlannedSolid::Imported { solid }));
            }
            Within::Op(op) => return op.translate("", self),
            Within::Tool(place) => place,
        };
        let mut names = Names::default();
        let known = self.plan.omissions.len();
        let solid = self.plan.solid(&self.tools[place], self.name, &mut names)?;
        match &mut self.faces {
            Faces::OfInputs(all) => all.merge(names),
            Faces::OfStock(_) => self.plan.omissions.truncate(known),
        }
        Ok(Box::new(solid))
    }

    fn recipe(&mut self, own: NamedSolid) -> Result<Box<SolidRecipe>> {
        let name = feature_key(own.name.as_str())?;
        let solid = self.inner(own.solid)?;
        Ok(Box::new(SolidRecipe::of(name, *solid)))
    }

    fn face(&mut self, own: FaceOrigin) -> Result<FaceName> {
        let FaceOrigin::Named(face) = own else {
            return Err(Error::unsupported(
                "kernel surface edits require a named face",
            ));
        };
        match &self.faces {
            Faces::OfInputs(names) => names.face(&face),
            Faces::OfStock(names) => names.face(&face),
        }
    }

    fn edges(&mut self, own: EdgeOrigin) -> Result<Vec<PlannedEdgeFilter>> {
        let EdgeOrigin::Filter(rules) = own else {
            return Err(Error::unsupported(
                "this edge operation requires replayable finder filters",
            ));
        };
        Ok(rules.iter().map(EdgeFilter::lower).collect())
    }

    fn rest(&mut self, own: Shared<DimPlane>) -> Result<Support> {
        self.plane(own).map(Support::Plane)
    }

    fn head(&mut self, own: Infallible) -> Result<PlannedDrillHead> {
        match own {}
    }

    fn layout(&mut self, own: Infallible) -> Result<PatternLayout> {
        match own {}
    }

    fn heights(&mut self, own: HeightMap) -> Result<surface_detail::PlannedHeightMap> {
        let rows: Vec<_> = (0..own.rows()).map(|row| own.0.row(row).to_vec()).collect();
        surface_detail::PlannedHeightMap::fixed(&rows, surface_detail::HeightScale::Unit)
            .map_err(|why| Error::unsupported(why.to_string()))
    }

    fn named(&mut self, back: usize) -> Result<Key> {
        let earlier = self.earlier.iter().rev().nth(back);
        earlier
            .cloned()
            .ok_or_else(|| Error::unsupported("the solid of a skin is not a feature"))
    }
}

fn no_unit(label: &str) -> Error {
    Error::unsupported(format!("a size of the {label} has no unit"))
}

impl Plan<'_> {
    /// The operation behind a solid that no classic feature gives
    pub(super) fn op(
        &mut self,
        own: &Recording<RecordedOp>,
        tools: &[Arc<Recipe>],
        name: &Key,
    ) -> Result<PlannedSolid> {
        let op = own.recipe.clone().map_err(Error::unsupported)?;
        op.translate(
            "",
            &mut Lowering {
                plan: self,
                tools,
                name,
                faces: Faces::OfInputs(Names::default()),
                earlier: &[],
            },
        )
    }
}
