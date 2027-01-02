//! Parts that hold each other, how far one goes, and what it weighs

use feruscad_kernel::relation::{Depth, Relation, Shared, TOUCH};
use feruscad_kernel::{self as k, PressedCorners, REACH, Solid, v3};
use feruscad_units::Dimension;

use super::super::fits::{GAP_WITHIN, SLIDE_ERROR, positive_error, slid, tidy};
use super::super::{
    Check, FitClass, Formula, Key, ParametricModel, PlannedRequirement, Rebuilt, RebuiltPart,
    Travel,
};
use super::{HeldFit, PlannedPlay, PlayLimit, WallMeasure, WallTarget, text};

/// The densest known material has about 22.6 g/cm³, and the SDK refuses more than 100 g/cm³
const MOST_DENSITY: f64 = 1e-7;

/// What stops a part that goes
struct Stop<'a> {
    /// How far it goes until then, in mm or degrees, in whole thousandths
    far: f64,
    by: &'a Key,
    /// The same as the kernel found it. None for a press fit, which holds from the start
    travel: Option<f64>,
}

/// How far the volume of a part may be off in mm³, as every face can move by its own error
fn volume_error(part: &RebuiltPart) -> f64 {
    let of_body = |solid: &Solid| -> f64 {
        solid
            .places()
            .zip(solid.face_numbers())
            .map(|([a, b, c], &face)| (b - a).cross(c - a).len() / 2. * solid.grid_error(face))
            .sum()
    };
    part.bodies().map(|own| of_body(&own.solid)).sum()
}

impl ParametricModel {
    /// Whether a fit holds these two parts together. Its class can come from a choice, and then the one
    /// that is selected now counts
    pub(in super::super) fn is_pressed(&self, a: &Key, b: &Key) -> bool {
        let p = self.parameters();
        let mut all = self.requirements();
        all.any(|(own, _)| match &own.check {
            Check::Clearance {
                between: [c, d],
                gap,
                ..
            } => {
                p.is_fit_of(&own.name)
                    && ([a, b] == [c, d] || [a, b] == [d, c])
                    && self.is_press_gap(gap)
            }
            _ => false,
        })
    }

    /// Whether a calibrated gap is the one of the press fits
    pub(in super::super) fn is_press_gap(&self, gap: &Formula) -> bool {
        let p = self.parameters();
        gap.parameters().iter().any(|gap| match p.choice_rule(gap) {
            Some((choice, _)) => p.selected(choice) == Some("Press"),
            None => p.printer_rule(gap).and_then(|own| own.fit()) == Some("press"),
        })
    }

    /// Whether a requirement is about a slide of two parts that a fit holds together
    pub(in super::super) fn is_held_slide(&self, own: &PlannedRequirement) -> bool {
        match &own.check {
            Check::Clearance {
                between: [a, b], ..
            } => self.parameters().is_keeps_clear(&own.name) && self.is_pressed(a, b),
            _ => false,
        }
    }
}

/// The material that two parts share, if they do, or how far they are apart
fn shared_by(a: &Solid, b: &Solid) -> Result<Result<Shared, f64>, String> {
    match Relation::of(a, b).map_err(text)? {
        Relation::Apart { gap } => Ok(Err(tidy(gap))),
        Relation::Touch => Ok(Err(0.)),
        Relation::Share(shared) => Ok(Ok(shared)),
        Relation::Unknown(e) => Err(format!(
            "what the two share cannot be computed, so they may overlap by any depth: {e}"
        )),
    }
}

/// Depth in mm under the selected corner policy.
fn depth(shared: &Shared, least: f64, most: f64, corners: PressedCorners) -> Result<f64, String> {
    match shared.depth(least, most, corners).map_err(text)? {
        Depth::Within { found, .. } | Depth::Over { found } => Ok(found),
        Depth::Unclear { place } => Err(format!(
            "nobody can tell how deep the two are in each other near ({}, {}, {}) mm",
            tidy(place.x),
            tidy(place.y),
            tidy(place.z)
        )),
    }
}

