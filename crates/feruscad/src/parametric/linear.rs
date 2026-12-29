//! Whether two formulas give the same length for every edit

use std::collections::BTreeMap;

use feruscad_files::parametric::{Formula, FormulaExpr, FormulaOp, Key, Parameters};

/// Differences below this come from rounding
const SAME: f64 = 1e-9;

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
        self.terms
            .values()
            .all(|times| times.abs() <= SAME)
            .then_some(self.fixed)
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
            FormulaExpr::Both(_, FormulaOp::Maximum, _)
            | FormulaExpr::Absolute(_)
            | FormulaExpr::Squared(_) => whole(formula),
        }
    }

    fn parameter(&mut self, key: &Key) -> Sum {
        if let Some(known) = self.known.get(key) {
            return known.clone();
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

fn whole(formula: &FormulaExpr) -> Sum {
    Sum::one_of(format!("({formula})"))
}
