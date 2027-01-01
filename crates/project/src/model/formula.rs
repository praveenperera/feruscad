//! Formulas as a flat list, which gives the very same formula back

use feruscad_files::parametric::{Formula, FormulaExpr, FormulaOp};
use feruscad_units::{Dimension, Quantity};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::json::{Name, Number};

/// Most steps of a formula inside of each other. Working one out goes one call deeper for each
const MOST_DEEP: usize = 256;

/// Why a formula is not written, or a list is no formula
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FormulaTextError {
    /// More steps inside of each other than a small stack has room for
    #[error("a formula has more than {MOST_DEEP} steps inside of each other")]
    TooDeep,
    /// A sign without its two sides, or sides without a sign
    #[error("a formula has a sign without what it goes with")]
    Loose,
    /// An exponent that no dimension has
    #[error("a formula has a unit with an exponent out of range")]
    Powers,
}

/// One step of a formula in postfix order: `width / 2` is `width`, `2`, `over`
///
/// A list needs no brackets, and nobody has to go deeper and deeper to read it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Token {
    Value(Amount),
    Parameter(Name),
    /// Turns the sign of what comes before it
    Negative,
    Absolute,
    Squared,
    Maximum,
    Minimum,
    Sin,
    Cos,
    Tan,
    Sqrt,
    Floor,
    PositiveLength,
    Plus,
    Minus,
    Times,
    Over,
}

/// A number in the stored system, such as mm and degrees, with the exponents of its unit
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Amount {
    amount: Number,
    #[serde(default, skip_serializing_if = "is_zero")]
    length: i8,
    #[serde(default, skip_serializing_if = "is_zero")]
    mass: i8,
    #[serde(default, skip_serializing_if = "is_zero")]
    time: i8,
    #[serde(default, skip_serializing_if = "is_zero")]
    temperature: i8,
    #[serde(default, skip_serializing_if = "is_zero")]
    angle: i8,
}

fn is_zero(own: &i8) -> bool {
    *own == 0
}

impl Amount {
    fn quantity(&self) -> Result<Quantity, FormulaTextError> {
        let all = [
            (Dimension::LENGTH, self.length),
            (Dimension::MASS, self.mass),
            (Dimension::TIME, self.time),
            (Dimension::TEMPERATURE, self.temperature),
            (Dimension::ANGLE, self.angle),
        ];
        let dimension = all.iter().try_fold(Dimension::NONE, |all, (own, power)| {
            all.times(own.power(*power)?)
        });
        let dimension = dimension.map_err(|_| FormulaTextError::Powers)?;
        Ok(Quantity::new(self.amount.0, dimension))
    }
}

/// A formula in the archive
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct FormulaText(Vec<Token>);

impl FormulaText {
    pub(super) fn of(formula: &Formula) -> Result<Self, FormulaTextError> {
        fn push(
            expr: &FormulaExpr,
            depth: usize,
            out: &mut Vec<Token>,
        ) -> Result<(), FormulaTextError> {
            if depth >= MOST_DEEP {
                return Err(FormulaTextError::TooDeep);
            }
            let (sides, token) = match expr {
                FormulaExpr::Value(q) => {
                    let [length, mass, time, temperature, angle] = q.dimension.exponents();
                    let amount = Amount {
                        amount: Number(q.value),
                        length,
                        mass,
                        time,
                        temperature,
                        angle,
                    };
                    ([None, None], Token::Value(amount))
                }
                FormulaExpr::Parameter(key) => ([None, None], Token::Parameter(key.into())),
                FormulaExpr::Negative(a) => ([Some(a), None], Token::Negative),
                FormulaExpr::Absolute(a) => ([Some(a), None], Token::Absolute),
                FormulaExpr::Squared(a) => ([Some(a), None], Token::Squared),
                FormulaExpr::Sin(a) => ([Some(a), None], Token::Sin),
                FormulaExpr::Cos(a) => ([Some(a), None], Token::Cos),
                FormulaExpr::Tan(a) => ([Some(a), None], Token::Tan),
                FormulaExpr::PositiveLength(a) => ([Some(a), None], Token::PositiveLength),
                FormulaExpr::Sqrt(a) => ([Some(a), None], Token::Sqrt),
                FormulaExpr::Floor(a) => ([Some(a), None], Token::Floor),
                FormulaExpr::Both(a, op, b) => {
                    let token = match op {
                        FormulaOp::Plus => Token::Plus,
                        FormulaOp::Minus => Token::Minus,
                        FormulaOp::Times => Token::Times,
                        FormulaOp::Over => Token::Over,
                        FormulaOp::Minimum => Token::Minimum,
                        FormulaOp::Maximum => Token::Maximum,
                    };
                    ([Some(a), Some(b)], token)
                }
            };
            for side in sides.into_iter().flatten() {
                push(side, depth + 1, out)?;
            }
            out.push(token);
            Ok(())
        }
        let mut tokens = Vec::new();
        push(formula.view(), 0, &mut tokens)?;
        Ok(Self(tokens))
    }

