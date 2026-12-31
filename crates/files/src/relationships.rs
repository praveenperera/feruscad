//! Relationships omitted from a native assembly, independent of its file format.

use crate::parametric::Key;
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
    /// An occurrence the designer holds still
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

impl crate::parametric::Rebuilt {
    /// Occurrences connected to an authored hold through the surviving mate records.
    pub fn reached_from_holds<'a>(
        &self,
        kept: impl IntoIterator<Item = &'a Key>,
    ) -> std::collections::BTreeSet<Key> {
        use std::collections::{BTreeMap, BTreeSet};
        let kept: BTreeSet<_> = kept.into_iter().collect();
        let mut edges = BTreeMap::new();
        for mate in self
            .model()
            .mates()
            .iter()
            .filter(|m| kept.contains(&m.name))
        {
            let (a, b) = (&mate.stays.of, &mate.moves.of);
            edges.entry(a).or_insert_with(Vec::new).push(b);
            edges.entry(b).or_insert_with(Vec::new).push(a);
        }
        let mut pending: Vec<_> = self
            .model()
            .occurrences()
            .iter()
            .filter(|p| p.is_held)
            .map(|p| &p.name)
            .collect();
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
}
