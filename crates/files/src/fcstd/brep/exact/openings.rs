//! Outer boundaries for closed surfaces and drilled passages

use super::trace::Outline;
use super::{Chart, Edge, Plan, line, point};
use feruscad_kernel::{
    CornerNumber, EdgeCurve, EdgeNumber, EdgeSpline, EdgeUse, FaceNumber, Surface, Table,
    TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface, V3, v2,
};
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

    /// A straight seam limits the parameter domain to exactly one turn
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
        if (end.x - start.x).abs() * radius > 1e-7 {
            return None;
        }
        let direction = v2(0., 1.);
        let seam = self.edges.push(Edge {
            ends: [from, to],
            curve: Some(format!("1 {} {}", point(c.at(start)), point(c.z))),
            range: [0., end.y - start.y],
            traces: vec![(
                face,
                line(start + turn, direction),
                Some(line(start, direction)),
            )],
        });
        let up = EdgeUse {
            edge: seam,
            forward: true,
        };
        Some(vec![bottom, up, top, up.turned()])
    }
}

/// Align the closed rims of a bore before either adjacent face is written
pub(super) fn align(
    edges: &mut Table<EdgeNumber, TrimmedEdge>,
    corners: &mut Table<CornerNumber, V3>,
    faces: &Table<FaceNumber, TrimmedFace>,
    charts: &Table<FaceNumber, Chart<'_>>,
    degree: &Table<CornerNumber, usize>,
) -> Option<()> {
    // a free circular rim can turn with the bore if its other face is flat
    let mut flat = Table::<EdgeNumber, bool>::filled(edges.len(), false);
    for (i, face) in faces.numbered() {
        if charts[i].flat() {
            for side in face.outlines.iter().flatten() {
                flat[side.edge] = true;
            }
        }
    }
    for (i, face) in faces.numbered() {
        let TrimmedSurface::Plain(Surface::Cylinder { .. }) = face.surface else {
            continue;
        };
        let [a, b] = face.outlines.as_slice() else {
            continue;
        };
        let ([a], [b]) = (a.as_slice(), b.as_slice()) else {
            continue;
        };
        if ![a, b]
            .iter()
            .any(|u| matches!(edges[u.edge].curve, EdgeCurve::Spline(_)))
        {
            continue;
        }
        let chart = &charts[i];
        for side in [a, b] {
            let edge = &mut edges[side.edge];
            if edge.from != edge.to || degree[edge.from] != 2 {
                continue;
            }
            match &mut edge.curve {
                EdgeCurve::Spline(s) => {
                    *s = on_meridian(s, chart)?;
                    corners[edge.from] = s.evaluate(0.);
                }
                EdgeCurve::Ellipse { center, x, y }
                    if flat[side.edge]
                        && (x.len() - y.len()).abs() < 1e-10
                        && x.cross(*y).unit().cross(chart.z).len() < 1e-10 =>
                {
                    corners[edge.from] = *center + chart.x * x.len();
                }
                _ => {}
            }
        }
    }
    Some(())
}

// the recovered intersection consists of C1 cubic spans. Split the one
// crossing the positive meridian and cycle the spans without refitting
fn on_meridian(s: &EdgeSpline, c: &Chart) -> Option<EdgeSpline> {
    if s.degree() != 3 || s.is_rational() {
        return None;
    }
    let mut times = Vec::new();
    for run in s.knot_row().chunk_by(|a, b| a == b) {
        if run[0] > 0. && run[0] < 1. && run.len() > 2 {
            return None;
        }
        times.push(run[0]);
    }
    let side = |t| (s.evaluate(t) - c.origin).dot(c.y);
    let mut cut = None;
    for pair in times.windows(2) {
        let (mut lo, mut hi) = (pair[0], pair[1]);
        let left = side(lo);
        if left * side(hi) > 0. {
            continue;
        }
        for _ in 0..48 {
            let mid = (lo + hi) * 0.5;
            if left * side(mid) > 0. {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if (s.evaluate(lo) - c.origin).dot(c.x) > 0. {
            cut = Some(lo);
            break;
        }
    }
    let cut = cut?;
    if times.iter().all(|&t| (t - cut).abs() > 1e-9) {
        times.insert(times.partition_point(|&t| t < cut), cut);
    }
    let start = times.iter().position(|t| (t - cut).abs() <= 1e-9)?;
    let spans = times.len() - 1;
    let mut poles = vec![s.evaluate(times[start])];
    let mut knots = vec![0.; 4];
    for n in 0..spans {
        let j = (n + start) % spans;
        let (a, b) = (times[j], times[j + 1]);
        let dt = (b - a) / 3.;
        poles.extend([
            s.evaluate(a) + s.tangent(a) * dt,
            s.evaluate(b) - s.tangent(b) * dt,
            s.evaluate(b),
        ]);
        knots.extend([((n + 1) as f64) / (spans as f64); 3]);
    }
    knots.push(1.);
    EdgeSpline::new(3, poles, &knots).ok()
}
