//! The warnings of all sizes that were built, each told once with the sizes where it is worst

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use feruscad::{Answer, Input, InputValue, Limits, Quantity};
use feruscad_lang::InputInfo;
use feruscad_lang::json::Json;
use feruscad_lang::without_noise;

use super::{EndBuild, Moved, Outcome, answer_at, written};
use crate::show::counted;

/// What the sizes are called from which the others start
const AS_GIVEN: &str = "as given";

/// Points are kept in single precision, with about seven digits
const NOISE: f64 = 1e-6;

/// Advice shown when a warning appears only at range ends and at least one involved input has a range
const NARROW_RANGE_HINT: &str =
    "the sizes as given have no such warning; narrow the input range if you do not need those ends";

/// Caps for follow-up warning probes so `check --ends` stays fast on slow or high-dimensional models
#[derive(Clone, Copy, Debug)]
pub struct ProbeCaps {
    pub bisect_steps: usize,
    pub bisect_builds: usize,
    pub bisect_time: Duration,
    pub attr_builds: usize,
    pub attr_time: Duration,
}

impl Default for ProbeCaps {
    fn default() -> Self {
        Self {
            bisect_steps: 6,
            bisect_builds: 18,
            bisect_time: Duration::from_secs(2),
            attr_builds: 12,
            attr_time: Duration::from_secs(2),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutcomeKind {
    Holds,
    ModelRefuses,
    RuledOut,
    Fails,
}

impl From<&Outcome> for OutcomeKind {
    fn from(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Holds => Self::Holds,
            Outcome::ModelRefuses(_) => Self::ModelRefuses,
            Outcome::RuledOut(_) => Self::RuledOut,
            Outcome::Fails { .. } => Self::Fails,
        }
    }
}

/// Lightweight record of a build already run during end checks, reused by attribution probes
pub struct CachedBuild {
    outcome: OutcomeKind,
    warnings: Option<Vec<Answer>>,
    elapsed: Duration,
}

impl CachedBuild {
    pub fn from_build(build: &EndBuild, elapsed: Duration) -> Self {
        Self {
            outcome: OutcomeKind::from(&build.outcome),
            warnings: build.warnings.clone(),
            elapsed,
        }
    }
}

struct ProbeBudget {
    started: Instant,
    max_time: Duration,
    builds_used: usize,
    max_builds: usize,
}

impl ProbeBudget {
    fn new(max_builds: usize, max_time: Duration) -> Self {
        Self {
            started: Instant::now(),
            max_time,
            builds_used: 0,
            max_builds,
        }
    }

    fn can_probe(&self) -> bool {
        self.builds_used < self.max_builds && self.started.elapsed() < self.max_time
    }

    fn record_build(&mut self) {
        self.builds_used += 1;
    }

    fn is_cheap(&self, single_build: Duration) -> bool {
        !self.max_time.is_zero() && single_build <= self.max_time / 2
    }
}

/// A warning together with the moved inputs of the build that produced it. Empty `moved` means as given
#[derive(Clone)]
struct WarningAt {
    answer: Answer,
    moved: Moved,
    outcome: OutcomeKind,
}

impl WarningAt {
    fn is_as_given(&self) -> bool {
        self.moved.is_empty()
    }

    fn sizes(&self) -> String {
        if self.moved.is_empty() {
            AS_GIVEN.into()
        } else {
            written(&self.moved)
        }
    }

    fn input_names(&self) -> Vec<String> {
        self.moved.iter().map(|(name, _)| name.clone()).collect()
    }
}

/// Approximate point along one continuous input where an end-only warning begins
#[derive(Clone, Debug)]
struct Onset {
    input: String,
    clean: Quantity,
    warns: Quantity,
    steps: usize,
}

impl Onset {
    fn text(&self) -> String {
        let (clean, warns) = format_onset_pair(self.clean, self.warns);
        format!("starts around {}={warns}, clean at {clean}", self.input)
    }

    fn json(&self) -> Json {
        Json::Object(vec![
            ("input", self.input.as_str().into()),
            ("approximate", Json::Bool(true)),
            ("clean", told(self.clean).into()),
            ("warns", told(self.warns).into()),
            ("steps", self.steps.into()),
        ])
    }
}

pub struct Warnings {
    all: Vec<Repeated>,
    /// The builds that came to a design
    judged: usize,
}

/// A warning with the sizes that have it
struct Repeated {
    /// As the first of these sizes has it
    first: WarningAt,
    /// The one farthest beyond its limit, if another one is worse than the first
    worst: Option<WarningAt>,
    /// Approximate onset along one continuous input when the warning starts at a single end
    onset: Option<Onset>,
    /// Whether every input left in the worst case was proven necessary (or at most one input was moved)
    worst_inputs_verified: bool,
    /// Whether an end-only warning involves at least one input with a range that can be narrowed
    has_range_input: bool,
    /// How many sizes have it
    times: usize,
    /// The number of the last of these builds. One can have the same warning at two places
    last: usize,
}

impl Repeated {
    fn worst_or_first(&self) -> &WarningAt {
        self.worst.as_ref().unwrap_or(&self.first)
    }

    fn hint(&self) -> Option<&'static str> {
        (!self.first.is_as_given() && self.has_range_input).then_some(NARROW_RANGE_HINT)
    }
}

impl Warnings {
    /// Starts with the sizes as given
    pub fn new(first: Vec<Answer>) -> Self {
        let mut own = Self {
            all: Vec::new(),
            judged: 0,
        };
        own.note(&first, Vec::new(), OutcomeKind::Holds);
        own
    }

