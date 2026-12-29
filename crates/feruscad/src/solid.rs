//! Closed, sound solids

use std::sync::Arc;

use crate::parametric::SolidRecipe;
use feruscad_files::parametric::Boolean;
use feruscad_files::{Finish, History, Primitive, PrimitiveKind, Similarity};
use feruscad_kernel::{
    self as kernel, Affine, BoxPosition, Id, Placement, PlacementError, RingOptions, RoundOptions,
    ShapeError, v3,
};
use feruscad_units::{Area, Density, Length, Mass, Volume};

use crate::bounds::Bounds3;
use crate::construction::{BlockRecord, ConstructionNode};
use crate::digest::{Digested, Digester};
use crate::fault::{InStep, Result};
use crate::measure::MaterialDensity;
use crate::place::Move;
use crate::point::Point3;

pub use crate::operation::Solid;
use crate::operation::{Dependencies, OperationShape, Source, SourceShape, Transform};

/// The solids of the kernel behind some
pub(crate) fn inner(solids: &[Solid]) -> Vec<&kernel::Solid> {
    solids.iter().map(|s| &*s.0).collect()
}

/// How some solids were made
fn histories(solids: &[Solid]) -> Vec<History> {
    solids.iter().map(|s| s.history().clone()).collect()
}

/// A cone that does not get narrower is a cylinder, which FreeCAD wants to have as one
pub(crate) fn cone(bottom: f64, top: f64, height: f64) -> PrimitiveKind {
    if bottom == top {
        PrimitiveKind::Cylinder {
            radius: bottom,
            height,
        }
    } else {
        PrimitiveKind::Cone {
            bottom,
            top,
            height,
        }
    }
}

/// The solids with the steps behind them
impl Solid {
    pub(crate) fn less(
        &self,
        made: kernel::Solid,
        tools: Vec<History>,
        inputs: Dependencies,
    ) -> Self {
        inputs.describe(
            made,
            OperationShape::Cut {
                base: self.history().clone(),
                tools,
                room: self.0.bounds(),
            },
        )
    }

    pub(crate) fn plus(&self, made: kernel::Solid, other: History, inputs: Dependencies) -> Self {
        inputs.describe(
            made,
            OperationShape::Join(vec![self.history().clone(), other]),
        )
    }

    pub(crate) fn shared(&self, made: kernel::Solid, other: &Self) -> Self {
        let both = vec![self.history().clone(), other.history().clone()];
        Transform::Common
            .on(self, [other])
            .describe(made, OperationShape::Common(both))
    }

    pub(crate) fn after(&self, by: Affine, made: kernel::Solid) -> Self {
        let inputs = Transform::Move.on(self, []).with(&by);
        match Similarity::new(by) {
            Some(by) => inputs.describe(made, OperationShape::Move(self.history().clone(), by)),
            None => inputs.named(made, "stretch"),
        }
    }

    /// Copies of it at some places, the first where it is, which are `made` together
    pub(crate) fn copied(
        &self,
        made: kernel::Solid,
        places: impl IntoIterator<Item = Affine>,
        op: Transform,
        step: &'static str,
    ) -> Self {
        let places: Vec<_> = places.into_iter().collect();
        let inputs = op.on(self, []).with(&places);
        let places = places.into_iter().map(Similarity::new);
        let Some(places) = places.collect::<Option<Vec<_>>>() else {
            return inputs.named(made, step);
        };
        let copy = |by: Similarity| self.history().moved(by, &self.0);
        inputs.describe(
            made,
            OperationShape::Copies(places.into_iter().map(copy).collect()),
        )
    }

    /// It with work on some of its edges, which is `made`
    pub(crate) fn dressed(
        &self,
        edges: &crate::Edges,
        finish: Finish,
        made: kernel::Solid,
    ) -> Self {
        let (op, size) = match finish {
            Finish::Round(r) => (Transform::Fillet, r),
            Finish::Chamfer(w) => (Transform::Chamfer, w),
        };
        op.on(self, [])
            .edges(self, &edges.0)
            .with(&Length::mm(size))
            .describe(
                made,
                OperationShape::Finish {
                    base: self.history().clone(),
                    before: self.0.clone(),
                    edges: (*edges.0).clone(),
                    finish,
                },
            )
            .with_recipe(SolidRecipe::Finish {
                base: self.recipe().clone(),
                edges: edges.1.clone(),
                finish,
            })
    }

