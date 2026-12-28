//! How a named size is computed: numbers with units, other sizes, and the four operations
//!
//! A formula reads and prints the words that a person types in a parameter list, such as
//! `(Width - 2 * Edge) / 3`

use std::fmt;

use eyre::{Result, bail, ensure};

use super::recipe::SizeId;

/// What a size counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A length, which this crate counts in mm
    Length,
    /// An angle, which this crate counts in degrees
    Angle,
    /// A plain number
    Number,
}

/// A unit that a formula may name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Millimeters
    Mm,
    /// Centimeters
    Cm,
    /// Meters
    M,
    /// Inches
    In,
    /// Degrees
    Deg,
    /// Radians
    Rad,
    /// No unit
    Plain,
}

impl Unit {
    const ALL: [Self; 7] = [
        Self::Mm,
        Self::Cm,
        Self::M,
        Self::In,
        Self::Deg,
        Self::Rad,
        Self::Plain,
    ];

    /// Its symbol, which is empty for a plain number
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Mm => "mm",
            Self::Cm => "cm",
            Self::M => "m",
            Self::In => "in",
            Self::Deg => "deg",
            Self::Rad => "rad",
            Self::Plain => "",
        }
    }

    /// The unit with a symbol
    pub fn find(symbol: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.symbol() == symbol)
    }

    fn kind(self) -> Kind {
        match self {
            Self::Mm | Self::Cm | Self::M | Self::In => Kind::Length,
            Self::Deg | Self::Rad => Kind::Angle,
            Self::Plain => Kind::Number,
        }
    }

    /// How many mm, degrees or ones it is
    fn factor(self) -> f64 {
        match self {
            Self::Mm | Self::Deg | Self::Plain => 1.0,
            Self::Cm => 10.0,
            Self::M => 1000.0,
            Self::In => 25.4,
            Self::Rad => 180.0 / std::f64::consts::PI,
        }
    }
}

/// A number with its unit, as somebody wrote it. It is finite and never below 0, as a sign stands in
/// front of it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Amount {
    number: f64,
    unit: Unit,
}

impl Amount {
    /// Fails for a number below 0 or one that is not finite
    pub fn new(number: f64, unit: Unit) -> Result<Self> {
        ensure!(number.is_finite() && number >= 0.0, "{number} is no amount");
        Ok(Self { number, unit })
    }

    /// An amount in the unit that this crate counts a kind in
    pub fn of(number: f64, kind: Kind) -> Result<Self> {
        let unit = match kind {
            Kind::Length => Unit::Mm,
            Kind::Angle => Unit::Deg,
            Kind::Number => Unit::Plain,
        };
        Self::new(number, unit)
    }
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.unit {
            Unit::Plain => write!(f, "{}", self.number),
            unit => write!(f, "{} {}", self.number, unit.symbol()),
        }
    }
}

/// An operation between two parts of a formula
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Times,
    /// `/`
    Over,
}

impl Sign {
    fn text(self) -> &'static str {
        match self {
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Times => "*",
            Self::Over => "/",
        }
    }

    /// How tightly it binds
    fn rank(self) -> u8 {
        match self {
            Self::Plus | Self::Minus => 0,
            Self::Times | Self::Over => 1,
        }
    }
}

/// How a size is computed
#[derive(Clone, Debug, PartialEq)]
pub enum Formula {
    /// A number with its unit
    Amount(Amount),
    /// Another size
    Size(SizeId),
    /// The opposite of something
    Negative(Box<Self>),
    /// Two parts with an operation between them
    Both(Box<Self>, Sign, Box<Self>),
}

/// A value while a formula is computed. Lengths multiply to areas, which no size can have
#[derive(Clone, Copy, Debug, PartialEq)]
struct Quantity {
    value: f64,
    /// The powers of length and angle
    powers: [i32; 2],
}

impl Formula {
    /// A number of mm, degrees or ones
    pub fn amount(number: f64, kind: Kind) -> Result<Self> {
        Ok(Self::Amount(Amount::of(number, kind)?))
    }

    /// Two parts with an operation between them
    pub fn both(self, sign: Sign, other: Self) -> Self {
        Self::Both(Box::new(self), sign, Box::new(other))
    }

    /// The value now and what it counts, with the values of other sizes
    pub(crate) fn value(&self, of: &impl Fn(SizeId) -> (f64, Kind)) -> Result<(f64, Kind)> {
        let Quantity { value, powers } = self.quantity(of)?;
        let kind = match powers {
            [1, 0] => Kind::Length,
            [0, 1] => Kind::Angle,
            [0, 0] => Kind::Number,
            _ => bail!("a formula counts neither a length, an angle nor a number"),
        };
        ensure!(value.is_finite(), "a formula has no finite value");
        Ok((value, kind))
    }

    fn quantity(&self, of: &impl Fn(SizeId) -> (f64, Kind)) -> Result<Quantity> {
        let of_kind = |value, kind| Quantity {
            value,
            powers: match kind {
                Kind::Length => [1, 0],
                Kind::Angle => [0, 1],
                Kind::Number => [0, 0],
            },
        };
        Ok(match self {
            Self::Amount(own) => of_kind(own.number * own.unit.factor(), own.unit.kind()),
            Self::Size(id) => {
                let (value, kind) = of(*id);
                of_kind(value, kind)
            }
            Self::Negative(part) => {
                let part = part.quantity(of)?;
                Quantity {
                    value: -part.value,
                    ..part
                }
            }
            Self::Both(a, sign, b) => {
                let (a, b) = (a.quantity(of)?, b.quantity(of)?);
                let together = |sign: i32| [0, 1].map(|i| a.powers[i] + sign * b.powers[i]);
                let (value, powers) = match sign {
                    Sign::Plus | Sign::Minus => {
                        ensure!(
                            a.powers == b.powers,
                            "a formula adds things of different kinds"
                        );
                        let b = if *sign == Sign::Plus {
                            b.value
                        } else {
                            -b.value
                        };
                        (a.value + b, a.powers)
                    }
                    Sign::Times => (a.value * b.value, together(1)),
                    Sign::Over => (a.value / b.value, together(-1)),
                };
                Quantity { value, powers }
            }
        })
    }

    /// Whether it is a number that nothing else changes
    pub fn is_fixed(&self) -> bool {
        self.sizes().is_empty()
    }

    /// The sizes that it names, each once
    pub fn sizes(&self) -> Vec<SizeId> {
        let mut all = match self {
            Self::Amount(_) => Vec::new(),
            Self::Size(id) => vec![*id],
            Self::Negative(part) => part.sizes(),
            Self::Both(a, _, b) => [a.sizes(), b.sizes()].concat(),
        };
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The words that a person would type, with no more parentheses than needed
    pub(crate) fn text(&self, name: &impl Fn(SizeId) -> String) -> String {
        let within = |part: &Self, least: u8| {
            let text = part.text(name);
            if part.rank() < least {
                format!("({text})")
            } else {
                text
            }
        };
        match self {
            Self::Amount(own) => own.to_string(),
            Self::Size(id) => name(*id),
            Self::Negative(part) => format!("-{}", within(part, 3)),
            Self::Both(a, sign, b) => {
                let rank = sign.rank();
                format!(
                    "{} {} {}",
                    within(a, rank),
                    sign.text(),
                    within(b, rank + 1)
                )
            }
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Both(_, sign, _) => sign.rank(),
            Self::Negative(_) => 2,
            Self::Amount(_) | Self::Size(_) => 3,
        }
    }
}
/// Whether a letter may stand in the name of a size
pub(crate) fn is_of_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}