    /// Takes what a build warns about. No build comes twice
    pub fn add(&mut self, build: &EndBuild) {
        if let Some(warned) = &build.warnings {
            self.note(
                warned,
                build.moved.clone(),
                OutcomeKind::from(&build.outcome),
            );
        }
    }

    fn note(&mut self, warned: &[Answer], moved: Moved, outcome: OutcomeKind) {
        self.judged += 1;
        for answer in warned {
            let same = |own: &&mut Repeated| is_same_warning(&own.first.answer, answer);
            let Some(own) = self.all.iter_mut().find(same) else {
                let verified = moved.len() <= 1;
                self.all.push(Repeated {
                    first: WarningAt {
                        answer: answer.clone(),
                        moved: moved.clone(),
                        outcome,
                    },
                    worst: None,
                    onset: None,
                    worst_inputs_verified: verified,
                    has_range_input: false,
                    times: 1,
                    last: self.judged,
                });
                continue;
            };
            if own.last != self.judged {
                own.times += 1;
                own.last = self.judged;
            }
            let before = &own.worst_or_first().answer;
            if is_worse(answer, before) {
                own.worst_inputs_verified = moved.len() <= 1;
                own.worst = Some(WarningAt {
                    answer: answer.clone(),
                    moved: moved.clone(),
                    outcome,
                });
            }
        }
    }

    /// Runs bounded follow-up probes to attribute worst-case inputs and estimate 1D onset places
    pub fn refine(
        &mut self,
        inputs: &[InputInfo],
        stands: &[Input],
        cache: &mut HashMap<Moved, CachedBuild>,
        caps: ProbeCaps,
        build: &mut dyn FnMut(Moved) -> EndBuild,
    ) {
        let mut attr_budget = ProbeBudget::new(caps.attr_builds, caps.attr_time);
        let mut bisect_budget = ProbeBudget::new(caps.bisect_builds, caps.bisect_time);

        for own in &mut self.all {
            attribute_worst(own, cache, &mut attr_budget, build);
            own.onset = bisect_onset(
                own,
                stands,
                cache,
                caps.bisect_steps,
                &mut bisect_budget,
                build,
            );
            own.has_range_input = has_ranged_input(own, inputs);
        }
    }

    /// Each warning once, as it came first
    pub fn all(&self) -> impl Iterator<Item = &Answer> {
        self.all.iter().map(|own| &own.first.answer)
    }

