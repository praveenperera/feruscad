//! Bounded geometry tables for the ASCII Open CASCADE format

use std::f64::consts::{FRAC_PI_2, TAU};
use std::str::SplitAsciiWhitespace;

use feruscad_kernel::trig::{cos, sin};
use feruscad_kernel::{
    Affine, Axis, Direction, EdgeCurve, EdgeSpline, Placement, REACH, Surface, SurfaceSpline,
    TrimmedSurface, V3, v3,
};

use super::topology::{
    Fault::{Bad, Limit, Unsupported},
    Result, Room,
};

const RECORDS: usize = 100_000;
const POLES: usize = 16_384;

/// One validated spline direction, shared by curves and surface grids
struct AxisSize {
    degree: usize,
    poles: usize,
    knots: usize,
}

impl AxisSize {
    fn new(degree: usize, poles: usize, knots: usize) -> Result<Self> {
        if !(1..=25).contains(&degree)
            || poles <= degree
            || knots < 2
            || knots > poles.saturating_add(degree + 1)
        {
            return Err(Bad);
        }
        if poles > POLES {
            return Err(Limit);
        }
        Ok(Self {
            degree,
            poles,
            knots,
        })
    }
}

pub(super) struct Tokens<'a>(pub(super) SplitAsciiWhitespace<'a>);

