//! Rigid motions as the turns around world axes and the shifts that a model has

use feruscad_files::parametric::{CardinalAxis, Formula, PlannedTransform};
use feruscad_kernel::trig::atan2;
use feruscad_kernel::{Affine, Axis, Direction, ORIGIN, Placement, Plane, REACH, V3};

/// How far the turns of a model may leave the end of any world axis from where the map puts it
const MISS: f64 = 1e-12;

/// How far a turn of a model may leave the origin from where the program puts it, in mm
const MISPLACED: f64 = 1e-7;

/// The world axis along a direction, if it runs exactly along one
pub(super) fn cardinal(direction: Direction) -> Option<CardinalAxis> {
    use CardinalAxis::*;
    [PosX, NegX, PosY, NegY, PosZ, NegZ]
        .into_iter()
        .find(|axis| axis.direction() == direction)
}

/// The motion with fixed numbers, or none if no turns around the world axes give it closely enough
pub(super) fn fixed(by: Placement) -> Option<PlannedTransform> {
    let mut steps = fixed_steps(by.map())?;
    if steps.is_empty() {
        steps.push(shift(ORIGIN));
    }
    Some(composed(steps))
}

/// What is left of the way to a place without the part along a direction
pub(super) fn beside(at: V3, along: Direction) -> V3 {
    let along = along.vector();
    at - along * at.dot(along)
}

/// Why a model cannot hold a turn
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unturnable {
    /// The whole line is too far away for a rebuild, or the turn moves the origin too far
    OutOfReach,
    /// The steps of the model would leave the solid beside the place that the program gave it
    Unclear,
}

/// The turn around any line by a formula, which has this many degrees now
pub(super) fn turn(now: f64, angle: Formula, around: Axis) -> Result<PlannedTransform, Unturnable> {
    use Unturnable::{OutOfReach, Unclear};
    // the program turns around the place that it was given, with the rounding of its numbers. An edit
    // of the angle shows that also where the turn of now does not
    const ROOM: f64 = MISPLACED / (8. * f64::EPSILON);
    if around.through.len() > ROOM {
        return Err(Unclear);
    }
    let through = within_reach(around).ok_or(OutOfReach)?;
    let (axis, back) = match cardinal(around.direction) {
        Some(axis) => (axis, Vec::new()),
        None => {
            let foot = Plane::facing(ORIGIN, around.direction).map_err(|_| Unclear)?;
            let upright = Placement::onto(foot).map();
            (CardinalAxis::PosZ, fixed_turns(upright).ok_or(Unclear)?)
        }
    };
    let there: Turns = back.iter().rev().map(|&(own, by)| (own, -by)).collect();

    let wanted = Affine::turn(now, around);
    Placement::new(wanted).map_err(|_| OutOfReach)?;
    let made = Affine::shift(ORIGIN - through)
        .then(turned(&there))
        .then(about(axis, now))
        .then(turned(&back))
        .then(Affine::shift(through));
    if !is_turned_like(made, wanted) || made.origin.distance_to(wanted.origin) > MISPLACED {
        return Err(Unclear);
    }

    let moves = |by: V3| (by != ORIGIN).then(|| shift(by));
    let steps = moves(ORIGIN - through)
        .into_iter()
        .chain(planned(there))
        .chain([PlannedTransform::RotateAxis { axis, angle }])
        .chain(planned(back))
        .chain(moves(through));
    Ok(composed(steps.collect()))
}

/// The place that a line is given by, or else another one on it that a rebuild can reach
fn within_reach(line: Axis) -> Option<V3> {
    let Axis { through, direction } = line;
    if through.is_in_reach() {
        return Some(through);
    }
    let near = beside(through, direction);
    if near.is_in_reach() {
        return Some(near);
    }
    let way = direction.vector();
    let (from, to) = [(near.x, way.x), (near.y, way.y), (near.z, way.z)]
        .into_iter()
        .filter(|&(_, way)| way != 0.)
        .map(|(at, way)| {
            let [one, other] = [-REACH, REACH].map(|end| (end - at) / way);
            (one.min(other), one.max(other))
        })
        .fold((f64::NEG_INFINITY, f64::INFINITY), |all, own| {
            (all.0.max(own.0), all.1.min(own.1))
        });
    let inside = near + way * f64::midpoint(from, to);
    (from <= to && inside.is_in_reach()).then_some(inside)
}

fn composed(mut steps: Vec<PlannedTransform>) -> PlannedTransform {
    match steps.len() {
        1 => steps.remove(0),
        _ => PlannedTransform::Compose(steps),
    }
}

fn shift(by: V3) -> PlannedTransform {
    // the sum turns a negative zero into a plain one
    PlannedTransform::Translate([by.x, by.y, by.z].map(|along| Formula::mm(along + 0.)))
}

fn fixed_steps(map: Affine) -> Option<Vec<PlannedTransform>> {
    let mut steps: Vec<_> = planned(fixed_turns(map)?).collect();
    if map.origin != ORIGIN {
        steps.push(shift(map.origin));
    }
    Some(steps)
}