    /// Unique warnings already present on the sizes as given
    pub fn as_given(&self) -> usize {
        self.all
            .iter()
            .filter(|own| own.first.is_as_given())
            .count()
    }

    /// Unique warnings that appeared only at range ends, not on the sizes as given
    pub fn new_at_ends(&self) -> usize {
        self.all
            .iter()
            .filter(|own| !own.first.is_as_given())
            .count()
    }

    /// A line for each. One that only the sizes as given have stands in their report already
    pub fn text(&self, out: &mut String) {
        for own in &self.all {
            let is_as_given = own.first.is_as_given();
            if is_as_given && own.times == 1 {
                continue;
            }
            let _ = write!(
                out,
                "warns {} at {} of {} {}",
                own.first.answer.id(),
                own.times,
                self.judged,
                counted(self.judged, "size", "sizes")
            );
            let worst = own.worst.as_ref();
            if is_as_given {
                if let Some(worst) = worst {
                    let measured = worst.answer.measured.map(told).unwrap_or_default();
                    let limit = worst.answer.limits.map(wanted).unwrap_or_default();
                    let _ = write!(
                        out,
                        ", worst with {}, where it is {measured} and should be {limit}",
                        worst.sizes()
                    );
                }
                out.push_str(", as above\n");
            } else {
                let _ = write!(out, ", first with {}", own.first.sizes());
                if let Some(onset) = &own.onset {
                    let _ = write!(out, " ({})", onset.text());
                }
                if let Some(worst) = worst {
                    let _ = write!(out, ", worst with {}", worst.sizes());
                }
                let shown = own.worst_or_first();
                let _ = writeln!(out, ": {}", without_noise(&shown.answer.finding()));
                if let Some(hint) = own.hint() {
                    let _ = writeln!(out, "  hint: {hint}");
                }
            }
        }
    }

