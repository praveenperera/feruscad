//! What a formula gives for every edit, and not only for the parameters of now

use std::collections::BTreeMap;

use feruscad_files::parametric::{Formula, FormulaExpr, FormulaOp, Key, Parameters};

/// The lowest and the highest value of each parameter that has a range
pub(super) type Ranges = BTreeMap<String, (f64, f64)>;

/// A sum of a number and of independent terms, each so many times
#[derive(Clone, Default)]
struct Sum {
    fixed: f64,
    terms: BTreeMap<String, f64>,
}

impl Sum {
    fn number(fixed: f64) -> Self {
        Self {
            fixed,
            ..Self::default()
        }
    }

    fn one_of(term: String) -> Self {
        Self {
            terms: BTreeMap::from([(term, 1.)]),
            ..Self::default()
        }
    }

    fn times(mut self, by: f64) -> Self {
        self.fixed *= by;
        self.terms.values_mut().for_each(|own| *own *= by);
        self
    }

    fn plus(mut self, other: Self) -> Self {
        self.fixed += other.fixed;
        for (term, times) in other.terms {
            *self.terms.entry(term).or_default() += times;
        }
        self
    }

    fn as_number(&self) -> Option<f64> {
        // the range of a parameter can be any size, so no share of it is too small to count
        self.terms
            .values()
            .all(|&times| times == 0.)
            .then_some(self.fixed)
    }

    fn least(&self, ranges: &Ranges) -> Option<f64> {
        self.terms
            .iter()
            .filter(|&(_, &times)| times != 0.)
            .try_fold(self.fixed, |sum, (term, times)| {
                let &(low, high) = ranges.get(term)?;
                Some(sum + times * if *times > 0. { low } else { high })
            })
    }
}

/// Follows equations down to the parameters that somebody can edit
pub(super) struct Equations<'a> {
    parameters: &'a Parameters,
    /// Whether a parameter only names a literal of the builder
    is_literal: &'a dyn Fn(&Key) -> bool,
    known: BTreeMap<Key, Sum>,
}

impl<'a> Equations<'a> {
    pub fn new(parameters: &'a Parameters, is_literal: &'a dyn Fn(&Key) -> bool) -> Self {
        Self {
            parameters,
            is_literal,
            known: BTreeMap::new(),
        }
    }

    /// Whether they agree whatever the parameters are. Two that agree only by a rule that this does
    /// not know count as different
    pub fn always_agree(&mut self, one: &Formula, other: &Formula) -> bool {
        let gap = self.sum(one.view()).plus(self.sum(other.view()).times(-1.));
        gap.as_number()
            .is_some_and(|rest| rest.abs() <= super::lower::POSITION_MM)
    }

    fn sum(&mut self, formula: &FormulaExpr) -> Sum {
        match formula {
            FormulaExpr::Value(amount) => Sum::number(amount.value),
            FormulaExpr::Parameter(key) => self.parameter(key),
            FormulaExpr::Negative(of) => self.sum(of).times(-1.),
            FormulaExpr::Both(a, FormulaOp::Plus, b) => self.sum(a).plus(self.sum(b)),
            FormulaExpr::Both(a, FormulaOp::Minus, b) => self.sum(a).plus(self.sum(b).times(-1.)),
            FormulaExpr::Both(a, FormulaOp::Times, b) => {
                let (left, right) = (self.sum(a), self.sum(b));
                match (left.as_number(), right.as_number()) {
                    (_, Some(by)) => left.times(by),
                    (Some(by), _) => right.times(by),
                    _ => whole(formula),
                }
            }
            FormulaExpr::Both(a, FormulaOp::Over, b) => match self.sum(b).as_number() {
                Some(by) if by != 0. => self.sum(a).times(1. / by),
                _ => whole(formula),
            },
            FormulaExpr::PositiveLength(of) => self.sum(of),
            FormulaExpr::Both(_, FormulaOp::Maximum | FormulaOp::Minimum, _)
            | FormulaExpr::Absolute(_)
            | FormulaExpr::Squared(_)
            | FormulaExpr::Sin(_)
            | FormulaExpr::Cos(_)
            | FormulaExpr::Tan(_)
            | FormulaExpr::Sqrt(_)
            | FormulaExpr::Floor(_) => whole(formula),
        }
    }

    fn parameter(&mut self, key: &Key) -> Sum {
        if let Some(known) = self.known.get(key) {
            return known.clone();
        }
        // A printer edit can change this equation independently of its nominal input.
        if self.parameters.printer_rule(key).is_some() {
            return Sum::one_of(key.to_string());
        }
        let equation = self
            .parameters
            .formulas()
            .iter()
            .find(|(own, _)| own == key);
        let sum = match equation {
            Some((_, formula)) if !formula.is_fixed() || (self.is_literal)(key) => {
                self.sum(formula.view())
            }
            _ => Sum::one_of(key.to_string()),
        };
        self.known.insert(key.clone(), sum.clone());
        sum
    }
}

/// The least that a formula can be while the parameters in it are in their ranges, or none where this
/// cannot tell
///
/// A parameter with an equation has no range. An edit can replace the equation, so what it gives now
/// tells nothing
pub(super) fn least(formula: &Formula, ranges: &Ranges) -> Option<f64> {
    let unknown = Parameters::default();
    let mut equations = Equations::new(&unknown, &|_| false);
    equations.sum(formula.view()).least(ranges)
}

fn whole(formula: &FormulaExpr) -> Sum {
    Sum::one_of(format!("({formula})"))
}
