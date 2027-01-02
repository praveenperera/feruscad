//! Writes the worm of a worm drive
//!
//! The worm is a region that a sweep turns around the axis on its way, like a screw thread. A level
//! cut through it is a gear with a single slanted tooth, so its flanks there are involutes.
//!
//! The sizes of the drive say at which angle the thread has to be to mesh with its wheel. Another
//! angle of a thread is the same as another height, so the region keeps one angle in its sketch, and
//! sizes move the level where the sweep starts. What sticks out of the ends is cut off

use std::f64::consts::{FRAC_PI_2, PI};

use eyre::{Result, bail, ensure};
use feruscad_files::parametric::solid_op::{GearHand, ToothPlane};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Formula, Key, PlannedDirection, PlannedPlane, PlannedUndercut,
    PlannedWorm,
};
use feruscad_kernel::trig::{atan, atan2, cos, hypot, sin, tan};
use feruscad_kernel::{AtMost, LEAST_GEAR_RIM_MM};

use super::super::build::CHORD;
use super::super::formula::{Formula as Expr, Function, Kind};
use super::super::range::Range;
use super::super::recipe::{Along, BodyId, Part, PointId, Rule, SizeId, Sketch};
use super::super::solve::middle_of;
use super::gear::{FIT, angle, number, radians};
use super::grow::{Grown, Reached, Travel};
use super::outline::arc_through;
use super::place::{Axes, Extent, Extents, Frame, Shift, Span, turned_ahead};
use super::thread::Stand;
use super::{HALF, Translation, Unsupported};
use crate::Outcome;

/// How far an arc may be from the flank that it follows, in mm
const ARC_ERROR: f64 = 0.002;

/// The least arcs that follow a flank, so that a larger worm has enough of them after an edit
const LEAST_ARCS: usize = 4;

/// The most arcs that follow a flank
const MOST_ARCS: usize = 8;

/// The least that the sweep goes on past each end of the worm, in turns
const PAST: f64 = 0.25;

/// Where the source has the worm of a drive
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// On the origin, with the middle of its crest over x at the bottom
    Upright,
    /// Along y beside its wheel, turned so that both mesh
    Meshed,
}

/// The formulas of the source for how fast the thread of a worm rises
struct Rise {
    /// The module by the diameter
    slope: Formula,
    /// How far the thread goes in one turn, by pi
    advance: Formula,
    /// What stays above 0 while the thread rises at less than a right angle
    flatness: Option<Formula>,
}

impl Rise {
    fn of(own: &PlannedWorm) -> Self {
        let module = own.module.0.clone();
        let slope = module.clone() / own.worm_diameter.0.clone();
        match own.measured {
            ToothPlane::Transverse => Self {
                slope,
                advance: module,
                flatness: None,
            },
            ToothPlane::Normal => {
                let flatness = Formula::number(1.0) - slope.clone().squared();
                Self {
                    slope,
                    advance: module / flatness.clone().sqrt(),
                    flatness: Some(flatness),
                }
            }
        }
    }
}

/// The sizes that the source keeps above 0 before it makes a worm, each with why
pub(super) fn guarantees(own: &PlannedWorm) -> Vec<(Formula, &'static str)> {
    let mut all = vec![
        (own.module.0.clone(), "the module of a worm is above 0"),
        (
            own.worm_diameter.0.clone(),
            "the diameter of a worm is above 0",
        ),
        (own.worm_length.0.clone(), "the length of a worm is above 0"),
    ];
    let flatness = Rise::of(own).flatness;
    all.extend(flatness.map(|own| (own, "the module of a worm is below its diameter")));
    all
}

/// The sizes that the steps of a worm read. One on the origin has nothing of its wheel
pub(super) fn sizes(own: &PlannedWorm, place: Place) -> Vec<&Formula> {
    let mut all = vec![
        &own.module.0,
        &own.worm_diameter.0,
        &own.worm_length.0,
        &own.pressure_angle.0,
        &own.clearance.0,
        &own.backlash.0,
    ];
    all.extend(own.worm_bore.iter().map(|own| &own.0));
    match place {
        Place::Upright => {}
        Place::Meshed => all.extend([&own.wheel_teeth.0, &own.wheel_thickness.0]),
    }
    all
}

/// How far an involute turns away from a line that touches its base circle, in radians
fn unrolled(roll: &Expr) -> Result<Expr> {
    let turned = radians(roll.clone().through(Function::Atan))?;
    Ok(roll.clone() - turned)
}

/// How many times farther than the base circle an involute is after a roll
fn slanted(roll: &Expr) -> Result<Expr> {
    Ok((number(1.0)? + roll.clone() * roll.clone()).through(Function::Sqrt))
}

