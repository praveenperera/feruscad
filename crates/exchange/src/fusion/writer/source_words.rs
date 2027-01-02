//! A formula in the words of the source, so that a message can show a line that works there

use super::formula::{Amount, Extreme, Formula, Function, Kind, Sign};
use super::recipe::SizeId;

/// What the source has for a size of the file
pub enum Said<'a> {
    /// A name that means the same there
    Name(&'a str),
    /// No name, but the formula that the size follows
    Formula(&'a Formula),
    /// Nothing that names it. A number in its place would say less
    Nothing,
}

/// Writes a formula as the source does, or nothing if the source has no words for a part of it
pub fn of<'a>(formula: &Formula, size: &impl Fn(SizeId) -> Said<'a>) -> Option<String> {
    Some(Words { size }.text(formula)?.0)
}

/// How tightly the last operation of a text binds
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Sum,
    Product,
    Sign,
    Whole,
}

struct Words<'f, F> {
    size: &'f F,
}

impl<'a, F: Fn(SizeId) -> Said<'a>> Words<'_, F> {
    fn text(&self, formula: &Formula) -> Option<(String, Rank)> {
        Some(match formula {
            Formula::Amount(own) => (amount(own), Rank::Sign),
            Formula::Size(id) => match (self.size)(*id) {
                Said::Name(name) => (name.to_owned(), Rank::Whole),
                Said::Formula(own) => self.text(own)?,
                Said::Nothing => return None,
            },
            Formula::Negative(part) => (
                format!("-{}", self.at_least(Rank::Whole, part)?),
                Rank::Sign,
            ),
            Formula::Of(function, part) => self.method(part, name(*function)?, None)?,
            Formula::One(Extreme::Least, a, b) => self.method(a, "min", Some(b))?,
            Formula::One(Extreme::Most, a, b) => self.method(a, "max", Some(b))?,
            Formula::Both(a, sign, b) => self.both(a, *sign, b)?,
        })
    }

    fn both(&self, a: &Formula, sign: Sign, b: &Formula) -> Option<(String, Rank)> {
        // the source takes the root of an area itself, where the file counts its square mm
        if let (Formula::Of(Function::Sqrt, of), Sign::Times) = (a, sign)
            && let Some(area) = of.counted_area()
            && b.is_one_mm()
        {
            return self.method(area, "sqrt", None);
        }
        let (word, rank, next) = match sign {
            Sign::Plus => ("+", Rank::Sum, Rank::Sum),
            Sign::Minus => ("-", Rank::Sum, Rank::Product),
            Sign::Times => ("*", Rank::Product, Rank::Product),
            Sign::Over => ("/", Rank::Product, Rank::Sign),
        };
        let (a, b) = (self.at_least(rank, a)?, self.at_least(next, b)?);
        Some((format!("{a} {word} {b}"), rank))
    }

    fn method(&self, of: &Formula, name: &str, other: Option<&Formula>) -> Option<(String, Rank)> {
        let of = self.at_least(Rank::Whole, of)?;
        let other = match other {
            Some(own) => self.text(own)?.0,
            None => String::new(),
        };
        Some((format!("{of}.{name}({other})"), Rank::Whole))
    }

    fn at_least(&self, least: Rank, formula: &Formula) -> Option<String> {
        let (text, rank) = self.text(formula)?;
        Some(if rank < least {
            format!("({text})")
        } else {
            text
        })
    }
}

fn amount(own: &Amount) -> String {
    let unit = match own.kind() {
        Kind::Length => "mm",
        Kind::Angle => "deg",
        Kind::Number => "",
    };
    format!("{}{unit}", own.number())
}

/// The function of the source, if an equation of the file can come from it
fn name(function: Function) -> Option<&'static str> {
    Some(match function {
        Function::Sin => "sin",
        Function::Cos => "cos",
        Function::Tan => "tan",
        Function::Sqrt => "sqrt",
        Function::Abs => "abs",
        Function::Floor => "floor",
        Function::Atan => return None,
    })
}
