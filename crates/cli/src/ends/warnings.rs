//! The warnings of all sizes that were built, each told once with the sizes where it is worst

use std::fmt::Write as _;
use std::mem;

use feruscad::{Answer, Input, Limits, Quantity};
use feruscad_lang::InputInfo;
use feruscad_lang::json::Json;
use feruscad_lang::without_noise;

use super::probes::{Onset, Probes, Share, Shares, Showed};
use super::{EndBuild, Moved, answer_at, written};
use crate::show::counted;

/// What the sizes are called from which the others start
const AS_GIVEN: &str = "as given";

/// Points are kept in single precision, with about seven digits
const NOISE: f64 = 1e-6;

/// Only for a warning that is gone once all ranges are narrow enough
const NARROW_RANGE_HINT: &str =
    "the sizes as given have no such warning; narrow the input range if you do not need those ends";

/// A warning together with the moved inputs of the build that produced it. Empty `moved` means as given
#[derive(Clone)]
pub struct WarningAt {
    pub answer: Answer,
    pub moved: Moved,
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

pub struct Warnings {
    all: Vec<Repeated>,
    /// The builds that came to a design
    judged: usize,
    showed: Vec<Showed>,
    /// Those that only the builds of the closer look have, each where it is worst
    inside: Vec<WarningAt>,
}

/// A warning with the sizes that have it
struct Repeated {
    /// As the first of these sizes has it
    first: WarningAt,
    /// The one farthest beyond its limit, if another one is worse than the first
    worst: Option<WarningAt>,
    /// How often the way to the first one was halved to find where it begins
    steps: usize,
    /// Where it begins, if one input alone brings it and that was found
    onset: Option<Onset>,
    /// Whether builds showed that the worst case needs each of its inputs
    is_worst_verified: bool,
    /// Whether it is gone once the ranges are narrow enough
    is_of_ranges: bool,
    /// How many sizes have it
    times: usize,
    /// The number of the last of these builds. One can have the same warning at two places
    last: usize,
}

impl Repeated {
    fn worst_or_first(&self) -> &WarningAt {
        self.worst.as_ref().unwrap_or(&self.first)
    }

    /// Takes the worst of all builds, without the inputs that it does not need
    fn settle_worst(&mut self, probes: &mut Probes<'_>, share: &mut Share) {
        if let Some(worse) = probes.worse(self.worst_or_first()) {
            self.worst = Some(worse);
        }
        let (worst, is_verified) = probes.needed(self.worst_or_first(), share);
        match &mut self.worst {
            Some(before) => *before = worst,
            None => self.first = worst,
        }
        self.is_worst_verified = is_verified;
    }

    fn hint(&self) -> Option<&'static str> {
        self.is_of_ranges.then_some(NARROW_RANGE_HINT)
    }
}

impl Warnings {
    /// Starts with the sizes as given
    pub fn new(first: Vec<Answer>) -> Self {
        let mut own = Self {
            all: Vec::new(),
            judged: 0,
            showed: Vec::new(),
            inside: Vec::new(),
        };
        own.note(&first, &Vec::new());
        own.showed.push(Showed::as_given(first));
        own
    }

    /// Takes what a build warns about. No build comes twice
    pub fn add(&mut self, build: &EndBuild) {
        if let Some(warned) = &build.warnings {
            self.note(warned, &build.moved);
        }
        self.showed.push(Showed::from(build));
    }

    fn note(&mut self, warned: &[Answer], moved: &Moved) {
        self.judged += 1;
        for answer in warned {
            let here = || WarningAt {
                answer: answer.clone(),
                moved: moved.clone(),
            };
            let same = |own: &&mut Repeated| is_same_warning(&own.first.answer, answer);
            let Some(own) = self.all.iter_mut().find(same) else {
                self.all.push(Repeated {
                    first: here(),
                    worst: None,
                    steps: 0,
                    onset: None,
                    is_worst_verified: false,
                    is_of_ranges: false,
                    times: 1,
                    last: self.judged,
                });
                continue;
            };
            if own.last != self.judged {
                own.times += 1;
                own.last = self.judged;
            }
            if is_worse(answer, &own.worst_or_first().answer) {
                own.worst = Some(here());
            }
        }
    }

