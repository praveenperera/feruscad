//! Parameters and the equations between them

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, RangeInclusive, Sub};
use std::sync::Arc;

use feruscad_units::{Angle, Dimension, Mismatch, Quantity, QuantityError};
use thiserror::Error;

use super::Key;
#[path = "choices.rs"]
mod choices;
#[path = "printer.rs"]
pub(crate) mod printer;
#[path = "text_inputs.rs"]
pub(super) mod text_inputs;
use choices::{Binding, Choice};
use printer::{PlannedPrinter, PrinterDerived};
use text_inputs::{ContentError, Drawn, Follows};

/// How two numbers become one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormulaOp {
    /// Add the two operands
    Plus,
    /// Subtract the right operand from the left
    Minus,
    /// Multiply the two operands
    Times,
    /// Divide the left operand by the right
    Over,
    /// Take the larger operand
    Maximum,
    /// Take the smaller operand
    Minimum,
}

/// A size that follows from numbers and parameters, such as `width / 2 - wall`
///
/// Built with `+`, `-`, `*` and `/`. The value of a text or a drawing also names what it follows from
#[derive(Clone, Debug, PartialEq)]
pub struct Formula(FormulaExpr, Follows);

/// The expression tree borrowed through [`Formula::view`]
#[derive(Clone, Debug, PartialEq)]
pub enum FormulaExpr {
    /// A constant with its dimension
    Value(Quantity),
    /// A reference to a named parameter
    Parameter(Key),
    /// The opposite of the operand
    Negative(Box<FormulaExpr>),
    /// The magnitude of the operand
    Absolute(Box<FormulaExpr>),
    /// The operand multiplied by itself
    Squared(Box<FormulaExpr>),
    /// Sin of the operand
    Sin(Box<FormulaExpr>),
    /// Cos of the operand
    Cos(Box<FormulaExpr>),
    /// Tan of the operand
    Tan(Box<FormulaExpr>),
    /// A primitive size. The value must remain a strictly positive length.
    PositiveLength(Box<FormulaExpr>),
    /// Sqrt of the operand
    Sqrt(Box<FormulaExpr>),
    /// The next whole number at or below a plain number
    Floor(Box<FormulaExpr>),
    /// The left operand, operation and right operand in that order
    Both(Box<FormulaExpr>, FormulaOp, Box<FormulaExpr>),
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
    /// Invalid declaration, selection or lookup.
    #[error("choice {0}: {1}")]
    Choice(Key, &'static str),
    /// A text, a font or a drawing that does not work
    #[error("{name}: {why}")]
    Content {
        /// The input, or what follows from it
        name: Key,
        /// What is wrong
        why: Box<ContentError>,
    },
    /// Invalid printer binding or calibration.
    #[error("printer: {0}")]
    Printer(&'static str),
    /// A count or integer equation evaluated outside its domain.
    #[error("{formula} must be an integer in {min}..={max}, got {value}")]
    Integer {
        /// Parameter or expression being checked.
        formula: String,
        /// Inclusive lower bound.
        min: i32,
        /// Inclusive upper bound.
        max: i32,
        /// Evaluated number.
        value: f64,
    },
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
    /// The length of a primitive cannot vanish or reverse.
    #[error("{0} must be a positive length")]
    NonPositive(String),
    /// At least one unit exponent is odd.
    #[error("{0} has no square root with integral unit powers")]
    NoRoot(Dimension),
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
    /// Borrow the expression without evaluating it or copying any operands
    pub fn view(&self) -> &FormulaExpr {
        &self.0
    }

    /// A constant with its dimension
    pub fn value(amount: Quantity) -> Self {
        Self(FormulaExpr::Value(amount), Follows::default())
    }

    /// A reference to a named parameter
    pub fn parameter(name: Key) -> Self {
        Self(FormulaExpr::Parameter(name), Follows::default())
    }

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
        Self::value(amount.into())
    }

    /// The same with another name for a parameter
    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Self {
        Self(self.0.renamed(from, to), self.1.renamed(from, to))
    }

    /// What a parameter has
    pub fn of(parameter: &Key) -> Self {
        Self::parameter(parameter.clone())
    }

    /// The parameters in it, each once
    pub fn parameters(&self) -> BTreeSet<Key> {
        let mut found = self.1.names().cloned().collect();
        self.0.collect(&mut found);
        found
    }

    /// Whether it is one number and nothing drives it
    pub fn is_fixed(&self) -> bool {
        self.parameters().is_empty()
    }

    /// Whether a difference cancels without substituting any parameter values
    pub fn cancels(&self) -> bool {
        self.0.cancels(&|_| None)
    }

    /// The dimension of the result, which no value of a parameter can change
    pub fn dimension(
        &self,
        known: &impl Fn(&Key) -> Option<Dimension>,
    ) -> Result<Dimension, FormulaError> {
        self.0.dimension(known)
    }

    /// The same with another formula for each operand that could leave it without a value, such as
    /// a divisor that reaches zero
    pub fn with_operands(&self, replace: &mut impl FnMut(Self) -> Self) -> Self {
        Self(self.0.with_operands(replace), self.1.clone())
    }

    // the original offset stays in the depth equation. This term only supplies
    // bounds for a center written as (floor + half_height) - half_height
    pub(super) fn translated_origin(&self) -> Self {
        if let FormulaExpr::Both(sum, FormulaOp::Minus, half) = self.view()
            && let FormulaExpr::Both(left, FormulaOp::Plus, right) = sum.as_ref()
        {
            if right == half {
                return Self(left.as_ref().clone(), self.1.clone());
            }
            if left == half {
                return Self(right.as_ref().clone(), self.1.clone());
            }
        }
        self.clone()
    }

    /// Magnitude in the original dimension.
    pub fn abs(self) -> Self {
        Self(FormulaExpr::Absolute(Box::new(self.0)), self.1)
    }

    /// Multiply by itself, keeping just one copy of the operand.
    pub fn squared(self) -> Self {
        Self(FormulaExpr::Squared(Box::new(self.0)), self.1)
    }

    /// Sin of this quantity
    pub fn sin(self) -> Self {
        Self(FormulaExpr::Sin(Box::new(self.0)), self.1)
    }
    /// Cos of this quantity
    pub fn cos(self) -> Self {
        Self(FormulaExpr::Cos(Box::new(self.0)), self.1)
    }
    /// Tan of this quantity
    pub fn tan(self) -> Self {
        Self(FormulaExpr::Tan(Box::new(self.0)), self.1)
    }
    /// Require a positive length at every evaluation, including after edits.
    pub fn positive_length(self) -> Self {
        Self(FormulaExpr::PositiveLength(Box::new(self.0)), self.1)
    }

    /// The expression bound to a CAD feature that already requires positive travel.
    pub(super) fn travel(&self) -> Self {
        match &self.0 {
            FormulaExpr::PositiveLength(inner) => Self(inner.as_ref().clone(), self.1.clone()),
            _ => self.clone(),
        }
    }

    /// Sqrt of this quantity
    pub fn sqrt(self) -> Self {
        Self(FormulaExpr::Sqrt(Box::new(self.0)), self.1)
    }

    /// The next whole number at or below this plain number, such as how many beads fit
    pub fn floor(self) -> Self {
        Self(FormulaExpr::Floor(Box::new(self.0)), self.1)
    }

    /// The next whole number at or above this plain number
    pub fn ceil(self) -> Self {
        -(-self).floor()
    }

    /// The smaller of two like quantities
    pub fn min(self, other: Self) -> Self {
        self.with(FormulaOp::Minimum, other)
    }

    /// The larger of two quantities of the same dimension
    pub fn max(self, other: Self) -> Self {
        self.with(FormulaOp::Maximum, other)
    }

    /// Larger of two like quantities, for example the separating axis of two boxes
    pub fn maximum(self, other: Self) -> Self {
        self.max(other)
    }

    fn with(mut self, sign: FormulaOp, other: Self) -> Self {
        self.1.join(other.1);
        Self(
            FormulaExpr::Both(Box::new(self.0), sign, Box::new(other.0)),
            self.1,
        )
    }
}

impl FormulaExpr {
    // only discard additive identities and compare identical expression trees.
    // regrouping terms could hide rounding, or a divisor that becomes zero
    fn cancels<'a>(&'a self, definition: &impl Fn(&Key) -> Option<&'a Self>) -> bool {
        let reduced = |mut e: &'a Self| {
            loop {
                e = match e {
                    Self::Parameter(k) => match definition(k) {
                        Some(rhs) => rhs,
                        None => return e,
                    },
                    Self::Both(a, FormulaOp::Plus, b) if a.zero_literal() => b,
                    Self::Both(a, FormulaOp::Plus | FormulaOp::Minus, b) if b.zero_literal() => a,
                    _ => return e,
                };
            }
        };
        match reduced(self) {
            Self::Both(a, FormulaOp::Minus, b) => {
                let term = reduced(a);
                term == reduced(b) && term.total()
            }
            other => other.zero_literal(),
        }
    }

    // cancellation must not hide a division that an edit could invalidate
    fn total(&self) -> bool {
        match self {
            Self::Value(q) => q.value.is_finite(),
            Self::Parameter(_) => true,
            Self::Negative(e)
            | Self::Absolute(e)
            | Self::Squared(e)
            | Self::Sin(e)
            | Self::Cos(e)
            | Self::Floor(e) => e.total(),
            Self::PositiveLength(_) | Self::Sqrt(_) | Self::Tan(_) => false,
            Self::Both(a, FormulaOp::Over, b) => {
                a.total()
                    && matches!(b.as_ref(), Self::Value(q) if q.value.is_finite() && q.value != 0.)
            }
            Self::Both(a, _, b) => a.total() && b.total(),
        }
    }

    fn with_operands(&self, replace: &mut impl FnMut(Formula) -> Formula) -> Self {
        let mut replaced = |of: &Self, is_safe: bool| {
            let of = of.with_operands(replace);
            Box::new(if is_safe {
                of
            } else {
                replace(Formula(of, Follows::default())).0
            })
        };
        let literal = |of: &Self| match of {
            Self::Value(q) if q.value.is_finite() => Some(q.value),
            _ => None,
        };
        match self {
            Self::Value(_) | Self::Parameter(_) => self.clone(),
            Self::Negative(of) => Self::Negative(replaced(of, true)),
            Self::Absolute(of) => Self::Absolute(replaced(of, true)),
            Self::Squared(of) => Self::Squared(replaced(of, true)),
            Self::Sin(of) => Self::Sin(replaced(of, true)),
            Self::Cos(of) => Self::Cos(replaced(of, true)),
            Self::Tan(of) => Self::Tan(replaced(
                of,
                literal(of).is_some_and(|v| Angle::degrees(v).tan().is_finite()),
            )),
            Self::PositiveLength(of) => {
                Self::PositiveLength(replaced(of, literal(of).is_some_and(|v| v > 0.)))
            }
            Self::Sqrt(of) => Self::Sqrt(replaced(of, of.is_never_negative())),
            Self::Floor(of) => Self::Floor(replaced(of, true)),
            Self::Both(a, FormulaOp::Over, b) => Self::Both(
                replaced(a, true),
                FormulaOp::Over,
                replaced(b, literal(b).is_some_and(|v| v != 0.)),
            ),
            Self::Both(a, sign, b) => Self::Both(replaced(a, true), *sign, replaced(b, true)),
        }
    }

    fn is_never_negative(&self) -> bool {
        match self {
            Self::Value(q) => q.value >= 0.,
            Self::Absolute(_) | Self::Squared(_) => true,
            Self::Both(a, FormulaOp::Plus, b) => a.is_never_negative() && b.is_never_negative(),
            _ => false,
        }
    }

    fn zero_literal(&self) -> bool {
        matches!(self, Self::Value(q) if q.value == 0.)
    }

    fn collect(&self, found: &mut BTreeSet<Key>) {
        match self {
            Self::Value(_) => {}
            Self::Parameter(name) => {
                found.insert(name.clone());
            }
            Self::Negative(of)
            | Self::Absolute(of)
            | Self::Squared(of)
            | Self::Sin(of)
            | Self::Cos(of)
            | Self::Tan(of)
            | Self::PositiveLength(of)
            | Self::Sqrt(of)
            | Self::Floor(of) => of.collect(found),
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
            Self::Absolute(of) => Self::Absolute(boxed(of)),
            Self::Sin(of) => Self::Sin(boxed(of)),
            Self::Cos(of) => Self::Cos(boxed(of)),
            Self::Tan(of) => Self::Tan(boxed(of)),
            Self::PositiveLength(of) => Self::PositiveLength(boxed(of)),
            Self::Sqrt(of) => Self::Sqrt(boxed(of)),
            Self::Floor(of) => Self::Floor(boxed(of)),
            Self::Squared(of) => Self::Squared(boxed(of)),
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
            Self::PositiveLength(of) => {
                let result = of.worked(known)?;
                if result
                    .value
                    .expect(Dimension::LENGTH)
                    .map_err(|e| refused(e.into()))?
                    <= 0.
                {
                    return Err(FormulaError::NonPositive(of.to_string()));
                }
                Ok(result)
            }
            Self::Sqrt(of) => {
                let Worked { value, largest } = of.worked(known)?;
                let dimension = value
                    .dimension
                    .root()
                    .ok_or(FormulaError::NoRoot(value.dimension))?;
                if value.value < 0. {
                    return Err(refused(QuantityError::NotFinite));
                }
                let root = value.value.sqrt();
                let scale = if root == 0. {
                    largest.sqrt()
                } else {
                    largest / root
                };
                Ok(Worked::new(Quantity::new(root, dimension), scale))
            }
            Self::Floor(of) => {
                let number = of
                    .worked(known)?
                    .value
                    .expect(Dimension::NONE)
                    .map_err(|e| refused(e.into()))?;
                Ok(Worked::new(Quantity::number(number.floor()), 0.))
            }
            Self::Sin(of) | Self::Cos(of) | Self::Tan(of) => {
                let Worked { value, largest } = of.worked(known)?;
                let angle = Angle::degrees(
                    value
                        .expect(Dimension::ANGLE)
                        .map_err(|e| refused(e.into()))?,
                );
                let (result, slope) = match self {
                    Self::Sin(_) => (angle.sin(), 1.),
                    Self::Cos(_) => (angle.cos(), 1.),
                    _ => {
                        let t = angle.tan();
                        (t, 1. + t * t)
                    }
                };
                if !result.is_finite() {
                    return Err(refused(QuantityError::NotFinite));
                }
                Ok(Worked::new(
                    Quantity::number(result),
                    largest.to_radians() * slope,
                ))
            }
            Self::Squared(of) => {
                let value = of.worked(known)?;
                let square = value.value.times(value.value).map_err(refused)?;
                Ok(Worked::new(square, value.largest * value.largest))
            }
            Self::Absolute(of) => {
                let Worked { value, largest } = of.worked(known)?;
                Ok(Worked::new(
                    Quantity::new(value.value.abs(), value.dimension),
                    largest,
                ))
            }
            Self::Negative(of) => {
                let Worked { value: of, largest } = of.worked(known)?;
                Ok(Worked::new(Quantity::new(-of.value, of.dimension), largest))
            }
            Self::Both(a, sign, b) => {
                let (a, b) = (a.worked(known)?, b.worked(known)?);
                let (own, largest) = match sign {
                    FormulaOp::Minimum | FormulaOp::Maximum => {
                        let other = b
                            .value
                            .expect(a.value.dimension)
                            .map_err(|e| refused(e.into()))?;
                        let value = Quantity::new(
                            if *sign == FormulaOp::Minimum {
                                a.value.value.min(other)
                            } else {
                                a.value.value.max(other)
                            },
                            a.value.dimension,
                        );
                        (Ok(value), a.largest.max(b.largest))
                    }
                    FormulaOp::Plus => (a.value.plus(b.value), a.largest.max(b.largest)),
                    FormulaOp::Minus => (a.value.minus(b.value), a.largest.max(b.largest)),
                    FormulaOp::Times => (a.value.times(b.value), a.largest * b.largest),
                    // a divisor out of nothing but rounding makes a value that no slack should help
                    FormulaOp::Over => (a.value.over(b.value), a.largest / b.value.value.abs()),
                };
                Ok(Worked::new(own.map_err(refused)?, largest))
            }
        }
    }

    fn dimension(
        &self,
        known: &impl Fn(&Key) -> Option<Dimension>,
    ) -> Result<Dimension, FormulaError> {
        let refused = |why: QuantityError| FormulaError::Math {
            formula: self.to_string(),
            why,
        };
        let alike = |own: Dimension, needs: Dimension| {
            let unit = Quantity::new(1., own);
            let checked = unit.expect(needs);
            checked.map(|_| needs).map_err(|why| refused(why.into()))
        };
        match self {
            Self::Value(own) if own.value.is_finite() => Ok(own.dimension),
            Self::Value(_) => Err(refused(QuantityError::NotFinite)),
            Self::Parameter(name) => {
                known(name).ok_or_else(|| FormulaError::Unknown { name: name.clone() })
            }
            Self::Negative(of) | Self::Absolute(of) => of.dimension(known),
            Self::PositiveLength(of) => alike(of.dimension(known)?, Dimension::LENGTH),
            Self::Sin(of) | Self::Cos(of) | Self::Tan(of) => {
                alike(of.dimension(known)?, Dimension::ANGLE)?;
                Ok(Dimension::NONE)
            }
            Self::Squared(of) => {
                let own = of.dimension(known)?;
                own.times(own).map_err(|why| refused(why.into()))
            }
            Self::Sqrt(of) => {
                let own = of.dimension(known)?;
                own.root().ok_or(FormulaError::NoRoot(own))
            }
            Self::Floor(of) => alike(of.dimension(known)?, Dimension::NONE),
            Self::Both(a, sign, b) => {
                let (a, b) = (a.dimension(known)?, b.dimension(known)?);
                match sign {
                    FormulaOp::Plus
                    | FormulaOp::Minus
                    | FormulaOp::Minimum
                    | FormulaOp::Maximum => alike(b, a),
                    FormulaOp::Times => a.times(b).map_err(|why| refused(why.into())),
                    FormulaOp::Over => a.over(b).map_err(|why| refused(why.into())),
                }
            }
        }
    }

    /// How strongly it holds together, for brackets
    fn rank(&self) -> u8 {
        match self {
            Self::Both(_, FormulaOp::Plus | FormulaOp::Minus, _) => 0,
            Self::Both(_, FormulaOp::Times | FormulaOp::Over, _) => 1,
            Self::Negative(_) => 2,
            Self::Value(own) if own.value < 0.0 => 2,
            Self::Value(_)
            | Self::Parameter(_)
            | Self::Absolute(_)
            | Self::Squared(_)
            | Self::Sin(_)
            | Self::Cos(_)
            | Self::Tan(_)
            | Self::PositiveLength(_)
            | Self::Sqrt(_)
            | Self::Floor(_)
            | Self::Both(_, FormulaOp::Maximum | FormulaOp::Minimum, _) => 3,
        }
    }
}