/// The flank of a worm in a level cut now, by how far its involute has rolled
#[derive(Clone, Copy)]
struct Flank {
    base: f64,
    /// The angle in radians from the middle of the crest to where the involute starts
    first: f64,
    /// The rolls at the crest and at the root
    ends: [f64; 2],
}

impl Flank {
    fn roll(&self, part: f64) -> f64 {
        let [tip, root] = self.ends;
        (root - tip).mul_add(part, tip)
    }

    /// The angle in radians and the radius of a part of the way in from the crest
    fn spot(&self, part: f64) -> [f64; 2] {
        let roll = self.roll(part);
        [
            self.first - (roll - atan(roll)),
            self.base * hypot(roll, 1.0),
        ]
    }

    fn at(&self, part: f64) -> [f64; 2] {
        let [turn, radius] = self.spot(part);
        [radius * cos(turn), radius * sin(turn)]
    }

    /// How far some arcs through places on the flank are from it at most, in mm
    fn error(&self, arcs: usize) -> f64 {
        const PARTS: usize = 8;
        let part = |of: usize, all: usize| of as f64 / all as f64;
        let errors = (0..arcs).flat_map(|arc| {
            let ends = [0, 1, 2].map(|step| self.at(part(2 * arc + step, 2 * arcs)));
            let [x, y] = middle_of(ends);
            let radius = hypot(ends[0][0] - x, ends[0][1] - y);
            (1..PARTS).map(move |step| {
                let at = self.at(part(PARTS * arc + step, PARTS * arcs));
                (hypot(at[0] - x, at[1] - y) - radius).abs()
            })
        });
        errors.fold(0.0, f64::max)
    }

    fn arcs(&self) -> Result<usize> {
        let found = (LEAST_ARCS..=MOST_ARCS).find(|&arcs| self.error(arcs) < ARC_ERROR);
        let Some(arcs) = found else {
            bail!("{MOST_ARCS} arcs do not follow the flank of the worm within {ARC_ERROR} mm");
        };
        Ok(arcs)
    }
}

/// Two places that mirror each other on the flanks of a section
#[derive(Clone, Copy)]
struct Spot {
    /// The angle of each from the middle of the crest
    turn: SizeId,
    /// How far both are from the axis
    radius: SizeId,
}

/// The circles of a section of a worm
#[derive(Clone, Copy)]
struct Circles {
    outer: SizeId,
    inner: SizeId,
    /// One that the thread never reaches
    beyond: SizeId,
}

/// The angle in the file, in degrees, of x of a plane that sizes do not turn
fn ahead_of(axes: Axes) -> Result<f64> {
    let [x, y] = axes.turned([1.0, 0.0], |own: f64| Ok(-own))?;
    Ok(atan2(y, x).to_degrees())
}

