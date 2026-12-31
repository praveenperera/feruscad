use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad_files::{
    Finish,
    parametric::{Boolean, EdgeName},
};
use feruscad_kernel::{self as kernel, FaceName, ORIGIN, V2, V3, v2};
use feruscad_units::{Angle, Length};

use super::expr::{Dim, DimPoint2, DimPoint3, ScopeTag};
use super::{ShapeOpRecipe, ShapeRecipe, rigid};
use crate::{
    BlockRecord, DimDrill, DimSketchRule, Edges, OperationKind, Pin, Point2, Point3, Solid,
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FaceOrigin {
    Facing(crate::Direction, Angle),
    Named(FaceName),
    Flat,
    Geometric,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EdgeOrigin {
    Named(Vec<EdgeName>),
    Filter(Vec<super::EdgeFilter>),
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
    RoundedRectangle(Dim<Length>, Dim<Length>, Dim<Length>),
    Circle(Dim<Length>),
    Polygon(Vec<DimPoint2>),
    Profile(Box<super::ProfileRecipe>),
    Solved(Arc<SketchRecipe>, Vec<Pin>),
    Text(String, crate::Font, Dim<Length>),
    Unsupported,
}

impl Outline {
    fn tag(&self) -> ScopeTag {
        match self {
            Self::Rectangle(width, height) => width.tag().with(height.tag()),
            Self::RoundedRectangle(w, h, r) => ScopeTag::all([w.tag(), h.tag(), r.tag()]),
            Self::Circle(radius) => radius.tag(),
            Self::Profile(profile) => profile.tag(),
            Self::Polygon(corners) => ScopeTag::all(corners.iter().map(DimPoint2::tag)),
            Self::Solved(sketch, _) => sketch.tag(),
            Self::Text(_, _, size) => size.tag(),
            Self::Unsupported => ScopeTag::Literal,
        }
    }

    /// Whether an edit of the model can change it. Lengths and angles have parameters, also those
    /// that are plain numbers, and coordinates only have those of their formulas
    fn is_editable(&self) -> bool {
        match self {
            Self::Rectangle(..)
            | Self::RoundedRectangle(..)
            | Self::Circle(_)
            | Self::Profile(_) => true,
            Self::Polygon(_) => self.tag() != ScopeTag::Literal,
            Self::Solved(sketch, _) => {
                let is_size =
                    |own: &_| matches!(own, DimSketchRule::Distance(..) | DimSketchRule::Angle(..));
                self.tag() != ScopeTag::Literal || sketch.rules.iter().any(is_size)
            }
            Self::Text(..) | Self::Unsupported => false,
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
        let outline = &other.outline;
        let shifts = [self, other].map(|own| own.shift.tag());
        if shifts != [ScopeTag::Literal; 2] {
            return false;
        }
        let [by, back] = [self, other].map(|own| V2::from(own.shift.value()));
        let meet = |p: V2, q: V2| p + q == v2(0., 0.);
        // equal numbers of two outlines have a parameter each
        let is_same = |size: &Dim<Length>, other: &Dim<Length>| {
            size == other && (!size.is_literal() || Arc::ptr_eq(&self.outline, outline))
        };
        match (&*self.outline, &*other.outline) {
            (Outline::Rectangle(width, height), Outline::Rectangle(w, h)) => {
                is_same(width, w) && is_same(height, h) && meet(by, back)
            }
            (Outline::RoundedRectangle(w, h, r), Outline::RoundedRectangle(x, y, z)) => {
                is_same(w, x) && is_same(h, y) && is_same(r, z) && meet(by, back)
            }
            (Outline::Circle(radius), Outline::Circle(r)) => is_same(radius, r) && meet(by, back),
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

    /// Whether no edit moves the middle of its area, wherever that is
    fn keeps_its_middle(&self) -> bool {
        let is_whole = self.holes.is_empty()
            && matches!(
                *self.outer.outline,
                Outline::Rectangle(..) | Outline::RoundedRectangle(..) | Outline::Circle(_)
            );
        self.loops().all(|own| own.shift.tag() == ScopeTag::Literal)
            && (is_whole || !self.loops().any(|own| own.outline.is_editable()))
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
    New(Arc<RecordedSolid>),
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
pub(crate) struct RecipeNode(Option<Arc<RecordedSolid>>);

impl RecipeNode {
    pub fn new(recipe: impl Into<Arc<RecordedSolid>>) -> Self {
        Self(Some(recipe.into()))
    }

    pub fn root(&self) -> &Arc<RecordedSolid> {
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
                RecordedSolid::Op { tools, .. } | RecordedSolid::Hull(tools) => {
                    pending.extend(tools);
                    None
                }
                RecordedSolid::Blend { base, other, .. } => {
                    pending.push(other);
                    Some(base)
                }
                RecordedSolid::Boolean { base, tools, .. }
                | RecordedSolid::Edit { base, tools, .. } => {
                    pending.extend(tools);
                    Some(base)
                }
                RecordedSolid::Named { base, scope, .. } => {
                    if let NameScope::New(before) = scope {
                        pending.push(before);
                    }
                    Some(base)
                }
                RecordedSolid::Pattern { base, .. }
                | RecordedSolid::ShapeOp { base, .. }
                | RecordedSolid::Shift { base, .. }
                | RecordedSolid::Turn { base, .. }
                | RecordedSolid::Placed { base, .. }
                | RecordedSolid::Drill { base, .. }
                | RecordedSolid::OnFace { base, .. }
                | RecordedSolid::Punch { base, .. }
                | RecordedSolid::Finish { base, .. } => Some(base),
                RecordedSolid::Shape(_)
                | RecordedSolid::Block { .. }
                | RecordedSolid::Mechanical(_)
                | RecordedSolid::CylinderBetween { .. }
                | RecordedSolid::Cylinder { .. }
                | RecordedSolid::Extrude { .. }
                | RecordedSolid::Imported(_)
                | RecordedSolid::Unsupported { .. } => None,
            };
        }
    }
}

#[derive(Debug)]
pub(crate) enum RecordedSolid {
    /// Made by the kernel in one operation, from nothing or from other solids
    Op {
        op: Box<super::Recording<super::RecordedOp>>,
        tools: Vec<Arc<Self>>,
    },
    /// Changed as a whole by the kernel
    Edit {
        base: Arc<Self>,
        edit: Box<super::Recording<super::RecordedEdit>>,
        /// Other solids that the edit looks at
        tools: Vec<Arc<Self>>,
    },
    Blend {
        base: Arc<Self>,
        other: Arc<Self>,
        radius: Dim<Length>,
        cell: Option<Dim<Length>>,
    },
    Pattern {
        base: Arc<Self>,
        pattern: Box<super::PatternRecipe>,
    },
    Shape(ShapeRecipe),
    Hull(Vec<Arc<Self>>),
    ShapeOp {
        base: Arc<Self>,
        op: ShapeOpRecipe,
    },
    Imported(Arc<kernel::Solid>),
    Mechanical(super::mechanical::Mechanical),
    Block {
        size: DimPoint3,
        center: DimPoint3,
    },
    CylinderBetween {
        radius: Dim<Length>,
        from: DimPoint3,
        to: DimPoint3,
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
    Turn {
        base: Arc<Self>,
        angle: Dim<Angle>,
        around: kernel::Axis,
    },
    /// Turned and moved by numbers
    Placed {
        base: Arc<Self>,
        by: kernel::Placement,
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

impl From<BlockRecord> for RecordedSolid {
    fn from(BlockRecord { size, center }: BlockRecord) -> Self {
        Self::Block {
            size: size.into(),
            center: center.into(),
        }
    }
}

impl RecordedSolid {
    /// Whether the model keeps the moves and set operations of it as those of nested solids
    pub fn is_assembled(&self) -> bool {
        self.steps(|own| matches!(own, Self::Op { op, .. } if op.is_assembled()))
            .any(|own| own)
    }

    pub fn boolean(base: &Solid, op: Boolean, tools: &[Solid]) -> Self {
        Self::Boolean {
            base: base.recipe().clone(),
            op,
            tools: tools.iter().map(|s| s.recipe().clone()).collect(),
        }
    }

    pub fn tools(&self) -> &[Arc<Self>] {
        match self {
            Self::Blend { other, .. } => std::slice::from_ref(other),
            Self::Op { tools, .. }
            | Self::Edit { tools, .. }
            | Self::Hull(tools)
            | Self::Boolean { tools, .. } => tools,
            _ => &[],
        }
    }

    pub fn base(&self) -> Option<&Arc<Self>> {
        match self {
            Self::Edit { base, .. }
            | Self::ShapeOp { base, .. }
            | Self::Blend { base, .. }
            | Self::Shift { base, .. }
            | Self::Turn { base, .. }
            | Self::Placed { base, .. }
            | Self::Pattern { base, .. }
            | Self::Boolean { base, .. }
            | Self::Drill { base, .. }
            | Self::OnFace { base, .. }
            | Self::Punch { base, .. }
            | Self::Finish { base, .. }
            | Self::Named { base, .. } => Some(base),
            Self::Op { .. }
            | Self::Shape(_)
            | Self::Hull(_)
            | Self::Block { .. }
            | Self::Mechanical(_)
            | Self::CylinderBetween { .. }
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

    /// Whether the plan can name all faces with one feature, even after moves.
    pub fn is_moved_stock(&self) -> bool {
        let mut own = self;
        loop {
            own = match own {
                Self::Shift { base, .. } | Self::Turn { base, .. } | Self::Placed { base, .. } => {
                    base
                }
                Self::ShapeOp { base, op } if op.is_transform() => base,
                _ => break,
            };
        }
        matches!(
            own,
            Self::Op { .. }
                | Self::Shape(_)
                | Self::Hull(_)
                | Self::ShapeOp { .. }
                | Self::Blend { .. }
                | Self::Block { .. }
                | Self::Mechanical(_)
                | Self::CylinderBetween { .. }
                | Self::Cylinder { .. }
                | Self::Extrude { .. }
                | Self::Imported(_)
        )
    }

    /// Whether the model moves the solid here, and not only the sketch that its stock starts from
    pub fn is_move_step(&self) -> bool {
        match self {
            Self::Shift { base, .. } => {
                let mut own = base;
                while let Self::Shift { base, .. } | Self::Named { base, .. } = &**own {
                    own = base;
                }
                !matches!(
                    **own,
                    Self::Block { .. }
                        | Self::Mechanical(_)
                        | Self::CylinderBetween { .. }
                        | Self::Cylinder { .. }
                        | Self::Extrude { .. }
                )
            }
            Self::ShapeOp { op, .. } => op.is_transform(),
            Self::Turn { .. } | Self::Placed { .. } => true,
            _ => false,
        }
    }

    /// Whether a shift came between the stock and any later step, apart from the tools
    pub fn has_shifted_stock(&self) -> bool {
        std::iter::successors(Some(self), |own| own.base().map(|base| &**base))
            .any(|own| matches!(own, Self::Shift { by, .. } if *by != Point3::ORIGIN.into()))
    }

    /// Whether any solid in the construction moves after it has a shape
    pub fn has_move_steps(&self) -> bool {
        self.steps(Self::is_move_step).any(|own| own)
    }

    /// Whether the model has a parameter for this step, be it one of a formula or that of a plain
    /// number
    fn is_editable(&self) -> bool {
        match self {
            Self::Op { .. }
            | Self::Shape(_)
            | Self::Hull(_)
            | Self::Block { .. }
            | Self::Mechanical(_)
            | Self::CylinderBetween { .. }
            | Self::Cylinder { .. }
            | Self::Extrude { .. }
            | Self::Turn { .. }
            | Self::Drill { .. }
            | Self::OnFace { .. }
            | Self::Punch { .. }
            | Self::Pattern { .. }
            | Self::Finish { .. } => true,
            Self::Edit { .. } | Self::ShapeOp { .. } | Self::Blend { .. } => true,
            Self::Shift { by, .. } => *by != Point3::ORIGIN.into(),
            Self::Imported(_)
            | Self::Placed { .. }
            | Self::Boolean { .. }
            | Self::Named { .. }
            | Self::Unsupported { .. } => false,
        }
    }

    /// Whether an edit of a parameter could move the middle of a flat face that looks along `normal`
    ///
    /// Only steps that each look the same after half a turn around that direction keep it there for
    /// every size. A step beside it counts for every size too, as an edit elsewhere can bring it to
    /// the face or take it away. So does one that another step balances for now
    pub fn wanders_across(&self, normal: kernel::Direction) -> bool {
        self.steps(Self::is_editable).any(|own| own)
            && !self.is_fixed_across(normal)
            && self
                .steps_across(normal)
                .any(|(step, normal)| step.is_uneven(normal))
    }

    /// Whether it is nothing but stock whose own middle stays, and moves that leave that where it is
    fn is_fixed_across(&self, normal: kernel::Direction) -> bool {
        // where the middle of the face goes up and down, before the moves that were seen so far
        let mut line = kernel::Axis {
            through: ORIGIN,
            direction: settled(normal),
        };
        let mut own = self;
        loop {
            own = match own {
                Self::Named { base, .. } => base,
                Self::Shift { base, .. } if !own.is_uneven(line.direction) => base,
                Self::Turn { base, around, .. } if is_around(*around, line) => base,
                Self::Placed { base, by } => {
                    let back = by.inverse();
                    line = kernel::Axis {
                        through: back.point(line.through),
                        direction: settled(back.direction(line.direction)),
                    };
                    base
                }
                Self::Imported(_) => return true,
                Self::Extrude { drawing, plane, .. } => {
                    return drawing.keeps_its_middle() && is_level(plane.normal(), line.direction);
                }
                Self::Block { center, .. } => return is_held_across(center, line.direction),
                Self::Cylinder { at, axis, .. } => {
                    return is_level(*axis, line.direction) && is_held_across(at, line.direction);
                }
                _ => return false,
            };
        }
    }

    /// Each step with the way that `normal` had when the step was done, before later moves turned it
    fn steps_across(
        &self,
        normal: kernel::Direction,
    ) -> impl Iterator<Item = (&Self, kernel::Direction)> {
        let mut pending = vec![(self, settled(normal))];
        let mut seen = BTreeSet::new();
        std::iter::from_fn(move || {
            loop {
                let (step, normal) = pending.pop()?;
                let V3 { x, y, z } = normal.vector();
                if !seen.insert((std::ptr::from_ref(step), [x, y, z].map(f64::to_bits))) {
                    continue;
                }
                let before = match step {
                    Self::Placed { by, .. } => settled(by.inverse().direction(normal)),
                    _ => normal,
                };
                pending.extend(step.base().map(|base| (&**base, before)));
                pending.extend(step.tools().iter().map(|tool| (&**tool, normal)));
                return Some((step, normal));
            }
        })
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
                pending.extend(step.tools().iter().map(|tool| &**tool));
                return Some(told(step));
            }
        })
    }

    fn own_tag(&self) -> ScopeTag {
        match self {
            Self::Op { op, .. } => op.tag(),
            Self::Edit { edit, .. } => edit.tag(),
            Self::Pattern { pattern, .. } => pattern.tag(),
            Self::Mechanical(m) => m.tag(),
            Self::Shape(shape) => shape.tag(),
            Self::ShapeOp { op, .. } => op.tag(),
            Self::Blend { radius, cell, .. } => radius
                .tag()
                .with(cell.as_ref().map_or(ScopeTag::Literal, Dim::tag)),
            Self::Hull(_) => ScopeTag::Literal,
            Self::Block { size, center } => size.tag().with(center.tag()),
            Self::CylinderBetween { radius, from, to } => {
                ScopeTag::all([radius.tag(), from.tag(), to.tag()])
            }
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
            Self::Turn {
                base: _,
                angle,
                around: _,
            } => angle.tag(),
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
            Self::Finish { edges, finish, .. } => {
                let mut tag = finish.size().tag();
                if let EdgeOrigin::Filter(filter) = &edges.1 {
                    for rule in filter {
                        if let super::EdgeFilter::At(p) = rule {
                            tag = tag.with(p.tag());
                        }
                    }
                }
                tag
            }
            Self::Imported(_)
            | Self::Placed { .. }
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
            Self::Mechanical(_) | Self::CylinderBetween { .. } => true,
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
            Self::Shift { base: _, by } => *by != Point3::ORIGIN.into() && beside(by, normal),
            // around the direction itself every angle keeps the middle and the way of the face
            Self::Turn { around, .. } => {
                let middle = kernel::Axis {
                    through: ORIGIN,
                    direction: normal,
                };
                !is_around(*around, middle)
            }
            Self::Placed { base: _, by } => rigid::beside(by.map().origin, normal).len() > BESIDE,
            Self::Finish { edges, .. } => {
                matches!(edges.1, EdgeOrigin::Filter(_)) || !lie_evenly(edges, normal)
            }
            // nothing tells how it is made
            Self::Edit { .. }
            | Self::Pattern { .. }
            | Self::Op { .. }
            | Self::Shape(_)
            | Self::Hull(_)
            | Self::ShapeOp { .. }
            | Self::Blend { .. }
            | Self::Imported(_)
            | Self::Unsupported { .. } => true,
            Self::Boolean { .. } | Self::Named { .. } => false,
        }
    }
}

/// How far the ends of two directions that are the same can be apart after some turns
const TURNED: f64 = 1e-12;

/// How far from a line a place can be that is on it but for rounding, in mm
const BESIDE: f64 = 1e-9;

fn is_level(way: kernel::Direction, normal: kernel::Direction) -> bool {
    [way, way.reversed()]
        .into_iter()
        .any(|own| own.vector().distance_to(normal.vector()) <= TURNED)
}

/// The same direction without the rounding of turns that led it to a world axis
fn settled(normal: kernel::Direction) -> kernel::Direction {
    use kernel::Direction as Way;
    [Way::X, Way::Y, Way::Z]
        .into_iter()
        .flat_map(|axis| [axis, axis.reversed()])
        .find(|axis| axis.vector().distance_to(normal.vector()) <= TURNED)
        .unwrap_or(normal)
}

/// Whether a turn around an axis keeps the points of a line where they are
///
/// The gap is measured along the axis itself, whose place can be given far from the middle
fn is_around(axis: kernel::Axis, line: kernel::Axis) -> bool {
    is_level(axis.direction, line.direction)
        && rigid::beside(axis.through - line.through, axis.direction).len() <= BESIDE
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

/// Whether no edit moves a place other than along `normal`
fn is_held_across(at: &DimPoint3, normal: kernel::Direction) -> bool {
    let normal = [normal.vector().x, normal.vector().y, normal.vector().z];
    let is_axis = |own: f64| own.abs() == 1.;
    [&at.x, &at.y, &at.z]
        .into_iter()
        .zip(normal)
        .all(|(size, along)| is_axis(along) || size.is_literal())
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
