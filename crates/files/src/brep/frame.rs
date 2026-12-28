//! Square directions on a surface, and where the poles and the seam of a trimmed ball go

use std::f64::consts::TAU;

use feruscad_kernel::{
    Direction, ORIGIN, Tolerance, TrimmedBody, TrimmedFace, V3,
    trig::{atan2, sin_cos},
    v3,
};

use super::ExactError;

/// The directions that a ball is told by: its poles lie along `z`, and its seam starts at `x`
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    pub(crate) x: V3,
    pub(crate) z: V3,
}

/// Two directions in a plane, at right angles to each other and the plane
pub(crate) fn axes(n: V3) -> (V3, V3) {
    let far = if n.x.abs() <= n.y.abs() && n.x.abs() <= n.z.abs() {
        Direction::X
    } else if n.y.abs() <= n.z.abs() {
        Direction::Y
    } else {
        Direction::Z
    };
    let x = far.vector().cross(n).unit();
    (x, n.cross(x))
}

impl Frame {
    /// Any seam around an axis
    pub(crate) fn around(z: V3) -> Self {
        Self { x: axes(z).0, z }
    }

    /// Poles away from every border of a face, one of them inside it where the border winds around,
    /// and the seam in the widest gap between its corners
    ///
    /// A pole on a border can make a program keep the other side of the ball
    pub(super) fn trimmed_sphere(
        body: &TrimmedBody,
        face: &TrimmedFace,
        center: V3,
        radius: f64,
        hollow: bool,
    ) -> Result<Self, ExactError> {
        let chord = 0.0001_f64.min(radius * 0.001);
        let tolerance = Tolerance::new(chord, 2.0).map_err(ExactError::Tolerance)?;
        let mut segments = Vec::new();
        let mut corners = Vec::new();
        let mut area = ORIGIN;
        for u in face.outlines.iter().flatten() {
            let edge = &body.edges[u.edge];
            let mut points = edge
                .places(&body.corners, tolerance)
                .map_err(|_| ExactError::Boundary)?;
            // the winding must describe the kept side even for a cavity
            if u.forward == hollow {
                points.reverse();
            }
            corners.push(points[0] - center);
            for p in points.windows(2) {
                let (a, b) = (p[0] - center, p[1] - center);
                area = area + a.cross(b);
                segments.push((a, b));
            }
        }

        let z = pole(&segments, area, radius, chord).ok_or(ExactError::Boundary)?;
        // put the seam midway between the most widely separated longitudes
        let (x, y) = axes(z);
        let mut angles: Vec<_> = corners.iter().map(|p| atan2(p.dot(y), p.dot(x))).collect();
        angles.sort_by(f64::total_cmp);
        angles.push(angles.first().ok_or(ExactError::Boundary)? + TAU);
        let pair = angles
            .windows(2)
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
            .ok_or(ExactError::Boundary)?;
        let (sin, cos) = sin_cos((pair[0] + pair[1]) * 0.5);
        Ok(Self {
            x: x * cos + y * sin,
            z,
        })
    }
}

fn pole(segments: &[(V3, V3)], area: V3, radius: f64, chord: f64) -> Option<V3> {
    // the vector area points into a convex patch. Try other axes too for
    // concave patches, holes and symmetric trims whose vector area vanishes
    let mut best = None;
    let mut score = (false, 0.);
    let grid = (-1..=1).flat_map(|i| {
        (-1..=1)
            .flat_map(move |j| (0..=1).map(move |k| v3(f64::from(i), f64::from(j), f64::from(k))))
    });
    for axis in std::iter::once(area).chain(grid) {
        if axis == ORIGIN {
            continue;
        }
        let z = axis.unit();
        let (_, y) = axes(z);
        let mut gap = radius;
        let mut winding = 0;
        for &(a, b) in segments {
            // minimum distance of the chord to either pole's axis
            let p = z.cross(a);
            let d = z.cross(b - a);
            let t = if d.dot(d) > 0. {
                (-p.dot(d) / d.dot(d)).clamp(0., 1.)
            } else {
                0.
            };
            gap = gap.min((p + d * t).len());
            let (ay, by) = (a.dot(y), b.dot(y));
            if ay <= 0. && by > 0. && z.dot(a.cross(b)) > 0. {
                winding += 1;
            }
            if by <= 0. && ay > 0. && z.dot(a.cross(b)) < 0. {
                winding -= 1;
            }
        }
        // a nonzero turn separates the two poles. Its sign identifies
        // the one inside the face, including on a more-than-half sphere
        let rank = (winding != 0, gap);
        if gap > 2. * chord && rank > score {
            score = rank;
            best = Some(if winding < 0 { -z } else { z });
        }
    }
    best
}
