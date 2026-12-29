use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad_files::{
    Finish,
    parametric::{Boolean, EdgeName},
};
use feruscad_kernel::{self as kernel, FaceName, V2, V3, v2};
use feruscad_units::Length;

use super::expr::{Dim, DimPoint2, DimPoint3, ScopeTag};
use crate::{
    BlockRecord, DimDrill, DimSketchRule, Edges, OperationKind, Pin, Point2, Point3, Solid,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FaceOrigin {
    Named(FaceName),
    Geometric,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EdgeOrigin {
    Named(Vec<EdgeName>),
    Geometric,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SketchRecipe {
    pub pins: Vec<(Pin, Point2)>,
    pub rules: Vec<DimSketchRule>,
}

impl SketchRecipe {
    pub fn tag(&self) -> ScopeTag {
        ScopeTag::all(self.rules.iter().map(DimSketchRule::tag))
    }
}

#[derive(Debug)]
pub(crate) enum Outline {
    Rectangle(Dim<Length>, Dim<Length>),
    Circle(Dim<Length>),
    Polygon(Vec<DimPoint2>),
    Solved(Arc<SketchRecipe>, Vec<Pin>),
    Unsupported,
}

impl Outline {
    fn tag(&self) -> ScopeTag {
        match self {
            Self::Rectangle(width, height) => width.tag().with(height.tag()),
            Self::Circle(radius) => radius.tag(),
            Self::Polygon(corners) => ScopeTag::all(corners.iter().map(DimPoint2::tag)),
            Self::Solved(sketch, _) => sketch.tag(),
            Self::Unsupported => ScopeTag::Literal,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LoopRecipe {
    pub outline: Arc<Outline>,
    pub shift: DimPoint2,
}

impl LoopRecipe {
    pub fn new(outline: Outline) -> Self {
        Self {
            outline: Arc::new(outline),
            shift: Point2::ORIGIN.into(),
        }
    }

    pub fn moved(&self, by: &DimPoint2) -> Self {
        Self {
            outline: self.outline.clone(),
            shift: self.shift.clone() + by.clone(),
        }
    }

    pub fn tag(&self) -> ScopeTag {
        self.outline.tag().with(self.shift.tag())
    }

    /// Whether the other one is this one after half a turn around the origin, for every edit
    ///
    /// No gap is too small to count, as an edit can leave little more of a face than the gap
    fn is_opposite(&self, other: &Self) -> bool {
        let shifts = [self, other].map(|own| own.shift.tag());
        if shifts != [ScopeTag::Literal; 2] {
            return false;
        }
        let [by, back] = [self, other].map(|own| V2::from(own.shift.value()));
        let meet = |p: V2, q: V2| p + q == v2(0., 0.);
        match (&*self.outline, &*other.outline) {
            (Outline::Rectangle(width, height), Outline::Rectangle(w, h)) => {
                width == w && height == h && meet(by, back)
            }
            (Outline::Circle(radius), Outline::Circle(r)) => radius == r && meet(by, back),
            (Outline::Polygon(corners), Outline::Polygon(others)) => {
                let is_fixed = |p: &DimPoint2| p.tag() == ScopeTag::Literal;
                let count = corners.len();
                let meets = |n: usize, other: usize| {
                    let [p, q] = [&corners[n], &others[other % count]];
                    meet(V2::from(p.value()) + by, V2::from(q.value()) + back)
                };
                // the corners have to follow each other alike, or other sides join them
                count == others.len()
                    && corners.iter().chain(others).all(is_fixed)
                    && (0..count).any(|first| {
                        (0..count).all(|n| meets(n, first + n))
                            || (0..count).all(|n| meets(n, first + count - n))
                    })
            }
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DrawingRecipe {
    pub outer: LoopRecipe,
    pub holes: Vec<LoopRecipe>,
}

impl DrawingRecipe {
    pub fn moved(&self, by: &DimPoint2) -> Self {
        Self {
            outer: self.outer.moved(by),
            holes: self.holes.iter().map(|hole| hole.moved(by)).collect(),
        }
    }

    pub(super) fn loops(&self) -> impl Iterator<Item = &LoopRecipe> {
        std::iter::once(&self.outer).chain(&self.holes)
    }

    pub fn tag(&self) -> ScopeTag {
        ScopeTag::all(self.loops().map(LoopRecipe::tag))
    }

    /// Whether half a turn around the origin gives the same drawing for every edit
    fn is_even(&self) -> bool {
        let holes = &self.holes;
        self.outer.is_opposite(&self.outer)
            && holes
                .iter()
                .all(|own| holes.iter().any(|other| own.is_opposite(other)))
    }
}

#[derive(Debug)]
pub(crate) enum NameScope {
    Whole,
    New(Arc<SolidRecipe>),
    Selected(FaceOrigin),
}

#[derive(Debug)]
pub(crate) enum FaceWork {
    Pocket(Dim<Length>),
    Boss(Dim<Length>),
}

/// A [`Finish`] whose size can be a formula
#[derive(Clone, Debug)]
pub(crate) enum FinishRecipe {
    Round(Dim<Length>),
    Chamfer(Dim<Length>),
}

impl FinishRecipe {
    pub fn size(&self) -> &Dim<Length> {
        match self {
            Self::Round(size) | Self::Chamfer(size) => size,
        }
    }

    pub fn value(&self) -> Finish {
        match self {
            Self::Round(radius) => Finish::Round(radius.value().in_mm()),
            Self::Chamfer(size) => Finish::Chamfer(size.value().in_mm()),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RecipeNode(Option<Arc<SolidRecipe>>);

impl RecipeNode {
    pub fn new(recipe: impl Into<Arc<SolidRecipe>>) -> Self {
        Self(Some(recipe.into()))
    }

    pub fn root(&self) -> &Arc<SolidRecipe> {
        self.0.as_ref().expect("a live recipe has a root")
    }
}

impl Drop for RecipeNode {
    fn drop(&mut self) {
        let mut next = self.0.take();
        let mut pending = Vec::new();
        while let Some(node) = next.take().or_else(|| pending.pop()) {
            let Some(recipe) = Arc::into_inner(node) else {
                continue;
            };
            next = match recipe {
                SolidRecipe::Boolean { base, tools, .. } => {
                    pending.extend(tools);
                    Some(base)
                }
                SolidRecipe::Named { base, scope, .. } => {
                    if let NameScope::New(before) = scope {
                        pending.push(before);
                    }
                    Some(base)
                }
                SolidRecipe::Shift { base, .. }
                | SolidRecipe::Drill { base, .. }
                | SolidRecipe::OnFace { base, .. }
                | SolidRecipe::Punch { base, .. }
                | SolidRecipe::Finish { base, .. } => Some(base),
                SolidRecipe::Block { .. }
                | SolidRecipe::Cylinder { .. }
                | SolidRecipe::Extrude { .. }
                | SolidRecipe::Imported(_)
                | SolidRecipe::Unsupported { .. } => None,
            };
        }
    }
}

#[derive(Debug)]
pub(crate) enum SolidRecipe {
    Imported(Arc<kernel::Solid>),
    Block {
        size: DimPoint3,
        center: DimPoint3,
    },
    Cylinder {
        radius: Dim<Length>,
        height: Dim<Length>,
        at: DimPoint3,
        axis: kernel::Direction,
    },
    Extrude {
        drawing: Arc<DrawingRecipe>,
        plane: kernel::Plane,
        height: Dim<Length>,
    },
    Shift {
        base: Arc<Self>,
        by: DimPoint3,
    },
    Boolean {
        base: Arc<Self>,
        op: Boolean,
        tools: Vec<Arc<Self>>,
    },
    Drill {
        base: Arc<Self>,
        drill: DimDrill,
    },
    OnFace {
        base: Arc<Self>,
        face: FaceOrigin,
        plane: kernel::Plane,
        drawing: Arc<DrawingRecipe>,
        work: FaceWork,
    },
    Punch {
        base: Arc<Self>,
        plane: kernel::Plane,
        drawing: Arc<DrawingRecipe>,
        depth: Option<Dim<Length>>,
    },
    Finish {
        base: Arc<Self>,
        edges: Edges,
        finish: FinishRecipe,
    },
    Named {
        base: Arc<Self>,
        name: String,
        scope: NameScope,
    },
    Unsupported {
        kind: OperationKind,
        triangles: usize,
    },
}

impl From<BlockRecord> for SolidRecipe {
    fn from(BlockRecord { size, center }: BlockRecord) -> Self {
        Self::Block {
            size: size.into(),
            center: center.into(),
        }
    }
}

impl SolidRecipe {
    pub fn boolean(base: &Solid, op: Boolean, tools: &[Solid]) -> Self {
        Self::Boolean {
            base: base.recipe().clone(),
            op,
            tools: tools.iter().map(|s| s.recipe().clone()).collect(),
        }
    }

    pub fn base(&self) -> Option<&Arc<Self>> {
        match self {
            Self::Shift { base, .. }
            | Self::Boolean { base, .. }
            | Self::Drill { base, .. }
            | Self::OnFace { base, .. }
            | Self::Punch { base, .. }
            | Self::Finish { base, .. }
            | Self::Named { base, .. } => Some(base),
            Self::Block { .. }
            | Self::Cylinder { .. }
            | Self::Extrude { .. }
            | Self::Imported(_)
            | Self::Unsupported { .. } => None,
        }
    }

    /// The scope behind every size of the whole construction, also of those that no feature needs
    pub fn tag(&self) -> ScopeTag {
        self.steps(Self::own_tag)
            .fold(ScopeTag::Literal, ScopeTag::with)
    }

    /// Whether an edit of a parameter could move the middle of a flat face that looks along `normal`
    ///
    /// Only steps that each look the same after half a turn around that direction keep it there for
    /// every size. A step of fixed sizes counts too, as an edit elsewhere can bring it to the face or
    /// take it away. So does one that another step balances for now
    pub fn wanders_across(&self, normal: kernel::Direction) -> bool {
        self.tag() != ScopeTag::Literal
            && !self.is_fixed_across(normal)
            && (!is_principal(normal) || self.steps(|step| step.is_uneven(normal)).any(|own| own))
    }

    /// Whether it is nothing but a prism whose parameters only move or stretch it along `normal`
    fn is_fixed_across(&self, normal: kernel::Direction) -> bool {
        self.steps(|step| match step {
            Self::Named { .. } => true,
            Self::Shift { base: _, by } => by.tag() == ScopeTag::Literal || !beside(by, normal),
            Self::Extrude { drawing, plane, .. } => {
                drawing.tag() == ScopeTag::Literal && is_level(plane.normal(), normal)
            }
            _ => false,
        })
        .all(|own| own)
    }

    /// What there is to tell of each step, once, however often a tool is used again
    fn steps<'a, T>(&'a self, told: impl Fn(&'a Self) -> T) -> impl Iterator<Item = T> {
        let mut pending = vec![self];
        let mut seen = BTreeSet::new();
        std::iter::from_fn(move || {
            loop {
                let step = pending.pop()?;
                if !seen.insert(std::ptr::from_ref(step)) {
                    continue;
                }
                pending.extend(step.base().map(|base| &**base));
                if let Self::Boolean { tools, .. } = step {
                    pending.extend(tools.iter().map(|tool| &**tool));
                }
                return Some(told(step));
            }
        })
    }

    fn own_tag(&self) -> ScopeTag {
        match self {
            Self::Block { size, center } => size.tag().with(center.tag()),
            Self::Cylinder {
                radius,
                height,
                at,
                axis: _,
            } => ScopeTag::all([radius.tag(), height.tag(), at.tag()]),
            Self::Extrude {
                drawing,
                plane: _,
                height,
            } => drawing.tag().with(height.tag()),
            Self::Shift { base: _, by } => by.tag(),
            Self::Drill { base: _, drill } => drill.tag(),
            Self::OnFace {
                base: _,
                face: _,
                plane: _,
                drawing,
                work: FaceWork::Pocket(size) | FaceWork::Boss(size),
            } => drawing.tag().with(size.tag()),
            Self::Punch {
                base: _,
                plane: _,
                drawing,
                depth,
            } => drawing
                .tag()
                .with(depth.as_ref().map_or(ScopeTag::Literal, Dim::tag)),
            Self::Finish {
                base: _,
                edges: _,
                finish,
            } => finish.size().tag(),
            Self::Imported(_)
            | Self::Boolean { .. }
            | Self::Named { .. }
            | Self::Unsupported { .. } => ScopeTag::Literal,
        }
    }

    /// Whether half a turn around `normal` through the origin could change what this step does
    fn is_uneven(&self, normal: kernel::Direction) -> bool {
        let is_drawn_unevenly = |drawing: &DrawingRecipe, plane: &kernel::Plane| {
            !is_level(plane.normal(), normal) || !drawing.is_even()
        };
        match self {
            Self::Block { size: _, center } => beside(center, normal),
            Self::Cylinder { at, axis, .. } => !is_level(*axis, normal) || beside(at, normal),
            Self::Drill { base: _, drill } => {
                !is_level(drill.axis.0, normal) || beside(&drill.at, normal)
            }
            Self::Extrude { drawing, plane, .. } | Self::Punch { drawing, plane, .. } => {
                let origin = Point3::from(plane.origin()).into();
                beside(&origin, normal) || is_drawn_unevenly(drawing, plane)
            }
            // it begins in the middle of a face, which stays there if all steps before are even
            Self::OnFace { drawing, plane, .. } => is_drawn_unevenly(drawing, plane),
            Self::Shift { base: _, by } => beside(by, normal),
            Self::Finish { edges, .. } => !lie_evenly(edges, normal),
            // nothing tells how it is made
            Self::Imported(_) | Self::Unsupported { .. } => true,
            Self::Boolean { .. } | Self::Named { .. } => false,
        }
    }
}

fn is_level(way: kernel::Direction, normal: kernel::Direction) -> bool {
    way == normal || way.reversed() == normal
}

fn is_principal(normal: kernel::Direction) -> bool {
    let normal = normal.vector();
    [normal.x, normal.y, normal.z]
        .into_iter()
        .filter(|&along| along == 0.)
        .count()
        == 2
}

/// Whether a place is not on the line along a principal axis through the origin, or could leave it
fn beside(at: &DimPoint3, normal: kernel::Direction) -> bool {
    if !is_principal(normal) {
        return true;
    }
    let normal = normal.vector();
    [(&at.x, normal.x), (&at.y, normal.y), (&at.z, normal.z)]
        .into_iter()
        .any(|(size, along)| along == 0. && !(size.is_literal() && size.value() == Length::ZERO))
}

/// Whether half a turn around `normal` through the origin takes edges to each other
fn lie_evenly(edges: &Edges, normal: kernel::Direction) -> bool {
    let Edges(chosen, _, solid) = edges;
    let sides = chosen.sides_on(solid).expect("edges of this solid");
    let ends: Vec<[V3; 2]> = sides
        .iter()
        .map(|&side| [side, side.after()].map(|corner| solid.points()[solid.corners()[corner]]))
        .collect();
    let normal = normal.vector();
    let turned = |p: V3| normal * (2. * p.dot(normal)) - p;
    ends.iter().all(|&own| {
        let [a, b] = own.map(turned);
        ends.contains(&[a, b]) || ends.contains(&[b, a])
    })
}
