//! What the log supports for one size

use feruscad::feedback::{
    DesiredFit, FitAnswer, FitGeometry, GapEvidence, GapVerdict, KnownSetup, ObservedFit, PrintLog,
    RunCounts, Setup, Size, SizeBasis, SizeEvidence, SupportedFit, SupportedGap, observed_fit,
    query_fit, review_gap,
};
use feruscad::{DesignedFit, DesignedGap, GapBasis};
use feruscad_lang::diagnostic::Code;
use serde_json::{Value, json};

use super::args::QueryArgs;
use super::{gap_json, log_at, refused, signed, told, usual_log};
use crate::list::shell_word;
use crate::show::failure;
use crate::{Answer, End};

/// The least that an opening of a suggested coupon measures, in mm
const LEAST_OPENING: f64 = 0.5;

pub fn query(args: &QueryArgs) -> Result<Answer, Answer> {
    let json = args.json;
    let setup = args.setup.known(json)?;
    let path = args.log.clone().unwrap_or_else(usual_log);
    let found = log_at(&path, json)?;
    if let (None, Some(named)) = (&found, &args.log) {
        let message = format!("{} is not there", named.display());
        let hint = "name the file that `feruscad fit record` wrote, or leave out --log";
        return Err(failure(Code::MissingFile, &message, hint, json));
    }
    let is_there = found.is_some();
    let log = match found {
        Some(log) => log,
        None => PrintLog::try_from(Vec::new()).map_err(|fault| refused(&fault, json))?,
    };
    let asked = Asked {
        profile: args.setup.profile.as_deref(),
        log: &log,
        setup: &setup,
        geometry: args.kind.geometry(args.orientation),
        nominal: args.size,
    };
    let gap = args
        .gap()
        .transpose()
        .map_err(|fault| refused(&fault, json))?;
    let (chosen, answers) = match (gap, args.want) {
        (Some(gap), Some(want)) => {
            let (chosen, answers) = asked.review(want, gap);
            (Some(chosen), answers)
        }
        (Some(gap), None) => (None, vec![asked.at(gap)]),
        (None, Some(want)) => (None, vec![asked.want(want)]),
        (None, None) => (None, DesiredFit::ALL.map(|want| asked.want(want)).into()),
    };
    let is_supported = match &chosen {
        // another gap that works does not speak for the chosen one
        Some(own) => own.verdict == GapVerdict::GivesDesiredFit,
        None => answers.iter().any(|own| own.is_supported),
    };
    let end = if is_supported {
        End::Done
    } else {
        End::Refused
    };
    let near = answers
        .iter()
        .all(|own| own.is_unmatched)
        .then(|| asked.nearest_setup())
        .flatten();
    if json {
        let value = json!({
            "ok": end == End::Done,
            "log": is_there.then(|| path.display().to_string()),
            "kind": asked.geometry.as_str(),
            "orientation": asked.geometry.orientation(),
            "nominal_mm": asked.nominal,
            "setup": setup.setup(),
            "chosen_gap": chosen.map(|own| own.json()),
            "answers": answers.into_iter().map(|own| own.json).collect::<Vec<_>>(),
            "other_setup": near.map(|own| json!({"runs": own.runs, "differs_in": own.differs})),
        });
        return Ok(told(&value, end));
    }
    let mut text = if is_there {
        format!("{} has {}\n", path.display(), prints(log.runs().len()))
    } else {
        format!(
            "there is no {} here yet, so no print can answer\n",
            super::LOG
        )
    };
    if let Some(own) = &chosen {
        text.push_str(&own.text());
    }
    for own in answers {
        text.push_str(&own.text);
    }
    if let Some(own) = near {
        text.push_str(&format!(
            "{} of this kind differ only in {}. That can change every fit, so they do not count here\n",
            prints(own.runs),
            own.differs.join(", ")
        ));
    }
    text.push_str("The gaps are how the parts are drawn. How they feel is only what somebody recorded for these prints\n");
    Ok(Answer { text, end })
}

struct Asked<'a> {
    profile: Option<&'a std::path::Path>,
    log: &'a PrintLog,
    setup: &'a KnownSetup,
    geometry: FitGeometry,
    nominal: Size,
}

/// One answer for a reader and for a program
struct Said {
    is_supported: bool,
    /// No print of this setup has a trial of this kind
    is_unmatched: bool,
    text: String,
    json: Value,
}

/// The gap that the caller chose, with the fit that it is for
struct Chosen {
    gap: DesignedGap,
    want: DesiredFit,
    verdict: GapVerdict,
}

impl Chosen {
    fn json(&self) -> Value {
        let mut own = gap_json(self.gap);
        own["want"] = self.want.as_str().into();
        own["verdict"] = json!(self.verdict);
        own
    }

