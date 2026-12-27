//! The boundary of a solid in one level cut, near a disc

use feruscad_kernel::{ShapeError, Triangle, V2, V3, check_budget, v2};

use super::profile::ContactKey;

/// Faces leaning less than 45 degrees from level are floors or roofs, not walls
const FLOOR_RISE: f64 = 0.7072;

/// Directions that are this close to opposite, as a sine, count as half a turn apart
const HALF_TURN: f64 = 1e-12;

/// Squares of distances that differ by less than this share are the same
const SAME_FAR: f64 = 1e-12;

/// A place closer to the boundary than this, in mm, has no side of it that rounding cannot turn
const ON_BOUNDARY: f64 = 1e-9;

/// A face projected into the tracking plane's `(x, y, s)` frame, with exact mesh adjacency
#[derive(Clone, Copy, Debug)]
pub(super) struct Tri {
    pub(super) face: Triangle,
    pub(super) sheet: u32,
    pub(super) p: [(V2, f64); 3],
    /// Adjacent solid triangle across half-edge `k -> (k + 1) % 3`
    pub(super) nbr: [Triangle; 3],
    pub(super) z_lo: f64,
    pub(super) z_hi: f64,
    /// Unit face normal along the cut normal (`face_n.dot(plane_n) / |face_n|`)
    pub(super) nz: f64,
}

/// One oriented 2D boundary segment of a cut (solid material always lies on the left of `a -> b`),
/// carrying its exact solid face ID, coplanar sheet ID, and loop neighbors
#[derive(Clone, Copy, Debug)]
pub(super) struct Seg {
    pub(super) face: Triangle,
    pub(super) sheet: u32,
    pub(super) prev_face: Triangle,
    pub(super) next_face: Triangle,
    pub(super) a: V2,
    pub(super) b: V2,
    pub(super) va: V2,
    pub(super) vb: V2,
    pub(super) nz: f64,
}

/// The region in which a local mesh or its cut has every boundary contact
#[derive(Clone, Copy, Default)]
pub(super) enum Coverage {
    #[default]
    Empty,
    Local {
        at: V3,
        reach: f64,
    },
    Whole,
}

impl Coverage {
    pub(super) fn covers(self, point: V3, radius: f64) -> bool {
        match self {
            Self::Empty => false,
            Self::Whole => true,
            Self::Local { at, reach } => (point - at).len() + radius <= reach - 1e-6,
        }
    }
}

/// Contact equilibrium summary from [`pull`]
#[derive(Clone, Copy, Debug)]
pub(super) struct PullInfo {
    pub(super) g: V2,
    pub(super) across: V2,
    pub(super) contacts: ContactKey,
    pub(super) pair: Option<(usize, usize)>,
    pub(super) count: usize,
    pub(super) enclosed: bool,
}

/// The side of the boundary that a place lies on
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Material,
    Air,
    /// On the boundary, or where two loops touch, so the whole solid has to tell
    Open,
}

/// How far a place in a cut is from the nearest boundary, and on which side of it
#[derive(Clone, Copy, Debug)]
pub(super) struct Clearance {
    pub(super) radius: f64,
    pub(super) side: Side,
}

impl Clearance {
    /// Looks at the nearest edges only, as every loop has its material to the left
    ///
    /// It is right for a cut that has every edge at least as near as those
    pub(super) fn of(segs: &[Seg], p: V2) -> Self {
        let mut best = f64::INFINITY;
        let (mut left, mut right): (Option<&Seg>, Option<&Seg>) = (None, None);
        let mut count = 0usize;
        for seg in segs {
            let far = dist_sq(p, seg.a, seg.b);
            if far > best * (1.0 + SAME_FAR) {
                continue;
            }
            if far < best * (1.0 - SAME_FAR) {
                (left, right, count) = (None, None, 0);
            }
            best = best.min(far);
            count += 1;
            let is_left = (seg.b - seg.a).cross(p - seg.a) > 0.0;
            if is_left {
                left = Some(seg);
            } else {
                right = Some(seg);
            }
        }
        let radius = best.sqrt();
        let side = match (left, right) {
            _ if radius < ON_BOUNDARY => Side::Open,
            (Some(_), None) => Side::Material,
            (None, Some(_)) => Side::Air,
            (Some(one), Some(two)) if count == 2 => Self::at_corner(one, two),
            _ => Side::Open,
        };
        Self { radius, side }
    }

