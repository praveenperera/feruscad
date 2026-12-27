//! Shared three-dimensional curves and one parameter trace per incident curved face

mod chart;
mod openings;
mod trace;

use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt::Write;

use super::{Shapes, Used, tolerance};
use crate::fcstd::Recovered;
use chart::Chart;
use feruscad_kernel::trig::atan2;
use feruscad_kernel::{
    CornerNumber, EdgeCurve, EdgeNumber, EdgeUse, FaceNumber, Id, Surface, Table, TrimmedBody,
    TrimmedEdge, TrimmedSurface, V2, V3, v2,
};

fn point(p: V3) -> String {
    format!("{:?} {:?} {:?}", p.x, p.y, p.z)
}
fn frame(origin: V3, x: V3, y: V3) -> String {
    format!(
        "{} {} {} {}",
        point(origin),
        point(x.cross(y).unit()),
        point(x.unit()),
        point(y.unit())
    )
}

fn knots(row: &[f64]) -> (usize, String) {
    let mut text = String::new();
    let mut count = 0;
    for run in row.chunk_by(|a, b| a == b) {
        let _ = write!(text, " {:?} {}", run[0], run.len());
        count += 1;
    }
    (count, text)
}

struct Edge {
    ends: [CornerNumber; 2],
    curve: Option<String>,
    range: [f64; 2],
    traces: Vec<(FaceNumber, String, Option<String>)>,
}

impl Edge {
    fn of(e: &TrimmedEdge, body: &TrimmedBody) -> Option<Self> {
        let ends = [e.from, e.to];
        let [a, b] = ends.map(|c| body.corners[c]);
        let (curve, range) = match &e.curve {
            EdgeCurve::Line => (
                format!("1 {} {}", point(a), point((b - a).unit())),
                [0., a.distance_to(b)],
            ),
            &EdgeCurve::Ellipse { center, x, y } => {
                let (x, y) = if y.len() > x.len() { (y, -x) } else { (x, y) };
                let angle = |p: V3| {
                    atan2(
                        (p - center).dot(y) / y.dot(y),
                        (p - center).dot(x) / x.dot(x),
                    )
                };
                // OCCT normalizes negative conic parameters when cutting.
                // write the space curve and its traces in that same period
                let start = angle(a);
                let start = if start > -1e-12 {
                    start.max(0.)
                } else {
                    start + TAU
                };
                let span = if e.from == e.to {
                    TAU
                } else {
                    (angle(b) - start).rem_euclid(TAU)
                };
                let axes = frame(center, x, y);
                let curve = if (x.len() - y.len()).abs() < 1e-10 {
                    format!("2 {axes} {:?}", x.len())
                } else {
                    format!("3 {axes} {:?} {:?}", x.len(), y.len())
                };
                (curve, [start, start + span])
            }
            EdgeCurve::Spline(s) => {
                let (n, k) = knots(s.knot_row());
                let mut text = format!(
                    "7 {} 0 {} {} {n}",
                    u8::from(s.is_rational()),
                    s.degree(),
                    s.controls().len()
                );
                for (&p, &w) in s.controls().iter().zip(s.weights()) {
                    let _ = write!(text, " {}", point(p));
                    if s.is_rational() {
                        let _ = write!(text, " {w:?}");
                    }
                }
                text.push_str(&k);
                let (lo, hi) = s.domain();
                let low = if s.evaluate(lo).distance_to(a) < 1e-7 {
                    lo
                } else {
                    s.closest(a).0
                };
                let high = if s.evaluate(hi).distance_to(b) < 1e-7 {
                    hi
                } else {
                    s.closest(b).0
                };
                (text, [low, high])
            }
            _ => return None,
        };
        (range[1] > range[0]).then_some(Self {
            ends,
            curve: Some(curve),
            range,
            traces: Vec::new(),
        })
    }

    fn write(self, shapes: &mut Shapes, corners: &Table<CornerNumber, Used>, base: usize) -> Used {
        let [lo, hi] = self.range;
        let mut head = format!(
            "Ed\n {:?} 1 1 {}\n",
            tolerance(shapes.gap),
            u8::from(self.curve.is_none())
        );
        if let Some(curve) = self.curve {
            shapes.curve_count += 1;
            let _ = writeln!(shapes.curves, "{curve}");
            let _ = writeln!(head, "1 {} 0 {lo:?} {hi:?}", shapes.curve_count);
        }
        for (face, p, q) in self.traces {
            let surface = base + face.row() + 1;
            shapes.pcurves.push(p);
            let id = shapes.pcurves.len();
            if let Some(q) = q {
                shapes.pcurves.push(q);
                let _ = writeln!(head, "3 {id} {}CN {surface} 0 {lo:?} {hi:?}", id + 1);
            } else {
                let _ = writeln!(head, "2 {id} {surface} 0 {lo:?} {hi:?}");
            }
        }
        head.push_str("0\n\n0101000\n");
        let [a, b] = self.ends.map(|c| corners[c]);
        shapes.add(head, vec![a, b.reversed()])
    }
}

