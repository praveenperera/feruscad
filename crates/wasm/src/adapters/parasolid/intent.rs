//! What of a part a file keeps, and what it has in another form
//!
//! A file holds shapes, looks and places. Nothing in it says why a shape is the way it is, so a
//! program that opens it can only guess at features. No guess is made here

use std::collections::BTreeMap;

/// Something of the part that the file has as it was
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kept {
    /// Separate bodies, one for all copies
    Bodies,
    /// Faces with the same surface
    Faces,
    /// Colors of faces
    FaceColors,
}

/// Something that the file says in another way, with the exact shape
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Changed {
    /// Faces that are in the file only because another one had to be cut
    FacesFromCuts,
    /// Edges that are in the file only because a face or another edge had to be cut
    EdgesFromCuts,
    /// Hyperbolas and parabolas, which are exact splines in the file
    ConicsAsSplines,
    /// Parts of several bodies, which are groups in the file
    PartsAsGroups,
}

/// The full account of one part
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Intent {
    kept: BTreeMap<Kept, usize>,
    changed: BTreeMap<Changed, usize>,
}

impl Intent {
    /// How many of a kind the file has as they were
    pub fn kept(&self, what: Kept) -> usize {
        self.kept.get(&what).copied().unwrap_or(0)
    }

    /// The kinds that the file has in another form, with how many of each
    pub fn changes(&self) -> impl Iterator<Item = (Changed, usize)> {
        self.changed.iter().map(|(&what, &count)| (what, count))
    }

    pub fn keep(&mut self, what: Kept, count: usize) {
        add(&mut self.kept, what, count);
    }

    pub fn change(&mut self, what: Changed, count: usize) {
        add(&mut self.changed, what, count);
    }

    /// Adds the account of another body of the same part
    pub fn merge(&mut self, other: Self) {
        for (what, count) in other.kept {
            self.keep(what, count);
        }
        for (what, count) in other.changed {
            self.change(what, count);
        }
    }
}

fn add<K: Ord>(all: &mut BTreeMap<K, usize>, what: K, count: usize) {
    if count > 0 {
        *all.entry(what).or_default() += count;
    }
}
