//! The records of a part under other numbers, so that several parts fit into one design
//!
//! A record names others in three ways: by a reference, by a bare number, and by a number in a
//! text. It names the steps by lasting numbers, which are not those of records. `links.tsv` lists
//! which kinds each kind of record refers to, by the first group of their names. A reference to any
//! other kind is no reference, but flags or a part of a number that look like one

use std::collections::BTreeMap;
use std::ops::Range;

use eyre::{OptionExt, Result, WrapErr, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::segment::{HEADER, Record, Segment};

const LINKS: &str = include_str!("links.tsv");

/// How long a reference is
const REFERENCE: usize = 11;

/// The first groups of the names of the kinds that need more than their references
mod kind {
    /// A group of inputs
    pub const GROUP: &str = "2CA5A1CD";
    /// The states of a body with their numbers
    pub const STATES: &str = "40DCC3F4";
    /// The bodies with their numbers
    pub const BODIES: &str = "74CA4562";
    /// The name of a sketch or a body
    pub const WHOLE: &str = "90055C05";
    /// The name of a point of a sketch
    pub const SKETCH_POINT: &str = "D95DBAC0";
    /// The name of a curve of a sketch
    pub const SKETCH_CURVE: &str = "E2CEFD18";
    /// A drawn region
    pub const REGION: &str = "4BD53E5A";
    /// What says which step made a body
    pub const MADE_BODY: &str = "ABA79BE7";
    /// A body as an input
    pub const BODY: &str = "9716F783";
    /// How a body or an edge is found again
    pub const RECIPE: &str = "7ACC2A03";
    /// A hole
    pub const HOLE: &str = "1C037A07";
    /// A combination
    pub const COMBINE: &str = "2A94257F";
    /// The copies of a pattern
    pub const SPREAD: &str = "7493A99D";
    /// A fillet
    pub const FILLET: &str = "A07D5F17";
    /// A point that a person drew
    pub const POINT: &str = "C2CEDAE7";
    /// The origin of a component
    pub const ORIGIN: &str = "5D15E992";
}

/// Bytes with flags that look like a reference
const FLAGS: [(&str, Range<usize>); 4] = [
    (kind::HOLE, 95..103),
    (kind::FILLET, 29..41),
    (kind::POINT, 122..136),
    (kind::ORIGIN, 10..11),
];

/// The first group of the name of a kind
pub fn group(guid: &str) -> &str {
    guid.get(..8).unwrap_or(guid)
}

/// The kinds that each kind of record refers to
#[derive(Clone, Debug)]
pub struct Links(BTreeMap<&'static str, Vec<&'static str>>);

impl Links {
    /// Reads the table
    pub fn read() -> Result<Self> {
        let rows = LINKS.lines().skip(1).map(|line| {
            let (kind, links) = line.split_once('\t').ok_or_eyre("a kind has no links")?;
            Ok((kind, links.split(' ').collect()))
        });
        Ok(Self(rows.collect::<Result<_>>()?))
    }

    /// The places of the references in a record, with what they name
    fn of(&self, segment: &Segment, record: &Record) -> Result<Vec<(usize, u64)>> {
        let own = group(&segment.type_of(record).guid);
        let links = self.0.get(own);
        let mut found = Vec::new();
        let mut at = 0;
        while at + REFERENCE <= record.body.len() {
            if record.paired == Some(at) {
                at += HEADER;
                continue;
            }
            let is_flag = FLAGS
                .iter()
                .any(|(k, own_at)| *k == own && own_at.contains(&at));
            let named = (!is_flag).then(|| reference(&record.body[at..])).flatten();
            let Some(target) = named.and_then(|id| segment.get(id).ok()) else {
                at += 1;
                continue;
            };
            let other = group(&segment.type_of(target).guid);
            if links.is_some_and(|links| links.contains(&other)) {
                found.push((at, target.id));
                at += REFERENCE;
                continue;
            }
            // what keeps its number needs no answer
            ensure!(
                is_shared(target.id) || looks_like_flags(target.id),
                "no layout tells whether {own} {} names {other} {}",
                record.id,
                target.id
            );
            at += 1;
        }
        Ok(found)
    }
}

fn reference(bytes: &[u8]) -> Option<u64> {
    let [1, id @ .., 0, 0] = bytes.first_chunk::<REFERENCE>()? else {
        return None;
    };
    let id = u64::from_le_bytes(*id);
    (id != 0).then_some(id)
}

/// Whether a number can come from flags and small numbers beside each other, or from the end of a
/// fraction
fn looks_like_flags(id: u64) -> bool {
    let [low, high, ..] = id.to_le_bytes();
    low <= 3 || (high == 0 && (0xbf..=0xc0).contains(&low))
}

/// How the numbers of a part change
#[derive(Clone, Copy, Debug)]
pub struct Shift {
    /// What the numbers of its own records grow by
    pub records: u64,
    /// What the lasting numbers of its steps grow by
    pub steps: u64,
}

impl Shift {
    /// The new number of a record. All files share some records, which keep theirs
    pub fn record(self, id: u64) -> u64 {
        if is_shared(id) { id } else { id + self.records }
    }

    /// The new lasting number of a step
    pub fn step(self, identity: u64) -> u64 {
        identity + self.steps
    }
}

/// Whether a record belongs to the whole design and not to a component. The format library gives it
/// the same number in each file
pub fn is_shared(id: u64) -> bool {
    matches!(id, 0..=2 | 4 | 42 | 44..=161 | 163..=177 | 179..=186 | 191)
}

/// A record with new numbers, and without its second header
#[derive(Clone, Debug)]
pub struct Moved {
    /// Its values
    pub body: Vec<u8>,
    /// Where the second header goes
    pub second: Option<usize>,
}

/// Values of a record that change
type Changes = Vec<(Range<usize>, Vec<u8>)>;

/// Gives a record its new numbers
pub fn moved(links: &Links, segment: &Segment, record: &Record, by: Shift) -> Result<Moved> {
    let mut changes: Changes = Vec::new();
    for (at, id) in links.of(segment, record)? {
        let id = by.record(id).to_le_bytes().to_vec();
        changes.push((at + 1..at + 1 + id.len(), id));
    }
    let own = group(&segment.type_of(record).guid);
    let numbers = numbers(own, record, by);
    changes.extend(numbers.wrap_err_with(|| format!("the numbers of {own} {}", record.id))?);
    changes.sort_by_key(|(at, _)| at.start);

    let mut out = Moved {
        body: Vec::with_capacity(record.body.len()),
        second: None,
    };
    let end = record.body.len();
    let header = record.paired.map(|at| (at..at + HEADER, Vec::new()));
    let mut done = 0;
    let is_header = |at: &Range<usize>| Some(at.start) == record.paired;
    changes.extend(header);
    changes.sort_by_key(|(at, _)| at.start);
    for (at, bytes) in changes {
        ensure!(
            done <= at.start && at.end <= end,
            "two changes of record {} meet at {}",
            record.id,
            at.start
        );
        out.body.extend(&record.body[done..at.start]);
        if is_header(&at) {
            out.second = Some(out.body.len());
        }
        out.body.extend(bytes);
        done = at.end;
    }
    out.body.extend(&record.body[done..]);
    Ok(out)
}

/// The numbers in a record that no reference holds
fn numbers(own: &str, record: &Record, by: Shift) -> Result<Changes> {
    let mut found = Fields {
        r: Reader::new(&record.body),
        by,
        changes: Vec::new(),
    };
    match own {
        kind::STATES => {
            found.r.take(10 + REFERENCE)?;
            found.rows(|found| {
                found.r.u64()?;
                found.record()
            })?;
        }
        kind::BODIES => {
            found.r.take(10)?;
            found.rows(|found| {
                found.r.u64()?;
                found.record()
            })?;
        }
        kind::WHOLE | kind::SKETCH_POINT => {
            found.r.take(10)?;
            found.record()?;
        }
        kind::SKETCH_CURVE => {
            found.r.take(10 + 8)?;
            found.record()?;
        }
        kind::REGION => {
            found.r.take(10 + REFERENCE + 4)?;
            found.r.utf16()?;
            found.text("")?;
        }
        // the group with the tools of a combination has the lasting number of its operation
        kind::GROUP if record.body.get(9) == Some(&1) => {
            found.r.take(10 + 4)?;
            found.r.ascii()?;
            found.r.ascii()?;
            found.step()?;
        }
        kind::MADE_BODY => {
            let at = record.paired.and_then(|at| at.checked_sub(15));
            found
                .r
                .take(at.ok_or_eyre("a body does not say who made it")?)?;
            found.step()?;
        }
        kind::BODY => {
            found.r.take(10 + 4)?;
            found.step()?;
        }
        kind::RECIPE => {
            found.r.take(10 + 4 + 4)?;
            found.rows(Fields::name)?;
        }
        kind::HOLE => {
            found.r.take(132 + REFERENCE)?;
            found.step()?;
        }
        kind::COMBINE => {
            found.r.take(24 + REFERENCE)?;
            found.step()?;
        }
        kind::SPREAD => {
            found.r.take(69)?;
            found.rows(|found| {
                found.r.u64()?;
                found.step()
            })?;
        }
        _ => {}
    }
    let mut changes = found.changes;
    changes.extend(own_name(record, by)?);
    Ok(changes)
}

struct Fields<'a> {
    r: Reader<'a>,
    by: Shift,
    changes: Changes,
}

