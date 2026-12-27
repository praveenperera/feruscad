//! Edge traces on unrolled curved faces, with the same parameter as the 3D curve

use super::{Chart, Plan, line};
use feruscad_kernel::trig::{cos, sin};
use feruscad_kernel::{
    EdgeCurve, EdgeUse, FaceNumber, Surface, TrimmedBody, TrimmedSurface, V2, V3, v2,
};
use std::f64::consts::{PI, TAU};
use std::fmt::Write;

fn near(x: f64, reference: f64) -> f64 {
    x + TAU * ((reference - x) / TAU).round()
}

/// The directed boundary in the parameter plane, before periodic identification
pub(super) struct Outline {
    pub(super) first: V2,
    pub(super) last: V2,
    pub(super) low: V2,
    pub(super) high: V2,
    pub(super) area: f64,
    pub(super) monotone: bool,
}

impl Outline {
    pub(super) fn closed(&self) -> bool {
        self.first.distance_to(self.last) < 1e-5
    }

    pub(super) fn inside(&self, bottom: f64, top: f64) -> bool {
        self.closed()
            && self.area < 0.
            && self.low.x > 0.
            && self.high.x < TAU
            && self.low.y > bottom
            && self.high.y < top
    }
}

impl Plan {
    pub(super) fn trace(
        &mut self,
        face: FaceNumber,
        c: &Chart,
        wire: &[EdgeUse],
        body: &TrimmedBody,
    ) -> Option<Outline> {
        let mut area = 0.;
        let mut low = v2(f64::INFINITY, f64::INFINITY);
        let mut high = v2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut increasing = true;
        let mut decreasing = true;
        let mut previous = None;
        let mut first = None;
        for u in wire {
            let edge = &mut self.edges[u.edge];
            let [lo, hi] = edge.range;
            let [a, b] = edge.ends.map(|id| self.corners[id]);
            let curve = &body.edges[u.edge].curve;
            let at = |t: f64| match curve {
                EdgeCurve::Line => a + (b - a) * ((t - lo) / (hi - lo)),
                &EdgeCurve::Ellipse { center, x, y } => {
                    let (x, y) = if y.len() > x.len() { (y, -x) } else { (x, y) };
                    center + x * cos(t) + y * sin(t)
                }
                EdgeCurve::Spline(s) => s.evaluate(t),
                _ => unreachable!("unsupported edge curves have no record"),
            };
            let mut trace = Trace {
                chart: c,
                at: &at,
                poles: Vec::new(),
                breaks: vec![lo],
                gap: 0.,
            };
            let mut start = c.project(at(lo))?;
            let mut end = start;
            // unwrap from samples closer than half a turn, even for a full circle
            for i in 1..=12 {
                end = trace.project(lo + (hi - lo) * (i as f64 / 12.), end)?;
            }
            // choose the first copy in the same period as the band seams
            let anchor = if previous.is_some() {
                if u.forward { start } else { end }
            } else {
                (start + end) * 0.5
            };
            let shift = trace.unwrap(anchor, previous.unwrap_or(v2(PI, PI))) - anchor;
            start = start + shift;
            end = end + shift;
            first.get_or_insert(if u.forward { start } else { end });
            previous = Some(if u.forward { end } else { start });
            let delta = (end - start) * (1. / (hi - lo));
            let straight = !matches!(curve, EdgeCurve::Spline(_))
                && (0..=12).all(|i| {
                    let t = (hi - lo) * (i as f64 / 12.);
                    let gap = c.at(start + delta * t).distance_to(at(lo + t));
                    trace.gap = trace.gap.max(gap);
                    gap < 5e-8
                });
            let text = if straight && (delta.len() - 1.).abs() < 1e-11 {
                line(start - delta * lo, delta)
            } else if straight {
                format!(
                    "7 0 0 1 2 2 {:?} {:?} {:?} {:?} {lo:?} 2 {hi:?} 2",
                    start.x, start.y, end.x, end.y
                )
            } else {
                trace.gap = 0.;
                trace.poles.push(start);
                let mut left = lo;
                let mut p = start;
                if let EdgeCurve::Spline(s) = curve {
                    for &t in s.knot_row() {
                        if t > left && t < hi {
                            let q = trace.project(t, p)?;
                            trace.fit(left, t, p, q, 0)?;
                            left = t;
                            p = q;
                        }
                    }
                }
                trace.fit(left, hi, p, end, 0)?;
                trace.record()
            };
            let line = [start, end];
            let controls = if straight { &line[..] } else { &trace.poles };
            for &p in controls {
                low = v2(low.x.min(p.x), low.y.min(p.y));
                high = v2(high.x.max(p.x), high.y.max(p.y));
            }
            for step in controls.windows(2) {
                let du = if u.forward {
                    step[1].x - step[0].x
                } else {
                    step[0].x - step[1].x
                };
                increasing &= du >= 0.;
                decreasing &= du <= 0.;
            }
            // integrate u dv - v du on each line or cubic Bezier span
            let signed = if straight {
                start.cross(end)
            } else {
                controls
                    .windows(4)
                    .step_by(3)
                    .map(|span| {
                        let (a, b, c, d) = (span[0], span[1], span[2], span[3]);
                        (6. * (a.cross(b) + c.cross(d))
                            + 3. * (a.cross(c) + b.cross(c) + b.cross(d))
                            + a.cross(d))
                            / 10.
                    })
                    .sum()
            };
            area += if u.forward { signed } else { -signed };
            self.gap = self.gap.max(trace.gap);
            if let Some((_, p, q)) = edge.traces.iter_mut().find(|(i, ..)| *i == face) {
                if u.forward {
                    *q = Some(std::mem::replace(p, text));
                } else {
                    *q = Some(text);
                }
            } else {
                edge.traces.push((face, text, None));
            }
        }
        Some(Outline {
            first: first?,
            last: previous?,
            area,
            low,
            high,
            monotone: increasing || decreasing,
        })
    }
}

