//! Enclosures of the modeled facets in millimeters

use std::f64::consts::PI;
use std::ops::{Add, Mul, Neg, Sub};

use super::{Interval as I, Issue};
use feruscad::{Fault, FaultCode, Point3, Solid};

pub(super) type Point = [I; 3];
type Bound<T> = Result<T, Issue>;

const ZERO: I = I::point(0.0);
const ONE: I = I::point(1.0);
const HALF: I = I::point(0.5);
const AREA_FACTOR: I = I {
    low: PI,
    high: PI.next_up(),
};

impl I {
    fn hull(a: f64, b: f64) -> Self {
        Self {
            low: a.min(b),
            high: a.max(b),
        }
    }

    fn min(self, b: Self) -> Self {
        Self {
            low: self.low.min(b.low),
            high: self.high.min(b.high),
        }
    }

    fn max(self, b: Self) -> Self {
        Self {
            low: self.low.max(b.low),
            high: self.high.max(b.high),
        }
    }

    fn pad(self, delta: f64) -> Self {
        Self {
            low: (self.low - delta).next_down(),
            high: (self.high + delta).next_up(),
        }
    }

    // bound the actual binary64 instruction at its monotone endpoints
    fn plus(self, other: Self) -> Self {
        Self {
            low: self.low + other.low,
            high: self.high + other.high,
        }
    }

    // limit at entry keeps even cubic expressions and products of scale factors finite
    pub(super) fn geometric(self) -> Bound<Self> {
        if self.low >= -1e8 && self.high <= 1e8 && self.low <= self.high {
            Ok(self)
        } else {
            Err(Issue::Limit("geometry exceeds the arithmetic range"))
        }
    }

    fn magnitude(self) -> f64 {
        self.abs().high
    }
}

impl Add for I {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        self.plus(b).pad(0.0)
    }
}

impl Neg for I {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            low: -self.high,
            high: -self.low,
        }
    }
}

impl Sub for I {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        self + -b
    }
}

impl Mul for I {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        let a = Self::hull(self.low * b.low, self.low * b.high);
        let b = Self::hull(self.high * b.low, self.high * b.high);
        Self {
            low: a.low.min(b.low),
            high: a.high.max(b.high),
        }
        .pad(0.0)
    }
}

/// Intervals for the two attained extrema, which need not be corners of the solid
#[derive(Clone, Copy, Debug)]
pub(super) struct Axis {
    pub(super) low: I,
    pub(super) high: I,
}

impl Axis {
    fn from_ends(a: I, b: I) -> Self {
        Self {
            low: a.min(b),
            high: a.max(b),
        }
    }

    fn centered(center: I, size: I) -> Self {
        let half = I {
            low: size.low * 0.5,
            high: size.high * 0.5,
        };
        let low = center.plus(-half);
        // the kernel computes low + size. retain cancellation at the origin
        let high = if center.magnitude() == 0.0 {
            half
        } else {
            low.plus(size)
        };
        Self { low, high }
    }

    fn round(center: I, radius: I) -> Self {
        Self {
            low: center - radius,
            high: center + radius,
        }
    }

    fn shift(self, by: I) -> Self {
        Self {
            low: self.low.plus(by),
            high: self.high.plus(by),
        }
    }

    pub(super) fn size(self) -> I {
        self.high.plus(-self.low).max(ZERO)
    }

    fn gap(self, b: Self) -> I {
        self.low.plus(-b.high).max(b.low.plus(-self.high)).max(ZERO)
    }

    fn join(self, b: Self) -> Self {
        Self {
            low: self.low.min(b.low),
            high: self.high.max(b.high),
        }
    }

    // a subset can lose either extremum, even when the cutter is small
    fn subset(self) -> Bound<Self> {
        if self.low.low > self.high.high {
            return Err(Issue::Limit("the intersection may be empty"));
        }
        let range = I::hull(self.low.low, self.high.high);
        Ok(Self {
            low: range,
            high: range,
        })
    }

    fn scale(self, factor: I, origin: I) -> Self {
        let map = |x: I| (x * factor).plus(origin);
        Self::from_ends(map(self.low), map(self.high))
    }

    fn pad(self, error: f64) -> Self {
        Self {
            low: self.low.pad(error),
            high: self.high.pad(error),
        }
    }
}

