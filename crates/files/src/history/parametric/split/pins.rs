//! Position pins wherever the material on both sides of a seam permits.
use super::{
    Fence, ON_PLANE,
    touch::{Circle, Touch},
};
use feruscad_kernel::{self as kernel, Bounds2, V2, V3, triangle_gap2, v2, v3};
use std::collections::HashMap;

/// Pin placement constraints in the local plane.
pub struct Layout {
    /// Pin radius.
    pub radius: f64,
    /// Signed per-wall allowance.
    pub gap: f64,
    /// Length of hole on each side.
    pub reach: f64,
    /// Minimum wall.
    pub wall: f64,
    /// Requested number.
    pub count: usize,
}
impl Layout {
    /// Chosen centers and the best available radius for diagnostics.
    pub fn places(
        &self,
        touch: &Touch,
        front: &kernel::Solid,
        back: &kernel::Solid,
        fences: &[Fence],
    ) -> (Vec<V2>, (V2, f64)) {
        let hole = self.radius + self.gap.max(0.0);
        let need = hole + self.wall;
        let reach = self.reach;
        let room = Room {
            touch,
            reach,
            front: near_plane(front, reach + need),
            back: near_plane(back, reach + need),
            fences,
        };
        let circles = touch.circles();
        let mut good: Vec<V2> = Vec::new();
        let mut best = (touch.edges()[0][0], 0.0f64);
        let mut chosen: Vec<V2> = Vec::new();
        // places nearer to the edge only count when the middle of the material has too few
        for share in [1.0, 0.5, 0.0] {
            for (start, flat) in thinned(&middles(&circles, need, share), need / 2.0) {
                let (at, wide) = room.climb(start, flat, need);
                if wide > best.1 {
                    best = (at, wide);
                }
                if wide >= need - 1e-9 {
                    good.push(at);
                }
            }
            chosen = spread(&good, self.count, 2.0 * hole + self.wall);
            if chosen.len() == self.count {
                break;
            }
        }
        (chosen, best)
    }
}

/// A triangle, and the box around it as seen along the pins
#[derive(Clone)]
pub struct Wall {
    /// Vertices.
    pub corners: [V3; 3],
    /// Bounds in the plane.
    pub around: Bounds2,
}

impl Wall {
    /// Nothing of the triangle is closer to a line along the pins than this, squared
    fn least2(&self, at: V2) -> f64 {
        let (from, to) = (self.around.low(), self.around.high());
        let x = (from.x - at.x).max(at.x - to.x).max(0.0);
        let y = (from.y - at.y).max(at.y - to.y).max(0.0);
        x * x + y * y
    }
}

/// The triangles of a cell that a joint of this length can come close to, without the face on the
/// plane
pub fn near_plane(s: &kernel::Solid, within: f64) -> Vec<Wall> {
    let points = s.points();
    s.triangles()
        .map(|t| t.sides().map(|side| points[s.corners()[side]]))
        .filter(|q| {
            let low = q[0].z.min(q[1].z).min(q[2].z);
            let high = q[0].z.max(q[1].z).max(q[2].z);
            let is_near = low <= within && high >= -within;
            is_near && (low <= -ON_PLANE || high >= ON_PLANE)
        })
        .map(|corners| {
            let [a, b, c] = corners.map(|p| v2(p.x, p.y));
            Wall {
                corners,
                around: Bounds2::around(a).with(b).with(c),
            }
        })
        .collect()
}

/// What limits a pin where two pieces touch
struct Room<'a> {
    touch: &'a Touch,
    reach: f64,
    front: Vec<Wall>,
    back: Vec<Wall>,
    fences: &'a [Fence],
}

impl Room<'_> {
    /// How far the axis of a hole is from the surface of both pieces and from the other seams
    fn around_axis(&self, at: V2) -> f64 {
        let middle = v3(at.x, at.y, 0.0);
        let (up, down) = (v3(at.x, at.y, self.reach), v3(at.x, at.y, -self.reach));
        let mut best = f64::INFINITY;
        for (walls, end) in [(&self.front, up), (&self.back, down)] {
            for w in walls {
                if w.least2(at) < best {
                    best = best.min(triangle_gap2([middle, end, end], w.corners));
                }
            }
        }
        self.fences.iter().fold(best.sqrt(), |room, f| {
            let a = (up - f.at).dot(f.normal);
            let b = (down - f.at).dot(f.normal);
            let own = if a * b <= 0.0 {
                0.0
            } else {
                a.abs().min(b.abs()) - f.width
            };
            room.min(own)
        })
    }

    /// Moves a place to one with more room beside it, since walls that lean leave more room there.
    /// `flat` is the room on the plane
    fn climb(&self, start: V2, flat: f64, need: f64) -> (V2, f64) {
        let mut at = start;
        let mut room = flat.min(self.around_axis(at));
        let mut step = need / 2.0;
        while flat >= need && room < need && step > 0.1 {
            let mut next = (at, room);
            for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let p = at + v2(x, y) * step;
                if !self.touch.holds(p) {
                    continue;
                }
                let there = self.touch.edge_gap(p).min(self.around_axis(p));
                if there > next.1 {
                    next = (p, there);
                }
            }
            if next.1 > room {
                (at, room) = next;
            } else {
                step /= 2.0;
            }
        }
        (at, room)
    }
}