struct Face {
    record: String,
    reversed: bool,
    wires: Vec<Vec<EdgeUse>>,
}

pub(super) struct Plan {
    corners: Table<CornerNumber, V3>,
    edges: Table<EdgeNumber, Edge>,
    faces: Table<FaceNumber, Face>,
    shells: Vec<Vec<FaceNumber>>,
    gap: f64,
    pub(super) curved: usize,
}

impl Plan {
    pub(super) fn of(mut recovered: Recovered) -> Option<Self> {
        let body = &mut recovered.body;
        // a complete circle has no preferred start. Put its sole vertex on the
        // common meridian before any adjacent face takes a reference to it
        let mut degree: Table<CornerNumber, usize> = Table::filled(body.corners.len(), 0);
        for e in &body.edges {
            degree[e.from] += 1;
            degree[e.to] += 1;
        }
        let mut charts: Table<FaceNumber, _> = body
            .faces
            .iter()
            .map(|face| Chart::new(face, body))
            .collect::<Option<_>>()?;
        for (i, face) in body.faces.numbered() {
            if let Some(rims) = charts[i].rims(face, body) {
                // a shared sphere seam already fixes the meridian on the bore
                for u in &rims {
                    let e = &body.edges[u.edge];
                    if degree[e.from] > 2
                        && let EdgeCurve::Ellipse { center, .. } = e.curve
                    {
                        let chart = &mut charts[i];
                        chart.x = (body.corners[e.from] - center).unit();
                        chart.y = chart.z.cross(chart.x).unit();
                        break;
                    }
                }
                for u in rims {
                    let e = &body.edges[u.edge];
                    if let EdgeCurve::Ellipse { center, x, .. } = e.curve
                        && degree[e.from] == 2
                    {
                        body.corners[e.from] = center + charts[i].x * x.len();
                    }
                }
            }
        }
        openings::align(
            &mut body.edges,
            &mut body.corners,
            &body.faces,
            &charts,
            &degree,
        )?;
        let mut plan = Self {
            edges: body
                .edges
                .iter()
                .map(|e| Edge::of(e, body))
                .collect::<Option<_>>()?,
            corners: std::mem::take(&mut body.corners),
            faces: Table::new(),
            shells: recovered.shells,
            gap: recovered.off,
            curved: charts.iter().filter(|chart| !chart.flat()).count(),
        };
        for (i, face) in body.faces.numbered() {
            let chart = &charts[i];
            let mut wires = face.outlines.clone();
            if chart.reversed {
                for wire in &mut wires {
                    wire.reverse();
                    for u in wire {
                        *u = u.turned();
                    }
                }
            }
            if let Some(rims) = chart.rims(face, body) {
                wires.retain(|wire| !matches!(wire.as_slice(), [u] if rims.iter().any(|rim| rim.edge == u.edge)));
                let (outer, low, high) = plan.band(i, chart, rims, body)?;
                for wire in &wires {
                    if !plan.trace(i, chart, wire, body)?.inside(low, high) {
                        return None;
                    }
                }
                wires.insert(0, outer);
            } else if !chart.flat() {
                plan.outlines(i, chart, &mut wires, body)?;
            }
            plan.faces.push(Face {
                record: chart.record(),
                reversed: chart.reversed,
                wires,
            });
        }
        Some(plan)
    }

