//! Formulas that one CADIR dimension states
//!
//! A dimension holds a number, a parameter or a negated parameter. A model can write the same size in
//! other ways, such as a corner at `width / 2 + width * 0.5`, so sizes are compared as sums of
//! parameters.
use super::{export, import};
use cadmpeg_ir::design::dimension::Dimension;
use feruscad_files::parametric::{Formula, FormulaExpr, FormulaOp, Key, Parameters};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

/// What a dimension holds, in the units of FerusCAD
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Size {
    Number(f64),
    Parameter(Key),
    Negated(Key),
}

impl Size {
    /// The size as a formula, where `number` gives a number its unit
    pub(super) fn formula(&self, number: impl FnOnce(f64) -> Formula) -> Formula {
        match self {
            Self::Number(value) => number(*value),
            Self::Parameter(name) => Formula::of(name),
            Self::Negated(name) => -Formula::of(name),
        }
    }

    /// The dimension, if `make` takes the value that the size has now
    pub(super) fn write<T>(
        &self,
        parameters: &Parameters,
        ids: &export::Params,
        make: impl FnOnce(f64) -> Option<T>,
    ) -> Result<Dimension<T>, Unwritten> {
        let value = match self {
            Self::Number(value) => *value,
            Self::Parameter(name) | Self::Negated(name) => {
                let value = parameters.value(name).map_err(|_| Unwritten::NoParameter)?;
                if matches!(self, Self::Negated(_)) {
                    -value.value
                } else {
                    value.value
                }
            }
        };
        let literal = make(value).ok_or(Unwritten::OutOfRange)?;
        let id = |name| ids.get(name).cloned().ok_or(Unwritten::NoParameter);
        Ok(match self {
            Self::Number(_) => Dimension::Literal(literal),
            Self::Parameter(name) => Dimension::Parameter(id(name)?),
            Self::Negated(name) => Dimension::Negated(id(name)?),
        })
    }

    pub(super) fn read<T>(
        dimension: &Dimension<T>,
        ids: &import::Params,
        number: impl FnOnce(&T) -> f64,
    ) -> Option<Self> {
        Some(match dimension {
            Dimension::Literal(value) => Self::Number(number(value)),
            Dimension::Parameter(id) => Self::Parameter(ids.get(id)?.clone()),
            Dimension::Negated(id) => Self::Negated(ids.get(id)?.clone()),
        })
    }
}

/// Why a size has no dimension
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unwritten {
    /// CADIR does not allow the value
    OutOfRange,
    /// The document has no such parameter in the scope of the dimension
    NoParameter,
}

/// A number and multiples of parameters that no equation defines
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sum {
    number: f64,
    slopes: BTreeMap<Key, f64>,
}

impl Sum {
    pub(super) fn number(&self) -> Option<f64> {
        self.slopes.is_empty().then_some(self.number)
    }

    fn of_number(number: f64) -> Self {
        Self {
            number,
            slopes: BTreeMap::new(),
        }
    }

    fn of_parameter(name: &Key) -> Self {
        Self {
            number: 0.,
            slopes: BTreeMap::from([(name.clone(), 1.)]),
        }
    }

    pub(super) fn scaled(mut self, by: f64) -> Self {
        self.number *= by;
        for slope in self.slopes.values_mut() {
            *slope *= by;
        }
        self.settled()
    }

    pub(super) fn plus(mut self, other: &Self) -> Self {
        self.number += other.number;
        for (name, slope) in &other.slopes {
            *self.slopes.entry(name.clone()).or_default() += slope;
        }
        self.settled()
    }

    pub(super) fn minus(self, other: &Self) -> Self {
        self.plus(&other.clone().scaled(-1.))
    }

    fn settled(mut self) -> Self {
        self.slopes.retain(|_, slope| *slope != 0.);
        self
    }
}

/// The equations of a model, each read once
pub(super) struct Equations<'a> {
    parameters: &'a Parameters,
    known: RefCell<BTreeMap<Key, Sum>>,
}

impl<'a> Equations<'a> {
    pub(super) fn new(parameters: &'a Parameters) -> Self {
        Self {
            parameters,
            known: RefCell::default(),
        }
    }

    /// The one dimension that says the same as a formula
    pub(super) fn size(&self, formula: &Formula) -> Option<Size> {
        let mut guarded = Vec::new();
        let sum = self.sum(formula, &mut guarded)?;
        if !guarded.is_empty() {
            return None;
        }
        self.named(&sum, [formula])
    }

