//! Arcs of one circle that follow each other, as one arc

use std::f64::consts::{PI, TAU};

use super::{Loop, Path};
use crate::curve::{Curve, CurveKind};
use crate::vector::V2;

/// Centers and axes closer than this belong to one circle, in mm. Whatever cuts an arc computes
/// both parts from the same one, so only rounding keeps them apart
const ONE_CIRCLE: f64 = 1e-7;

/// Two arcs meet at one angle, and a turn is a whole one, up to this many radians
const ONE_ANGLE: f64 = 1e-9;

impl Curve {
    /// Whether this arc makes a complete circle or ellipse in either direction
    pub fn is_whole_turn(self) -> bool {
        matches!(self, Self::Arc { from, to, sweep, .. }
            if (sweep.abs() - TAU).abs() <= ONE_ANGLE && (from - to).len() <= ONE_CIRCLE)
    }
}

impl Path {
    /// The same path, with arcs that go on along one circle or ellipse as one arc
    #[must_use]
    pub fn merged(&self) -> Self {
        Self {
            curves: merged(&self.curves),
            ..*self
        }
    }
}

impl Loop {
    /// The same loop, with arcs that go on along one circle or ellipse as one arc
    ///
    /// The kernel cuts a circle in quarters, and a Boolean cuts it anywhere. A file for another
    /// program should say how the drawing was meant. The loop may start at another point. A whole
    /// circle or ellipse comes as two halves, as a loop has at least two curves, and
    /// [`whole_turn`](Self::whole_turn) gives it as one
    #[must_use]
    pub fn merged(&self) -> Self {
        let curves = merged_around(&self.curves);
        Self {
            curves: match curves[..] {
                [only] => only.split(&[0.5]),
                _ => curves,
            },
        }
    }

    /// The one arc that the loop is, if it is a whole circle or ellipse
    pub fn whole_turn(&self) -> Option<Curve> {
        match merged_around(&self.curves)[..] {
            [arc] if arc.is_whole_turn() => Some(arc),
            _ => None,
        }
    }
}

/// The curves of a loop, which may start in the middle of an arc
fn merged_around(curves: &[Curve]) -> Vec<Curve> {
    let mut curves = merged(curves);
    if let [first, .., last] = curves[..]
        && let Some(both) = joined(last, first)
    {
        curves.pop();
        curves[0] = both;
    }
    curves
}

fn merged(curves: &[Curve]) -> Vec<Curve> {
    let mut out: Vec<Curve> = Vec::with_capacity(curves.len());
    for &next in curves {
        match out.last_mut() {
            Some(last) if let Some(both) = joined(*last, next) => *last = both,
            _ => out.push(next),
        }
    }
    out
}

/// Both arcs as one, if the second goes on where the first one ends
fn joined(first: Curve, next: Curve) -> Option<Curve> {
    let Curve::Arc {
        from,
        center,
        u,
        v,
        start,
        sweep,
        ..
    } = first
    else {
        return None;
    };
    let Curve::Arc {
        to,
        center: other_center,
        u: other_u,
        v: other_v,
        start: other_start,
        sweep: other_sweep,
        ..
    } = next
    else {
        return None;
    };
    let is_near = |a: V2, b: V2| (a - b).len() <= ONE_CIRCLE;
    let is_one = if first.kind() == CurveKind::Circle && next.kind() == CurveKind::Circle {
        // the axes of a circle may point anywhere, so only their length counts
        let way = u.cross(v) * sweep;
        let other_way = other_u.cross(other_v) * other_sweep;
        (u.len() - other_u.len()).abs() <= ONE_CIRCLE && way * other_way > 0.0
    } else {
        let apart = (other_start - start - sweep + PI).rem_euclid(TAU) - PI;
        is_near(u, other_u)
            && is_near(v, other_v)
            && apart.abs() <= ONE_ANGLE
            && sweep * other_sweep > 0.0
    };
    // the size of both turns counts, as the axes may run around in different ways
    let turn = sweep.abs() + other_sweep.abs();
    let fits = is_one && is_near(center, other_center) && turn <= TAU + ONE_ANGLE;
    fits.then(|| Curve::Arc {
        from,
        to,
        center,
        u,
        v,
        start,
        sweep: turn.min(TAU).copysign(sweep),
    })
}