struct Trace<'a> {
    chart: &'a Chart<'a>,
    at: &'a dyn Fn(f64) -> V3,
    poles: Vec<V2>,
    breaks: Vec<f64>,
    gap: f64,
}

impl Trace<'_> {
    fn unwrap(&self, p: V2, last: V2) -> V2 {
        match self.chart.surface {
            TrimmedSurface::Spline { .. } => p,
            TrimmedSurface::Plain(Surface::Torus { .. }) => {
                v2(near(p.x, last.x), near(p.y, last.y))
            }
            _ => v2(near(p.x, last.x), p.y),
        }
    }
    fn project(&self, t: f64, last: V2) -> Option<V2> {
        Some(self.unwrap(self.chart.project((self.at)(t))?, last))
    }

    // interpolate at both third points and test the lifted curve between them
    fn fit(&mut self, l: f64, h: f64, a: V2, b: V2, depth: usize) -> Option<()> {
        let dt = (h - l) / 3.;
        let p = self.project(l + dt, a + (b - a) * (1. / 3.))? * 27. - a * 8. - b;
        let q = self.project(h - dt, b + (a - b) * (1. / 3.))? * 27. - b * 8. - a;
        let x = (p * 2. - q) * (1. / 18.);
        let y = (q * 2. - p) * (1. / 18.);
        let mut gap = 0f64;
        for i in 0..=12 {
            let t = i as f64 / 12.;
            let s = 1. - t;
            let uv =
                a * (s * s * s) + x * (3. * s * s * t) + y * (3. * s * t * t) + b * (t * t * t);
            let error = self.chart.at(uv).distance_to((self.at)(l + t * (h - l)));
            if !error.is_finite() {
                return None;
            }
            gap = gap.max(error);
        }
        if gap > 8e-8 {
            if depth >= 12 || self.poles.len() > 8192 {
                return None;
            }
            let m = (l + h) * 0.5;
            let v = self.project(m, (a + b) * 0.5)?;
            self.fit(l, m, a, v, depth + 1)?;
            self.fit(m, h, v, b, depth + 1)?;
        } else {
            self.gap = self.gap.max(gap);
            self.poles.extend([x, y, b]);
            self.breaks.push(h);
        }
        Some(())
    }
    fn record(&self) -> String {
        let mut out = format!("7 0 0 3 {} {}", self.poles.len(), self.breaks.len());
        for p in &self.poles {
            let _ = write!(out, " {:?} {:?}", p.x, p.y);
        }
        for (i, t) in self.breaks.iter().enumerate() {
            let n = if i == 0 || i + 1 == self.breaks.len() {
                4
            } else {
                3
            };
            let _ = write!(out, " {t:?} {n}");
        }
        out
    }
}
