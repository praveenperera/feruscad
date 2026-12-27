//! Coordinate frames, model space curves and basis surfaces.
use super::*;
use feruscad_kernel::{
    REACH,
    trig::{atan2, cos, sin, sin_cos_degrees},
};

/// Columns of the local-to-world transformation and its origin in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IgesPlacement {
    /// Linear part, in X, Y, Z order.
    pub axes: [V3; 3],
    /// Position of the local origin.
    pub origin: V3,
}
impl IgesPlacement {
    pub(super) fn scaled(s: f64, origin: V3) -> Self {
        Self {
            axes: [v3(s, 0., 0.), v3(0., s, 0.), v3(0., 0., s)],
            origin,
        }
    }
    fn vector(self, p: V3) -> V3 {
        self.axes[0] * p.x + self.axes[1] * p.y + self.axes[2] * p.z
    }
    pub(super) fn point(self, p: V3) -> Result<V3> {
        checked(self.origin + self.vector(p))
    }
    pub(super) fn then(self, local: Self) -> Self {
        Self {
            axes: local.axes.map(|v| self.vector(v)),
            origin: self.origin + self.vector(local.origin),
        }
    }
}
fn checked(p: V3) -> Result<V3> {
    if p.is_in_reach() { Ok(p) } else { Err(Syntax) }
}
fn direction(p: V3) -> Result<Direction> {
    Direction::new(p).map_err(|_| Syntax)
}
fn size(r: f64) -> Result<f64> {
    if r > 0. && r <= REACH {
        Ok(r)
    } else {
        Err(Syntax)
    }
}

impl Entry {
    pub(super) fn row(&self, i: usize, n: usize) -> Result<Vec<f64>> {
        (i..i + n).map(|j| self.real(j)).collect()
    }
    fn dimensions(&self, i: usize, j: usize) -> Result<(usize, usize)> {
        let n = self.count(i)? + 1;
        let d = self.count(j)?;
        if !(1..=25).contains(&d) || n > 16384 {
            return Err(Limit);
        }
        if n <= d {
            return Err(Syntax);
        }
        Ok((n, d))
    }
}

