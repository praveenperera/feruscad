//! Stationary contact with a supporting coordinate plane

use super::{
    I, LIMIT, Vector,
    exact::{contains_projection, overlap, projected, units},
    in_reach, sub,
};
use num_bigint::BigInt;

/// The actual facets of a part at the claimed pose, in mm
pub type Surface = Vec<[[f64; 3]; 3]>;

/// A point on a specific triangle, expressed in barycentric coordinates
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    /// Zero-based index in the corresponding surface
    pub triangle: usize,
    /// Nonnegative weights with exact sum one
    pub weights: [f64; 3],
    /// Approximate coordinates in mm, enclosed by the computed intervals
    pub point: [f64; 3],
}

/// Zero-based corner index on one of the two selected triangles
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    /// A vertex of the first surface
    First(usize),
    /// A vertex of the second surface
    Second(usize),
}

/// Evidence of proximity for the two placed surfaces
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ContactWitness {
    /// Indices of parallel facets with overlapping projections
    Facets([usize; 2]),
    /// One point per surface for a positive gap
    Points([Witness; 2]),
    /// A vertex whose projection lies on the opposite level facet
    Vertex {
        /// Triangle indices in surface order
        triangles: [usize; 2],
        /// The selected vertex on one triangle
        corner: Corner,
    },
}

/// Nonpenetration and a maximum gap at one fixed pose
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contact {
    /// Both placed meshes in mm
    pub surfaces: [Surface; 2],
    /// Maximum distance between the witnessed points in mm
    pub target_gap: f64,
    /// Coordinate perpendicular to the supporting plane
    pub axis: usize,
    /// Evidence for the upper gap bound
    pub witnesses: ContactWitness,
}

impl Witness {
    /// Computes candidate coordinates for verification
    pub fn new(triangle: usize, weights: [f64; 3], corners: [[f64; 3]; 3]) -> Self {
        let point = std::array::from_fn(|i| (0..3).map(|j| weights[j] * corners[j][i]).sum());
        Self {
            triangle,
            weights,
            point,
        }
    }

    fn checked(&self, surface: &Surface) -> Option<Vector> {
        let corners = *surface.get(self.triangle)?;
        if !corners.into_iter().all(in_reach)
            || !self.weights.iter().all(|w| (0.0..=1.0).contains(w))
        {
            return None;
        }
        let [a, b, c] = self.weights.map(units);
        if a + b + c != units(1.) {
            return None;
        }
        let mut result = [I::ZERO; 3];
        for (p, w) in corners.into_iter().zip(self.weights) {
            for i in 0..3 {
                result[i] = result[i] + I::of(p[i]) * I::of(w);
            }
        }
        result
            .iter()
            .zip(self.point)
            .all(|(bound, p)| (bound.0..=bound.1).contains(&p))
            .then_some(result)
    }

    // each product is in squared binary64 units because both factors were scaled
    fn coordinate(&self, surface: &Surface, axis: usize) -> BigInt {
        surface[self.triangle]
            .iter()
            .zip(self.weights)
            .map(|(p, w)| units(p[axis]) * units(w))
            .sum()
    }
}

impl ContactWitness {
    /// Checks proximity alone, without establishing nonpenetration
    pub fn within(&self, [a, b]: &[Surface; 2], axis: usize, gap: f64) -> bool {
        if axis >= 3 || !(0.0..=LIMIT).contains(&gap) {
            return false;
        }
        let level = |t: [[f64; 3]; 3]| t.iter().all(|&v| in_reach(v) && v[axis] == t[0][axis]);
        // at a shared projection only the axial distance remains, even if the
        // projected point has no exact binary64 barycentric coordinates
        let close = |x: f64, y: f64| units(x.max(y)) - units(x.min(y)) <= units(gap);
        match self {
            Self::Points([wa, wb]) => {
                let (Some(p), Some(q)) = (wa.checked(a), wb.checked(b)) else {
                    return false;
                };
                let I(lo, hi) = I::norm(sub(p, q));
                if gap == 0. || lo > gap {
                    return false;
                }
                if hi <= gap {
                    return true;
                }
                // refine a straddling interval to the exact squared distance at the limit
                let distance = (0..3)
                    .map(|k| {
                        let d = wa.coordinate(a, k) - wb.coordinate(b, k);
                        &d * &d
                    })
                    .sum::<BigInt>();
                let limit = units(gap) * units(1.);
                distance <= &limit * &limit
            }
            Self::Facets([i, j]) => {
                let (Some(&p), Some(&q)) = (a.get(*i), b.get(*j)) else {
                    return false;
                };
                level(p)
                    && level(q)
                    && close(p[0][axis], q[0][axis])
                    && overlap(projected(p, axis), projected(q, axis))
            }
            Self::Vertex {
                triangles: [i, j],
                corner,
            } => {
                let (Some(p), Some(q)) = (a.get(*i), b.get(*j)) else {
                    return false;
                };
                let (vertex, facet) = match *corner {
                    Corner::First(k) => (p.get(k), *q),
                    Corner::Second(k) => (q.get(k), *p),
                };
                vertex.is_some_and(|&v| {
                    in_reach(v)
                        && level(facet)
                        && close(v[axis], facet[0][axis])
                        && contains_projection(facet, v, axis)
                })
            }
        }
    }
}

/// Checks the support plane exactly and bounds the distance of the real surface points
pub fn verify_contact(c: &Contact) -> bool {
    if !c.witnesses.within(&c.surfaces, c.axis, c.target_gap)
        || !c.surfaces.iter().flatten().flatten().copied().all(in_reach)
    {
        return false;
    }
    let [a, b] = &c.surfaces;
    let apart = |a: &Surface, b: &Surface| {
        let top = a
            .iter()
            .flatten()
            .map(|v| v[c.axis])
            .fold(f64::NEG_INFINITY, f64::max);
        b.iter().flatten().all(|v| v[c.axis] >= top)
    };
    apart(a, b) || apart(b, a)
}
