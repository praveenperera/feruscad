//! Model-space curves and the natural parameter frames of surfaces

use feruscad_kernel::{
    Direction, EdgeCurve, EdgeSpline, Surface, SurfaceSpline, TrimmedSurface, V3,
    trig::sin_cos_degrees,
};

use super::{
    Frame, IgesWriteError,
    records::{De, Entity, File},
};
use crate::step::flat::axes;

pub(super) fn is_circle(x: V3, y: V3) -> bool {
    let (a, b) = (x.len(), y.len());
    (a - b).abs() <= a.max(b) * 1e-11
}

impl File {
    pub(super) fn matrix(&mut self, origin: V3, x: V3, y: V3, z: V3) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(124, 0);
        e.reals([
            x.x, y.x, z.x, origin.x, x.y, y.y, z.y, origin.y, x.z, y.z, z.z, origin.z,
        ]);
        self.put(e)
    }

    pub(super) fn line(&mut self, a: V3, b: V3) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(110, 0);
        e.xyz(a);
        e.xyz(b);
        self.put(e)
    }

    pub(super) fn curve(&mut self, curve: &EdgeCurve, a: V3, b: V3) -> Result<De, IgesWriteError> {
        let (center, x, y, form) = match *curve {
            EdgeCurve::Line => return self.line(a, b),
            EdgeCurve::Spline(ref spline) => return self.spline_curve(spline, a, b),
            EdgeCurve::Ellipse { center, x, y } if y.len() > x.len() => (center, y, -x, 1),
            EdgeCurve::Ellipse { center, x, y } => (center, x, y, 1),
            EdgeCurve::Hyperbola { center, x, y } => {
                // in homogeneous coordinates the branch is (1+t², 2t, 1-t²)
                // and its middle Bezier control uses the product of the two parameters
                let parameter = |p: V3| {
                    let d = p - center;
                    (d.dot(y) / y.dot(y)) / (1.0 + d.dot(x) / x.dot(x))
                };
                let (u, v) = (parameter(a), parameter(b));
                let weights = [1.0 - u * u, 1.0 - u * v, 1.0 - v * v];
                let middle = center + (x * (1.0 + u * v) + y * (u + v)) * (1.0 / weights[1]);
                let spline = EdgeSpline::weighted(
                    2,
                    vec![a, middle, b],
                    &[0., 0., 0., 1., 1., 1.],
                    &weights,
                )
                .map_err(|_| IgesWriteError::Boundary)?;
                return self.spline_curve(&spline, a, b);
            }
            EdgeCurve::Parabola { tip, x, y } => (tip, x, y, 3),
        };
        let (rx, ry) = (x.len(), y.len());
        let circle = form == 1 && is_circle(x, y);
        if !circle && a == b {
            return Err(IgesWriteError::Boundary);
        }
        let mut e = if circle {
            Entity::new(100, 0)
        } else {
            Entity::new(104, form)
        };
        let (x, y) = (x.unit(), y.unit());
        e.transform = Some(self.matrix(center, x, y, x.cross(y))?);
        if !circle {
            // the conic equation in its local plane is Ax² + Bxy + Cy² + Dx + Ey + F = 0
            let (u, v) = (1.0 / (rx * rx), 1.0 / (ry * ry));
            e.reals(match form {
                1 => [u, 0.0, v, 0.0, 0.0, -1.0],
                _ => [0.0, 0.0, v, -1.0 / rx, 0.0, 0.0],
            });
        }
        e.real(0.0);
        if circle {
            e.reals([0.0, 0.0]);
        }
        for p in [a - center, b - center] {
            e.reals([p.dot(x), p.dot(y)]);
        }
        self.put(e)
    }

    fn spline_curve(&mut self, s: &EdgeSpline, a: V3, b: V3) -> Result<De, IgesWriteError> {
        // a recovered boundary can use just one interval of a surface's isocurve
        const GAP: f64 = 1e-7;
        let (first, last) = s.domain();
        let end = |p: V3, t| {
            if s.evaluate(t).distance_to(p) <= GAP {
                t
            } else {
                s.closest(p).0
            }
        };
        let (mut low, mut high) = (end(a, first), end(b, last));
        let reversed;
        let s = if low > high {
            // on a closed curve this would choose the complementary arc across the seam
            if s.evaluate(first).distance_to(s.evaluate(last)) <= GAP {
                return Err(IgesWriteError::Boundary);
            }
            reversed = s.reversed();
            (low, high) = (1.0 - low, 1.0 - high);
            &reversed
        } else {
            s
        };
        if !(low < high
            && s.evaluate(low).distance_to(a) <= GAP
            && s.evaluate(high).distance_to(b) <= GAP)
        {
            return Err(IgesWriteError::Boundary);
        }
        let mut e = Entity::new(126, 0);
        e.ints([
            s.controls().len() - 1,
            s.degree(),
            0,
            usize::from(a == b),
            usize::from(!s.is_rational()),
            0,
        ]);
        e.reals(s.knot_row().iter().copied());
        e.reals(s.weights().iter().copied());
        for &p in s.controls() {
            e.xyz(p);
        }
        e.reals([low, high, 0.0, 0.0, 0.0]);
        self.put(e)
    }

    fn spline_surface(&mut self, s: &SurfaceSpline) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(128, 0);
        let rows = s.control_rows();
        let (nu, nv) = (rows.len(), rows[0].len());
        let (du, dv) = (s.u_degree(), s.v_degree());
        let (u, v) = (s.u_knots(), s.v_knots());
        let closed_u = rows[0] == rows[nu - 1];
        let closed_v = rows.iter().all(|r| r[0] == r[nv - 1]);
        e.ints([
            nu - 1,
            nv - 1,
            du,
            dv,
            closed_u as usize,
            closed_v as usize,
            usize::from(!s.is_rational()),
            0,
            0,
        ]);
        e.reals(u.iter().chain(v).copied());
        // IGES advances u first, while the kernel keeps v contiguous
        for j in 0..nv {
            for i in 0..nu {
                e.real(s.weights()[i * nv + j]);
            }
        }
        for j in 0..nv {
            for row in &rows {
                e.xyz(row[j]);
            }
        }
        e.reals([u[du], u[nu], v[dv], v[nv]]);
        self.put(e)
    }

    fn point(&mut self, p: V3) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(116, 0);
        e.xyz(p);
        e.add(0);
        self.put(e)
    }

    fn direction(&mut self, p: V3) -> Result<De, IgesWriteError> {
        let mut e = Entity::new(123, 0);
        e.xyz(p);
        self.put(e)
    }

    pub(super) fn surface(
        &mut self,
        surface: &TrimmedSurface,
        frame: Option<Frame>,
    ) -> Result<(De, bool), IgesWriteError> {
        let (kind, origin, z, radii, hollow) = match *surface {
            TrimmedSurface::Spline {
                ref spline,
                outward,
            } => return Ok((self.spline_surface(spline)?, outward)),
            TrimmedSurface::Plain(s) => match s {
                Surface::Flat { through, outward } => {
                    (190, through, outward.vector(), [None, None], false)
                }
                Surface::Cylinder {
                    axis,
                    radius,
                    hollow,
                } => (
                    192,
                    axis.through,
                    axis.direction.vector(),
                    [Some(radius), None],
                    hollow,
                ),
                Surface::Cone {
                    axis,
                    degrees,
                    hollow,
                } => {
                    // a positive reference radius keeps the origin off the singular tip
                    let z = axis.direction.vector();
                    let (sin, cos) = sin_cos_degrees(degrees);
                    (
                        194,
                        axis.through + z * cos,
                        z,
                        [Some(sin), Some(degrees)],
                        hollow,
                    )
                }
                Surface::Sphere {
                    center,
                    radius,
                    hollow,
                } => (
                    196,
                    center,
                    frame.map_or(Direction::Z.vector(), |f| f.z),
                    [Some(radius), None],
                    hollow,
                ),
                Surface::Torus {
                    axis,
                    ring_radius,
                    tube_radius,
                    hollow,
                } if ring_radius > tube_radius => (
                    198,
                    axis.through,
                    axis.direction.vector(),
                    [Some(ring_radius), Some(tube_radius)],
                    hollow,
                ),
                _ => return Err(IgesWriteError::Boundary),
            },
        };
        let x = frame.map_or_else(|| axes(z).0, |f| f.x);
        let mut e = Entity::new(kind, 1);
        e.add(self.point(origin)?);
        if kind != 196 {
            e.add(self.direction(z)?);
        }
        e.reals(radii.into_iter().flatten());
        if kind == 196 {
            e.add(self.direction(z)?);
        }
        e.add(self.direction(x)?);
        Ok((self.put(e)?, !hollow))
    }
}

