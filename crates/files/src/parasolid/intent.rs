//! Output is unverified by a licensed Parasolid kernel
//!
//! What of a design a file keeps, what it has in another form, and what it loses
//!
//! A file holds shapes, looks and places. Nothing in it says why a shape is the way it is, so a
//! program that opens it can only guess at features. No guess is made here

use std::collections::BTreeMap;

/// Something of the design that the file has as it was
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kept {
    /// Separate bodies, one for all copies
    Bodies,
    /// Faces with the same surface
    Faces,
    /// Colors of faces
    FaceColors,
    /// Names of parts and groups
    PartNames,
    /// Copies and groups with their own places
    Instances,
    /// Names of copies that differ from the name of their part
    InstanceNames,
}

/// Something that the file says in another way. The shape and the place stay the same
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Changed {
    /// Faces that are in the file only because another one had to be cut
    FacesFromCuts,
    /// Edges that are in the file only because a face or another edge had to be cut
    EdgesFromCuts,
    /// Hyperbolas and parabolas, which are exact splines in the file
    ConicsAsSplines,
    /// Parts of several bodies, which are groups in the file
    PartsAsGroups,
}

/// Something of the design that the format could have in some way, but the file has not
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lost {
    /// Names of faces, which other features of the design can refer to
    FaceNames,
    /// Groups without a body in them, which have no form in the file
    EmptyGroups,
}

/// What no export has, whatever the design is. The export never sees it, so it cannot
/// count it
pub const NEVER: [&str; 5] = [
    "features and their order",
    "parameters, equations and what depends on them",
    "sketches and their constraints",
    "mates between parts",
    "requirements, tolerances, materials and notes",
];

/// Why no check of the design counts for the file, and none of the file for a later one
pub const CHECKS: &str = "no check of the design is carried over. The checks here are of these exact files, so any edit or new export needs all of them again";

/// The full account of one export
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    kept: BTreeMap<Kept, usize>,
    changed: BTreeMap<Changed, usize>,
    lost: BTreeMap<Lost, usize>,
}

impl Intent {
    /// How many of a kind the file has as they were
    pub fn kept(&self, what: Kept) -> usize {
        self.kept.get(&what).copied().unwrap_or(0)
    }

    /// How many of a kind the file has in another form
    pub fn changed(&self, what: Changed) -> usize {
        self.changed.get(&what).copied().unwrap_or(0)
    }

    /// How many of a kind are gone
    pub fn lost(&self, what: Lost) -> usize {
        self.lost.get(&what).copied().unwrap_or(0)
    }

    pub(crate) fn keep(&mut self, what: Kept, count: usize) {
        add(&mut self.kept, what, count);
    }

    pub(crate) fn change(&mut self, what: Changed, count: usize) {
        add(&mut self.changed, what, count);
    }

    pub(crate) fn lose(&mut self, what: Lost, count: usize) {
        add(&mut self.lost, what, count);
    }

    /// Adds the account of another part of the same file
    pub(crate) fn merge(&mut self, other: Self) {
        for (what, count) in other.kept {
            self.keep(what, count);
        }
        for (what, count) in other.changed {
            self.change(what, count);
        }
        for (what, count) in other.lost {
            self.lose(what, count);
        }
    }
}

fn add<K: Ord>(all: &mut BTreeMap<K, usize>, what: K, count: usize) {
    if count > 0 {
        *all.entry(what).or_default() += count;
    }
}