pub(super) type Bounds = [Axis; 3];

#[derive(Clone, Copy)]
pub(super) enum Transform {
    Shift(Point),
    Turn(usize, I),
    Scale(Point, Point),
}

#[derive(Clone, Copy)]
pub(crate) enum Boolean {
    Join,
    Common,
    Cut,
}

#[derive(Clone, Copy)]
pub(super) struct Profile {
    axes: [Axis; 2],
    area: I,
    mesh: Mesh,
}

/// Whether all extrema can be combined into corners, and a bound on the facet count
#[derive(Clone, Copy, Debug)]
enum Mesh {
    Box,
    Other(usize),
}

impl Mesh {
    fn triangles(self) -> f64 {
        match self {
            Self::Box => 12.0,
            Self::Other(n) => n as f64,
        }
    }
}

fn positive(value: I) -> Bound<I> {
    if value.low > 0.0 {
        Ok(value)
    } else {
        Err(Issue::Limit("a dimension can be zero or negative"))
    }
}

// include the facet chord, the step-count tolerance and rounding at the
// kernel's maximum coordinate of a million millimeters
fn radial(r: I, chord: f64) -> I {
    (r + I {
        low: -chord - 1e-8,
        high: 1e-8,
    })
    .max(ZERO)
}

impl Profile {
    pub(super) fn rectangle(w: I, h: I, at: Point) -> Bound<Self> {
        let axes = [positive(w)?, positive(h)?].map(|d| Axis::centered(ZERO, d));
        Ok(Self {
            axes: [axes[0].shift(at[0]), axes[1].shift(at[1])],
            area: w * h,
            mesh: Mesh::Box,
        })
    }

    pub(super) fn circle(r: I, at: Point) -> Bound<Self> {
        let radius = radial(positive(r)?, 0.01);
        Ok(Self {
            axes: [0, 1].map(|i| Axis::round(at[i], radius)),
            area: AREA_FACTOR * radius * radius,
            mesh: Mesh::Other(160_000),
        })
    }

    pub(super) fn polygon(points: &[Point]) -> Bound<Self> {
        let Some(first) = points.first() else {
            return Err(Issue::Limit("empty polygon"));
        };
        let mut axes = [0, 1].map(|i| Axis::from_ends(first[i], first[i]));
        let mut twice = ZERO;
        let mut prev = points.last().unwrap();
        // close can omit the final vertex when it coincides with the first
        if (0..2).all(|i| (prev[i] - first[i]).abs().low <= 1e-9) {
            return Err(Issue::Limit("the closing edge of the polygon can vanish"));
        }
        for p in points {
            for i in 0..2 {
                axes[i] = axes[i].join(Axis::from_ends(p[i], p[i]));
            }
            twice = twice + (prev[0] * p[1] - p[0] * prev[1]);
            prev = p;
        }
        Ok(Self {
            axes,
            area: twice.abs() * HALF,
            mesh: Mesh::Other(4 * points.len()),
        })
    }