impl File {
    pub(super) fn place(&self, e: &Entry, parent: IgesPlacement) -> Result<IgesPlacement> {
        let mut id = e.matrix;
        if id == 0 {
            return Ok(parent);
        }
        let mut path = Vec::new();
        let mut m = IgesPlacement::scaled(1., ORIGIN);
        while id != 0 {
            if path.contains(&id) {
                return Err(IgesReadError::Cycle);
            }
            if path.len() >= 32 {
                return Err(Limit);
            }
            path.push(id);
            let t = self.expect(id, 124)?;
            let column = |i| -> Result<V3> { Ok(v3(t.real(i)?, t.real(i + 4)?, t.real(i + 8)?)) };
            m = IgesPlacement {
                axes: [column(1)?, column(2)?, column(3)?],
                origin: column(4)?,
            }
            .then(m);
            id = t.matrix;
        }
        let [x, y, z] = m.axes;
        let r = x.len();
        if !(1e-12..=1e12).contains(&r)
            || (y.len() / r - 1.).abs() > 1e-8
            || (z.len() / r - 1.).abs() > 1e-8
            || (x.cross(y) * (1. / r)).distance_to(z) > 1e-8 * r
            || x.dot(y).abs() > 1e-8 * r * r
        {
            return Err(Rejected(e.id, IgesIssue::Transform));
        }
        Ok(parent.then(m))
    }
    pub(super) fn curve(&self, id: usize, parent: IgesPlacement) -> Result<(EdgeCurve, [V3; 2])> {
        let e = self.get(id)?;
        let m = self.place(e, parent)?;
        let bad = || Rejected(id, IgesIssue::Curve);
        match e.kind {
            110 => Ok((EdgeCurve::Line, [m.point(e.xyz(1)?)?, m.point(e.xyz(4)?)?])),
            100 | 104 => {
                let i = if e.kind == 100 { 1 } else { 7 };
                let z = e.real(i)?;
                let xy = |j| m.point(v3(e.real(j)?, e.real(j + 1)?, z));
                let k = if i == 1 { 4 } else { 8 };
                let ends = [xy(k)?, xy(k + 2)?];
                let [x, y, _] = m.axes;
                let curve = if i == 1 {
                    let center = xy(2)?;
                    let r = size(ends[0].distance_to(center))?;
                    if (ends[1].distance_to(center) - r).abs() > 1e-5 {
                        return Err(bad());
                    }
                    EdgeCurve::Ellipse {
                        center,
                        x: x.unit() * r,
                        y: y.unit() * r,
                    }
                } else {
                    // Diagonalize the quadratic part, then complete the squares.
                    let [a, b, c, d, f, g]: [f64; 6] =
                        e.row(1, 6)?.try_into().map_err(|_| Syntax)?;
                    let t = if b == 0. { 0. } else { atan2(b, a - c) * 0.5 };
                    let (s, h) = (sin(t), cos(t));
                    let (u, v) = (x * h + y * s, y * h - x * s);
                    let (p, q) = (
                        a * h * h + b * s * h + c * s * s,
                        a * s * s - b * s * h + c * h * h,
                    );
                    let (l, n) = (d * h + f * s, f * h - d * s);
                    let o = m.point(v3(0., 0., z))?;
                    if e.form == 3 {
                        let (u, v, p, q, l, n) = if p.abs() > q.abs() {
                            (v, -u, q, p, n, -l)
                        } else {
                            (u, v, p, q, l, n)
                        };
                        if p.abs() > q.abs() * 1e-10 {
                            return Err(bad());
                        }
                        let j = -n / (2. * q);
                        let tip = checked(o + u * ((q * j * j - g) / l) + v * j)?;
                        EdgeCurve::Parabola {
                            tip,
                            x: checked(u * (-q / l))?,
                            y: if (ends[1] - ends[0]).dot(v) < 0. {
                                -v
                            } else {
                                v
                            },
                        }
                    } else {
                        let (i, j) = (-l / (2. * p), -n / (2. * q));
                        let center = checked(o + u * i + v * j)?;
                        let w = p * i * i + q * j * j - g;
                        let (rx, ry) = (w / p, w / q);
                        let x = checked(u * rx.abs().sqrt())?;
                        let y = checked(v * ry.abs().sqrt())?;
                        match e.form {
                            1 if rx > 0. && ry > 0. => EdgeCurve::Ellipse { center, x, y },
                            2 if rx * ry < 0. => {
                                let (x, y) = if rx > 0. { (x, y) } else { (y, -x) };
                                EdgeCurve::Hyperbola {
                                    center,
                                    x: if (ends[0] - center).dot(x) < 0. {
                                        -x
                                    } else {
                                        x
                                    },
                                    y: if (ends[1] - ends[0]).dot(y) < 0. {
                                        -y
                                    } else {
                                        y
                                    },
                                }
                            }
                            _ => return Err(bad()),
                        }
                    }
                };
                Ok((curve, ends))
            }
            126 => {
                let (n, d) = e.dimensions(1, 2)?;
                self.spend(n * (d + 1))?;
                let knots = e.row(7, n + d + 1)?;
                let k = 8 + n + d;
                let weights = e.row(k, n)?;
                let points = (0..n)
                    .map(|i| m.point(e.xyz(k + n + 3 * i)?))
                    .collect::<Result<_>>()?;
                let s = EdgeSpline::weighted(d, points, &knots, &weights).map_err(|_| bad())?;
                let eval = |i| {
                    let t = (e.real(i)? - knots[d]) / (knots[n] - knots[d]);
                    if !(-1e-8..=1.00000001).contains(&t) {
                        return Err(bad());
                    }
                    checked(s.evaluate(t.clamp(0., 1.)))
                };
                let ends = [eval(k + 4 * n)?, eval(k + 4 * n + 1)?];
                Ok((EdgeCurve::Spline(s), ends))
            }
            _ => Err(bad()),
        }
    }
    pub(super) fn spline(&self, e: &Entry, m: IgesPlacement) -> Result<SurfaceSpline> {
        let (u, a) = e.dimensions(1, 3)?;
        let (v, b) = e.dimensions(2, 4)?;
        let n = u * v;
        if n > 16384 {
            return Err(Limit);
        }
        self.spend(n * (a + 1) * (b + 1))?;
        let ku = e.row(10, u + a + 1)?;
        let kv = e.row(11 + u + a, v + b + 1)?;
        let k = 12 + u + a + v + b;
        // Explicit trims may cover only part of this domain. A natural
        // boundary requires the entire clamped domain (checked by the caller).
        e.row(k + 4 * n, 4)?;
        let mut weights = Vec::with_capacity(n);
        let mut rows = Vec::with_capacity(u);
        for i in 0..u {
            let mut row = Vec::with_capacity(v);
            for j in 0..v {
                let index = i + j * u;
                weights.push(e.real(k + index)?);
                row.push(m.point(e.xyz(k + n + 3 * index)?)?);
            }
            rows.push(row);
        }
        SurfaceSpline::weighted([a, b], &rows, &ku, &kv, &weights)
            .map_err(|_| Rejected(e.id, IgesIssue::Surface))
    }
    pub(super) fn surface(
        &self,
        id: usize,
        parent: IgesPlacement,
        outward: bool,
        reach: &[V3],
    ) -> Result<TrimmedSurface> {
        let e = self.get(id)?;
        let m = self.place(e, parent)?;
        let bad = || Rejected(id, IgesIssue::Surface);
        let hollow = !outward;
        let r = |i| size(e.real(i)? * m.axes[0].len());
        if e.kind == 128 {
            return Ok(self.spline(e, m)?.simplest(outward));
        }
        if matches!(e.kind, 118 | 120 | 122) {
            let (profile, [a, b]) = self.curve(e.n(if e.kind == 120 { 2 } else { 1 })?, m)?;
            let spline = match e.kind {
                118 => {
                    let (other, [c, d]) = self.curve(e.n(2)?, m)?;
                    let as_spline = |curve, from, to| match curve {
                        EdgeCurve::Line => {
                            EdgeSpline::new(1, vec![from, to], &[0., 0., 1., 1.]).map_err(|_| bad())
                        }
                        EdgeCurve::Spline(s) => Ok(s),
                        _ => Err(bad()),
                    };
                    let first = as_spline(profile, a, b)?;
                    let mut last = as_spline(other, c, d)?;
                    if e.flag(3)? {
                        last = last.reversed()
                    }
                    if first.knot_row() != last.knot_row() || first.degree() != last.degree() {
                        return Err(bad());
                    }
                    let rows = first
                        .controls()
                        .iter()
                        .zip(last.controls())
                        .map(|(&a, &b)| vec![a, b])
                        .collect::<Vec<_>>();
                    let weights = first
                        .weights()
                        .iter()
                        .zip(last.weights())
                        .flat_map(|(&a, &b)| [a, b])
                        .collect::<Vec<_>>();
                    SurfaceSpline::weighted(
                        [first.degree(), 1],
                        &rows,
                        first.knot_row(),
                        &[0., 0., 1., 1.],
                        &weights,
                    )
                    .map_err(|_| bad())?
                }
                122 => {
                    let way = direction(m.point(e.xyz(2)?)? - a)?;
                    if matches!(profile, EdgeCurve::Line) {
                        let z = direction((b - a).cross(way.vector()))?;
                        return Ok(TrimmedSurface::Plain(Surface::Flat {
                            through: a,
                            outward: if outward { z } else { z.reversed() },
                        }));
                    }
                    SurfaceSpline::pulled(&profile, way, reach).map_err(|_| bad())?
                }
                _ => {
                    let (line, [p, q]) = self.curve(e.n(1)?, m)?;
                    if !matches!(line, EdgeCurve::Line) {
                        return Err(bad());
                    }
                    let axis = Axis {
                        through: p,
                        direction: direction(q - p)?,
                    };
                    let profile = if matches!(profile, EdgeCurve::Line) {
                        EdgeCurve::Spline(
                            EdgeSpline::new(1, vec![a, b], &[0., 0., 1., 1.]).map_err(|_| bad())?,
                        )
                    } else {
                        profile
                    };
                    SurfaceSpline::turned(&profile, axis, reach, Some([a, b]))
                        .map_err(|_| bad())?
                        .spline
                }
            };
            return Ok(spline.simplest(outward));
        }
        if !matches!(e.kind, 190 | 192 | 194 | 196 | 198) {
            return Err(bad());
        }
        let point = self.expect(e.n(1)?, 116)?;
        let through = self.place(point, m)?.point(point.xyz(1)?)?;
        if e.kind == 196 {
            return Ok(TrimmedSurface::Plain(Surface::Sphere {
                center: through,
                radius: r(2)?,
                hollow,
            }));
        }
        let dir = self.expect(e.n(2)?, 123)?;
        let z = direction(self.place(dir, m)?.vector(dir.xyz(1)?))?;
        let axis = Axis {
            through,
            direction: z,
        };
        Ok(TrimmedSurface::Plain(match e.kind {
            190 => Surface::Flat {
                through,
                outward: if outward { z } else { z.reversed() },
            },
            192 => Surface::Cylinder {
                axis,
                radius: r(3)?,
                hollow,
            },
            194 => {
                let degrees = e.real(4)?;
                if !(1e-9..90.).contains(&degrees) {
                    return Err(bad());
                }
                let (sin, cos) = sin_cos_degrees(degrees);
                let radius = e.real(3)? * m.axes[0].len();
                if radius < 0. {
                    return Err(bad());
                }
                Surface::Cone {
                    axis: Axis {
                        through: checked(through - z.vector() * (radius * cos / sin))?,
                        ..axis
                    },
                    degrees,
                    hollow,
                }
            }
            _ => {
                let (ring_radius, tube_radius) = (r(3)?, r(4)?);
                if ring_radius <= tube_radius {
                    return Err(bad());
                }
                Surface::Torus {
                    axis,
                    ring_radius,
                    tube_radius,
                    hollow,
                }
            }
        }))
    }
}
