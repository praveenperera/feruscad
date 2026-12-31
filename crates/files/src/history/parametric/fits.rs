//! Whether parts at their final places fit together
//!
//! The rules and the tolerances are those of the fits and the assembly orders of the SDK, so that a
//! requirement gets the same answer from a rebuild as from a check of the design

use std::sync::Arc;

use feruscad_kernel::relation::is_apart;
use feruscad_kernel::{
    Affine, Direction, Meeting, Motion, MotionError, PartMove, REACH, Seat, Seated, Slide, Solid,
    Stroke, V3, v3,
};
use feruscad_units::Dimension;

use super::frame::FrameError;
use super::{
    Check, Formula, Key, ModelError, Parameters, PlannedDirection, PlannedInsertStep,
    PlannedRequirement, Purpose, Rebuilt,
};

/// Per-side fit tolerance in mm, shared with the SDK.
pub(super) const GAP_WITHIN: f64 = 0.02;

/// How exactly a slide is measured, in mm
pub(super) const SLIDE_ERROR: f64 = 0.001;

/// Rounds a length in mm to what is worth telling
pub(super) fn tidy(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

/// How far a part went. A contact is found just before it happens, and nothing should fail over that
pub(super) fn slid(travel: f64) -> f64 {
    tidy((travel / SLIDE_ERROR).round() * SLIDE_ERROR)
}

/// How far a gap may be off in mm, which is more than nothing
pub(super) fn positive_error(within: f64) -> Result<f64, String> {
    if within > 0.0 {
        return Ok(within);
    }
    Err(format!(
        "how far the gap may be off has to be more than 0 mm, and it is {within} mm"
    ))
}

fn told(p: V3) -> String {
    format!("({}, {}, {}) mm", tidy(p.x), tidy(p.y), tidy(p.z))
}

// The clearance fields carry the two placed names, gap and optional displacement.
// Keep the authored interpretation beside the other lowering rules, so existing
// consumers of Check still see the geometry and all of its dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClearanceMode {
    FitOf,
    KeepsClear,
}

impl Parameters {
    /// The clearance is a calibrated fit.
    pub fn is_fit_of(&self, name: &Key) -> bool {
        self.clearance_modes.get(name) == Some(&ClearanceMode::FitOf)
    }
    /// The displacement describes continuous travel.
    pub fn is_keeps_clear(&self, name: &Key) -> bool {
        self.clearance_modes.get(name) == Some(&ClearanceMode::KeepsClear)
    }

    /// Require the per-side gap of a named printer equation (fixed or choice-driven).
    /// Pull the second part by the optional displacement before measuring.
    pub fn fit_of(
        &mut self,
        name: Key,
        between: [Key; 2],
        fit_gap: Key,
        pulled: Option<[Formula; 3]>,
    ) -> Result<PlannedRequirement, ModelError> {
        if self.printer_rule(&fit_gap).and_then(|r| r.fit()).is_none()
            && !matches!(self.choice_rule(&fit_gap), Some((_, None)))
        {
            return Err(ModelError::Missing {
                by: name.to_string(),
                name: format!("printer gap {fit_gap}"),
            });
        }
        self.clearance_requirement(
            name,
            Check::Clearance {
                between,
                gap: Formula::of(&fit_gap),
                within: Formula::mm(GAP_WITHIN),
                pulled,
            },
            ClearanceMode::FitOf,
        )
    }

    /// Require a minimum gap throughout a straight displacement of the second part.
    pub fn keeps_clear(
        &mut self,
        name: Key,
        between: [Key; 2],
        travel: [Formula; 3],
        gap: Formula,
    ) -> Result<PlannedRequirement, ModelError> {
        self.clearance_requirement(
            name,
            Check::Clearance {
                between,
                gap,
                within: Formula::mm(SLIDE_ERROR),
                pulled: Some(travel),
            },
            ClearanceMode::KeepsClear,
        )
    }

    fn clearance_requirement(
        &mut self,
        name: Key,
        check: Check,
        mode: ClearanceMode,
    ) -> Result<PlannedRequirement, ModelError> {
        if self.clearance_modes.contains_key(&name) {
            return Err(ModelError::Twice { name });
        }
        self.clearance_modes.insert(name.clone(), mode);
        Ok(PlannedRequirement {
            name,
            purpose: Purpose::Functional,
            reason: String::new(),
            check,
        })
    }
}

