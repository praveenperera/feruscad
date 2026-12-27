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

/// A closed, sound solid
///
/// Every step refuses what would leave a damaged surface, so whoever holds a `Solid` can rely on it.
/// It also remembers the steps that made it, for the CAD programs that can repeat them
#[derive(Clone, Debug)]
pub struct Solid(pub(crate) Arc<kernel::Solid>, History, ConstructionNode);

impl From<kernel::Solid> for Solid {
    /// Takes a solid that the kernel made, for steps that are not here. It is as sound as any other
    fn from(solid: kernel::Solid) -> Self {
        Self::fixed(solid, "a step of the kernel")
    }
}

/// The solids of the kernel behind some
pub(crate) fn inner(solids: &[Solid]) -> Vec<&kernel::Solid> {
    solids.iter().map(|s| &*s.0).collect()
}

/// How some solids were made
fn histories(solids: &[Solid]) -> Vec<History> {
    solids.iter().map(|s| s.1.clone()).collect()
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
    /// A solid of which only the surface is known, as `step` keeps no description of its own
    pub(crate) fn fixed(solid: impl Into<Arc<kernel::Solid>>, step: &'static str) -> Self {
        let solid = solid.into();
        let history = History::fixed(Arc::clone(&solid), FixedReason::Step(step));
        Self(solid, history, ConstructionNode::Base)
    }

    /// A solid of a file that another program wrote. Steps after it are kept as steps on this base
    pub(crate) fn imported(solid: kernel::Solid) -> Self {
        Self::recorded(solid, |own| {
            History::fixed(Arc::clone(own), FixedReason::Imported)
        })
    }

    /// The same for a step that may fail
    pub(crate) fn made(
        made: std::result::Result<kernel::Solid, ShapeError>,
        step: &'static str,
    ) -> Result<Self> {
        made.step(step).map(|s| Self::fixed(s, step))
    }

    /// A solid with a description of the step that made it
    pub(crate) fn recorded(
        solid: kernel::Solid,
        history: impl FnOnce(&Arc<kernel::Solid>) -> History,
    ) -> Self {
        let solid = Arc::new(solid);
        let history = history(&solid);
        Self(solid, history, ConstructionNode::Base)
    }

    /// The same solid with a better description of how it was made
    pub(crate) fn known_as(self, history: History) -> Self {
        Self(self.0, history, self.2)
    }

    /// The same shape with other names on its faces
    pub(crate) fn renamed(&self, solid: kernel::Solid) -> Self {
        Self(Arc::new(solid), self.1.clone(), self.2.clone())
    }

    /// The drill and direct edit steps behind this evaluation, newest first
    pub fn construction(&self) -> &ConstructionNode {
        &self.2
    }

    pub(crate) fn constructed(self, step: ConstructionNode) -> Self {
        Self(self.0, self.1, step)
    }

    /// How it was made
    pub(crate) fn history(&self) -> &History {
        &self.1
    }

    /// What is left of it after tools with these histories, which is `made`
    pub(crate) fn less(&self, made: kernel::Solid, tools: Vec<History>) -> Self {
        let room = self.0.bounds();
        Self::recorded(made, |made| History::cut(&self.1, tools, room, made))
    }

    /// It and others with these histories together, which is `made`
    pub(crate) fn plus(&self, made: kernel::Solid, others: Vec<History>) -> Self {
        let all = [self.1.clone()].into_iter().chain(others).collect();
        Self::recorded(made, |made| History::join(all, made))
    }

    /// What it shares with another one, which is `made`
    pub(crate) fn shared(&self, made: kernel::Solid, other: History) -> Self {
        let both = vec![self.1.clone(), other];
        Self::recorded(made, |made| History::common(both, made))
    }

    /// It after a move, which is `made`. `step` names a move that is none for a CAD program, as it
    /// stretches
    pub(crate) fn after(&self, by: Affine, made: kernel::Solid, step: &'static str) -> Self {
        match Similarity::new(by) {
            Some(by) => Self::recorded(made, |made| self.1.moved(by, made)),
            None => Self::fixed(made, step),
        }
    }

    /// Copies of it at some places, the first where it is, which are `made` together
    pub(crate) fn copied(
        &self,
        made: kernel::Solid,
        places: impl IntoIterator<Item = Affine>,
        step: &'static str,
    ) -> Self {
        let places = places.into_iter().map(Similarity::new);
        let Some(places) = places.collect::<Option<Vec<_>>>() else {
            return Self::fixed(made, step);
        };
        Self::recorded(made, |made| {
            let copy = |by: Similarity| self.1.moved(by, &self.0);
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
        Self::recorded(made, |made| {
            let known = self.1.finished(&self.0, edges, finish, made);
            // the kernel has just worked on the same edges, so they are there
            known.unwrap_or_else(|_| History::fixed(Arc::clone(made), FixedReason::Step(step)))
        })
    }

    fn primitive(
        made: std::result::Result<kernel::Solid, ShapeError>,
        step: &'static str,
        kind: PrimitiveKind,
        place: std::result::Result<Placement, PlacementError>,
    ) -> Result<Self> {
        let made = made.step(step)?;
        Ok(match place {
            Ok(place) => {
                let primitive = Primitive { kind, place };
                Self::recorded(made, |_| History::primitive(primitive))
            }
            // the shape is there, and only its description would lie too far away
            Err(_) => Self::fixed(made, step),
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
        let block = Self::primitive(made, "box", PrimitiveKind::Block { size }, place)?;
        let stock = BlockRecord {
            size: size.into(),
            center: center.into(),
        };
        Ok(block.constructed(ConstructionNode::Block(Arc::new(stock))))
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
        Self::primitive(made, "cylinder", kind, Placement::shift(options.at))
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
        Self::primitive(made, "cylinder", kind, Ok(Placement::onto(foot)))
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
            "cone",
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
        Self::primitive(made, "sphere", kind, Placement::shift(options.at))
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
        Self::primitive(made, "torus", kind, Placement::shift(options.at))
    }

    /// Everything in either solid
    pub fn join(&self, other: &Self) -> Result<Self> {
        let made = self.0.union(&other.0).step("join")?;
        Ok(self.plus(made, vec![other.1.clone()]))
    }

    /// What is left of it without the other
    pub fn cut(&self, other: &Self) -> Result<Self> {
        let made = self.0.cut(&other.0).step("cut")?;
        Ok(self.less(made, vec![other.1.clone()]))
    }

    /// Everything in any of the solids, in one step. At least one is needed
    pub fn join_all(solids: &[Self]) -> Result<Self> {
        let made = kernel::Solid::join_all(&inner(solids)).step("join")?;
        let all = histories(solids);
        Ok(Self::recorded(made, |made| History::join(all, made)))
    }

    /// What is left of it without any of the tools, in one step
    ///
    /// For many small tools in a large part, this is much faster than one cut after the other
    pub fn cut_all(&self, tools: &[Self]) -> Result<Self> {
        let made = self.0.cut_all(&inner(tools)).step("cut")?;
        Ok(self.less(made, histories(tools)))
    }

    /// Everything that is in both
    pub fn common(&self, other: &Self) -> Result<Self> {
        let made = self.0.intersect(&other.0).step("common part")?;
        Ok(self.shared(made, other.1.clone()))
    }

    /// Moves, turns, mirrors or stretches it. Three lengths move it without a turn
    pub fn moved(&self, by: impl Into<Move>) -> Result<Self> {
        let by = by.into().0;
        let made = self.0.moved(by).step("move")?;
        let moved = self.after(by, made, "stretch");
        if let ConstructionNode::Block(block) = self.construction()
            && by == Affine::shift(by.origin)
        {
            let shifted = BlockRecord {
                center: block.center + Point3::from(by.origin),
                size: block.size,
            };
            return Ok(moved.constructed(ConstructionNode::Block(Arc::new(shifted))));
        }
        Ok(moved)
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
