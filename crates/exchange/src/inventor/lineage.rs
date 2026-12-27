//! What a type table says about each class: its number and the classes it is built on
//!
//! Section 4 of the metadata lists every class of a segment, and section 5 lists the direct bases of each. Both are
//! facts about the classes, not about one file: in the cleared control part, each of its 607 classes has the same
//! number and the same bases wherever it appears

use std::{collections::HashMap, sync::LazyLock};

use super::bytes::{Id, Writer};

/// What the control part shows about one class
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lineage {
    /// First number of the type entry, which looks like a version of the class
    pub revision: u16,
    /// Direct bases in stored order
    pub bases: Vec<Id>,
}

/// Whether the control part has a class at all
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// It does, and this is what it says
    Measured(&'static Lineage),
    /// It does not, so neither the number nor the bases are known
    Unmeasured,
}

static CLASSES: LazyLock<HashMap<Id, Lineage>> = LazyLock::new(|| {
    include_str!("lineage.tsv")
        .lines()
        .map(|line| {
            let mut fields = line.split('\t');
            let mut next = || fields.next().expect("class and revision are required");
            let (class, revision, bases) =
                (Id::hex(next()), next(), fields.next().unwrap_or_default());
            let revision = revision.parse().expect("the second field is a number");
            let bases = bases.split_ascii_whitespace().map(Id::hex).collect();
            (class, Lineage { revision, bases })
        })
        .collect()
});

/// What is known of a class
pub fn of(class: Id) -> Evidence {
    CLASSES
        .get(&class)
        .map_or(Evidence::Unmeasured, Evidence::Measured)
}

/// One entry of section 4 with its bases as places in the same table
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The class
    pub class: Id,
    /// Its number, or zero if nobody measured it
    pub revision: u16,
    /// Places of its direct bases
    pub bases: Vec<usize>,
}

/// The classes of a segment with everything they are built on
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Classes of records first, then the bases that no record has
    pub entries: Vec<Entry>,
    /// Section 5 as it is stored
    pub section: Vec<u16>,
}

impl Table {
    /// Lists the classes of a segment, each once and in the order of their first record
    pub fn of(used: &[Id]) -> Self {
        let mut table = Self::default();
        for class in used {
            table.place(*class);
        }
        let mut listed = vec![];
        for at in 0..used.len() {
            table.list(at, &mut listed);
        }
        table
    }

    fn place(&mut self, class: Id) -> usize {
        let known = self.entries.iter().position(|entry| entry.class == class);
        known.unwrap_or_else(|| {
            self.entries.push(Entry {
                class,
                revision: 0,
                bases: vec![],
            });
            self.entries.len() - 1
        })
    }

    /// Lists a class after its bases
    fn list(&mut self, at: usize, listed: &mut Vec<usize>) {
        if listed.contains(&at) {
            return;
        }
        listed.push(at);
        if let Evidence::Measured(lineage) = of(self.entries[at].class) {
            let bases: Vec<_> = lineage.bases.iter().map(|base| self.place(*base)).collect();
            for base in &bases {
                self.list(*base, listed);
            }
            self.entries[at].revision = lineage.revision;
            self.entries[at].bases = bases;
        }
        self.section.push(at as u16);
        let bases = self.entries[at].bases.iter().map(|base| *base as u16);
        self.section.extend(bases);
    }

    /// Section 5: its first two words stand where other sections have a count
    pub fn discriminator_and_payload(&self) -> (u32, Vec<u8>) {
        let mut w = Writer::default();
        for word in &self.section {
            w.u16(*word);
        }
        let mut bytes = w.into_bytes();
        bytes.resize(bytes.len().max(4), 0);
        let payload = bytes.split_off(4);
        (
            u32::from_le_bytes(bytes.try_into().expect("four bytes")),
            payload,
        )
    }
}