impl fmt::Display for FormulaExpr {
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
            Self::Sin(of) => write!(f, "sin({of})"),
            Self::Cos(of) => write!(f, "cos({of})"),
            Self::Tan(of) => write!(f, "tan({of})"),
            Self::PositiveLength(of) => write!(f, "positive_length({of})"),
            Self::Sqrt(of) => write!(f, "sqrt({of})"),
            Self::Floor(of) => write!(f, "floor({of})"),
            Self::Squared(of) => write!(f, "squared({of})"),
            Self::Absolute(of) => write!(f, "abs({of})"),
            Self::Negative(of) => {
                f.write_str("-")?;
                within(f, of, 3)
            }
            Self::Both(a, sign, b) => {
                let (text, rank) = match sign {
                    FormulaOp::Minimum => return write!(f, "min({a}, {b})"),
                    FormulaOp::Maximum => return write!(f, "max({a}, {b})"),
                    FormulaOp::Plus => ("+", 0),
                    FormulaOp::Minus => ("-", 0),
                    FormulaOp::Times => ("*", 1),
                    FormulaOp::Over => ("/", 1),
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
        self.with(FormulaOp::Plus, other)
    }
}

impl Sub for Formula {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self.with(FormulaOp::Minus, other)
    }
}

impl Mul for Formula {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        self.with(FormulaOp::Times, other)
    }
}

