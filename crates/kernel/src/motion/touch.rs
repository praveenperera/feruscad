//! The nearest points of two triangles

use crate::gap::along_segment;
use crate::vector::V3;

/// The nearest points of two triangles
#[derive(Clone, Copy)]
pub(crate) struct Touch {
    pub(crate) gap: f64,
    pub(crate) on_a: V3,
    pub(crate) on_b: V3,
}

/// An edge from its start
#[derive(Clone, Copy)]
struct Edge {
    from: V3,
    along: V3,
    /// Its squared length
    long2: f64,
}

/// A triangle with what each of its distances needs
struct Facet {
    edges: [Edge; 3],
    /// Square to it
    across: V3,
    /// The squared length of `across`
    wide2: f64,
}

/// The nearest points so far, with the square of their gap
struct Nearest {
    on_a: V3,
    on_b: V3,
    gap2: f64,
}

/// Whether the root of the first square is less than that of the second one, as both are rounded.
/// Nearly equal squares can have the same root, and all others tell it without one
#[inline]
fn has_less_root(one: f64, two: f64) -> bool {
    one < two && (one < two * (1.0 - 1e-14) || one.sqrt() < two.sqrt())
}

/// Square to a triangle, and as long as twice its area
#[inline]
pub(crate) fn square_to(p: [V3; 3]) -> V3 {
    (p[1] - p[0]).cross(p[2] - p[0])
}

impl Touch {
    /// The nearest points, or a shared point with a gap of 0 if the triangles cross
    pub(crate) fn of(p: [V3; 3], q: [V3; 3]) -> Self {
        let (one, two) = (Facet::of(p), Facet::of(q));
        if let Some(x) = one.crossing(&two).or_else(|| two.crossing(&one)) {
            return Self {
                gap: 0.0,
                on_a: x,
                on_b: x,
            };
        }
        let mut best = Nearest {
            on_a: p[0],
            on_b: q[0],
            gap2: f64::INFINITY,
        };
        for i in 0..3 {
            best.add(p[i], two.nearest_to(p[i]));
            best.add(one.nearest_to(q[i]), q[i]);
            for edge in two.edges {
                let (a, b) = between(one.edges[i], edge);
                best.add(a, b);
            }
        }
        Self {
            gap: best.gap2.sqrt(),
            on_a: best.on_a,
            on_b: best.on_b,
        }
    }
}

impl Nearest {
    #[inline]
    fn add(&mut self, on_a: V3, on_b: V3) {
        let off = on_a - on_b;
        let gap2 = off.dot(off);
        if has_less_root(gap2, self.gap2) {
            *self = Self { on_a, on_b, gap2 };
        }
    }
}

impl Edge {
    #[inline]
    fn between(from: V3, to: V3) -> Self {
        let along = to - from;
        Self {
            from,
            along,
            long2: along.dot(along),
        }
    }
}

impl Facet {
    #[inline]
    fn of(t @ [a, b, c]: [V3; 3]) -> Self {
        let across = square_to(t);
        Self {
            edges: [
                Edge::between(a, b),
                Edge::between(b, c),
                Edge::between(c, a),
            ],
            across,
            wide2: across.dot(across),
        }
    }

    /// Where an edge of this one goes through the other one
    #[inline]
    fn crossing(&self, other: &Self) -> Option<V3> {
        let [a, b, c] = &self.edges;
        let height = |e: &Edge| (e.from - other.edges[0].from).dot(other.across);
        let [i, j, k] = [height(a), height(b), height(c)];
        // most triangles are all on one side
        if (i > 0.0) == (j > 0.0) && (j > 0.0) == (k > 0.0) {
            return None;
        }
        [(a, i, j), (b, j, k), (c, k, i)]
            .into_iter()
            .filter(|&(_, here, there)| (here > 0.0) != (there > 0.0))
            .map(|(e, here, there)| e.from + e.along * (here / (here - there)))
            .find(|&x| other.is_under(x))
    }

    /// Whether it is straight above or below a point
    #[inline]
    fn is_under(&self, x: V3) -> bool {
        let is_past = |e: &Edge| self.across.dot(e.along.cross(x - e.from)) < 0.0;
        !self.edges.iter().any(is_past)
    }

    /// Its point nearest to `p`
    #[inline]
    fn nearest_to(&self, p: V3) -> V3 {
        let first = self.edges[0].from;
        if self.wide2 > 0.0 && self.is_under(p) {
            return p - self.across * ((p - first).dot(self.across) / self.wide2);
        }
        // keep the first witness on ties, including ties after the square root
        let mut best = first;
        let mut gap2 = (first - p).dot(first - p);
        for e in &self.edges {
            let on = e.from + along_segment(p - e.from, e.along);
            let next2 = (on - p).dot(on - p);
            if has_less_root(next2, gap2) {
                best = on;
                gap2 = next2;
            }
        }
        best
    }
}

