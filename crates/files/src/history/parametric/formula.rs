//! Parameters and the equations between them

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Sub};

use feruscad_units::{Dimension, Mismatch, Quantity, QuantityError};
use thiserror::Error;

use super::Key;

/// How two numbers become one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Plus,
    Minus,
    Times,
    Over,
}

/// A size that follows from numbers and parameters, such as `width / 2 - wall`
///
/// Built with `+`, `-`, `*` and `/`
#[derive(Clone, Debug, PartialEq)]
pub struct Formula(Term);

#[derive(Clone, Debug, PartialEq)]
enum Term {
    Value(Quantity),
    Parameter(Key),
    Negative(Box<Term>),
    Both(Box<Term>, Sign, Box<Term>),
}

/// The value of a formula and how exact it can be
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Worked {
    pub(super) value: Quantity,
    /// The largest amount that went into it, in the stored unit of the value. Terms that cancel out
    /// leave a rest of rounding that belongs to their size, and not to that of the value
    pub(super) largest: f64,
}

impl Worked {
    fn new(value: Quantity, largest: f64) -> Self {
        let own = value.value.abs();
        // a product of the largest terms can be too large for a number where the value is not
        let largest = if largest.is_finite() {
            largest.max(own)
        } else {
            own
        };
        Self { value, largest }
    }
}

/// Why a formula has no value
#[derive(Clone, Debug, PartialEq, Error)]
pub enum FormulaError {
    /// It needs a parameter that is not there
    #[error("there is no parameter {name}")]
    Unknown {
        /// The one that is missing
        name: Key,
    },
    /// Two parameters have one name
    #[error("there are two parameters {name}")]
    Twice {
        /// Their name
        name: Key,
    },
    /// Parameters that need each other
    #[error("these parameters need each other: {}", listed(.names))]
    Circle {
        /// Each needs the next one, and the last one needs the first
        names: Vec<Key>,
    },
    /// Such as a length plus an angle, or a division by zero
    #[error("{formula}: {why}")]
    Math {
        /// The part that makes no sense
        formula: String,
        /// What is wrong with it
        why: QuantityError,
    },
    /// A formula of another kind than its place needs
    #[error("{formula}: {why}")]
    Kind {
        /// The formula
        formula: String,
        /// What the place needs, and what the formula gives
        why: Mismatch,
    },
}

pub(super) fn listed(names: &[Key]) -> String {
    let names: Vec<&str> = names.iter().map(Key::as_str).collect();
    names.join(", ")
}

impl Formula {
    /// A length that no parameter changes
    pub fn mm(amount: f64) -> Self {
        Self::fixed(Quantity::new(amount, Dimension::LENGTH))
    }

    /// An angle that no parameter changes
    pub fn degrees(amount: f64) -> Self {
        Self::fixed(Quantity::new(amount, Dimension::ANGLE))
    }

    /// A count or a ratio
    pub fn number(amount: f64) -> Self {
        Self::fixed(Quantity::number(amount))
    }

    /// Any quantity that no parameter changes, such as a [`Length`](feruscad_units::Length)
    pub fn fixed(amount: impl Into<Quantity>) -> Self {
        Self(Term::Value(amount.into()))
    }

    /// The same with another name for a parameter
    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Self {
        Self(self.0.renamed(from, to))
    }

    /// What a parameter has
    pub fn of(parameter: &Key) -> Self {
        Self(Term::Parameter(parameter.clone()))
    }

    /// The parameters in it, each once
    pub fn parameters(&self) -> BTreeSet<Key> {
        let mut found = BTreeSet::new();
        self.0.collect(&mut found);
        found
    }

    /// Whether it is one number and nothing drives it
    pub fn is_fixed(&self) -> bool {
        self.parameters().is_empty()
    }

    fn with(self, sign: Sign, other: Self) -> Self {
        Self(Term::Both(Box::new(self.0), sign, Box::new(other.0)))
    }
}

impl Term {
    fn collect(&self, found: &mut BTreeSet<Key>) {
        match self {
            Self::Value(_) => {}
            Self::Parameter(name) => {
                found.insert(name.clone());
            }
            Self::Negative(of) => of.collect(found),
            Self::Both(a, _, b) => {
                a.collect(found);
                b.collect(found);
            }
        }
    }

