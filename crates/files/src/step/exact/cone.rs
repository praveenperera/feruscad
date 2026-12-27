//! Meridians from a cone tip to its rim, clear of any side openings

use feruscad_kernel::{
    CornerNumber, EdgeCurve, Surface, Tolerance, TrimmedBody, TrimmedFace, TrimmedSurface, V3,
    trig::sin_cos_degrees,
};

use super::EXACT;

const CHORD: f64 = 0.0001;

pub(in crate::step) struct ConeTip {
    pub(in crate::step) rim: usize,
    pub(in crate::step) corner: CornerNumber,
    pub(in crate::step) point: V3,
}

impl ConeTip {
    /// A single round rim and holes that leave a clear path to the apex.
    /// A second winding rim blocks every meridian, as it must on a frustum
    pub(in crate::step) fn fit(body: &TrimmedBody, face: &TrimmedFace) -> Option<Self> {
        let TrimmedSurface::Plain(Surface::Cone { axis, hollow, .. }) = face.surface else {
            return None;
        };
        if face.outlines.len() < 2 {
            return None;
        }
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
        let mut point = body.corners[corner];
        if !clear(point) {
            // only an isolated circle can choose a different start without moving a neighbor
            if body
                .edges
                .numbered()
                .any(|(other, e)| other != id && [e.from, e.to].contains(&corner))
            {
                return None;
            }
            point = (0..36)
                .map(|i| {
                    let (sin, cos) = sin_cos_degrees(f64::from(i) * 10.);
                    center + a * cos + b * sin
                })
                .find(|&p| clear(p))?;
        }
        Some(Self { rim, corner, point })
    }
}
