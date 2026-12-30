//! Names of sizes and parameters, and the formulas that tie them together

use super::graph::SizeId;
use eyre::Result;
pub use feruscad_files::parametric::Key;
use std::fmt;

/// Something with a value that a formula can use or set
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Name {
    /// A parameter of the whole part, which the file holds as a global variable
    Parameter(Key),
    /// A size of a step
    Size(SizeId),
    /// The distance of the mate with this name
    Gap(String),
    /// The angle of the mate with this name
    Turn(String),
}

impl From<SizeId> for Name {
    fn from(of: SizeId) -> Self {
        Self::Size(of)
    }
}

impl From<Key> for Name {
    fn from(of: Key) -> Self {
        Self::Parameter(of)
    }
}

/// The name in an equation, without its quotes
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parameter(key) => key.fmt(f),
            Self::Size(id) => id.fmt(f),
            Self::Gap(mate) | Self::Turn(mate) => write!(f, "D1@{mate}"),
        }
    }
}

/// An operator of an equation
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    /// Addition
    Plus,
    /// Subtraction
    Minus,
    /// Multiplication
    Times,
    /// Division
    Over,
}

impl Operator {
    pub(crate) fn sign(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Times => "*",
            Self::Over => "/",
        }
    }
}

/// An operand of an equation
#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    /// The value of something else
    Of(Name),
    /// A length in millimetres
    Length(f64),
    /// An angle in degrees
    Angle(f64),
    /// A number without a unit, such as a factor
    Number(f64),
}

impl Term {
    /// The value of a parameter
    pub fn parameter(of: &Key) -> Self {
        Self::Of(Name::Parameter(of.clone()))
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Of(name) => write!(f, "\"{name}\""),
            Self::Length(length) => write!(f, "{length}mm"),
            Self::Angle(angle) => write!(f, "{angle}deg"),
            Self::Number(number) => write!(f, "{number}"),
        }
    }
}

/// The right side of an equation, with the usual precedence and no brackets
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    first: Term,
    rest: Vec<(Operator, Term)>,
}

impl From<Term> for Formula {
    fn from(first: Term) -> Self {
        Self {
            first,
            rest: Vec::new(),
        }
    }
}

impl Formula {
    /// A number of millimetres
    pub fn mm(number: f64) -> Self {
        Term::Length(number).into()
    }

    /// Adds an operator and its right operand
    #[must_use]
    pub fn then(mut self, operator: Operator, term: Term) -> Self {
        self.rest.push((operator, term));
        self
    }

    /// The number, if no other value has a part in it
    pub fn number(&self) -> Option<f64> {
        match (&self.first, self.rest.is_empty()) {
            (Term::Length(number) | Term::Angle(number) | Term::Number(number), true) => {
                Some(*number)
            }
            _ => None,
        }
    }

    pub(crate) fn first(&self) -> &Term {
        &self.first
    }

    pub(crate) fn rest(&self) -> &[(Operator, Term)] {
        &self.rest
    }

    /// The right side as an editor shows it, with names in quotes
    pub(crate) fn text(&self) -> String {
        let rest = self.rest.iter();
        let rest = rest.map(|(operator, term)| format!(" {} {term}", operator.sign()));
        format!("{}{}", self.first, rest.collect::<String>())
    }

    /// The value in millimetres or degrees, with the values of other names from `known`
    pub(crate) fn value(&self, mut known: impl FnMut(&Name) -> Result<f64>) -> Result<f64> {
        let mut read = |term: &Term| match term {
            Term::Of(name) => known(name),
            Term::Length(number) | Term::Angle(number) | Term::Number(number) => Ok(*number),
        };
        // finished products, and the one that still grows
        let (mut sum, mut product) = (0.0, read(&self.first)?);
        for (operator, term) in &self.rest {
            let right = read(term)?;
            match operator {
                Operator::Times => product *= right,
                Operator::Over => product /= right,
                Operator::Plus | Operator::Minus => {
                    sum += product;
                    product = if *operator == Operator::Plus {
                        right
                    } else {
                        -right
                    };
                }
            }
        }
        Ok(sum + product)
    }
}
