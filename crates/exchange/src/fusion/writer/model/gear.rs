//! Writes a gear as a round blank with one cut between two teeth that the file repeats around the
//! axis
//!
//! The outline of the cut follows the exact tooth form with arcs through computed places

mod tooth;

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{
    Boolean, Formula, Key, PlannedGear, PlannedGearKind, PlannedLean, PlannedTooth, PlannedTrain,
    PlannedTrainMember, PlannedUndercut,
};
use feruscad_kernel::trig::cos;
use feruscad_kernel::{
    FaceName, GearGeometry, GearKind, GearSpec, GivesWay, PlanetaryGear, PlanetaryGearOptions,
    PlanetarySpec, RingWall, planetary_gear,
};

use super::super::formula::{Extreme, Formula as Expr, Function, Kind};
use super::super::range::Range;
use super::super::recipe::{Along, Curve, CurveId, Part, PointId, Rule, SizeId, Sketch};
use super::grow::{Grown, Reached, Travel};
use super::outline::arc_through;
use super::place::{Extent, Extents, Frame, Laid, Shift, Span};
use super::{SPECK, Translation};
use crate::Outcome;
use tooth::{Reach, Sizes, Space, Spot, Wheel, angle, number};

/// How far a gear of the file may be from the one of the engine, in mm. Both are drawn with facets,
/// which are up to 0.01 mm away from the surface
pub(super) const FIT: f64 = 0.03;

/// How far the ends of a tooth in the ring may be cut before it counts, in modules
const TRIMMED: f64 = 1e-9;

/// How many modules the tips of a ring go past the flanks of its planets before that counts
const SPARE: f64 = 1e-3;

/// How often a step of Newton improves an angle that has no formula
const ROUNDS: usize = 4;

/// The side of the middle of a space
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Upper,
    Lower,
}

/// What holds a place of an outline
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Its way from the axis
    Alone,
    /// An arc around the axis from another place, and its way in one direction
    OnCircle,
}

/// A gear with the circle that its blank needs beside those of the teeth
struct Toothed {
    wheel: Wheel,
    /// The outer radius of a ring
    outside: Option<Expr>,
    /// What the engine computes for the same gear
    now: GearGeometry,
}

/// Fails for a gear that has no straight teeth
pub(super) fn supported(gear: &PlannedGear) -> Result<()> {
    match gear.tooth.lean {
        PlannedLean::Straight => Ok(()),
        PlannedLean::Helical { .. } | PlannedLean::Herringbone { .. } => bail!(
            "teeth that wind around the axis are unsupported, as only screw threads are written as a sweep that turns"
        ),
    }
}