    fn primitive(
        made: std::result::Result<kernel::Solid, ShapeError>,
        source: Source,
        kind: PrimitiveKind,
        place: std::result::Result<Placement, PlacementError>,
    ) -> Result<Self> {
        let made = made.step(source.kind().name())?;
        Ok(match place {
            Ok(place) => source.described(made, SourceShape::Primitive(Primitive { kind, place })),
            Err(_) => source.make(made),
        })
    }
}

/// Solids from sizes and from each other
impl Solid {
    /// The triangles behind it, for tools that need more than the SDK offers
    pub fn kernel(&self) -> &kernel::Solid {
        &self.0
    }

    /// A box around a point, with its width along x, its depth along y and its height along z
    pub fn block(
        width: Length,
        depth: Length,
        height: Length,
        center: impl Into<Point3>,
    ) -> Result<Self> {
        let size = v3(width.in_mm(), depth.in_mm(), height.in_mm());
        let center = kernel::V3::from(center.into());
        let made = kernel::block(size, BoxPosition::Center(center));
        let output = Arc::new(made.step("box")?);
        let stock = BlockRecord {
            size: size.into(),
            center: center.into(),
        };
        Ok(Self::block_result(output, stock))
    }

    /// An upright cylinder that stands on a point. Its facets stay within 0.01 mm of the true one
    pub fn cylinder(radius: Length, height: Length, at: impl Into<Point3>) -> Result<Self> {
        let options = RoundOptions {
            at: at.into().into(),
            ..RoundOptions::default()
        };
        let (radius, height) = (radius.in_mm(), height.in_mm());
        let kind = PrimitiveKind::Cylinder { radius, height };
        let made = kernel::cylinder(radius, height, options);
        Ok(
            Self::primitive(made, Source::Cylinder, kind, Placement::shift(options.at))?
                .with_recipe(SolidRecipe::Cylinder {
                    radius: Length::mm(radius),
                    height: Length::mm(height),
                    at: options.at,
                    axis: options.axis,
                }),
        )
    }

    /// A cylinder from one point to another, such as a rod or a hole at any angle
    pub fn cylinder_along(
        radius: Length,
        from: impl Into<Point3>,
        to: impl Into<Point3>,
    ) -> Result<Self> {
        let at = kernel::V3::from(from.into());
        let way = kernel::V3::from(to.into()) - at;
        let axis = kernel::Direction::new(way).step("cylinder")?;
        let options = RoundOptions {
            at,
            axis,
            ..RoundOptions::default()
        };
        let (radius, height) = (radius.in_mm(), way.len());
        let made = kernel::cylinder(radius, height, options);
        let kind = PrimitiveKind::Cylinder { radius, height };
        let foot = kernel::Plane::facing(at, axis).step("cylinder")?;
        Ok(
            Self::primitive(made, Source::Cylinder, kind, Ok(Placement::onto(foot)))?.with_recipe(
                SolidRecipe::Cylinder {
                    radius: Length::mm(radius),
                    height: Length::mm(height),
                    at: options.at,
                    axis: options.axis,
                },
            ),
        )
    }

    /// An upright cone that stands on a point. One of the radii may be zero. Its facets
    /// stay within 0.01 mm of the true one
    pub fn cone(
        bottom: Length,
        top: Length,
        height: Length,
        at: impl Into<Point3>,
    ) -> Result<Self> {
        let options = RoundOptions {
            at: at.into().into(),
            ..RoundOptions::default()
        };
        let (bottom, top, height) = (bottom.in_mm(), top.in_mm(), height.in_mm());
        let made = kernel::cone(bottom, top, height, options);
        Self::primitive(
            made,
            Source::Cone,
            cone(bottom, top, height),
            Placement::shift(options.at),
        )
    }

    /// A ball around a point. The middle of a facet lies up to 0.02 mm inside of the true ball
    pub fn sphere(radius: Length, center: impl Into<Point3>) -> Result<Self> {
        let options = RingOptions {
            at: center.into().into(),
            ..RingOptions::default()
        };
        let radius = radius.in_mm();
        let made = kernel::sphere(radius, options);
        let kind = PrimitiveKind::Ball { radius };
        Self::primitive(made, Source::Sphere, kind, Placement::shift(options.at))
    }

    /// A ring that lies flat around a point, with the radius of its middle line and that of its
    /// tube. The middle of a facet lies up to 0.02 mm inside of the true ring, and around the hole
    /// up to 0.01 mm outside
    pub fn torus(ring: Length, tube: Length, center: impl Into<Point3>) -> Result<Self> {
        let options = RingOptions {
            at: center.into().into(),
            ..RingOptions::default()
        };
        let (ring, tube) = (ring.in_mm(), tube.in_mm());
        let made = kernel::torus(ring, tube, options);
        let kind = PrimitiveKind::Ring { ring, tube };
        Self::primitive(made, Source::Torus, kind, Placement::shift(options.at))
    }

