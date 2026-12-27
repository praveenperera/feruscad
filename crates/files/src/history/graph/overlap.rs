//! Whether two faces cover some of the same place, by all of their facets

use feruscad_kernel::{Face, Solid, V3};

/// How far a facet may lie from the face that it came from, in mm. The same circle can have other
/// facets in another size, and both follow it within 0.01 mm
pub(super) const OFF: f64 = 0.02;

/// Faces that share a strip this narrow only touch, in mm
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

    /// Whether both lie on each other over more than a line. The smaller one is cut to the outline
    /// of the larger one, whose direction is the surer one
    fn covers(&self, other: &Self) -> bool {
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
        let Some((&first, rest)) = left.split_first() else {
            return false;
        };
        let ways = rest.windows(2);
        let twice: f64 = ways
            .map(|own| (own[0] - first).cross(own[1] - first).dot(up))
            .sum();
        let ends = left.iter().zip(left.iter().cycle().skip(1));
        let around: f64 = ends.map(|(a, b)| a.distance_to(*b)).sum();
        // a strip has half its outline as length, so this compares its width
        twice.abs() > THIN * around
            && left
                .iter()
                .all(|&p| (p - wide.corners[0]).dot(up).abs() <= OFF)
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

/// Whether some facet of one face lies on one of the other. Every pair that could is looked at, so
/// a small part of a large face counts too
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
    for (side, own) in all {
        let facing = &mut open[1 - side];
        facing.retain(|own_open| along(own_open.high) + OFF >= along(own.low));
        if facing.iter().any(|b| own.is_near(b) && own.covers(b)) {
            return true;
        }
        open[side].push(own);
    }
    false
}
