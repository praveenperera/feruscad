//! Fixed record layouts measured against
//! reference files
//!
//! `held.tsv` lists the 25 layouts with the type and size of their records, how often eight counted
//! files used them, and which bytes each file fills in by itself. All other bytes came from a fixed
//! block. This module says which of those are the same in every reference file, and which are a
//! choice that one program made

use std::ops::Range;

use eyre::{OptionExt, Result};

use super::plane;
use super::segment::{HEADER, Record, Segment};

const TABLE: &str = include_str!("held.tsv");

/// The layout that most entries of the browser share
const ENTRY: &str = "browser_entry";

/// The layout of the list of all sketches
const SKETCHES: &str = "sketch_collection";

/// Where the list of sketches counts them for the first and the second time, when it has none
const SKETCH_COUNTS: [usize; 2] = [78, 100];

/// The layout of the list of the planes that steps made
const PLANES: &str = "record_11";

/// Where the list of planes counts them for the first and the second time, when it has none
const PLANE_COUNTS: [usize; 2] = [21, 55];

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

    /// The records of a segment that should have the layout: all of its types, or without types the
    /// ones of its size. The plane of a step has a form of its own
    pub fn records<'a>(&self, segment: &'a Segment) -> Vec<&'a Record> {
        let is_one = |r: &&Record| {
            let guid = &segment.type_of(r).guid;
            if self.types.is_empty() {
                r.body.len() + HEADER == self.place(r, self.size)
            } else {
                self.types.contains(&guid.as_str()) && !plane::is_of_step(segment, r)
            }
        };
        segment.records().iter().filter(is_one).collect()
    }

    /// Where a byte of the layout stands in a record, counted from the header. An entry of the
    /// browser lists its children and a name of its kind, and the lists of sketches and of planes have
    /// two references for each. They move all later bytes
    pub fn place(&self, record: &Record, at: usize) -> usize {
        let count = |at: usize| {
            let bytes = record.body.get(at - HEADER..)?.first_chunk()?;
            usize::try_from(u32::from_le_bytes(*bytes)).ok()
        };
        // the list stands twice, each time behind its count
        let counts = match self.layout {
            SKETCHES => Some(SKETCH_COUNTS),
            PLANES => Some(PLANE_COUNTS),
            _ => None,
        };
        if let Some(counts) = counts {
            let list = count(counts[0]).map_or(0, |count| count.saturating_mul(HEADER));
            let before = counts.into_iter().filter(|own| at >= own + 4);
            return at.saturating_add(list.saturating_mul(before.count()));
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
