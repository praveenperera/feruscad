//! Whether two faces cover some of the same place, by all of their facets

use feruscad_kernel::{Face, Solid, V3};

/// How far a facet may lie from the face that it came from, in mm. The same circle can have other
/// facets in another size, and both follow it within 0.01 mm
pub(super) const OFF: f64 = 0.02;

/// Faces that share no more than a strip this narrow only touch, in mm
const THIN: f64 = 1e-4;

/// A triangle of a face with the box around it
#[derive(Clone, Copy)]
pub(super) struct Facet {
    corners: [V3; 3],
    low: V3,
    high: V3,
}

impl Facet {
    fn new(corners: [V3; 3]) -> Self {
        let [a, b, c] = corners;
        Self {
            corners,
            low: a.low(b).low(c),
            high: a.high(b).high(c),
        }
    }

    /// All triangles of a face
    pub(super) fn all_of(solid: &Solid, face: &Face) -> Vec<Self> {
        let all = face.triangles().iter();
        all.map(|&t| Self::new(solid.triangle(t))).collect()
    }

    pub(super) fn middle(&self) -> V3 {
        let [a, b, c] = self.corners;
        (a + b + c) * (1.0 / 3.0)
    }

    /// Its direction, as long as twice its area
    fn normal(&self) -> V3 {
        let [a, b, c] = self.corners;
        (b - a).cross(c - a)
    }

    fn is_near(&self, other: &Self) -> bool {
        is_near([self.low, self.high], [other.low, other.high])
    }

    /// The outline of what both cover, and its area. The smaller one is cut to the outline of the
    /// larger one, whose direction is the surer one. None where they are not on one surface
    fn common(&self, other: &Self) -> Option<(Vec<V3>, f64)> {
        let (wide, small) = if self.normal().len() < other.normal().len() {
            (other, self)
        } else {
            (self, other)
        };
        let up = wide.normal().unit();
        let mut left = small.corners.to_vec();
        for i in 0..3 {
            let (from, to) = (wide.corners[i], wide.corners[(i + 1) % 3]);
            left = cut(&left, from, up.cross(to - from));
        }
        let (&first, rest) = left.split_first()?;
        let ways = rest.windows(2);
        let twice: f64 = ways
            .map(|own| (own[0] - first).cross(own[1] - first).dot(up))
            .sum();
        let is_on = |&p: &V3| (p - wide.corners[0]).dot(up).abs() <= OFF;
        left.iter().all(is_on).then_some((left, twice.abs() / 2.0))
    }
}

/// What two faces have in common so far
#[derive(Default)]
struct Common {
    area: f64,
    /// The box around it
    room: Option<[V3; 2]>,
}

impl Common {
    /// Whether it is wider than a line after one more piece. Pieces of any shape add up to the same,
    /// so it does not matter into how many facets a face is divided
    fn is_wide_with(&mut self, (outline, area): (Vec<V3>, f64)) -> bool {
        self.area += area;
        for p in outline {
            let [low, high] = self.room.unwrap_or([p, p]);
            self.room = Some([low.low(p), high.high(p)]);
        }
        let long = self.room.map_or(0.0, |[low, high]| low.distance_to(high));
        self.area > THIN * long
    }
}

/// Whether two boxes meet, or nearly do
pub(super) fn is_near([low, high]: [V3; 2], [other_low, other_high]: [V3; 2]) -> bool {
    let is_apart = |high: f64, low: f64| high + OFF < low;
    !(is_apart(high.x, other_low.x)
        || is_apart(high.y, other_low.y)
        || is_apart(high.z, other_low.z)
        || is_apart(other_high.x, low.x)
        || is_apart(other_high.y, low.y)
        || is_apart(other_high.z, low.z))
}

/// What of an outline lies on the side of a line that `inward` points to
fn cut(outline: &[V3], from: V3, inward: V3) -> Vec<V3> {
    let mut out = Vec::with_capacity(outline.len() + 1);
    let next = outline.iter().cycle().skip(1);
    for (&a, &b) in outline.iter().zip(next) {
        let [at, then] = [a, b].map(|p| (p - from).dot(inward));
        if at >= 0.0 {
            out.push(a);
        }
        if (at >= 0.0) != (then >= 0.0) {
            out.push(a + (b - a) * (at / (at - then)));
        }
    }
    out
}