impl Div for Formula {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        self.with(FormulaOp::Over, other)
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
        Self(FormulaExpr::Negative(Box::new(self.0)), self.1)
    }
}

/// Another value for an input of a model
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A number or an equation for a parameter
    Parameter(Key, Formula),
    /// The label that a choice selects
    Choice(Key, String),
    /// The characters of a text input
    Text(Key, String),
    /// The file of a font or a drawing input
    File(Key, Arc<[u8]>),
}

impl Edit {
    /// The input that it changes
    pub fn name(&self) -> &Key {
        let (Self::Parameter(name, _)
        | Self::Choice(name, _)
        | Self::Text(name, _)
        | Self::File(name, _)) = self;
        name
    }
}

impl fmt::Display for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parameter(name, formula) => write!(f, "{name} = {formula}"),
            Self::Choice(name, selected) => write!(f, "{name} = {selected}"),
            Self::Text(name, text) => write!(f, "{name} = {text:?}"),
            Self::File(name, bytes) => write!(f, "{name} = a file of {} bytes", bytes.len()),
        }
    }
}

/// Parameters that all have a value
///
/// Each is a number or a formula of others, in any order. Whoever holds this knows that no formula
/// is missing a parameter, goes in a circle or mixes units
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parameters {
    pub(super) clearance_modes: BTreeMap<Key, super::fits::ClearanceMode>,
    choices: BTreeMap<Key, Choice>,
    bindings: BTreeMap<Key, Binding>,
    printer: Option<PlannedPrinter>,
    rules: BTreeMap<Key, PrinterDerived>,
    formulas: Vec<(Key, Formula)>,
    values: BTreeMap<Key, Worked>,
    integers: BTreeMap<Key, RangeInclusive<i32>>,
    drawn: Drawn,
}

