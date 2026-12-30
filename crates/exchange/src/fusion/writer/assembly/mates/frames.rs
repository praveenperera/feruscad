//! The frames, offsets and freedom of the joint that keeps some mates

use feruscad_kernel::{Affine, Direction, Placement, V3, trig, v3};

use super::super::super::formula::{Formula, Kind};
use super::super::super::model::assembly::{
    Datum, Driven, Frame, Shift, Spin, Way, now, part_along,
};
use super::super::super::recipe::Recipe;
use crate::parametric::JointKind;

/// How far two directions may lean and still be one
const LEANS: f64 = 1e-7;

/// How far apart in mm two axes have to be to hold a turn
const APART: f64 = 1e-4;

/// How far in degrees the angle of the model may be from its formula
const TURNS: f64 = 1e-4;

/// What a mate asks of the two sides of a joint, each in the space of its component. The first side
/// comes first
#[derive(Clone, Debug)]
pub(super) enum Asked {
    /// Two flat faces are a gap apart, which counts along the normal of the one that stays
    Planes {
        faces: [Datum; 2],
        gap: Shift,
        does_second_stay: bool,
    },
    /// Two axes lie in each other
    Axes([Datum; 2]),
    /// Two flat faces look this many degrees apart
    Angle {
        faces: [Direction; 2],
        angle: Formula,
    },
}

/// Why no joint keeps some mates
#[derive(Debug, thiserror::Error)]
pub(super) enum Refused {
    /// The other side has to be the first one
    #[error(
        "parameters move the axes of both sides, and a joint of Fusion turns around a fixed place of one"
    )]
    FirstAxisMoves,
    /// No joint of Fusion has this freedom
    #[error("{0}")]
    NoSuchJoint(&'static str),
    /// A formula cannot be computed
    #[error("{0:#}")]
    Formula(eyre::Report),
}

impl From<eyre::Report> for Refused {
    fn from(why: eyre::Report) -> Self {
        Self::Formula(why)
    }
}

type Result<T, E = Refused> = std::result::Result<T, E>;

/// A joint with its sizes as formulas
#[derive(Clone, Debug)]
pub(super) struct Found {
    pub kind: JointKind,
    /// The frame of the first side
    pub seat: Placement,
    /// The frame of the second side
    pub base: Placement,
    pub angle: Formula,
    pub shift: Way,
}

/// What holds the turn between the two sides
enum Turn<'a> {
    /// Nothing holds the turn around the axis of the frame
    Free,
    /// An angle between two directions square to the axis does
    Angle([V3; 2], &'a Formula),
    /// It never changes
    Still,
}

/// The joint that keeps some mates, where `between` leads from the space of the first side to that
/// of the second one now
pub(super) fn between(between: Placement, asked: &[Asked], recipe: &Recipe) -> Result<Found> {
    let mut leads = asked.iter().filter_map(|own| match own {
        Asked::Axes(faces) => Some(faces),
        Asked::Planes { .. } | Asked::Angle { .. } => None,
    });
    let axis = leads.next();
    let mut planes = asked.iter().filter_map(|own| match own {
        Asked::Planes { faces, .. } => Some(faces),
        Asked::Axes(_) | Asked::Angle { .. } => None,
    });
    let lead = axis.or_else(|| planes.next());
    let [first, second] = lead.ok_or(Refused::NoSuchJoint(
        "an angle alone does not tell what the parts turn around",
    ))?;
    let up = second.direction().vector();
    let own_up = first.direction().vector();
    let is_against = between.map().vector(own_up).dot(up) < 0.0;
    let ups = [own_up * if is_against { -1.0 } else { 1.0 }, up];
    let sides = Sides {
        between,
        asked,
        recipe,
    };
    match sides.turn(ups, axis)? {
        Turn::Still => sides.still(),
        turn => sides.around(ups, axis, &turn),
    }
}

struct Sides<'a> {
    between: Placement,
    asked: &'a [Asked],
    recipe: &'a Recipe,
}

/// Something that the sides have to keep along one direction: the first side is a gap further along
/// it than the second one
struct Row {
    /// The direction in the space of the second side
    way: V3,
    gap: Shift,
    /// How far along the direction the geometry of each side is, in its own space
    levels: [Shift; 2],
}

/// The levels of both sides split into the part that the frames take and the part that an offset does
struct Split {
    /// Where the origins of the frames are, in mm
    origins: [Shift; 2],
    offset: Shift,
}

impl Row {
    fn split(&self) -> Result<Split> {
        let still = Shift::default();
        let [first, second] = &self.levels;
        let taken = |own: &Shift| {
            if own.is_fixed() {
                (own.clone(), still.clone())
            } else {
                (still.clone(), own.clone())
            }
        };
        let ((first_origin, first), (second_origin, second)) = (taken(first), taken(second));
        Ok(Split {
            origins: [first_origin, second_origin],
            offset: self.gap.plus(&second)?.minus(&first)?,
        })
    }
}