impl<'a> Tokens<'a> {
    pub(super) fn word(&mut self) -> Result<&'a str> {
        self.0.next().filter(|w| w.len() <= 128).ok_or(Bad)
    }
    pub(super) fn expect(&mut self, value: &str) -> Result<()> {
        if self.word()? != value {
            return Err(Bad);
        }
        Ok(())
    }
    pub(super) fn count(&mut self) -> Result<usize> {
        self.word()?.parse().map_err(|_| Bad)
    }
    pub(super) fn table(&mut self, name: &str) -> Result<std::ops::Range<usize>> {
        self.expect(name)?;
        let n = self.count()?;
        if n > RECORDS {
            return Err(Limit);
        }
        Ok(0..n)
    }
    pub(super) fn flag(&mut self) -> Result<bool> {
        match self.word()? {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(Bad),
        }
    }
    pub(super) fn real(&mut self) -> Result<f64> {
        let n: f64 = self.word()?.parse().map_err(|_| Bad)?;
        if n.abs() <= 1e12 { Ok(n) } else { Err(Bad) }
    }
    /// Datum edges may have the OCCT infinite parameter sentinel
    pub(super) fn interval(&mut self) -> Result<[f64; 2]> {
        let mut bounds = [0.; 2];
        for bound in &mut bounds {
            let n: f64 = self.word()?.parse().map_err(|_| Bad)?;
            if n.abs() > 1e12 && n.abs() != 2e100 {
                return Err(Bad);
            }
            *bound = n;
        }
        if bounds[0] < bounds[1] {
            Ok(bounds)
        } else {
            Err(Bad)
        }
    }
    pub(super) fn point(&mut self) -> Result<V3> {
        let p = v3(self.real()?, self.real()?, self.real()?);
        if p.is_in_reach() { Ok(p) } else { Err(Bad) }
    }
    fn radius(&mut self) -> Result<f64> {
        let n = self.real()?;
        if n > 0. && n <= REACH {
            Ok(n)
        } else {
            Err(Bad)
        }
    }
    fn frame(&mut self) -> Result<(Affine, bool)> {
        let origin = self.point()?;
        let z = self.point()?;
        let x = self.point()?;
        let y = self.point()?;
        let frame = Affine { x, y, z, origin };
        // the parameter axes may be indirect. Check rigidity without
        // changing the surface axis or the angles on a conic
        let indirect = x.cross(y).dot(z) < 0.;
        let direct = if indirect {
            Affine { z: -z, ..frame }
        } else {
            frame
        };
        Placement::new(direct).map_err(|_| Bad)?;
        Ok((frame, indirect))
    }
    fn knots(&mut self, axis: &AxisSize) -> Result<Vec<f64>> {
        let size = axis.poles + axis.degree + 1;
        let mut row = Vec::new();
        for _ in 0..axis.knots {
            let knot = self.real()?;
            let copies = self.count()?;
            if copies == 0 || copies > axis.degree + 1 || copies + row.len() > size {
                return Err(Bad);
            }
            row.extend(std::iter::repeat_n(knot, copies));
        }
        if row.len() != size {
            return Err(Bad);
        }
        Ok(row)
    }
    fn spline(&mut self, dimension: usize) -> Result<Option<Curve>> {
        let rational = self.flag()?;
        if self.flag()? {
            return Err(Unsupported);
        }
        let axis = AxisSize::new(self.count()?, self.count()?, self.count()?)?;
        let mut poles = Vec::new();
        let mut weights = Vec::new();
        for _ in 0..axis.poles {
            let x = self.real()?;
            let y = self.real()?;
            let z = if dimension == 3 { self.real()? } else { 0. };
            poles.push(v3(x, y, z));
            weights.push(if rational { self.real()? } else { 1. });
        }
        let knots = self.knots(&axis)?;
        if dimension == 2 {
            return Ok(None);
        }
        let spline = EdgeSpline::weighted(axis.degree, poles, &knots, &weights).map_err(|_| Bad)?;
        Ok(Some(Curve::Spline(
            spline,
            [knots[axis.degree], knots[axis.poles]],
        )))
    }
    fn sheet(&mut self) -> Result<Sheet> {
        let rational = self.flag()? | self.flag()?;
        if self.flag()? || self.flag()? {
            return Err(Unsupported);
        }
        let degrees = [self.count()?, self.count()?];
        let (m, n) = (self.count()?, self.count()?);
        let (a, b) = (self.count()?, self.count()?);
        let u = AxisSize::new(degrees[0], m, a)?;
        let v = AxisSize::new(degrees[1], n, b)?;
        if m > POLES / n {
            return Err(Limit);
        }
        let mut rows = Vec::new();
        let mut weights = Vec::new();
        for _ in 0..m {
            let mut row = Vec::new();
            for _ in 0..n {
                row.push(self.point()?);
                weights.push(if rational { self.real()? } else { 1. });
            }
            rows.push(row);
        }
        let u = self.knots(&u)?;
        let v = self.knots(&v)?;
        let spline = SurfaceSpline::weighted(degrees, &rows, &u, &v, &weights).map_err(|_| Bad)?;
        Ok(Sheet::Spline(spline))
    }

    fn surface(&mut self) -> Result<(Sheet, bool)> {
        let kind = self.count()?;
        if kind == 9 {
            return Ok((self.sheet()?, false));
        }
        if !(1..=5).contains(&kind) {
            return Err(Unsupported);
        }
        let (f, indirect) = self.frame()?;
        let axis = Axis {
            through: f.origin,
            direction: Direction::new(f.z).map_err(|_| Bad)?,
        };
        let surface = match kind {
            1 => Sheet::Plane(axis),
            2 => Sheet::Cylinder(axis, self.radius()?),
            3 => {
                let r = self.real()?;
                let a = self.real()?;
                if !(0. ..=REACH).contains(&r) || a.abs() < 1e-10 || a.abs() >= FRAC_PI_2 {
                    return Err(Bad);
                }
                let tip = f.origin - f.z * (r * cos(a) / sin(a));
                if !tip.is_in_reach() {
                    return Err(Bad);
                }
                let direction = if a > 0. {
                    axis.direction
                } else {
                    axis.direction.reversed()
                };
                Sheet::Cone(
                    Axis {
                        through: tip,
                        direction,
                    },
                    a.abs().to_degrees(),
                )
            }
            4 => Sheet::Sphere(f.origin, self.radius()?),
            5 => Sheet::Torus(axis, self.radius()?, self.radius()?),
            _ => return Err(Unsupported),
        };
        Ok((surface, indirect))
    }

    // trimming preserves the parameter of the basis curve. The edge
    // record gives the actual interval used by the topology
    fn basis_kind(&mut self) -> Result<usize> {
        for _ in 0..super::DEPTH {
            let kind = self.count()?;
            if kind != 8 {
                return Ok(kind);
            }
            let low = self.real()?;
            if self.real()? <= low {
                return Err(Bad);
            }
        }
        Err(Limit)
    }

    fn curve(&mut self) -> Result<Curve> {
        Ok(match self.basis_kind()? {
            1 => Curve::Line(self.point()?, self.point()?),
            kind @ (2 | 3) => {
                let (f, _) = self.frame()?;
                let a = self.radius()?;
                let b = if kind == 2 { a } else { self.radius()? };
                Curve::Ellipse(f.origin, f.x * a, f.y * b)
            }
            7 => self.spline(3)?.ok_or(Bad)?,
            _ => return Err(Unsupported),
        })
    }

    pub(super) fn geometry(&mut self) -> Result<Geometry> {
        let pcurves = self.table("Curve2ds")?;
        // the kernel obtains its own trims from the shared space curves
        for _ in pcurves.clone() {
            let numbers = match self.basis_kind()? {
                1 => 4,
                2 | 4 => 7,
                3 | 5 => 8,
                7 => {
                    self.spline(2)?;
                    continue;
                }
                _ => return Err(Unsupported),
            };
            for _ in 0..numbers {
                self.real()?;
            }
        }
        let curves = self
            .table("Curves")?
            .map(|_| self.curve())
            .collect::<Result<_>>()?;
        for name in ["Polygon3D", "PolygonOnTriangulations"] {
            if !self.table(name)?.is_empty() {
                return Err(Unsupported);
            }
        }
        let sheets = self
            .table("Surfaces")?
            .map(|_| self.surface())
            .collect::<Result<_>>()?;
        if !self.table("Triangulations")?.is_empty() {
            return Err(Unsupported);
        }
        Ok(Geometry {
            curves,
            sheets,
            pcurves: pcurves.len(),
        })
    }
}

