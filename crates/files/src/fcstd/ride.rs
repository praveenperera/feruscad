//! What goes along when a person changes how long the first pad is

use feruscad_kernel::{Bounds2, Plane, V3, v2};

use super::object::{Coordinate, Depth, Id, Ride};
use super::tools::{Removal, SAME, Tool, world_axis};
use crate::history::{Prism, Turned};

/// The first pad of a body, which grows along an axis of the model
#[derive(Clone, Copy, Debug)]
pub(super) struct Growing {
    pad: Id,
    /// A signed axis of the model
    way: V3,
    /// Heights over the origin of the model along `way`, where the pad starts and ends
    start: f64,
    end: f64,
}

impl Growing {
    /// None for a pad that is askew, where one number would not say where its end goes
    pub(super) fn of(pad: Id, prism: &Prism) -> Option<Self> {
        let normal = prism.plane.normal().vector();
        let way = world_axis(normal * prism.height.signum())?;
        let start = prism.plane.origin().dot(way);
        Some(Self {
            pad,
            way,
            start,
            end: start + prism.height.abs(),
        })
    }

    /// How a sketch at a place goes along, if what it makes is on or in the end of the pad
    ///
    /// All that reaches the end belongs to it, except for what starts at the foot of the pad, such
    /// as a post beside it. That includes a hole in a boss on the pad, which is above the end
    pub(super) fn ride(&self, corners: &[V3], at: V3) -> Option<Ride> {
        let heights = || corners.iter().map(|p| p.dot(self.way));
        let low = heights().fold(f64::INFINITY, f64::min);
        let high = heights().fold(f64::NEG_INFINITY, f64::max);
        if low <= self.start + SAME || high < self.end - SAME {
            return None;
        }
        let V3 { x, y, .. } = self.way;
        let (along, own) = if x != 0.0 {
            (Coordinate::X, at.x)
        } else if y != 0.0 {
            (Coordinate::Y, at.y)
        } else {
            (Coordinate::Z, at.z)
        };
        let is_down = x + y + self.way.z < 0.0;
        let length = self.end - self.start;
        let start = if is_down { own + length } else { own - length };
        Some(Ride {
            pad: self.pad,
            along,
            // without the rounding of the sums above, for a formula that a person reads
            start: (start * 1e9).round() / 1e9,
            is_down,
        })
    }
}

impl Tool {
    /// Corners around what it makes
    pub(super) fn corners(&self) -> Vec<V3> {
        match self {
            Self::Prism(own) => prism_corners(own, &[0.0, own.height]),
            Self::Turned(own) => turned_corners(own),
        }
    }
}

impl Growing {
    /// A blind cutter drawn from the floor can reach the end of the pad below a taller boss.
    /// A cutter pointing back into the pad follows its sketch even if it reaches the foot
    pub(super) fn removal_ride(&self, removal: &Removal, at: V3) -> Option<Ride> {
        let corners = match removal {
            Removal::Pocket {
                prism,
                depth: Depth::Blind(length),
            } if prism.plane.normal().vector().dot(self.way) * length > SAME => {
                prism_corners(prism, &[0., *length])
            }
            Removal::Pocket { prism, .. } => prism_corners(prism, &[0.]),
            Removal::Groove(own) => turned_corners(own),
        };
        self.ride(&corners, at)
    }
}

fn prism_corners(own: &Prism, heights: &[f64]) -> Vec<V3> {
    let flat = drawn_corners(own.plane, own.drawing.bounds());
    let up = own.plane.normal().vector();
    let at = |height: f64| flat.map(|p| p + up * height);
    heights.iter().flat_map(|&height| at(height)).collect()
}

fn drawn_corners(plane: Plane, room: Bounds2) -> [V3; 4] {
    let (low, high) = (room.low(), room.high());
    [low, v2(high.x, low.y), high, v2(low.x, high.y)].map(|p| plane.to_world(p))
}

/// The box around all that a drawing passes when it turns the whole way
fn turned_corners(own: &Turned) -> Vec<V3> {
    let (through, up) = (own.axis.through, own.axis.direction.vector());
    let out = own.plane.normal().vector();
    let side = up.cross(out);
    let mut all = Vec::with_capacity(16);
    for p in drawn_corners(own.plane, own.drawing.bounds()) {
        let away = p - through;
        let foot = through + up * away.dot(up);
        let far = away.dot(side);
        all.extend([side * far, side * -far, out * far, out * -far].map(|by| foot + by));
    }
    all
}
