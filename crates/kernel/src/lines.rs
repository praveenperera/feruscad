//! Where straight lines run through a part, measured around an axis such as that of a screw

use crate::plane::Plane;
use crate::solid::Solid;
use crate::trig;
use crate::vector::{V2, V3, v2, v3};

/// The part of a line that lies in material, in mm along it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Where it starts
    pub from: f64,
    /// Where it ends
    pub to: f64,
}

impl Stretch {
    /// How long it is
    pub fn length(self) -> f64 {
        self.to - self.from
    }

    /// Whether a place lies on it, or at one of its ends
    pub fn holds(self, at: f64) -> bool {
        (self.from..=self.to).contains(&at)
    }

    /// What of it lies between two places
    pub fn within(self, from: f64, to: f64) -> Option<Self> {
        let own = Self {
            from: self.from.max(from),
            to: self.to.min(to),
        };
        (own.to > own.from).then_some(own)
    }
}

/// How many sectors around the axis the triangles are sorted into, so that a line looks at few of them
const SECTORS: usize = 64;

/// What a fastener reaches of a part, in its own frame: the axis is z, and its head is up
#[derive(Clone, Debug)]
pub struct Lines {
    /// For each sector every triangle that a level line can meet between the lowest and the highest
    /// one
    level: Vec<Vec<[V3; 3]>>,
    /// Every triangle that an upright line can meet close to the axis
    upright: Vec<[V3; 3]>,
}

impl Lines {
    /// Prepares for level lines between two heights, and for upright ones up to a distance from the
    /// axis
    pub fn new(solid: &Solid, frame: Plane, heights: [f64; 2], far: f64) -> Self {
        let own = |p: V3| {
            let p = p - frame.origin();
            v3(
                p.dot(frame.x().vector()),
                p.dot(frame.y().vector()),
                p.dot(frame.normal().vector()),
            )
        };
        let mut lines = Self {
            level: vec![Vec::new(); SECTORS],
            upright: Vec::new(),
        };
        for triangle in solid.places() {
            let t = triangle.map(own);
            let [a, b, c] = t;
            let (low, high) = (a.low(b).low(c), a.high(b).high(c));
            if low.z <= heights[1] && high.z >= heights[0] {
                for sector in sectors(t) {
                    lines.level[sector % SECTORS].push(t);
                }
            }
            if low.x <= far && high.x >= -far && low.y <= far && high.y >= -far {
                lines.upright.push(t);
            }
        }
        lines
    }

    /// The material along the axis at a place beside it, from below to above
    pub fn upright(&self, at: V2) -> Vec<Stretch> {
        paired(crossings(&self.upright, |p| {
            v3(p.x - at.x, p.y - at.y, p.z)
        }))
    }

    /// The material outward from the axis at a height, from the inside to the outside
    pub fn outward(&self, way: V2, height: f64) -> Vec<Stretch> {
        let sector = sector_of(trig::atan2(way.y, way.x));
        let mut cuts = crossings(
            &self.level[sector.rem_euclid(SECTORS as i64) as usize],
            |p| {
                v3(
                    p.y * way.x - p.x * way.y,
                    p.z - height,
                    p.x * way.x + p.y * way.y,
                )
            },
        );
        cuts.retain(|own| *own > 0.0);
        // a line that leaves the material once more than it enters has started in it
        if !cuts.len().is_multiple_of(2) {
            cuts.push(0.0);
        }
        paired(cuts)
    }
}

/// The sector of an angle in radians. One below zero counts back from the last
fn sector_of(angle: f64) -> i64 {
    (angle / std::f64::consts::TAU * SECTORS as f64).floor() as i64
}