    /// The side of a place whose nearest edges meet in one corner and disagree
    fn at_corner(one: &Seg, two: &Seg) -> Side {
        let (into, out) = if one.b == two.a {
            (one, two)
        } else if two.b == one.a {
            (two, one)
        } else {
            return Side::Open;
        };
        // material fills less than half a turn where the way around turns left
        if (into.b - into.a).cross(out.b - out.a) > 0.0 {
            Side::Air
        } else {
            Side::Material
        }
    }
}

fn ordered_u32(a: u32, b: u32) -> ContactKey {
    if a <= b { [a, b] } else { [b, a] }
}

/// Closest point to `p` on segment `a..b`
pub(super) fn near(p: V2, a: V2, b: V2) -> V2 {
    let d = b - a;
    let l = d.dot(d);
    let t = (p - a).dot(d);
    // edges that share a corner give the very same place there
    if t <= 0.0 {
        a
    } else if t >= l {
        b
    } else {
        a + d * (t / l)
    }
}

/// Squared distance from `p` to segment `a..b`
pub(super) fn dist_sq(p: V2, a: V2, b: V2) -> f64 {
    let q = near(p, a, b);
    let d = p - q;
    d.dot(d)
}

/// Distance `t > 0` where ray `origin + dir * t` crosses segment `a..b`
pub(super) fn ray_segment_hit(origin: V2, dir: V2, a: V2, b: V2) -> Option<f64> {
    let e = b - a;
    let denom = dir.cross(e);
    if denom.abs() <= 1e-12 {
        return None;
    }
    let diff = a - origin;
    let t = diff.cross(e) / denom;
    let u = diff.cross(dir) / denom;
    (t > 1e-9 && (-1e-7..=1.0 + 1e-7).contains(&u)).then_some(t)
}

/// Whether 2D point `p` lies inside or within `margin` of triangle `(a, b, c)`
pub(super) fn point_near_tri_2d(p: V2, a: V2, b: V2, c: V2, margin: f64) -> bool {
    let s0 = (b - a).cross(p - a);
    let s1 = (c - b).cross(p - b);
    let s2 = (a - c).cross(p - c);
    let inside = (s0 >= -1e-12 && s1 >= -1e-12 && s2 >= -1e-12)
        || (s0 <= 1e-12 && s1 <= 1e-12 && s2 <= 1e-12);
    if inside {
        return true;
    }
    let m2 = margin * margin;
    dist_sq(p, a, b) <= m2 || dist_sq(p, b, c) <= m2 || dist_sq(p, c, a) <= m2
}

pub(super) fn radius(segs: &[Seg], c: V2) -> f64 {
    let best_sq = segs
        .iter()
        .map(|g| dist_sq(c, g.a, g.b))
        .fold(f64::INFINITY, f64::min);
    if best_sq.is_finite() {
        best_sq.sqrt()
    } else {
        f64::INFINITY
    }
}

/// Shortest vector in the convex hull of unit contact directions, its opposing axis, and the
/// boundary ownership of the contacts holding the disc
pub(super) fn pull(segs: &[Seg], c: V2, r: f64, slack: f64) -> Result<PullInfo, ShapeError> {
    let mut stack = [(v2(0.0, 0.0), 0usize); 32];
    let mut n_u = 0usize;
    let mut extra: Vec<(V2, usize)> = Vec::new();
    let mut first = (f64::INFINITY, v2(1.0, 0.0), 0usize);
    let limit_sq = (r + slack) * (r + slack);
    for (idx, g) in segs.iter().enumerate() {
        if !extra.is_empty() {
            check_budget()?;
        }
        let q = near(c, g.a, g.b);
        let diff = c - q;
        let d2 = diff.dot(diff);
        if d2 <= limit_sq && d2 > 0.0 {
            let d = d2.sqrt();
            let k = diff * (1.0 / d);
            if d < first.0 {
                first = (d, k, idx);
            }
            let seen = stack[..n_u].iter().any(|w| w.0.dot(k) > 1.0 - 1e-12)
                || extra.iter().any(|w| w.0.dot(k) > 1.0 - 1e-12);
            if !seen {
                if n_u < stack.len() {
                    stack[n_u] = (k, idx);
                    n_u += 1;
                } else {
                    extra.push((k, idx));
                }
            }
        }
    }
    let u: &[(V2, usize)] = if extra.is_empty() {
        &stack[..n_u]
    } else {
        extra.extend_from_slice(&stack[..n_u]);
        &extra
    };
    let mut best = first.1;
    let mut across = first.1;
    let mut pair: Option<(usize, usize)> = None;
    let mut enclosed = u.len() > 2;
    for i in 0..u.len() {
        if u.len() > stack.len() {
            check_budget()?;
        }
        // the contacts surround the center if none has an empty half turn after it
        enclosed = enclosed && u.iter().any(|&(b, _)| u[i].0.cross(b) > HALF_TURN);
        for j in 0..i {
            let q = near(v2(0.0, 0.0), u[i].0, u[j].0);
            if q.len() < best.len() {
                best = q;
                pair = Some((u[i].1, u[j].1));
                let d = u[i].0 - u[j].0;
                let dl = d.len();
                if dl > 0.0 {
                    across = d * (1.0 / dl);
                }
            }
        }
    }
    if enclosed {
        best = v2(0.0, 0.0);
    }
    let contacts = match pair {
        Some((i, j)) => ordered_u32(segs[i].sheet, segs[j].sheet),
        None if !segs.is_empty() && first.0.is_finite() => {
            let sh = segs[first.2].sheet;
            [sh, sh]
        }
        None => [u32::MAX, u32::MAX],
    };
    Ok(PullInfo {
        g: best,
        across,
        contacts,
        pair,
        count: u.len(),
        enclosed,
    })
}

