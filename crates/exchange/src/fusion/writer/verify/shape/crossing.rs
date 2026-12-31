//! Compare the arc shared by two perpendicular cylinders.

use super::{EXACT, Edge, Face, Skin, Surface, V3};
use feruscad_kernel::{Axis, Id, trig};
use std::f64::consts::TAU;

struct Wall {
    axis: Axis,
    radius: f64,
    chord: f64,
}

impl Wall {
    fn radial(&self, p: V3) -> V3 {
        let v = p - self.axis.through;
        let n = self.axis.direction.vector();
        v - n * v.dot(n)
    }

    /// The whole segment must stay within the chord of this cylinder.
    fn follows(&self, p: V3, q: V3) -> bool {
        let (p, q) = (self.radial(p), self.radial(q));
        let v = q - p;
        let closest = if v.dot(v) == 0. {
            p
        } else {
            p + v * (-p.dot(v) / v.dot(v)).clamp(0., 1.)
        };
        let slack = self.chord + EXACT;
        closest.len() >= self.radius - slack && p.len().max(q.len()) <= self.radius + slack
    }
}

impl Skin<'_> {
    /// A small radial error can displace the intersection much farther
    /// along either wall. Check both wall distances at both samples.
    pub(super) fn on_crossing(&self, face: &Face, at: V3, saved: &Self, nearest: V3) -> bool {
        self.borders().any(|edge| {
            edge.face_ids()
                .iter()
                .any(|id| self.topology.faces()[*id].number() == face.number())
                && self.walls(edge).is_some()
                && saved.borders().any(|other| {
                    self.same_sides(edge, saved, other)
                        && self.same_crossing(edge, saved, other, Some([at, nearest]))
                })
        })
    }

    fn walls(&self, edge: &Edge) -> Option<[Wall; 2]> {
        let [a, b] = edge.face_ids().map(|id| {
            let Surface::Cylinder { axis, radius, .. } = self.topology.faces()[id].surface() else {
                return None;
            };
            Some(Wall {
                axis,
                radius,
                chord: self.chords[id.row()],
            })
        });
        let (a, b) = (a?, b?);
        let (u, v) = (a.axis.direction.vector(), b.axis.direction.vector());
        let d = (a.axis.through - b.axis.through).dot(u.cross(v)).abs();
        (u.dot(v).abs() <= 1e-12 && d > a.radius.max(b.radius) && d < a.radius + b.radius)
            .then_some([a, b])
    }

    pub(super) fn same_crossing(
        &self,
        edge: &Edge,
        saved: &Self,
        other: &Edge,
        samples: Option<[V3; 2]>,
    ) -> bool {
        let (Some(from), Some(mut ends)) = (edge.end_ids(), other.end_ids()) else {
            return false;
        };
        let (Some(original), Some(walls)) = (self.walls(edge), saved.walls(other)) else {
            return false;
        };
        let [a, b] = &original;
        let (u, v) = (a.axis.direction.vector(), b.axis.direction.vector());
        // With the axes outside each other's cylinders, each ray in the
        // (u,v) plane meets the projected intersection exactly once:
        // sqrt(r² - x²) + sqrt(s² - y²) decreases strictly along the ray.
        let projected = |p: V3| [(p - b.axis.through).dot(u), (p - a.axis.through).dot(v)];
        let turn = |path: &Edge, walls: &[Wall; 2], sample: Option<V3>| {
            let mut total = 0.;
            let mut covered = sample.is_none();
            for pair in path.points().windows(2) {
                let (p, q) = (pair[0], pair[1]);
                if !walls.iter().all(|wall| wall.follows(p, q)) {
                    return None;
                }
                let ([x, y], [s, t]) = (projected(p), projected(q));
                let cross = x * t - y * s;
                if cross == 0. || cross * total < 0. {
                    return None;
                }
                if let Some(at) = sample {
                    let [i, j] = projected(at);
                    let before = x * j - y * i;
                    let after = i * t - j * s;
                    if before * cross >= 0. && after * cross >= 0. && before + after != 0. {
                        let on_edge = p + (q - p) * (before / (before + after));
                        covered |= walls.iter().all(|wall| wall.follows(at, on_edge));
                    }
                }
                total += trig::atan2(cross, x * s + y * t);
            }
            (covered && total.abs() > 0. && total.abs() < TAU).then_some(total)
        };
        let (Some(first), Some(second)) = (
            turn(edge, &original, samples.map(|p| p[0])),
            turn(other, &walls, samples.map(|p| p[1])),
        ) else {
            return false;
        };
        if first.signum() != second.signum() {
            ends.reverse();
        }
        self.meet_in_order(from, saved, ends)
            && !self.meet_in_order(from, saved, [ends[1], ends[0]])
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Likeness, Skin, likeness};
    use feruscad_kernel::{
        BoxPosition, Direction, RoundOptions, Solid, Tolerance, block, cylinder, v3,
    };

    fn cut(spacing: f64, tolerance: Tolerance, level: f64) -> Solid {
        let blank = block(v3(48., 30., 10.), BoxPosition::Center(v3(0., 0., level))).unwrap();
        let bore = cylinder(
            3.,
            24.,
            RoundOptions {
                at: v3(0., 0., -12.),
                tolerance,
                ..RoundOptions::default()
            },
        )
        .unwrap();
        let groove = cylinder(
            5.,
            36.,
            RoundOptions {
                at: v3(spacing, -18., 0.),
                axis: Direction::Y,
                tolerance,
                ..RoundOptions::default()
            },
        )
        .unwrap();
        blank.cut(&bore).unwrap().cut(&groove).unwrap()
    }

    #[test]
    fn shallow_crossing_bores_keep_their_common_border() {
        let coarse = cut(7.91, Tolerance::STANDARD, 5.);
        let fine = cut(7.91, Tolerance::new(0.0001, 1.).unwrap(), 5.);
        let shifted = cut(7.90, Tolerance::STANDARD, 5.);
        assert_eq!(likeness(&coarse, &fine).unwrap(), Likeness::Facets);
        assert_eq!(likeness(&fine, &coarse).unwrap(), Likeness::Facets);
        let refined = Skin::of(&fine).unwrap();
        assert!(Skin::of(&coarse).unwrap().matches(&refined).unwrap());
        assert!(!Skin::of(&shifted).unwrap().matches(&refined).unwrap());
    }

    #[test]
    fn complementary_arcs_share_endpoints_but_not_a_path() {
        let above = cut(7.91, Tolerance::STANDARD, 5.);
        let below = cut(7.91, Tolerance::STANDARD, -5.);
        let upper = Skin::of(&above).unwrap();
        let lower = Skin::of(&below).unwrap();
        let top = upper
            .borders()
            .find(|edge| upper.walls(edge).is_some())
            .unwrap();
        let bottom = lower
            .borders()
            .find(|edge| lower.walls(edge).is_some())
            .unwrap();
        assert!(upper.same_sides(top, &lower, bottom));
        assert!(upper.meet(top.end_ids(), &lower, bottom.end_ids()));
        assert!(!upper.same_crossing(top, &lower, bottom, None));
        assert!(upper.same_crossing(top, &upper, &top.reversed(), None));
    }
}
