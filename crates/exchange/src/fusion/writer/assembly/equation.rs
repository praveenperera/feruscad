//! Computes sizes from the equations that a file has for them

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, bail, ensure};

use super::super::formula::{Extreme, Formula, Function, Kind, Sign};
use super::super::recipe::{NamedSize, Recipe, SizeId};
use super::super::structure::assembly::with_names;
use super::super::structure::parameter::Parameter;
use super::{CM, Component};

/// How far a value in a file may be from the one that its equation gives
const SPECK: f64 = 1e-9;

/// The sizes of a file, computed from their equations
pub(super) struct Sizes<'a> {
    recipe: Recipe,
    ids: BTreeMap<String, SizeId>,
    parameters: BTreeMap<&'a str, &'a Parameter>,
}

impl<'a> Sizes<'a> {
    /// Computes all sizes, with another value in mm, degrees or ones for some of them
    pub fn read(all: &'a [Parameter], edits: &BTreeMap<String, f64>) -> Result<Self> {
        let mut sizes = Self {
            recipe: Recipe::replay(),
            ids: BTreeMap::new(),
            parameters: BTreeMap::new(),
        };
        let mut left: Vec<&Parameter> = all.iter().collect();
        while !left.is_empty() {
            let before = left.len();
            let mut later = Vec::new();
            for size in left {
                let edit = edits.get(&size.name.to_ascii_lowercase());
                if edit.is_some() || sizes.has_all(&size.equation) {
                    sizes.add(size, edit.copied())?;
                } else {
                    later.push(size);
                }
            }
            left = later;
            if let Some(stuck) = left.first().filter(|_| left.len() == before) {
                bail!("{} has the equation {}", stuck.name, stuck.equation);
            }
        }
        Ok(sizes)
    }

    fn has_all(&self, equation: &str) -> bool {
        Parser::new(equation, &self.ids).formula().is_ok()
    }

    fn add(&mut self, size: &'a Parameter, edit: Option<f64>) -> Result<()> {
        let kind = match size.unit.as_str() {
            "mm" => Kind::Length,
            "deg" => Kind::Angle,
            "" => Kind::Number,
            other => bail!("{} is in {other}", size.name),
        };
        let formula = if let Some(value) = edit {
            amount(value, kind)?
        } else {
            Parser::new(&size.equation, &self.ids).formula()?
        };
        // names of steps are none that a person may give
        let own = format!("s{}", self.ids.len());
        let id = self.recipe.add_size(&own, formula)?;
        let found = self.recipe.named(id);
        ensure!(
            found.kind() == kind,
            "{} is computed as {}, which counts something else",
            size.name,
            size.equation
        );
        let old = self.ids.insert(size.name.to_ascii_lowercase(), id);
        ensure!(old.is_none(), "{} is there twice", size.name);
        self.parameters.insert(&size.name, size);
        Ok(())
    }

    fn named(&self, name: &str) -> Result<&NamedSize> {
        let id = self.ids.get(&name.to_ascii_lowercase());
        let id = id.ok_or_eyre(format!("the file has no size {name}"))?;
        Ok(self.recipe.named(*id))
    }

    /// The value of a size in mm, degrees or ones
    pub fn value(&self, name: &str) -> Result<f64> {
        Ok(self.named(name)?.value())
    }

    /// Compares the original recipe and the file in the same space of size IDs.
    /// A step may have its own alias for a shared size. The recipe still names the shared
    /// definition. Local sizes and their references use the final names from the join.
    pub fn check_component(&self, component: &Component, recipe: &Recipe) -> Result<()> {
        for (id, size) in recipe.sizes() {
            let name = component.name_of(size.name());
            let found = self.named(name)?;
            ensure!(
                found.kind() == size.kind(),
                "{name} counts {:?} instead of {:?}",
                found.kind(),
                size.kind()
            );
            self.check_equation(component, name, &recipe.equation(id))?;
        }
        Ok(())
    }

    /// Compare dependencies in the same space of IDs as the parsed archive.
    pub fn check_equation(&self, component: &Component, name: &str, source: &str) -> Result<()> {
        let wanted = with_names(source, &component.renamed);
        let formula = Parser::new(&wanted, &self.ids).formula()?;
        ensure!(
            self.named(name)?.formula() == &formula,
            "{name} is computed as {} instead of {wanted}",
            self.equation(name)?
        );
        Ok(())
    }

    /// The parameter whose equation was parsed for this exact file name
    pub fn parameter(&self, name: &str) -> Result<&Parameter> {
        self.parameters
            .get(name)
            .copied()
            .ok_or_eyre(format!("the file has no size {name}"))
    }

    /// How the file computes a size
    pub fn equation(&self, name: &str) -> Result<&str> {
        Ok(&self.parameter(name)?.equation)
    }

    /// Checks that the values in the file are those that the equations give
    pub fn check(&self, all: &[Parameter]) -> Result<()> {
        for size in all {
            let wanted = self.value(&size.name)?;
            let value = match size.unit.as_str() {
                "mm" => size.value * CM,
                "deg" => size.value.to_degrees(),
                _ => size.value,
            };
            ensure!(
                is_near(value, wanted),
                "{} is {value} and its equation {} gives {wanted}",
                size.name,
                size.equation
            );
        }
        Ok(())
    }
}

/// Whether two sizes are the same but for rounding
pub(super) fn is_near(a: f64, b: f64) -> bool {
    (a - b).abs() <= SPECK * a.abs().max(1.0)
}

/// A fixed value on either side of 0
pub(super) fn amount(value: f64, kind: Kind) -> Result<Formula> {
    let own = Formula::amount(value.abs(), kind)?;
    Ok(if value < 0.0 { own.negated() } else { own })
}

