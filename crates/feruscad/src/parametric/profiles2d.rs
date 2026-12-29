//! Planar constructions keep their operands until sketch lowering so that
//! repeated outlines share dimensions and sketch points belong to one sketch.
use super::{
    Dim, DimPoint2, DrawingRecipe, LoopRecipe, Outline, ParametricError, ScopeTag,
    sketch::{Dimensions, Profile, exact},
};
use crate::{CornerJoin, Drawing, Fault, FaultCode, Loop, Point2, Result, fault::InStep};
use feruscad_files::parametric::{
    Formula, PlannedLoop, PlannedProfile2d as Plan, PlannedSegment2d as Segment, ProfileBoolOp,
};
use feruscad_kernel::{self as kernel, V2};
use feruscad_units::Length;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(crate) struct PathRecipe {
    pub start: DimPoint2,
    pub segments: Vec<(Option<DimPoint2>, DimPoint2)>,
}

impl PathRecipe {
    pub fn tag(&self) -> ScopeTag {
        self.segments
            .iter()
            .fold(self.start.tag(), |tag, (through, end)| {
                tag.with(end.tag())
                    .with(through.as_ref().map_or(ScopeTag::Literal, DimPoint2::tag))
            })
    }
}

#[derive(Debug)]
pub(crate) enum ProfileRecipe {
    Ellipse(Dim<Length>, Dim<Length>),
    Path(PathRecipe),
    Slot(DimPoint2, DimPoint2, Dim<Length>),
    Regular(Dim<f64>, Dim<Length>),
    Boolean(ProfileBoolOp, Arc<DrawingRecipe>, Arc<DrawingRecipe>),
    Offset(Arc<DrawingRecipe>, Dim<Length>, CornerJoin),
}

impl ProfileRecipe {
    pub fn outline(self) -> Outline {
        Outline::Profile(Box::new(self))
    }

    pub fn tag(&self) -> ScopeTag {
        match self {
            Self::Ellipse(x, y) => x.tag().with(y.tag()),
            Self::Path(p) => p.tag(),
            Self::Slot(a, b, w) => a.tag().with(b.tag()).with(w.tag()),
            Self::Regular(n, w) => n.tag().with(w.tag()),
            Self::Boolean(_, a, b) => a.tag().with(b.tag()),
            Self::Offset(base, d, _) => base.tag().with(d.tag()),
        }
    }

    pub(super) fn lower(
        &self,
        profile: &mut Profile,
        shift: &DimPoint2,
        sizes: &mut Dimensions,
    ) -> std::result::Result<Box<Plan>, ParametricError> {
        let point = |p: &DimPoint2| {
            let p = p.clone() + shift.clone();
            [exact(&p.x), exact(&p.y)]
        };
        let mut child = |drawing: &DrawingRecipe| {
            // A strict hole containment check cannot be expressed by subtraction.
            if !drawing.holes.is_empty() {
                return Err(ParametricError::unsupported(
                    "strict holes inside a planar operation",
                ));
            }
            let moved = drawing.outer.moved(shift);
            if matches!(*moved.outline, Outline::Solved(..))
                && moved.shift.tag() != ScopeTag::Literal
            {
                return Err(ParametricError::unsupported(
                    "a solved sketch moves inside a planar operation",
                ));
            }
            Ok(match profile.outline(&moved, sizes)? {
                PlannedLoop::Profile2d(plan) => plan,
                other => Box::new(Plan::Loop(Box::new(other))),
            })
        };
        Ok(Box::new(match self {
            Self::Ellipse(x, y) => Plan::Ellipse {
                center: [exact(&shift.x), exact(&shift.y)],
                radius_x: sizes.size(self, "radius_x", x),
                radius_y: sizes.size(self, "radius_y", y),
            },
            Self::Path(path) => Plan::Path {
                start: point(&path.start),
                closed: true,
                segments: path
                    .segments
                    .iter()
                    .map(|(through, to)| {
                        let [x, y] = point(to);
                        match through {
                            Some(p) => Segment::ArcTo {
                                through: point(p),
                                x,
                                y,
                            },
                            None => Segment::LineTo { x, y },
                        }
                    })
                    .collect(),
            },
            Self::Slot(from, to, width) => Plan::Slot {
                from: point(from),
                to: point(to),
                width: sizes.size(self, "width", width),
            },
            Self::Regular(n, w) => {
                let sides = sizes.size(self, "sides", n);
                let half_turn = Formula::degrees(180.) / sides.clone();
                // The SDK starts half a side past -Y and sizes the inscribed circle.
                Plan::RegularPolygon {
                    center: [exact(&shift.x), exact(&shift.y)],
                    radius: sizes.size(self, "across", w) / 2. / half_turn.clone().cos(),
                    rotation: half_turn - Formula::degrees(180.),
                    sides,
                }
            }
            Self::Boolean(op, a, b) => Plan::Boolean {
                op: *op,
                left: child(a)?,
                right: child(b)?,
            },
            Self::Offset(base, d, join) => Plan::Offset {
                base: child(base)?,
                distance: sizes.size(self, "distance", d),
                join: *join,
            },
        }))
    }
}

