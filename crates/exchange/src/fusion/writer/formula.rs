//! How a named size is computed: numbers with units, other sizes, the four operations, and the
//! functions that Fusion has for them
//!
//! A formula reads and prints the words that a person types in a parameter list, such as
//! `(Width - 2 * Edge) / 3`

use std::fmt;
use std::ops::{Add, Div, Mul, Sub};

use eyre::{Result, bail, ensure};
use feruscad_kernel::trig;

use super::range::Range;
use super::recipe::SizeId;
use super::structure::measure::{Angle, Length};

/// The least size of a divisor, in mm, degrees or ones. Fusion stops without a word at a division by
/// what rounding leaves of 0, and every size after it keeps its old value
const LEAST_DIVISOR: f64 = 1e-9;

/// What counts as nothing left of parts that cancel out
const CANCELS: f64 = 1e-9;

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

impl Kind {
    /// The unit of the design as Fusion writes it
    pub fn unit(self) -> &'static str {
        match self {
            Self::Length => "mm",
            Self::Angle => "deg",
            Self::Number => "",
        }
    }

    /// A value of the design in the unit that a file has for it
    pub fn in_file(self, value: f64) -> f64 {
        match self {
            Self::Length => Length::mm(value).in_cm(),
            Self::Angle => Angle::degrees(value).in_radians(),
            Self::Number => value,
        }
    }

    /// A value of a file in the unit of the design
    pub fn of_file(self, value: f64) -> f64 {
        match self {
            Self::Length => Length::cm(value).in_mm(),
            Self::Angle => Angle::radians(value).in_degrees(),
            Self::Number => value,
        }
    }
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

/// A function of one value
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    /// `sin` of an angle
    Sin,
    /// `cos` of an angle
    Cos,
    /// `tan` of an angle
    Tan,
    /// `atan` of a number, which gives an angle
    Atan,
    /// `sqrt` of a number
    Sqrt,
    /// `abs` of anything
    Abs,
    /// `floor` of a number
    Floor,
}

impl Function {
    fn text(self) -> &'static str {
        match self {
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Atan => "atan",
            Self::Sqrt => "sqrt",
            Self::Abs => "abs",
            Self::Floor => "floor",
        }
    }

    fn of(self, own: Quantity) -> Result<Quantity> {
        let takes = match self {
            Self::Sin | Self::Cos | Self::Tan => Some((Quantity::ANGLE, "angle")),
            Self::Atan | Self::Sqrt | Self::Floor => Some((Quantity::NUMBER, "plain number")),
            Self::Abs => None,
        };
        if let Some((powers, words)) = takes {
            ensure!(own.powers == powers, "{} takes no {words}", self.text());
        }
        let powers = match self {
            Self::Abs => own.powers,
            Self::Atan => Quantity::ANGLE,
            Self::Sin | Self::Cos | Self::Tan | Self::Sqrt | Self::Floor => Quantity::NUMBER,
        };
        Ok(Quantity {
            value: self.value(own.value),
            powers,
        })
    }

    /// Its value for a plain number, a length in mm or an angle in degrees
    pub fn value(self, own: f64) -> f64 {
        match self {
            Self::Sin => trig::sin(own.to_radians()),
            Self::Cos => trig::cos(own.to_radians()),
            Self::Tan => trig::tan(own.to_radians()),
            Self::Atan => trig::atan2(own, 1.0).to_degrees(),
            Self::Sqrt => own.sqrt(),
            Self::Abs => own.abs(),
            Self::Floor => own.floor(),
        }
    }
}

/// Which of two values counts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extreme {
    /// `min`
    Least,
    /// `max`
    Most,
}

impl Extreme {
    fn text(self) -> &'static str {
        match self {
            Self::Least => "min",
            Self::Most => "max",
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
    /// A function of one value
    Of(Function, Box<Self>),
    /// The smaller or larger one of two values of one kind
    One(Extreme, Box<Self>, Box<Self>),
}

impl Add for Formula {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        match other {
            other if other.is_nothing() => self,
            Self::Negative(other) => self.both(Sign::Minus, *other),
            other if self.is_nothing() => other,
            other => self.both(Sign::Plus, other),
        }
    }
}

impl Sub for Formula {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        match other {
            other if other.is_nothing() => self,
            Self::Negative(other) => self.both(Sign::Plus, *other),
            other => self.both(Sign::Minus, other),
        }
    }
}

impl Mul for Formula {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        self.both(Sign::Times, other)
    }
}

impl Div for Formula {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        self.both(Sign::Over, other)
    }
}

/// A value while a formula is computed. Lengths multiply to areas, which no size can have
#[derive(Clone, Copy, Debug, PartialEq)]
struct Quantity {
    value: f64,
    /// The powers of length and angle
    powers: [i32; 2],
}