/// Reads the words that [`Formula::text`] writes
struct Parser<'a> {
    left: &'a str,
    ids: &'a BTreeMap<String, SizeId>,
}

impl<'a> Parser<'a> {
    fn new(text: &'a str, ids: &'a BTreeMap<String, SizeId>) -> Self {
        Self { left: text, ids }
    }

    fn formula(mut self) -> Result<Formula> {
        let all = self.sum()?;
        ensure!(self.next().is_none(), "{} follows a formula", self.left);
        Ok(all)
    }

    fn next(&mut self) -> Option<char> {
        self.left = self.left.trim_start();
        self.left.chars().next()
    }

    fn takes(&mut self, wanted: char) -> bool {
        let is_there = self.next() == Some(wanted);
        if is_there {
            self.left = &self.left[wanted.len_utf8()..];
        }
        is_there
    }

    fn needs(&mut self, wanted: char) -> Result<()> {
        ensure!(self.takes(wanted), "no {wanted} before {}", self.left);
        Ok(())
    }

    fn sum(&mut self) -> Result<Formula> {
        let mut all = self.product()?;
        loop {
            let sign = if self.takes('+') {
                Sign::Plus
            } else if self.takes('-') {
                Sign::Minus
            } else {
                return Ok(all);
            };
            all = all.both(sign, self.product()?);
        }
    }

    fn product(&mut self) -> Result<Formula> {
        let mut all = self.part()?;
        loop {
            let sign = if self.takes('*') {
                Sign::Times
            } else if self.takes('/') {
                Sign::Over
            } else {
                return Ok(all);
            };
            all = all.both(sign, self.part()?);
        }
    }

    fn part(&mut self) -> Result<Formula> {
        if self.takes('-') {
            return Ok(self.part()?.negated());
        }
        if self.takes('(') {
            let all = self.sum()?;
            self.needs(')')?;
            return Ok(all);
        }
        match self.next() {
            Some(first) if first.is_ascii_digit() => self.number(),
            Some(first) if first.is_ascii_alphabetic() => self.named(),
            _ => bail!("no value before {:?}", self.left),
        }
    }

    fn word(&mut self, is_part: impl Fn(char) -> bool) -> &'a str {
        let end = self.left.find(|c| !is_part(c)).unwrap_or(self.left.len());
        let (word, left) = self.left.split_at(end);
        self.left = left;
        word
    }

    fn number(&mut self) -> Result<Formula> {
        let number = self.word(|c| c.is_ascii_digit() || c == '.').parse()?;
        self.next();
        let before = self.left;
        let kind = match self.word(is_of_name) {
            "mm" => Kind::Length,
            "deg" => Kind::Angle,
            _ => {
                self.left = before;
                Kind::Number
            }
        };
        Formula::amount(number, kind)
    }

    fn named(&mut self) -> Result<Formula> {
        let name = self.word(is_of_name);
        if !self.takes('(') {
            let id = self.ids.get(&name.to_ascii_lowercase());
            return Ok(Formula::Size(*id.ok_or_eyre(format!("no size {name}"))?));
        }
        let first = self.sum()?;
        let all = match name {
            "min" | "max" => {
                self.needs(';')?;
                let which = if name == "min" {
                    Extreme::Least
                } else {
                    Extreme::Most
                };
                first.or(which, self.sum()?)
            }
            _ => first.through(match name {
                "sin" => Function::Sin,
                "cos" => Function::Cos,
                "tan" => Function::Tan,
                "atan" => Function::Atan,
                "sqrt" => Function::Sqrt,
                "abs" => Function::Abs,
                "floor" => Function::Floor,
                other => bail!("no function {other}"),
            }),
        };
        self.needs(')')?;
        Ok(all)
    }
}

fn is_of_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a formula of `wide` = 7 mm and `many` = 3 and gives its value
    fn value(text: &str) -> Result<f64> {
        let mut recipe = Recipe::replay();
        let wide = recipe.add_size("wide", Formula::amount(7.0, Kind::Length)?)?;
        let many = recipe.add_size("many", Formula::amount(3.0, Kind::Number)?)?;
        let ids = BTreeMap::from([("wide".to_owned(), wide), ("many".to_owned(), many)]);
        let own = Parser::new(text, &ids).formula()?;
        ensure!(
            recipe.words(&own) == text,
            "{text} became {}",
            recipe.words(&own)
        );
        let id = recipe.add_size("result", own)?;
        Ok(recipe.named(id).value())
    }

    #[test]
    fn equations_are_read_as_they_were_written() -> Result<()> {
        for (text, wanted) in [
            ("wide", 7.0),
            ("-wide / 2", -3.5),
            ("wide - (1.5 mm - wide)", 12.5),
            ("wide * -many", -21.0),
            ("-(wide + 1 mm) * many", -24.0),
            ("wide / (many / 6)", 14.0),
            ("wide / many / 2", 7.0 / 6.0),
            ("min(wide; 5 mm) + max(1 mm; wide)", 12.0),
            ("sqrt(many + 1) * floor(2.5) * wide", 28.0),
            ("360 deg / many", 120.0),
            ("abs(-30 deg) + atan(1)", 75.0),
        ] {
            let found = value(text)?;
            ensure!((found - wanted).abs() < 1e-9, "{text} is {found}");
        }
        Ok(())
    }

    #[test]
    fn broken_equations_are_refused() {
        for text in [
            "",
            "wide +",
            "(wide",
            "wide many",
            "nobody",
            "min(wide)",
            "5 kg",
            "log(many)",
        ] {
            assert!(value(text).is_err(), "{text}");
        }
    }
}
