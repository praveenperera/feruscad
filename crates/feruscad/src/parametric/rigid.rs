//! Rigid motions as the turns around world axes and the shifts that a model has

use feruscad_files::parametric::{CardinalAxis, Formula, PlannedTransform};
use feruscad_kernel::trig::atan2;
use feruscad_kernel::{Affine, Axis, Direction, ORIGIN, Placement, PlacementError, Plane, V3};

/// How far the turns of a model may leave the end of any world axis from where the map puts it
const MISS: f64 = 1e-12;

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

/// A turn around any line, whose parts are all in reach of a rebuild
pub(super) struct Turn {
    axis: CardinalAxis,
    there: Placement,
    back: Placement,
}

impl Turn {
    /// The turn around a line, which has this many degrees now
    pub fn new(degrees: f64, around: Axis) -> Result<Self, PlacementError> {
        let Axis { through, direction } = around;
        // any place of the line gives the same turn, and the one nearest to the origin is in reach
        // unless the whole line is not
        let through = beside(through, direction);
        let (axis, upright) = match cardinal(direction) {
            Some(axis) => (axis, Placement::STILL),
            None => (
                CardinalAxis::PosZ,
                Placement::onto(Plane::facing(ORIGIN, direction).expect("a plane at the origin")),
            ),
        };
        let own = Self {
            axis,
            there: Placement::shift(ORIGIN - through)?.then(upright.inverse()),
            back: upright.then(Placement::shift(through)?),
        };
        let now = own.there.map().then(about(axis, degrees));
        for map in [own.there.map(), own.back.map(), now.then(own.back.map())] {
            Placement::new(map)?;
        }
        Ok(own)
    }

    /// The same turn by a formula, or none if no turns around the world axes give it closely enough
    pub fn planned(&self, angle: Formula) -> Option<PlannedTransform> {
        let axis = self.axis;
        let mut steps = fixed_steps(self.there.map())?;
        steps.push(PlannedTransform::RotateAxis { axis, angle });
        steps.extend(fixed_steps(self.back.map())?);
        Some(composed(steps))
    }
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
    let turns = [about_one_axis, about_all_axes]
        .into_iter()
        .map(|turns| turns(map))
        .find(|turns| gives(turns, map))?;
    let mut steps: Vec<_> = turns
        .into_iter()
        .filter(|&(_, degrees)| degrees != 0.)
        .map(|(axis, degrees)| PlannedTransform::RotateAxis {
            axis,
            angle: Formula::degrees(degrees),
        })
        .collect();
    if map.origin != ORIGIN {
        steps.push(shift(map.origin));
    }
    Some(steps)
}

type Turns = Vec<(CardinalAxis, f64)>;

fn gives(turns: &Turns, map: Affine) -> bool {
    let turned = turns
        .iter()
        .fold(Affine::IDENTITY, |all, &(axis, degrees)| {
            all.then(about(axis, degrees))
        });
    [(turned.x, map.x), (turned.y, map.y), (turned.z, map.z)]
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
                assert!(gives(&about_all_axes(map), map), "{first} {steep} {last}");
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
