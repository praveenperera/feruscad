//! Brings two frames in any place into the form that a joint of Fusion keeps

use eyre::{Result, ensure, eyre};
use feruscad_kernel::{Affine, Placement, V3, trig, v3};

use super::super::formula::{Formula, Kind};
use super::super::model::assembly::{LEANS, Shift, Way, plus, turned};
use super::super::recipe::Recipe;
use super::{Along, Frame, Freedom, Joint, Origin, turn, turned_over, upright};
use crate::parametric::JointKind;

/// How far in mm and degrees the fitted joint may be from the one that was asked for
const SPECK: f64 = 1e-6;

/// Lengths and angles are given to this part of a mm or a degree, which drops the rounding of a few
/// steps
const STEPS: f64 = 1e9;

/// Two frames, and how the first one follows the second one. A slider slides along z
#[derive(Clone, Debug)]
pub(in super::super) struct Sides {
    pub kind: JointKind,
    /// The frames of both sides, each in the space of its component
    pub frames: [Placement; 2],
    /// How far the first frame is turned around z of the second one, and then how far it is along
    /// the axes of the second one
    pub angle: Formula,
    pub shift: Way,
}

impl Sides {
    /// Where the first side is in the space of the second one now
    pub fn now(&self, recipe: &Recipe) -> Result<Placement> {
        let [first, second] = self.frames;
        let angle = recipe.stated(self.angle.clone(), Kind::Angle)?.value();
        let [x, y, z] = self.shift.each_ref().map(|own| own.mm(recipe));
        let own = Affine::turn_z(angle).then(Affine::shift(v3(x?, y?, z?)));
        Ok(first.inverse().then(Placement::new(own)?).then(second))
    }

    fn freedom(&self) -> Freedom {
        match self.kind {
            JointKind::Rigid => Freedom::Rigid,
            JointKind::Revolute => Freedom::Revolute,
            JointKind::Slider => Freedom::Slider(Along::Z),
            JointKind::Cylindrical => Freedom::Cylindrical,
            JointKind::Planar => Freedom::Planar,
        }
    }

    /// Whether the joint holds the turn at an angle that no size changes. The axes of both frames can
    /// then have any names
    fn is_square(&self) -> bool {
        let is_held = matches!(self.kind, JointKind::Rigid | JointKind::Slider);
        is_held && self.angle.is_fixed()
    }
}

/// Two frames with their z along axes of their components, up to the sign
struct Laid {
    freedom: Freedom,
    frames: [Placement; 2],
    angle: Formula,
    shift: Way,
}

/// The joint that a file can state
pub(in super::super) fn fitted(sides: &Sides, recipe: &Recipe) -> Result<Joint<Formula>> {
    let joint = match laid(sides, recipe)? {
        Some(laid) => laid.joint()?,
        None if sides.kind == JointKind::Rigid && sides.is_square() => tilted(sides, recipe)?,
        None => {
            return Err(eyre!(
                "Fusion only finds the axis of a joint again if it lies along an axis of both components, and this {} joint has another one",
                sides.kind
            ));
        }
    };
    let now = joint.try_map(|slot, own| {
        let own = recipe.stated(own.clone(), slot.role.kind())?;
        Ok(own.value())
    })?;
    let [found, wanted] = [now.stands()?.first, sides.now(recipe)?].map(|own| own.map().columns());
    for (found, wanted) in found.into_iter().zip(wanted) {
        let off = (found - wanted).len();
        ensure!(off <= SPECK, "the joint in the file would be {off} off");
    }
    Ok(joint)
}