impl Rebuilt {
    /// Compares the placed parts that a requirement names. None for a check that names none
    pub(super) fn fits(&self, req: &PlannedRequirement) -> Option<Result<(), String>> {
        let p = self.model().parameters();
        Some(match &req.check {
            Check::Clearance {
                between,
                gap,
                pulled: Some(travel),
                ..
            } if p.is_keeps_clear(&req.name) => self.swept_gap(between, travel, gap),
            Check::Clearance {
                between,
                gap,
                within,
                pulled,
            } => self.clearance(
                between,
                gap,
                within,
                pulled.as_ref(),
                p.is_fit_of(&req.name),
            ),
            Check::RestsOn {
                upper,
                lower,
                down,
                within,
            } => self.rests_on(upper, lower, down, within),
            Check::AssemblyOrder { base, steps } => self.goes_together(base, steps),
            Check::Motion(check) => self.motion_check(check),
            Check::Formula { .. }
            | Check::Measured { .. }
            | Check::Diameter { .. }
            | Check::Distance { .. }
            | Check::IndependentParts
            | Check::Outside => return None,
        })
    }

    fn swept_gap(
        &self,
        [fixed, moving]: &[Key; 2],
        [x, y, z]: &[Formula; 3],
        gap: &Formula,
    ) -> Result<(), String> {
        let by = v3(self.length(x)?, self.length(y)?, self.length(z)?);
        let slide = PartMove::Slide {
            along: Direction::new(by).map_err(text)?,
            ratio: 1.,
        };
        let mut sweep = Motion::new(0., by.len())
            .map_err(text)?
            .with_part(fixed.as_str(), self.whole(fixed)?.solid, &[])
            .map_err(text)?
            .with_part(moving.as_str(), self.whole(moving)?.solid, &[slide])
            .map_err(text)?;
        if self.model().is_pressed(fixed, moving) {
            sweep = sweep
                .with_joined(fixed.as_str(), moving.as_str())
                .map_err(text)?;
        }
        sweep
            .check_clearance(self.length(gap)?, SLIDE_ERROR)
            .map_err(text)
    }

    pub(super) fn clearance(
        &self,
        [first, second]: &[Key; 2],
        gap: &Formula,
        within: &Formula,
        pulled: Option<&[Formula; 3]>,
        calibrated: bool,
    ) -> Result<(), String> {
        let is_press = calibrated && self.model().is_press_gap(gap);
        let (gap, within) = (self.length(gap)?, positive_error(self.length(within)?)?);
        let (least, most) = (tidy(gap - within), tidy(gap + within));
        if least <= 0.0 && !calibrated {
            return Err(format!(
                "the gap of {gap} mm may be off by {within} mm, so parts that touch would pass"
            ));
        }
        // Class controls coupling. Signed geometry controls the wall proof.
        let pulled = if least <= 0. && !is_press {
            None
        } else {
            pulled
        };
        let (a, b) = (self.whole(first)?.solid, self.whole(second)?.solid);
        let b = match pulled {
            None => b,
            Some([x, y, z]) => {
                let by = v3(self.length(x)?, self.length(y)?, self.length(z)?);
                Arc::new(b.moved(Affine::shift(by)).map_err(text)?)
            }
        };
        let wanted = format!("expected a gap of {least} to {most} mm");
        if least <= 0. {
            use feruscad_kernel::PressedCorners;
            let corners = if most < 0. {
                PressedCorners::LeaveOut
            } else {
                PressedCorners::Count
            };
            return match Self::walls_off(&a, &b, gap, within, corners)? {
                None => Ok(()),
                Some(is) => Err(format!("{first} and {second} are {is}, {wanted}")),
            };
        }
        match a.meeting(&b).map_err(text)? {
            Meeting::Apart { gap } => {
                let gap = tidy(gap);
                if (least..=most).contains(&gap) {
                    return Ok(());
                }
                let at = told(a.closest_points(&b).map_err(text)?.first);
                Err(format!(
                    "{first} and {second} are {gap} mm apart at {at}, {wanted}"
                ))
            }
            Meeting::Overlaps { volume } => {
                let volume = tidy(volume);
                Err(format!("{first} and {second} share {volume} mm³, {wanted}"))
            }
            Meeting::Unclear => {
                let at = told(a.closest_points(&b).map_err(text)?.first);
                Err(format!(
                    "the gap between {first} and {second} cannot be determined at {at}, {wanted}"
                ))
            }
        }
    }