impl Parameters {
    /// Works out every parameter
    pub fn new(formulas: Vec<(Key, Formula)>) -> Result<Self, FormulaError> {
        Self::solved(formulas, &Drawn::default())
    }

    fn solved(formulas: Vec<(Key, Formula)>, drawn: &Drawn) -> Result<Self, FormulaError> {
        let mut known: BTreeMap<&Key, &Formula> = BTreeMap::new();
        for (name, formula) in &formulas {
            if known.insert(name, formula).is_some() {
                return Err(FormulaError::Twice { name: name.clone() });
            }
        }
        let mut values = drawn.placeholders();
        for (name, _) in &formulas {
            solve(name, &known, &mut values, &mut Vec::new())?;
        }
        values.retain(|name, _| !drawn.has_input(name));
        Ok(Self {
            clearance_modes: BTreeMap::new(),
            choices: BTreeMap::new(),
            bindings: BTreeMap::new(),
            printer: None,
            rules: BTreeMap::new(),
            formulas,
            values,
            integers: BTreeMap::new(),
            drawn: Drawn::default(),
        })
    }

    /// Solve ordinary and derived definitions together, including forward references.
    pub fn for_printer(
        mut formulas: Vec<(Key, Formula)>,
        printer: PlannedPrinter,
        rules: Vec<(Key, PrinterDerived)>,
    ) -> Result<Self, FormulaError> {
        printer.check()?;
        formulas.extend(rules.iter().map(|(k, r)| (k.clone(), r.equation(printer))));
        let mut solved = Self::new(formulas)?;
        solved.printer = Some(printer);
        solved.rules = rules.into_iter().collect();
        Ok(solved)
    }