/// The first way to name the axes of the frames in which each z lies along an axis of its component
fn laid(sides: &Sides, recipe: &Recipe) -> Result<Option<Laid>> {
    let mut all = vec![Laid {
        freedom: sides.freedom(),
        frames: sides.frames,
        angle: sides.angle.clone(),
        shift: sides.shift.clone(),
    }];
    let mut square = Vec::with_capacity(2);
    if sides.is_square() {
        square.push(sides.clone());
        if sides.kind == JointKind::Rigid {
            square.push(parallel(sides, recipe)?);
        }
    }
    for own in &square {
        for up in [Along::Z, Along::X, Along::Y] {
            all.push(renamed(own, recipe, up)?);
        }
    }
    let mut turned_over = None;
    for own in all {
        let [Some(first), Some(second)] = own.frames.map(up_of) else {
            continue;
        };
        if first.is_reversed == second.is_reversed {
            return Ok(Some(own));
        }
        turned_over.get_or_insert(own);
    }
    Ok(turned_over)
}

/// The same frames with another one of their axes as z and no angle between them
fn renamed(sides: &Sides, recipe: &Recipe, up: Along) -> Result<Laid> {
    let [x, y, z] = [Along::X, Along::Y, Along::Z].map(Along::vector);
    let [a, b, c] = sides.shift.clone();
    let (names, shift, slide) = match up {
        Along::X => ([y, z, x], [b, c, a], Along::Y),
        Along::Y => ([z, x, y], [c, a, b], Along::X),
        Along::Z => ([x, y, z], [a, b, c], Along::Z),
    };
    let names = turn(names)?;
    let [first, second] = level(sides, recipe)?;
    Ok(Laid {
        freedom: match sides.freedom() {
            Freedom::Slider(_) => Freedom::Slider(slide),
            other => other,
        },
        frames: [names.then(first), names.then(second)],
        angle: Formula::amount(0.0, Kind::Angle)?,
        shift,
    })
}

/// The same rigid joint when the first frame stands like its component
fn parallel(sides: &Sides, recipe: &Recipe) -> Result<Sides> {
    let [first, second] = level(sides, recipe)?;
    let at = |own: Placement| {
        let [_, _, _, at] = own.map().columns();
        Placement::shift(at)
    };
    let turn = |own: Placement| Ok::<_, eyre::Report>(own.then(at(own)?.inverse()));
    let between = turn(first)?.inverse().then(turn(second)?);
    let shift = turned(&sides.shift, turn(second)?.then(between.inverse()))?;
    Ok(Sides {
        kind: sides.kind,
        frames: [at(first)?, between.then(at(second)?)],
        angle: angle(0.0)?,
        shift,
    })
}

/// The frames when the first one takes the fixed angle between them
fn level(sides: &Sides, recipe: &Recipe) -> Result<[Placement; 2]> {
    let [first, second] = sides.frames;
    let angle = recipe.stated(sides.angle.clone(), Kind::Angle)?.value();
    let back = Placement::new(Affine::turn_z(-angle))?;
    Ok([back.then(first), second])
}

/// The axis of the component that z of a frame lies along
#[derive(Clone, Copy)]
struct Up {
    axis: Along,
    is_reversed: bool,
}

fn up_of(frame: Placement) -> Option<Up> {
    let [_, _, up, _] = frame.map().columns();
    let mut all = [Along::X, Along::Y, Along::Z].into_iter();
    all.find_map(|axis| {
        let along = axis.vector().dot(up);
        let is_on = (up - axis.vector() * along).len() < LEANS;
        is_on.then_some(Up {
            axis,
            is_reversed: along < 0.0,
        })
    })
}

impl Laid {
    fn joint(self) -> Result<Joint<Formula>> {
        let Self {
            freedom,
            frames,
            angle,
            shift: [x, y, z],
        } = self;
        let is_reversed = |own: Placement| up_of(own).is_some_and(|up| up.is_reversed);
        let (frames, angle, shift) = if frames.into_iter().all(is_reversed) {
            // both frames turn over around their x, and the joint stays the same
            let over = turned_over()?;
            (
                frames.map(|own| over.then(own)),
                without_nothing(angle.negated())?,
                [x, y.times(-1.0)?, z.times(-1.0)?],
            )
        } else {
            (frames, angle, [x, y, z])
        };
        let [first, second] = frames.map(|own| {
            let up = up_of(own).ok_or_else(|| eyre!("a frame has no axis of its component"))?;
            framed(own, up)
        });
        Ok(Joint {
            freedom,
            frames: [first?, second?],
            tilt: None,
            angle,
            shift: lengths(shift)?,
        })
    }
}

