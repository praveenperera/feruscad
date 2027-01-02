//! More builds for the warnings at the ends, to tell where each begins, which inputs it needs and whether a narrower range removes it

use std::time::Duration;

use feruscad::{Answer, Input, InputValue, Quantity};
use feruscad_lang::InputInfo;
use feruscad_lang::json::Json;

use super::warnings::{WarningAt, is_same_warning, is_worse, same_severity};
use super::{EndBuild, Moved, Outcome};

/// How often the search for a place halves what is left, which leaves about 2% of the range
const PLACE_STEPS: usize = 6;

/// How far a size may move from the middle to have fewer digits, as a part of what is left
const ROUNDED_BY: f64 = 0.05;

/// The most digits behind the point that such a size gets
const MOST_DIGITS: usize = 12;

/// What one kind of question may still take
///
/// The builds are the limit for most models, so that two runs tell the same. The time only keeps slow models from taking much longer
#[derive(Clone, Copy, Debug)]
pub struct Share {
    pub builds: usize,
    pub time: Duration,
}

impl Share {
    fn covers(&self, expected: Duration) -> bool {
        self.builds > 0 && !self.time.is_zero() && expected <= self.time
    }

    fn spend(&mut self, took: Duration) {
        self.builds -= 1;
        self.time = self.time.saturating_sub(took);
    }
}

/// The share of each question, so that none uses up what another one needs
#[derive(Clone, Copy, Debug)]
pub struct Shares {
    /// Where warnings begin
    pub place: Share,
    /// Which inputs they need, and whether a narrower range removes them
    pub inputs: Share,
}

impl Default for Shares {
    fn default() -> Self {
        let share = Share {
            builds: 18,
            time: Duration::from_secs(10),
        };
        Self {
            place: share,
            inputs: share,
        }
    }
}

/// What a build says about warnings
enum Came {
    Holds(Vec<Answer>),
    /// It fails, and its design was judged
    Fails(Vec<Answer>),
    /// The model or a rule refuses it, or it came to no design, so nobody knows
    NoDesign,
}

impl Came {
    fn warned(&self) -> Option<&[Answer]> {
        match self {
            Self::Holds(all) | Self::Fails(all) => Some(all),
            Self::NoDesign => None,
        }
    }

    fn holds(&self) -> bool {
        matches!(self, Self::Holds(_))
    }

    /// The worst of the same warnings. A build can have one at two places
    fn same(&self, wanted: &Answer) -> Option<&Answer> {
        let all = self.warned()?.iter();
        all.filter(|own| is_same_warning(own, wanted))
            .reduce(|worst, own| if is_worse(own, worst) { own } else { worst })
    }
}

/// A build with what it showed
pub struct Showed {
    moved: Moved,
    came: Came,
    took: Duration,
}

impl Showed {
    /// The sizes as given, which hold
    pub fn as_given(warned: Vec<Answer>) -> Self {
        Self {
            moved: Vec::new(),
            came: Came::Holds(warned),
            took: Duration::ZERO,
        }
    }
}

impl From<&EndBuild> for Showed {
    fn from(build: &EndBuild) -> Self {
        let came = match (&build.outcome, &build.warnings) {
            (Outcome::Holds, Some(all)) => Came::Holds(all.clone()),
            (Outcome::Fails { .. }, Some(all)) => Came::Fails(all.clone()),
            _ => Came::NoDesign,
        };
        Self {
            moved: build.moved.clone(),
            came,
            took: build.took,
        }
    }
}

/// Where a warning begins between the size as given and one end. Both sizes were built, and between them nobody knows
pub struct Onset {
    input: String,
    clean: String,
    warns: String,
    steps: usize,
}

impl Onset {
    pub fn text(&self) -> String {
        format!(
            "starts around {}={}, clean at {}",
            self.input, self.warns, self.clean
        )
    }

    pub fn json(&self) -> Json {
        Json::Object(vec![
            ("input", self.input.as_str().into()),
            ("approximate", Json::Bool(true)),
            ("clean", self.clean.as_str().into()),
            ("warns", self.warns.as_str().into()),
            ("steps", self.steps.into()),
        ])
    }
}

/// What a warning does without one of its inputs
enum Without<'a> {
    /// It is no less, so it does not need the input
    Stays(&'a Answer),
    /// It is gone or smaller
    Changes,
    /// Nothing was built, or what was built does not compare
    Unknown,
}

/// Everything that was built, and how to build more
pub struct Probes<'a> {
    showed: Vec<Showed>,
    build: &'a mut dyn FnMut(Moved) -> EndBuild,
    /// What fails among the builds made here
    failed: Vec<EndBuild>,
}

impl<'a> Probes<'a> {
    pub fn new(showed: Vec<Showed>, build: &'a mut dyn FnMut(Moved) -> EndBuild) -> Self {
        Self {
            showed,
            build,
            failed: Vec::new(),
        }
    }

    pub fn into_failed(self) -> Vec<EndBuild> {
        self.failed
    }

    fn known(&self, moved: &Moved) -> Option<&Showed> {
        self.showed.iter().find(|own| own.moved == *moved)
    }

    /// How long a build took, which tells about how long one with other sizes takes
    fn took(&self, moved: &Moved) -> Duration {
        self.known(moved).map_or(Duration::ZERO, |own| own.took)
    }

    /// What came of these sizes. Builds them if nobody has and the share covers it
    fn at(&mut self, moved: Moved, expected: Duration, share: &mut Share) -> Option<&Came> {
        if let Some(known) = self.showed.iter().position(|own| own.moved == moved) {
            return Some(&self.showed[known].came);
        }
        if !share.covers(expected) {
            return None;
        }
        let built = (self.build)(moved);
        share.spend(built.took);
        self.showed.push(Showed::from(&built));
        if built.fails() {
            self.failed.push(built);
        }
        self.showed.last().map(|own| &own.came)
    }

