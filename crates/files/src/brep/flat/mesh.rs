//! The triangles of a body with their places as a file has them

use feruscad_kernel::{Color, FaceNumber, PointId, Side, Solid, Surface, Table, Triangle, V3, v3};

use super::Flat;

/// Decimals of a coordinate in mm. With 9, Open CASCADE calls a hollow broken that is 0.000008 mm
/// wide and lies askew, as the rounding tilts its faces
pub(crate) const PLACE_DECIMALS: usize = 12;

/// One for each step of the last decimal of a coordinate
const PLACE_SCALE: f64 = 1e12;

/// The triangles of a body with their places as the file has them
pub(in crate::brep) struct FlatMesh {
    pub(in crate::brep) points: Table<PointId, V3>,
    corners: Table<Side, PointId>,
    pub(in crate::brep) pair: Table<Side, Side>,
    /// The plane that the solid knows for a triangle
    pub(in crate::brep) known: Table<Triangle, Option<Flat>>,
    pub(in crate::brep) colors: Table<Triangle, Option<Color>>,
}

/// A place as the file has it
pub(in crate::brep) fn rounded(p: V3) -> V3 {
    let round = |x: f64| (x * PLACE_SCALE).round() / PLACE_SCALE;
    v3(round(p.x), round(p.y), round(p.z))
}

impl FlatMesh {
    pub(in crate::brep) fn of(solid: &Solid, colors: &Table<FaceNumber, Option<Color>>) -> Self {
        let numbers = solid.face_numbers();
        let plane = |&f: &FaceNumber| match solid.surface(f) {
            Some(Surface::Flat { through, outward }) => Some(Flat {
                through,
                outward: outward.vector(),
            }),
            _ => None,
        };
        Self {
            points: solid.points().map(|&p| rounded(p)),
            corners: solid.corners().clone(),
            pair: solid.pair().clone(),
            known: numbers.map(plane),
            colors: numbers.map(|&f| colors[f]),
        }
    }

    /// The same triangles between other places
    pub(in crate::brep) fn with_places(&self, points: Table<PointId, V3>) -> Self {
        Self {
            points,
            corners: self.corners.clone(),
            pair: self.pair.clone(),
            known: self.known.clone(),
            colors: self.colors.clone(),
        }
    }

    /// The number of triangles
    pub(in crate::brep) fn count(&self) -> usize {
        self.colors.len()
    }

    /// Every triangle in order
    pub(in crate::brep) fn triangles(&self) -> impl ExactSizeIterator<Item = Triangle> + use<> {
        self.colors.ids()
    }

    /// The point that a side starts from
    pub(in crate::brep) fn from(&self, h: Side) -> PointId {
        self.corners[h]
    }

    /// The point that a side leads to
    pub(in crate::brep) fn to(&self, h: Side) -> PointId {
        self.corners[h.after()]
    }

    /// The triangle on the other side of an edge
    pub(in crate::brep) fn across(&self, h: Side) -> Triangle {
        self.pair[h].triangle()
    }

    pub(in crate::brep) fn triangle(&self, t: Triangle) -> [V3; 3] {
        t.sides().map(|h| self.points[self.corners[h]])
    }

    /// Twice the area along the direction that a triangle faces
    pub(in crate::brep) fn normal(&self, t: Triangle) -> V3 {
        let [a, b, c] = self.triangle(t);
        (b - a).cross(c - a)
    }

    /// The least height of a triangle
    pub(in crate::brep) fn height(&self, t: Triangle) -> f64 {
        let [a, b, c] = self.triangle(t);
        let longest = a.distance_to(b).max(b.distance_to(c)).max(c.distance_to(a));
        if longest > 0.0 {
            self.normal(t).len() / longest
        } else {
            0.0
        }
    }

    /// How far the corners of a triangle leave a plane
    pub(in crate::brep) fn leaves(&self, t: Triangle, plane: Flat) -> f64 {
        self.triangle(t).into_iter().fold(0.0, |most, p| {
            most.max((p - plane.through).dot(plane.outward).abs())
        })
    }
}