impl Translation<'_> {
    /// A gear as a body, in a frame
    pub(super) fn geared(
        &mut self,
        name: &Key,
        gear: &PlannedGear,
        beside: Frame,
    ) -> Result<Grown> {
        supported(gear)?;
        let Toothed {
            wheel,
            outside,
            now,
        } = match &gear.kind {
            PlannedGearKind::External { teeth, shift } => {
                self.single(name, gear, (GearKind::External, teeth, shift))?
            }
            PlannedGearKind::Internal { teeth, shift, rim } => {
                let mut own = self.single(name, gear, (GearKind::Internal, teeth, shift))?;
                own.outside = Some(own.wheel.pitch.clone() + self.expr(rim)?);
                own
            }
            PlannedGearKind::Planetary { train, member } => {
                self.member(name, gear, train, member)?
            }
        };
        self.agrees(&wheel, &now)?;
        let space = self.space(&format!("{name}_tooth"), &wheel)?;
        let flank = self.length_now(&space.flank)?;
        ensure!(
            (flank - now.flank_radius()).abs() < FIT,
            "the flanks end at {flank} mm and not at {} mm",
            now.flank_radius()
        );
        self.noted_form(name, gear, &now);

        let stand = self.placed_on(&gear.on, beside, |_| true)?;
        let (laid, frame) =
            stand.ok_or_eyre("a rotation that follows parameters tilts the gear")?;

        let height = self.travel(&gear.thickness)?;
        let label = format!("{name}_thickness");
        let Reached {
            span,
            far: end,
            tall,
        } = self.reach(&laid, Travel::Along, height, &label)?;
        let start = span.low.formula().cloned();
        let start = start.map(|low| self.stated(low, Kind::Length, "level"));
        let start = start.transpose()?;

        let mut blank = Sketch::default();
        let hub = self.hub(&mut blank, &laid, name)?;
        let far = outside.clone().unwrap_or_else(|| wheel.tip.clone());
        let circles = [
            outside.map(|own| (own, "outer_radius")),
            Some((wheel.tip.clone(), "tip_radius")),
        ];
        for (own, part) in circles.into_iter().flatten() {
            let radius = self.generated(own, &format!("{name}_{part}"))?;
            self.ringed(&mut blank, hub, radius, Sketch::curve)?;
        }
        if let PlannedGearKind::Planetary {
            member:
                PlannedTrainMember::Sun { bore: Some(bore) }
                | PlannedTrainMember::Planet { bore: Some(bore) },
            ..
        } = &gear.kind
        {
            let radius = self.expr(bore)? / number(2.)?;
            let size = self.generated(radius, &format!("{name}_bore_radius"))?;
            self.ringed(&mut blank, hub, size, Sketch::curve)?;
        }
        let drawn = self.recipe.sketch(blank)?;
        let body = self.recipe.extrude(drawn, start.clone(), tall)?;

        let mut cut = Sketch::default();
        let hub = self.hub(&mut cut, &laid, name)?;
        let pitch = self.generated(wheel.pitch.clone(), &format!("{name}_pitch_radius"))?;
        let around = self.ringed(&mut cut, hub, pitch, Sketch::guide)?;
        Outliner {
            work: self,
            sketch: &mut cut,
            laid: &laid,
            hub,
            wheel: &wheel,
            name: format!("{name}_tooth"),
            count: 0,
            sizes: Vec::new(),
        }
        .space(&space)?;
        let drawn = self.recipe.sketch(cut)?;
        self.recipe
            .raised(body, drawn, (start, tall, None), Boolean::Cut)?;
        let count = self.stated(wheel.teeth, Kind::Number, "count")?;
        self.recipe.around(around, count, None)?;

        let far = Shift::of(far)?;
        let [x, y] = laid.at.each_ref().map(|own| Span::beside(own, &far));
        let own = FaceName::feature(name.as_str());
        let levels = vec![(own.start(), laid.level.clone()), (own.end(), end)];
        let extents = Extents::of(Extent([Some(x?), Some(y?), Some(span)]));
        Ok(Grown::new(body, frame, levels, extents, Vec::new()).within(FIT))
    }

    /// The place of an axis in a sketch
    pub(super) fn hub(&mut self, sketch: &mut Sketch, laid: &Laid, name: &Key) -> Result<PointId> {
        let [x, y] = &laid.at;
        let hub = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
        self.pinned(sketch, Part::Origin, hub, [x, y], &format!("{name}_hub"))?;
        Ok(hub)
    }

    /// Adds a circle with a radius that a size drives
    pub(super) fn ringed(
        &self,
        sketch: &mut Sketch,
        center: PointId,
        size: SizeId,
        add: fn(&mut Sketch, Curve) -> CurveId,
    ) -> Result<CurveId> {
        let radius = self.recipe.length(size)?;
        let circle = add(sketch, Curve::Circle { center, radius });
        sketch.rules([Rule::Radius(circle, size)]);
        Ok(circle)
    }

    fn sizes(
        &mut self,
        tooth: &PlannedTooth,
        (kind, teeth, shift): (GearKind, Expr, Expr),
    ) -> Result<Sizes> {
        Ok(Sizes {
            kind,
            teeth,
            shift,
            module: self.expr(&tooth.module)?,
            pressure: self.expr(&tooth.pressure_angle)?,
            backlash: self.expr(&tooth.backlash)?,
            clearance: self.expr(&tooth.clearance)?,
            tip_cut: self.expr(&tooth.tip_cut)?,
        })
    }

    fn single(
        &mut self,
        name: &Key,
        gear: &PlannedGear,
        (kind, teeth, shift): (GearKind, &Formula, &Formula),
    ) -> Result<Toothed> {
        let tooth = &gear.tooth;
        let spec = GearSpec {
            plane: tooth.measured,
            pressure_angle: self.value(&tooth.pressure_angle)?,
            shift: self.value(shift)?,
            clearance: self.value(&tooth.clearance)?,
            flank_thinning: self.value(&tooth.backlash)? / 2.0,
            tip_cut: self.value(&tooth.tip_cut)?,
            ..GearSpec::new(self.count(teeth)?, self.value(&tooth.module)?)
        };
        let own = (kind, self.expr(teeth)?, self.expr(shift)?);
        let sizes = self.sizes(tooth, own)?;
        Ok(Toothed {
            wheel: self.wheel(name.as_str(), sizes)?,
            outside: None,
            now: GearGeometry::new(spec, kind)?,
        })
    }

    fn count(&self, of: &Formula) -> Result<usize> {
        let own = self.value(of)?;
        ensure!(own >= 0.0 && own.fract() == 0.0, "{of} is no count");
        Ok(own as usize)
    }

    /// The whole train as the engine makes it now
    fn train(&self, gear: &PlannedGear, train: &PlannedTrain) -> Result<PlanetaryGear> {
        Ok(planetary_gear(self.train_now(gear, train)?)?)
    }

    fn train_now(&self, gear: &PlannedGear, train: &PlannedTrain) -> Result<PlanetaryGearOptions> {
        let tooth = &gear.tooth;
        let [sun_shift, planet_shift] =
            [&train.sun_shift, &train.planet_shift].map(|own| self.value(own));
        let (sun_shift, planet_shift) = (sun_shift?, planet_shift?);
        let spec = PlanetarySpec {
            plane: tooth.measured,
            pressure_angle: self.value(&tooth.pressure_angle)?,
            sun_shift,
            planet_shift,
            tip_cut: self.value(&tooth.tip_cut)?,
            ..PlanetarySpec::new(
                self.value(&tooth.module)?,
                self.count(&train.sun_teeth)?,
                self.count(&train.planet_teeth)?,
                self.count(&train.planets)?,
            )
        };
        Ok(PlanetaryGearOptions {
            clearance: self.value(&tooth.clearance)?,
            gives_way: train.gives_way,
            backlash: self.value(&tooth.backlash)?,
            ring_shift: sun_shift + 2.0 * planet_shift,
            ring_wall: Some(RingWall::Rim(self.value(&tooth.module)?)),
            ..PlanetaryGearOptions::new(spec, self.value(&gear.thickness)?)
        })
    }

    fn member(
        &mut self,
        name: &Key,
        gear: &PlannedGear,
        train: &PlannedTrain,
        member: &PlannedTrainMember,
    ) -> Result<Toothed> {
        let tooth = &gear.tooth;
        let made = self.train(gear, train)?;
        let external = GearKind::External;
        let rim = match member {
            PlannedTrainMember::Sun { .. } => {
                let own = (
                    external,
                    self.expr(&train.sun_teeth)?,
                    self.expr(&train.sun_shift)?,
                );
                let sizes = self.sizes(tooth, own)?;
                return Ok(Toothed {
                    wheel: self.wheel(name.as_str(), sizes)?,
                    outside: None,
                    now: made.sun.geometry,
                });
            }
            PlannedTrainMember::Planet { .. } => {
                let relief = made.planet.geometry.spec().foot_relief;
                ensure!(
                    relief == 0.0,
                    "the feet of the planets are hollowed by a search that has no formula"
                );
                if train.gives_way == GivesWay::InnerFeet {
                    self.assumed_form(
                        name,
                        "feet_without_relief",
                        "The feet of the planets need no relief for the ring now, and the file adds none after an edit",
                    );
                }
                let teeth = self.expr(&train.planet_teeth)?;
                let own = (external, teeth, self.expr(&train.planet_shift)?);
                let sizes = self.sizes(tooth, own)?;
                return Ok(Toothed {
                    wheel: self.wheel(name.as_str(), sizes)?,
                    outside: None,
                    now: made.planet.geometry,
                });
            }
            PlannedTrainMember::Ring { rim } => rim,
        };
        let two = || number(2.0);
        let [sun_teeth, planet_teeth, sun_shift, planet_shift] = [
            &train.sun_teeth,
            &train.planet_teeth,
            &train.sun_shift,
            &train.planet_shift,
        ]
        .map(|own| self.expr(own));
        let (sun_teeth, planet_teeth) = (sun_teeth?, planet_teeth?);
        let (sun_shift, planet_shift) = (sun_shift?, planet_shift?);
        let teeth = sun_teeth.clone() + two()? * planet_teeth.clone();
        let teeth = self.noted(teeth, &format!("{name}_teeth"))?;
        let shift = sun_shift.clone() + two()? * planet_shift.clone();
        let shift = self.noted(shift, &format!("{name}_shift"))?;
        let sizes = self.sizes(tooth, (GearKind::Internal, teeth, shift))?;
        let mut wheel = self.wheel(name.as_str(), sizes)?;
        let trimmed = made.ring.geometry.spec().tip_cut - self.value(&tooth.tip_cut)?;
        let is_settled = self.trim_is_settled(tooth, train)?;
        if train.gives_way == GivesWay::RingTips && (trimmed > TRIMMED || !is_settled) {
            let label = format!("{name}_planet");
            let own = (external, planet_teeth.clone(), planet_shift.clone());
            let sizes = self.sizes(tooth, own)?;
            let planet = self.wheel(&label, sizes)?;
            let start = self.flank_start(&label, &planet)?;
            let shifts = sun_shift + planet_shift;
            let cos = if shifts.is_fixed() && self.number_now(&shifts)? == 0.0 {
                wheel.cos.clone()
            } else {
                let all = sun_teeth.clone() + planet_teeth.clone();
                self.working_cos(name, &wheel, two()? * shifts / all)?
            };
            let sun_base = planet.base.clone() * sun_teeth / planet_teeth;
            let distance = (sun_base + planet.base.clone()) / cos;
            let distance = self.noted(distance, &format!("{name}_center_distance"))?;
            let apart = wheel.base.clone() - planet.base.clone();
            let ratio = apart / distance.clone();
            let lean = number(1.0)? - ratio.clone() * ratio;
            let why = "the centers of two gears that run together are farther apart than their base circles differ";
            self.holds(&lean, Range::NOT_BELOW_ZERO, name.as_str(), why)?;
            let across = distance * lean.through(Function::Sqrt);
            let reach = (across + planet.base * start) / wheel.base.clone();
            let tip = (number(1.0)? + reach.clone() * reach).through(Function::Sqrt);
            let needed = self.noted(wheel.base.clone() * tip, &format!("{name}_trimmed_radius"))?;
            wheel.tip = if is_settled {
                self.assumed_form(
                    name,
                    "tips_end_at_planet_flanks",
                    "The teeth of the ring end where the flanks of the planets start, as they have to now",
                );
                needed
            } else {
                self.trimmed(name, (gear, train), &wheel, needed)?
            };
        }
        let outside = wheel.root.clone() + self.expr(rim)?;
        Ok(Toothed {
            wheel,
            outside: Some(outside),
            now: made.ring.geometry,
        })
    }

    /// Whether no edit can change if the source shortens the teeth of a ring for its planets
    fn trim_is_settled(&mut self, tooth: &PlannedTooth, train: &PlannedTrain) -> Result<bool> {
        for own in [
            &train.sun_teeth,
            &train.planet_teeth,
            &train.sun_shift,
            &train.planet_shift,
            &tooth.pressure_angle,
            &tooth.clearance,
            &tooth.tip_cut,
        ] {
            if !self.expr(own)?.is_fixed() {
                return Ok(false);
            }
        }
        // all other sizes grow with the module
        let has_ratio = self.value(&tooth.backlash)? == 0.0 || self.expr(&tooth.module)?.is_fixed();
        Ok(has_ratio && self.expr(&tooth.backlash)?.is_fixed())
    }

    /// The tips of a ring whose teeth the source shortens to `needed`, but only while they would
    /// press on the feet of the planets
    ///
    /// Teeth that end a little further in than `needed` can still pass the feet, which the engine
    /// finds out along the way of a tip. How far that goes has no formula
    fn trimmed(
        &mut self,
        name: &Key,
        (gear, train): (&PlannedGear, &PlannedTrain),
        wheel: &Wheel,
        needed: Expr,
    ) -> Result<Expr> {
        let missing = (needed.clone() - wheel.tip.clone()) / wheel.module.clone();
        let most = self.number_now(&missing)? + self.value(&gear.tooth.tip_cut)?;
        let spare = if most > 0.0 {
            most - self.least_cut(gear, train, most)?
        } else {
            0.0
        };
        self.assumed_form(
            name,
            "tips_give_way_to_planets",
            &format!(
                "The teeth of the ring end where the flanks of the planets start if they would press on the feet of the planets. A search for the sizes now found that they can go {spare:.3} modules past there. The file keeps that number, so close to this limit an edit can shorten the teeth where the source does not, or the other way round"
            ),
        );
        if spare < SPARE {
            let tip = wheel.tip.clone().or(Extreme::Most, needed);
            return self.noted(tip, &format!("{name}_tip_radius"));
        }
        // 1 if more is missing than what the feet leave room for, and otherwise 0
        let steps = (number(spare)? - missing).through(Function::Floor);
        let is_short = steps
            .negated()
            .or(Extreme::Least, number(1.0)?)
            .or(Extreme::Most, number(0.0)?);
        let is_short = self.noted(is_short, &format!("{name}_is_trimmed"))?;
        let longer = (needed - wheel.tip.clone()) * is_short;
        self.noted(wheel.tip.clone() + longer, &format!("{name}_tip_radius"))
    }

    /// The least cut of the tips up to `most`, in modules, that the source leaves as it is
    fn least_cut(&self, gear: &PlannedGear, train: &PlannedTrain, most: f64) -> Result<f64> {
        let now = self.train_now(gear, train)?;
        let is_left = |tip_cut: f64| {
            let mut own = now;
            own.train.tip_cut = tip_cut;
            planetary_gear(own)
                .is_ok_and(|made| made.ring.geometry.spec().tip_cut - tip_cut <= TRIMMED)
        };
        if is_left(0.0) {
            return Ok(0.0);
        }
        let (mut low, mut high) = (0.0, most);
        while high - low > SPARE / 4.0 {
            let middle = f64::midpoint(low, high);
            if is_left(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        Ok(high)
    }

    /// The cosine of the pressure angle at which shifted gears run, by some steps of Newton from the
    /// angle now
    fn working_cos(&mut self, name: &Key, wheel: &Wheel, shifts: Expr) -> Result<Expr> {
        let wanted = wheel.tan.clone() - tooth::radians(wheel.pressure.clone())?
            + shifts * wheel.tan.clone();
        let wanted = self.noted(wanted, &format!("{name}_working_involute"))?;
        let goal = self.number_now(&wanted)?;
        let now = tooth::turning(0.0, std::f64::consts::FRAC_PI_2, |own| {
            Ok(feruscad_kernel::trig::tan(own) - own < goal)
        })?;
        let mut working = Expr::amount(now.to_degrees(), Kind::Angle)?;
        for round in 1..=ROUNDS {
            let tan = working.clone().through(Function::Tan);
            let tan = self.noted(tan, &format!("{name}_working_tan_{round}"))?;
            let why = "gears with shifted teeth run at an angle between 0 and 90 degrees";
            self.holds(&tan, Range::ABOVE_ZERO, name.as_str(), why)?;
            let off = tan.clone() - tooth::radians(working.clone())? - wanted.clone();
            let next = working - angle(off / (tan.clone() * tan))?;
            working = self.noted(next, &format!("{name}_working_angle_{round}"))?;
        }
        let cos = working.through(Function::Cos);
        let cos = self.noted(cos, &format!("{name}_working_cos"))?;
        let why = "gears with shifted teeth run at an angle between 0 and 90 degrees";
        self.holds(&cos, Range::ABOVE_ZERO, name.as_str(), why)?;
        Ok(cos)
    }

    /// Fails unless the formulas give the gear of the engine
    fn agrees(&self, wheel: &Wheel, now: &GearGeometry) -> Result<()> {
        for (part, own, wanted) in [
            ("pitch", &wheel.pitch, now.pitch_radius()),
            ("base", &wheel.base, now.base_radius()),
            ("tip", &wheel.tip, now.tip_radius()),
            ("root", &wheel.root, now.root_radius()),
        ] {
            let found = self.length_now(own)?;
            ensure!(
                (found - wanted).abs() < SPECK,
                "the {part} radius is {found} mm and not {wanted} mm"
            );
        }
        let (found, wanted) = (self.number_now(&wheel.half_tooth)?, now.half_tooth_angle());
        ensure!(
            (found - wanted).abs() < SPECK,
            "half a tooth is {found} and not {wanted}"
        );
        Ok(())
    }

    fn noted_form(&mut self, name: &Key, gear: &PlannedGear, now: &GearGeometry) {
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "tooth_form",
                crate::Origin::Generated,
                Outcome::Approximated,
                "flanks_as_arcs",
            )
            .detail(format!(
                "Arcs follow the involutes and the feet of the teeth. The gear is within {FIT} mm of the source now"
            )),
        );
        self.assumed_form(
            name,
            "tooth_form_kept",
            "The equations follow all sizes, but the parts of the outline stay as they are: whether the feet are undercut, and whether they have a flat",
        );
        if gear.tooth.undercut == PlannedUndercut::Refused && now.kind() == GearKind::External {
            self.assumed_form(
                name,
                "undercut_not_refused",
                "The source refuses sizes that undercut the feet, which no equation of Fusion does",
            );
        }
    }

    fn assumed_form(&mut self, name: &Key, reason: &'static str, detail: &str) {
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "tooth_form",
                crate::Origin::Inferred,
                Outcome::Translated,
                reason,
            )
            .detail(detail),
        );
    }
}

