//! Surface coordinates used by both the geometry table and the edge traces

use super::{frame, knots, point};
use crate::step::flat::axes;
use feruscad_kernel::trig::{atan2, cos, sin};
use feruscad_kernel::{
    EdgeCurve, EdgeUse, Surface, SurfaceSpline, TrimmedBody, TrimmedFace, TrimmedSurface, V2, V3,
    v2, v3,
};
use std::fmt::Write;

pub(super) struct Chart<'a> {
    pub(super) surface: &'a TrimmedSurface,
    pub(super) origin: V3,
    pub(super) x: V3,
    pub(super) y: V3,
    pub(super) z: V3,
    pub(super) reversed: bool,
    rows: Vec<&'a [V3]>,
}

impl<'a> Chart<'a> {
    pub(super) fn new(face: &'a TrimmedFace, body: &TrimmedBody) -> Option<Self> {
        let mut rows = Vec::new();
        let (origin, z, reversed) = match &face.surface {
            &TrimmedSurface::Plain(Surface::Flat { through, outward }) => {
                (through, outward.vector(), false)
            }
            &TrimmedSurface::Plain(
                Surface::Cylinder { axis, hollow, .. }
                | Surface::Cone { axis, hollow, .. }
                | Surface::Torus { axis, hollow, .. },
            ) => (axis.through, axis.direction.vector(), hollow),
            &TrimmedSurface::Plain(Surface::Sphere { center, hollow, .. }) => {
                let mut z = v3(0., 0., 1.);
                if let Some(u) = face.outlines.first().and_then(|o| o.first())
                    && let EdgeCurve::Ellipse { x, y, .. } = body.edges[u.edge].curve
                {
                    let edge = &body.edges[u.edge];
                    z = if edge.from == edge.to {
                        x.cross(y).unit()
                    } else {
                        // a sphere pole at the third corner of a fillet would
                        // give its two incident arcs different longitudes
                        (body.corners[edge.to] - body.corners[edge.from]).unit()
                    };
                }
                (center, z, hollow)
            }
            TrimmedSurface::Spline { spline, outward } => {
                rows = spline.control_rows();
                (V3::default(), v3(0., 0., 1.), !*outward)
            }
            _ => return None,
        };
        // opposite axes on neighboring bands still need the same meridian
        let mut x = axes(z).0;
        if x.x < 0. || (x.x == 0. && (x.y < 0. || x.y == 0. && x.z < 0.)) {
            x = -x;
        }
        Some(Self {
            surface: &face.surface,
            origin,
            x,
            y: z.cross(x),
            z,
            reversed,
            rows,
        })
    }

    pub(super) fn flat(&self) -> bool {
        matches!(self.surface, TrimmedSurface::Plain(Surface::Flat { .. }))
    }

    pub(super) fn rims(&self, face: &TrimmedFace, body: &TrimmedBody) -> Option<Vec<EdgeUse>> {
        if self.flat() || matches!(self.surface, TrimmedSurface::Spline { .. }) {
            return None;
        }
        let rims: Vec<_> = face
            .outlines
            .iter()
            .filter_map(|o| {
                let &[u] = o.as_slice() else { return None };
                let e = &body.edges[u.edge];
                let EdgeCurve::Ellipse { x, y, .. } = e.curve else {
                    return None;
                };
                (e.from == e.to
                    && (x.len() - y.len()).abs() < 1e-9
                    && x.cross(y).unit().cross(self.z).len() < 1e-10)
                    .then_some(u)
            })
            .collect();
        let complete = rims.len() == face.outlines.len();
        let drilled = rims.len() == 2
            && matches!(
                self.surface,
                TrimmedSurface::Plain(Surface::Cylinder { .. })
            );
        (complete || drilled).then_some(rims)
    }

    pub(super) fn record(&self) -> String {
        let f = frame(self.origin, self.x, self.y);
        match *self.surface {
            TrimmedSurface::Plain(Surface::Flat { .. }) => format!("1 {f}"),
            TrimmedSurface::Plain(Surface::Cylinder { radius, .. }) => format!("2 {f} {radius:?}"),
            TrimmedSurface::Plain(Surface::Cone { degrees, .. }) => {
                format!("3 {f} 0 {:?}", degrees.to_radians())
            }
            TrimmedSurface::Plain(Surface::Sphere { radius, .. }) => format!("4 {f} {radius:?}"),
            TrimmedSurface::Plain(Surface::Torus {
                ring_radius,
                tube_radius,
                ..
            }) => format!("5 {f} {ring_radius:?} {tube_radius:?}"),
            TrimmedSurface::Spline { ref spline, .. } => {
                let (nu, u) = knots(spline.u_knots());
                let (nv, v) = knots(spline.v_knots());
                let r = u8::from(spline.is_rational());
                let mut text = format!(
                    "9 {r} {r} 0 0 {} {} {} {} {nu} {nv}",
                    spline.u_degree(),
                    spline.v_degree(),
                    self.rows.len(),
                    self.rows[0].len()
                );
                for (p, w) in self
                    .rows
                    .iter()
                    .flat_map(|row| row.iter())
                    .zip(spline.weights())
                {
                    let _ = write!(text, " {}", point(*p));
                    if r != 0 {
                        let _ = write!(text, " {w:?}");
                    }
                }
                text + &u + &v
            }
            _ => unreachable!("only supported surfaces have charts"),
        }
    }

