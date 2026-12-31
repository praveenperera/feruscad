//! The form of gear teeth as formulas, like the engine computes them
//!
//! Angles inside of the formulas are plain numbers in radians, as an involute mixes them with lengths.
//! A flank is a chain of arcs through places on the exact curve

use std::f64::consts::PI;

use eyre::{Result, ensure};
use feruscad_kernel::GearKind;
use feruscad_kernel::trig::{atan2, hypot, sin_cos};

use super::super::super::formula::{Extreme, Formula as Expr, Function, Kind};
use super::super::super::range::Range;
use super::super::super::solve::middle_of;
use super::super::{SPECK, Translation};

/// Degrees in a radian
const RADIAN: f64 = 180.0 / PI;

/// The least slope between a foot and the involute that a step of Newton divides by
const LEAST_SLOPE: f64 = 1e-4;

/// How far an arc may be from the curve that it follows, in mm
const ARC_ERROR: f64 = 0.002;

/// The most arcs that follow one curve
const MOST_ARCS: usize = 8;

/// How far a cut goes out of the teeth, in modules
const PAST_TIP: f64 = 0.1;

/// How far a cut goes into the hole of a ring, in modules
const INTO_HOLE: f64 = 0.3;

/// The part of the roll to the tips of a ring at which its cut starts
const EARLY: f64 = 0.9;

/// The most of the space between two flanks that round feet take. A flat that never vanishes keeps the
/// parts of the outline for any size
const ROUNDED: f64 = 0.99;

/// How often a step of Newton improves an angle that has no formula
const ROUNDS: usize = 4;

pub(in super::super) fn number(of: f64) -> Result<Expr> {
    let own = Expr::amount(of.abs(), Kind::Number)?;
    Ok(if of < 0.0 { own.negated() } else { own })
}

/// The angle for a number of radians
pub(in super::super) fn angle(radians: Expr) -> Result<Expr> {
    Ok(radians * Expr::amount(RADIAN, Kind::Angle)?)
}

/// The number of radians in an angle
pub(in super::super) fn radians(angle: Expr) -> Result<Expr> {
    Ok(angle / Expr::amount(RADIAN, Kind::Angle)?)
}

fn arctan(of: Expr) -> Result<Expr> {
    radians(of.through(Function::Atan))
}

fn root(of: Expr) -> Expr {
    of.through(Function::Sqrt)
}

fn squared(of: &Expr) -> Expr {
    of.clone() * of.clone()
}

/// The sizes that a person states for a gear
pub(super) struct Sizes {
    pub kind: GearKind,
    pub teeth: Expr,
    pub module: Expr,
    pub pressure: Expr,
    pub backlash: Expr,
    pub clearance: Expr,
    pub tip_cut: Expr,
    pub shift: Expr,
}

/// The circles and angles of a gear. The tooth of a ring is the space between its teeth
pub(super) struct Wheel {
    pub kind: GearKind,
    pub teeth: Expr,
    pub module: Expr,
    sin: Expr,
    pub cos: Expr,
    pub tan: Expr,
    /// The pressure angle
    pub pressure: Expr,
    /// Half the angle from tooth to tooth
    pub half_gap: Expr,
    pub pitch: Expr,
    pub base: Expr,
    pub tip: Expr,
    pub root: Expr,
    pub half_tooth: Expr,
    /// Half the angle of a tooth on the base circle
    half_base: Expr,
    backlash: Expr,
    clearance: Expr,
    shift: Expr,
}

/// A place by its distance from the axis and its angle from the middle of a space
#[derive(Clone)]
pub(super) struct Spot {
    pub radius: Expr,
    pub turn: Expr,
}

/// How the upper side of a space goes on
pub(super) enum Reach {
    Line(Spot),
    Arc { middle: Spot, end: Spot },
}

/// The outline of the material that a cut takes out of a space between two teeth, by its upper side
/// from the inside out. The lower side mirrors it, and arcs around the axis join both at their ends
pub(super) struct Space {
    pub first: Spot,
    pub sides: Vec<Reach>,
    /// Where the involute meets the foot of the teeth
    pub flank: Expr,
}