/// Whether two faces have more in common than a line. Every pair of facets that could meet is looked
/// at, so a small part of a large face counts too
///
/// Goes along the longest side of the face and only compares what is at the same place there, as an
/// imported face can have a million facets
pub(super) fn is_shared(one: &[Facet], other: &[Facet]) -> bool {
    let Some(first) = one.first() else {
        return false;
    };
    let (low, high) = one
        .iter()
        .fold((first.low, first.high), |(low, high), own| {
            (low.low(own.low), high.high(own.high))
        });
    let near = |own: &&Facet| is_near([own.low, own.high], [low, high]);
    let size = high - low;
    let along = |p: V3| {
        if size.x >= size.y && size.x >= size.z {
            p.x
        } else if size.y >= size.z {
            p.y
        } else {
            p.z
        }
    };
    let sides = [one, other].into_iter().enumerate();
    let mut all: Vec<(usize, &Facet)> = sides
        .flat_map(|(side, facets)| facets.iter().filter(near).map(move |own| (side, own)))
        .collect();
    all.sort_by(|(_, a), (_, b)| along(a.low).total_cmp(&along(b.low)));
    let mut open: [Vec<&Facet>; 2] = [Vec::new(), Vec::new()];
    let mut common = Common::default();
    for (side, own) in all {
        let facing = &mut open[1 - side];
        facing.retain(|own_open| along(own_open.high) + OFF >= along(own.low));
        let mut pieces = facing.iter().filter(|b| own.is_near(b));
        if pieces.any(|b| {
            own.common(b)
                .is_some_and(|piece| common.is_wide_with(piece))
        }) {
            return true;
        }
        open[side].push(own);
    }
    false
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::v3;

    use super::*;

    /// A flat rectangle in so many strips along x, each as two triangles
    fn strips(low: [f64; 2], high: [f64; 2], count: usize) -> Vec<Facet> {
        let at = |i: usize| low[1] + (high[1] - low[1]) * i as f64 / count as f64;
        let strip = |i: usize| {
            let [a, b, c, d] = [
                v3(low[0], at(i), 2.0),
                v3(high[0], at(i), 2.0),
                v3(high[0], at(i + 1), 2.0),
                v3(low[0], at(i + 1), 2.0),
            ];
            [Facet::new([a, b, c]), Facet::new([a, c, d])]
        };
        (0..count).flat_map(strip).collect()
    }

    #[test]
    fn a_face_is_the_same_in_any_number_of_strips() {
        for count in [1, 7, 1000] {
            let own = strips([0.0, 0.0], [10.0, 0.15], count);
            for other in [1, 7, 1000] {
                let same = strips([0.0, 0.0], [10.0, 0.15], other);
                assert!(is_shared(&own, &same), "{count} on {other}");
                // half of it, and a small corner of a much larger one
                let half = strips([5.0, 0.0], [15.0, 0.15], other);
                assert!(is_shared(&own, &half), "{count} on {other}");
                let large = strips([9.9, 0.1], [900.0, 700.0], other);
                assert!(is_shared(&own, &large), "{count} on {other}");
            }
        }
    }

    #[test]
    fn faces_side_by_side_only_touch_in_any_number_of_strips() {
        for count in [1, 7, 1000] {
            let own = strips([0.0, 0.0], [10.0, 0.15], count);
            for other in [1, 7, 1000] {
                // one kernel step rounds places by less than a millionth of a millimeter
                for off in [0.0, 1e-6, -1e-6] {
                    let beside = strips([0.0, 0.15 + off], [10.0, 0.3], other);
                    assert!(!is_shared(&own, &beside), "{count} beside {other}");
                    let behind = strips([10.0 + off, 0.0], [20.0, 0.15], other);
                    assert!(!is_shared(&own, &behind), "{count} behind {other}");
                }
            }
        }
        // the same place one step higher is another surface
        let own = strips([0.0, 0.0], [10.0, 0.15], 7);
        let raise = |p: V3| p + v3(0.0, 0.0, 2.0 * OFF);
        let above: Vec<Facet> = own
            .iter()
            .map(|f| Facet::new(f.corners.map(raise)))
            .collect();
        assert!(!is_shared(&own, &above));
    }
}