    fn rests_on(
        &self,
        upper: &Key,
        lower: &Key,
        down: &PlannedDirection,
        within: &Formula,
    ) -> Result<(), String> {
        let (down, within) = (self.direction(down)?, self.length(within)?);
        if !(0.0..=REACH).contains(&within) {
            return Err(format!(
                "how far {upper} may still go down has to be 0 mm or more and at most 1 km, and it is {within} mm"
            ));
        }
        let (a, b) = (self.whole(upper)?.solid, self.whole(lower)?.solid);
        // a slide stops at once in a part that is sunk into the other one, just as in one that rests
        if !is_apart(&a, &b, down).map_err(text)? {
            return Err(format!(
                "nothing proves that {upper} and {lower} do not overlap, so it is unknown whether one lies on the other"
            ));
        }
        match a.slide_to(&b, down).map_err(text)? {
            Slide::Stops { travel, .. } if slid(travel) <= within => Ok(()),
            Slide::Stops { travel, place } => Err(format!(
                "{upper} goes down by {} mm until it meets {lower} at {}, and {within} mm are allowed",
                slid(travel),
                told(place)
            )),
            Slide::Free { .. } => Err(format!(
                "{upper} goes down past {lower}, so nothing holds it there"
            )),
        }
    }

    fn goes_together(&self, base: &[Key], steps: &[PlannedInsertStep]) -> Result<(), String> {
        let mut there = base
            .iter()
            .map(|name| self.whole(name))
            .collect::<Result<Vec<_>, _>>()?;
        for (row, step) in steps.iter().enumerate() {
            let name = &step.part;
            let at = |why: String| format!("step {}, {name}: {why}", row + 1);
            let along = self.direction(&step.approach).map_err(at)?;
            let distance = self.length(&step.distance).map_err(at)?;
            if !(distance > 0.0 && distance <= REACH) {
                return Err(at(format!(
                    "it has to come from more than 0 mm and at most 1 km away, and it comes from {distance} mm"
                )));
            }
            let coming = self.whole(name).map_err(at)?;
            let way = Stroke {
                along,
                from: -distance,
                to: 0.0,
            };
            let hit = coming.first_in_way(&there, way, |_| Ok::<_, MotionError>(Seat::Loose));
            if let Some(hit) = hit.map_err(|e| at(text(e)))? {
                return Err(at(format!(
                    "it meets {} {} mm before its place, at {}",
                    hit.second,
                    slid(-hit.value),
                    told(hit.place)
                )));
            }
            there.push(coming);
        }
        Ok(())
    }

    /// All bodies of a part at its final place
    pub(super) fn whole<'a>(&self, name: &'a Key) -> Result<Seated<'a>, String> {
        let own = self.placed().iter().find(|own| own.name == *name);
        let own = own.ok_or_else(|| format!("no placed part {name}"))?;
        let part = &self.parts()[own.part];
        let map = own.place.map();
        let solid = match part.single_body() {
            Some(body) => body.solid.moved(map),
            None => {
                let bodies: Vec<&Solid> = part.bodies().map(|body| body.solid.as_ref()).collect();
                Solid::join_all(&bodies).and_then(|whole| whole.moved(map))
            }
        };
        Ok(Seated {
            name: name.as_str(),
            solid: Arc::new(solid.map_err(|e| format!("{name}: {e}"))?),
        })
    }

    pub(super) fn length(&self, formula: &Formula) -> Result<f64, String> {
        let parameters = self.model().parameters();
        parameters.as_kind(formula, Dimension::LENGTH).map_err(text)
    }

    pub(super) fn direction(&self, planned: &PlannedDirection) -> Result<Direction, String> {
        planned
            .resolve(self.model().parameters())
            .map_err(|e| match e {
                FrameError::Formula(why) => why.to_string(),
                FrameError::Shape(why) => why.to_string(),
            })
    }
}

fn text(e: impl ToString) -> String {
    e.to_string()
}