/// The round tip of the rack that cuts the feet of an external gear
struct Cutter {
    round: Expr,
    /// The middle of the rounding
    u: Expr,
    v: Expr,
}

/// Where the foot of an external gear ends and its involute starts
struct Foot {
    /// The cutter and the angle around its rounding at which the involute takes over
    cut: Option<(Cutter, Expr)>,
    /// How far the involute has rolled there
    start: Expr,
}

type Curve<'c> = dyn Fn(Expr) -> Result<Spot> + 'c;

impl Wheel {
    /// The involute that bounds a space at a roll
    fn involute(&self, roll: Expr) -> Result<Spot> {
        let turned = roll.clone() - arctan(roll.clone())?;
        Ok(Spot {
            radius: self.base.clone() * root(number(1.0)? + squared(&roll)),
            turn: match self.kind {
                GearKind::External => self.half_gap.clone() - self.half_base.clone() + turned,
                GearKind::Internal => self.half_base.clone() - turned,
            },
        })
    }

    /// The roll at which the involute is at a radius, or 0 inside of the base circle
    fn roll_at(&self, radius: &Expr) -> Result<Expr> {
        let ratio = radius.clone() / self.base.clone();
        let zero = number(0.0)?;
        Ok(root(
            (squared(&ratio) - number(1.0)?).or(Extreme::Most, zero),
        ))
    }

    /// The numbers of the point where the rounding of the rack touches the foot
    fn mark(&self, cutter: &Cutter, around: &Expr) -> Result<Mark> {
        let [sin, cos, tan] =
            [Function::Sin, Function::Cos, Function::Tan].map(|own| around.clone().through(own));
        let u = cutter.u.clone() + cutter.round.clone() * sin;
        let v = cutter.v.clone() - cutter.round.clone() * cos.clone();
        let across = v.clone().negated() * tan;
        Ok(Mark {
            turned: (across.clone() - u) / self.pitch.clone(),
            up: self.root.clone() + cutter.round.clone() * (number(1.0)? - cos),
            across,
        })
    }
}

/// A place on a foot before the turn by which the rack has rolled
struct Mark {
    across: Expr,
    up: Expr,
    turned: Expr,
}

impl Mark {
    fn spot(self) -> Result<Spot> {
        let Self { across, up, turned } = self;
        Ok(Spot {
            radius: up.clone() * root(number(1.0)? + squared(&(across.clone() / up.clone()))),
            turn: arctan(across / up)? - turned,
        })
    }
}

