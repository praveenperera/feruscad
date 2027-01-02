//! Which relations between the points of a sketch of the source its file holds

use std::collections::BTreeMap;

use feruscad_files::parametric::{Key, Origin, PlannedRule};

use crate::{Outcome, Transfer};

/// The relations that steps of a file were written from, by the step of the source
#[derive(Default)]
pub(super) struct Kept(BTreeMap<Key, Vec<PlannedRule>>);

impl Kept {
    pub fn keep<'a>(&mut self, step: &Key, rules: impl IntoIterator<Item = &'a PlannedRule>) {
        let own = self.0.entry(step.clone()).or_default();
        own.extend(rules.into_iter().cloned());
    }

    pub fn fate(&self, step: &Key, rule: &PlannedRule) -> Fate {
        let is_kept = self.0.get(step).is_some_and(|own| own.contains(rule));
        if is_kept { Fate::Kept } else { Fate::Unread }
    }
}

/// What became of a relation between points
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// The file holds it
    Kept,
    /// Its step is a part of a stored block
    Stored,
    /// The file takes only some places from the sketch, which do not follow from it
    Unread,
}

/// A relation between points of a sketch of the source
pub(in super::super) struct Relation {
    pub(super) step: Key,
    pub(super) origin: Origin,
    pub(super) fate: Fate,
}

impl Relation {
    /// The evidence about all relations of a part in their order
    pub fn transfers(all: &[Self]) -> impl Iterator<Item = Transfer> {
        let numbered = all.iter().zip(1..);
        numbered.map(|(own, number): (_, usize)| own.transfer(number))
    }

    fn transfer(&self, number: usize) -> Transfer {
        let (outcome, reason) = match self.fate {
            Fate::Kept => (Outcome::Translated, "sketch_relation"),
            Fate::Stored => (Outcome::Invalidated, "fixed_sketch"),
            Fate::Unread => (Outcome::Unsupported, "sketch_relation_not_kept"),
        };
        let item = format!("{}/{number}", self.step);
        let own = super::super::evidence(&item, "constraint", self.origin.into(), outcome, reason);
        match self.fate {
            Fate::Kept | Fate::Stored => own,
            Fate::Unread => own.detail(
                "The file takes only the places that it needs from this sketch, and none of them follows from this relation",
            ),
        }
    }
}