impl Quantity {
    const NUMBER: [i32; 2] = [0, 0];
    const ANGLE: [i32; 2] = [0, 1];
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

    /// A function of this value
    pub fn through(self, function: Function) -> Self {
        Self::Of(function, Box::new(self))
    }

    /// The smaller or larger one of this and another value
    pub fn or(self, which: Extreme, other: Self) -> Self {
        Self::One(which, Box::new(self), Box::new(other))
    }

    /// The root of a plain number or of an area. Fusion takes the root of a plain number only, so an
    /// area is counted in square mm first
    pub fn root(self, of: &impl Fn(SizeId) -> (f64, Kind)) -> Result<Self> {
        match self.quantity(of)?.powers {
            [0, 0] => Ok(self.through(Function::Sqrt)),
            [2, 0] => {
                let one = Self::amount(1.0, Kind::Length)?;
                let square = one.clone().both(Sign::Times, one.clone());
                let root = self.both(Sign::Over, square).through(Function::Sqrt);
                Ok(root.both(Sign::Times, one))
            }
            _ => bail!("a root is taken of neither a number nor an area"),
        }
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
            Self::Of(function, part) => function.of(part.quantity(of)?)?,
            Self::One(which, a, b) => {
                let (a, b) = (a.quantity(of)?, b.quantity(of)?);
                ensure!(
                    a.powers == b.powers,
                    "{} compares things of different kinds",
                    which.text()
                );
                let is_first = match which {
                    Extreme::Least => a.value <= b.value,
                    Extreme::Most => a.value >= b.value,
                };
                if is_first { a } else { b }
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
                    Sign::Over => {
                        ensure!(
                            b.value.abs() > LEAST_DIVISOR,
                            "a formula divides by {:e}, and Fusion does not follow such a division",
                            b.value
                        );
                        (a.value / b.value, together(-1))
                    }
                };
                Quantity { value, powers }
            }
        })
    }

    /// The number itself for a formula that nothing changes
    pub fn settled(self) -> Result<Self> {
        if !self.is_fixed() {
            return Ok(self);
        }
        let none = |_| unreachable!("a fixed formula names no size");
        let (value, kind) = self.value(&none)?;
        let own = Self::amount(value.abs(), kind)?;
        Ok(if value < 0.0 { own.negated() } else { own })
    }

    fn is_nothing(&self) -> bool {
        matches!(self, Self::Amount(own) if own.number == 0.0)
    }

    /// Whether it is a number that nothing else changes
    pub fn is_fixed(&self) -> bool {
        self.sizes().is_empty()
    }

    /// The fixed number that gives this value when it multiplies another one, whatever the sizes are,
    /// or nothing if there is none that a comparison of the two sums shows
    pub fn multiple_of(&self, other: &Self) -> Result<Option<f64>> {
        let (own, other) = (self.terms()?, other.terms()?);
        let Some((lead, by)) = other.first() else {
            return Ok(None);
        };
        let times = |term: &Self| own.iter().find(|(own, _)| own == term).map_or(0.0, |t| t.1);
        let factor = times(lead) / by;
        let is_same = own
            .iter()
            .all(|(term, _)| other.iter().any(|(own, _)| own == term))
            && other
                .iter()
                .all(|(term, by)| (times(term) - factor * by).abs() < CANCELS);
        Ok(is_same.then_some(factor))
    }

    /// Whether each of these is a fixed number of times one of them, or nothing, whatever the sizes are
    pub fn are_multiples(all: Vec<Self>) -> Result<bool> {
        let mut lead = None;
        for own in all {
            if own.cancels_out()? {
                continue;
            }
            match &lead {
                None => lead = Some(own),
                Some(lead) if own.multiple_of(lead)?.is_none() => return Ok(false),
                Some(_) => {}
            }
        }
        Ok(true)
    }

    /// Whether the parts of a sum cancel out, whatever the sizes are
    pub fn cancels_out(&self) -> Result<bool> {
        Ok(self.terms()?.is_empty())
    }

    /// The parts of a sum, each once with the number of times that it counts
    fn terms(&self) -> Result<Vec<(Self, f64)>> {
        let mut all: Vec<(Self, f64)> = Vec::new();
        self.count(1.0, &mut all)?;
        all.retain(|(_, by)| by.abs() > CANCELS);
        Ok(all)
    }

    fn count(&self, by: f64, all: &mut Vec<(Self, f64)>) -> Result<()> {
        let (term, by) = match self {
            Self::Negative(part) => return part.count(-by, all),
            Self::Both(a, sign @ (Sign::Plus | Sign::Minus), b) => {
                a.count(by, all)?;
                let by = if *sign == Sign::Plus { by } else { -by };
                return b.count(by, all);
            }
            Self::Both(a, Sign::Times, b) => match (a.number(), b.number()) {
                (Some(times), _) => return b.count(by * times, all),
                (_, Some(times)) => return a.count(by * times, all),
                _ => (self.clone(), by),
            },
            Self::Both(a, Sign::Over, b) => match b.number() {
                Some(parts) if parts != 0.0 => return a.count(by / parts, all),
                _ => (self.clone(), by),
            },
            Self::Amount(own) => (Self::amount(1.0, own.kind)?, by * own.number),
            _ => (self.clone(), by),
        };
        match all.iter_mut().find(|(own, _)| *own == term) {
            Some((_, own)) => *own += by,
            None => all.push((term, by)),
        }
        Ok(())
    }

    /// Its value if it is a plain number that no size changes
    fn number(&self) -> Option<f64> {
        if !self.is_fixed() {
            return None;
        }
        let none = |_| unreachable!("a fixed formula names no size");
        match self.value(&none) {
            Ok((own, Kind::Number)) => Some(own),
            _ => None,
        }
    }

    /// Bounds of its value while each size stays within its own bounds
    pub fn range(&self, of: &impl Fn(SizeId) -> Range) -> Range {
        match self {
            Self::Amount(own) => Range::point(own.number),
            Self::Size(id) => of(*id),
            Self::Negative(part) => -part.range(of),
            Self::Of(function, part) => part.range(of).through(*function),
            Self::One(which, a, b) => a.range(of).or(*which, b.range(of)),
            Self::Both(a, sign, b) => {
                let (a, b) = (a.range(of), b.range(of));
                match sign {
                    Sign::Plus => a + b,
                    Sign::Minus => a - b,
                    Sign::Times => a * b,
                    Sign::Over => a / b,
                }
            }
        }
    }

    /// The values that it has with every product multiplied out, for sizes within these bounds
    ///
    /// That finds bounds that [`Self::range`] misses, as parts of a sum can cancel out there and as
    /// something times itself is never below 0. `within` gives what a size consists of, and `related`
    /// the bounds of some sums of sizes. A formula with too many products has no such bounds
    pub fn expanded_range(
        &self,
        of: &impl Fn(SizeId) -> Range,
        within: &impl Fn(SizeId) -> Products,
        related: &[(Vec<(SizeId, f64)>, Range)],
    ) -> Range {
        let Some(products) = Products::of(self, within) else {
            return Range::ANY;
        };
        let related = related.iter().filter_map(|(sizes, range)| {
            let mut sum = Products(Vec::new());
            for (id, times) in sizes {
                sum = sum.plus(within(*id).times(&Products::number(*times))?)?;
            }
            products.beside(&sum, *range, of)
        });
        related.fold(products.range(of), Range::and)
    }

    /// What it divides by, with everything in it
    pub fn divisors(&self) -> Vec<&Self> {
        let own = std::iter::once(self).chain(self.parts());
        own.filter_map(|part| match part {
            Self::Both(_, Sign::Over, by) => Some(&**by),
            _ => None,
        })
        .collect()
    }

    /// The sizes that it names, each once
    pub fn sizes(&self) -> Vec<SizeId> {
        let mut all = match self {
            Self::Amount(_) => Vec::new(),
            Self::Size(id) => vec![*id],
            Self::Negative(part) | Self::Of(_, part) => part.sizes(),
            Self::Both(a, _, b) | Self::One(_, a, b) => [a.sizes(), b.sizes()].concat(),
        };
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The formulas that this one consists of, without itself
    pub fn parts(&self) -> Vec<&Self> {
        let own: Vec<&Self> = match self {
            Self::Amount(_) | Self::Size(_) => Vec::new(),
            Self::Negative(part) | Self::Of(_, part) => vec![part],
            Self::Both(a, _, b) | Self::One(_, a, b) => vec![a, b],
        };
        let within = own.iter().flat_map(|part| part.parts());
        let within: Vec<_> = within.collect();
        own.into_iter().chain(within).collect()
    }

    /// The same formula with a size in place of each part like another one
    pub fn with_size(self, part: &Self, size: SizeId) -> Self {
        if self == *part {
            return Self::Size(size);
        }
        let own = |own: Box<Self>| Box::new(own.with_size(part, size));
        match self {
            Self::Amount(_) | Self::Size(_) => self,
            Self::Negative(a) => Self::Negative(own(a)),
            Self::Of(function, a) => Self::Of(function, own(a)),
            Self::Both(a, sign, b) => Self::Both(own(a), sign, own(b)),
            Self::One(which, a, b) => Self::One(which, own(a), own(b)),
        }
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
            Self::One(which, a, b) => {
                format!("{}({}; {})", which.text(), a.text(name), b.text(name))
            }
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
            Self::Amount(_) | Self::Size(_) | Self::Of(..) | Self::One(..) => 3,
        }
    }
}