    pub(super) fn extrude(self, height: I, normal: usize) -> Bound<Shape> {
        let [x, y] = self.axes;
        let z = Axis::from_ends(ZERO, height);
        let axes = match normal {
            0 => [z, x, y],
            1 => [x, Axis::from_ends(ZERO, -height), y],
            _ => [x, y, z],
        };
        Shape::new(axes, self.area * positive(height.abs())?, self.mesh, 0.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    pub(super) axes: Bounds,
    pub(super) volume: I,
    mesh: Mesh,
}

impl Shape {
    pub(super) fn gap(self, b: Self) -> I {
        (0..3)
            .map(|i| self.axes[i].gap(b.axes[i]))
            .fold(ZERO, I::max)
    }

    fn new(axes: Bounds, volume: I, mesh: Mesh, intermediate: f64) -> Bound<Self> {
        let scale = axes
            .iter()
            .flat_map(|a| [a.low.magnitude(), a.high.magnitude()])
            .fold(1.0, f64::max);
        if scale > 1e8 || volume.magnitude() > 1e30 || mesh.triangles() > 1e12 {
            return Err(Issue::Limit("geometry exceeds the arithmetic range"));
        }
        let [x, y, z] = axes.map(|axis| axis.size().high);
        // six_volumes uses determinants of differences from a surface vertex
        // per triangle the six products divided by six sum to at most xyz
        // in magnitude. allow the sum's n roundings and the local products
        let n = mesh.triangles();
        let sum = 2.0 * f64::EPSILON * (n + 32.0) * n * x * y * z;
        // a moved vertex rounds at each product and sum. each difference
        // uses two vertices. expand xyz by d on each axis before summing
        let d = 32.0 * f64::EPSILON * scale.max(intermediate);
        let drift = 2.0 * n * d * ((x + d) * (y + d) + (x + d) * (z + d) + (y + d) * (z + d));
        Ok(Self {
            axes,
            mesh,
            volume: volume.pad(sum + drift).max(ZERO),
        })
    }

    pub(super) fn block(size: Point, center: Point) -> Bound<Self> {
        let [x, y, z] = size;
        positive(x)?;
        positive(y)?;
        positive(z)?;
        let axes = [0, 1, 2].map(|i| Axis::centered(center[i], size[i]));
        Self::new(
            axes,
            axes.map(Axis::size).into_iter().fold(ONE, Mul::mul),
            Mesh::Box,
            0.0,
        )
    }

    pub(super) fn round(bottom: I, top: I, height: I, at: Point) -> Bound<Self> {
        if bottom.low < 0.0 || top.low < 0.0 {
            return Err(Issue::Limit("a radius can be negative"));
        }
        let radius = radial(positive(bottom.max(top))?, 0.01);
        let [a, b] = [bottom, top].map(|r| radial(r, 0.01));
        let third = I::point(1.0 / 3.0).pad(0.0);
        let volume = AREA_FACTOR * positive(height)? * (a * a + a * b + b * b) * third;
        let axes = [
            Axis::round(at[0], radius),
            Axis::round(at[1], radius),
            Axis::from_ends(at[2], at[2].plus(height)),
        ];
        // four quarter arcs of up to 10,000 points each and at most
        // four triangles per point for the sides and the two caps
        Self::new(axes, volume, Mesh::Other(160_000), 0.0)
    }

    pub(super) fn sphere(radius: I, center: Point) -> Bound<Self> {
        let r = radial(positive(radius)?, 0.02);
        let volume = AREA_FACTOR * r * r * r * I::point(4.0 / 3.0).pad(0.0);
        Self::new(
            center.map(|c| Axis::round(c, r)),
            volume,
            Mesh::Other(4_000_000),
            0.0,
        )
    }

    pub(super) fn combine(self, op: Boolean, other: Self, triangles: usize) -> Bound<Self> {
        let mut axes = self.axes;
        for (a, b) in axes.iter_mut().zip(other.axes) {
            *a = match op {
                Boolean::Join => a.join(b),
                Boolean::Cut => a.subset()?,
                Boolean::Common => Axis {
                    low: a.low.max(b.low),
                    high: a.high.min(b.high),
                }
                .subset()?,
            }
            .pad(0.0001);
        }
        let (a, b) = (self.volume, other.volume);
        let volume = match op {
            Boolean::Join => I {
                low: a.low.max(b.low),
                high: (a + b).high,
            },
            Boolean::Common => I {
                low: 0.0,
                high: a.high.min(b.high),
            },
            Boolean::Cut => I {
                low: (a - b).low.max(0.0),
                high: a.high,
            },
        };
        // use the same measurable allowance for the concrete Boolean below
        let [x, y, z] = axes.map(|a| a.size().high);
        let allowance = 0.0002 * (x * y + y * z + z * x);
        // include the concrete contract even under a smaller caller budget
        Self::new(
            axes,
            volume.pad(allowance),
            Mesh::Other(triangles.max(4_000_000)),
            0.0,
        )
    }

    pub(super) fn moved(self, by: Transform) -> Bound<Self> {
        let mut axes = self.axes;
        let mut volume = self.volume;
        let mut mesh = self.mesh;
        let mut intermediate = axes
            .iter()
            .flat_map(|a| [a.low.magnitude(), a.high.magnitude()])
            .fold(1.0, f64::max);
        match by {
            Transform::Shift(v) => {
                for i in 0..3 {
                    axes[i] = axes[i].shift(v[i]);
                }
            }
            Transform::Scale(factors, center) => {
                for i in 0..3 {
                    let factor = factors[i];
                    intermediate = intermediate.max(center[i].magnitude()).max(
                        factor.magnitude()
                            * axes[i]
                                .low
                                .magnitude()
                                .max(axes[i].high.magnitude())
                                .max(center[i].magnitude()),
                    );
                    volume = volume * positive(factor.abs())?;
                    axes[i] = axes[i].scale(factor, center[i] - center[i] * factor);
                }
            }
            Transform::Turn(axis, angle) => {
                let i = (axis + 1) % 3;
                let j = (axis + 2) % 3;
                let (s, c) = sin_cos(angle);
                let (x, y) = (axes[i], axes[j]);
                // the trig library is within one ulp at its common reduced
                // angle. the determinant c² + s² can differ slightly from one
                volume = volume * ONE.pad(16.0 * f64::EPSILON);
                // only boxes attain every projected extremum of their enclosure
                let project = |a: I, b: I| {
                    let u = x.scale(a, ZERO);
                    let v = y.scale(b, ZERO);
                    let projected = Axis {
                        low: u.low + v.low,
                        high: u.high + v.high,
                    };
                    if matches!(mesh, Mesh::Box) || a.magnitude() == 0.0 || b.magnitude() == 0.0 {
                        Ok(projected)
                    } else {
                        projected.subset()
                    }
                };
                axes[i] = project(c, -s)?;
                axes[j] = project(s, c)?;
                if matches!(mesh, Mesh::Box) && s.magnitude() > 0.0 && c.magnitude() > 0.0 {
                    mesh = Mesh::Other(12);
                }
            }
        }
        Self::new(axes, volume, mesh, intermediate)
    }
}

impl Boolean {
    /// Check the enclosure on the actual facets after merging vertices and thin walls
    pub(crate) fn apply(self, a: Solid, b: Solid) -> feruscad::Result<Solid> {
        let (operation, result) = match self {
            Self::Join => ("join", a.join(&b)?),
            Self::Cut => ("cut", a.cut(&b)?),
            Self::Common => ("common (intersect)", a.common(&b)?),
        };
        let measured = |s: &Solid| {
            let point = |p: Point3| [p.x, p.y, p.z].map(|v| I::point(v.in_mm()));
            let bounds = s.bounds();
            let low = point(bounds.low());
            let high = point(bounds.high());
            Shape {
                axes: [0, 1, 2].map(|i| Axis {
                    low: low[i],
                    high: high[i],
                }),
                volume: I::point(s.volume().in_mm3()),
                mesh: Mesh::Other(s.triangle_count()),
            }
        };
        let actual = measured(&result);
        let covers = |range: I, v: I| range.low <= v.low && v.high <= range.high;
        let valid = measured(&a)
            .combine(self, measured(&b), result.triangle_count())
            .is_ok_and(|bound| {
                // include uncertainty of this sum so a later transform can use
                // the volume of the facets before rounding
                Shape::new(actual.axes, actual.volume, actual.mesh, 0.0)
                    .is_ok_and(|measured| covers(bound.volume, measured.volume))
                    && bound
                        .axes
                        .into_iter()
                        .zip(actual.axes)
                        .all(|(axis, value)| {
                            covers(axis.low, value.low) && covers(axis.high, value.high)
                        })
            });
        if valid {
            Ok(result)
        } else {
            Err(Fault::new(
                FaultCode::Unclear,
                operation,
                "the facets exceed the bounds on material or position",
            )
            .hint("make thin features thicker or move nearly coincident edges farther apart"))
        }
    }
}

// both functions are 1-Lipschitz in radians. the radius covers the
// whole arc, including any internal extremum and wrap through zero
fn sin_cos(angle: I) -> (I, I) {
    let mid = angle.low.midpoint(angle.high);
    let (s, c) = feruscad_trig::sin_cos_degrees(mid);
    if angle.low == angle.high {
        return (I::point(s), I::point(c));
    }
    let radius = ((mid - angle.low).max(angle.high - mid) * 0.018 + 1e-13).min(2.0);
    let cap = I::point(1.0_f64.next_up());
    let enclose = |x| I::point(x).pad(radius).max(-cap).min(cap);
    (enclose(s), enclose(c))
}

#[cfg(test)]
mod tests {
    use super::{Boolean, I, ONE, Profile, Shape, Transform, ZERO};
    use feruscad::{Direction, Move, Point3, Solid, degrees, mm};

    fn check(bound: I, x: f64) {
        assert!(bound.low <= x && x <= bound.high, "{x} outside {bound:?}");
    }

    fn encloses(shape: Shape, actual: &Solid) {
        check(shape.volume, actual.volume().in_mm3());
        let coords = |p: Point3| [p.x.in_mm(), p.y.in_mm(), p.z.in_mm()];
        let bounds = actual.bounds();
        for (i, axis) in shape.axes.iter().enumerate() {
            check(axis.low, coords(bounds.low())[i]);
            check(axis.high, coords(bounds.high())[i]);
            check(axis.size(), coords(bounds.size())[i]);
        }
    }

    #[test]
    fn contains_the_facets_of_round_solids() {
        let radius = I {
            low: 2.0,
            high: 3.0,
        };
        let height = I::point(5.0);
        let origin = [ZERO; 3];
        for r in [2.0, 2.75, 3.0] {
            let center = Point3::ORIGIN;
            encloses(
                Shape::round(radius, radius, height, origin).unwrap(),
                &Solid::cylinder(mm(r), mm(5.0), center).unwrap(),
            );
            encloses(
                Shape::round(radius, ZERO, height, origin).unwrap(),
                &Solid::cone(mm(r), mm(0.0), mm(5.0), center).unwrap(),
            );
            encloses(
                Shape::sphere(radius, origin).unwrap(),
                &Solid::sphere(mm(r), center).unwrap(),
            );
        }
        let r = I::point(2.0);
        let round = Shape::round(r, r, height, origin).unwrap();
        assert!(round.volume.low < 62.8 && round.volume.low > 60.0 && round.volume.high < 64.0);
    }

    #[test]
    fn subsets_can_lose_the_entire_width_bound() {
        let a = Shape::block([I::point(10.0); 3], [ZERO; 3]).unwrap();
        let b = Shape::block([I::point(10.0); 3], [I::point(6.0), ZERO, ZERO]).unwrap();
        let cut = a.combine(Boolean::Cut, b, 4_000_000).unwrap();
        let common = a.combine(Boolean::Common, b, 4_000_000).unwrap();
        let join = a.combine(Boolean::Join, b, 4_000_000).unwrap();
        assert_eq!(cut.axes[0].size().low, 0.0);
        assert!(common.axes[0].size().high < 4.001);
        assert!(join.axes[0].size().low > 15.999);
        let block = |x| {
            Solid::block(
                mm(10.0),
                mm(10.0),
                mm(10.0),
                Point3::new(mm(x), mm(0.0), mm(0.0)),
            )
            .unwrap()
        };
        let (x, y) = (block(0.0), block(6.0));
        encloses(cut, &x.cut(&y).unwrap());
        encloses(common, &x.common(&y).unwrap());
        encloses(join, &x.join(&y).unwrap());
    }

    #[test]
    fn a_turn_covers_interior_extrema_and_wraps() {
        let shape = Shape::block([I::point(10.0); 3], [ZERO; 3]).unwrap();
        let block = Solid::block(mm(10.0), mm(10.0), mm(10.0), Point3::ORIGIN).unwrap();
        for (low, high) in [(0.0, 90.0), (350.0, 375.0), (-90.0, -89.0)] {
            let turned = shape.moved(Transform::Turn(2, I { low, high })).unwrap();
            for angle in [low, low.midpoint(high), high] {
                let actual = block
                    .moved(Move::turn(degrees(angle), Direction::Z))
                    .unwrap();
                encloses(turned, &actual);
            }
        }
    }

    #[test]
    fn polygon_area_and_reflected_scale_bound_volume() {
        let x = I {
            low: 3.0,
            high: 4.0,
        };
        let profile =
            Profile::polygon(&[[ZERO; 3], [x, ZERO, ZERO], [ZERO, I::point(2.0), ZERO]]).unwrap();
        let shape = profile
            .extrude(I::point(-5.0), 2)
            .unwrap()
            .moved(Transform::Scale([-ONE, I::point(2.0), ONE], [ZERO; 3]))
            .unwrap();
        assert!(shape.volume.low > 28.0 && shape.volume.high < 42.0);
        check(shape.axes[0].low, -4.0);
        check(shape.axes[0].low, -3.0);
        check(shape.axes[2].low, -5.0);
        check(shape.axes[2].high, 0.0);
    }
}