    /// The active profile.
    pub fn printer(&self) -> Option<PlannedPrinter> {
        self.printer
    }
    /// Definition before lowering to arithmetic.
    pub fn printer_rule(&self, key: &Key) -> Option<&PrinterDerived> {
        self.rules.get(key)
    }
    pub(super) fn recalibrated(&self, printer: PlannedPrinter) -> Result<Self, FormulaError> {
        printer.check()?;
        let formulas = self
            .formulas
            .iter()
            .map(|(k, f)| {
                (
                    k.clone(),
                    self.rules
                        .get(k)
                        .map_or_else(|| f.clone(), |r| r.equation(printer)),
                )
            })
            .collect();
        let mut next = self.clone();
        next.printer = Some(printer);
        next.resolved(formulas)
    }
    fn resolved(&self, formulas: Vec<(Key, Formula)>) -> Result<Self, FormulaError> {
        let mut formulas = formulas;
        for (key, formula) in &mut formulas {
            if self.choices.contains_key(key) {
                return Err(FormulaError::Twice { name: key.clone() });
            }
            if let Some(binding) = self.bindings.get(key) {
                *formula = binding.lower(self)?;
            }
        }
        let drawn = self.drawn.resolved(&mut formulas)?;
        let mut next = Self::solved(formulas, &drawn)?;
        next.drawn = drawn;
        next.clearance_modes = self.clearance_modes.clone();
        next.choices = self.choices.clone();
        next.bindings = self.bindings.clone();
        next.printer = self.printer;
        next.validate_bindings()?;
        next.rules = self.rules.clone();
        self.integers
            .iter()
            .try_fold(next, |p, (key, bounds)| p.with_integer(key, bounds.clone()))
    }