impl Loop {
    /// A slot between the centers of its two semicircular ends.
    pub fn slot(from: impl Into<Point2>, to: impl Into<Point2>, width: Length) -> Result<Self> {
        Self::slot_dim(from.into(), to.into(), width)
    }

    /// A slot whose endpoints and width can follow formulas.
    pub fn slot_dim(
        from: impl Into<DimPoint2>,
        to: impl Into<DimPoint2>,
        width: impl Into<Dim<Length>>,
    ) -> Result<Self> {
        let (from, to, width) = (from.into(), to.into(), width.into());
        let (a, b) = (V2::from(from.value()), V2::from(to.value()));
        let axis = b - a;
        let w = width.value().in_mm();
        let recipe = ProfileRecipe::Slot(from, to, width);
        recipe.tag().unmixed().step("slot")?;
        if w <= 0. || axis.len() == 0. {
            return Err(Fault::new(
                FaultCode::BadSize,
                "slot",
                "a slot needs positive width and distinct ends",
            ));
        }
        let end = axis * (w / 2. / axis.len());
        let side = end.left();
        let mut path = kernel::Path::start(a - side).step("slot")?;
        path.line_to(b - side)
            .step("slot")?
            .arc_through(b + end, b + side)
            .step("slot")?
            .line_to(a + side)
            .step("slot")?
            .arc_through(a - end, a - side)
            .step("slot")?;
        Ok(Self::of_kernel(path.close().step("slot")?, "slot")?.authored(recipe.outline()))
    }
}

impl Drawing {
    fn computed(made: kernel::Drawing, recipe: ProfileRecipe) -> Self {
        Self(
            Arc::new(made),
            Arc::new(DrawingRecipe {
                outer: LoopRecipe::new(recipe.outline()),
                holes: vec![],
            }),
        )
    }

    pub(crate) fn combine(&self, other: &Self, op: ProfileBoolOp) -> Result<Self> {
        let recipe = ProfileRecipe::Boolean(op, self.1.clone(), other.1.clone());
        recipe.tag().unmixed().step("combine drawings")?;
        let made = match op {
            ProfileBoolOp::Union => self.0.join(&other.0).step("join of drawings")?,
            ProfileBoolOp::Difference => self.0.cut(&other.0).step("cut of drawings")?,
            ProfileBoolOp::Intersection => {
                self.0.common(&other.0).step("common part of drawings")?
            }
        };
        Ok(Self::computed(made, recipe))
    }

    /// Offset by a signed distance with round, beveled or mitered corners.
    pub fn offset_dim(&self, distance: impl Into<Dim<Length>>, join: CornerJoin) -> Result<Self> {
        let d = distance.into();
        let distance = d.value().in_mm();
        let recipe = ProfileRecipe::Offset(self.1.clone(), d, join);
        recipe.tag().unmixed().step("offset")?;
        Ok(Self::computed(
            self.0.offset(distance, join).step("offset")?,
            recipe,
        ))
    }
}