/// Draws the outline of a space between two teeth
struct Outliner<'w, 'm> {
    work: &'w mut Translation<'m>,
    sketch: &'w mut Sketch,
    laid: &'w Laid,
    hub: PointId,
    wheel: &'w Wheel,
    name: String,
    /// How many places it has
    count: usize,
    /// The distances so far, as places on both sides share some
    sizes: Vec<(Expr, SizeId)>,
}

impl Outliner<'_, '_> {
    fn space(&mut self, space: &Space) -> Result<()> {
        // a gear that sizes turn could move a place on a circle to the other place with the same way
        let closing = if self.laid.spin.is_some() {
            Held::Alone
        } else {
            Held::OnCircle
        };
        let first = self.place(&space.first, Side::Upper, Held::Alone)?;
        let other = self.place(&space.first, Side::Lower, closing)?;
        self.bridge([other, first], &space.first, closing)?;
        let mut far = &space.first;
        let mut ends = [first, other];
        for (at, side) in ends.iter_mut().zip([Side::Upper, Side::Lower]) {
            for (number, reach) in space.sides.iter().enumerate() {
                let is_last = side == Side::Lower && number + 1 == space.sides.len();
                let held = if is_last { closing } else { Held::Alone };
                let (Reach::Line(end) | Reach::Arc { end, .. }) = reach;
                far = end;
                *at = match reach {
                    Reach::Line(end) => {
                        let end = self.place(end, side, held)?;
                        // lines run around the outline in one direction
                        let (start, last) = match side {
                            Side::Upper => (*at, end),
                            Side::Lower => (end, *at),
                        };
                        self.sketch.curve(Curve::Line { start, end: last });
                        end
                    }
                    Reach::Arc { middle, end } => {
                        let middle = self.place(middle, side, Held::Alone)?;
                        let end = self.place(end, side, held)?;
                        arc_through(self.sketch, [*at, middle, end])?;
                        end
                    }
                };
            }
        }
        self.bridge(ends, far, closing)
    }