    /// Constrain a dimensionless driver or equation, including after upstream edits.
    pub fn with_integer(
        mut self,
        name: &Key,
        bounds: RangeInclusive<i32>,
    ) -> Result<Self, FormulaError> {
        self.integer(&Formula::of(name), bounds.clone())?;
        self.integers.insert(name.clone(), bounds);
        Ok(self)
    }

    /// Inclusive limits for an integer parameter.
    pub fn integer_bounds(&self, name: &Key) -> Option<&RangeInclusive<i32>> {
        self.integers.get(name)
    }

    /// Check the evaluated value before converting it to an integer.
    pub fn integer(
        &self,
        formula: &Formula,
        bounds: RangeInclusive<i32>,
    ) -> Result<i32, FormulaError> {
        let value = self.as_kind(formula, Dimension::NONE)?;
        let (min, max) = bounds.into_inner();
        if value.fract() != 0. || value < f64::from(min) || value > f64::from(max) {
            return Err(FormulaError::Integer {
                formula: formula.to_string(),
                min,
                max,
                value,
            });
        }
        Ok(value as i32)
    }

    /// The same after all edits, which are solved once. A parameter has to stay a length, an angle
    /// or whatever it is, as its places need that
    pub(super) fn edited(&self, edits: &[Edit]) -> Result<Self, FormulaError> {
        let mut next = self.clone();
        let mut formulas: BTreeMap<&Key, &Formula> = BTreeMap::new();
        for edit in edits {
            match edit {
                Edit::Choice(name, selected) => next.select(name, selected)?,
                Edit::Text(name, text) => next.drawn.write(name, text)?,
                Edit::File(name, bytes) => next.drawn.load(name, bytes)?,
                Edit::Parameter(name, formula) => {
                    self.is_editable(name)?;
                    formulas.insert(name, formula);
                }
            }
        }
        let rows = self.formulas.iter().map(|(name, own)| {
            let formula = formulas.get(name).copied().unwrap_or(own);
            (name.clone(), formula.clone())
        });
        let next = next.resolved(rows.collect())?;
        for (name, formula) in formulas {
            next.as_kind(formula, self.value(name)?.dimension)?;
        }
        Ok(next)
    }

