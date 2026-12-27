//! The shapes of edges and faces, in the terms of the format

use crate::adapters::parasolid::solid::Fault;

/// A place or a way, in meters
pub type Vector = [f64; 3];

pub(crate) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn minus(a: Vector, b: Vector) -> Vector {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn far(a: Vector, b: Vector) -> f64 {
    let d = minus(a, b);
    dot(d, d).sqrt()
}

/// A direction of length one
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit(Vector);

impl Unit {
    /// The direction of a vector. Fails for one that is too short to have any
    pub fn of(v: Vector) -> Result<Self, Fault> {
        let long = dot(v, v).sqrt();
        if !long.is_finite() || long < 1e-150 {
            return Err(Fault::NoDirection);
        }
        Ok(Self(v.map(|c| c / long)))
    }

    /// Its three numbers
    pub fn vector(self) -> Vector {
        self.0
    }
}

/// The shape of an edge
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    /// A B-curve. One that closes and is smooth there too is periodic in the file
    Spline(crate::adapters::parasolid::Spline<1>),
    /// `through + t along`
    Line { through: Vector, along: Unit },
    /// `centre + radius (x cos t + y sin t)`, with `y = normal × x`
    Circle {
        centre: Vector,
        normal: Unit,
        x: Unit,
        radius: f64,
    },
    /// `centre + major x cos t + minor y sin t`, with `y = normal × x`
    Ellipse {
        centre: Vector,
        normal: Unit,
        x: Unit,
        major: f64,
        minor: f64,
    },
}

/// The shape of a face. Its own normal points along the plane's `normal`, and away from the axis or
/// the center of a round face. A spline follows the cross product of its u and v derivatives
#[derive(Clone, Debug, PartialEq)]
pub enum Surface {
    /// A nonperiodic tensor product with the v index changing fastest
    Spline(crate::adapters::parasolid::Spline<2>),
    Plane {
        through: Vector,
        normal: Unit,
        x: Unit,
    },
    Cylinder {
        through: Vector,
        axis: Unit,
        x: Unit,
        radius: f64,
    },
    /// Widens along `axis`, and has `radius` at `through`
    Cone {
        through: Vector,
        axis: Unit,
        x: Unit,
        radius: f64,
        half_angle: f64,
    },
    Sphere {
        centre: Vector,
        axis: Unit,
        x: Unit,
        radius: f64,
    },
    /// A tube of radius `minor` whose middle is at `major` from the axis
    ///
    /// With `major` above `minor` it is a doughnut. Otherwise the tube crosses the axis, and the
    /// surface is only the part outside of the crossing, which the format calls an apple. A face of
    /// it has to end before the two points on the axis. The part inside, a lemon, has a negative
    /// `major` in the format. It is refused here
    Torus {
        centre: Vector,
        axis: Unit,
        x: Unit,
        major: f64,
        minor: f64,
    },
}

impl Curve {
    pub(crate) fn check(&self) -> Result<(), Fault> {
        match *self {
            Self::Spline(ref s) if s.is_periodic() => bends(s),
            Self::Spline(ref s) => smooth(s),
            Self::Line { through, .. } => numbers(through),
            Self::Circle {
                centre,
                normal,
                x,
                radius,
            } => numbers(centre).and(sizes([radius])).and(square(normal, x)),
            Self::Ellipse {
                centre,
                normal,
                x,
                major,
                minor,
            } => {
                if major < minor {
                    return Err(Fault::Size);
                }
                numbers(centre)
                    .and(sizes([major, minor]))
                    .and(square(normal, x))
            }
        }
    }

    /// Whether it comes back to its start smoothly, so that an edge can have no corner
    pub(crate) fn is_ring(&self) -> bool {
        match self {
            Self::Circle { .. } | Self::Ellipse { .. } => true,
            Self::Line { .. } => false,
            Self::Spline(s) => s.is_periodic(),
        }
    }
}

impl Surface {
    /// Whether it is a torus whose tube reaches the axis
    pub(crate) fn crosses_itself(&self) -> bool {
        matches!(*self, Self::Torus { major, minor, .. } if major <= minor)
    }

    pub(crate) fn check(&self) -> Result<(), Fault> {
        match *self {
            Self::Spline(ref s) => smooth(s),
            Self::Plane { through, normal, x } => numbers(through).and(square(normal, x)),
            Self::Cylinder {
                through: at,
                axis,
                x,
                radius,
            }
            | Self::Sphere {
                centre: at,
                axis,
                x,
                radius,
            } => numbers(at).and(sizes([radius])).and(square(axis, x)),
            Self::Cone {
                through,
                axis,
                x,
                radius,
                half_angle,
            } => {
                let is_cone = half_angle > 0.0 && half_angle < std::f64::consts::FRAC_PI_2;
                if !is_cone || !radius.is_finite() || radius < 0.0 {
                    return Err(Fault::Size);
                }
                numbers(through).and(square(axis, x))
            }
            Self::Torus {
                centre,
                axis,
                x,
                major,
                minor,
            } => numbers(centre)
                .and(sizes([major, minor]))
                .and(square(axis, x)),
        }
    }
}

/// The format takes nothing that closes without a period, and no crease in a face or an edge
fn smooth<const D: usize>(s: &crate::adapters::parasolid::Spline<D>) -> Result<(), Fault> {
    if (0..D).any(|axis| s.is_closed(axis)) {
        return Err(Fault::Crease);
    }
    bends(s)
}

/// Whether every inner knot is without a crease
fn bends<const D: usize>(s: &crate::adapters::parasolid::Spline<D>) -> Result<(), Fault> {
    let is_smooth = (0..D).all(|axis| s.creases(axis).is_empty());
    is_smooth.then_some(()).ok_or(Fault::Crease)
}

/// Every coordinate is in the box of 1000 m around the origin that a body has to be in
pub(crate) fn numbers(at: Vector) -> Result<(), Fault> {
    let is_inside = at.iter().all(|c| c.abs() <= 500.0);
    is_inside.then_some(()).ok_or(Fault::Outside)
}

fn sizes<const N: usize>(all: [f64; N]) -> Result<(), Fault> {
    let is_real = all.iter().all(|&s| s > 1e-8 && s.is_finite());
    is_real.then_some(()).ok_or(Fault::Size)
}

fn square(a: Unit, b: Unit) -> Result<(), Fault> {
    let is_square = dot(a.0, b.0).abs() <= 1e-11;
    is_square.then_some(()).ok_or(Fault::Slanted)
}
