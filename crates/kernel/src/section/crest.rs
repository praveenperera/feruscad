//! The widest part of a ball or ring still present between the boundaries of a face

use crate::budget::{Limit, step};
use crate::ids::Side;
use crate::solid::Solid;
use crate::surface::Surface;
use crate::tolerance::LEVEL;
use crate::vector::{V2, V3, v2};

/// The part of a side between two planes through the axis, seen from the center
#[derive(Clone, Copy)]
struct Span {
    low: f64,
    high: f64,
}

impl Span {
    fn between(a: f64, b: f64) -> Self {
        Self {
            low: a.min(b),
            high: a.max(b),
        }
    }

    fn within(self, other: Self) -> Option<Self> {
        let low = self.low.max(other.low);
        let high = self.high.min(other.high);
        (high > low + 1e-12).then_some(Self { low, high })
    }
}

/// The part of the side that still lies short of the equator, going up or down
fn short_of([a, b]: [V2; 2], sign: f64) -> Option<Span> {
    match (sign * a.y > 0.0, sign * b.y > 0.0) {
        (true, true) => Some(Span::between(a.x, b.x)),
        (false, false) => None,
        (keep_a, _) => {
            let cross = a.x + (b.x - a.x) * a.y / (a.y - b.y);
            Some(Span::between(if keep_a { a.x } else { b.x }, cross))
        }
    }
}

impl Solid {
    /// Height of the crest or the first level rim on the way there, relative to the center
    ///
    /// Looking from the center at a tangent plane turns meridians into vertical lines.
    /// Follow the whole span of the cast edge through adjacent triangles to height zero.
    /// A cut can interrupt that walk even when both faces of the cast edge are round
    pub(super) fn crest_height(
        &self,
        side: Side,
        surface: Surface,
        center: V3,
        up: V3,
    ) -> Result<Option<f64>, Limit> {
        let middle = (self.corner(side) + self.corner(side.after())) * 0.5 - center;
        let across = up.cross(middle).unit();
        let radial = across.cross(up);
        let project = |h: Side| {
            let d = self.corner(h) - center;
            let depth = d.dot(radial);
            (depth > 0.0).then(|| v2(d.dot(across), d.dot(up)) * (1.0 / depth))
        };
        let ends = |h: Side| Some([project(h)?, project(h.after())?]);
        let Some(start) = ends(side) else {
            return Ok(None);
        };
        let mut pending = Vec::new();
        // the face to the left of the cast edge runs up, its mate runs down
        for (h, sign) in [(side, -1.0), (self.pair()[side], 1.0)] {
            if let Some(span) = short_of(start, sign) {
                pending.push((h, span, sign));
            }
        }
        let mut rim = None;
        let mut reached = pending.is_empty();
        let mut left = self.triangle_count();
        while let Some((h, span, sign)) = pending.pop() {
            step(1)?;
            if left == 0 {
                return Ok(None);
            }
            left -= 1;
            let face = self.face_numbers()[h.triangle()];
            let other = self.surface(face).unwrap_or(Surface::Free);
            if !surface.is_flush_with(other) {
                let Surface::Flat { through, outward } = other else {
                    return Ok(None);
                };
                let height = (through - center).dot(up);
                if outward.vector().cross(up).len() > 1e-9
                    || rim.is_some_and(|z: f64| (height - z).abs() > LEVEL)
                {
                    return Ok(None);
                }
                rim = Some(height);
                continue;
            }
            // split at the third vertex so even a cut narrower than one facet counts
            for exit in [h.after(), h.before()] {
                let Some(edge) = ends(exit) else {
                    return Ok(None);
                };
                let Some(part) = span.within(Span::between(edge[0].x, edge[1].x)) else {
                    continue;
                };
                let next = short_of(edge, sign).and_then(|s| part.within(s));
                if let Some(next) = next {
                    pending.push((self.pair()[exit], next, sign));
                }
                if next.is_none_or(|s| s.low > part.low + 1e-12 || s.high < part.high - 1e-12) {
                    reached = true;
                }
            }
        }
        Ok(match rim {
            Some(z) if reached && z.abs() > LEVEL => None,
            Some(z) => Some(z),
            None if reached => Some(0.0),
            None => None,
        })
    }
}
