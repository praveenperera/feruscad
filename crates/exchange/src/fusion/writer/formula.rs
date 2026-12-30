//! How a named size is computed: numbers with units, other sizes, and the four operations and the
//! functions of an angle
//!
//! A formula reads and prints the words that a person types in a parameter list, such as
//! `(Width - 2 * Edge) / 3`

use std::fmt;

use eyre::{Result, bail, ensure};
use feruscad_kernel::trig;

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

/// A name that cannot be confused with a constant, operator or unit in Fusion
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterName(String);

/// Why a parameter cannot be referenced unambiguously
#[derive(Debug, thiserror::Error)]
pub enum NameError {
    #[error("Fusion reserves {0:?} for a constant, function, operator or unit")]
    Reserved(String),
    #[error("{0:?} cannot stand in a Fusion formula")]
    Invalid(String),
    #[error("The writer uses case-insensitive Fusion names, so {0:?} and {1:?} conflict")]
    Conflict(String, String),
}

impl fmt::Display for ParameterName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl ParameterName {
    /// Original spelling for display and equations
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::str::FromStr for ParameterName {
    type Err = NameError;

    fn from_str(name: &str) -> Result<Self, NameError> {
        // Autodesk Parameters reference and Unit types, plus common unit aliases
        // https://help.autodesk.com/cloudhelp/ENU/Fusion-Model/files/GUID-76272551-3275-46C4-AE4D-10D58B408C20.htm
        // https://help.autodesk.com/cloudhelp/ENU/Fusion-Model/files/DSN-REF-PARAMETERS-UNITS.htm
        const RESERVED: &str = "
            PI E Gravity SpeedOfLight
            if and or not true false max min abs sin cos tan asin acos atan atan2
            sinh cosh tanh asinh acosh atanh sqrt pow floor ceil round ln log log10
            exp sign random mod truncate trunc isolate unitless ul
            rad deg grad rpm acre circular_mil farad coulomb S mho dol A J erg
            calorie Btu V ccs cis cfm cmh gpm lph N dyne lbforce ounceforce tonforce
            Hz lx H mm cm m hm micron in ft yd mi nauticalMile mil cd EV lm Wb
            maxwell T gamma gauss oersted g kg slug lbmass ouncemass tonmass pcs
            W hp Pa psi psf ksi bar atm inH2O ftH2O mH2O mmHg inHg ohm sr mps fps
            mph knots mmpm mpm inpm ftpm mole K C F R s min hr poise l gal qt pt cup fl_oz
            dm km um nm inch rev gon mg lb lbm oz ton tonne ms sec day mL kN lbf
            kPa MPa GPa kJ kW kHz degC degF degR
        ";
        if RESERVED
            .split_ascii_whitespace()
            .any(|word| word.eq_ignore_ascii_case(name))
        {
            return Err(NameError::Reserved(name.to_owned()));
        }
        if !name.starts_with(|c: char| c.is_ascii_alphabetic())
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(NameError::Invalid(name.to_owned()));
        }
        Ok(Self(name.to_owned()))
    }
}

/// A nonnegative literal in mm, degrees or scalar units
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Amount {
    number: f64,
    kind: Kind,
}

impl fmt::Display for Amount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.kind {
            Kind::Length => " mm",
            Kind::Angle => " deg",
            Kind::Number => "",
        };
        write!(f, "{}{unit}", self.number)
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

/// A function of an angle
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    /// `sin`
    Sin,
    /// `cos`
    Cos,
    /// `tan`
    Tan,
}

impl Function {
    fn text(self) -> &'static str {
        match self {
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
        }
    }

    fn of_degrees(self, angle: f64) -> f64 {
        match self {
            Self::Sin => trig::sin(angle.to_radians()),
            Self::Cos => trig::cos(angle.to_radians()),
            Self::Tan => trig::tan(angle.to_radians()),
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
    /// A function of an angle
    Of(Function, Box<Self>),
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
        ensure!(number.is_finite() && number >= 0.0, "{number} is no amount");
        Ok(Self::Amount(Amount { number, kind }))
    }

    /// Two parts with an operation between them
    pub fn both(self, sign: Sign, other: Self) -> Self {
        Self::Both(Box::new(self), sign, Box::new(other))
    }

    /// A function of this angle
    pub fn through(self, function: Function) -> Self {
        Self::Of(function, Box::new(self))
    }

    /// The opposite, without a double sign
    pub fn negated(self) -> Self {
        match self {
            Self::Negative(own) => *own,
            other => Self::Negative(Box::new(other)),
        }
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
            Self::Amount(own) => of_kind(own.number, own.kind),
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
            Self::Of(function, part) => {
                let angle = part.quantity(of)?;
                ensure!(angle.powers == [0, 1], "{} takes no angle", function.text());
                of_kind(function.of_degrees(angle.value), Kind::Number)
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
            Self::Negative(part) | Self::Of(_, part) => part.sizes(),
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
            Self::Of(function, part) => format!("{}({})", function.text(), part.text(name)),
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
            Self::Amount(_) | Self::Size(_) | Self::Of(..) => 3,
        }
    }
}
