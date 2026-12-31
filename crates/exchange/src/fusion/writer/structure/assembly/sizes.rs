//! The sizes of a part beside those of the whole design
//!
//! All components share one list of sizes. A part that was written alone has its own copy of the
//! sizes that the model shares, which goes away here. Everything else gets a name that is free

use std::collections::{BTreeMap, BTreeSet};

use eyre::Result;

use super::super::names::Taken;
use super::super::parameter::{self, Parameter};
use super::super::segment::Segment;
use super::ComponentSizes;
use super::layout::Design;
use super::renumber::Shift;

/// How far two values may be apart that come from the same equation
const SPECK: f64 = 1e-9;

/// The most characters of an equation. The format library reads no more than 256
const MOST_WORDS: usize = 240;

/// A parameter kept from a checked part, after choosing its name or shared driver.
/// The equation still uses the part's names until verification applies the final renames.
#[derive(Clone, Debug)]
pub struct Binding {
    pub name: String,
    pub equation: String,
    pub unit: String,
    pub role: String,
    pub owner: Option<u64>,
    /// References back to the step and parameter in the grafted owner
    pub owner_links: Vec<u64>,
    pub ordinal: u32,
}

/// What becomes of the sizes of a part
#[derive(Clone, Debug, Default)]
pub struct Joined {
    /// Sizes that the design has already
    pub shared: BTreeSet<u64>,
    /// The other ones in their order, with their place in the list of the design
    pub own: BTreeMap<u64, Binding>,
    /// The new names of sizes by their old ones in lowercase
    pub renamed: BTreeMap<String, String>,
}

/// The sizes and the records that use them in one component.
#[derive(Clone, Debug, Default)]
pub struct Dimensions {
    pub parameters: BTreeMap<u64, Binding>,
    pub links: BTreeMap<u64, Vec<u64>>,
}

/// Intermediate records between a step and its dimension owners.
const INPUTS: &[&str] = &[
    "sketch-container",
    "distance",
    "angle",
    "radius",
    "frame",
    "spread",
    "fillet-set",
    "chamfer-set",
];

/// Owners occur directly on steps and indirectly in dimension frames and feature inputs.
/// Keep the order of the references within each record, including repeated uses.
pub fn dimension_links(design: &Design, id: u64) -> Result<Vec<u64>> {
    let mut links = Vec::new();
    for target in design.read(id)?.names() {
        let kind = design.name(target)?;
        if matches!(kind, "owner" | "count-owner") || INPUTS.contains(&kind) {
            links.push(target);
        }
    }
    Ok(links)
}

impl Joined {
    /// Parameter and owner numbers move together when the component is grafted.
    pub fn shifted(self, by: Shift, design: &Design, steps: &[u64]) -> Result<ComponentSizes> {
        let mut links = BTreeMap::new();
        let mut pending = steps.to_vec();
        while let Some(id) = pending.pop() {
            if links.contains_key(&by.record(id)) {
                continue;
            }
            let inputs = dimension_links(design, id)?;
            for &input in &inputs {
                if INPUTS.contains(&design.name(input)?) {
                    pending.push(input);
                }
            }
            links.insert(
                by.record(id),
                inputs.into_iter().map(|id| by.record(id)).collect(),
            );
        }
        let mut parameters = BTreeMap::new();
        for (id, mut size) in self.own {
            if let Some(owner) = size.owner {
                // All references of both owner layouts stay within the component.
                let own = design.read(owner)?;
                size.owner_links = own.names().map(|id| by.record(id)).collect();
                size.owner = Some(by.record(owner));
            }
            parameters.insert(by.record(id), size);
        }
        Ok(ComponentSizes {
            renamed: self.renamed,
            dimensions: Dimensions { parameters, links },
        })
    }
}