/// A sum of products. Each product has how often it counts, and its factors with how often each one
/// is there
#[derive(Clone, Debug, PartialEq)]
pub struct Products(Vec<(f64, Vec<(Formula, u32)>)>);

impl Products {
    /// How many products are worth a look
    const MOST: usize = 64;

    /// A formula that stays as it is
    fn atom(own: Formula) -> Self {
        Self(vec![(1.0, vec![(own, 1)])])
    }

    /// What a size consists of. One that an edit can set stays as it is, and so does one with too many
    /// products. `within` gives the same for the sizes that the formula names
    pub fn of_size(id: SizeId, formula: &Formula, within: &impl Fn(SizeId) -> Self) -> Self {
        let own = if formula.is_fixed() {
            None
        } else {
            Self::of(formula, within)
        };
        own.unwrap_or_else(|| Self::atom(Formula::Size(id)))
    }

    fn of(formula: &Formula, within: &impl Fn(SizeId) -> Self) -> Option<Self> {
        Some(match formula {
            Formula::Amount(own) => Self::number(own.number),
            Formula::Size(id) => within(*id),
            Formula::Negative(part) => Self::of(part, within)?.times(&Self::number(-1.0))?,
            Formula::Both(a, sign, b) => {
                let own = Self::of(a, within)?;
                let other = Self::of(b, within)?;
                match sign {
                    Sign::Plus => own.plus(other)?,
                    Sign::Minus => own.plus(other.times(&Self::number(-1.0))?)?,
                    Sign::Times => own.times(&other)?,
                    Sign::Over => match other.0.as_slice() {
                        [(by, factors)] if factors.is_empty() => {
                            own.times(&Self::number(1.0 / by))?
                        }
                        _ => {
                            let one = Formula::amount(1.0, Kind::Number).ok()?;
                            own.times(&Self::atom(one.both(Sign::Over, (**b).clone())))?
                        }
                    },
                }
            }
            Formula::Of(..) | Formula::One(..) => Self::atom(formula.clone()),
        })
    }