    fn is_editable(&self, name: &Key) -> Result<(), FormulaError> {
        if self.bindings.contains_key(name) || self.choices.contains_key(name) {
            return Err(FormulaError::Choice(
                name.clone(),
                "edit the selection instead",
            ));
        }
        if self.rules.contains_key(name) {
            return Err(FormulaError::Printer(
                "edit the nominal dimension or profile of a derived parameter",
            ));
        }
        self.drawn.check_editable(name)?;
        self.value(name).map(drop)
    }

    /// Names and formulas in the order in which they were given
    pub fn formulas(&self) -> &[(Key, Formula)] {
        &self.formulas
    }

    /// Numeric value, the zero-based variant index for a choice, or the length of a text or a file.
    /// Only active arithmetic arms enter the numeric solver.
    pub fn value(&self, name: &Key) -> Result<Quantity, FormulaError> {
        if let Some(value) = self.values.get(name) {
            return Ok(value.value);
        }
        self.choices
            .get(name)
            .map(|c| Quantity::number(c.index() as f64))
            .or_else(|| self.drawn.length(name))
            .ok_or_else(|| FormulaError::Unknown { name: name.clone() })
    }

    /// Proves a coordinate is zero under the current equations, for all input values
    ///
    /// A parameter with a constant definition is an independent driver, even at zero
    pub fn is_zero(&self, formula: &Formula) -> bool {
        self.value_of(formula).is_ok_and(|q| q.value == 0.)
            && (formula.is_fixed()
                || formula.0.cancels(&|name| {
                    let (_, rhs) = self.formulas.iter().find(|(k, _)| k == name)?;
                    (!rhs.is_fixed() && rhs.1.is_empty()).then_some(rhs.view())
                }))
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

    /// Checks the units of a formula without its value
    pub(super) fn expect_dimension(
        &self,
        formula: &Formula,
        needs: Dimension,
    ) -> Result<(), FormulaError> {
        let known = |name: &Key| Some(self.values.get(name)?.value.dimension);
        let own = Quantity::new(1., formula.dimension(&known)?);
        own.expect(needs)
            .map(drop)
            .map_err(|why| FormulaError::Kind {
                formula: formula.to_string(),
                why,
            })
    }

    /// The same with another name for a parameter, which all formulas follow
    pub(super) fn renamed(&self, from: &Key, to: &Key) -> Result<Self, FormulaError> {
        let is_unsized = |name| self.choices.contains_key(name) || self.drawn.has_input(name);
        if is_unsized(to) || (is_unsized(from) && self.values.contains_key(to)) {
            return Err(FormulaError::Twice { name: to.clone() });
        }
        self.value(from)?;
        let formulas = self.formulas.iter().map(|(name, formula)| {
            let name = if name == from { to } else { name };
            (name.clone(), formula.renamed(from, to))
        });
        let drawn = self.drawn.renamed(from, to);
        let mut next = Self::solved(formulas.collect(), &drawn)?;
        next.drawn = drawn;
        next.printer = self.printer;
        next.clearance_modes = self.clearance_modes.clone();
        next.choices = self.choices.clone();
        if let Some(choice) = next.choices.remove(from) {
            next.choices.insert(to.clone(), choice);
        }
        for (name, binding) in &self.bindings {
            let name = if name == from { to } else { name };
            next.bindings
                .insert(name.clone(), binding.renamed(from, to));
        }
        for (key, rule) in &self.rules {
            let key = if key == from { to } else { key };
            let mut rule = rule.clone();
            if let PrinterDerived::Hole { nominal } = &mut rule {
                *nominal = nominal.renamed(from, to);
            }
            next.rules.insert(key.clone(), rule);
        }
        self.integers.iter().try_fold(next, |p, (key, bounds)| {
            p.with_integer(if key == from { to } else { key }, bounds.clone())
        })
    }

    /// The parameter and all others that change with it
    pub fn driven_by(&self, name: &Key) -> BTreeSet<Key> {
        let mut found = BTreeSet::from([name.clone()]);
        loop {
            let before = found.len();
            for (own, formula) in &self.formulas {
                if !formula.parameters().is_disjoint(&found)
                    || self
                        .bindings
                        .get(own)
                        .is_some_and(|b| found.contains(&b.choice))
                {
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