impl Rebuilt {
    pub(super) fn held(&self, between: &[Key; 2], fit: &HeldFit) -> Result<(), String> {
        let [first, second] = between;
        let (gap, within) = match fit {
            HeldFit::Press { overlap, within } => {
                let (overlap, within) = (self.length(overlap)?, self.length(within)?);
                if overlap > REACH {
                    return Err(format!("an overlap of {overlap} mm is out of reach"));
                }
                if tidy(overlap) <= tidy(within) {
                    return Err(format!(
                        "the overlap of {overlap} mm may be off by {within} mm, so parts that only touch would pass"
                    ));
                }
                (-overlap, within)
            }
            HeldFit::Seat => (0., GAP_WITHIN),
            HeldFit::LineToLine {
                within, allowance, ..
            } => (
                allowance
                    .as_ref()
                    .map(|gap| self.length(gap))
                    .transpose()?
                    .unwrap_or(0.),
                positive_error(self.length(within)?)?,
            ),
        };
        let (a, b, corners) = if let HeldFit::LineToLine {
            targets,
            joint_gaps,
            ..
        } = fit
        {
            let gaps = joint_gaps
                .iter()
                .map(|(class, up, gap)| Ok((*class, *up, self.length(gap)?)))
                .collect::<Result<Vec<_>, String>>()?;
            (
                self.wall(first, &targets[0], &gaps)?,
                self.wall(second, &targets[1], &gaps)?,
                PressedCorners::Count,
            )
        } else {
            (
                self.whole(first)?.solid,
                self.whole(second)?.solid,
                PressedCorners::LeaveOut,
            )
        };
        let Some(is) = Self::walls_off(&a, &b, gap, within, corners)? else {
            if let HeldFit::LineToLine { measure, .. } = fit {
                self.side_gaps(measure, &a, &b, gap, within)?;
            }
            return Ok(());
        };
        let (least, most) = (tidy(gap - within), tidy(gap + within));
        Err(match fit {
            HeldFit::Press { .. } => format!(
                "{first} and {second} are {is}, expected an overlap of {} to {} mm",
                tidy(-most),
                tidy(-least)
            ),
            HeldFit::Seat => {
                format!("{first} and {second} are {is}, expected a part in a seat of its size")
            }
            HeldFit::LineToLine { .. } => format!(
                "{first} and {second} are {is}, expected walls that meet line to line within {within} mm"
            ),
        })
    }

    /// How two parts sit whose walls should be `gap` mm apart or, below zero, that deep in each other. None
    /// if they are, and an error where nobody can tell
    pub(in super::super) fn walls_off(
        a: &Solid,
        b: &Solid,
        gap: f64,
        within: f64,
        corners: PressedCorners,
    ) -> Result<Option<String>, String> {
        let (least, most) = (tidy(gap - within), tidy(gap + within));
        let found = match shared_by(a, b)? {
            Err(0.) if corners == PressedCorners::Count && (0.0..TOUCH).contains(&-least) => {
                return Err("the separation probe is coarser than the allowed overlap".into());
            }
            Err(gap) => gap,
            Ok(shared) => tidy(-depth(&shared, tidy(-most), tidy(-least), corners)?),
        };
        Ok(if (least..=most).contains(&found) {
            None
        } else if found < 0. {
            Some(format!("{} mm deep in each other", -found))
        } else {
            Some(format!("{found} mm apart"))
        })
    }

    fn wall(
        &self,
        name: &Key,
        target: &WallTarget,
        gaps: &[(FitClass, bool, f64)],
    ) -> Result<std::sync::Arc<Solid>, String> {
        let own = self
            .placed()
            .iter()
            .find(|o| o.name == *name)
            .ok_or_else(|| format!("missing occurrence {name}"))?;
        let part = &self.parts()[own.part];
        let split = self.split(&part.name).map_err(text)?;
        match target {
            WallTarget::Whole | WallTarget::Body(_) if split.is_some() => {
                Err(format!("{name} is split, select a piece or pin"))
            }
            WallTarget::Whole => Ok(self.whole(name)?.solid),
            WallTarget::Body(at) => {
                let point = v3(
                    self.length(&at[0])?,
                    self.length(&at[1])?,
                    self.length(&at[2])?,
                );
                let bodies = self.whole(name)?.solid.bodies().map_err(text)?;
                let mut found = bodies.into_iter().filter(|s| s.contains(point));
                match (found.next(), found.next()) {
                    (Some(body), None) => Ok(body.into()),
                    _ => Err(format!(
                        "expected a single body at the selected point in {name}"
                    )),
                }
            }
            WallTarget::Piece(n) | WallTarget::Pin(n) => {
                let split = split.ok_or_else(|| format!("{name} has no split"))?;
                let stock = part
                    .single_body()
                    .ok_or_else(|| format!("expected a single solid in {name}"))?;
                let pin = matches!(target, WallTarget::Pin(_));
                let selected = super::super::split::selected(&stock.solid, &split, gaps, *n, pin)?;
                Ok(selected.moved(own.place.map()).map_err(text)?.into())
            }
        }
    }

