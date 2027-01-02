//! Where a formula has a value, and what the source has to say so that it always has one
//!
//! Fusion 2707.1.38 stops without a word at a division by 0 and at the root of a negative number,
//! and every size after them keeps its old value

use eyre::{Result, bail};

use super::evidence;
use super::formula::{Formula, Function, Quantity, Sign};
use super::range::Range;
use crate::{Origin, Outcome, Transfer};

/// What is known about the formulas of a file
pub trait Known {
    /// All values that a formula can have for sizes that the source accepts
    fn range(&self, formula: &Formula) -> Range;
    /// All values that a formula can have for anything that a person enters in Fusion
    fn range_of_any_sizes(&self, formula: &Formula) -> Range;
    /// Whether a formula measures how far two points are apart
    fn is_distance(&self, formula: &Formula) -> bool;
    /// Whether one formula always is a number of times the other, with the sign of that number
    fn is_multiple(&self, formula: &Formula, other: &Formula) -> Option<f64>;
    /// A formula in the words that a person would type
    fn words(&self, formula: &Formula) -> String;
    /// The value now, whatever it counts
    fn amount_now(&self, formula: &Formula) -> Option<Quantity>;
    /// A formula in words that mean the same in the source, if it has them
    fn source_words(&self, formula: &Formula) -> Option<String>;
}

/// What a part of a formula needs to have a value
#[derive(Clone, Copy)]
enum Need<'a> {
    /// The divisor of a quotient is not 0
    Divisor { whole: &'a Formula, by: &'a Formula },
    /// What a root is taken of is not below 0
    Root { whole: &'a Formula, of: &'a Formula },
}

impl<'a> Need<'a> {
    fn all(formula: &'a Formula) -> impl Iterator<Item = Self> {
        let parts = std::iter::once(formula).chain(formula.parts());
        parts.filter_map(|whole| match whole {
            Formula::Both(_, Sign::Over, by) => Some(Self::Divisor { whole, by }),
            Formula::Of(Function::Sqrt, of) => Some(Self::Root { whole, of }),
            _ => None,
        })
    }

    fn is_met(self, range: impl Fn(&Formula) -> Range) -> bool {
        match self {
            Self::Divisor { by, .. } => range(by).is_never_zero(),
            Self::Root { of, .. } => range(of).is_never_below_zero(),
        }
    }

    /// Whether the other need is met exactly when this one is
    fn is_same_as(self, other: Self, known: &impl Known) -> bool {
        match (self, other) {
            (Self::Divisor { by: a, .. }, Self::Divisor { by: b, .. }) => {
                known.is_multiple(a, b).is_some()
            }
            (Self::Root { of: a, .. }, Self::Root { of: b, .. }) => {
                known.is_multiple(a, b).is_some_and(|times| times > 0.0)
            }
            _ => false,
        }
    }

    fn limit(self, known: &impl Known) -> String {
        match self {
            Self::Divisor { by, .. } => format!("{} stays away from 0", known.words(by)),
            Self::Root { of, .. } => format!("{} does not go below 0", known.words(of)),
        }
    }
}

/// A line for the source that keeps a formula away from 0, or only from going below it
fn example(of: &Formula, needs: Needs, known: &impl Known) -> Option<String> {
    let now = known.amount_now(of)?;
    let unit = now.source_unit()?;
    let limit = match needs {
        Needs::NotBelow => ">=",
        Needs::NotZero if now.value < 0.0 => "<",
        Needs::NotZero => ">",
    };
    let words = known.source_words(of)?;
    Some(format!("`require {words} {limit} 0{unit}`"))
}

/// What an example asks of a formula
#[derive(Clone, Copy)]
enum Needs {
    NotZero,
    NotBelow,
}

/// The most letters of a line about the coordinates of two points. `distance_to` says it in fewer
const WIDEST_DISTANCE: usize = 120;

fn advice(example: Option<String>) -> String {
    let such = example.map_or_else(String::new, |own| format!(", such as {own} in `build`"));
    format!("State a limit for it in the source{such}")
}

/// Fails unless every divisor stays away from 0 and every root is taken of something that is not
/// below 0, for all values that the source accepts
pub fn check(formula: &Formula, known: &impl Known) -> Result<()> {
    match Need::all(formula).find(|own| !own.is_met(|of| known.range(of))) {
        None => Ok(()),
        Some(Need::Divisor { whole, by }) => {
            let is_distance = known.is_distance(by);
            let example = example(by, Needs::NotZero, known);
            let mut advice =
                advice(example.filter(|own| !is_distance || own.len() <= WIDEST_DISTANCE));
            if is_distance {
                advice += ". For two points `from` and `to`, a limit on `from.distance_to(to)` says the same";
            }
            bail!(
                "{} divides by {}, which nothing in the source keeps away from 0, and Fusion keeps old sizes without a word when it is 0. {advice}",
                known.words(whole),
                known.words(by)
            )
        }
        Some(Need::Root { whole, of }) => bail!(
            "{} takes the root of {}, which nothing in the source keeps from going below 0, and Fusion keeps old sizes without a word then. {}",
            known.words(whole),
            known.words(of),
            advice(example(
                of.counted_area().unwrap_or(of),
                Needs::NotBelow,
                known
            ))
        ),
    }
}

/// Names each divisor and each root that only a limit of the source keeps in order, as Fusion does
/// not check that limit. The equations come with the item of the file that has them
pub fn limits<'a>(
    equations: impl Iterator<Item = (String, &'a Formula)>,
    known: &impl Known,
) -> Vec<Transfer> {
    let mut found: Vec<(String, Need<'a>)> = Vec::new();
    for (item, formula) in equations {
        for need in Need::all(formula) {
            if !need.is_met(|of| known.range_of_any_sizes(of))
                && !found.iter().any(|(_, own)| need.is_same_as(*own, known))
            {
                found.push((item.clone(), need));
            }
        }
    }
    let notes = found.into_iter().map(|(item, need)| {
        let origin = Origin::Inferred;
        evidence(
            &item,
            "equation",
            origin,
            Outcome::Translated,
            "source_limits",
        )
        .detail(format!(
            "The equations rely on a limit of the source: {}",
            need.limit(known)
        ))
    });
    notes.collect()
}
