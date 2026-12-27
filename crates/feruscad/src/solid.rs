//! Closed, sound solids

use std::sync::Arc;

use feruscad_files::{Finish, FixedReason, History, Primitive, PrimitiveKind, Similarity};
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
use crate::operation::{Dependencies, Source, Transform};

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
        inputs.describe(made, |made| {
            History::cut(self.history(), tools, self.0.bounds(), made)
        })
    }

    pub(crate) fn plus(&self, made: kernel::Solid, other: History, inputs: Dependencies) -> Self {
        inputs.describe(made, |made| {
            History::join(vec![self.history().clone(), other], made)
        })
    }

    pub(crate) fn shared(&self, made: kernel::Solid, other: &Self) -> Self {
        let both = vec![self.history().clone(), other.history().clone()];
        Transform::Common
            .on(self, [other])
            .describe(made, |made| History::common(both, made))
    }

    pub(crate) fn after(&self, by: Affine, made: kernel::Solid) -> Self {
        let inputs = Transform::Move.on(self, []).with(&by);
        match Similarity::new(by) {
            Some(by) => inputs.describe(made, |made| self.history().moved(by, made)),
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
        inputs.describe(made, |made| {
            let copy = |by: Similarity| self.history().moved(by, &self.0);
            let copies: Vec<History> = places.into_iter().map(copy).collect();
            // nobody has the surface of a single copy, only that of all of them
            if copies.iter().all(History::is_described) {
                History::join(copies, made)
            } else {
                History::fixed(Arc::clone(made), FixedReason::Step(step))
            }
        })
    }

    /// It with work on some of its edges, which is `made`
    pub(crate) fn dressed(
        &self,
        edges: &kernel::ChosenEdges,
        finish: Finish,
        made: kernel::Solid,
        step: &'static str,
    ) -> Self {
        let (op, size) = match finish {
            Finish::Round(r) => (Transform::Fillet, r),
            Finish::Chamfer(w) => (Transform::Chamfer, w),
        };
        let selected: Vec<_> = edges
            .sides_on(self.kernel())
            .expect("successful finish")
            .iter()
            .map(|side| side.row())
            .collect();
        op.on(self, [])
            .with(&selected)
            .with(&Length::mm(size))
            .describe(made, |made| {
                let known = self.history().finished(&self.0, edges, finish, made);
                // the kernel has just worked on the same edges, so they are there
                known.unwrap_or_else(|_| History::fixed(Arc::clone(made), FixedReason::Step(step)))
            })
    }

    fn primitive(
        made: std::result::Result<kernel::Solid, ShapeError>,
        source: Source,
        kind: PrimitiveKind,
        place: std::result::Result<Placement, PlacementError>,
    ) -> Result<Self> {
        let made = source.make(made.step(source.kind().name())?);
        Ok(match place {
            Ok(place) => made.known_as(History::primitive(Primitive { kind, place })),
            Err(_) => made,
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
        let place = Placement::shift(center - size * 0.5);
        let output = Arc::new(made.step("box")?);
        let history = match place {
            Ok(place) => History::primitive(Primitive {
                kind: PrimitiveKind::Block { size },
                place,
            }),
            Err(_) => History::fixed(output.clone(), FixedReason::Step("box")),
        };
        let stock = BlockRecord {
            size: size.into(),
            center: center.into(),
        };
        Ok(Self::block_result(output, history, stock))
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
        Self::primitive(made, Source::Cylinder, kind, Placement::shift(options.at))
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
        Self::primitive(made, Source::Cylinder, kind, Ok(Placement::onto(foot)))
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
        Ok(self.plus(
            made,
            other.history().clone(),
            Transform::Join.on(self, [other]),
        ))
    }

    /// What is left of it without the other
    pub fn cut(&self, other: &Self) -> Result<Self> {
        let made = self.0.cut(&other.0).step("cut")?;
        Ok(self.less(
            made,
            vec![other.history().clone()],
            Transform::Cut.on(self, [other]),
        ))
    }

    /// Everything in any of the solids, in one step. At least one is needed
    pub fn join_all(solids: &[Self]) -> Result<Self> {
        let made = kernel::Solid::join_all(&inner(solids)).step("join")?;
        let all = histories(solids);
        Ok(Transform::Join
            .on(&solids[0], &solids[1..])
            .describe(made, |made| History::join(all, made)))
    }

    /// What is left of it without any of the tools, in one step
    ///
    /// For many small tools in a large part, this is much faster than one cut after the other
    pub fn cut_all(&self, tools: &[Self]) -> Result<Self> {
        let made = self.0.cut_all(&inner(tools)).step("cut")?;
        Ok(self.less(made, histories(tools), Transform::Cut.on(self, tools)))
    }

    /// Everything that is in both
    pub fn common(&self, other: &Self) -> Result<Self> {
        let made = self.0.intersect(&other.0).step("common part")?;
        Ok(self.shared(made, other))
    }

    /// Moves, turns, mirrors or stretches it. Three lengths move it without a turn
    pub fn moved(&self, by: impl Into<Move>) -> Result<Self> {
        let by = by.into().0;
        let made = self.0.moved(by).step("move")?;

        if let ConstructionNode::Block(block) = self.construction()
            && by == Affine::shift(by.origin)
        {
            let shifted = BlockRecord {
                center: block.center + Point3::from(by.origin),
                size: block.size,
            };
            let output = Arc::new(made);
            let history = self
                .history()
                .moved(Similarity::new(by).expect("translation"), &output);
            return Ok(Self::block_result(output, history, shifted));
        }
        Ok(self.after(by, made))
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