    /// The size of a sum, which names a parameter that one of the formulas has
    pub(super) fn named<'f>(
        &self,
        sum: &Sum,
        formulas: impl IntoIterator<Item = &'f Formula>,
    ) -> Option<Size> {
        if let Some(number) = sum.number() {
            return Some(Size::Number(number));
        }
        let mut names = BTreeSet::new();
        for formula in formulas {
            let dimension = self.parameters.value_of(formula).ok()?.dimension;
            names.extend(formula.parameters().into_iter().filter(|name| {
                // the sums carry no units
                (self.parameters.value(name)).is_ok_and(|value| value.dimension == dimension)
            }));
        }
        let opposite = sum.clone().scaled(-1.);
        names.into_iter().find_map(|name| {
            let own = self.parameter(&name);
            if own == *sum {
                Some(Size::Parameter(name))
            } else {
                (own == opposite).then_some(Size::Negated(name))
            }
        })
    }

    /// A formula as a sum, if it is one
    ///
    /// A check that an operand is above zero leaves the sum, and its operand joins `guarded`
    pub(super) fn sum(&self, formula: &Formula, guarded: &mut Vec<Sum>) -> Option<Sum> {
        if formula.is_fixed() {
            let value = self.parameters.value_of(formula).ok()?.value;
            return Some(Sum::of_number(value));
        }
        self.expression(formula.view(), &mut Some(guarded))
    }

    /// What a sum gives with the parameters as they are
    pub(super) fn value(&self, sum: &Sum) -> Option<f64> {
        (sum.slopes.iter()).try_fold(sum.number, |total, (name, slope)| {
            Some(total + slope * self.parameters.value(name).ok()?.value)
        })
    }

    fn parameter(&self, name: &Key) -> Sum {
        if let Some(sum) = self.known.borrow().get(name) {
            return sum.clone();
        }
        let equation = (self.parameters.formulas().iter())
            .find(|(own, _)| own == name)
            .filter(|(_, formula)| {
                !formula.is_fixed()
                    && self.parameters.choice_rule(name).is_none()
                    && self.parameters.printer_rule(name).is_none()
            });
        let sum = equation
            .and_then(|(_, formula)| self.expression(formula.view(), &mut None))
            .unwrap_or_else(|| Sum::of_parameter(name));
        self.known.borrow_mut().insert(name.clone(), sum.clone());
        sum
    }

    fn expression(&self, of: &FormulaExpr, guarded: &mut Option<&mut Vec<Sum>>) -> Option<Sum> {
        let sum = match of {
            FormulaExpr::Value(own) => Sum::of_number(own.value),
            FormulaExpr::Parameter(name) => self.parameter(name),
            FormulaExpr::Negative(own) => self.expression(own, guarded)?.scaled(-1.),
            FormulaExpr::PositiveLength(own) => {
                let own = self.expression(own, guarded)?;
                guarded.as_mut()?.push(own.clone());
                own
            }
            FormulaExpr::Both(own, FormulaOp::Maximum, floor) if matches!(floor.as_ref(), FormulaExpr::Value(floor) if floor.value == 0.) =>
            {
                let own = self.expression(own, guarded)?;
                guarded.as_mut()?.push(own.clone());
                own
            }
            FormulaExpr::Both(a, op, b) => {
                let (a, b) = (self.expression(a, guarded)?, self.expression(b, guarded)?);
                match op {
                    FormulaOp::Plus => a.plus(&b),
                    FormulaOp::Minus => a.minus(&b),
                    FormulaOp::Times => match (a.number(), b.number()) {
                        (_, Some(by)) => a.scaled(by),
                        (Some(by), None) => b.scaled(by),
                        (None, None) => return None,
                    },
                    FormulaOp::Over => {
                        let by = b.number().filter(|by| *by != 0.)?;
                        Sum {
                            number: a.number / by,
                            slopes: (a.slopes.into_iter())
                                .map(|(name, slope)| (name, slope / by))
                                .collect(),
                        }
                    }
                    FormulaOp::Maximum | FormulaOp::Minimum => return None,
                }
            }
            FormulaExpr::Absolute(_)
            | FormulaExpr::Squared(_)
            | FormulaExpr::Sin(_)
            | FormulaExpr::Cos(_)
            | FormulaExpr::Tan(_)
            | FormulaExpr::Sqrt(_)
            | FormulaExpr::Floor(_) => return None,
        };
        let is_finite = sum.number.is_finite() && sum.slopes.values().all(|s| s.is_finite());
        is_finite.then_some(sum)
    }
}
