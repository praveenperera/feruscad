//! Meridians from a cone tip to its rim, clear of any side openings

use std::collections::HashSet;

use feruscad_kernel::{
    CornerNumber, EdgeCurve, FaceNumber, Surface, Tolerance, Triangle, TrimmedBody, TrimmedSurface,
    V3, trig::sin_cos_degrees,
};

use super::{EXACT, FlatMesh};

const CHORD: f64 = 0.0001;

/// A frustum has no apex in its triangles. A sector has one on its boundary
pub(super) fn interior_tip(
    body: &TrimmedBody,
    f: FaceNumber,
    mesh: &FlatMesh,
    triangles: &[Triangle],
) -> bool {
    let face = &body.faces[f];
    let TrimmedSurface::Plain(Surface::Cone { axis, .. }) = face.surface else {
        return false;
    };
    let apex = |p: V3| p.distance_to(axis.through) <= EXACT;
    triangles
        .iter()
        .any(|&t| mesh.triangle(t).into_iter().any(apex))
        && !face.outlines.iter().flatten().any(|u| {
            let e = &body.edges[u.edge];
            apex(body.corners[e.from]) || apex(body.corners[e.to])
        })
}

pub(in crate::step) struct ConeTip {
    pub(in crate::step) rim: usize,
    pub(in crate::step) corner: CornerNumber,
}

impl ConeTip {
    /// A single round rim and holes that leave a clear path to the apex.
    /// A second winding rim blocks every meridian, as it must on a frustum
    pub(super) fn fit(
        body: &mut TrimmedBody,
        f: FaceNumber,
        fixed: &mut HashSet<CornerNumber>,
    ) -> Option<Self> {
        let face = &body.faces[f];
        let TrimmedSurface::Plain(Surface::Cone { axis, hollow, .. }) = face.surface else {
            return None;
        };
        let z = axis.direction.vector();
        let tip = axis.through;
        let (rim, id, center, a, b) = face.outlines.iter().enumerate().find_map(|(i, wire)| {
            let [u] = wire.as_slice() else { return None };
            let edge = &body.edges[u.edge];
            let EdgeCurve::Ellipse { center, x, y } = edge.curve else {
                return None;
            };
            // seen along the axis from the open end, the outer rim winds clockwise
            (edge.from == edge.to
                && z.cross(center - tip).len() <= EXACT
                && (x.len() - y.len()).abs() <= EXACT
                && (x.cross(y).dot(z) > 0.) == (u.forward == hollow))
                .then_some((i, u.edge, center, x, y))
        })?;
        let tolerance = Tolerance::new(CHORD, 2.).ok()?;
        let mut sides = Vec::new();
        for (i, wire) in face.outlines.iter().enumerate() {
            if i == rim {
                continue;
            }
            for u in wire {
                let points = body.edges[u.edge].places(&body.corners, tolerance).ok()?;
                sides.extend(points.windows(2).map(|p| [p[0] - tip, p[1] - tip]));
            }
        }
        let clear = |point: V3| {
            let y = z.cross(point - tip).unit();
            let x = y.cross(z);
            sides.iter().all(|[p, q]| {
                p.dot(x).max(q.dot(x)) < -CHORD
                    || p.dot(y).min(q.dot(y)) > CHORD
                    || p.dot(y).max(q.dot(y)) < -CHORD
            })
        };
        let corner = body.edges[id].from;
        if !clear(body.corners[corner]) {
            // only an isolated circle can choose a different start without moving a neighbor
            if fixed.contains(&corner)
                || body
                    .edges
                    .numbered()
                    .any(|(other, e)| other != id && [e.from, e.to].contains(&corner))
            {
                return None;
            }
            body.corners[corner] = (0..36)
                .map(|i| {
                    let (sin, cos) = sin_cos_degrees(f64::from(i) * 10.);
                    center + a * cos + b * sin
                })
                .find(|&p| clear(p))?;
        }
        fixed.insert(corner);
        Some(Self { rim, corner })
    }
}