    fn side_gaps(
        &self,
        measure: &WallMeasure,
        a: &Solid,
        b: &Solid,
        gap: f64,
        within: f64,
    ) -> Result<(), String> {
        let axes = match measure {
            WallMeasure::Closest => return Ok(()),
            WallMeasure::Along(d) => vec![self.direction(d)?],
            WallMeasure::Around(d) => {
                let plane = k::Plane::facing(k::ORIGIN, self.direction(d)?).map_err(text)?;
                vec![plane.x(), plane.y()]
            }
        };
        if within < SLIDE_ERROR {
            return Err("side gap tolerance is below the slide resolution".into());
        }
        if let Ok(shared) = shared_by(a, b)?
            && !shared.is_thinner_than(0.0198).map_err(text)?
        {
            return Err("overlap prevents a reliable side gap measurement".into());
        }
        for along in axes.into_iter().flat_map(|d| [d, d.reversed()]) {
            let slide = k::PartMove::Slide { along, ratio: 1. };
            let play = k::play_of(b, &[("wall", a)], slide).map_err(text)?;
            let distance = slid(play.travel);
            if play.stop.is_none() {
                return Err("no opposing wall for side gap".into());
            }
            if !(tidy(gap - within)..=tidy(gap + within)).contains(&distance) {
                return Err(format!(
                    "side gap of {distance} mm outside {gap} ± {within} mm"
                ));
            }
        }
        Ok(())
    }

    pub(in super::super) fn play(&self, play: &PlannedPlay<'_>) -> Result<(), String> {
        let PlannedPlay {
            moving, way, limit, ..
        } = play;
        let count = |formula: &Formula| -> Result<f64, String> {
            let wanted = way.drive().size(formula);
            let value = self.model().parameters();
            let value = value.as_kind(formula, wanted.dimension).map_err(text)?;
            let is_there = match way {
                Travel::Along(_) => (0. ..=REACH).contains(&value),
                Travel::Around(..) => (0. ..360.).contains(&value),
            };
            is_there.then_some(value).ok_or_else(|| {
                format!(
                    "a part goes from 0 mm to 1 km or turns by 0 to 360 degrees, not by {value}"
                )
            })
        };
        if let Travel::Around(through, _) = way {
            for own in through {
                if self.length(own)?.abs() > REACH {
                    return Err("the axis that it turns around is more than 1 km away".into());
                }
            }
        }
        let give = play.deeper_than.map(|own| self.length(own)).transpose()?;
        if let Some(give) = give.filter(|own| *own >= k::DEEPEST_STOP) {
            return Err(format!(
                "no stop is known to be deeper than {} mm, and {give} mm is asked",
                k::DEEPEST_STOP
            ));
        }
        let held = |ratio, most: f64| match self.stop(play, ratio)? {
            Some(stop) if stop.far <= most => match give {
                Some(give) => self.is_deep(play, &stop, ratio, give),
                None => Ok(()),
            },
            Some(Stop { far, by, .. }) => Err(format!(
                "{} goes {far} until it meets {by}, and {most} is allowed",
                moving[0]
            )),
            None => Err(format!("nothing stops {}", moving[0])),
        };
        match limit {
            PlayLimit::AtMost(most) => held(1., count(most)?),
            PlayLimit::Locked(most) => {
                let most = count(most)?;
                held(1., most)?;
                held(-1., most)
            }
            PlayLimit::AtLeast(least) => {
                let least = count(least)?;
                match self.stop(play, 1.)? {
                    Some(Stop { far, by, .. }) if far < least => Err(format!(
                        "{} goes {far} until it meets {by}, and it should go {least}",
                        moving[0]
                    )),
                    _ => Ok(()),
                }
            }
            PlayLimit::Free => match self.stop(play, 1.)? {
                Some(Stop { far, by, .. }) => Err(format!(
                    "{} goes {far} until it meets {by}, and it should come free",
                    moving[0]
                )),
                None => Ok(()),
            },
        }
    }