/// Renames the sizes of a part so that they fit beside those of a design, whose last place is `last`.
/// `model` are the sizes that all parts share
pub fn join(
    model: &[(u64, Parameter)],
    taken: &mut Taken,
    (name, part): (&str, &mut Segment),
    last: u32,
) -> Result<Joined> {
    let key = |p: &Parameter| p.name.to_ascii_lowercase();
    let shared: BTreeMap<String, &Parameter> = model.iter().map(|(_, p)| (key(p), p)).collect();
    let mut sizes = parameter::all(part)?;
    sizes.sort_by_key(|(_, p)| p.ordinal);

    let mut joined = Joined::default();
    let mut ordinal = last;
    for (id, size) in &mut sizes {
        let old = key(size);
        let same = shared.get(&old).filter(|own| {
            own.equation == size.equation
                // the same words can name other sizes of the part
                && with_names(&size.equation, &joined.renamed) == size.equation
                && own.unit == size.unit
                && (own.value - size.value).abs() <= SPECK * own.value.abs().max(1.0)
        });
        if same.is_some() && size.owner.is_none() {
            joined.shared.insert(*id);
            continue;
        }
        ordinal += 1;
        size.ordinal = ordinal;
        if let Some(own) = same {
            // equations go on to use the size of the design, and so does this step
            size.equation.clone_from(&own.name);
            size.name = taken.next(ordinal);
            continue;
        }
        let new = free(taken, name, &size.name, ordinal);
        joined.renamed.insert(old, new.clone());
        size.name = new;
    }
    shorten(&mut joined, taken, &mut sizes);
    for (id, mut size) in sizes {
        if joined.shared.contains(&id) {
            continue;
        }
        let equation = with_names(&size.equation, &joined.renamed);
        let original = std::mem::replace(&mut size.equation, equation);
        part.get_mut(id)?.body = size.encode()?;
        joined.own.insert(
            id,
            Binding {
                name: size.name,
                equation: original,
                unit: size.unit,
                role: size.role,
                owner: size.owner,
                owner_links: Vec::new(),
                ordinal: size.ordinal,
            },
        );
    }
    Ok(joined)
}

/// Gives short names to sizes whose new names make an equation too long
fn shorten(joined: &mut Joined, taken: &mut Taken, sizes: &mut [(u64, Parameter)]) {
    let mut long = BTreeSet::new();
    for (_, size) in sizes.iter() {
        if with_names(&size.equation, &joined.renamed).len() > MOST_WORDS {
            let used = words(&size.equation).map(str::to_ascii_lowercase);
            long.extend(used.filter_map(|old| joined.renamed.get(&old).cloned()));
        }
    }
    for (_, size) in sizes.iter_mut().filter(|own| long.contains(&own.1.name)) {
        let further = (2..).map(|number| format!("s{}_{number}", size.ordinal));
        let mut all = std::iter::once(format!("s{}", size.ordinal)).chain(further);
        let Some(short) = all.find(|name| taken.claim(name)) else {
            continue;
        };
        let mut old = joined.renamed.values_mut();
        if let Some(name) = old.find(|name| **name == size.name) {
            name.clone_from(&short);
        }
        size.name = short;
    }
}

/// A free name for a size of a part. It starts with the name of the part, so that it does not depend
/// on which other parts have a size like it
fn free(taken: &mut Taken, part: &str, name: &str, ordinal: u32) -> String {
    if name.starts_with('d') && name[1..].bytes().all(|byte| byte.is_ascii_digit()) {
        return taken.next(ordinal);
    }
    let longer = format!("{part}_{name}");
    let further = (2..).map(|number| format!("{longer}_{number}"));
    let mut all = std::iter::once(longer.clone()).chain(further);
    all.find(|name| taken.claim(name)).unwrap_or(longer)
}

/// The names and numbers of an equation and what stands between them
fn words(equation: &str) -> impl Iterator<Item = &str> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut left = equation;
    std::iter::from_fn(move || {
        let same = is_word(left.chars().next()?);
        let end = left.find(|c| is_word(c) != same).unwrap_or(left.len());
        let (word, rest) = left.split_at(end);
        left = rest;
        Some(word)
    })
}

/// An equation with other names for some sizes. Case makes no difference
pub fn with_names(equation: &str, names: &BTreeMap<String, String>) -> String {
    let new = |word: &str| names.get(&word.to_ascii_lowercase()).cloned();
    words(equation)
        .map(|word| new(word).unwrap_or_else(|| word.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_names_change_and_nothing_else() {
        let names = [("a", "b_a"), ("wide", "w")];
        let names = names.map(|(old, new)| (old.to_owned(), new.to_owned()));
        let names = BTreeMap::from(names);
        for (old, new) in [
            ("a + ab * 2 mm", "b_a + ab * 2 mm"),
            ("min(Wide; a_1) / (-a)", "min(w; a_1) / (-b_a)"),
            ("", ""),
        ] {
            assert_eq!(with_names(old, &names), new);
        }
    }
}
