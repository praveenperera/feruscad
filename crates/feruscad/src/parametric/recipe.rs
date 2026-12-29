use std::sync::Arc;

use feruscad_files::{
    Finish,
    parametric::{Boolean, EdgeName},
};
use feruscad_kernel::{self as kernel, FaceName, V2, V3};
use feruscad_units::Length;

use crate::{BlockRecord, Drill, OperationKind, Pin, Point2, SketchRule, Solid};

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
    pub rules: Vec<SketchRule>,
}

#[derive(Debug)]
pub(crate) enum Outline {
    Rectangle(Length, Length),
    Circle(Length),
    Polygon(Vec<V2>),
    Solved(Arc<SketchRecipe>, Vec<Pin>),
    Unsupported,
}

#[derive(Clone, Debug)]
pub(crate) struct LoopRecipe {
    pub outline: Arc<Outline>,
    pub shift: V2,
}

impl LoopRecipe {
    pub fn new(outline: Outline) -> Self {
        Self {
            outline: Arc::new(outline),
            shift: kernel::v2(0., 0.),
        }
    }

    pub fn moved(&self, by: V2) -> Self {
        Self {
            outline: self.outline.clone(),
            shift: self.shift + by,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DrawingRecipe {
    pub outer: LoopRecipe,
    pub holes: Vec<LoopRecipe>,
}

impl DrawingRecipe {
    pub fn moved(&self, by: V2) -> Self {
        Self {
            outer: self.outer.moved(by),
            holes: self.holes.iter().map(|hole| hole.moved(by)).collect(),
        }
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
    Pocket(Length),
    Boss(Length),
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
                SolidRecipe::Block(_)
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
    Block(BlockRecord),
    Cylinder {
        radius: Length,
        height: Length,
        at: V3,
        axis: kernel::Direction,
    },
    Extrude {
        drawing: Arc<DrawingRecipe>,
        plane: kernel::Plane,
        height: Length,
    },
    Shift {
        base: Arc<Self>,
        by: V3,
    },
    Boolean {
        base: Arc<Self>,
        op: Boolean,
        tools: Vec<Arc<Self>>,
    },
    Drill {
        base: Arc<Self>,
        drill: Drill,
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
        depth: Option<Length>,
    },
    Finish {
        base: Arc<Self>,
        edges: EdgeOrigin,
        finish: Finish,
    },
    Named {
        base: Arc<Self>,
        name: String,
        scope: NameScope,
    },
    Unsupported {
        kind: OperationKind,
        output: Arc<kernel::Solid>,
    },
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
            Self::Block(_)
            | Self::Cylinder { .. }
            | Self::Extrude { .. }
            | Self::Imported(_)
            | Self::Unsupported { .. } => None,
        }
    }
}