    fn text(&self) -> String {
        let Self { gap, want, .. } = self;
        let told = match self.verdict {
            GapVerdict::GivesDesiredFit => format!("the prints support it for {want}"),
            GapVerdict::GivesAnotherFit => format!("the prints gave another fit than {want}"),
            GapVerdict::Unknown => format!("no print tells whether it gives {want}"),
        };
        format!("your gap of {gap} stays as you chose it: {told}\n")
    }
}

/// Steps around a chosen gap that count the same, in hundredths of a millimeter
fn around(gap: DesignedGap) -> Vec<DesignedGap> {
    let step = match gap.basis() {
        GapBasis::PerSide => 3.0,
        GapBasis::Total => 6.0,
    };
    let middle = (gap.value_mm() * 100.0).round();
    (-2..=2)
        .filter_map(|i| {
            let own = middle + step * f64::from(i);
            DesignedGap::new(own / 100.0, gap.basis()).ok()
        })
        .collect()
}

/// The call that checks a model with this gap, where `a` has the opening and `b` is the mate
fn check_of(geometry: FitGeometry, gap: DesignedGap) -> Option<String> {
    let size = gap.per_side_mm().abs();
    if gap.checked_as() == DesignedFit::Clearance && size < 0.000001 {
        return None;
    }
    // A side measurement resolves 0.001 mm. If that much tolerance would
    // include contact, recommend only the closest-distance check.
    let directional = size >= 0.001001;
    let within = if size <= 0.02 && size > 0. {
        let tolerance = match gap.checked_as() {
            DesignedFit::Clearance if directional => (size / 2.).max(0.001),
            DesignedFit::Interference if size <= 0.000001 => size / 4.,
            _ => size / 2.,
        };
        format!(", within: {tolerance}mm")
    } else {
        String::new()
    };
    let sides = match geometry {
        FitGeometry::TabInSlot(_) => "along: X",
        _ => "around: Z",
    };
    Some(match gap.checked_as() {
        DesignedFit::Clearance if !directional => {
            format!("clearance(a, b, gap: {size}mm{within})?")
        }
        DesignedFit::Clearance => format!("clearance(a, b, gap: {size}mm{within}, {sides})?"),
        DesignedFit::LineToLine => format!("line_to_line(a, b, {sides})?"),
        DesignedFit::Interference => format!("press(a, b, overlap: {size}mm{within})?"),
    })
}

fn direction_hint(geometry: FitGeometry) -> &'static str {
    match geometry {
        FitGeometry::TabInSlot(_) => {
            "Set along to the slot width direction (X here). For seated clearance, use pulled to lift the tab off the floor."
        }
        _ => {
            "Set around to the hole axis (Z here). For seated clearance, use pulled to lift the pin off the floor."
        }
    }
}

/// Prints that would have counted with a few other settings
struct Near {
    runs: usize,
    differs: Vec<&'static str>,
}