fn planned(turns: Turns) -> impl Iterator<Item = PlannedTransform> {
    turns
        .into_iter()
        .map(|(axis, degrees)| PlannedTransform::RotateAxis {
            axis,
            angle: Formula::degrees(degrees),
        })
}

/// The turns of a map without its shift
fn fixed_turns(map: Affine) -> Option<Turns> {
    let mut turns = [about_one_axis, about_all_axes]
        .into_iter()
        .map(|turns| turns(map))
        .find(|turns| is_turned_like(turned(turns), map))?;
    turns.retain(|&(_, degrees)| degrees != 0.);
    Some(turns)
}

type Turns = Vec<(CardinalAxis, f64)>;

fn turned(turns: &Turns) -> Affine {
    turns
        .iter()
        .fold(Affine::IDENTITY, |all, &(axis, degrees)| {
            all.then(about(axis, degrees))
        })
}

fn is_turned_like(own: Affine, wanted: Affine) -> bool {
    [(own.x, wanted.x), (own.y, wanted.y), (own.z, wanted.z)]
        .into_iter()
        .all(|(own, wanted)| own.distance_to(wanted) <= MISS)
}

fn about(axis: CardinalAxis, degrees: f64) -> Affine {
    let around = Axis {
        through: ORIGIN,
        direction: axis.direction(),
    };
    Affine::turn(degrees, around)
}

/// The turn around the axis that the map leaves nearest to its place
fn about_one_axis(Affine { x, y, z, .. }: Affine) -> Turns {
    let kept = [
        (x.x, CardinalAxis::PosX, degrees(y.z, y.y)),
        (y.y, CardinalAxis::PosY, degrees(z.x, z.z)),
        (z.z, CardinalAxis::PosZ, degrees(x.y, x.x)),
    ];
    let (_, axis, angle) = kept
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .expect("three axes");
    vec![(axis, angle)]
}

/// Turns around x, y and z in this order
///
/// Each angle is read after the ones found before are undone, so their rounding cancels, also where
/// x ends up along z and only the sum of the other two counts
fn about_all_axes(map: Affine) -> Turns {
    use CardinalAxis::{PosX, PosY, PosZ};
    let around_z = degrees(map.x.y, map.x.x);
    let map = map.then(about(PosZ, -around_z));
    let around_y = degrees(-map.x.z, map.x.x);
    let map = map.then(about(PosY, -around_y));
    let around_x = degrees(map.y.z, map.y.y);
    vec![(PosX, around_x), (PosY, around_y), (PosZ, around_z)]
}

/// The angle of a point on a circle, without the rounding of one that somebody wrote in short
fn degrees(sine: f64, cosine: f64) -> f64 {
    const ROUNDING: f64 = 1e-12;
    let angle = atan2(sine, cosine).to_degrees();
    let short = (angle * 1e6).round() / 1e6;
    if (angle - short).abs() <= ROUNDING {
        short
    } else {
        angle
    }
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::v3;

    use super::*;

    fn parts(by: Affine) -> Vec<PlannedTransform> {
        match fixed(Placement::new(by).unwrap()).unwrap() {
            PlannedTransform::Compose(parts) => parts,
            one => vec![one],
        }
    }

    #[test]
    fn a_turn_around_one_axis_keeps_its_angle_as_written() {
        use CardinalAxis::{PosX, PosY, PosZ};
        for degrees in [90., 180., -90., 30., 120., -135.5, 0.001] {
            for (axis, map) in [
                (PosX, Affine::turn_x(degrees)),
                (PosY, Affine::turn_y(degrees)),
                (PosZ, Affine::turn_z(degrees)),
            ] {
                let angle = Formula::degrees(degrees);
                let wanted = PlannedTransform::RotateAxis { axis, angle };
                assert_eq!(parts(map), [wanted]);
            }
        }
        assert_eq!(parts(Affine::IDENTITY), [shift(ORIGIN)]);
        assert_eq!(parts(Affine::turn_x(360.)), [shift(ORIGIN)]);
        let by = v3(1., -2., 3.);
        assert_eq!(parts(Affine::shift(by)), [shift(by)]);
    }

    #[test]
    fn turns_that_lay_x_along_z_stay_exact() {
        for steep in [90., -90., 90. - 1e-7, -90. + 1e-9] {
            for (first, last) in [(20., 35.), (-170., 0.), (0., 77.)] {
                let map = Affine::turn_x(first)
                    .then(Affine::turn_y(steep))
                    .then(Affine::turn_z(last));
                assert!(
                    is_turned_like(turned(&about_all_axes(map)), map),
                    "{first} {steep} {last}"
                );
            }
        }
    }

    #[test]
    fn a_map_that_mirrors_or_stretches_is_no_turn() {
        for map in [
            Affine::scale(-1., 1., 1., ORIGIN),
            Affine::scale(1., 1., 1. + 1e-10, ORIGIN),
        ] {
            assert!(fixed_steps(map).is_none());
        }
    }
}
