use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad_files::{
    Finish,
    parametric::{Boolean, EdgeName},
};
use feruscad_kernel::{self as kernel, FaceName};
use feruscad_units::Length;

use super::expr::{Dim, DimPoint2, DimPoint3, ScopeTag};
use crate::{BlockRecord, DimDrill, DimSketchRule, OperationKind, Pin, Point2, Point3, Solid};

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

    /// Whether an edit of a parameter can make one side of the origin heavier than the other
    fn wanders(&self) -> bool {
        let shifted = self.shift != Point2::ORIGIN.into();
        match &*self.outline {
            Outline::Rectangle(..) | Outline::Circle(_) | Outline::Unsupported => {
                shifted && self.tag() != ScopeTag::Literal
            }
            Outline::Polygon(_) | Outline::Solved(..) => self.tag() != ScopeTag::Literal,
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

    fn loops(&self) -> impl Iterator<Item = &LoopRecipe> {
        std::iter::once(&self.outer).chain(&self.holes)
    }

    pub fn tag(&self) -> ScopeTag {
        ScopeTag::all(self.loops().map(LoopRecipe::tag))
    }

    fn wanders(&self) -> bool {
        self.loops().any(LoopRecipe::wanders)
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
        edges: EdgeOrigin,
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
    /// Only what lies evenly around the origin keeps it there for every size. Anything else counts,
    /// also where two steps balance each other for now
    pub fn wanders_across(&self, normal: kernel::Direction) -> bool {
        let finishes: Vec<_> = self
            .steps(|step| match step {
                Self::Finish { finish, .. } => Some(finish.size()),
                _ => None,
            })
            .flatten()
            .collect();
        let uneven = finishes.iter().any(|size| !size.is_literal())
            && finishes.windows(2).any(|pair| pair[0] != pair[1]);
        uneven || self.steps(|step| step.own_wanders(normal)).any(|own| own)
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

    fn own_wanders(&self, normal: kernel::Direction) -> bool {
        let level = |way: kernel::Direction| way == normal || way.reversed() == normal;
        let beside = |at: &DimPoint3| {
            let normal = normal.vector();
            [(&at.x, normal.x), (&at.y, normal.y), (&at.z, normal.z)]
                .into_iter()
                .any(|(size, along)| along == 0. && *size != Length::ZERO.into())
        };
        let drawn = |drawing: &DrawingRecipe, plane: &kernel::Plane| {
            drawing.wanders() || !level(plane.normal()) || beside(&origin_of(plane))
        };
        if let Self::Shift { base, by } = self {
            return beside(by)
                && (by.tag() != ScopeTag::Literal || base.tag() != ScopeTag::Literal);
        }
        if self.own_tag() == ScopeTag::Literal {
            return false;
        }
        match self {
            Self::Block { size: _, center } => beside(center),
            Self::Cylinder { at, axis, .. } => !level(*axis) || beside(at),
            Self::Drill { base: _, drill } => !level(drill.axis.0) || beside(&drill.at),
            Self::Extrude { drawing, plane, .. }
            | Self::OnFace { drawing, plane, .. }
            | Self::Punch { drawing, plane, .. } => drawn(drawing, plane),
            Self::Shift { .. }
            | Self::Imported(_)
            | Self::Boolean { .. }
            | Self::Finish { .. }
            | Self::Named { .. }
            | Self::Unsupported { .. } => false,
        }
    }
}

fn origin_of(plane: &kernel::Plane) -> DimPoint3 {
    Point3::from(plane.origin()).into()
}
