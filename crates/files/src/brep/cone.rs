//! Seams from the tip of a cone to its rim, clear of the other borders of its face
//!
//! A cone that keeps its tip needs a line from there to the rim in most formats. A line through a side
//! hole makes a program keep the wrong part of the surface, so each writer looks for a free one. How a
//! rim comes apart where none of its corners is free depends on what the format can hold

use feruscad_kernel::{
    Axis, EdgeNumber, TrimmedBody, V3,
    trig::{atan2, sin_cos_degrees},
};

/// How far a seam stays from the other borders, and how closely lines follow those, in mm
pub(crate) const CLEAR: f64 = 0.0001;

/// The half plane that starts at the axis of a cone and goes through a point beside it
pub(crate) struct Meridian {
    tip: V3,
    /// Away from the axis
    pub(crate) out: V3,
    across: V3,
}

impl Meridian {
    pub(crate) fn through(cone: Axis, p: V3) -> Self {
        let z = cone.direction.vector();
        let out = z.cross(p - cone.through).cross(z).unit();
        Self {
            tip: cone.through,
            out,
            across: z.cross(out),
        }
    }

    /// Which side of it a point lies on, and how far
    pub(crate) fn side(&self, p: V3) -> f64 {
        (p - self.tip).dot(self.across)
    }

    /// Whether a line keeps more than `gap` away from the half plane
    pub(crate) fn is_clear_of(&self, line: [V3; 2], gap: f64) -> bool {
        let [a, b] = line.map(|p| (p - self.tip).dot(self.out));
        if a.max(b) < -gap {
            return true;
        }
        let [a, b] = line.map(|p| self.side(p));
        a.min(b) > gap || a.max(b) < -gap
    }
}

/// The places on an ellipse where the seam of a free rim can start, ten degrees apart
pub(crate) fn places_around(center: V3, x: V3, y: V3) -> impl Iterator<Item = V3> {
    (0..36).map(move |i| {
        let (sin, cos) = sin_cos_degrees(f64::from(i) * 10.0);
        center + x * cos + y * sin
    })
}

/// Whether another edge ends at the corner of a closed one, which then cannot move along its curve
pub(crate) fn is_pinned(body: &TrimmedBody, rim: EdgeNumber) -> bool {
    let corner = body.edges[rim].from;
    body.edges
        .numbered()
        .any(|(id, e)| id != rim && [e.from, e.to].contains(&corner))
}

/// How far a path goes around an axis, in radians. The outlines of a cone with its tip make one full
/// turn in all, and those of any other piece of it cancel each other
pub(crate) fn winding(axis: Axis, path: &[V3]) -> f64 {
    let z = axis.direction.vector();
    let turns = path.windows(2).map(|p| {
        let [a, b] = [p[0], p[1]].map(|p| z.cross(p - axis.through));
        atan2(z.dot(a.cross(b)), a.dot(b))
    });
    turns.sum()
}
