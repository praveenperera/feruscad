//! Pole and seam selection for spheres with multi-edge boundaries

use std::f64::consts::TAU;

use feruscad_kernel::{
    ORIGIN, Tolerance, TrimmedBody, TrimmedFace, V3,
    trig::{atan2, sin_cos},
    v3,
};

use super::{Frame, IgesWriteError};
use crate::step::flat::axes;

impl Frame {
    pub(crate) fn trimmed_sphere(
        body: &TrimmedBody,
        face: &TrimmedFace,
        center: V3,
        radius: f64,
        hollow: bool,
    ) -> Result<Self, IgesWriteError> {
        let chord = 0.0001_f64.min(radius * 0.001);
        let tolerance = Tolerance::new(chord, 2.0)?;
        let mut segments = Vec::new();
        let mut corners = Vec::new();
        let mut area = ORIGIN;
        for u in face.outlines.iter().flatten() {
            let edge = &body.edges[u.edge];
            let mut points = edge
                .places(&body.corners, tolerance)
                .map_err(|_| IgesWriteError::Boundary)?;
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

        let z = pole(&segments, area, radius, chord).ok_or(IgesWriteError::Boundary)?;
        // put the seam midway between the most widely separated longitudes
        let (x, y) = axes(z);
        let mut angles: Vec<_> = corners.iter().map(|p| atan2(p.dot(y), p.dot(x))).collect();
        angles.sort_by(f64::total_cmp);
        angles.push(angles.first().ok_or(IgesWriteError::Boundary)? + TAU);
        let pair = angles
            .windows(2)
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
            .ok_or(IgesWriteError::Boundary)?;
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
