//! What the type tables of several files say about the same class

use std::collections::{BTreeMap, BTreeSet};

use color_eyre::eyre::Result;

use crate::{
    bytes::{Id, hex},
    document::Container,
};

/// Counts the classes whose twelve unexplained bytes are the same in every file and segment that has them
#[derive(Debug, Default)]
pub struct Tables {
    seen: BTreeMap<(u8, Id), BTreeSet<String>>,
    heads: BTreeSet<String>,
}

impl Tables {
    /// Adds the tables of one file
    pub fn add(&mut self, file: &[u8]) -> Result<()> {
        for segment in Container::read(file)?.segments()? {
            let version = segment.meta.version().major();
            for entry in &segment.meta.types {
                self.seen
                    .entry((version, entry.id))
                    .or_default()
                    .insert(hex(&entry.opaque));
            }
            let lens: Vec<_> = segment
                .meta
                .reverse
                .iter()
                .map(|s| (s.discriminator, s.payload.len()))
                .collect();
            self.heads.insert(format!(
                "v{version} {:<26} head {} section2 {} section3 {} rest {lens:?}",
                segment.kind,
                hex(&segment.meta.body_header),
                segment.meta.section2.len(),
                segment.meta.section3.len(),
            ));
        }
        Ok(())
    }

    /// Classes with one value and classes with several, then the shape of each segment
    pub fn print(&self) {
        let (same, differ): (Vec<_>, Vec<_>) =
            self.seen.iter().partition(|(_, values)| values.len() == 1);
        println!(
            "{} classes always have the same bytes, {} have not",
            same.len(),
            differ.len()
        );
        for ((version, id), values) in same.iter().take(6).chain(differ.iter().take(8)) {
            println!(
                "  v{version} {id:?} {:?}",
                values.iter().take(4).collect::<Vec<_>>()
            );
        }
        self.heads.iter().for_each(|head| println!("  {head}"));
    }
}
