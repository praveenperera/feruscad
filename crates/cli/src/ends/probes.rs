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

    fn spend(&mut self, showed: &Showed) {
        // a size that an input does not take costs no build
        self.builds -= usize::from(!matches!(showed.came, Came::NoSize));
        self.time = self.time.saturating_sub(showed.took);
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
    /// The model refuses it, or it came to no design, so nobody knows
    NoDesign,
    /// The type of an input or a rule does not allow it. So it is no size of this model, and nothing was built
    NoSize,
}

impl Came {
    fn warned(&self) -> Option<&[Answer]> {
        match self {
            Self::Holds(all) | Self::Fails(all) => Some(all),
            Self::NoDesign | Self::NoSize => None,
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
            (Outcome::BreaksType { .. } | Outcome::RuledOut(_), _) => Came::NoSize,
            _ => Came::NoDesign,
        };
        Self {
            moved: build.moved.clone(),
            came,
            took: build.took,
        }
    }
}

/// Where a warning begins between the size as given and one end. Both sizes were built, and no size between them is known to hold or to
/// warn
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

/// The way from the size as given to an end, if one size with a unit or a plain number moved
struct Way {
    input: String,
    stand: Size,
    end: Size,
}

impl Way {
    fn of(warning: &WarningAt, stands: &[Input]) -> Option<Self> {
        let [(input, end)] = warning.moved.as_slice() else {
            return None;
        };
        let stand = stands.iter().find(|own| own.name() == input)?;
        let InputValue::Quantity(stand) = *stand.value() else {
            return None;
        };
        Some(Self {
            input: input.clone(),
            stand: Size::of(stand)?,
            end: Size::parse(end, stand)?,
        })
    }

    /// The size on this way, if no other input moved
    fn size(&self, moved: &Moved) -> Option<Size> {
        match moved.as_slice() {
            [(input, size)] if *input == self.input => Size::parse(size, self.stand.quantity),
            _ => None,
        }
    }
}

/// Everything that was built, and how to build more
pub struct Probes<'a> {
    showed: Vec<Showed>,
    /// How many of them were there before
    given: usize,
    build: &'a mut dyn FnMut(Moved) -> EndBuild,
    /// What fails or is refused by the model among the builds made here
    troubles: Vec<EndBuild>,
}

impl<'a> Probes<'a> {
    pub fn new(showed: Vec<Showed>, build: &'a mut dyn FnMut(Moved) -> EndBuild) -> Self {
        Self {
            given: showed.len(),
            showed,
            build,
            troubles: Vec::new(),
        }
    }

    pub fn into_troubles(self) -> Vec<EndBuild> {
        self.troubles
    }

    /// How many sizes were looked at. As long as it stays the same, nobody knows more than before
    pub fn looked_at(&self) -> usize {
        self.showed.len()
    }

    /// The warnings of the builds made here
    pub fn warned(&self) -> impl Iterator<Item = WarningAt> {
        self.showed[self.given..].iter().flat_map(|own| {
            let all = own.came.warned().unwrap_or_default().iter();
            all.map(|answer| WarningAt {
                answer: answer.clone(),
                moved: own.moved.clone(),
            })
        })
    }

    /// The same warning where it is farthest beyond its limit, if that is farther than here
    pub fn worse(&self, warning: &WarningAt) -> Option<WarningAt> {
        let all = self.showed.iter();
        let all = all.filter_map(|own| Some((own, own.came.same(&warning.answer)?)));
        let (own, answer) = all
            .filter(|(_, answer)| is_worse(answer, &warning.answer))
            .reduce(|worst, own| if is_worse(own.1, worst.1) { own } else { worst })?;
        Some(WarningAt {
            answer: answer.clone(),
            moved: own.moved.clone(),
        })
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
        let showed = Showed::from(&built);
        share.spend(&showed);
        if !matches!(showed.came, Came::NoSize) && (built.fails() || built.is_refused()) {
            self.troubles.push(built);
        }
        self.showed.push(showed);
        self.showed.last().map(|own| &own.came)
    }