#[cfg(test)]
mod tests {
    use super::{EdgeSpline, File, IgesWriteError};
    use feruscad_kernel::{ORIGIN, v3};

    #[test]
    fn a_backwards_interval_reverses_the_open_curve() {
        let end = v3(8., 0., 0.);
        let spline = EdgeSpline::new(1, vec![ORIGIN, end], &[0., 0., 1., 1.]).unwrap();
        let mut file = File::new(8.);
        file.spline_curve(&spline, end, ORIGIN).unwrap();
        let text = file.finish().unwrap();
        let data = text
            .lines()
            .filter(|l| l.as_bytes()[72] == b'P')
            .map(|l| l[..64].trim_end())
            .collect::<String>();
        let fields: Vec<_> = data.split(',').collect();
        assert_eq!((fields[13], fields[16]), ("8.0", "0.0"));
        assert_eq!((fields[19], fields[20]), ("0.0", "1.0"));
    }

    #[test]
    fn a_closed_curve_cannot_take_a_shortcut_across_its_start() {
        let a = v3(3., 0., 0.);
        let b = v3(0., 3., 0.);
        let s = EdgeSpline::new(1, vec![ORIGIN, a, b, ORIGIN], &[0., 0., 1., 2., 3., 3.]).unwrap();
        let mut file = File::new(3.);
        assert!(matches!(
            file.spline_curve(&s, b, a),
            Err(IgesWriteError::Boundary)
        ));
        assert!(matches!(
            file.spline_curve(&s, a, v3(0., 3., 1.)),
            Err(IgesWriteError::Boundary)
        ));
    }
}
