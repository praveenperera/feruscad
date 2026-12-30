//! Where the parts of an assembly go, as formulas of the sizes that all of them share

use eyre::{OptionExt, Result, WrapErr};
use feruscad_files::parametric::{Key, ParametricModel, PlannedPart, PlannedTransform};
use feruscad_kernel::{Affine, Direction, Placement, V3, trig, v3};

use super::super::formula::{Formula as Expr, Kind, Sign};
use super::super::recipe::{Recipe, Stated};
use super::Translation;
use super::grow::Motion;
use super::place::{Driven, Frame, LEANS, Shift, Spin, Way, is_same_turn, plus, turn_of, turned};

/// The place of one part as a joint between two frames, or a fixed one
#[derive(Clone, Debug)]
pub(in super::super) enum Place {
    /// No size moves it
    Fixed(Placement),
    /// Sizes move it
    Driven(Box<Joint>),
}

/// A frame of the assembly that a frame of the part follows at three lengths and an angle
#[derive(Clone, Debug)]
pub(in super::super) struct Joint {
    /// The frame of the assembly, which no size changes
    pub base: Placement,
    /// The frame of the part, which has the axis of the turn as its z
    pub seat: Placement,
    /// How far the part turns around z of the base
    pub angle: Stated,
    /// How far the part goes along the axes of the base
    pub shift: [Stated; 3],
}

/// Where a part is whose frame `seat` follows the frame `base` at an angle in degrees and three
/// lengths in mm
pub(in super::super) fn joined(
    [seat, base]: [Placement; 2],
    degrees: f64,
    [x, y, z]: [f64; 3],
) -> Result<Placement> {
    let own = Affine::turn_z(degrees).then(Affine::shift(v3(x, y, z)));
    Ok(seat.inverse().then(Placement::new(own)?).then(base))
}

impl Joint {
    /// Where the part is for an angle in degrees and three lengths in mm
    pub fn at(&self, degrees: f64, shift: [f64; 3]) -> Result<Placement> {
        joined([self.seat, self.base], degrees, shift)
    }

    /// Where the part is now
    pub fn now(&self) -> Result<Placement> {
        self.at(self.angle.value(), self.shift.each_ref().map(Stated::value))
    }
}

impl Place {
    /// Where the part is now
    pub fn now(&self) -> Result<Placement> {
        match self {
            Self::Fixed(place) => Ok(*place),
            Self::Driven(joint) => joint.now(),
        }
    }
}

/// A parameter that has no equation in the file, with the reason
pub(in super::super) type Omitted = (Key, String);

/// The parameters of a model as sizes of their own, and the places of its parts
pub(in super::super) struct Shared {
    /// The sizes, each once
    pub recipe: Recipe,
    /// Parameters that nothing in the file can use
    pub omitted: Vec<Omitted>,
}

/// All parameters of a model that the file can compute
pub(in super::super) fn parameters(model: &ParametricModel) -> Result<Shared> {
    let mut work = Translation::empty(model)?;
    let mut omitted = Vec::new();
    for (name, _) in model.parameters().formulas() {
        let own = feruscad_files::parametric::Formula::of(name);
        if let Err(error) = work.expr(&own) {
            omitted.push((name.clone(), format!("{error:#}")));
        }
    }
    Ok(Shared {
        recipe: work.recipe,
        omitted,
    })
}

/// The place of a part under a frame of its occurrence. It adds the sizes that it needs to the
/// recipe
pub(in super::super) fn place(
    model: &ParametricModel,
    recipe: &mut Recipe,
    part: &PlannedPart,
    occurrence: (&Key, Placement),
) -> Result<Place> {
    let mut work = Translation::empty(model)?;
    work.recipe = std::mem::take(recipe);
    let placed = work.placed(part.place.as_ref(), occurrence);
    *recipe = work.recipe;
    placed
}

impl<'a> Translation<'a> {
    fn empty(model: &'a ParametricModel) -> Result<Self> {
        let names = model.parameters().formulas().iter();
        Ok(Self {
            model,
            recipe: Recipe::with_names(names.map(|(name, _)| name.as_str()))?,
            milestones: Vec::new(),
            assumptions: Vec::new(),
        })
    }