    fn number(own: f64) -> Self {
        Self(vec![(own, Vec::new())])
    }

    fn plus(mut self, other: Self) -> Option<Self> {
        for (by, factors) in other.0 {
            self.add(by, factors);
        }
        self.tidied()
    }

    fn times(&self, other: &Self) -> Option<Self> {
        let mut all = Self(Vec::new());
        for (a, own) in &self.0 {
            for (b, others) in &other.0 {
                let mut factors = own.clone();
                for (factor, times) in others {
                    match factors.iter_mut().find(|(own, _)| own == factor) {
                        Some((_, own)) => *own += times,
                        None => factors.push((factor.clone(), *times)),
                    }
                }
                all.add(a * b, factors);
            }
        }
        all.tidied()
    }

    /// Bounds from those of another sum that is a part of this one
    fn beside(&self, sum: &Self, range: Range, of: &impl Fn(SizeId) -> Range) -> Option<Range> {
        let (by, lead) = sum.0.iter().find(|(_, factors)| !factors.is_empty())?;
        let is_same = |own: &[(Formula, u32)]| {
            own.len() == lead.len() && own.iter().all(|factor| lead.contains(factor))
        };
        let times = self.0.iter().find(|(_, own)| is_same(own))?.0 / by;
        let rest = Self(self.0.clone()).plus(sum.times(&Self::number(-times))?)?;
        Some(rest.range(of) + range * Range::point(times))
    }

    fn add(&mut self, by: f64, factors: Vec<(Formula, u32)>) {
        let is_same = |own: &[(Formula, u32)]| {
            own.len() == factors.len() && own.iter().all(|factor| factors.contains(factor))
        };
        match self.0.iter_mut().find(|(_, own)| is_same(own)) {
            Some((own, _)) => {
                // what rounding leaves of parts that cancel out is nothing
                let most = own.abs().max(by.abs());
                *own += by;
                if own.abs() < CANCELS * most {
                    *own = 0.0;
                }
            }
            None => self.0.push((by, factors)),
        }
    }

    fn tidied(mut self) -> Option<Self> {
        self.0.retain(|(by, _)| *by != 0.0);
        (self.0.len() <= Self::MOST).then_some(self)
    }

    fn range(&self, of: &impl Fn(SizeId) -> Range) -> Range {
        let products = self.0.iter().map(|(by, factors)| {
            factors.iter().fold(Range::point(*by), |all, (own, times)| {
                let own = own.range(of);
                let squares = (0..times / 2).fold(all, |all, _| all * own.squared());
                if times % 2 == 1 {
                    squares * own
                } else {
                    squares
                }
            })
        });
        products.fold(Range::point(0.0), |all, own| all + own)
    }
}