    /// Everything in either solid
    pub fn join(&self, other: &Self) -> Result<Self> {
        let made = self.0.union(&other.0).step("join")?;
        Ok(self
            .plus(
                made,
                other.history().clone(),
                Transform::Join.on(self, [other]),
            )
            .with_recipe(SolidRecipe::boolean(
                self,
                Boolean::Join,
                std::slice::from_ref(other),
            )))
    }

    /// What is left of it without the other
    pub fn cut(&self, other: &Self) -> Result<Self> {
        let made = self.0.cut(&other.0).step("cut")?;
        Ok(self
            .less(
                made,
                vec![other.history().clone()],
                Transform::Cut.on(self, [other]),
            )
            .with_recipe(SolidRecipe::boolean(
                self,
                Boolean::Cut,
                std::slice::from_ref(other),
            )))
    }

    /// Everything in any of the solids, in one step. At least one is needed
    pub fn join_all(solids: &[Self]) -> Result<Self> {
        let made = kernel::Solid::join_all(&inner(solids)).step("join")?;
        let all = histories(solids);
        let joined = Transform::Join
            .on(&solids[0], &solids[1..])
            .describe(made, OperationShape::Join(all));
        Ok(if let [only] = solids {
            joined.with_recipe(only.recipe().clone())
        } else {
            joined.with_recipe(SolidRecipe::boolean(
                &solids[0],
                Boolean::Join,
                &solids[1..],
            ))
        })
    }

    /// What is left of it without any of the tools, in one step
    ///
    /// For many small tools in a large part, this is much faster than one cut after the other
    pub fn cut_all(&self, tools: &[Self]) -> Result<Self> {
        let made = self.0.cut_all(&inner(tools)).step("cut")?;
        Ok(self
            .less(made, histories(tools), Transform::Cut.on(self, tools))
            .with_recipe(SolidRecipe::boolean(self, Boolean::Cut, tools)))
    }

    /// Everything that is in both
    pub fn common(&self, other: &Self) -> Result<Self> {
        let made = self.0.intersect(&other.0).step("common part")?;
        Ok(self.shared(made, other).with_recipe(SolidRecipe::boolean(
            self,
            Boolean::Common,
            std::slice::from_ref(other),
        )))
    }

    /// Moves, turns, mirrors or stretches it. Three lengths move it without a turn
    pub fn moved(&self, by: impl Into<Move>) -> Result<Self> {
        let by = by.into().0;
        let made = self.0.moved(by).step("move")?;

        if by != Affine::shift(by.origin) {
            return Ok(self.after(by, made));
        }
        let result = if let ConstructionNode::Block(block) = self.construction() {
            let shifted = BlockRecord {
                center: block.center + Point3::from(by.origin),
                size: block.size,
            };
            Self::block_result(Arc::new(made), shifted)
        } else {
            self.after(by, made)
        };
        Ok(result.with_recipe(SolidRecipe::Shift {
            base: self.recipe().clone(),
            by: by.origin,
        }))
    }

    /// The volume of material
    pub fn volume(&self) -> Volume {
        Volume::mm3(self.0.volume())
    }

    /// The area of the whole surface
    pub fn area(&self) -> Area {
        Area::mm2(self.0.area())
    }

    /// What it weighs without hollows in the print
    ///
    /// The density is above 0 and at most 100 g/cm³
    pub fn mass(&self, density: Density) -> Result<Mass> {
        Ok(self.volume() * MaterialDensity::new("mass", density)?.get())
    }

    /// The smallest box around it
    pub fn bounds(&self) -> Bounds3 {
        Bounds3(self.0.bounds())
    }

    /// The point where it balances
    pub fn centroid(&self) -> Point3 {
        self.0.centroid().into()
    }

    /// How many triangles its surface has
    pub fn triangle_count(&self) -> usize {
        self.0.triangle_count()
    }

    /// How many separate surfaces it has. A sealed hollow counts as one
    pub fn surface_count(&self) -> usize {
        self.0.shell_count()
    }
}

impl Digested for Solid {
    fn digest_into(&self, d: &mut Digester) {
        self.kernel().digest_into(d);
    }
}

impl Digested for kernel::Solid {
    /// Only of the triangles, which is all that files hold of it
    fn digest_into(&self, d: &mut Digester) {
        self.points().as_slice().digest_into(d);
        d.count(self.corners().len());
        for corner in self.corners() {
            d.count(corner.row());
        }
    }
}
