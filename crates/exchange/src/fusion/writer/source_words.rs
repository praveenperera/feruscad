//! A formula in the words of the source, so that a message can show a line that works there

use super::formula::{Amount, Extreme, Formula, Function, Kind, Sign};
use super::recipe::SizeId;

/// Writes a formula as the source does. A size gives its name there, or the formula that stands for it
/// when only the file has its name
pub fn of<'a>(formula: &Formula, size: &impl Fn(SizeId) -> Result<&'a str, &'a Formula>) -> String {
    Words { size }.text(formula).0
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

impl<'a, F: Fn(SizeId) -> Result<&'a str, &'a Formula>> Words<'_, F> {
    fn text(&self, formula: &Formula) -> (String, Rank) {
        match formula {
            Formula::Amount(own) => (amount(own), Rank::Sign),
            Formula::Size(id) => match (self.size)(*id) {
                Ok(name) => (name.to_owned(), Rank::Whole),
                Err(own) => self.text(own),
            },
            Formula::Negative(part) => {
                (format!("-{}", self.at_least(Rank::Whole, part)), Rank::Sign)
            }
            Formula::Of(function, part) => self.method(part, name(*function), None),
            Formula::One(Extreme::Least, a, b) => self.method(a, "min", Some(b)),
            Formula::One(Extreme::Most, a, b) => self.method(a, "max", Some(b)),
            Formula::Both(a, sign, b) => self.both(a, *sign, b),
        }
    }

    fn both(&self, a: &Formula, sign: Sign, b: &Formula) -> (String, Rank) {
        // the source takes the root of an area itself
        if let (Formula::Of(Function::Sqrt, of), Sign::Times) = (a, sign)
            && let Some(area) = of.counted_area()
        {
            return self.method(area, "sqrt", None);
        }
        let (word, rank, next) = match sign {
            Sign::Plus => ("+", Rank::Sum, Rank::Sum),
            Sign::Minus => ("-", Rank::Sum, Rank::Product),
            Sign::Times => ("*", Rank::Product, Rank::Product),
            Sign::Over => ("/", Rank::Product, Rank::Sign),
        };
        let (a, b) = (self.at_least(rank, a), self.at_least(next, b));
        (format!("{a} {word} {b}"), rank)
    }

    fn method(&self, of: &Formula, name: &str, other: Option<&Formula>) -> (String, Rank) {
        let of = self.at_least(Rank::Whole, of);
        let other = other.map_or_else(String::new, |own| self.text(own).0);
        (format!("{of}.{name}({other})"), Rank::Whole)
    }

    fn at_least(&self, least: Rank, formula: &Formula) -> String {
        let (text, rank) = self.text(formula);
        if rank < least {
            format!("({text})")
        } else {
            text
        }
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

fn name(function: Function) -> &'static str {
    match function {
        Function::Sin => "sin",
        Function::Cos => "cos",
        Function::Tan => "tan",
        Function::Atan => "atan",
        Function::Sqrt => "sqrt",
        Function::Abs => "abs",
        Function::Floor => "floor",
    }
}