    /// Where one of the parts that go meets another part first. None if they come free
    fn stop<'a>(&self, play: &PlannedPlay<'a>, ratio: f64) -> Result<Option<Stop<'a>>, String> {
        // a press fit holds however little the two overlap
        let held = |by: &&Key| play.pressed.iter().any(|[_, own]| own == *by);
        if let Some(by) = play.obstacles.iter().find(held) {
            return Ok(Some(Stop {
                far: 0.,
                by,
                travel: None,
            }));
        }
        let others = play
            .obstacles
            .iter()
            .map(|name| self.whole(name))
            .collect::<Result<Vec<_>, _>>()?;
        if others.is_empty() {
            return Ok(None);
        }
        let in_the_way: Vec<(&str, &Solid)> = others
            .iter()
            .map(|own| (own.name, own.solid.as_ref()))
            .collect();
        let step = play.way.movement(self, ratio)?;
        let mut first: Option<(f64, &'a Key)> = None;
        for name in play.moving {
            let found = k::play_of(&self.whole(name)?.solid, &in_the_way, step).map_err(text)?;
            if let Some(stop) = found.stop
                && first.is_none_or(|(far, _)| found.travel < far)
            {
                let by = play.obstacles.iter().find(|own| own.as_str() == stop.part);
                first = Some((found.travel, by.ok_or("an unknown part is in the way")?));
            }
        }
        // a contact is found just before it happens, and nothing should fail over that
        Ok(first.map(|(travel, by)| Stop {
            far: tidy((travel * 1000.).round() / 1000.),
            by,
            travel: Some(travel),
        }))
    }

    /// Whether what stops the parts reaches farther into their way than they can give
    fn is_deep(
        &self,
        play: &PlannedPlay<'_>,
        stop: &Stop<'_>,
        ratio: f64,
        give: f64,
    ) -> Result<(), String> {
        let short = |why: &dyn std::fmt::Display| {
            let (who, by) = (&play.moving[0], stop.by);
            format!("{who} meets {by}, which should reach more than {give} mm into its way: {why}")
        };
        let Some(travel) = stop.travel else {
            return Err(short(&"a press fit holds them, which has no depth"));
        };
        // in the order of the design, as the SDK has them, since a search can use up its work
        let of = |names: &[Key]| {
            let there = self.placed().iter().map(|own| &own.name);
            there
                .filter(|name| names.contains(name))
                .map(|name| self.whole(name))
                .collect::<Result<Vec<_>, _>>()
        };
        let (going, others) = (of(play.moving)?, of(play.obstacles)?);
        let going: Vec<&Solid> = going.iter().map(|own| own.solid.as_ref()).collect();
        let others: Vec<(&str, &Solid)> = others
            .iter()
            .map(|own| (own.name, own.solid.as_ref()))
            .collect();
        let step = play.way.movement(self, ratio)?;
        let found = k::stop_depth(&going, &others, step, travel).map_err(|why| short(&why))?;
        found.prove_deeper_than(give).map_err(|why| short(&why))
    }

    pub(super) fn mass_at_most(
        &self,
        name: &Key,
        limit: &Formula,
        density: &Formula,
    ) -> Result<(), String> {
        let parameters = self.model().parameters();
        let limit = parameters.as_kind(limit, Dimension::MASS).map_err(text)?;
        let density = parameters
            .as_kind(density, Dimension::DENSITY)
            .map_err(text)?;
        if density > MOST_DENSITY {
            return Err("no material has more than 100 g/cm3".into());
        }
        let placed = self.placed().iter().find(|own| own.name == *name);
        let placed = placed.ok_or_else(|| format!("no placed part {name}"))?;
        let part = &self.parts()[placed.part];
        let planned = &self.model().parts()[placed.part];
        // the bodies of a part that nobody prints may be in each other, and what they share counts once
        let volume = if planned.reference && part.is_multi_body() {
            self.whole(name)?.solid.volume()
        } else {
            part.volume()
        };
        let grams = |own: f64| own * 1e6;
        let limit = grams(limit);
        let mass = grams(volume * density);
        let error = grams(volume_error(part) * density);
        if mass + error <= limit {
            return Ok(());
        }
        let settings = planned.print_settings.as_ref();
        let relief = match settings.and_then(|own| own.first_layer_relief.as_ref()) {
            Some(relief) => self.length(relief)?,
            None => 0.,
        };
        let (found, allowed) = (tidy(mass), tidy(limit));
        // without its first layer cut back the part is only an upper limit for what prints
        Err(if relief > 0. {
            format!(
                "{name} weighs up to {found} g, and nobody can tell whether the relief of its first layer takes enough for {allowed} g"
            )
        } else if mass - error > limit {
            format!("{name} weighs {found} g, and {allowed} g are allowed")
        } else {
            format!(
                "{name} weighs {found} g and may be off by {} g, so nobody can tell whether it keeps to {allowed} g",
                tidy(error)
            )
        })
    }
}