    pub fn json(&self) -> Json {
        let all = self.all.iter().map(|own| {
            let worst = own.worst_or_first();
            let worst_inputs = worst.input_names().into_iter().map(Json::from).collect();
            Json::Object(vec![
                ("id", own.first.answer.id().into()),
                ("only_at_ends", Json::Bool(!own.first.is_as_given())),
                ("times", own.times.into()),
                ("of", self.judged.into()),
                ("first", answer_at(&own.first.answer, &own.first.sizes())),
                ("onset", own.onset.as_ref().map_or(Json::Null, Onset::json)),
                ("worst", answer_at(&worst.answer, &worst.sizes())),
                ("worst_inputs", Json::List(worst_inputs)),
                (
                    "worst_inputs_verified",
                    Json::Bool(own.worst_inputs_verified),
                ),
                ("hint", Json::text_or_null(own.hint())),
            ])
        });
        Json::List(all.collect())
    }
}

/// Removes an input from the worst-case combination only after a build proves the warning and its severity stay unchanged
fn attribute_worst(
    own: &mut Repeated,
    cache: &mut HashMap<Moved, CachedBuild>,
    budget: &mut ProbeBudget,
    build: &mut dyn FnMut(Moved) -> EndBuild,
) {
    let target = own.worst_or_first().clone();
    if target.moved.len() <= 1 {
        own.worst_inputs_verified = true;
        return;
    }
    if let Some(cached) = cache.get(&target.moved)
        && !budget.is_cheap(cached.elapsed)
    {
        own.worst_inputs_verified = false;
        return;
    }

    let mut active = target.moved;
    let mut current_answer = target.answer;
    let target_outcome = target.outcome;
    let mut verified_all = true;
    let mut idx = 0;

    while active.len() > 1 && idx < active.len() {
        let mut fewer = active.clone();
        fewer.remove(idx);
        let probed = if cache.contains_key(&fewer) {
            cache.get(&fewer)
        } else if budget.can_probe() {
            let start = Instant::now();
            let built = build(fewer.clone());
            let elapsed = start.elapsed();
            budget.record_build();
            cache.insert(fewer.clone(), CachedBuild::from_build(&built, elapsed));
            cache.get(&fewer)
        } else {
            verified_all = false;
            break;
        };
        if let Some(cached) = probed
            && cached.outcome == target_outcome
            && let Some(warned) = cached.warnings.as_deref()
            && let Some(found) = matching_warning(warned, &current_answer)
            && same_severity(found, &current_answer)
        {
            active = fewer;
            current_answer = found.clone();
        } else {
            idx += 1;
        }
    }

    own.worst_inputs_verified = verified_all;
    let updated = WarningAt {
        answer: current_answer,
        moved: active,
        outcome: target_outcome,
    };
    if own.worst.is_some() {
        own.worst = Some(updated);
    } else {
        own.first = updated;
    }
}

/// Finds an approximate onset bracket along one continuous input when the warning starts cleanly at a single end
fn bisect_onset(
    own: &Repeated,
    stands: &[Input],
    cache: &HashMap<Moved, CachedBuild>,
    max_steps: usize,
    budget: &mut ProbeBudget,
    build: &mut dyn FnMut(Moved) -> EndBuild,
) -> Option<Onset> {
    if max_steps == 0 || own.first.moved.len() != 1 {
        return None;
    }
    let [(input_name, end_text)] = own.first.moved.as_slice() else {
        return None;
    };
    let stand = stands.iter().find(|item| item.name() == input_name)?;
    let InputValue::Quantity(stand_qty) = *stand.value() else {
        return None;
    };
    let parsed_end = Quantity::parse(end_text).ok()?;
    let end_qty = if parsed_end.value == 0.0 && parsed_end.dimension.is_none() {
        Quantity::new(0.0, stand_qty.dimension)
    } else if parsed_end.dimension == stand_qty.dimension {
        parsed_end
    } else {
        return None;
    };
    if !stand_qty.value.is_finite()
        || !end_qty.value.is_finite()
        || stand_qty.value == end_qty.value
    {
        return None;
    }
    if let Some(cached) = cache.get(&own.first.moved)
        && !budget.is_cheap(cached.elapsed)
    {
        return None;
    }

    let dimension = stand_qty.dimension;
    let mut clean = stand_qty.value;
    let mut warns = end_qty.value;
    let mut steps = 0;

    while steps < max_steps && budget.can_probe() {
        let mid = 0.5 * (clean + warns);
        if !mid.is_finite() || mid == clean || mid == warns {
            break;
        }
        let mid_qty = Quantity::new(mid, dimension);
        let mid_text = told(mid_qty);
        let probe = build(vec![(input_name.clone(), mid_text)]);
        budget.record_build();
        if !matches!(probe.outcome, Outcome::Holds) {
            break;
        }
        let has_warning = probe
            .warned()
            .iter()
            .any(|candidate| is_same_warning(&own.first.answer, candidate));
        if has_warning {
            warns = mid;
        } else {
            clean = mid;
        }
        steps += 1;
    }

    (steps > 0).then(|| Onset {
        input: input_name.clone(),
        clean: Quantity::new(clean, dimension),
        warns: Quantity::new(warns, dimension),
        steps,
    })
}

fn has_ranged_input(own: &Repeated, inputs: &[InputInfo]) -> bool {
    let moved = own
        .first
        .moved
        .iter()
        .chain(own.worst.iter().flat_map(|w| w.moved.iter()));
    moved.into_iter().any(|(name, _)| {
        inputs
            .iter()
            .find(|info| info.name == *name)
            .is_some_and(|info| info.range.is_some())
    })
}

fn matching_warning<'a>(warned: &'a [Answer], target: &Answer) -> Option<&'a Answer> {
    let mut best: Option<&'a Answer> = None;
    for candidate in warned.iter().filter(|own| is_same_warning(own, target)) {
        best = match best {
            Some(prev) if !is_worse(candidate, prev) => Some(prev),
            _ => Some(candidate),
        };
    }
    best
}

