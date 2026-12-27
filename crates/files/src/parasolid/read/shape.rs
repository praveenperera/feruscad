//! Convert model-space curves and surfaces into the kernel's millimeter boundary

use super::{
    ParasolidReadError as Error, Result,
    body::{Budget, GAP},
    get,
    records::{Geometry, Knots, Record, Records},
};
use crate::parasolid::{Basis, Curve, Spline, Surface as Patch};
use feruscad_kernel::{
    Axis, Direction, EdgeCurve, EdgeSpline, EdgeUse, Surface, SurfaceSpline, TrimmedBody,
    TrimmedSurface, V3, v3,
};

fn knots(records: &Records, k: &Knots) -> Result<Vec<f64>> {
    let Record::Counts(mult) = get(records, k.mult)? else {
        return Err(Error::Spline);
    };
    let Record::KnotValues(values) = get(records, k.values)? else {
        return Err(Error::Spline);
    };
    if !(1..=25).contains(&k.degree)
        || k.controls > 16_384
        || values.len() != k.distinct
        || mult.len() != k.distinct
        || mult.len() > k.controls + 1 + k.degree
        || mult.contains(&0)
        || values.windows(2).any(|w| w[0] >= w[1])
        || mult.iter().map(|&n| usize::from(n)).sum::<usize>() != k.controls + 1 + k.degree
    {
        return Err(Error::Spline);
    }
    let mut row: Vec<_> = values
        .iter()
        .zip(mult)
        .flat_map(|(&v, &m)| std::iter::repeat_n(v, m as usize))
        .collect();
    if k.periodic {
        // the writer extends a closed clamped curve by one span at each end
        if values.len() < 4 || mult[0] != 1 || mult[mult.len() - 1] != 1 {
            return Err(Error::Spline);
        }
        let last = row.len() - 1;
        row[0] = row[1];
        row[last] = row[last - 1];
        let basis = Basis::new(k.degree, &row).map_err(|_| Error::Spline)?;
        if basis
            .around()
            .into_iter()
            .ne(values.iter().copied().zip(mult.iter().copied()))
        {
            return Err(Error::Spline);
        }
    }
    Ok(row)
}

struct Net {
    points: Vec<V3>,
    weights: Vec<f64>,
}

fn net(records: &Records, id: u32, dim: usize, count: usize, budget: &mut Budget) -> Result<Net> {
    let Record::Controls(values) = get(records, id)? else {
        return Err(Error::Spline);
    };
    if count == 0 || count > 16_384 || values.len() != count * dim {
        return Err(Error::Spline);
    }
    budget.controls(count)?;
    let mut points = Vec::with_capacity(count);
    let mut weights = Vec::with_capacity(count);
    for p in values.chunks_exact(dim) {
        let weight = p.get(3).copied().unwrap_or(1.);
        if weight <= 0. {
            return Err(Error::Spline);
        }
        points.push(v3(p[0], p[1], p[2]) * (1000. / weight));
        weights.push(weight);
    }
    Ok(Net { points, weights })
}

fn meters(p: &V3) -> [f64; 3] {
    [p.x / 1000., p.y / 1000., p.z / 1000.]
}

fn spline(records: &Records, id: u32, budget: &mut Budget) -> Result<EdgeSpline> {
    let Record::Curve {
        axis,
        dim,
        net: controls,
    } = get(records, id)?
    else {
        return Err(Error::Spline);
    };
    let Net { points, weights } = net(records, *controls, *dim, axis.controls, budget)?;
    let row = knots(records, axis)?;
    let basis = Basis::new(axis.degree, &row).map_err(|_| Error::Spline)?;
    let s = Spline::new([basis], points.iter().map(meters).collect(), &weights)
        .map_err(|_| Error::Spline)?;
    if axis.periodic && !s.is_periodic() {
        return Err(Error::Spline);
    }
    Curve::Spline(s).check().map_err(|_| Error::Spline)?;
    Ok(EdgeSpline::weighted(axis.degree, points, &row, &weights)?)
}

fn patch(records: &Records, id: u32, budget: &mut Budget) -> Result<SurfaceSpline> {
    let Record::Patch {
        axes: [u, v],
        dim,
        net: controls,
    } = get(records, id)?
    else {
        return Err(Error::Spline);
    };
    if u.periodic || v.periodic {
        return Err(Error::Spline);
    }
    let n = u.controls.checked_mul(v.controls).ok_or(Error::Limit)?;
    let Net { points, weights } = net(records, *controls, *dim, n, budget)?;
    let (a, b) = (knots(records, u)?, knots(records, v)?);
    let axes = [
        Basis::new(u.degree, &a).map_err(|_| Error::Spline)?,
        Basis::new(v.degree, &b).map_err(|_| Error::Spline)?,
    ];
    let s = Spline::new(axes, points.iter().map(meters).collect(), &weights)
        .map_err(|_| Error::Spline)?;
    Patch::Spline(s).check().map_err(|_| Error::Spline)?;
    let rows = points
        .chunks_exact(v.controls)
        .map(<[V3]>::to_vec)
        .collect::<Vec<_>>();
    Ok(SurfaceSpline::weighted(
        [u.degree, v.degree],
        &rows,
        &a,
        &b,
        &weights,
    )?)
}