    /// The arc around the axis of the gear between both sides
    fn bridge(&mut self, [from, to]: [PointId; 2], spot: &Spot, held: Held) -> Result<()> {
        if held == Held::Alone {
            return self.free_bridge([from, to], spot);
        }
        let [hub, a, b] = [self.hub, from, to].map(|own| self.sketch.place(own));
        let bend = (a[0] - hub[0]) * (b[1] - hub[1]) - (a[1] - hub[1]) * (b[0] - hub[0]);
        let (start, end) = if bend > 0.0 { (from, to) } else { (to, from) };
        let center = self.hub;
        self.sketch.curve(Curve::Arc { center, start, end });
        Ok(())
    }

    /// The same arc through a place between both sides, or a line for an arc that is almost one
    fn free_bridge(&mut self, [from, to]: [PointId; 2], spot: &Spot) -> Result<()> {
        let turn = self
            .work
            .recipe
            .stated(angle(spot.turn.clone())?, Kind::Angle)?;
        let radius = self.work.length_now(&spot.radius)?;
        let bulge = radius * (1.0 - cos(turn.value().to_radians()));
        if bulge < FIT / 10.0 {
            self.sketch.curve(Curve::Line {
                start: from,
                end: to,
            });
            return Ok(());
        }
        let middle = Spot {
            radius: spot.radius.clone(),
            turn: Expr::amount(0.0, Kind::Number)?,
        };
        let middle = self.place(&middle, Side::Upper, Held::Alone)?;
        arc_through(self.sketch, [from, middle, to])
    }