    fn placed(
        &mut self,
        by: Option<&'a PlannedTransform>,
        (name, beyond): (&Key, Placement),
    ) -> Result<Place> {
        let mut motions = Vec::new();
        if let Some(by) = by {
            self.flat(by, &mut motions)?;
        }
        let (mut driven, mut fixed) = (Driven::default(), beyond);
        for motion in motions.iter().rev() {
            driven = self
                .before(&driven, motion)
                .wrap_err_with(|| format!("the place of {name}"))?;
            if let Motion::Fixed(by) = motion {
                fixed = by.then(fixed);
            }
        }
        let shift = Frame {
            driven: driven.clone(),
            turn: Placement::STILL,
        }
        .place(&Way::default())?;
        if !driven.is_spinning() && shift.iter().all(Shift::is_fixed) {
            let [x, y, z] = shift.each_ref().map(|own| own.mm(&self.recipe));
            let driven = Placement::shift(v3(x?, y?, z?))?;
            return Ok(Place::Fixed(driven.then(fixed)));
        }

        // the fixed turn comes first and the fixed shift last, so that the origin of the part goes
        // to a place and an angle that the file can state
        let turn = turn_of(fixed)?;
        let [_, _, _, far] = fixed.map().columns();
        let far = [far.x, far.y, far.z].map(Shift::fixed);
        let [x, y, z] = far;
        let shift = plus(&turned(&shift, turn)?, &[x?, y?, z?])?;
        let spin = driven.spin().map(|spin| {
            let axis = turn.map().vector(spin.axis().vector());
            let angle = spin.around(spin.axis().vector());
            let angle = angle.ok_or_eyre("a turn has no axis")?;
            Ok::<_, eyre::Report>(Spin::new(Direction::new(axis)?, angle))
        });
        let (base, angle) = match spin.transpose()? {
            None => (Placement::STILL, None),
            Some(spin) => {
                let (base, angle) = upright(&spin)?;
                (base, Some(angle))
            }
        };
        let (seat, ahead) = match level_turn(turn) {
            Some(degrees) if is_same_turn(base, Placement::STILL) => (Placement::STILL, degrees),
            _ => (base.then(turn.inverse()), 0.0),
        };
        let angle = turned_ahead(angle, ahead)?;
        let [x, y, z] = turned(&shift, base.inverse())?;
        let mut length = |own: Shift, axis: &str| {
            let own = own.formula().cloned();
            let own = own.map_or_else(|| Expr::amount(0.0, Kind::Length), Ok)?;
            self.stated(own, Kind::Length, &format!("{name}_{axis}"))
        };
        let shift = [length(x, "x")?, length(y, "y")?, length(z, "z")?];
        Ok(Place::Driven(Box::new(Joint {
            base,
            seat,
            angle: self.stated(angle, Kind::Angle, &format!("{name}_angle"))?,
            shift,
        })))
    }
}

/// The angle in degrees of a turn around z, or nothing for a turn around another axis
fn level_turn(turn: Placement) -> Option<f64> {
    let [x, _, z, _] = turn.map().columns();
    if (z - Direction::Z.vector()).len() > LEANS {
        return None;
    }
    // whole angles come back as they were
    const STEPS: f64 = 1e9;
    let degrees = trig::atan2(x.y, x.x).to_degrees();
    Some((degrees * STEPS).round() / STEPS)
}

/// An angle after a fixed one
fn turned_ahead(angle: Option<Expr>, degrees: f64) -> Result<Expr> {
    let fixed = Expr::amount(degrees.abs(), Kind::Angle)?;
    let sign = if degrees < 0.0 {
        Sign::Minus
    } else {
        Sign::Plus
    };
    Ok(match angle {
        None if degrees < 0.0 => fixed.negated(),
        None => fixed,
        Some(own) if degrees == 0.0 => own,
        Some(own) => own.both(sign, fixed),
    })
}

/// A frame with the axis of a turn as its z, and the angle around that. A turn around an axis of
/// the assembly gets these axes in another order, so that the frame has no rounding
fn upright(spin: &Spin) -> Result<(Placement, Expr)> {
    let [x, y, z] = [Direction::X, Direction::Y, Direction::Z].map(|own| own.vector());
    for (own, columns) in [(z, [x, y, z]), (x, [y, z, x]), (y, [z, x, y])] {
        if let Some(angle) = spin.around(own) {
            return Ok((frame(columns)?, angle));
        }
    }
    let up = spin.axis().vector();
    let beside = if up.x.abs() < 0.9 { x } else { y };
    let across = Direction::new(up.cross(beside))?.vector();
    let angle = spin.around(up).ok_or_eyre("a turn has no axis")?;
    Ok((frame([across, up.cross(across), up])?, angle))
}

fn frame([x, y, z]: [V3; 3]) -> Result<Placement> {
    let origin = v3(0.0, 0.0, 0.0);
    Ok(Placement::new(Affine::from_columns(x, y, z, origin)?)?)
}