/// Places for the middle of a pin with their distance to the edge, one in each circle where a pin
/// fits
///
/// With `share` 1 they are the middles of the circles, which have the most room. A round bar has
/// only one of those. With 0 they are as close to the edge as a pin may be, and `need` is the
/// distance that it needs
fn middles(circles: &[Circle], need: f64, share: f64) -> Vec<(V2, f64)> {
    let place = |c: &Circle| {
        let far = if c.radius > need {
            need + (c.radius - need) * share
        } else {
            c.radius
        };
        (c.edge + c.inward * far, far)
    };
    circles.iter().map(place).collect()
}

/// The widest place of each square of this size, since looking at all of them takes long and finds
/// no more room
fn thinned(middles: &[(V2, f64)], size: f64) -> Vec<(V2, f64)> {
    let mut out: Vec<(V2, f64)> = Vec::new();
    let mut seen: HashMap<[i64; 2], usize> = HashMap::new();
    for &(at, flat) in middles {
        let square = [at.x, at.y].map(|x| (x / size).floor() as i64);
        let i = *seen.entry(square).or_insert(out.len());
        match out.get_mut(i) {
            // a hair more is rounding, and must not change the choice
            Some(known) if flat > known.1 + 1e-6 => *known = (at, flat),
            Some(_) => {}
            None => out.push((at, flat)),
        }
    }
    out
}

/// Up to `count` places far from each other, and at least `apart`
fn spread(places: &[V2], count: usize, apart: f64) -> Vec<V2> {
    let Some(&first) = places.first() else {
        return Vec::new();
    };
    let share = 1.0 / places.len() as f64;
    let middle = places.iter().fold(V2::default(), |sum, &p| sum + p * share);
    let mut out: Vec<V2> = Vec::new();
    while out.len() < count {
        // one pin alone goes to the middle, and several start at the place farthest from it
        let mut best = (first, f64::NEG_INFINITY);
        for &p in places {
            let far = if !out.is_empty() {
                let gaps = out.iter().map(|&q| p.distance_to(q));
                gaps.fold(f64::INFINITY, f64::min)
            } else if count == 1 {
                -p.distance_to(middle)
            } else {
                p.distance_to(middle)
            };
            // a hair more is rounding, and must not change the choice
            if far > best.1 + 1e-6 {
                best = (p, far);
            }
        }
        if !out.is_empty() && best.1 < apart {
            break;
        }
        out.push(best.0);
    }
    out
}

impl Wall {
    /// Whether the triangle is in the way of a step from `p`
    pub fn is_met(&self, p: V3, step: V3) -> bool {
        let [a, b, c] = self.corners.map(|q| q - p);
        let n = (b - a).cross(c - a);
        let (here, ahead) = (a.dot(n), step.dot(n));
        // a triangle that starts at `p` itself is the wall of the slot at its beginning
        if ahead == 0.0 || here / ahead < 0.0 || here / ahead > 1.0 {
            return false;
        }
        let turns = [
            a.cross(b).dot(step),
            b.cross(c).dot(step),
            c.cross(a).dot(step),
        ];
        turns.iter().all(|&t| t >= 0.0) || turns.iter().all(|&t| t <= 0.0)
    }
}

/// A pin rooted in the piece behind the seam, with a chamfer on the free end.
pub fn fixed_pin(
    at: V2,
    radius: f64,
    depth: f64,
    lap: f64,
) -> Result<kernel::Solid, kernel::ShapeError> {
    use kernel::{Affine2, Loop, Profile, Section, Tolerance, loft};
    let edge = (radius * 0.2).min(0.5);
    let sections = [
        (radius, -lap),
        (radius, depth - edge),
        (radius - edge, depth),
    ]
    .into_iter()
    .map(|(r, z)| {
        let circle = Loop::circle(r)?.moved(Affine2::shift(at.x, at.y))?;
        Ok(Section::at_height(Profile::new(circle)?, z))
    })
    .collect::<Result<Vec<_>, kernel::ShapeError>>()?;
    loft(&sections, Tolerance::default())
}