impl Asked<'_> {
    fn want(&self, want: DesiredFit) -> Said {
        let answer = query_fit(self.log, self.setup, self.geometry, self.nominal, want);
        self.of_want(want, &answer)
    }

    fn of_want(&self, want: DesiredFit, answer: &FitAnswer<SupportedGap>) -> Said {
        let title = format!("{want} at {} mm", f64::from(self.nominal));
        let next = answer.next_trials(want);
        let asked = ("want", want.as_str().into());
        let check = answer
            .supported()
            .and_then(|own| check_of(self.geometry, own.recommended));
        let mut said = self.said(answer, &title, asked, &next, |own| {
            self.gap_text(own, check.as_deref())
        });
        if let Some(own) = answer.supported() {
            let mut draw = json!({
                "mate_mm": self.nominal,
                "opening_mm": own.opening(self.nominal).in_mm(),
            });
            if let Some(call) = check {
                draw["check"] = call.into();
                draw["direction"] = direction_hint(self.geometry).into();
            }
            said.json["draw"] = draw;
        }
        said
    }

    fn at(&self, gap: DesignedGap) -> Said {
        let answer = observed_fit(self.log, self.setup, self.geometry, self.nominal, gap);
        self.of_gap(gap, &answer)
    }

    fn of_gap(&self, gap: DesignedGap, answer: &FitAnswer<SupportedFit>) -> Said {
        let title = format!("a gap of {gap} at {} mm", f64::from(self.nominal));
        let asked = ("at_gap", gap_json(gap));
        self.said(answer, &title, asked, &around(gap), fit_text)
    }

    /// A gap that the caller chose, which stays, and what gave the fit that it is for
    fn review(&self, want: DesiredFit, gap: DesignedGap) -> (Chosen, Vec<Said>) {
        let own = review_gap(self.log, self.setup, self.geometry, self.nominal, want, gap);
        let chosen = Chosen {
            gap,
            want,
            verdict: own.verdict(),
        };
        let answers = vec![
            self.of_gap(gap, &own.observed),
            self.of_want(want, &own.recommended),
        ];
        (chosen, answers)
    }

    fn said<S: serde::Serialize>(
        &self,
        answer: &FitAnswer<S>,
        title: &str,
        (key, asked): (&str, Value),
        next: &[DesignedGap],
        supported: impl Fn(&S) -> String,
    ) -> Said {
        let mut json = json!(answer);
        json[key] = asked;
        let why = match answer {
            FitAnswer::Supported { answer, counts } => {
                return Said {
                    is_supported: true,
                    is_unmatched: false,
                    text: format!("{title}: {}{}", supported(answer), left_out(*counts)),
                    json,
                };
            }
            FitAnswer::UncertainAcrossSizes { lower, upper, .. } => format!(
                "uncertain. Nobody tried this size, and {} mm and {} mm do not support the same answer",
                f64::from(lower.nominal_mm),
                f64::from(upper.nominal_mm)
            ),
            FitAnswer::OutsideMeasuredRange { measured, .. } => format!(
                "unknown. It is outside of the tried sizes from {} to {} mm, and fits change with the size",
                f64::from(measured.min_nominal_mm()),
                f64::from(measured.max_nominal_mm())
            ),
            FitAnswer::ConflictingEvidence { .. } => {
                "conflicting. The prints contradict each other".into()
            }
            FitAnswer::InsufficientEvidence { .. } if key == "at_gap" => {
                "unknown. Nobody tried this gap at this size".into()
            }
            FitAnswer::InsufficientEvidence { .. } => {
                "unknown. No gap that somebody tried gave it".into()
            }
            FitAnswer::NoMatchingEvidence { .. } => {
                "unknown. No print of this setup, kind and orientation has a trial".into()
            }
        };
        let next = self.coupon(next);
        json["next"] = next.clone().into();
        let mut text = format!("{title}: {why}\n");
        for own in answer.observations() {
            text.push_str(&size_text(own));
        }
        text.push_str(&left_out(answer.counts()));
        if let Some(next) = next {
            let size = self.nominal.coupon_mm();
            if size != f64::from(self.nominal) {
                text.push_str(&format!(
                    "  coupon size rounded to {size} mm for the engraved marks\n"
                ));
            }
            text.push_str(&format!("  to find out: {next}\n"));
        }
        Said {
            is_supported: false,
            is_unmatched: matches!(answer, FitAnswer::NoMatchingEvidence { .. }),
            text,
            json,
        }
    }

    fn gap_text(&self, own: &SupportedGap, check: Option<&str>) -> String {
        let gap = own.recommended;
        let advice = match check {
            Some(call) => format!("In a model: `{call}`\n  {}", direction_hint(self.geometry)),
            None => "The gap is below the clearance check resolution.".into(),
        };
        let mut text = format!(
            "draw {gap}, which is {}\n  the opening is {} mm wide for a mate of {} mm. {advice}\n  from {}{}\n",
            gap.designed(),
            own.opening(self.nominal).in_mm(),
            f64::from(self.nominal),
            prints(own.runs()),
            basis_text(own.sizes)
        );
        if let Some([low, high]) = own.range()
            && low != high
        {
            text.push_str(&format!(
                "  it was the same from {} to {} mm per side\n",
                signed(low.per_side_mm()),
                signed(high.per_side_mm())
            ));
        }
        for e in &own.evidence {
            text.push_str(&evidence_text("", e));
        }
        text.push_str(&neighbors_text(own.tighter.as_ref(), own.looser.as_ref()));
        if own.runs() == 1 {
            text.push_str(
                "  one print cannot show how much prints differ, so try it on the next one too\n",
            );
        }
        text
    }

    /// The command for a coupon of the size, with the steps that leave an opening
    fn coupon(&self, next: &[DesignedGap]) -> Option<String> {
        let size = self.nominal.coupon_mm();
        let steps: Vec<_> = next
            .iter()
            .filter(|own| size + own.total_mm() >= LEAST_OPENING)
            .map(|own| (own.value_mm() + 0.0).to_string())
            .collect();
        let basis = match next.first()?.basis() {
            GapBasis::PerSide => "--per-side",
            GapBasis::Total => "--total",
        };
        let lying = match self.geometry.orientation() {
            feruscad::feedback::Orientation::Upright => "upright",
            feruscad::feedback::Orientation::Sideways => "sideways",
            feruscad::feedback::Orientation::Leaning(_) => return None,
        };
        let printer = match self.profile {
            Some(path) => format!(" --printer {}", shell_word(path.to_str()?)),
            None => String::new(),
        };
        (!steps.is_empty()).then(|| {
            format!(
                "feruscad fit coupon --kind {} --size {size} --steps={} {basis} --orientation {lying}{printer}",
                self.geometry.as_str(),
                steps.join(",")
            )
        })
    }

    /// The prints with trials of this kind that differ from the setup in the fewest settings
    fn nearest_setup(&self) -> Option<Near> {
        let own = self.setup.setup();
        let runs = self.log.runs().iter();
        let all: Vec<_> = runs
            .filter(|run| run.trials.iter().any(|t| t.kind == self.geometry))
            .map(|run| differences(own, &run.setup))
            .filter(|differs| !differs.is_empty())
            .collect();
        let differs = all.iter().min_by_key(|differs| differs.len())?.clone();
        let runs = all.iter().filter(|other| **other == differs).count();
        Some(Near { runs, differs })
    }
}