/// Whether a disc is held between opposing floor/roof faces leaning less than 45 degrees from
/// level (one facing up, one facing down, with opposite horizontal contact directions)
pub(super) fn is_floor_disc(segs: &[Seg], c: V2, r: f64) -> bool {
    let limit_sq = (r * 1.03 + 1e-6) * (r * 1.03 + 1e-6);
    let mut up = [v2(0.0, 0.0); 16];
    let mut n_up = 0usize;
    let mut down = [v2(0.0, 0.0); 16];
    let mut n_down = 0usize;
    for g in segs {
        let q = near(c, g.a, g.b);
        let diff = c - q;
        let d2 = diff.dot(diff);
        if d2 <= limit_sq && d2 > 0.0 {
            let u = diff * (1.0 / d2.sqrt());
            if g.nz > FLOOR_RISE {
                if down[..n_down]
                    .iter()
                    .any(|d| u.dot(*d) <= -0.965_925_826_289_068_3)
                {
                    return true;
                }
                if n_up < up.len() {
                    up[n_up] = u;
                    n_up += 1;
                }
            } else if g.nz < -FLOOR_RISE {
                if up[..n_up]
                    .iter()
                    .any(|up_u| up_u.dot(u) <= -0.965_925_826_289_068_3)
                {
                    return true;
                }
                if n_down < down.len() {
                    down[n_down] = u;
                    n_down += 1;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::{BoxPosition, ORIGIN, block, v3};

    use super::*;

    /// The edges of an outline that has its material to the left
    fn edges(corners: &[(f64, f64)]) -> Vec<Seg> {
        let solid = block(v3(1.0, 1.0, 1.0), BoxPosition::Corner(ORIGIN)).unwrap();
        let face = solid.triangles().next().unwrap();
        let still = v2(0.0, 0.0);
        (0..corners.len())
            .map(|i| {
                let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
                Seg {
                    face,
                    sheet: 0,
                    prev_face: face,
                    next_face: face,
                    a: v2(a.0, a.1),
                    b: v2(b.0, b.1),
                    va: still,
                    vb: still,
                    nz: 0.0,
                }
            })
            .collect()
    }

    #[test]
    fn the_nearest_edges_tell_the_side_of_a_place() {
        // an L whose inner corner is at (1, 1)
        let l = edges(&[
            (0.0, 0.0),
            (3.0, 0.0),
            (3.0, 1.0),
            (1.0, 1.0),
            (1.0, 3.0),
            (0.0, 3.0),
        ]);
        let diagonal = 0.5_f64.sqrt();
        for (x, y, radius, side) in [
            (2.0, 0.4, 0.4, Side::Material),
            (2.0, 1.5, 0.5, Side::Air),
            // nearest to a corner that sticks out
            (-0.5, -0.5, diagonal, Side::Air),
            (3.5, 1.5, diagonal, Side::Air),
            // nearest to the inner corner
            (0.75, 0.75, 0.125_f64.sqrt(), Side::Material),
            // on an edge
            (2.0, 0.0, 0.0, Side::Open),
        ] {
            let found = Clearance::of(&l, v2(x, y));
            assert!((found.radius - radius).abs() < 1e-12, "{x} {y}: {found:?}");
            assert_eq!(found.side, side, "{x} {y}");
        }
        assert_eq!(Clearance::of(&[], v2(0.0, 0.0)).side, Side::Open);
    }
}
