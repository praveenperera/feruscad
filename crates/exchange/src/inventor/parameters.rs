//! Named sizes and the equations between them
//!
//! An equation may only name parameters that come before its own, so that no list of parameters can hold a cycle

use eyre::{Result, bail, ensure, eyre};

/// Place of a parameter in its list
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ParameterId(pub usize);

/// What the value of an equation counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dimension {
    /// Millimetres
    Length,
    /// Radians
    Angle,
    /// Nothing
    Plain,
}

/// A value with what it counts
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantity {
    /// Millimetres, radians or a plain number
    pub value: f64,
    /// Which of them
    pub dimension: Dimension,
}

/// What joins two sides of an equation
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operator {
    /// Both together
    Plus,
    /// The first without the second
    Minus,
    /// The first as often as the second says
    Times,
    /// The first in as many parts as the second says
    Over,
}

/// The right side of an equation
#[derive(Clone, Debug, PartialEq)]
pub enum Expression {
    /// A number of millimetres
    Length(f64),
    /// A number of degrees
    Degrees(f64),
    /// A plain number
    Number(f64),
    /// The value of an earlier parameter
    Parameter(ParameterId),
    /// Two sides
    Pair(Operator, Box<[Self; 2]>),
    /// The other sign
    Negative(Box<Self>),
    /// Something in brackets
    Group(Box<Self>),
}

impl Expression {
    /// Two sides joined by an operator
    pub fn pair(operator: Operator, left: Self, right: Self) -> Self {
        let rank = match operator {
            Operator::Plus | Operator::Minus => 0,
            Operator::Times | Operator::Over => 1,
        };
        Self::Pair(
            operator,
            Box::new([left.group_below(rank), right.group_below(rank + 1)]),
        )
    }

    /// Preserve the operand as a unit in Inventor's explicit bracket records
    pub fn negative(self) -> Self {
        Self::Negative(Box::new(self.group_below(3)))
    }

    fn group_below(self, least: u8) -> Self {
        let rank = match self {
            Self::Pair(Operator::Plus | Operator::Minus, _) => 0,
            Self::Pair(_, _) => 1,
            Self::Negative(_) => 2,
            _ => 3,
        };
        if rank < least {
            Self::Group(Box::new(self))
        } else {
            self
        }
    }

    /// Works the value out, given all earlier values
    pub fn value(&self, earlier: &[Quantity]) -> Result<Quantity> {
        use Dimension::{Angle, Length, Plain};
        let quantity = |value, dimension| Quantity { value, dimension };
        let found = match self {
            Self::Length(mm) => quantity(*mm, Length),
            Self::Degrees(degrees) => quantity(degrees.to_radians(), Angle),
            Self::Number(number) => quantity(*number, Plain),
            Self::Parameter(ParameterId(at)) => *earlier.get(*at).ok_or_else(|| {
                eyre!("an equation names a parameter that does not come before it")
            })?,
            Self::Group(inner) => inner.value(earlier)?,
            Self::Negative(inner) => {
                let inner = inner.value(earlier)?;
                quantity(-inner.value, inner.dimension)
            }
            Self::Pair(operator, sides) => {
                let [a, b] = [sides[0].value(earlier)?, sides[1].value(earlier)?];
                match (operator, a.dimension, b.dimension) {
                    (Operator::Plus, x, y) if x == y => quantity(a.value + b.value, x),
                    (Operator::Minus, x, y) if x == y => quantity(a.value - b.value, x),
                    (Operator::Times, x, Plain) | (Operator::Times, Plain, x) => {
                        quantity(a.value * b.value, x)
                    }
                    (Operator::Over, x, Plain) => quantity(a.value / b.value, x),
                    (Operator::Over, x, y) if x == y => quantity(a.value / b.value, Plain),
                    (operator, x, y) => bail!("{operator:?} of {x:?} and {y:?} is no size"),
                }
            }
        };
        ensure!(found.value.is_finite(), "an equation has no finite value");
        Ok(found)
    }
}

/// A named size
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    /// Name that the user sees
    pub name: String,
    /// What it is equal to
    pub equation: Expression,
}

/// An ordered list of parameters whose equations all have values
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parameters {
    list: Vec<Parameter>,
    values: Vec<Quantity>,
}

impl Parameters {
    /// Append a typed equation that can only reference earlier parameters
    pub fn add(&mut self, name: &str, equation: Expression) -> Result<ParameterId> {
        ensure!(
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{name:?} is no name for a parameter"
        );
        ensure!(self.find(name).is_err(), "there are two parameters {name}");
        self.values.push(equation.value(&self.values)?);
        self.list.push(Parameter {
            name: name.into(),
            equation,
        });
        Ok(ParameterId(self.list.len() - 1))
    }

    /// The place of a parameter
    pub fn find(&self, name: &str) -> Result<ParameterId> {
        self.list
            .iter()
            .position(|parameter| parameter.name == name)
            .map(ParameterId)
            .ok_or_else(|| eyre!("there is no parameter {name}"))
    }

    /// All parameters in order
    pub fn list(&self) -> &[Parameter] {
        &self.list
    }

    /// The value of each parameter
    pub fn values(&self) -> &[Quantity] {
        &self.values
    }
}