    /// The same warning or a worse one without the inputs that it does not need, and whether builds showed that it needs all others
    pub fn needed(&mut self, warning: &WarningAt, share: &mut Share) -> (WarningAt, bool) {
        let expected = self.took(&warning.moved);
        let mut own = warning.clone();
        let mut at = 0;
        // whether each look since the last change showed that its input is needed
        let mut looks: Vec<bool> = Vec::new();
        while looks.len() < own.moved.len() {
            at %= own.moved.len();
            let holds = self.known(&own.moved).is_some_and(|own| own.came.holds());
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

    /// Halves the way to the end a few times, and gives how often. An input may not take every size on it, so each time others that are
    /// rounder follow the one in the middle
    pub fn halve(&mut self, warning: &WarningAt, stands: &[Input], share: &mut Share) -> usize {
        let Some(way) = Way::of(warning, stands) else {
            return 0;
        };
        let expected = self.took(&warning.moved);
        let halved = (0..PLACE_STEPS).take_while(|_| {
            let (clean, warns) = self.place(&way, &warning.answer);
            for size in clean.between(&warns) {
                let moved = vec![(way.input.clone(), size.text)];
                match self.at(moved, expected, share) {
                    Some(Came::NoSize) => {}
                    Some(Came::Holds(_)) => return true,
                    Some(Came::Fails(_) | Came::NoDesign) | None => return false,
                }
            }
            false
        });
        halved.count()
    }

    /// Where the warning begins after so many steps, by all that was built on the way
    pub fn onset(&self, warning: &WarningAt, stands: &[Input], steps: usize) -> Option<Onset> {
        let way = Way::of(warning, stands).filter(|_| steps > 0)?;
        let (clean, warns) = self.place(&way, &warning.answer);
        Some(Onset {
            input: way.input,
            clean: clean.text,
            warns: warns.text,
            steps,
        })
    }

    /// The first size on the way that is known to warn, and the last one before it that holds without the warning
    fn place(&self, way: &Way, warning: &Answer) -> (Size, Size) {
        let (mut clean, mut warns) = (way.stand.clone(), way.end.clone());
        let sizes = || {
            let all = self.showed.iter();
            all.filter_map(|own| Some((way.size(&own.moved)?, &own.came)))
        };
        for (size, came) in sizes() {
            if came.same(warning).is_some() && size.is_between(&way.stand, &warns) {
                warns = size;
            }
        }
        for (size, came) in sizes() {
            if came.holds() && came.same(warning).is_none() && size.is_between(&clean, &warns) {
                clean = size;
            }
        }
        (clean, warns)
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

/// `holds` is whether the build with the input does. Then one that fails is no other way to show its warning
fn without<'a>(came: Option<&'a Came>, answer: &Answer, holds: bool) -> Without<'a> {
    let Some(came) = came.filter(|own| own.warned().is_some()) else {
        return Without::Unknown;
    };
    match came.same(answer) {
        Some(own) if same_severity(own, answer) || is_worse(own, answer) => {
            if holds && !came.holds() {
                Without::Unknown
            } else {
                Without::Stays(own)
            }
        }
        _ => Without::Changes,
    }
}

/// A size as it is written for a build
#[derive(Clone)]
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

    fn is_between(&self, a: &Self, b: &Self) -> bool {
        let [own, a, b] = [self, a, b].map(|own| own.quantity.value);
        a.min(b) < own && own < a.max(b)
    }

    /// Sizes between two others, with the best one for halving first: one near the middle with as few digits as it takes, so that what
    /// is told is what was built. Rounder ones on both sides of the middle follow
    fn between(&self, other: &Self) -> Vec<Self> {
        let (a, b) = (self.quantity.value, other.quantity.value);
        let middle = Quantity::new(0.5 * (a + b), self.quantity.dimension);
        let most = ROUNDED_BY * (a - b).abs();
        let near = (0..=MOST_DIGITS).find_map(|digits| {
            let size = Self::parse(&format!("{middle:.digits$}"), middle)?;
            ((size.quantity.value - middle.value).abs() <= most).then_some(size)
        });

        let (count, unit) = middle.in_usual_unit();
        let in_unit = |own: f64| Quantity::new(own, middle.dimension).in_usual_unit().0;
        let span = (in_unit(a) - in_unit(b)).abs();
        let powers = -(MOST_DIGITS as i32)..=MOST_DIGITS as i32;
        let steps = powers.flat_map(|power| {
            let digits = usize::try_from(-power).unwrap_or(0);
            // a step is as exact as its text
            let step =
                move |own: i32| Some((format!("{own}e{power}").parse::<f64>().ok()?, digits));
            [1, 2, 5].into_iter().filter_map(step)
        });
        let steps = steps.filter(|(step, _)| (ROUNDED_BY * span..=span).contains(step));
        let rounder = steps.flat_map(|(step, digits)| {
            let middle = count / step;
            let sides = [middle.ceil() - 1.0, middle.floor() + 1.0];
            // a zero has no sign
            sides.map(|own| format!("{:.digits$}{unit}", own * step + 0.0))
        });
        // written as everywhere, so that no size is built twice
        let rounder = rounder.filter_map(|text| Self::of(Self::parse(&text, middle)?.quantity));
        let all = near.into_iter().chain(rounder);
        all.filter(|own| own.is_between(self, other)).collect()
    }
}