impl Sides<'_> {
    /// Takes a direction of the second side to the first one
    fn back(&self, way: V3) -> V3 {
        self.between.inverse().map().vector(way)
    }

    fn turn(&self, ups: [V3; 2], axis: Option<&[Datum; 2]>) -> Result<Turn<'_>> {
        let is_level = |own: &Asked| match own {
            Asked::Planes { faces, .. } | Asked::Axes(faces) => {
                faces[1].direction().vector().cross(ups[1]).len() < LEANS
            }
            Asked::Angle { .. } => true,
        };
        if !self.asked.iter().all(is_level) || self.has_second_axis(axis)? {
            return Ok(Turn::Still);
        }
        for own in self.asked {
            let Asked::Angle { faces, angle } = own else {
                continue;
            };
            let faces = faces.map(|own| own.vector());
            let upright = [0, 1].map(|side| faces[side].dot(ups[side]).abs());
            if upright.iter().all(|own| *own > 1.0 - LEANS) {
                continue;
            }
            if upright.iter().any(|own| *own > LEANS) {
                return Err(Refused::NoSuchJoint(
                    "its angle is not around the axis that the other mates leave",
                ));
            }
            if axis.is_none() {
                return Err(Refused::NoSuchJoint(
                    "no joint of Fusion slides in a plane without a turn",
                ));
            }
            return Ok(Turn::Angle(faces, angle));
        }
        Ok(Turn::Free)
    }

    /// Whether another axis beside the first one holds the turn
    fn has_second_axis(&self, axis: Option<&[Datum; 2]>) -> Result<bool> {
        let Some(axis) = axis else {
            return Ok(false);
        };
        for own in self.asked {
            let Asked::Axes(faces) = own else {
                continue;
            };
            let mut are_apart = false;
            for (own, lead) in faces.iter().zip(axis) {
                let up = lead.direction().vector();
                let [x, y, z] = [0, 1, 2].map(|i| own.at()[i].minus(&lead.at()[i]));
                let way = [x?, y?, z?];
                let far = now(&way, self.recipe)?;
                let far = far - up * up.dot(far);
                if far.len() < APART {
                    for across in across(up) {
                        if !part_along(&way, across)?.is_always(&Shift::default())? {
                            return Err(Refused::NoSuchJoint(
                                "parameters move two of its axes apart",
                            ));
                        }
                    }
                    continue;
                }
                let square = up.cross(far.unit());
                if !part_along(&way, square)?.is_always(&Shift::default())? {
                    return Err(Refused::NoSuchJoint(
                        "parameters turn the line between two of its axes",
                    ));
                }
                are_apart = true;
            }
            if are_apart {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The gap of flat faces along the normal of the second one, counted from it to the first one
    fn gap(&self, faces: &[Datum; 2], gap: &Shift, does_second_stay: bool) -> Result<Shift> {
        if does_second_stay {
            return Ok(gap.clone());
        }
        let [first, second] = faces.each_ref().map(|own| own.direction().vector());
        let sense = self.between.map().vector(first).dot(second);
        Ok(gap.times(if sense < 0.0 { 1.0 } else { -1.0 })?)
    }

    fn row(&self, way: V3, back: V3, faces: &[Datum; 2], gap: Shift) -> Result<Row> {
        Ok(Row {
            way,
            gap,
            levels: [
                part_along(faces[0].at(), back)?,
                part_along(faces[1].at(), way)?,
            ],
        })
    }

    /// The joint of two sides that never turn against each other
    fn still(&self) -> Result<Found> {
        let mut rows = Vec::new();
        for own in self.asked {
            match own {
                Asked::Planes {
                    faces,
                    gap,
                    does_second_stay,
                } => {
                    let way = faces[1].direction().vector();
                    let gap = self.gap(faces, gap, *does_second_stay)?;
                    let back = tidied(self.back(way));
                    rows.push((faces, self.row(way, back, faces, gap)?));
                }
                Asked::Axes(_) | Asked::Angle { .. } => {}
            }
        }
        for own in self.asked {
            if let Asked::Axes(faces) = own {
                for way in across(faces[1].direction().vector()) {
                    let back = tidied(self.back(way));
                    rows.push((faces, self.row(way, back, faces, Shift::default())?));
                }
            }
        }

        // each row that adds a direction makes the next axis of the frame
        let mut axes: Vec<V3> = Vec::with_capacity(3);
        let mut used: Vec<(&[Datum; 2], Row)> = Vec::with_capacity(3);
        for (faces, row) in rows {
            let left = axes
                .iter()
                .fold(row.way, |left, axis| left - *axis * axis.dot(row.way));
            if left.len() > LEANS && axes.len() < 3 {
                axes.push(tidied(left.unit()));
                used.push((faces, row));
            }
        }
        let [x, y, more @ ..] = axes.as_slice() else {
            return Err(Refused::NoSuchJoint(
                "no joint of Fusion slides in a plane without a turn",
            ));
        };
        let z = x.cross(*y);
        let splits = used.iter().map(|(_, row)| row.split());
        let splits = splits.collect::<Result<Vec<_>>>()?;
        let solve = |of: &dyn Fn(&Split) -> &Shift| -> Result<Vec<Shift>> {
            let mut found: Vec<Shift> = Vec::with_capacity(used.len());
            for (i, (_, row)) in used.iter().enumerate() {
                let mut left = of(&splits[i]).clone();
                for (axis, known) in axes.iter().zip(&found) {
                    left = left.minus(&known.times(tidied_number(row.way.dot(*axis)))?)?;
                }
                found.push(left.times(1.0 / tidied_number(row.way.dot(axes[i])))?);
            }
            Ok(found)
        };
        let sum = |parts: &[Shift], axes: &[V3]| -> Result<V3> {
            let mut sum = v3(0.0, 0.0, 0.0);
            for (part, axis) in parts.iter().zip(axes) {
                sum = sum + *axis * part.mm(self.recipe)?;
            }
            Ok(sum)
        };
        let back: Vec<V3> = axes.iter().map(|own| tidied(self.back(*own))).collect();
        let mut origins = [
            sum(&solve(&|own| &own.origins[0])?, &back)?,
            sum(&solve(&|own| &own.origins[1])?, &axes)?,
        ];
        let mut shift = solve(&|own| &own.offset)?;
        let kind = match more.first() {
            Some(third) => {
                shift[2] = shift[2].times(third.dot(z).signum())?;
                JointKind::Rigid
            }
            None => {
                // the free direction starts at the first of the faces
                let own_z = tidied(self.back(z));
                let start = now(used[0].0[0].at(), self.recipe)?;
                origins[0] = origins[0] + own_z * own_z.dot(start);
                origins[1] = origins[1] + z * z.dot(self.between.point(origins[0]));
                shift.push(Shift::default());
                JointKind::Slider
            }
        };
        let [x, y] = [*x, *y];
        let base = frame([x, y], origins[1])?;
        let seat = frame([back[0], back[1]], origins[0])?;
        let mut shift = shift.into_iter();
        let mut next = || shift.next().unwrap_or_default();
        Ok(Found {
            kind,
            seat,
            base,
            angle: Formula::amount(0.0, Kind::Angle)?,
            shift: [next(), next(), next()],
        })
    }

    /// The joint of two sides that turn around an axis, or are held at an angle around it
    fn around(
        &self,
        [own_up, up]: [V3; 2],
        axis: Option<&[Datum; 2]>,
        turn: &Turn<'_>,
    ) -> Result<Found> {
        let (own_x, x, angle) = match turn {
            Turn::Angle([first, second], angle) => {
                let [own_x, x] = [
                    tidied((*first - own_up * own_up.dot(*first)).unit()),
                    tidied((*second - up * up.dot(*second)).unit()),
                ];
                (own_x, x, self.signed([own_x, x], up, angle)?)
            }
            Turn::Free | Turn::Still => {
                let [x, _] = across(up);
                let own_x = self.back(x);
                let own_x = tidied((own_x - own_up * own_up.dot(own_x)).unit());
                (own_x, x, Formula::amount(0.0, Kind::Angle)?)
            }
        };
        let (own_y, y) = (own_up.cross(own_x), up.cross(x));

        // along the axis
        let mut plane = None;
        for own in self.asked {
            if let Asked::Planes {
                faces,
                gap,
                does_second_stay,
            } = own
            {
                let sense = faces[1].direction().vector().dot(up).signum();
                let gap = self.gap(faces, gap, *does_second_stay)?.times(sense)?;
                plane = Some(self.row(up, own_up, faces, gap)?.split()?);
                break;
            }
        }
        let mut origins = [v3(0.0, 0.0, 0.0); 2];
        let mut shift = Way::default();
        if let Some(split) = &plane {
            origins[0] = own_up * split.origins[0].mm(self.recipe)?;
            origins[1] = up * split.origins[1].mm(self.recipe)?;
            shift[2] = split.offset.clone();
        }

        // across it
        match axis {
            Some(axis) => {
                let far = [own_x, own_y].map(|own| part_along(axis[0].at(), own));
                let near = [x, y].map(|own| part_along(axis[1].at(), own));
                let [far_x, far_y] = far;
                let [near_x, near_y] = near;
                let (far, near) = ([far_x?, far_y?], [near_x?, near_y?]);
                if far.iter().all(Shift::is_fixed) {
                    origins[0] = origins[0]
                        + own_x * far[0].mm(self.recipe)?
                        + own_y * far[1].mm(self.recipe)?;
                } else {
                    let Turn::Angle(..) = turn else {
                        return Err(Refused::FirstAxisMoves);
                    };
                    let [far_x, far_y] = far;
                    let spin = Frame {
                        driven: Driven::default()
                            .after_spin(Spin::new(Direction::Z, angle.clone()))?,
                        turn: Placement::STILL,
                    };
                    let gone = spin.place(&[far_x, far_y, Shift::default()])?;
                    for (own, gone) in shift.iter_mut().zip(gone).take(2) {
                        *own = gone.times(-1.0)?;
                    }
                }
                for (i, (near, way)) in near.into_iter().zip([x, y]).enumerate() {
                    if near.is_fixed() {
                        origins[1] = origins[1] + way * near.mm(self.recipe)?;
                    } else {
                        shift[i] = near.plus(&shift[i])?;
                    }
                }
            }
            None => {
                let start = self.start()?;
                origins[0] = origins[0] + start - own_up * own_up.dot(start);
                let met = self.between.point(origins[0]);
                origins[1] = origins[1] + met - up * up.dot(met);
            }
        }
        if plane.is_none() {
            // the free slide starts at the middle of the first face
            origins[0] = origins[0] + own_up * own_up.dot(self.start()?);
            origins[1] = origins[1] + up * up.dot(self.between.point(origins[0]));
        }
        let kind = match (axis.is_some(), plane.is_some(), turn) {
            (true, true, Turn::Angle(..)) => JointKind::Rigid,
            (true, false, Turn::Angle(..)) => JointKind::Slider,
            (true, true, _) => JointKind::Revolute,
            (true, false, _) => JointKind::Cylindrical,
            (false, ..) => JointKind::Planar,
        };
        Ok(Found {
            kind,
            seat: frame([own_x, own_y], origins[0])?,
            base: frame([x, y], origins[1])?,
            angle,
            shift,
        })
    }

    /// Where the geometry of the first side is now
    fn start(&self) -> Result<V3> {
        for own in self.asked {
            if let Asked::Planes { faces, .. } | Asked::Axes(faces) = own {
                return Ok(now(faces[0].at(), self.recipe)?);
            }
        }
        Err(Refused::NoSuchJoint("no mate names a place"))
    }

    /// The angle of a mate with the sign of the side on which the model has it now. Mates only count
    /// from 0 to 180 degrees
    fn signed(&self, [own_x, x]: [V3; 2], up: V3, angle: &Formula) -> Result<Formula> {
        let turned = self.between.map().vector(own_x);
        let is = trig::atan2(x.cross(turned).dot(up), x.dot(turned)).to_degrees();
        let asked = self.recipe.stated(angle.clone(), Kind::Angle)?.value();
        let is_off = |own: f64| {
            let off = (own - is).rem_euclid(360.0);
            off.min(360.0 - off) > TURNS
        };
        if !is_off(asked) {
            Ok(angle.clone())
        } else if !is_off(-asked) {
            Ok(angle.clone().negated())
        } else {
            Err(Refused::NoSuchJoint(
                "its angle is not the one that the model has",
            ))
        }
    }
}

/// Two directions square to another one and to each other, along axes of the space where they can be
fn across(up: V3) -> [V3; 2] {
    let axes = [Direction::X, Direction::Y, Direction::Z].map(Direction::vector);
    let level = axes.iter().find(|own| own.dot(up).abs() < LEANS);
    let x = level.copied().unwrap_or_else(|| {
        let beside = if up.x.abs() < 0.9 { axes[0] } else { axes[1] };
        up.cross(beside).unit()
    });
    [x, up.cross(x)]
}

/// A number without the rounding around whole ones
fn tidied_number(own: f64) -> f64 {
    let whole = own.round();
    if (own - whole).abs() < LEANS {
        whole
    } else {
        own
    }
}

/// A direction without the rounding around the axes of its space
fn tidied(own: V3) -> V3 {
    v3(
        tidied_number(own.x),
        tidied_number(own.y),
        tidied_number(own.z),
    )
    .unit()
}

/// A frame from its first two axes and its origin
fn frame([x, y]: [V3; 2], origin: V3) -> Result<Placement> {
    let y = (y - x * x.dot(y)).unit();
    let map = Affine::from_columns(x, y, x.cross(y), origin);
    let map = map.map_err(eyre::Report::from)?;
    Ok(Placement::new(map).map_err(eyre::Report::from)?)
}