/// The names of the settings that a print has another value for
fn differences(own: &Setup, run: &Setup) -> Vec<&'static str> {
    [
        ("the printer", own.printer != run.printer),
        (
            "the profile digest",
            own.profile_digest != run.profile_digest,
        ),
        ("the filament", own.filament != run.filament),
        ("the slicer", own.slicer != run.slicer),
        ("the nozzle", own.nozzle_mm != run.nozzle_mm),
        ("the layer height", own.layer_mm != run.layer_mm),
        ("the walls", own.walls != run.walls),
        ("the flow", own.flow_percent != run.flow_percent),
        ("the temperature", own.temperature_c != run.temperature_c),
    ]
    .into_iter()
    .filter_map(|(name, is_other)| is_other.then_some(name))
    .collect()
}

fn fit_text(own: &SupportedFit) -> String {
    let mut text = format!(
        "{}, from {}{}\n{}",
        own.observed_fit,
        prints(own.evidence.runs()),
        basis_text(own.sizes),
        evidence_text("", &own.evidence)
    );
    text.push_str(&neighbors_text(own.tighter.as_ref(), own.looser.as_ref()));
    text
}

fn neighbors_text(tighter: Option<&GapEvidence>, looser: Option<&GapEvidence>) -> String {
    let side = |name: &str, own: Option<&GapEvidence>| match own {
        Some(own) => evidence_text(&format!("next {name}: "), own),
        None => format!("  nobody tried a {name} gap\n"),
    };
    side("tighter", tighter) + &side("looser", looser)
}

fn basis_text(sizes: SizeBasis) -> String {
    match sizes {
        SizeBasis::Tried { nominal_mm } => format!(" at {} mm", f64::from(nominal_mm)),
        SizeBasis::Between { lower_mm, upper_mm } => format!(
            " at {} mm and {} mm, which agree",
            f64::from(lower_mm),
            f64::from(upper_mm)
        ),
    }
}

fn size_text(own: &SizeEvidence) -> String {
    let mut text = format!("  at {} mm:\n", f64::from(own.nominal_mm));
    for gap in &own.gaps {
        text.push_str(&evidence_text("  ", gap));
    }
    text
}

fn evidence_text(before: &str, own: &GapEvidence) -> String {
    let fits: Vec<_> = own
        .observed()
        .into_iter()
        .map(ObservedFit::as_str)
        .collect();
    let mut runs: Vec<_> = own.trials.iter().map(|own| own.run.as_str()).collect();
    runs.dedup();
    format!(
        "  {before}{}: {} in {}\n",
        own.gap,
        fits.join(" and "),
        runs.join(", ")
    )
}

fn left_out(counts: RunCounts) -> String {
    let mut out = Vec::new();
    if counts.failed > 0 {
        out.push(format!("{} that failed", prints(counts.failed)));
    }
    if counts.unrecorded > 0 {
        out.push(format!(
            "{} without a recorded flow or temperature",
            prints(counts.unrecorded)
        ));
    }
    if out.is_empty() {
        return String::new();
    }
    format!("  left out: {}\n", out.join(", "))
}

fn prints(count: usize) -> String {
    format!("{count} {}", if count == 1 { "print" } else { "prints" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_clearances_respect_the_side_measurement_resolution() {
        let geometry = FitGeometry::PinInHole(feruscad::feedback::Orientation::Upright);
        let call = |mm| check_of(geometry, DesignedGap::new(mm, GapBasis::PerSide).unwrap());
        assert_eq!(
            call(0.0015).as_deref(),
            Some("clearance(a, b, gap: 0.0015mm, within: 0.001mm, around: Z)?")
        );
        assert_eq!(
            call(0.001).as_deref(),
            Some("clearance(a, b, gap: 0.001mm, within: 0.0005mm)?")
        );
        assert_eq!(
            call(0.000001).as_deref(),
            Some("clearance(a, b, gap: 0.000001mm, within: 0.0000005mm)?")
        );
    }
}