impl Translation<'_> {
    /// A value with a name of its own, unless no size changes it
    pub(super) fn noted(&mut self, own: Expr, name: &str) -> Result<Expr> {
        if own.is_fixed() {
            return own.settled();
        }
        Ok(Expr::Size(self.generated(own, name)?))
    }

    fn noted_spot(&mut self, own: Spot, name: &str) -> Result<Spot> {
        Ok(Spot {
            radius: self.noted(own.radius, &format!("{name}_radius"))?,
            turn: self.noted(own.turn, &format!("{name}_turn"))?,
        })
    }

    pub(super) fn length_now(&self, own: &Expr) -> Result<f64> {
        Ok(self.recipe.stated(own.clone(), Kind::Length)?.value())
    }

    pub(super) fn number_now(&self, own: &Expr) -> Result<f64> {
        Ok(self.recipe.stated(own.clone(), Kind::Number)?.value())
    }

    /// Radius in mm and angle in radians of a place now
    fn spot_now(&self, own: &Spot) -> Result<[f64; 2]> {
        Ok([self.length_now(&own.radius)?, self.number_now(&own.turn)?])
    }

    pub(super) fn wheel(&mut self, name: &str, sizes: Sizes) -> Result<Wheel> {
        let Sizes {
            kind,
            teeth,
            module,
            pressure,
            backlash,
            clearance,
            tip_cut,
            shift,
        } = sizes;
        let one = || number(1.0);
        let label = |part: &str| format!("{name}_{part}");
        let [sin, cos, tan] = [
            (Function::Sin, "sin"),
            (Function::Cos, "cos"),
            (Function::Tan, "tan"),
        ]
        .map(|(own, part)| self.noted(pressure.clone().through(own), &label(part)));
        let (sin, cos, tan) = (sin?, cos?, tan?);
        let why = "the pressure angle is below 90 degrees";
        for own in [cos.clone(), one()? - sin.clone()] {
            self.holds(&own, Range::ABOVE_ZERO, name, why)?;
        }
        let half_gap = self.noted(number(PI)? / teeth.clone(), &label("half_gap"))?;
        let pitch = teeth.clone() * module.clone() / number(2.0)?;
        let pitch = self.noted(pitch, &label("pitch_radius"))?;
        let base = self.noted(pitch.clone() * cos.clone(), &label("base_radius"))?;
        let even = number(PI / 2.0)? + number(2.0)? * shift.clone() * tan.clone();
        let even = even / teeth.clone();
        let thinning = backlash.clone() / number(2.0)? / pitch.clone();
        let (tip, foot, half_tooth) = match kind {
            GearKind::External => (
                pitch.clone() + module.clone() * (one()? + shift.clone() - tip_cut),
                pitch.clone() - module.clone() * (one()? + clearance.clone() - shift.clone()),
                even - thinning,
            ),
            GearKind::Internal => (
                pitch.clone() - module.clone() * (one()? - shift.clone() - tip_cut),
                pitch.clone() + module.clone() * (one()? + clearance.clone() + shift.clone()),
                even + thinning,
            ),
        };
        let half_tooth = self.noted(half_tooth, &label("half_tooth"))?;
        let half_base = half_tooth.clone() + tan.clone() - radians(pressure.clone())?;
        let foot = self.noted(foot, &label("root_radius"))?;
        let why = "the feet of the teeth lie outside of the axis";
        self.holds(&foot, Range::ABOVE_ZERO, name, why)?;
        Ok(Wheel {
            kind,
            teeth,
            module,
            sin,
            cos,
            tan,
            pressure,
            half_gap,
            pitch,
            base,
            tip: self.noted(tip, &label("tip_radius"))?,
            root: foot,
            half_tooth,
            half_base: self.noted(half_base, &label("half_base"))?,
            backlash,
            clearance,
            shift,
        })
    }

    /// The material between two teeth
    pub(super) fn space(&mut self, name: &str, wheel: &Wheel) -> Result<Space> {
        match wheel.kind {
            GearKind::External => self.outer_space(name, wheel),
            GearKind::Internal => self.ring_space(name, wheel),
        }
    }

    fn outer_space(&mut self, name: &str, wheel: &Wheel) -> Result<Space> {
        let Foot { cut, start } = self.foot(name, wheel)?;
        let start_spot =
            self.noted_spot(wheel.involute(start.clone())?, &format!("{name}_flank"))?;
        let mut sides = Vec::new();
        let first = match &cut {
            None => start_spot.clone(),
            Some((cutter, last)) => {
                let along = |part: Expr| wheel.mark(cutter, &(last.clone() * part))?.spot();
                self.arcs(&mut sides, &format!("{name}_foot"), &along)?;
                if let Some(Reach::Arc { end, .. }) = sides.last_mut() {
                    *end = start_spot.clone();
                }
                Spot {
                    radius: wheel.root.clone(),
                    turn: cutter.u.clone() / wheel.pitch.clone(),
                }
            }
        };
        let past = wheel.tip.clone() + wheel.module.clone() * number(PAST_TIP)?;
        let outer = self.noted(past, &format!("{name}_past_tip"))?;
        let end = self.noted(wheel.roll_at(&outer)?, &format!("{name}_flank_end"))?;
        self.involutes(&mut sides, name, wheel, [&start, &end])?;
        Ok(Space {
            first,
            sides,
            flank: start_spot.radius,
        })
    }

    /// The arcs that follow an involute between two rolls
    fn involutes(
        &mut self,
        sides: &mut Vec<Reach>,
        name: &str,
        wheel: &Wheel,
        [from, to]: [&Expr; 2],
    ) -> Result<()> {
        let along = |part: Expr| wheel.involute(from.clone() + (to.clone() - from.clone()) * part);
        self.arcs(sides, &format!("{name}_flank"), &along)
    }

    /// Follows a curve over a parameter from 0 to 1 with as few arcs as are close to it now
    fn arcs(&mut self, sides: &mut Vec<Reach>, name: &str, curve: &Curve<'_>) -> Result<()> {
        let place = |own: f64| -> Result<[f64; 2]> {
            let [radius, turn] = self.spot_now(&curve(number(own)?)?)?;
            let (sin, cos) = sin_cos(turn);
            Ok([radius * cos, radius * sin])
        };
        let mut count = 1;
        loop {
            let mut off = 0.0_f64;
            for piece in 0..count {
                let at = |part: f64| place((piece as f64 + part) / count as f64);
                off = off.max(arc_error(at)?);
            }
            if off < ARC_ERROR {
                break;
            }
            ensure!(
                count < MOST_ARCS,
                "{MOST_ARCS} arcs are {off:.3} mm away from the side of a tooth"
            );
            count += 1;
        }
        for piece in 0..count {
            let [middle, end] = [1, 2].map(|half| {
                let part = 2 * piece + half;
                let own = curve(number(part as f64 / (2 * count) as f64)?)?;
                self.noted_spot(own, &format!("{name}_{part}"))
            });
            sides.push(Reach::Arc {
                middle: middle?,
                end: end?,
            });
        }
        Ok(())
    }

    /// The foot that a rack with a round tip leaves, in the form that it has now
    fn foot(&mut self, name: &str, wheel: &Wheel) -> Result<Foot> {
        let Wheel {
            sin,
            cos,
            tan,
            pitch,
            base,
            root: core,
            ..
        } = wheel;
        let (one, none) = (number(1.0)?, Expr::amount(0.0, Kind::Length)?);
        let label = |part: &str| format!("{name}_{part}");
        let depth = self.noted(pitch.clone() - core.clone(), &label("rack_depth"))?;
        let half = pitch.clone() * (wheel.half_gap.clone() - wheel.half_tooth.clone());
        let flat = self.noted(half - depth.clone() * tan.clone(), &label("rack_tip"))?;
        ensure!(
            self.length_now(&flat)? > SPECK,
            "the space between the teeth closes at the root"
        );
        let why = "the space between the teeth stays open at the root";
        self.holds(&flat, Range::ABOVE_ZERO, name, why)?;
        let gap = wheel.backlash.clone() * cos.clone();
        let end = pitch.clone() * squared(sin);
        let flank = depth.clone() - wheel.clearance.clone() * wheel.module.clone();
        let kept =
            (flank.clone() + gap * sin.clone()).or(Extreme::Least, end.or(Extreme::Most, flank));
        let room = (depth.clone() - kept).or(Extreme::Most, none);
        let most = flat.clone() * cos.clone() * number(ROUNDED)?;
        let round = room.or(Extreme::Least, most) / (one.clone() - sin.clone());
        let round = self.noted(round, &label("rack_round"))?;
        let u = flat + round.clone() * tan.clone() - round.clone() / cos.clone();
        let u = self.noted(u, &label("rack_middle"))?;
        let v = self.noted(round.clone() - depth, &label("rack_level"))?;
        let cutter = Cutter { round, u, v };
        let below = cutter.round.clone() * sin.clone() - cutter.v.clone();
        let start = pitch.clone() * sin.clone() - below / sin.clone();
        let bare = wheel.roll_at(core)?;
        let [now, base_now, core_now] = [&start, base, core].map(|own| self.length_now(own));
        let (now, base_now, core_now) = (now?, base_now?, core_now?);
        let quarter = Expr::amount(90.0, Kind::Angle)?;
        let last = quarter - wheel.pressure.clone();
        // with a gap at the flanks the rack often reaches just to the end of the involute, where
        // rounding decides about the sign
        if now >= -SPECK {
            let start = start.or(Extreme::Most, Expr::amount(0.0, Kind::Length)?);
            if hypot(now, base_now) <= core_now + SPECK {
                return Ok(Foot {
                    cut: None,
                    start: self.noted(bare, &label("flank_start"))?,
                });
            }
            return Ok(Foot {
                start: self.noted(start / base.clone(), &label("flank_start"))?,
                cut: Some((cutter, last)),
            });
        }
        let last = self.crossing(name, wheel, &cutter, &last)?;
        let radius = wheel.mark(&cutter, &last)?.spot()?.radius;
        if self.length_now(&radius)? <= core_now + SPECK {
            return Ok(Foot {
                cut: None,
                start: self.noted(bare, &label("flank_start"))?,
            });
        }
        let ratio = squared(&(radius / base.clone())) - one;
        let start = root(ratio.or(Extreme::Most, number(0.0)?));
        Ok(Foot {
            start: self.noted(start, &label("flank_start"))?,
            cut: Some((cutter, last)),
        })
    }

    /// The angle around the rounding of the rack where an undercut foot meets the involute
    ///
    /// It has no formula. So some steps of Newton go on from its place now
    fn crossing(
        &mut self,
        name: &str,
        wheel: &Wheel,
        cutter: &Cutter,
        last: &Expr,
    ) -> Result<Expr> {
        let place = |degrees: f64| -> Result<[f64; 2]> {
            let around = Expr::amount(degrees, Kind::Angle)?;
            self.spot_now(&wheel.mark(cutter, &around)?.spot()?)
        };
        let base = self.length_now(&wheel.base)?;
        let start = self.number_now(&wheel.involute(number(0.0)?)?.turn)?;
        let most = self.recipe.stated(last.clone(), Kind::Angle)?.value();
        let at_base = turning(0.0, most, |own| Ok(place(own)?[0] < base))?;
        let now = turning(at_base, most, |own| {
            let [radius, turn] = place(own)?;
            let far = radius / base;
            let roll = (far * far - 1.0).max(0.0).sqrt();
            Ok(turn > start + roll - atan2(roll, 1.0))
        })?;
        let [one, none] = [number(1.0)?, number(0.0)?];
        let mut around = Expr::amount(now, Kind::Angle)?;
        for round in 1..=ROUNDS {
            let label = |part: &str| format!("{name}_undercut_{part}_{round}");
            let [sin, cos, tan] = [Function::Sin, Function::Cos, Function::Tan]
                .map(|own| around.clone().through(own));
            let why = "an undercut foot meets the involute before the tip of the rack ends";
            self.holds(&cos, Range::ABOVE_ZERO, name, why)?;
            let Mark { across, up, turned } = wheel.mark(cutter, &around)?;
            let across = self.noted(across, &label("across"))?;
            let up = self.noted(up, &label("up"))?;
            let mark = Mark {
                across: across.clone(),
                up: up.clone(),
                turned,
            };
            let Spot { radius, turn } = self.noted_spot(mark.spot()?, &label("foot"))?;
            let ratio = squared(&(radius.clone() / wheel.base.clone())) - one.clone();
            let roll = self.noted(root(ratio.or(Extreme::Most, none.clone())), &label("roll"))?;
            let off = turn - wheel.involute(roll.clone())?.turn;
            let rises = cutter.round.clone() * sin.clone();
            let low = cutter.round.clone() * cos.clone() - cutter.v.clone();
            let moves = low / squared(&cos) - rises.clone() * tan;
            let moves = self.noted(moves, &label("moves"))?;
            let turns = (moves.clone() * up.clone() - across.clone() * rises.clone())
                / squared(&radius)
                - (moves.clone() - cutter.round.clone() * cos) / wheel.pitch.clone();
            let grows = (across * moves + up * rises) / squared(&radius);
            // the foot comes from beyond the involute. The slope is 0 where the undercut ends
            let steepest = number(LEAST_SLOPE)?.negated();
            let slope = (turns - roll * grows).or(Extreme::Least, steepest);
            let slope = self.noted(slope, &label("slope"))?;
            around = self.noted(around - angle(off / slope)?, &label("angle"))?;
        }
        let found = self.recipe.stated(around.clone(), Kind::Angle)?.value();
        ensure!(
            (found - now).abs() < 1e-6,
            "the undercut foot ends at {found} degrees and not at {now}"
        );
        Ok(around)
    }

    /// The roll at which the involute of an external gear starts
    pub(super) fn flank_start(&mut self, name: &str, wheel: &Wheel) -> Result<Expr> {
        Ok(self.foot(name, wheel)?.start)
    }

    fn ring_space(&mut self, name: &str, wheel: &Wheel) -> Result<Space> {
        let label = |part: &str| format!("{name}_{part}");
        let one = number(1.0)?;
        // below its base circle, a tooth of a ring goes straight to the middle
        let start = self.noted(
            wheel.roll_at(&wheel.tip)? * number(EARLY)?,
            &label("flank_start"),
        )?;
        let flank = self.noted_spot(wheel.involute(start.clone())?, &label("flank"))?;
        let lowest = flank.radius.clone().or(Extreme::Least, wheel.tip.clone());
        let hole = lowest - wheel.module.clone() * number(INTO_HOLE)?;
        let first = Spot {
            radius: self.noted(hole, &label("hole_radius"))?,
            turn: flank.turn.clone(),
        };
        let mut sides = vec![Reach::Line(flank)];

        let needed =
            wheel.pitch.clone() + wheel.module.clone() * (one.clone() + wheel.shift.clone());
        let gap = wheel.backlash.clone() * wheel.cos.clone();
        let long = wheel.base.clone() * wheel.roll_at(&needed)? + gap;
        let long = self.noted(long, &label("flank_length"))?;
        let why = "the flank of a ring is shorter than the radius at its feet";
        let left = wheel.root.clone() - long.clone();
        self.holds(&left, Range::ABOVE_ZERO, name, why)?;
        let beyond = squared(&wheel.root) - squared(&wheel.base) - squared(&long);
        let widest = beyond / (number(2.0)? * (wheel.root.clone() - long));
        let is_open = self.length_now(&widest)? > SPECK;
        if !is_open {
            let end = self.noted(wheel.roll_at(&wheel.root)?, &label("flank_end"))?;
            self.involutes(&mut sides, name, wheel, [&start, &end])?;
            return Ok(Space {
                first,
                sides,
                flank: wheel.root.clone(),
            });
        }
        let widest = self.noted(widest, &label("widest_corner"))?;
        let corner = |radius: &Expr| -> Result<Expr> {
            let middle = wheel.root.clone() - radius.clone();
            let turn = wheel.involute(wheel.roll_at(&middle)?)?.turn;
            Ok(turn - radius.clone() / wheel.base.clone())
        };
        let radius = match self.full_corner(name, wheel, &corner)? {
            Some(full) => {
                let own = widest.or(Extreme::Least, full * number(ROUNDED)?);
                self.noted(own, &label("corner_radius"))?
            }
            None => widest,
        };
        let middle = self.noted(
            wheel.root.clone() - radius.clone(),
            &label("corner_middle_radius"),
        )?;
        let why = "the corners of a ring lie outside of the axis";
        self.holds(&middle, Range::ABOVE_ZERO, name, why)?;
        let string = wheel.base.clone() * wheel.roll_at(&middle)? + radius.clone();
        let end = self.noted(string / wheel.base.clone(), &label("flank_end"))?;
        self.involutes(&mut sides, name, wheel, [&start, &end])?;
        let end = self.noted_spot(wheel.involute(end)?, &label("flank_end"))?;
        let turn = self.noted(corner(&radius)?, &label("corner_turn"))?;
        let last = Spot {
            radius: wheel.root.clone(),
            turn: turn.clone(),
        };
        // the corner starts square to the flank and ends straight out. Its middle lies between
        // both on a line through the middle of its circle
        let from = end.turn.clone() + number(PI / 2.0)?
            - arctan(self.noted(wheel.roll_at(&end.radius)?, &label("corner_roll"))?)?;
        let lean = (from - turn.clone()) / number(2.0)?;
        let lean = angle(lean)?;
        let along = middle.clone() + radius.clone() * lean.clone().through(Function::Cos);
        let beside = radius * lean.through(Function::Sin);
        let along = self.noted(along, &label("corner_along"))?;
        let beside = self.noted(beside, &label("corner_beside"))?;
        self.holds(&along, Range::ABOVE_ZERO, name, why)?;
        let ratio = beside / along.clone();
        let halfway = Spot {
            radius: along * root(one + squared(&ratio)),
            turn: turn + arctan(ratio)?,
        };
        sides.push(Reach::Arc {
            middle: self.noted_spot(halfway, &label("corner"))?,
            end: last,
        });
        Ok(Space {
            first,
            sides,
            flank: end.radius,
        })
    }

    /// The radius at which the corners of a ring meet in the middle of a space, by some steps of Newton
    /// from their radius now, or nothing for corners that never do
    fn full_corner(
        &mut self,
        name: &str,
        wheel: &Wheel,
        corner: &dyn Fn(&Expr) -> Result<Expr>,
    ) -> Result<Option<Expr>> {
        let most = self.length_now(&wheel.root)? - self.length_now(&wheel.base)?;
        let is_apart = |own: f64| {
            let corner = corner(&Expr::amount(own, Kind::Length)?)?;
            Ok(self.number_now(&corner)? > 0.0)
        };
        if is_apart(most)? {
            return Ok(None);
        }
        let now = turning(0.0, most, is_apart)?;
        let share = now / self.length_now(&wheel.module)?;
        let mut radius = self.noted(
            wheel.module.clone() * number(share)?,
            &format!("{name}_corner_radius_0"),
        )?;
        for round in 1..=ROUNDS {
            let label = |part: &str| format!("{name}_corner_{part}_{round}");
            let off = self.noted(corner(&radius)?, &label("turn"))?;
            let middle = wheel.root.clone() - radius.clone();
            let middle = self.noted(middle, &label("middle"))?;
            let why = "the corners of a ring lie outside of the axis";
            self.holds(&middle, Range::ABOVE_ZERO, name, why)?;
            let slope = wheel.roll_at(&middle)? / middle - number(1.0)? / wheel.base.clone();
            let why = "a larger corner of a ring always ends in another place";
            self.holds(&slope, Range::NOT_ZERO, name, why)?;
            radius = self.noted(radius - off / slope, &label("radius"))?;
        }
        let found = self.length_now(&radius)?;
        ensure!(
            (found - now).abs() < SPECK,
            "the corners of the ring have a radius of {found} mm and not {now} mm"
        );
        Ok(Some(radius))
    }
}

/// The value between two others at which a condition turns from true to false
pub(super) fn turning(low: f64, high: f64, under: impl Fn(f64) -> Result<bool>) -> Result<f64> {
    let (mut low, mut high) = (low, high);
    for _ in 0..60 {
        let middle = f64::midpoint(low, high);
        if under(middle)? {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(f64::midpoint(low, high))
}

/// How far a curve over 0 to 1 goes away from the arc through its ends and its middle
fn arc_error(curve: impl Fn(f64) -> Result<[f64; 2]>) -> Result<f64> {
    let ends = [curve(0.0)?, curve(0.5)?, curve(1.0)?];
    let center = middle_of(ends);
    let far = |[x, y]: [f64; 2]| hypot(x - center[0], y - center[1]);
    let radius = far(ends[0]);
    let mut most = 0.0_f64;
    for part in [0.125, 0.25, 0.375, 0.625, 0.75, 0.875] {
        most = most.max((far(curve(part)?) - radius).abs());
    }
    Ok(most)
}