impl Fields<'_> {
    fn number(&mut self, new: impl Fn(Shift, u64) -> u64) -> Result<()> {
        let at = self.r.position();
        let new = new(self.by, self.r.u64()?).to_le_bytes().to_vec();
        self.changes.push((at..at + new.len(), new));
        Ok(())
    }

    fn record(&mut self) -> Result<()> {
        self.number(Shift::record)
    }

    fn step(&mut self) -> Result<()> {
        self.number(Shift::step)
    }

    fn rows(&mut self, row: impl Fn(&mut Self) -> Result<()>) -> Result<()> {
        for _ in 0..self.r.count(1)? {
            row(self)?;
        }
        Ok(())
    }

    /// A text that ends with the number of a record
    fn text(&mut self, before: &str) -> Result<()> {
        let at = self.r.position();
        let text = self.r.utf16()?;
        let id = text
            .strip_prefix(before)
            .ok_or_eyre("a text names no record")?;
        let mut out = Writer::default();
        out.utf16(&format!("{before}{}", self.by.record(id.parse()?)))?;
        self.changes.push((at..self.r.position(), out.0));
        Ok(())
    }

    /// The name of a face or a body. The token of a body is the number of its step, and no steps
    /// follow
    fn name(&mut self) -> Result<()> {
        self.r.u32()?;
        let at = self.r.position();
        let token = self.r.ascii()?;
        let end = self.r.position();
        self.r.u32()?;
        let steps = self.r.count(8)?;
        if steps == 0 {
            let mut out = Writer::default();
            out.ascii(&self.by.step(token.parse()?).to_string())?;
            self.changes.push((at..end, out.0));
        }
        for _ in 0..steps {
            self.step()?;
        }
        Ok(())
    }
}

/// The text by which the table of components finds a record
pub fn key(id: u64) -> String {
    format!("0_{id}")
}

/// The key of a record in the record itself
fn own_name(record: &Record, by: Shift) -> Result<Option<(Range<usize>, Vec<u8>)>> {
    let mut old = Writer::default();
    old.utf16(&key(record.id))?;
    let mut places = record.body.windows(old.0.len());
    let Some(at) = places.position(|w| w == old.0) else {
        return Ok(None);
    };
    let mut new = Writer::default();
    new.utf16(&key(by.record(record.id)))?;
    Ok(Some((at..at + old.0.len(), new.0)))
}

#[cfg(test)]
mod tests;
