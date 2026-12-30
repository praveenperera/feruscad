//! Fixed record layouts measured against
//! reference files
//!
//! `held.tsv` lists the 25 layouts with the type and size of their records, how often eight counted
//! files used them, and which bytes each file fills in by itself. All other bytes came from a fixed
//! block. This module says which of those are the same in every reference file, and which are a
//! choice that one program made

use std::ops::Range;

use eyre::{OptionExt, Result};

use super::segment::{HEADER, Record, Segment};

const TABLE: &str = include_str!("held.tsv");

/// The layout that most entries of the browser share
const ENTRY: &str = "browser_entry";

/// Layouts that list the same records twice: the parts of a component of one kind, first with their
/// order and then as those that it owns. Each has the two places where the number of entries stands,
/// counted without any entry
const LISTED: [(&str, [usize; 2]); 2] = [("sketch_collection", [78, 100]), ("record_11", [21, 55])];

/// Where an entry counts its children
const CHILDREN: usize = 54;

/// Where an entry without children states how long the name of its kind is
const KIND: usize = 107;

/// A layout with fixed bytes
#[derive(Clone, Debug)]
pub struct Block {
    /// Its name in the audit
    pub layout: &'static str,
    /// The segment that has its records
    pub segment: &'static str,
    /// The types of its records, or none where the size alone tells them
    pub types: Vec<&'static str>,
    /// How many bytes the layout states, with the header of 11 bytes
    pub size: usize,
    /// Which bytes each file fills in, counted from the header
    slots: Vec<Range<usize>>,
}

impl Block {
    /// All 25 of them
    pub fn all() -> Result<Vec<Self>> {
        TABLE.lines().skip(1).map(Self::parse).collect()
    }

    fn parse(line: &'static str) -> Result<Self> {
        let mut cells = line.split('\t');
        let mut cell = || cells.next().ok_or_eyre("a row of the table is too short");
        let (layout, segment, types) = (cell()?, cell()?, cell()?);
        let (size, _, slots) = (cell()?.parse()?, cell()?, cell()?);
        let slots = slots.split(',').map(|slot| {
            let (from, count) = slot.split_once('+').ok_or_eyre("a slot has no size")?;
            let from: usize = from.parse()?;
            Ok(from..from + count.parse::<usize>()?)
        });
        Ok(Self {
            layout,
            segment,
            types: if types == "*" {
                Vec::new()
            } else {
                types.split(',').collect()
            },
            size,
            slots: slots.collect::<Result<_>>()?,
        })
    }

    /// The offsets of its fixed bytes, counted from the header
    pub fn fixed(&self) -> impl Iterator<Item = usize> {
        (0..self.size).filter(|at| !self.slots.iter().any(|slot| slot.contains(at)))
    }

    /// The records of a segment that have the layout
    pub fn records<'a>(&self, segment: &'a Segment) -> Vec<&'a Record> {
        let is_one = |r: &&Record| {
            let guid = &segment.type_of(r).guid;
            let size = r.body.len() + HEADER;
            // a layout of a type of its own may go on after the bytes that it states
            if self.types.is_empty() {
                size == self.place(r, self.size)
            } else {
                size >= self.size && self.types.contains(&guid.as_str())
            }
        };
        segment.records().iter().filter(is_one).collect()
    }

    /// Where a byte of the layout stands in a record, counted from the header. An entry of the
    /// browser lists its children and a name of its kind, and some layouts list the parts of a
    /// component. Both move all later bytes
    pub fn place(&self, record: &Record, at: usize) -> usize {
        let count = |at: usize| {
            let bytes = record.body.get(at - HEADER..)?.first_chunk()?;
            usize::try_from(u32::from_le_bytes(*bytes)).ok()
        };
        if let Some((_, [first, second])) = LISTED.iter().find(|own| own.0 == self.layout) {
            let listed = count(*first).map_or(0, |count| count.saturating_mul(HEADER));
            let before = usize::from(at >= first + 4) + usize::from(at >= second + 4);
            return at.saturating_add(listed.saturating_mul(before));
        }
        if self.layout != ENTRY {
            return at;
        }
        let children = count(CHILDREN).map_or(0, |count| count.saturating_mul(HEADER));
        let kind = count((KIND).saturating_add(children)).unwrap_or(0);
        match at {
            _ if at < CHILDREN + 4 => at,
            _ if at < KIND + 4 => at.saturating_add(children),
            _ => at.saturating_add(children).saturating_add(kind),
        }
    }
}