fn unit(v: V3, id: u32) -> Result<Direction> {
    if (v.len() - 1.).abs() > 1e-6 {
        return Err(Error::Geometry(id));
    }
    Ok(Direction::new(v)?)
}

fn radius(r: f64, id: u32) -> Result<f64> {
    if r <= 0. || r > feruscad_kernel::REACH {
        return Err(Error::Geometry(id));
    }
    Ok(r)
}

pub(super) fn curve(
    records: &Records,
    face: u32,
    edge: u32,
    mut id: u32,
    positions: Option<[V3; 2]>,
    budget: &mut Budget,
) -> Result<(EdgeCurve, bool)> {
    let mut reversed = false;
    let mut seen = Vec::new();
    loop {
        if seen.contains(&id) {
            return Err(Error::Cycle(id));
        }
        if seen.len() >= 64 {
            return Err(Error::Limit);
        }
        seen.push(id);
        let error = Error::Curve {
            face,
            edge,
            curve: id,
        };
        let Some(Record::Geometry { kind, forward }) = records.get(&id) else {
            return Err(error);
        };
        reversed ^= !*forward;
        let made = match *kind {
            Geometry::Trim(basis) => {
                id = basis;
                continue;
            }
            Geometry::Line(at, d) => {
                // the kernel keeps only the endpoints of a straight edge
                let direction = unit(d, id)?.vector();
                if !at.is_in_reach()
                    || positions.is_none_or(|ends| {
                        ends.iter().any(|&p| (p - at).cross(direction).len() > GAP)
                    })
                {
                    return Err(error);
                }
                EdgeCurve::Line
            }
            Geometry::Ellipse {
                center,
                normal,
                x,
                major,
                minor,
            } => {
                unit(x, id)?;
                unit(normal, id)?;
                if normal.dot(x).abs() > 1e-6 || !center.is_in_reach() {
                    return Err(error);
                }
                EdgeCurve::Ellipse {
                    center,
                    x: x * radius(major, id)?,
                    y: normal.cross(x) * radius(minor, id)?,
                }
            }
            Geometry::Spline(n) => EdgeCurve::Spline(spline(records, n, budget)?),
            _ => return Err(error),
        };
        return Ok((made, reversed));
    }
}

pub(super) fn surface(
    records: &Records,
    id: u32,
    sense: bool,
    body: &TrimmedBody,
    outlines: &[Vec<EdgeUse>],
    budget: &mut Budget,
) -> Result<TrimmedSurface> {
    let Record::Geometry { kind, forward } = get(records, id)? else {
        return Err(Error::Surface(id));
    };
    let hollow = sense != *forward;
    let axis = |through: V3, d| -> Result<Axis> {
        if !through.is_in_reach() {
            return Err(Error::Geometry(id));
        }
        Ok(Axis {
            through,
            direction: unit(d, id)?,
        })
    };
    let plain = match *kind {
        Geometry::Plane(through, n) if through.is_in_reach() => Surface::Flat {
            through,
            outward: unit(if hollow { n * -1. } else { n }, id)?,
        },
        Geometry::Cylinder(p, d, r) => Surface::Cylinder {
            axis: axis(p, d)?,
            radius: radius(r, id)?,
            hollow,
        },
        Geometry::Cone(p, d, r, slope) if slope.is_finite() && slope != 0. && r >= 0. => {
            Surface::Cone {
                axis: axis(p - d * (r / slope), d * slope.signum())?,
                degrees: feruscad_kernel::trig::atan(slope.abs()).to_degrees(),
                hollow,
            }
        }
        Geometry::Sphere(center, r) if center.is_in_reach() => Surface::Sphere {
            center,
            radius: radius(r, id)?,
            hollow,
        },
        Geometry::Torus(p, d, a, b) => Surface::Torus {
            axis: axis(p, d)?,
            ring_radius: radius(a, id)?,
            tube_radius: radius(b, id)?,
            hollow,
        },
        Geometry::Spline(n) => {
            return Ok(TrimmedSurface::Spline {
                spline: patch(records, n, budget)?,
                outward: !hollow,
            });
        }
        Geometry::Sweep(section, d) => {
            let Record::Geometry {
                kind: Geometry::Spline(n),
                ..
            } = get(records, section)?
            else {
                return Err(Error::Surface(id));
            };
            let profile = EdgeCurve::Spline(spline(records, *n, budget)?);
            // a sloping cut can reach its highest point between two corners
            let reach = budget.reach(body, outlines)?;
            return Ok(TrimmedSurface::Spline {
                spline: SurfaceSpline::pulled(&profile, unit(d, id)?, &reach)?,
                outward: !hollow,
            });
        }
        _ => return Err(Error::Surface(id)),
    };
    Ok(TrimmedSurface::Plain(plain))
}