fn same_severity(a: &Answer, b: &Answer) -> bool {
    if a.detail != b.detail || a.is_warning != b.is_warning || a.verdict != b.verdict {
        return false;
    }
    match (a.measured, b.measured) {
        (Some(am), Some(bm)) => {
            if am.dimension != bm.dimension || !approx_same(am.value, bm.value) {
                return false;
            }
        }
        (None, None) => return a.text == b.text,
        _ => return false,
    }
    match (a.limits, b.limits) {
        (Some(Limits::AtLeast(al)), Some(Limits::AtLeast(bl))) => {
            al.dimension == bl.dimension && approx_same(al.value, bl.value)
        }
        (Some(Limits::AtMost(ah)), Some(Limits::AtMost(bh))) => {
            ah.dimension == bh.dimension && approx_same(ah.value, bh.value)
        }
        (Some(Limits::Between(al, ah)), Some(Limits::Between(bl, bh))) => {
            al.dimension == bl.dimension
                && ah.dimension == bh.dimension
                && approx_same(al.value, bl.value)
                && approx_same(ah.value, bh.value)
        }
        (None, None) => true,
        _ => false,
    }
}

fn approx_same(a: f64, b: f64) -> bool {
    let scale = a.abs().max(b.abs());
    (a - b).abs() <= NOISE * scale
}

fn format_onset_pair(clean: Quantity, warns: Quantity) -> (String, String) {
    let (clean_u, _) = clean.in_usual_unit();
    let (warns_u, _) = warns.in_usual_unit();
    let span = (warns_u - clean_u).abs();
    let places = if span >= 0.02 {
        2
    } else if span >= 0.002 {
        3
    } else if span >= 0.0002 {
        4
    } else {
        return (told(clean), told(warns));
    };
    let clean_text = format!("{clean:.places$}");
    let warns_text = format!("{warns:.places$}");
    if clean_text == warns_text {
        (told(clean), told(warns))
    } else {
        (clean_text, warns_text)
    }
}

fn told(value: Quantity) -> String {
    without_noise(&value.to_string())
}

fn wanted(limits: Limits) -> String {
    match limits {
        Limits::AtLeast(low) => format!("at least {}", told(low)),
        Limits::AtMost(high) => format!("at most {}", told(high)),
        Limits::Between(low, high) => format!("from {} to {}", told(low), told(high)),
    }
}

/// Whether both warn about the same thing. The numbers and places in it change with nearly every size
pub fn is_same_warning(a: &Answer, b: &Answer) -> bool {
    let kind = |own: &Answer| own.measured.map(|own| own.dimension);
    a.subject == b.subject
        && a.parts == b.parts
        && kind(a) == kind(b)
        && first_words(&a.text) == first_words(&b.text)
}

/// The first sentence without its numbers. Those in a name, which has quotes around it, stay
fn first_words(text: &str) -> String {
    let sentence = text.split_once(". ").map_or(text, |(first, _)| first);
    let pieces = sentence.split('"').enumerate().map(|(at, piece)| {
        if at % 2 == 0 {
            without_numbers(piece)
        } else {
            piece.into()
        }
    });
    pieces.collect::<Vec<_>>().join("\"")
}

pub fn without_numbers(text: &str) -> String {
    let is_kept = |c: &char| !(c.is_ascii_digit() || matches!(c, '.' | '-'));
    text.chars().filter(is_kept).collect()
}

/// How far it is beyond its limit, which can change with the sizes too
fn excess(answer: &Answer) -> Option<f64> {
    let found = answer.measured?.value;
    let below = |low: Quantity| low.value - found;
    let above = |high: Quantity| found - high.value;
    Some(match answer.limits? {
        Limits::AtLeast(low) => below(low),
        Limits::AtMost(high) => above(high),
        Limits::Between(low, high) => below(low).max(above(high)),
    })
}

/// Whether it is farther beyond its limit, by more than files round a point
fn is_worse(a: &Answer, b: &Answer) -> bool {
    let (Some(own), Some(other)) = (excess(a), excess(b)) else {
        return false;
    };
    let size = a.measured.map_or(0.0, |own| own.value.abs());
    own - other > NOISE * size.max(own.abs())
}