    pub(super) fn at(&self, uv: V2) -> V3 {
        let (u, v) = (uv.x, uv.y);
        let radial = self.x * cos(u) + self.y * sin(u);
        let (r, h) = match *self.surface {
            TrimmedSurface::Plain(Surface::Cylinder { radius, .. }) => (radius, v),
            TrimmedSurface::Plain(Surface::Cone { degrees, .. }) => {
                (v * sin(degrees.to_radians()), v * cos(degrees.to_radians()))
            }
            TrimmedSurface::Plain(Surface::Sphere { radius, .. }) => {
                (radius * cos(v), radius * sin(v))
            }
            TrimmedSurface::Plain(Surface::Torus {
                ring_radius,
                tube_radius,
                ..
            }) => (ring_radius + tube_radius * cos(v), tube_radius * sin(v)),
            TrimmedSurface::Spline { ref spline, .. } => return self.spline_at(spline, uv),
            _ => unreachable!("planes have no parameter traces"),
        };
        self.origin + radial * r + self.z * h
    }

    pub(super) fn project(&self, p: V3) -> Option<V2> {
        let delta = p - self.origin;
        let (a, b, h) = (delta.dot(self.x), delta.dot(self.y), delta.dot(self.z));
        let r = (a * a + b * b).sqrt();
        let v = match *self.surface {
            TrimmedSurface::Plain(Surface::Cylinder { .. }) => h,
            TrimmedSurface::Plain(Surface::Cone { degrees, .. }) => h / cos(degrees.to_radians()),
            TrimmedSurface::Plain(Surface::Sphere { .. }) => atan2(h, r),
            TrimmedSurface::Plain(Surface::Torus { ring_radius, .. }) => atan2(h, r - ring_radius),
            TrimmedSurface::Spline { ref spline, .. } => return self.closest(spline, p),
            _ => return None,
        };
        Some(v2(atan2(b, a), v))
    }

    fn spline_at(&self, s: &SurfaceSpline, p: V2) -> V3 {
        let (i, u) = basis(s.u_knots(), s.u_degree(), p.x);
        let (j, v) = basis(s.v_knots(), s.v_degree(), p.y);
        let mut at = V3::default();
        let mut total = 0.;
        for (a, x) in u.iter().take(s.u_degree() + 1).enumerate() {
            for (b, y) in v.iter().take(s.v_degree() + 1).enumerate() {
                let w = x * y * s.weights()[(i + a) * self.rows[0].len() + j + b];
                at = at + self.rows[i + a][j + b] * w;
                total += w;
            }
        }
        at * (1. / total)
    }

    // the public kernel query returns a 3D point only. Recover both parameters
    // by solving the two tangent equations on the clamped patch
    fn closest(&self, s: &SurfaceSpline, p: V3) -> Option<V2> {
        let grid = (0..=6).flat_map(|i| (0..=6).map(move |j| v2(i as f64 / 6., j as f64 / 6.)));
        let mut uv = grid
            .map(|q| (q, self.spline_at(s, q).distance_to(p)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?
            .0;
        for _ in 0..20 {
            let at = self.spline_at(s, uv);
            let d = p - at;
            if d.len() < 1e-11 {
                break;
            }
            let tangent = |way: V2| {
                let h = if uv.dot(way) > 0.5 { -1e-6 } else { 1e-6 };
                (self.spline_at(s, uv + way * h) - at) * (1. / h)
            };
            let a = tangent(v2(1., 0.));
            let b = tangent(v2(0., 1.));
            let n = a.cross(b);
            if n.dot(n) < 1e-24 {
                return None;
            }
            let step = v2(d.cross(b).dot(n), a.cross(d).dot(n)) * (1. / n.dot(n));
            uv = v2((uv.x + step.x).clamp(0., 1.), (uv.y + step.y).clamp(0., 1.));
            if step.len() < 1e-12 {
                break;
            }
        }
        (self.spline_at(s, uv).distance_to(p) < 2e-6).then_some(uv)
    }
}

/// Nonzero B-spline basis functions in the active knot interval, degree at most 25
fn basis(knots: &[f64], degree: usize, t: f64) -> (usize, [f64; 26]) {
    let end = knots.len() - degree - 2;
    let i = knots
        .partition_point(|&k| k <= t)
        .saturating_sub(1)
        .clamp(degree, end);
    let mut values = [0.; 26];
    values[0] = 1.;
    for d in 1..=degree {
        let mut saved = 0.;
        for j in 0..d {
            let low = knots[i + j + 1 - d];
            let high = knots[i + j + 1];
            let part = values[j] / (high - low);
            values[j] = saved + (high - t) * part;
            saved = (t - low) * part;
        }
        values[d] = saved;
    }
    (i - degree, values)
}
