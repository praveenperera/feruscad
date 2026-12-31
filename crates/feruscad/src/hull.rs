//! Solids around others, sums of solids, and solids from flat faces

use feruscad_kernel::{self as kernel, HullError, Id, PointId, Table, V3};
use feruscad_units::Length;

use crate::fault::{Fault, FaultCode, InStep, Result};
use crate::operation::{Source, Transform};
use crate::parametric::{RecordedSolid, solid_recipe};
use crate::point::Point3;
use crate::solid::Solid;

/// How far a corner may lie off the plane of its face
const FLAT_ENOUGH_MM: f64 = 0.001;

/// Hulls, sums and solids from faces
impl Solid {
    /// The smallest solid without dents around several solids
    ///
    /// Curved faces take part with their facets, so the hull is as exact as the solids are
    pub fn hull(solids: &[Self]) -> Result<Self> {
        kernel::Solid::hull_of(solids.iter().map(|s| &*s.0))
            .around("hull")
            .map(|s| {
                Transform::Hull
                    .on(&solids[0], &solids[1..])
                    .finish(s)
                    .with_recipe(RecordedSolid::Hull(
                        solids.iter().map(|s| s.recipe().clone()).collect(),
                    ))
            })
    }

    /// The smallest solid without dents around points
    pub fn hull_of_points(points: &[Point3]) -> Result<Self> {
        let points: Vec<V3> = points.iter().map(|&p| p.into()).collect();
        kernel::Solid::hull_of_points(&points)
            .around("hull of points")
            .map(|s| {
                Source::PointHull
                    .named(s, "hull")
                    .of_op(solid_recipe::hull_of_points(&points), &[])
            })
    }

    /// Whether it has no dents
    pub fn is_convex(&self) -> bool {
        self.0.is_convex()
    }

    /// Everything that a tool covers while its origin moves through the solid, which is called a
    /// Minkowski sum
    ///
    /// A ball rounds every outer edge, and a block grows the solid along the axes. The solid may
    /// have any shape, although one with dents takes long. The tool may have none
    pub fn grown_by(&self, tool: &Self) -> Result<Self> {
        self.0.minkowski(&tool.0).around("Minkowski sum").map(|s| {
            Transform::Minkowski
                .on(self, [tool])
                .named(s, "hull")
                .of_op(solid_recipe::sum(), &[self, tool])
        })
    }

    /// A solid from points and flat faces with any number of corners each
    ///
    /// Every face lists its corners by their number in `points`, counterclockwise seen from outside,
    /// or all faces the other way. Faces may have dents
    pub fn polyhedron(points: &[Point3], faces: &[Vec<usize>]) -> Result<Self> {
        let vertices: Table<PointId, V3> = points.iter().map(|&p| p.into()).collect();
        // any number past the last point is as wrong as the first one, which always fits
        let known = |&corner: &usize| PointId::new(corner.min(vertices.len()));
        let polygons: Vec<Vec<PointId>> = faces
            .iter()
            .map(|face| face.iter().map(known).collect())
            .collect();
        kernel::Solid::polyhedron(&vertices, &polygons, FLAT_ENOUGH_MM)
            .step("polyhedron")
            .map(|s| {
                Source::Polyhedron
                    .named(s, "hull")
                    .of_op(solid_recipe::polyhedron(&vertices.into_vec(), faces), &[])
            })
    }
}

trait Around {
    fn around(self, step: &str) -> Result<kernel::Solid>;
}

impl Around for std::result::Result<kernel::Solid, HullError> {
    fn around(self, step: &str) -> Result<kernel::Solid> {
        self.map_err(|e| {
            let plain = |code| Fault::new(code, step, e.to_string());
            match e {
                HullError::Shape(e) => Fault::of_shape(step, e),
                HullError::Empty => plain(FaultCode::EmptyList),
                HullError::Flat => plain(FaultCode::Degenerate).hint(format!(
                    "give one of them more than {} of height",
                    Length::mm(kernel::SPECK)
                )),
                HullError::NotConvex => plain(FaultCode::BadOptions)
                    .hint("add several tools without dents one after the other, and join the sums"),
            }
        })
    }
}
