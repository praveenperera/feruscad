//! Meridians from a cone tip to its rim, clear of any side openings

use std::collections::HashSet;

use feruscad_kernel::{
    CornerNumber, EdgeCurve, FaceNumber, Surface, Tolerance, Triangle, TrimmedBody, TrimmedSurface,
    V3,
};

use super::{EXACT, FlatMesh};
use crate::brep::{CLEAR, Meridian, is_pinned, places_around};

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

/// Where the seam from the tip of a cone reaches its rim
pub(crate) struct ConeTip {
    /// Which outline of the face the rim is
    pub(crate) rim: usize,
    pub(crate) corner: CornerNumber,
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
        let tolerance = Tolerance::new(CLEAR, 2.).ok()?;
        let mut sides = Vec::new();
        for (i, wire) in face.outlines.iter().enumerate() {
            if i == rim {
                continue;
            }
            for u in wire {
                let points = body.edges[u.edge].places(&body.corners, tolerance).ok()?;
                sides.extend(points.windows(2).map(|p| [p[0], p[1]]));
            }
        }
        let clear = |point: V3| {
            let seam = Meridian::through(axis, point);
            sides.iter().all(|&line| seam.is_clear_of(line, CLEAR))
        };
        let corner = body.edges[id].from;
        if !clear(body.corners[corner]) {
            // only an isolated circle can choose a different start without moving a neighbor
            if fixed.contains(&corner) || is_pinned(body, id) {
                return None;
            }
            body.corners[corner] = places_around(center, a, b).find(|&p| clear(p))?;
        }
        // without side openings any corner will do, so the face beside it may still move this one
        if !sides.is_empty() {
            fixed.insert(corner);
        }
        Some(Self { rim, corner })
    }
}
