//! Outer boundaries for closed surfaces and drilled passages

use super::trace::Outline;
use super::{Chart, Edge, Plan, frame, line, point};
use feruscad_kernel::{EdgeUse, FaceNumber, Surface, TrimmedBody, TrimmedSurface, v2};
use std::f64::consts::TAU;

impl Plan {
    pub(super) fn outlines(
        &mut self,
        face: FaceNumber,
        chart: &Chart,
        wires: &mut Vec<Vec<EdgeUse>>,
        body: &TrimmedBody,
    ) -> Option<()> {
        let paths = wires
            .iter()
            .map(|wire| self.trace(face, chart, wire, body))
            .collect::<Option<Vec<_>>>()?;
        if paths.iter().any(|p| !p.closed()) {
            // the two ends of a bore wind around the cylinder in opposite directions
            let [a, b] = paths.as_slice() else {
                return None;
            };
            let ([lower], [upper]) = (wires[0].as_slice(), wires[1].as_slice()) else {
                return None;
            };
            let (bottom, top) = if a.last.x > a.first.x {
                ((*lower, a), (*upper, b))
            } else {
                ((*upper, b), (*lower, a))
            };
            *wires = vec![self.passage(face, chart, bottom, top)?];
        } else if matches!(
            chart.surface,
            TrimmedSurface::Plain(Surface::Sphere { .. } | Surface::Torus { .. })
        ) {
            // a clockwise trim alone would make OCCT keep the opening as the face
            let outer = paths.iter().filter(|p| p.area > 0.).count();
            if outer == 0
                && matches!(chart.surface, TrimmedSurface::Plain(Surface::Torus { .. }))
                && wires.iter().all(|wire| wire.len() == 1)
                && paths.iter().all(|p| p.inside(0., TAU))
            {
                wires.insert(0, self.band(face, chart, Vec::new(), body)?.0);
            } else if outer != 1 {
                return None;
            }
        }
        Some(())
    }

    /// Join two winding curves by a seam. Where the curve origins have
    /// different longitudes the seam turns along a circle between the rims
    fn passage(
        &mut self,
        face: FaceNumber,
        c: &Chart,
        (bottom, a): (EdgeUse, &Outline),
        (top, b): (EdgeUse, &Outline),
    ) -> Option<Vec<EdgeUse>> {
        let TrimmedSurface::Plain(Surface::Cylinder { radius, .. }) = *c.surface else {
            return None;
        };
        let turn = v2(TAU, 0.);
        if !a.monotone
            || !b.monotone
            || a.high.y >= b.low.y
            || (a.first + turn).distance_to(a.last) > 1e-7
            || (b.last + turn).distance_to(b.first) > 1e-7
        {
            return None;
        }
        let start = a.first;
        let end = b.last;
        let from = self.edges[bottom.edge].ends[0];
        let to = self.edges[top.edge].ends[0];
        let mut stops = vec![(start, from)];
        if (end.x - start.x).abs() * radius > 1e-7 {
            let mid = (a.high.y + b.low.y) * 0.5;
            for u in [start.x, end.x] {
                let p = v2(u, mid);
                stops.push((p, self.corners.push(c.at(p))));
            }
        }
        stops.push((end, to));
        let mut wire = vec![bottom];
        for pair in stops.windows(2) {
            let (p, from) = pair[0];
            let (q, to) = pair[1];
            let (curve, range, origin, direction) = if q.y == p.y {
                let sign = (q.x - p.x).signum();
                let axes = frame(c.origin + c.z * p.y, c.x, c.y * sign);
                (
                    format!("2 {axes} {radius:?}"),
                    [sign * p.x, sign * q.x],
                    v2(0., p.y),
                    v2(sign, 0.),
                )
            } else {
                (
                    format!("1 {} {}", point(c.at(p)), point(c.z)),
                    [0., q.y - p.y],
                    p,
                    v2(0., 1.),
                )
            };
            let edge = self.edges.push(Edge {
                ends: [from, to],
                curve: Some(curve),
                range,
                traces: vec![(
                    face,
                    line(origin + turn, direction),
                    Some(line(origin, direction)),
                )],
            });
            wire.push(EdgeUse {
                edge,
                forward: true,
            });
        }
        wire.push(top);
        for i in (1..wire.len() - 1).rev() {
            wire.push(wire[i].turned());
        }
        Some(wire)
    }
}