/// The sectors that a triangle reaches into, seen from the axis
fn sectors(t: [V3; 3]) -> std::ops::Range<usize> {
    let half = std::f64::consts::PI;
    let angles = t.map(|p| trig::atan2(p.y, p.x));
    // counted from the first corner, by the short way
    let turns = angles.map(|own| {
        let off = own - angles[0];
        if off > half {
            off - 2.0 * half
        } else if off < -half {
            off + 2.0 * half
        } else {
            off
        }
    });
    let low = turns.into_iter().fold(0.0, f64::min);
    let high = turns.into_iter().fold(0.0, f64::max);
    let is_beside = t.iter().all(|p| p.x * p.x + p.y * p.y > 1e-12) && high - low < 0.99 * half;
    if !is_beside {
        return 0..SECTORS;
    }
    // a little more on both sides, as an angle is rounded
    let first = sector_of(angles[0] + low - 1e-9).rem_euclid(SECTORS as i64) as usize;
    let count = sector_of(angles[0] + high + 1e-9) - sector_of(angles[0] + low - 1e-9);
    first..first + count as usize + 1
}

/// Where the line on which the first two axes of a frame are zero goes through triangles, along the
/// third axis
fn crossings(triangles: &[[V3; 3]], frame: impl Fn(V3) -> V3) -> Vec<f64> {
    let mut cuts = Vec::new();
    for t in triangles {
        let t = t.map(&frame);
        // both triangles of an edge judge it the same way, so none is counted twice or missed
        let mut is_met = false;
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let is_rising = a.y < b.y || a.y == b.y && a.x < b.x;
            let (p, q) = if is_rising { (a, b) } else { (b, a) };
            if (p.y > 0.0) != (q.y > 0.0) && 0.0 < p.x - (q.x - p.x) * p.y / (q.y - p.y) {
                is_met = !is_met;
            }
        }
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        if is_met && n.z != 0.0 {
            cuts.push(t[0].z + (t[0].x * n.x + t[0].y * n.y) / n.z);
        }
    }
    cuts
}

/// The material between the places where a line enters and leaves it
fn paired(mut cuts: Vec<f64>) -> Vec<Stretch> {
    cuts.sort_by(f64::total_cmp);
    let (pairs, _) = cuts.as_chunks::<2>();
    pairs
        .iter()
        .map(|&[from, to]| Stretch { from, to })
        .collect()
}

/// Evenly spread ways around the axis. They start off the world axes, where the corners of a part
/// often lie
pub fn ways(count: usize) -> impl Iterator<Item = V2> + Clone {
    (0..count).map(move |k| way(360.0 * (k as f64 + 0.37) / count as f64))
}

/// The way at an angle in degrees
pub fn way(degrees: f64) -> V2 {
    let (sin, cos) = trig::sin_cos_degrees(degrees);
    v2(cos, sin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plane::PlaneName;
    use crate::primitive::{BoxPosition, RoundOptions, block, cylinder};

    #[test]
    fn lines_find_the_material_all_around() {
        let at = BoxPosition::Center(v3(3.0, 0.0, 0.0));
        let block = block(v3(20.0, 12.0, 10.0), at).unwrap();
        let foot = RoundOptions {
            at: v3(0.0, 0.0, -6.0),
            ..RoundOptions::default()
        };
        let part = block.cut(&cylinder(2.0, 12.0, foot).unwrap()).unwrap();
        let lines = |own: &Solid| {
            Lines::new(
                own,
                Plane::named(PlaneName::Xy, 0.0).unwrap(),
                [-5.0, 5.0],
                8.0,
            )
        };
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.02, "{a} {b}");
        let (part, block) = (lines(&part), lines(&block));
        for (degrees, side) in [(0.0, 13.0), (90.0, 6.0), (180.0, 7.0), (270.0, 6.0)] {
            // close to the ways along the axes too, where the sectors and the edges meet
            for off in [-1e-7, 0.0, 1e-7, 0.01] {
                let found = part.outward(way(degrees + off), 1.0);
                assert_eq!(found.len(), 1);
                near(found[0].from, 2.0);
                near(found[0].to, side);
                // from inside of the material it starts at the axis
                let found = block.outward(way(degrees + off), 1.0);
                assert_eq!(found.len(), 1);
                near(found[0].from, 0.0);
                near(found[0].to, side);
            }
        }
        assert!(part.outward(way(10.0), 5.5).is_empty());
        assert!(part.upright(v2(0.0, 0.0)).is_empty());
        let found = part.upright(v2(3.0, 0.0));
        assert_eq!(found.len(), 1);
        near(found[0].from, -5.0);
        near(found[0].to, 5.0);
    }
}