    pub(super) fn formula(&self) -> Result<Formula, FormulaTextError> {
        let mut known = Known::default();
        for token in &self.0 {
            match token {
                Token::Value(own) => known.0.push((Formula::fixed(own.quantity()?), 1)),
                Token::Parameter(own) => known.0.push((Formula::of(&own.0), 1)),
                Token::Negative => known.one(|a| -a)?,
                Token::Absolute => known.one(Formula::abs)?,
                Token::Squared => known.one(Formula::squared)?,
                Token::Sin => known.one(Formula::sin)?,
                Token::Cos => known.one(Formula::cos)?,
                Token::Tan => known.one(Formula::tan)?,
                Token::PositiveLength => known.one(Formula::positive_length)?,
                Token::Sqrt => known.one(Formula::sqrt)?,
                Token::Floor => known.one(Formula::floor)?,
                Token::Plus => known.two(|a, b| a + b)?,
                Token::Minus => known.two(|a, b| a - b)?,
                Token::Times => known.two(|a, b| a * b)?,
                Token::Over => known.two(|a, b| a / b)?,
                Token::Minimum => known.two(Formula::min)?,
                Token::Maximum => known.two(Formula::maximum)?,
            }
        }
        match (known.0.pop(), known.0.pop()) {
            (Some((own, _)), None) => Ok(own),
            _ => Err(FormulaTextError::Loose),
        }
    }
}

/// What is worked out so far, each with how many steps it has inside of each other
#[derive(Default)]
struct Known(Vec<(Formula, usize)>);

impl Known {
    fn pop(&mut self) -> Result<(Formula, usize), FormulaTextError> {
        self.0.pop().ok_or(FormulaTextError::Loose)
    }

    fn push(&mut self, made: Formula, deep: usize) -> Result<(), FormulaTextError> {
        if deep > MOST_DEEP {
            return Err(FormulaTextError::TooDeep);
        }
        self.0.push((made, deep));
        Ok(())
    }

    fn one(&mut self, with: fn(Formula) -> Formula) -> Result<(), FormulaTextError> {
        let (a, deep) = self.pop()?;
        self.push(with(a), deep + 1)
    }

    fn two(&mut self, with: fn(Formula, Formula) -> Formula) -> Result<(), FormulaTextError> {
        let (b, below) = self.pop()?;
        let (a, above) = self.pop()?;
        self.push(with(a, b), above.max(below) + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn back(formula: &Formula) -> Formula {
        let text = json::written(&FormulaText::of(formula).unwrap()).unwrap();
        json::read::<FormulaText>(&text).unwrap().formula().unwrap()
    }

    #[test]
    fn every_formula_comes_back_the_same_down_to_signs_and_brackets() {
        let width = || Formula::of(&"width".parse().unwrap());
        let force = Dimension::FORCE.over(Dimension::AREA).unwrap();
        let all = [
            width().squared().sqrt().min(Formula::mm(1.))
                * (Formula::degrees(30.).sin()
                    + Formula::degrees(45.).cos()
                    + Formula::degrees(60.).tan()),
            (width() / Formula::mm(7.)).floor() - (width() / Formula::mm(3.)).ceil(),
            Formula::mm(0.1 + 0.2),
            Formula::mm(-5.0),
            (-width()).abs().maximum(Formula::mm(2.)).squared(),
            -Formula::mm(5.0),
            -Formula::mm(-0.0),
            Formula::number(1e-300) * 1e300,
            width() - (Formula::degrees(1.5) - width()) / (width() * 3.0),
            (width() - Formula::degrees(1.5)) - width() / width() * 3.0,
            Formula::fixed(Quantity::new(1.0 / 3.0, force)),
        ];
        for own in all {
            let found = back(&own);
            assert_eq!(found, own);
            // `==` takes 0 for -0, and the text does not
            assert_eq!(found.to_string(), own.to_string());
        }
    }

    #[test]
    fn lists_that_are_no_formula_are_refused() {
        let read = |text: &str| {
            json::read::<FormulaText>(text.as_bytes())
                .unwrap()
                .formula()
        };
        assert_eq!(read("[]"), Err(FormulaTextError::Loose));
        assert_eq!(read(r#"["plus"]"#), Err(FormulaTextError::Loose));
        let two = r#"[{"parameter":"a"},{"parameter":"b"}]"#;
        assert_eq!(read(two), Err(FormulaTextError::Loose));
        let odd = r#"[{"value":{"amount":1.0,"length":13}}]"#;
        assert_eq!(read(odd), Err(FormulaTextError::Powers));
        let deep = format!(r#"[{{"parameter":"a"}}{}]"#, r#","negative""#.repeat(300));
        assert_eq!(read(&deep), Err(FormulaTextError::TooDeep));
        let steps = (0..300).fold(Formula::mm(0.0), |all, _| all + Formula::mm(1.0));
        assert_eq!(FormulaText::of(&steps), Err(FormulaTextError::TooDeep));
    }
}