    /// A place of the outline, held by its way from the axis of the gear
    fn place(&mut self, spot: &Spot, side: Side, held: Held) -> Result<PointId> {
        self.count += 1;
        let name = format!("{}_{}", self.name, self.count);
        let turn = match (self.wheel.kind, side) {
            (GearKind::External, Side::Upper) => self.wheel.half_gap.clone() + spot.turn.clone(),
            (GearKind::External, Side::Lower) => self.wheel.half_gap.clone() - spot.turn.clone(),
            (GearKind::Internal, _) => spot.turn.clone(),
        };
        let turn = angle(turn)?;
        let part = |function| Shift::of(spot.radius.clone() * turn.clone().through(function));
        let [along, mut beside] = [part(Function::Cos)?, part(Function::Sin)?];
        if self.wheel.kind == GearKind::Internal && side == Side::Lower {
            beside = beside.times(-1.0)?;
        }
        let way = self.laid.offset([along, beside])?;
        let recipe = &self.work.recipe;
        let [left, front] = self.sketch.place(self.hub);
        let by = [way[0].mm(recipe)?, way[1].mm(recipe)?];
        let point = self.sketch.point(left + by[0], front + by[1]);
        let ends = [self.hub, point].map(Part::Point);
        // on a circle, the way that crosses it holds the place
        let crossing = if by[0].abs() > by[1].abs() {
            Along::Y
        } else {
            Along::X
        };
        for (own, along) in way.iter().zip([Along::X, Along::Y]) {
            if held == Held::OnCircle && along != crossing {
                continue;
            }
            let (axis, aligned): (_, fn(Part, Part) -> Rule) = match along {
                Along::X => ("x", Rule::Plumb),
                _ => ("y", Rule::Level),
            };
            let name = format!("{name}_{axis}");
            let Some(own) = own.formula().cloned() else {
                self.sketch.rules([aligned(ends[0], ends[1])]);
                continue;
            };
            if let Some(far) = self.work.recipe.sided(&own) {
                let far = far.into_size();
                let known = self.sizes.iter().find(|(own, _)| *own == far);
                let size = match known {
                    Some((_, size)) => *size,
                    None => {
                        let size = self.work.generated(far.clone(), &name)?;
                        self.sizes.push((far, size));
                        size
                    }
                };
                self.sketch
                    .rules([Rule::Distance(ends[0], ends[1], along, size)]);
            } else {
                self.work
                    .signed_distance(self.sketch, ends, along, &own, &name)?;
            }
        }
        Ok(point)
    }
}
