//! Formulas as a flat list, which gives the very same formula back

use std::fmt;

use feruscad_files::parametric::Formula;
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
    /// `feruscad-files` shows its formulas in another way than this version reads
    #[error("this version cannot take a formula apart: {0}")]
    Unknown(String),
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
        let shown = format!("{formula:?}");
        let mut look = Look(&shown);
        let mut tokens = Vec::new();
        look.take("Formula(")?;
        look.term(&mut tokens, 0)?;
        look.take(")")?;
        if look.0.is_empty() {
            Ok(Self(tokens))
        } else {
            Err(look.unknown())
        }
    }

    pub(super) fn formula(&self) -> Result<Formula, FormulaTextError> {
        // what is worked out so far, each with how many steps it has inside of each other
        let mut known: Vec<(Formula, usize)> = Vec::new();
        for token in &self.0 {
            let made = match token {
                Token::Value(own) => (Formula::fixed(own.quantity()?), 1),
                Token::Parameter(own) => (Formula::of(&own.0), 1),
                Token::Negative => {
                    let (own, deep) = known.pop().ok_or(FormulaTextError::Loose)?;
                    (-own, deep + 1)
                }
                Token::Plus | Token::Minus | Token::Times | Token::Over => {
                    let (b, below) = known.pop().ok_or(FormulaTextError::Loose)?;
                    let (a, above) = known.pop().ok_or(FormulaTextError::Loose)?;
                    let made = match token {
                        Token::Plus => a + b,
                        Token::Minus => a - b,
                        Token::Times => a * b,
                        _ => a / b,
                    };
                    (made, above.max(below) + 1)
                }
            };
            if made.1 > MOST_DEEP {
                return Err(FormulaTextError::TooDeep);
            }
            known.push(made);
        }
        match (known.pop(), known.pop()) {
            (Some((own, _)), None) => Ok(own),
            _ => Err(FormulaTextError::Loose),
        }
    }
}

/// What is left of the look of a formula for a programmer
///
/// A [`Formula`] shows its steps nowhere else, and its text for people writes `-5mm` for a number
/// below zero and for the turned sign of `5mm`. A wrong guess here cannot get into a file, as every
/// model is read back and compared before anybody can save it
struct Look<'a>(&'a str);

impl<'a> Look<'a> {
    fn unknown(&self) -> FormulaTextError {
        FormulaTextError::Unknown(self.0.chars().take(40).collect())
    }

    fn skips(&mut self, text: &str) -> bool {
        let rest = self.0.strip_prefix(text);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn take(&mut self, text: &str) -> Result<(), FormulaTextError> {
        if self.skips(text) {
            Ok(())
        } else {
            Err(self.unknown())
        }
    }

    fn until(&mut self, end: &str) -> Result<&'a str, FormulaTextError> {
        let (own, rest) = self.0.split_once(end).ok_or_else(|| self.unknown())?;
        self.0 = rest;
        Ok(own)
    }

    fn number<T: std::str::FromStr<Err: fmt::Display>>(
        &mut self,
        end: &str,
    ) -> Result<T, FormulaTextError> {
        let text = self.until(end)?;
        text.parse()
            .map_err(|e| FormulaTextError::Unknown(format!("{text}: {e}")))
    }

    fn term(&mut self, tokens: &mut Vec<Token>, deep: usize) -> Result<(), FormulaTextError> {
        if deep >= MOST_DEEP {
            return Err(FormulaTextError::TooDeep);
        }
        if self.skips("Value(Quantity { value: ") {
            let amount = Number(self.number(", dimension: Dimension { length: ")?);
            tokens.push(Token::Value(Amount {
                amount,
                length: self.number(", mass: ")?,
                mass: self.number(", time: ")?,
                time: self.number(", temperature: ")?,
                temperature: self.number(", angle: ")?,
                angle: self.number(" } })")?,
            }));
        } else if self.skips("Parameter(Key(\"") {
            tokens.push(Token::Parameter(Name(self.number("\"))")?)));
        } else if self.skips("Negative(") {
            self.term(tokens, deep + 1)?;
            self.take(")")?;
            tokens.push(Token::Negative);
        } else {
            self.take("Both(")?;
            self.term(tokens, deep + 1)?;
            self.take(", ")?;
            let sign = match self.until(", ")? {
                "Plus" => Token::Plus,
                "Minus" => Token::Minus,
                "Times" => Token::Times,
                "Over" => Token::Over,
                other => return Err(FormulaTextError::Unknown(other.into())),
            };
            self.term(tokens, deep + 1)?;
            self.take(")")?;
            tokens.push(sign);
        }
        Ok(())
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
            Formula::mm(0.1 + 0.2),
            Formula::mm(-5.0),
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