    /// The rectangular domain of a surface of revolution, with each seam
    /// represented by one edge carrying both parameter lines
    fn band(
        &mut self,
        i: FaceNumber,
        c: &Chart,
        rims: Vec<EdgeUse>,
        body: &TrimmedBody,
    ) -> Option<(Vec<EdgeUse>, f64, f64)> {
        let mut limits = [None, None];
        let mut sides = [None, None];
        for u in rims {
            let edge = &body.edges[u.edge];
            let EdgeCurve::Ellipse { center, x, y } = edge.curve else {
                return None;
            };
            let along = x.cross(y).dot(c.z) > 0.;
            let bottom = along == (u.forward != c.reversed);
            let corner = edge.from;
            let p = self.corners[corner];
            if (center + c.x * x.len()).distance_to(p) > 1e-7 {
                return None;
            }
            let v = c.project(p)?.y;
            let id = usize::from(!bottom);
            if limits[id].replace((corner, v)).is_some() {
                return None;
            }
            sides[id] = Some(EdgeUse {
                edge: u.edge,
                forward: u.forward != c.reversed,
            });
            let e = &mut self.edges[u.edge];
            let [lo, hi] = e.range;
            let start = if along { v2(-lo, v) } else { v2(hi, v) };
            e.traces.push((
                i,
                line(start, if along { v2(1., 0.) } else { v2(-1., 0.) }),
                None,
            ));
        }
        let (low, high) = match c.surface {
            TrimmedSurface::Plain(Surface::Sphere { .. }) => (-FRAC_PI_2, FRAC_PI_2),
            TrimmedSurface::Plain(Surface::Torus { .. }) if limits == [None, None] => {
                let corner = self.corners.push(c.at(v2(0., 0.)));
                let edge = self.edges.push(Edge {
                    ends: [corner; 2],
                    curve: Some(format!(
                        "2 {} {:?}",
                        frame(c.origin, c.x, c.y),
                        self.corners[corner].distance_to(c.origin)
                    )),
                    range: [0., TAU],
                    traces: vec![(
                        i,
                        line(v2(0., 0.), v2(1., 0.)),
                        Some(line(v2(0., TAU), v2(1., 0.))),
                    )],
                });
                sides = [
                    Some(EdgeUse {
                        edge,
                        forward: true,
                    }),
                    Some(EdgeUse {
                        edge,
                        forward: false,
                    }),
                ];
                limits = [Some((corner, 0.)), Some((corner, TAU))];
                (0., TAU)
            }
            _ => (0., 0.),
        };
        for (j, v) in [low, high].into_iter().enumerate() {
            if sides[j].is_none() {
                let p = c.at(v2(0., v));
                if p.distance_to(c.at(v2(3., v))) > 1e-7 {
                    return None;
                }
                let corner = self.corners.push(p);
                let edge = self.edges.push(Edge {
                    ends: [corner; 2],
                    curve: None,
                    range: [0., TAU],
                    traces: vec![(i, line(v2(0., v), v2(1., 0.)), None)],
                });
                sides[j] = Some(EdgeUse {
                    edge,
                    forward: j == 0,
                });
                limits[j] = Some((corner, v));
            }
        }
        let (a, lo) = limits[0]?;
        let (b, mut hi) = limits[1]?;
        if hi <= lo && matches!(c.surface, TrimmedSurface::Plain(Surface::Torus { .. })) {
            hi += TAU;
            let edge = &mut self.edges[sides[1]?.edge];
            let (_, p, _) = edge.traces.last_mut()?;
            let forward = !sides[1]?.forward;
            *p = line(
                v2(
                    if forward {
                        -edge.range[0]
                    } else {
                        edge.range[1]
                    },
                    hi,
                ),
                v2(if forward { 1. } else { -1. }, 0.),
            );
        }
        if hi <= lo {
            return None;
        }
        let (curve, start) = match *c.surface {
            TrimmedSurface::Plain(Surface::Sphere { radius, .. }) => {
                (format!("2 {} {radius:?}", frame(c.origin, c.x, c.z)), lo)
            }
            TrimmedSurface::Plain(Surface::Torus {
                ring_radius,
                tube_radius,
                ..
            }) => (
                format!(
                    "2 {} {tube_radius:?}",
                    frame(c.origin + c.x * ring_radius, c.x, c.z)
                ),
                lo,
            ),
            _ => (
                format!(
                    "1 {} {}",
                    point(self.corners[a]),
                    point((self.corners[b] - self.corners[a]).unit())
                ),
                0.,
            ),
        };
        let side = |u| line(v2(u, lo - start), v2(0., 1.));
        let seam = self.edges.push(Edge {
            ends: [a, b],
            curve: Some(curve),
            range: [start, start + (hi - lo)],
            traces: vec![(i, side(TAU), Some(side(0.)))],
        });
        let up = EdgeUse {
            edge: seam,
            forward: true,
        };
        Some((vec![sides[0]?, up, sides[1]?, up.turned()], lo, hi))
    }

    pub(super) fn write(self, s: &mut Shapes) -> Used {
        s.gap = self.gap;
        let base = s.surface_count;
        let corners = self.corners.map(|&p| s.corner(p));
        let edges: Table<EdgeNumber, _> = self
            .edges
            .into_vec()
            .into_iter()
            .map(|e| e.write(s, &corners, base))
            .collect();
        let faces = self.faces.map(|face| {
            let _ = writeln!(s.surfaces, "{}", face.record);
            s.surface_count += 1;
            let wires = face
                .wires
                .iter()
                .map(|wire| {
                    let sides = wire
                        .iter()
                        .map(|u| {
                            if u.forward {
                                edges[u.edge]
                            } else {
                                edges[u.edge].reversed()
                            }
                        })
                        .collect();
                    s.add("Wi\n\n0101100\n".into(), sides)
                })
                .collect();
            let made = s.add(
                format!(
                    "Fa\n0 {:?} {} 0\n\n0111000\n",
                    tolerance(self.gap),
                    s.surface_count
                ),
                wires,
            );
            if face.reversed { made.reversed() } else { made }
        });
        let shells = self
            .shells
            .iter()
            .map(|shell| {
                s.add(
                    "Sh\n\n0101100\n".into(),
                    shell.iter().map(|&i| faces[i]).collect(),
                )
            })
            .collect();
        s.add("So\n\n1100000\n".into(), shells)
    }
}

fn line(p: V2, d: V2) -> String {
    format!("1 {:?} {:?} {:?} {:?}", p.x, p.y, d.x, d.y)
}
