//! Reads the layouts from their text

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, WrapErr, bail, ensure};

use super::{Field, Form, Kind, Layout, Layouts, Place};

const COMMENT: &str = "//";

/// A line that starts with a word, with the indented lines after it
struct Statement {
    line: usize,
    words: Vec<&'static str>,
}

fn statements(text: &'static str) -> Result<Vec<Statement>> {
    let mut all: Vec<Statement> = Vec::new();
    for (line, own) in (1..).zip(text.lines()) {
        let own = own.split_once(COMMENT).map_or(own, |(before, _)| before);
        let words = own.split_whitespace();
        if own.starts_with(' ') {
            let last = all.last_mut();
            let last = last.ok_or_eyre(format!("line {line} continues nothing"))?;
            last.words.extend(words);
        } else if !own.is_empty() {
            all.push(Statement {
                line,
                words: words.collect(),
            });
        }
    }
    Ok(all)
}

/// Splits a word at its brackets
fn tokens(word: &'static str) -> impl Iterator<Item = &'static str> {
    let pieces = word.split_inclusive(['(', ')']);
    let parts = pieces.flat_map(|piece| {
        let (name, bracket) = piece.split_at(piece.trim_end_matches(['(', ')']).len());
        [name, bracket]
    });
    parts.filter(|part| !part.is_empty())
}

impl Place {
    fn parse(word: &str) -> Result<Self> {
        Ok(match word {
            "design" => Self::Design,
            "root" => Self::Root,
            "component" => Self::Component,
            "assembly" => Self::Assembly,
            other => bail!("{other} is no place"),
        })
    }
}

/// The names that fields use
#[derive(Default)]
struct Names {
    kinds: BTreeMap<&'static str, Kind>,
    sets: BTreeMap<&'static str, BTreeSet<Kind>>,
    fields: BTreeMap<&'static str, Vec<Field>>,
}

impl Names {
    fn kinds(&self, word: &str) -> Result<BTreeSet<Kind>> {
        match word.strip_prefix('@') {
            Some(set) => {
                let set = self.sets.get(set);
                Ok(set.ok_or_eyre(format!("no set {word}"))?.clone())
            }
            None => {
                let kind = self.kinds.get(word);
                Ok([*kind.ok_or_eyre(format!("no kind {word}"))?].into())
            }
        }
    }

    fn parse(&self, words: &[&'static str]) -> Result<Vec<Field>> {
        let mut own = Fields {
            names: self,
            tokens: words.iter().copied().flat_map(tokens).collect(),
            next: 0,
        };
        let fields = own.until_end()?;
        ensure!(own.next == own.tokens.len(), "a bracket closes nothing");
        Ok(fields)
    }
}

impl Layouts {
    /// Reads all layouts
    pub(super) fn parse(text: &'static str) -> Result<Self> {
        let statements = statements(text)?;
        let mut own = Self {
            all: Vec::new(),
            kinds: BTreeMap::new(),
        };
        let mut names = Names::default();
        for Statement { line, words } in &statements {
            if let ["kind", name, guid, version, place, ..] = words[..] {
                let kind = Kind(own.all.len());
                let version = version
                    .parse()
                    .wrap_err_with(|| format!("line {line} has no version"))?;
                own.all.push(Layout {
                    name,
                    place: Place::parse(place)?,
                    fields: Vec::new(),
                });
                let is_new = names.kinds.insert(name, kind).is_none()
                    && own.kinds.insert((guid, version), kind).is_none();
                ensure!(is_new, "line {line} has a kind for the second time");
            }
        }
        for Statement { line, words } in &statements {
            let wrong = || format!("line {line} is wrong");
            match words[..] {
                ["set", name, "=", ..] => {
                    let kinds = words[3..].iter().map(|word| names.kinds(word));
                    let kinds = kinds.collect::<Result<Vec<_>>>().wrap_err_with(wrong)?;
                    let kinds = kinds.into_iter().flatten().collect();
                    let old = names.sets.insert(name, kinds);
                    ensure!(old.is_none(), "line {line} has a set for the second time");
                }
                ["def" | "kind", ..] => {}
                _ => bail!("line {line} is no statement"),
            }
        }
        for Statement { line, words } in &statements {
            let wrong = || format!("line {line} is wrong");
            match words[..] {
                ["def", name, "=", ..] => {
                    let fields = names.parse(&words[3..]).wrap_err_with(wrong)?;
                    let old = names.fields.insert(name, fields);
                    ensure!(old.is_none(), "line {line} has fields for the second time");
                }
                ["kind", name, _, _, _, ..] => {
                    let fields = names.parse(&words[5..]).wrap_err_with(wrong)?;
                    let layout = &mut own.all[names.kinds[name].0];
                    ensure!(
                        !fields.is_empty() || layout.place != Place::Component,
                        "line {line} does not tell what a {name} holds"
                    );
                    layout.fields = fields;
                }
                ["set", ..] => {}
                _ => bail!("line {line} is no statement"),
            }
        }
        Ok(own)
    }
}

struct Fields<'a> {
    names: &'a Names,
    tokens: Vec<&'static str>,
    next: usize,
}

impl Fields<'_> {
    fn peek(&self) -> Option<&'static str> {
        self.tokens.get(self.next).copied()
    }

    fn take(&mut self) -> Result<&'static str> {
        let token = self.peek().ok_or_eyre("a field is not complete")?;
        self.next += 1;
        Ok(token)
    }

    /// All fields up to a closing bracket or the end
    fn until_end(&mut self) -> Result<Vec<Field>> {
        let mut all = Vec::new();
        while self.peek().is_some_and(|token| token != ")") {
            all.extend(self.field()?);
        }
        Ok(all)
    }

    fn within<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        ensure!(self.take()? == "(", "a field has nothing in brackets");
        let own = read(self)?;
        ensure!(self.take()? == ")", "a bracket stays open");
        Ok(own)
    }

    fn kinds(&mut self) -> Result<BTreeSet<Kind>> {
        self.within(|own| {
            let mut all = BTreeSet::new();
            while own.peek().is_some_and(|token| token != ")") {
                let word = own.take()?;
                all.extend(own.names.kinds(word)?);
            }
            ensure!(!all.is_empty(), "a field names no kind");
            Ok(all)
        })
    }

    fn by_name(&mut self) -> Result<BTreeMap<&'static str, Vec<Field>>> {
        self.within(|own| {
            let mut all = BTreeMap::new();
            while own.peek().is_some_and(|token| token != ")") {
                let word = own.take()?;
                let (name, form) = word
                    .split_once(':')
                    .ok_or_eyre(format!("{word} has no field"))?;
                let old = all.insert(name, own.form(form)?);
                ensure!(old.is_none(), "{name} is there twice");
            }
            Ok(all)
        })
    }

    /// One field, or all fields that its word stands for
    fn field(&mut self) -> Result<Vec<Field>> {
        let word = self.take()?;
        if let Some(name) = word.strip_prefix(':') {
            let fields = self.names.fields.get(name);
            return Ok(fields.ok_or_eyre(format!("no fields {word}"))?.clone());
        }
        let Some((label, form)) = word.split_once('=') else {
            return self.form(word);
        };
        let mut fields = self.form(form)?;
        let [field] = fields.as_mut_slice() else {
            bail!("{label} is not one field");
        };
        ensure!(field.form.takes_label(), "code cannot ask for {label}");
        field.label = Some(label);
        Ok(fields)
    }

    fn form(&mut self, word: &'static str) -> Result<Vec<Field>> {
        let (word, times) = match word.split_once('*') {
            Some((word, times)) => (word, times.parse()?),
            None => (word, 1),
        };
        let form = match word {
            "flag" => Form::Flag,
            "u8" => Form::Byte,
            "u32" => Form::Word,
            "u64" => Form::Long,
            "f32" => Form::Half,
            "f64" => Form::Real,
            "ascii" => Form::Ascii,
            "text" => Form::Text,
            "own" | "own-or-none" => Form::Own {
                is_optional: word != "own",
            },
            "ref" | "ref?" => Form::Reference {
                to: self.kinds()?,
                is_optional: word != "ref",
            },
            "id" => Form::Number(self.kinds()?),
            "idtext" => Form::NumberText(self.kinds()?),
            "step" => Form::Step,
            "maker" => Form::Maker,
            "across" => Form::Across,
            "header" => Form::Header,
            "n" => Form::Many(self.within(Self::until_end)?),
            "unless" => Form::Unless(self.within(Self::until_end)?),
            "props" => Form::Properties(self.by_name()?),
            "named" => Form::Named(self.by_name()?),
            other => {
                let count = other.strip_prefix('z').and_then(|count| count.parse().ok());
                Form::Zeros(count.ok_or_eyre(format!("{other} is no field"))?)
            }
        };
        Ok(vec![Field { label: None, form }; times])
    }
}

impl Form {
    fn takes_label(&self) -> bool {
        matches!(
            self,
            Self::Reference { .. }
                | Self::Many(_)
                | Self::Word
                | Self::Long
                | Self::Text
                | Self::Across
        )
    }
}

#[cfg(test)]
mod tests;