pub(super) struct Geometry {
    pub(super) curves: Vec<Curve>,
    pub(super) sheets: Vec<(Sheet, bool)>,
    pub(super) pcurves: usize,
}

pub(super) enum Curve {
    Line(V3, V3),
    Ellipse(V3, V3, V3),
    Spline(EdgeSpline, [f64; 2]),
}

impl Curve {
    pub(super) fn trimmed(
        &self,
        at: Placement,
        range: [f64; 2],
        ends: [V3; 2],
        room: &mut Room,
    ) -> Result<EdgeCurve> {
        if range.iter().any(|n| n.abs() > 1e12) {
            return Err(Bad);
        }
        let m = at.map();
        let (curve, points) = match self {
            &Self::Line(p, d) => {
                if (d.len() - 1.).abs() > 1e-8 {
                    return Err(Bad);
                }
                (EdgeCurve::Line, range.map(|t| p + d * t))
            }
            &Self::Ellipse(center, x, y) => {
                if range[1] - range[0] > TAU + 1e-8
                    || (ends[0] == ends[1] && (range[1] - range[0] - TAU).abs() > 1e-8)
                {
                    return Err(Bad);
                }
                let curve = EdgeCurve::Ellipse {
                    center: m.point(center),
                    x: m.vector(x),
                    y: m.vector(y),
                };
                (curve, range.map(|t| center + x * cos(t) + y * sin(t)))
            }
            Self::Spline(s, [low, high]) => {
                room.take(s.controls().len())?;
                let uv = range.map(|t| (t - low) / (high - low));
                if uv[0] < -1e-8 || uv[1] > 1. + 1e-8 {
                    return Err(Bad);
                }
                (
                    EdgeCurve::Spline(s.moved(m).map_err(|_| Bad)?),
                    uv.map(|t| s.evaluate(t.clamp(0., 1.))),
                )
            }
        };
        if points
            .into_iter()
            .zip(ends)
            .any(|(p, q)| !(0.0..=crate::MOST_EDGE_GAP).contains(&at.point(p).distance_to(q)))
        {
            return Err(Bad);
        }
        Ok(curve)
    }
}

pub(super) enum Sheet {
    Plane(Axis),
    Cylinder(Axis, f64),
    Cone(Axis, f64),
    Sphere(V3, f64),
    Torus(Axis, f64, f64),
    Spline(SurfaceSpline),
}

impl Sheet {
    pub(super) fn placed(
        &self,
        place: Placement,
        hollow: bool,
        room: &mut Room,
    ) -> Result<TrimmedSurface> {
        let moved = |a: Axis| Axis {
            through: place.point(a.through),
            direction: place.direction(a.direction),
        };
        Ok(TrimmedSurface::Plain(match *self {
            Self::Plane(a) => {
                let Axis { through, direction } = moved(a);
                Surface::Flat {
                    through,
                    outward: if hollow {
                        direction.reversed()
                    } else {
                        direction
                    },
                }
            }
            Self::Cylinder(a, radius) => Surface::Cylinder {
                axis: moved(a),
                radius,
                hollow,
            },
            Self::Cone(a, degrees) => Surface::Cone {
                axis: moved(a),
                degrees,
                hollow,
            },
            Self::Sphere(center, radius) => Surface::Sphere {
                center: place.point(center),
                radius,
                hollow,
            },
            Self::Torus(a, ring_radius, tube_radius) => Surface::Torus {
                axis: moved(a),
                ring_radius,
                tube_radius,
                hollow,
            },
            Self::Spline(ref s) => {
                room.take(s.weights().len())?;
                return Ok(s.moved(place.map()).map_err(|_| Bad)?.simplest(!hollow));
            }
        }))
    }
}