    /// The same warning or a worse one without the inputs that it does not need, and whether builds showed that it needs all others
    pub fn needed(&mut self, warning: &WarningAt, share: &mut Share) -> (WarningAt, bool) {
        let expected = self.took(&warning.moved);
        let holds = self
            .known(&warning.moved)
            .is_some_and(|own| own.came.holds());
        let mut own = warning.clone();
        let mut at = 0;
        // whether each look since the last change showed that its input is needed
        let mut looks: Vec<bool> = Vec::new();
        while looks.len() < own.moved.len() {
            at %= own.moved.len();
            let mut fewer = own.moved.clone();
            fewer.remove(at);
            let came = self.at(fewer.clone(), expected, share);
            match without(came, &own.answer, holds) {
                Without::Stays(answer) => {
                    own = WarningAt {
                        answer: answer.clone(),
                        moved: fewer,
                    };
                    looks.clear();
                }
                Without::Changes => {
                    looks.push(true);
                    at += 1;
                }
                Without::Unknown => {
                    looks.push(false);
                    at += 1;
                }
            }
        }
        (own, looks.into_iter().all(|is_needed| is_needed))
    }

    /// Halves the way from the size as given to the end, if one size with a unit or a plain number moved
    pub fn onset(
        &mut self,
        warning: &WarningAt,
        stands: &[Input],
        share: &mut Share,
    ) -> Option<Onset> {
        let [(input, end)] = warning.moved.as_slice() else {
            return None;
        };
        let stand = stands.iter().find(|own| own.name() == input)?;
        let InputValue::Quantity(stand) = *stand.value() else {
            return None;
        };
        let expected = self.took(&warning.moved);
        let (mut clean, mut warns) = (Size::of(stand)?, Size::parse(end, stand)?);
        let mut steps = 0;
        while steps < PLACE_STEPS {
            let Some(middle) = clean.middle(&warns) else {
                break;
            };
            let moved = vec![(input.clone(), middle.text.clone())];
            let Some(came @ Came::Holds(_)) = self.at(moved, expected, share) else {
                break;
            };
            if came.same(&warning.answer).is_some() {
                warns = middle;
            } else {
                clean = middle;
            }
            steps += 1;
        }
        (steps > 0).then(|| Onset {
            input: input.clone(),
            clean: clean.text,
            warns: warns.text,
            steps,
        })
    }

    /// Whether no build has the warning still when its inputs with a range go back to the sizes as given
    pub fn is_of_ranges(
        &mut self,
        warning: &Answer,
        inputs: &[InputInfo],
        share: &mut Share,
    ) -> bool {
        let has_range = |name: &str| {
            let input = inputs.iter().find(|own| own.name == name);
            input.is_some_and(|own| own.range.is_some())
        };
        let mut all: Vec<(Moved, Duration)> = Vec::new();
        for own in &self.showed {
            let mut moved = own.moved.clone();
            moved.retain(|(name, _)| !has_range(name));
            if own.came.same(warning).is_some() && !all.iter().any(|(own, _)| *own == moved) {
                all.push((moved, own.took));
            }
        }
        // what is known already needs no build
        all.sort_by_key(|(moved, _)| self.known(moved).is_none());
        all.into_iter().all(|(moved, expected)| {
            let came = self.at(moved, expected, share);
            came.is_some_and(|own| own.warned().is_some() && own.same(warning).is_none())
        })
    }
}

/// `holds` is whether the build with the input does. One that fails is no other way to show a warning of one that holds
fn without<'a>(came: Option<&'a Came>, answer: &Answer, holds: bool) -> Without<'a> {
    let Some(came) = came.filter(|own| own.warned().is_some()) else {
        return Without::Unknown;
    };
    match came.same(answer) {
        Some(own) if same_severity(own, answer) || is_worse(own, answer) => {
            if came.holds() == holds {
                Without::Stays(own)
            } else {
                Without::Unknown
            }
        }
        _ => Without::Changes,
    }
}

/// A size that was built, as it was written for that
struct Size {
    quantity: Quantity,
    text: String,
}

impl Size {
    fn of(quantity: Quantity) -> Option<Self> {
        quantity.value.is_finite().then(|| Self {
            quantity,
            text: quantity.to_string(),
        })
    }

    /// Reads a size of the same kind as another one. A zero may stand without its unit
    fn parse(text: &str, like: Quantity) -> Option<Self> {
        let read = Quantity::parse(text).ok()?;
        let is_like = read.dimension == like.dimension
            || read.value == 0.0 && read.dimension == Quantity::number(0.0).dimension;
        (is_like && read.value.is_finite()).then(|| Self {
            quantity: Quantity::new(read.value, like.dimension),
            text: text.into(),
        })
    }

    /// A size near the middle with as few digits as it takes, so that what is told is what was built
    fn middle(&self, other: &Self) -> Option<Self> {
        let (a, b) = (self.quantity.value, other.quantity.value);
        let middle = Quantity::new(0.5 * (a + b), self.quantity.dimension);
        let most = ROUNDED_BY * (a - b).abs();
        (0..=MOST_DIGITS).find_map(|digits| {
            let size = Self::parse(&format!("{middle:.digits$}"), middle)?;
            let value = size.quantity.value;
            let is_between = a.min(b) < value && value < a.max(b);
            (is_between && (value - middle.value).abs() <= most).then_some(size)
        })
    }
}