impl Translation<'_> {
    /// The flank of a worm with the sizes of now
    fn flank_now(&self, own: &PlannedWorm, rise: &Rise) -> Result<Flank> {
        let radius = self.value(&own.worm_diameter.0)? / 2.0;
        let module = self.value(&own.module.0)?;
        let outer = radius + module;
        let inner = radius - module * (1.0 + self.value(&own.clearance.0)?);
        let along = self.value(&rise.advance)? / 2.0;
        let pressure = self.value(&own.pressure_angle.0)?.to_radians();
        let steep = tan(pressure) / self.value(&rise.slope)?;
        let base = radius / hypot(steep, 1.0);
        ensure!(
            inner > base,
            "the core of the worm is thinner than the circle of {base:.3} mm where its flanks start"
        );
        let taken = self.value(&own.backlash.0)? / 2.0 + CHORD;
        let roll = |radius: f64| ((radius - base) * (radius + base)).sqrt() / base;
        let flank = Flank {
            base,
            first: FRAC_PI_2 - taken / along + (steep - atan(steep)),
            ends: [roll(outer), roll(inner)],
        };
        let [[crest, _], [root, _]] = [flank.spot(0.0), flank.spot(1.0)];
        ensure!(crest > 0.0, "the thread of the worm has no crest");
        ensure!(root < PI, "the worm has no space between its threads");
        Ok(flank)
    }

    /// The plane at the bottom of a worm, with x where the source counts its angle from
    fn bottom(own: &PlannedWorm, rise: &Rise, place: Place) -> PlannedPlane {
        match place {
            Place::Upright => PlannedPlane::xy_offset(Formula::mm(0.0)),
            Place::Meshed => {
                let wheel = rise.advance.clone() * own.wheel_teeth.0.clone() / 2.0;
                let center = [
                    wheel + own.worm_diameter.0.clone() / 2.0,
                    -own.worm_length.0.clone() / 2.0,
                    own.wheel_thickness.0.clone() / 2.0,
                ];
                let cardinal = PlannedDirection::Cardinal;
                PlannedPlane::facing(center, cardinal(CardinalAxis::PosY))
                    .with_x(cardinal(CardinalAxis::PosX))
            }
        }
    }

    /// A worm as a body, in a frame
    pub(super) fn worm(
        &mut self,
        name: &Key,
        own: &PlannedWorm,
        place: Place,
        beside: Frame,
    ) -> Result<Grown> {
        ensure!(
            own.starts.0.is_fixed(),
            Unsupported("a worm whose number of threads follows a parameter is unsupported".into())
        );
        ensure!(
            self.value(&own.starts.0)? == 1.0,
            Unsupported("a worm with more than one thread is unsupported".into())
        );
        let rise = Rise::of(own);
        let now = self.flank_now(own, &rise)?;
        for (size, why) in guarantees(own) {
            let size = self.expr(&size)?;
            self.holds(&size, Range::ABOVE_ZERO, name.as_str(), why)?;
        }

        let on = Self::bottom(own, &rise, place);
        let Some((laid, frame)) = self.placed_on(&on, beside, |laid| laid.axes.is_up)? else {
            bail!(Unsupported(
                "a rotation that follows parameters tilts the worm".into()
            ));
        };
        let tall = Shift::of(self.expr(&own.worm_length.0)?)?;
        let Reached { span, tall, .. } =
            self.reach(&laid, Travel::Along, tall, &format!("{name}_reach"))?;

        let lead = number(PI)? * self.expr(&rise.advance)?;
        let lead = self.generated(lead, &format!("{name}_lead"))?;
        let ahead = turned_ahead(laid.spin.clone(), ahead_of(laid.axes)?)?;
        let run_in = self.run_in(name, own, place, ahead, lead)?;
        let long = number(PAST)? * Expr::Size(lead);
        let long = Expr::Size(run_in) + Expr::Size(tall) + long;
        let long = self.generated(long, &format!("{name}_sweep_length"))?;
        let stand = Stand {
            name,
            low: laid.level.minus(&Shift::of(Expr::Size(run_in))?)?,
            laid,
            tall: long,
        };

        let (circles, spots) = self.worm_flanks(name, own, &rise, now.arcs()?)?;
        let is_left = own.hand == GearHand::Left;
        let body = self.helical(&stand, circles.inner, Expr::Size(lead), is_left, |work| {
            work.worm_section(&stand, circles, &spots)
        })?;
        if let Some(bore) = &own.worm_bore {
            let radius = self.size(&(bore.0.clone() / 2.0), &format!("{name}_bore_radius"))?;
            let low = stand.low.clone();
            self.round(&stand, body, radius, (low, long), Boolean::Cut)?;
        }
        let low = stand.laid.level.clone();
        self.round(&stand, body, circles.beyond, (low, tall), Boolean::Common)?;
        self.noted_worm(name, own)?;

        let far = Shift::of(Expr::Size(circles.outer))?;
        let [x, y] = stand.laid.at.each_ref().map(|own| Span::beside(own, &far));
        let extents = Extents::of(Extent([Some(x?), Some(y?), Some(span)]));
        Ok(Grown::new(body, frame, Vec::new(), extents, Vec::new()).within(FIT))
    }

    /// How far below the worm the sweep has to start for the thread to be at the right angle where the
    /// worm starts. The source counts that angle from one that the file has ahead of x
    fn run_in(
        &mut self,
        name: &Key,
        own: &PlannedWorm,
        place: Place,
        ahead: Expr,
        lead: SizeId,
    ) -> Result<SizeId> {
        let turns = ahead / Expr::amount(2.0 * HALF, Kind::Angle)?;
        let turns = match own.hand {
            GearHand::Right => turns,
            GearHand::Left => turns.negated(),
        };
        let turns = match place {
            Place::Upright => turns,
            Place::Meshed => {
                // at half the length of the worm, the crest lies opposite to a space of the wheel
                let helix = number(0.5 / PI)? * self.expr(&own.wheel_thickness.0)?
                    / self.expr(&own.worm_diameter.0)?;
                let half = number(0.5)? * self.expr(&own.worm_length.0)? / Expr::Size(lead);
                match own.hand {
                    GearHand::Right => turns - helix - half,
                    GearHand::Left => turns + helix - half,
                }
            }
        };
        let turns = Expr::Size(self.generated(turns, &format!("{name}_turns_ahead"))?);
        let whole = (turns.clone() - number(PAST)?).through(Function::Floor);
        let rest = self.generated(turns - whole, &format!("{name}_run_in_turns"))?;
        // what the whole turns below a number leave of it is never below 0
        let rest = Expr::Size(rest);
        ensure!(
            self.declare(&rest, Range::ABOVE_ZERO)?,
            "the sweep of the worm starts above it"
        );
        self.generated(rest * Expr::Size(lead), &format!("{name}_run_in"))
    }

    /// A round tool around the axis of a worm
    fn round(
        &mut self,
        stand: &Stand<'_>,
        body: BodyId,
        radius: SizeId,
        (low, tall): (Shift, SizeId),
        op: Boolean,
    ) -> Result<()> {
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, stand.name)?;
        self.ringed(&mut sketch, hub, radius, Sketch::curve)?;
        let sketch = self.recipe.sketch(sketch)?;
        let low = self.level(&low)?;
        self.recipe.raised(body, sketch, (low, tall, None), op)
    }

    /// The circles of a section, and places on its flanks evenly by how far the involute rolls from the
    /// crest to the root
    fn worm_flanks(
        &mut self,
        name: &Key,
        own: &PlannedWorm,
        rise: &Rise,
        arcs: usize,
    ) -> Result<(Circles, Vec<Spot>)> {
        let item = name.as_str();
        let (module, diameter) = (self.expr(&own.module.0)?, self.expr(&own.worm_diameter.0)?);
        let rolling = number(0.5)? * diameter;
        let outer = rolling.clone() + module.clone();
        let outer = self.generated(outer, &format!("{name}_outer_radius"))?;
        let foot = self.expr(&(own.clearance.0.clone() + Formula::number(1.0)))?;
        let inner = rolling.clone() - foot * module;
        let inner = self.generated(inner, &format!("{name}_root_radius"))?;
        let beyond = Expr::Size(outer) + Expr::amount(1.0, Kind::Length)?;
        let beyond = self.generated(beyond, &format!("{name}_beside"))?;
        self.holds(
            &Expr::Size(inner),
            Range::ABOVE_ZERO,
            item,
            "a worm has a core inside its root",
        )?;

        let pressure = self.expr(&own.pressure_angle.0)?.through(Function::Tan);
        let steep = pressure / self.expr(&rise.slope)?;
        let steep = Expr::Size(self.generated(steep, &format!("{name}_steepness"))?);
        let taken = self.expr(&own.backlash.0)? + Expr::amount(2.0 * CHORD, Kind::Length)?;
        let middle = number(FRAC_PI_2)? - taken / self.expr(&rise.advance)? + unrolled(&steep)?;
        let middle = Expr::Size(self.generated(middle, &format!("{name}_half_turn"))?);
        let base = rolling / slanted(&steep)?;
        let base = Expr::Size(self.generated(base, &format!("{name}_base_radius"))?);

        let mut rolls = Vec::new();
        for (radius, label) in [(outer, "crest"), (inner, "root")] {
            let share = Expr::Size(radius) / base.clone();
            let square = share.clone() * share - number(1.0)?;
            self.holds(
                &square,
                Range::ABOVE_ZERO,
                item,
                "a worm flank starts outside its base circle",
            )?;
            let roll = square.through(Function::Sqrt);
            rolls.push(Expr::Size(
                self.generated(roll, &format!("{name}_{label}_roll"))?,
            ));
        }
        let [tip, root] = [rolls[0].clone(), rolls[1].clone()];
        let last = 2 * arcs;
        let mut spots = Vec::new();
        for step in 0..=last {
            let roll = match step {
                0 => tip.clone(),
                _ if step == last => root.clone(),
                _ => {
                    let part = number(step as f64 / last as f64)?;
                    let roll = tip.clone() - part * (tip.clone() - root.clone());
                    Expr::Size(self.generated(roll, &format!("{name}_flank_roll_{step}"))?)
                }
            };
            let turn = angle(middle.clone() - unrolled(&roll)?)?;
            let turn = self.generated(turn, &format!("{name}_flank_angle_{step}"))?;
            let radius = match step {
                0 => outer,
                _ if step == last => inner,
                _ => {
                    let radius = base.clone() * slanted(&roll)?;
                    self.generated(radius, &format!("{name}_flank_radius_{step}"))?
                }
            };
            spots.push(Spot { turn, radius });
        }
        let circles = Circles {
            outer,
            inner,
            beyond,
        };
        Ok((circles, spots))
    }

    /// The outline of a worm whose crest is over x. Two distances from a corner beside the worm hold
    /// each point, which never change their side, and all arcs follow from three points
    fn worm_section(
        &mut self,
        stand: &Stand<'_>,
        circles: Circles,
        spots: &[Spot],
    ) -> Result<Sketch> {
        let name = stand.name;
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, name)?;
        let beside = circles.beyond;
        let wide = self.recipe.length(beside)?.mm();
        let [x, y] = sketch.place(hub);
        let corner = sketch.point(x - wide, y - wide);
        let [from, to] = [corner, hub].map(Part::Point);
        sketch.rules([Along::X, Along::Y].map(|along| Rule::Distance(from, to, along, beside)));
        let held = |sketch: &mut Sketch, [right, up]: [f64; 2], ways: [SizeId; 2]| -> PointId {
            let point = sketch.point(x - wide + right, y - wide + up);
            let to = Part::Point(point);
            let rules = [Along::X, Along::Y].into_iter().zip(ways);
            sketch.rules(rules.map(|(along, way)| Rule::Distance(from, to, along, way)));
            point
        };
        let way = |work: &mut Self, own: Expr, label: &str| -> Result<(f64, SizeId)> {
            let own = Expr::Size(beside) + own;
            let own = work.generated(own, &format!("{name}_{label}"))?;
            Ok((work.recipe.length(own)?.mm(), own))
        };
        let crest = way(self, Expr::Size(circles.outer), "crest_x")?;
        let root = way(self, Expr::Size(circles.inner).negated(), "root_x")?;
        let [tip, foot] =
            [crest, root].map(|(right, own)| held(&mut sketch, [right, wide], [own, beside]));
        let mut sides = [Vec::new(), Vec::new()];
        for (step, &Spot { turn, radius }) in spots.iter().enumerate() {
            let part = |own| Expr::Size(radius) * Expr::Size(turn).through(own);
            let (right, over) = way(self, part(Function::Cos), &format!("flank_{step}_x"))?;
            let rise = part(Function::Sin);
            for (side, rise, label) in [(0, rise.clone(), "ahead"), (1, rise.negated(), "behind")] {
                let (up, beside) = way(self, rise, &format!("{label}_{step}_y"))?;
                sides[side].push(held(&mut sketch, [right, up], [over, beside]));
            }
        }
        let [ahead, behind] = &sides;
        let last = spots.len() - 1;
        for side in &sides {
            for start in (0..last).step_by(2) {
                arc_through(&mut sketch, [side[start], side[start + 1], side[start + 2]])?;
            }
        }
        arc_through(&mut sketch, [behind[0], tip, ahead[0]])?;
        arc_through(&mut sketch, [ahead[last], foot, behind[last]])?;
        Ok(sketch)
    }

    /// The widest bore in mm that the source takes with the sizes of now, if an edit can pass it
    fn widest_bore(&self, own: &PlannedWorm) -> Result<Option<f64>> {
        let Some(bore) = &own.worm_bore else {
            return Ok(None);
        };
        let sizes = [&own.worm_diameter.0, &own.module.0, &own.clearance.0];
        if bore.0.is_fixed() && sizes.iter().all(|own| own.is_fixed()) {
            return Ok(None);
        }
        let [diameter, module, clearance] = sizes.map(|own| self.value(own));
        let root = diameter? - 2.0 * module? * (1.0 + clearance?);
        Ok(Some(AtMost(root - 2.0 * LEAST_GEAR_RIM_MM).number()))
    }

    fn noted_worm(&mut self, name: &Key, drive: &PlannedWorm) -> Result<()> {
        let widest = self.widest_bore(drive)?;
        let mut note = |reason, detail: &str| {
            let own = super::super::evidence(
                name.as_str(),
                "worm",
                crate::Origin::Inferred,
                Outcome::Translated,
                reason,
            );
            self.assumptions.push(own.detail(detail));
        };
        note(
            "start_level_of_sweep",
            "The section keeps its angle, and the sweep starts below the worm at the level from which the thread meets its wheel, so the worm stays in mesh when its sizes change",
        );
        note(
            "worm_limits",
            "The equations assume that the root stays outside of the circle where the flanks start, and that the thread keeps a crest and a space",
        );
        if let Some(widest) = widest {
            note(
                "worm_limits",
                &format!(
                    "The equations assume that the bore leaves at least {LEAST_GEAR_RIM_MM} mm of material inside the root of the thread. The source refuses less, and Fusion does not. With the sizes of now, the bore can be {widest} mm wide at most"
                ),
            );
        }
        if drive.undercut == PlannedUndercut::Refused {
            note(
                "undercut_not_refused",
                "The source refuses sizes that undercut the teeth of the wheel, which no equation of Fusion does",
            );
        }
        Ok(())
    }
}