    fn renamed(&self, from: &Key, to: &Key) -> Self {
        let boxed = |own: &Self| Box::new(own.renamed(from, to));
        match self {
            Self::Parameter(name) if name == from => Self::Parameter(to.clone()),
            Self::Value(_) | Self::Parameter(_) => self.clone(),
            Self::Negative(of) => Self::Negative(boxed(of)),
            Self::Both(a, sign, b) => Self::Both(boxed(a), *sign, boxed(b)),
        }
    }

    fn worked(&self, known: &BTreeMap<Key, Worked>) -> Result<Worked, FormulaError> {
        let refused = |why: QuantityError| FormulaError::Math {
            formula: self.to_string(),
            why,
        };
        match self {
            Self::Value(own) if own.value.is_finite() => Ok(Worked::new(*own, 0.0)),
            Self::Value(_) => Err(refused(QuantityError::NotFinite)),
            Self::Parameter(name) => {
                let found = known.get(name).copied();
                found.ok_or_else(|| FormulaError::Unknown { name: name.clone() })
            }
            Self::Negative(of) => {
                let Worked { value: of, largest } = of.worked(known)?;
                Ok(Worked::new(Quantity::new(-of.value, of.dimension), largest))
            }
            Self::Both(a, sign, b) => {
                let (a, b) = (a.worked(known)?, b.worked(known)?);
                let (own, largest) = match sign {
                    Sign::Plus => (a.value.plus(b.value), a.largest.max(b.largest)),
                    Sign::Minus => (a.value.minus(b.value), a.largest.max(b.largest)),
                    Sign::Times => (a.value.times(b.value), a.largest * b.largest),
                    // a divisor out of nothing but rounding makes a value that no slack should help
                    Sign::Over => (a.value.over(b.value), a.largest / b.value.value.abs()),
                };
                Ok(Worked::new(own.map_err(refused)?, largest))
            }
        }
    }

    /// How strongly it holds together, for brackets
    fn rank(&self) -> u8 {
        match self {
            Self::Both(_, Sign::Plus | Sign::Minus, _) => 0,
            Self::Both(_, Sign::Times | Sign::Over, _) => 1,
            Self::Negative(_) => 2,
            Self::Value(own) if own.value < 0.0 => 2,
            Self::Value(_) | Self::Parameter(_) => 3,
        }
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let within = |f: &mut fmt::Formatter<'_>, own: &Self, least: u8| {
            if own.rank() < least {
                write!(f, "({own})")
            } else {
                write!(f, "{own}")
            }
        };
        match self {
            Self::Value(own) => own.fmt(f),
            Self::Parameter(name) => name.fmt(f),
            Self::Negative(of) => {
                f.write_str("-")?;
                within(f, of, 3)
            }
            Self::Both(a, sign, b) => {
                let (text, rank) = match sign {
                    Sign::Plus => ("+", 0),
                    Sign::Minus => ("-", 0),
                    Sign::Times => ("*", 1),
                    Sign::Over => ("/", 1),
                };
                within(f, a, rank)?;
                write!(f, " {text} ")?;
                within(f, b, rank + 1)
            }
        }
    }
}

impl fmt::Display for Formula {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl From<&Key> for Formula {
    fn from(parameter: &Key) -> Self {
        Self::of(parameter)
    }
}

impl Add for Formula {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        self.with(Sign::Plus, other)
    }
}

impl Sub for Formula {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self.with(Sign::Minus, other)
    }
}

impl Mul for Formula {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        self.with(Sign::Times, other)
    }
}

impl Div for Formula {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        self.with(Sign::Over, other)
    }
}

impl Mul<f64> for Formula {
    type Output = Self;

    fn mul(self, times: f64) -> Self {
        self * Self::number(times)
    }
}

impl Div<f64> for Formula {
    type Output = Self;

    fn div(self, by: f64) -> Self {
        self / Self::number(by)
    }
}

impl Neg for Formula {
    type Output = Self;

    fn neg(self) -> Self {
        Self(Term::Negative(Box::new(self.0)))
    }
}