/// A fixed frame whose z lies along an axis of its component
fn framed(frame: Placement, up: Up) -> Result<Frame<Formula>> {
    let base = upright(up.axis)?;
    let [x, _, _, _] = frame.then(base.inverse()).map().columns();
    let [_, _, _, origin] = frame.map().columns();
    let [along_x, along_y, along_z, _] = frame.map().columns();
    let shift = [along_x, along_y, along_z].map(|own| rounded(own.dot(origin)));
    let turn = rounded(trig::atan2(x.y, x.x).to_degrees());
    if up.axis == Along::Z && !up.is_reversed && turn == 0.0 && shift == [0.0; 3] {
        return Ok(Frame::Plain);
    }
    let [x, y, z] = shift.map(Shift::fixed);
    Ok(Frame::Origin(Origin {
        up: up.axis,
        is_flipped: up.is_reversed,
        turn: angle(turn)?,
        shift: lengths([x?, y?, z?])?,
    }))
}

/// A rigid joint whose frames share no axis with their components. One frame turns around z of its
/// component until both x axes lie along the line in which the ground planes meet, and the joint
/// tilts one around it
fn tilted(sides: &Sides, recipe: &Recipe) -> Result<Joint<Formula>> {
    let [first, second] = level(sides, recipe)?;
    let between = first.inverse().then(second);
    let [x, y, up, _] = between.map().columns();
    let (first_turn, second_turn) = (
        -trig::atan2(x.z, y.z).to_degrees(),
        trig::atan2(up.x, -up.y).to_degrees(),
    );
    let level = trig::hypot(up.x, up.y);
    let tilt = trig::atan2(level, up.z).to_degrees();

    let [first_turn, second_turn] = [first_turn, second_turn].map(rounded);
    let [_, _, _, first_at] = first.map().columns();
    let [_, _, _, second_at] = second.map().columns();
    let fixed = |own: V3| {
        let [x, y, z] = [own.x, own.y, own.z].map(Shift::fixed);
        Ok::<Way, eyre::Report>([x?, y?, z?])
    };
    // the offsets of the joint would run along axes whose turn no file of Fusion shows, so that the
    // second frame takes them
    let met = plus(&turned(&sides.shift, second)?, &fixed(second_at)?)?;
    let frame = |at: &Way, degrees: f64| {
        let back = Placement::new(Affine::turn_z(-degrees))?;
        Ok::<_, eyre::Report>(Frame::Origin(Origin {
            up: Along::Z,
            is_flipped: false,
            turn: angle(degrees)?,
            shift: lengths(turned(at, back)?)?,
        }))
    };
    Ok(Joint {
        freedom: Freedom::Rigid,
        frames: [
            frame(&fixed(first_at)?, first_turn)?,
            frame(&met, second_turn)?,
        ],
        tilt: Some(angle(rounded(tilt))?),
        angle: angle(0.0)?,
        shift: lengths(Way::default())?,
    })
}

/// A number without the rounding of a few steps, and without a negative 0
fn rounded(own: f64) -> f64 {
    (own * STEPS).round() / STEPS + 0.0
}

/// A signed angle that no size changes
fn angle(degrees: f64) -> Result<Formula> {
    let own = Formula::amount(degrees.abs(), Kind::Angle)?;
    Ok(if degrees < 0.0 { own.negated() } else { own })
}

/// A 0 without its sign, and anything else as it was
fn without_nothing(own: Formula) -> Result<Formula> {
    let nothing = angle(0.0)?;
    Ok(if own == nothing.clone().negated() {
        nothing
    } else {
        own
    })
}

fn lengths(way: Way) -> Result<[Formula; 3]> {
    let [x, y, z] = way.map(|own| match own.formula() {
        Some(own) => Ok(own.clone()),
        None => Formula::amount(0.0, Kind::Length),
    });
    Ok([x?, y?, z?])
}

#[cfg(test)]
mod tests;