/// The nearest points of two edges, either of which may be a point
#[inline]
fn between(one: Edge, two: Edge) -> (V3, V3) {
    let (u, v, w) = (one.along, two.along, one.from - two.from);
    let (uu, vv, uv) = (one.long2, two.long2, u.dot(v));
    let (uw, vw) = (u.dot(w), v.dot(w));
    let wide = uu * vv - uv * uv;
    let s = if wide > 1e-14 * uu * vv {
        ((uv * vw - vv * uw) / wide).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let t = if vv > 0.0 {
        ((uv * s + vw) / vv).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let s = if uu > 0.0 {
        ((uv * t - uw) / uu).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (one.from + u * s, two.from + v * t)
}

#[cfg(test)]
mod tests {
    use super::{Edge, Touch, along_segment, between, square_to};
    use crate::vector::{ORIGIN, V3, v3};

    fn bits(p: V3) -> [u64; 3] {
        [p.x, p.y, p.z].map(f64::to_bits)
    }

    /// The same as [`Touch::of`] with every distance on its own and nothing left out
    fn plainly(p: [V3; 3], q: [V3; 3]) -> Touch {
        let is_over = |x: V3, t: [V3; 3], n: V3| {
            (0..3).all(|e| n.dot((t[(e + 1) % 3] - t[e]).cross(x - t[e])) >= 0.0)
        };
        let crossing = |p: [V3; 3], q: [V3; 3]| {
            let n = square_to(q);
            let h = p.map(|x| (x - q[0]).dot(n));
            (0..3)
                .map(|i| (i, (i + 1) % 3))
                .filter(|&(i, j)| (h[i] > 0.0) != (h[j] > 0.0))
                .map(|(i, j)| p[i] + (p[j] - p[i]) * (h[i] / (h[i] - h[j])))
                .find(|&x| is_over(x, q, n))
        };
        let nearest = |x: V3, t: [V3; 3]| {
            let n = square_to(t);
            if n.dot(n) > 0.0 && is_over(x, t, n) {
                return x - n * ((x - t[0]).dot(n) / n.dot(n));
            }
            (0..3)
                .map(|e| t[e] + along_segment(x - t[e], t[(e + 1) % 3] - t[e]))
                .fold(t[0], |best, on| {
                    if (on - x).len() < (best - x).len() {
                        on
                    } else {
                        best
                    }
                })
        };
        if let Some(x) = crossing(p, q).or_else(|| crossing(q, p)) {
            return Touch {
                gap: 0.0,
                on_a: x,
                on_b: x,
            };
        }
        let all = (0..3).flat_map(|i| {
            let edges = (0..3).map(move |k| {
                let one = Edge::between(p[i], p[(i + 1) % 3]);
                between(one, Edge::between(q[k], q[(k + 1) % 3]))
            });
            [(p[i], nearest(p[i], q)), (nearest(q[i], p), q[i])]
                .into_iter()
                .chain(edges)
        });
        let start = Touch {
            gap: f64::INFINITY,
            on_a: p[0],
            on_b: q[0],
        };
        all.fold(start, |best, (on_a, on_b)| {
            let gap = (on_a - on_b).len();
            if gap < best.gap {
                Touch { gap, on_a, on_b }
            } else {
                best
            }
        })
    }

    #[test]
    fn no_shortcut_moves_the_nearest_points() {
        // coordinates on a coarse grid give many ties, edges in line and triangles without an area
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |coarse: bool| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            if coarse {
                f64::from(u8::try_from(seed >> 61).unwrap()) - 3.0
            } else {
                f64::from(u32::try_from(seed >> 32).unwrap()) / f64::from(u32::MAX) * 7.0 - 3.0
            }
        };
        let (mut crossed, mut apart) = (0, 0);
        for round in 0..40_000 {
            let coarse = round % 2 == 0;
            let mut corner = |lift: f64| v3(next(coarse), next(coarse), next(coarse) * lift);
            let lift = if round % 3 == 0 { 0.0 } else { 1.0 };
            let p = [corner(lift), corner(lift), corner(lift)];
            let up = v3(0.0, 0.0, if round % 5 == 0 { 0.5 } else { 0.0 });
            let q = [corner(lift) + up, corner(lift) + up, corner(1.0)];
            let (quick, plain) = (Touch::of(p, q), plainly(p, q));
            assert_eq!(quick.gap.to_bits(), plain.gap.to_bits(), "{p:?} {q:?}");
            assert_eq!(bits(quick.on_a), bits(plain.on_a), "{p:?} {q:?}");
            assert_eq!(bits(quick.on_b), bits(plain.on_b), "{p:?} {q:?}");
            if quick.gap == 0.0 {
                crossed += 1;
            } else {
                apart += 1;
            }
        }
        assert!(crossed > 1000 && apart > 1000, "{crossed} and {apart}");
    }

    #[test]
    fn projection_preserves_the_segment_witness() {
        let points = [
            ORIGIN,
            v3(-0.0, -0.0, -0.0),
            v3(1.0, -2.0, 0.5),
            v3(-3.0, 2.0, -1.0),
            v3(1000.0, 0.0, 1e-9),
        ];
        for a in points {
            for b in points {
                for p in points {
                    let on = a + along_segment(p - a, b - a);
                    let (_, expected) = between(Edge::between(p, p), Edge::between(a, b));
                    for (x, y) in [(on.x, expected.x), (on.y, expected.y), (on.z, expected.z)] {
                        assert_eq!(x.to_bits(), y.to_bits());
                    }
                }
            }
        }
        let p = v3(1.0, -2.0, 0.0);
        let touch = Touch::of([p; 3], [ORIGIN, v3(4.0, 0.0, 0.0), ORIGIN]);
        assert_eq!(touch.gap, 2.0);
        assert_eq!(touch.on_a, p);
        assert_eq!(touch.on_b, v3(1.0, 0.0, 0.0));
    }
}