/// Parameters that all have a value
///
/// Each is a number or a formula of others, in any order. Whoever holds this knows that no formula
/// is missing a parameter, goes in a circle or mixes units
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parameters {
    formulas: Vec<(Key, Formula)>,
    values: BTreeMap<Key, Worked>,
}

impl Parameters {
    /// Works out every parameter
    pub fn new(formulas: Vec<(Key, Formula)>) -> Result<Self, FormulaError> {
        let mut known: BTreeMap<&Key, &Formula> = BTreeMap::new();
        for (name, formula) in &formulas {
            if known.insert(name, formula).is_some() {
                return Err(FormulaError::Twice { name: name.clone() });
            }
        }
        let mut values = BTreeMap::new();
        for (name, _) in &formulas {
            solve(name, &known, &mut values, &mut Vec::new())?;
        }
        Ok(Self { formulas, values })
    }

    /// The same with another formula for a parameter that is there. It has to stay a length, an
    /// angle or whatever it is, as its places need that
    pub(super) fn with(&self, name: &Key, formula: Formula) -> Result<Self, FormulaError> {
        let was = self.value(name)?.dimension;
        let mut formulas = self.formulas.clone();
        for own in &mut formulas {
            if own.0 == *name {
                own.1 = formula.clone();
            }
        }
        let next = Self::new(formulas)?;
        next.as_kind(&formula, was)?;
        Ok(next)
    }

    /// Names and formulas in the order in which they were given
    pub fn formulas(&self) -> &[(Key, Formula)] {
        &self.formulas
    }

    /// The value of a parameter
    pub fn value(&self, name: &Key) -> Result<Quantity, FormulaError> {
        let found = self.values.get(name).map(|own| own.value);
        found.ok_or_else(|| FormulaError::Unknown { name: name.clone() })
    }

    /// The value of a formula of these parameters
    pub fn value_of(&self, formula: &Formula) -> Result<Quantity, FormulaError> {
        self.worked(formula).map(|own| own.value)
    }

    /// The same with how exact it can be
    pub(super) fn worked(&self, formula: &Formula) -> Result<Worked, FormulaError> {
        formula.0.worked(&self.values)
    }

    /// The number of a formula that has to give this kind
    pub(super) fn as_kind(&self, formula: &Formula, needs: Dimension) -> Result<f64, FormulaError> {
        let own = self.value_of(formula)?;
        own.expect(needs).map_err(|why| FormulaError::Kind {
            formula: formula.to_string(),
            why,
        })
    }

    /// The same with another name for a parameter, which all formulas follow
    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Result<Self, FormulaError> {
        self.value(from)?;
        let formulas = self.formulas.iter().map(|(name, formula)| {
            let name = if name == from { to } else { name };
            (name.clone(), formula.renamed(from, to))
        });
        Self::new(formulas.collect())
    }

    /// The parameter and all others that change with it
    pub fn driven_by(&self, name: &Key) -> BTreeSet<Key> {
        let mut found = BTreeSet::from([name.clone()]);
        loop {
            let before = found.len();
            for (own, formula) in &self.formulas {
                if !formula.parameters().is_disjoint(&found) {
                    found.insert(own.clone());
                }
            }
            if found.len() == before {
                return found;
            }
        }
    }
}

/// Finds the value of a parameter after those that it needs. `above` are the ones that wait for it
fn solve(
    name: &Key,
    known: &BTreeMap<&Key, &Formula>,
    values: &mut BTreeMap<Key, Worked>,
    above: &mut Vec<Key>,
) -> Result<(), FormulaError> {
    if values.contains_key(name) {
        return Ok(());
    }
    if let Some(first) = above.iter().position(|own| own == name) {
        let names = above.split_off(first);
        return Err(FormulaError::Circle { names });
    }
    let Some(formula) = known.get(name) else {
        return Err(FormulaError::Unknown { name: name.clone() });
    };
    above.push(name.clone());
    for needed in formula.parameters() {
        solve(&needed, known, values, above)?;
    }
    above.pop();
    let value = formula.0.worked(values)?;
    values.insert(name.clone(), value);
    Ok(())
}
