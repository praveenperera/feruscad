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

/// Square to a triangle, and as long as twice its area
#[inline]
pub(crate) fn square_to(p: [V3; 3]) -> V3 {
    (p[1] - p[0]).cross(p[2] - p[0])
}

impl Touch {
    /// The nearest points, or a shared point with a gap of 0 if the triangles cross
    pub(crate) fn of(p: [V3; 3], q: [V3; 3]) -> Self {
        let (across_p, across_q) = (square_to(p), square_to(q));
        if let Some(x) = crossing(p, q, across_q).or_else(|| crossing(q, p, across_p)) {
            return Self {
                gap: 0.0,
                on_a: x,
                on_b: x,
            };
        }
        let mut best = Self {
            gap: f64::INFINITY,
            on_a: p[0],
            on_b: q[0],
        };
        for i in 0..3 {
            best = best
                .nearer(p[i], on_triangle(p[i], q, across_q))
                .nearer(on_triangle(q[i], p, across_p), q[i]);
            for k in 0..3 {
                let (a, b) = between([p[i], p[(i + 1) % 3]], [q[k], q[(k + 1) % 3]]);
                best = best.nearer(a, b);
            }
        }
        best
    }

    fn nearer(self, on_a: V3, on_b: V3) -> Self {
        let gap = (on_a - on_b).len();
        if gap < self.gap {
            Self { gap, on_a, on_b }
        } else {
            self
        }
    }
}

/// Where an edge of `p` goes through `q`, with the normal `n`
fn crossing(p: [V3; 3], q: [V3; 3], n: V3) -> Option<V3> {
    let h = p.map(|x| (x - q[0]).dot(n));
    (0..3)
        .map(|i| (i, (i + 1) % 3))
        .filter(|&(i, j)| (h[i] > 0.0) != (h[j] > 0.0))
        .map(|(i, j)| p[i] + (p[j] - p[i]) * (h[i] / (h[i] - h[j])))
        .find(|&x| is_over(x, q, n))
}

/// Whether a point is straight above or below a triangle with the normal `n`
fn is_over(x: V3, q: [V3; 3], n: V3) -> bool {
    let is_beside = |e: usize| n.dot((q[(e + 1) % 3] - q[e]).cross(x - q[e])) < 0.0;
    !(0..3).any(is_beside)
}

/// The point of a triangle with the normal `n` nearest to `p`
fn on_triangle(p: V3, q: [V3; 3], n: V3) -> V3 {
    if n.dot(n) > 0.0 && is_over(p, q, n) {
        return p - n * ((p - q[0]).dot(n) / n.dot(n));
    }
    // keep the first witness on ties, including ties after the square root
    let mut best = q[0];
    let mut distance = (best - p).len();
    for [a, b] in [[q[0], q[1]], [q[1], q[2]], [q[2], q[0]]] {
        let on = a + along_segment(p - a, b - a);
        let gap = (on - p).len();
        if gap < distance {
            best = on;
            distance = gap;
        }
    }
    best
}

/// The nearest points of two segments, either of which may be a point
fn between([a, b]: [V3; 2], [c, d]: [V3; 2]) -> (V3, V3) {
    let (u, v, w) = (b - a, d - c, a - c);
    let (uu, vv, uv) = (u.dot(u), v.dot(v), u.dot(v));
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
    (a + u * s, c + v * t)
}

#[cfg(test)]
mod tests {
    use super::{Touch, along_segment, between};
    use crate::vector::{ORIGIN, v3};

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
                    let (_, expected) = between([p, p], [a, b]);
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
