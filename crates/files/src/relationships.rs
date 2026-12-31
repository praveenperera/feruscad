//! Assembly connectivity and lost relationships shared by the native formats.

use crate::parametric::{Key, ParametricModel, PlannedMate};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A relationship that the document lacks
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipLoss {
    /// What the model asks for
    pub of: RelationshipSource,
    /// Why the target cannot keep it
    pub why: String,
}

/// What a relationship of a model comes from
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelationshipSource {
    /// An occurrence the solver holds still
    Held(Key),
    /// A mate
    Mate(Key),
    /// The formulas for the place of an occurrence
    Placement(Key),
}

impl fmt::Display for RelationshipSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Held(name) => write!(f, "held {name}"),
            Self::Mate(name) => write!(f, "mate {name}"),
            Self::Placement(name) => write!(f, "place of {name}"),
        }
    }
}

impl fmt::Display for RelationshipLoss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.of, self.why)
    }
}

impl ParametricModel {
    /// The solver holds explicit anchors. In a mated assembly it also holds
    /// occurrences that no original mate moves.
    /// Losing a mate on export must never create a new anchor.
    pub fn stationary(&self) -> BTreeSet<&Key> {
        let moved: BTreeSet<_> = self.mates().iter().map(|m| &m.moves.of).collect();
        self.occurrences()
            .iter()
            .filter(|p| p.is_held || (!self.mates().is_empty() && !moved.contains(&p.name)))
            .map(|p| &p.name)
            .collect()
    }

    /// A changed or missing mate affects its entire moving group. Two groups
    /// joined only through a stationary occurrence remain independent.
    pub(crate) fn displaced_by(&self, changed: &BTreeSet<Key>) -> BTreeSet<Key> {
        if changed.is_empty() {
            return BTreeSet::new();
        }
        let stationary = self.stationary();
        let affected = self
            .mates()
            .iter()
            .filter(|m| changed.contains(&m.name))
            .flat_map(|m| [&m.stays.of, &m.moves.of])
            .filter(|name| !stationary.contains(*name));
        let links = self
            .mates()
            .iter()
            .filter(|m| !stationary.contains(&m.stays.of) && !stationary.contains(&m.moves.of));
        connected(affected, links)
    }
}

impl crate::parametric::Rebuilt {
    /// Occurrences connected to a stationary occurrence through the surviving mate records.
    pub fn reached_from_holds<'a>(&self, kept: impl IntoIterator<Item = &'a Key>) -> BTreeSet<Key> {
        let kept: BTreeSet<_> = kept.into_iter().collect();
        let links = self
            .model()
            .mates()
            .iter()
            .filter(|m| kept.contains(&m.name));
        connected(self.model().stationary(), links)
    }
}

fn connected<'a>(
    start: impl IntoIterator<Item = &'a Key>,
    mates: impl IntoIterator<Item = &'a PlannedMate>,
) -> BTreeSet<Key> {
    let mut edges = BTreeMap::new();
    for mate in mates {
        let (a, b) = (&mate.stays.of, &mate.moves.of);
        edges.entry(a).or_insert_with(Vec::new).push(b);
        edges.entry(b).or_insert_with(Vec::new).push(a);
    }
    let mut pending: Vec<_> = start.into_iter().collect();
    let mut reached = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if reached.insert(name.clone())
            && let Some(next) = edges.get(name)
        {
            pending.extend(next);
        }
    }
    reached
}