    /// Builds more sizes to tell about each warning what it needs and where it begins. Gives those of them that fail or are refused by
    /// the model
    pub fn look_closer(
        &mut self,
        inputs: &[InputInfo],
        stands: &[Input],
        mut shares: Shares,
        build: &mut dyn FnMut(Moved) -> EndBuild,
    ) -> Vec<EndBuild> {
        let mut probes = Probes::new(mem::take(&mut self.showed), build);
        for own in &mut self.all {
            own.settle_worst(&mut probes, &mut shares.inputs);
            own.steps = probes.halve(&own.first, stands, &mut shares.place);
        }
        // each build can show something worse about any warning, so this goes on until there is no new one
        loop {
            let before = probes.looked_at();
            for own in &mut self.all {
                own.settle_worst(&mut probes, &mut shares.inputs);
            }
            if probes.looked_at() > before {
                continue;
            }
            for own in self.all.iter_mut().filter(|own| !own.first.is_as_given()) {
                own.is_of_ranges =
                    probes.is_of_ranges(&own.first.answer, inputs, &mut shares.inputs);
            }
            if probes.looked_at() == before {
                break;
            }
        }
        for own in &mut self.all {
            own.onset = probes.onset(&own.first, stands, own.steps);
        }
        for found in probes.warned() {
            let is_it = |own: &WarningAt| is_same_warning(&own.answer, &found.answer);
            if self.all.iter().any(|own| is_it(&own.first)) {
                continue;
            }
            match self.inside.iter_mut().find(|own| is_it(own)) {
                Some(own) if is_worse(&found.answer, &own.answer) => *own = found,
                Some(_) => {}
                None => self.inside.push(found),
            }
        }
        probes.into_troubles()
    }

    /// Each warning once, as it came first
    pub fn all(&self) -> impl Iterator<Item = &Answer> {
        self.all.iter().map(|own| &own.first.answer)
    }

    /// Unique warnings that appeared only at range ends, not on the sizes as given
    pub fn new_at_ends(&self) -> usize {
        self.all
            .iter()
            .filter(|own| !own.first.is_as_given())
            .count()
    }

    /// Unique warnings that neither the sizes as given nor the ends have
    pub fn new_inside(&self) -> usize {
        self.inside.len()
    }

    /// A line for each. One that only the sizes as given have stands in their report already
    pub fn text(&self, out: &mut String) {
        for own in &self.all {
            let is_as_given = own.first.is_as_given();
            if own.times == 1 && own.worst_or_first().is_as_given() {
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
        for own in &self.inside {
            let (sizes, id) = (own.sizes(), own.answer.id());
            let finding = without_noise(&own.answer.finding());
            let _ = writeln!(out, "warns inside the ranges with {sizes}: {id}: {finding}");
        }
    }

    pub fn inside_json(&self) -> Json {
        let all = self.inside.iter();
        Json::List(
            all.map(|own| answer_at(&own.answer, &own.sizes()))
                .collect(),
        )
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
                ("worst_inputs_verified", Json::Bool(own.is_worst_verified)),
                ("hint", Json::text_or_null(own.hint())),
            ])
        });
        Json::List(all.collect())
    }
}

/// Whether it is the same warning with the same numbers, apart from the noise in them
pub fn same_severity(a: &Answer, b: &Answer) -> bool {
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
pub fn is_worse(a: &Answer, b: &Answer) -> bool {
    let (Some(own), Some(other)) = (excess(a), excess(b)) else {
        return false;
    };
    let size = a.measured.map_or(0.0, |own| own.value.abs());
    own - other > NOISE * size.max(own.abs())
}
