//! The records that list the items of a timeline and what each of them needs
//!
//! Every item stands in all of them, so an item is only complete when each list knows it

use eyre::{OptionExt, Result, ensure};

use super::bytes::{Reader, Writer};
use super::segment::{HEADER, Record, Segment};

/// The type of the list of items in their order
pub const TIMELINE: &str = "2F4C1849-1A5A-4F6C-A086-8DD445CBF94B";
/// The type of the list of all records that belong to an item
pub const OWNED: &str = "3A6D1E62-99F8-4E32-BAAA-DBA0A2CFB27C";
/// The type of the same list with each record after those that it needs
pub const ORDERED: &str = "B65B5682-9355-44C7-8AFC-823058C4A36B";
/// The type of the table that says which record needs which
pub const NEEDS: &str = "B13113CC-031E-4F93-8240-C4C10728869F";
/// The type of the table of lasting numbers of the items
pub const IDENTITIES: &str = "5D89B935-3F04-4CAB-81F5-E7B309E7E13F";
/// The type of the record that names all of these
pub const CONTEXT: &str = "C3423E04-7E85-4B44-8E31-A5FA9C100052";

/// A record that can be read and written without a loss
pub trait Table: Sized {
    /// Its type
    const TYPE: &'static str;
    /// Reads the bytes after the header
    fn parse(record: &Record) -> Result<Self>;
    /// Makes these bytes again
    fn encode(&self) -> Result<Vec<u8>>;

    /// Reads a record and checks that nothing of it is lost
    fn read(record: &Record) -> Result<Self> {
        let read = Self::parse(record)?;
        ensure!(
            read.encode()? == record.body,
            "record {} is not kept",
            record.id
        );
        Ok(read)
    }

    /// Reads the only record of this type, with its number
    fn of(segment: &Segment) -> Result<(u64, Self)> {
        let record = segment.only(Self::TYPE)?;
        Ok((record.id, Self::read(record)?))
    }

    /// Puts the changed table back under its number
    fn put(&self, segment: &mut Segment, id: u64) -> Result<()> {
        segment.get_mut(id)?.replace(self.encode()?)
    }
}

/// References after a count, between bytes that do not depend on them
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    before: Vec<u8>,
    ids: Vec<u64>,
    after: Vec<u8>,
}

impl Listed {
    fn parse(body: &[u8], before: usize) -> Result<Self> {
        let mut r = Reader::new(body);
        let before = r.take(before)?.to_vec();
        let ids = references(&mut r)?;
        Ok(Self {
            before,
            ids,
            after: r.rest().to_vec(),
        })
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Writer(self.before.clone());
        list(&mut out, &self.ids)?.raw(&self.after);
        Ok(out.0)
    }
}

fn references(r: &mut Reader) -> Result<Vec<u64>> {
    (0..r.count(11)?)
        .map(|_| r.reference()?.ok_or_eyre("a list has a gap"))
        .collect()
}

fn list<'a>(out: &'a mut Writer, ids: &[u64]) -> Result<&'a mut Writer> {
    out.count(ids.len())?;
    for &id in ids {
        out.reference(id);
    }
    Ok(out)
}

/// The items in their order
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timeline(Listed);

impl Timeline {
    /// The scopes of the items
    pub fn items(&mut self) -> &mut Vec<u64> {
        &mut self.0.ids
    }
}

impl Table for Timeline {
    const TYPE: &'static str = TIMELINE;

    fn parse(record: &Record) -> Result<Self> {
        Ok(Self(Listed::parse(&record.body, 21)?))
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.0.encode()
    }
}

/// All records that belong to an item, and the place that ties them to a component
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owned(Listed);

impl Owned {
    /// The records, item by item
    pub fn records(&mut self) -> &mut Vec<u64> {
        &mut self.0.ids
    }
}

impl Table for Owned {
    const TYPE: &'static str = OWNED;

    fn parse(record: &Record) -> Result<Self> {
        // the second header stands before the list
        let at = record
            .paired
            .ok_or_eyre("the list of records has no second header")?;
        Ok(Self(Listed::parse(&record.body, at + HEADER + 8)?))
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.0.encode()
    }
}

/// The same records with each one after those that it needs
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ordered(Listed);

impl Ordered {
    /// The records
    pub fn records(&mut self) -> &mut Vec<u64> {
        &mut self.0.ids
    }

    /// Takes all records out
    pub fn take(&mut self) -> Vec<u64> {
        set_flag(&mut self.0.before, false);
        std::mem::take(&mut self.0.ids)
    }
}

/// The byte before a table tells whether anything is in it
fn set_flag(before: &mut [u8], is_filled: bool) {
    if let Some(flag) = before.last_mut() {
        *flag = is_filled.into();
    }
}

impl Table for Ordered {
    const TYPE: &'static str = ORDERED;

    fn parse(record: &Record) -> Result<Self> {
        Ok(Self(Listed::parse(&record.body, 22)?))
    }

    fn encode(&self) -> Result<Vec<u8>> {
        self.0.encode()
    }
}

/// Why a record needs another one
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Need {
    /// It uses the other one as its own input
    Input,
    /// It uses something that the other one changed
    Changed,
    /// It uses the geometry of a sketch, or of the solid that an item left
    Geometry,
    /// It comes after an item that changed the same solid
    Later,
    /// It lies in the space of the component
    Origin,
    /// Anything else, as stored
    Other(u32),
}

impl Need {
    fn of(word: u32) -> Self {
        match word {
            1 => Self::Input,
            2 => Self::Changed,
            4 => Self::Geometry,
            0x400 => Self::Later,
            0x1000 => Self::Origin,
            other => Self::Other(other),
        }
    }

    fn word(self) -> u32 {
        match self {
            Self::Input => 1,
            Self::Changed => 2,
            Self::Geometry => 4,
            Self::Later => 0x400,
            Self::Origin => 0x1000,
            Self::Other(word) => word,
        }
    }
}

/// The first lasting number of a design
pub const FIRST_IDENTITY: u64 = 300;

type Rows = Vec<(u64, Vec<(u64, Need)>)>;

/// Which record needs which other ones
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    before: Vec<u8>,
    /// What each record needs, in the order of their numbers
    rows: Rows,
    context: u64,
    /// Which records need each record. It holds the same pairs the other way round
    turned: Rows,
}

impl Needs {
    /// What a record needs
    pub fn of_record(&self, id: u64) -> &[(u64, Need)] {
        let row = self.rows.iter().find(|row| row.0 == id);
        row.map_or(&[], |row| &row.1)
    }

    /// Whether both halves of the table say the same
    pub fn is_consistent(&self) -> bool {
        let pairs = |rows: &Rows, is_turned: bool| {
            let mut all: Vec<(u64, u64, Need)> = Vec::new();
            for (a, others) in rows {
                for &(b, need) in others {
                    all.push(if is_turned {
                        (b, *a, need)
                    } else {
                        (*a, b, need)
                    });
                }
            }
            all.sort_unstable();
            all
        };
        pairs(&self.rows, false) == pairs(&self.turned, true)
    }

    /// Adds what one record needs, in the order of the numbers
    pub fn add(&mut self, id: u64, mut needs: Vec<(u64, Need)>) -> Result<()> {
        ensure!(
            self.of_record(id).is_empty(),
            "record {id} has its needs already"
        );
        set_flag(&mut self.before, true);
        needs.sort_unstable_by_key(|need| need.0);
        for &(used, need) in &needs {
            insert(&mut self.turned, used, (id, need));
        }
        let place = self.rows.partition_point(|row| row.0 < id);
        self.rows.insert(place, (id, needs));
        Ok(())
    }

    /// Takes all pairs out
    pub fn take(&mut self) -> Vec<(u64, Vec<(u64, Need)>)> {
        set_flag(&mut self.before, false);
        self.turned.clear();
        std::mem::take(&mut self.rows)
    }

    /// Adds one more thing that a record needs
    pub fn extend(&mut self, id: u64, needs: (u64, Need)) -> Result<()> {
        ensure!(
            self.of_record(id).iter().all(|need| need.0 != needs.0),
            "record {id} needs {} already",
            needs.0
        );
        insert(&mut self.rows, id, needs);
        insert(&mut self.turned, needs.0, (id, needs.1));
        Ok(())
    }
}

/// Adds a pair to the row of its first record, which is made when it is missing
fn insert(rows: &mut Rows, id: u64, pair: (u64, Need)) {
    let known = rows.iter().position(|row| row.0 == id);
    let place = known.unwrap_or_else(|| {
        let place = rows.partition_point(|row| row.0 < id);
        rows.insert(place, (id, Vec::new()));
        place
    });
    let row = &mut rows[place].1;
    let place = row.partition_point(|other| other.0 < pair.0);
    row.insert(place, pair);
}

fn rows(r: &mut Reader) -> Result<Rows> {
    (0..r.count(15)?)
        .map(|_| {
            let id = r.reference()?.ok_or_eyre("the table of needs has a gap")?;
            let needs = (0..r.count(15)?).map(|_| {
                let other = r.reference()?.ok_or_eyre("the table of needs has a gap")?;
                Ok((other, Need::of(r.u32()?)))
            });
            Ok((id, needs.collect::<Result<_>>()?))
        })
        .collect()
}

fn put_rows(out: &mut Writer, rows: &Rows) -> Result<()> {
    out.count(rows.len())?;
    for (id, needs) in rows {
        out.reference(*id).count(needs.len())?;
        for &(other, need) in needs {
            out.reference(other).u32(need.word());
        }
    }
    Ok(())
}

impl Table for Needs {
    const TYPE: &'static str = NEEDS;

    fn parse(record: &Record) -> Result<Self> {
        let mut r = Reader::new(&record.body);
        let before = r.take(11)?.to_vec();
        let rows_read = rows(&mut r)?;
        let context = r
            .reference()?
            .ok_or_eyre("the table of needs has no context")?;
        let turned = rows(&mut r)?;
        ensure!(r.left() == 0, "bytes follow the table of needs");
        Ok(Self {
            before,
            rows: rows_read,
            context,
            turned,
        })
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Writer(self.before.clone());
        put_rows(&mut out, &self.rows)?;
        out.reference(self.context);
        put_rows(&mut out, &self.turned)?;
        Ok(out.0)
    }
}

/// The lasting numbers that names of faces use for the item that made them
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identities {
    before: Vec<u8>,
    /// The numbers of each scope
    scopes: Vec<(u64, Vec<u64>)>,
    /// The scope of each number
    pairs: Vec<(u64, u64)>,
    after: Vec<u8>,
}

impl Identities {
    /// The numbers of a scope
    pub fn of_scope(&self, scope: u64) -> &[u64] {
        let row = self.scopes.iter().find(|row| row.0 == scope);
        row.map_or(&[], |row| &row.1)
    }

    /// The scope that a number names
    pub fn scope(&self, identity: u64) -> Option<u64> {
        self.pairs
            .iter()
            .find(|pair| pair.0 == identity)
            .map(|pair| pair.1)
    }

    /// The first free number
    pub fn next(&self) -> u64 {
        let used = self.pairs.iter().map(|pair| pair.0 + 1).max();
        used.unwrap_or(FIRST_IDENTITY)
    }

    /// Takes the numbers of all scopes out
    pub fn take(&mut self) -> Vec<(u64, Vec<u64>)> {
        self.pairs.clear();
        std::mem::take(&mut self.scopes)
    }

    /// Adds a scope with numbers that it has already
    pub fn keep(&mut self, scope: u64, own: Vec<u64>) -> Result<()> {
        ensure!(
            own.iter().all(|&identity| self.scope(identity).is_none()),
            "scope {scope} has the numbers of another one"
        );
        self.pairs
            .extend(own.iter().map(|&identity| (identity, scope)));
        self.scopes.push((scope, own));
        Ok(())
    }

    /// Gives a scope its numbers, which follow the largest one so far
    pub fn add(&mut self, scope: u64, count: u64) -> Result<Vec<u64>> {
        ensure!(
            self.of_scope(scope).is_empty(),
            "scope {scope} has its numbers already"
        );
        let next = self.next();
        let made: Vec<u64> = (next..next + count).collect();
        self.pairs
            .extend(made.iter().map(|&identity| (identity, scope)));
        self.scopes.push((scope, made.clone()));
        Ok(made)
    }
}

impl Table for Identities {
    const TYPE: &'static str = IDENTITIES;

    fn parse(record: &Record) -> Result<Self> {
        let mut r = Reader::new(&record.body);
        let before = r.take(10)?.to_vec();
        let scopes = (0..r.count(12)?)
            .map(|_| {
                let scope = r.u64()?;
                let own = (0..r.count(8)?).map(|_| r.u64()).collect::<Result<_>>()?;
                Ok((scope, own))
            })
            .collect::<Result<_>>()?;
        let pairs = (0..r.count(16)?)
            .map(|_| Ok((r.u64()?, r.u64()?)))
            .collect::<Result<_>>()?;
        Ok(Self {
            before,
            scopes,
            pairs,
            after: r.rest().to_vec(),
        })
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Writer(self.before.clone());
        out.count(self.scopes.len())?;
        for (scope, own) in &self.scopes {
            out.u64(*scope).count(own.len())?;
            for &identity in own {
                out.u64(identity);
            }
        }
        out.count(self.pairs.len())?;
        for &(identity, scope) in &self.pairs {
            out.u64(identity).u64(scope);
        }
        out.raw(&self.after);
        Ok(out.0)
    }
}

/// How many items of each kind were made, beside the names of the other tables
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    before: Vec<u8>,
    /// The nodes of the bodies in the tree
    pub nodes: Vec<u64>,
    /// How often each kind was used, with its name
    counters: Vec<(String, u64)>,
    after: Vec<u8>,
}

impl Context {
    /// Counts one more item of a kind such as `DcHoleFeatureMetaType`, and gives its number
    pub fn count(&mut self, kind: &str) -> u64 {
        let known = self.counters.iter_mut().find(|(name, _)| name == kind);
        if let Some((_, counter)) = known {
            *counter += 1;
            return *counter;
        }
        self.counters.push((kind.to_owned(), 1));
        // files of Fusion have the kinds by their names, and the format library by their first use
        self.counters.sort_unstable();
        1
    }

    /// Forgets all items
    pub fn clear(&mut self) -> Result<()> {
        self.nodes.clear();
        self.counters.clear();
        self.set_last_state(0)
    }

    /// The tables of places that follow the last state. Only the root of a design has them
    pub fn set_places(&mut self, tables: &[u64]) -> Result<()> {
        const STATE: usize = 8;
        let mut r = Reader::at(&self.after, STATE);
        references(&mut r)?;
        let rest = r.rest().to_vec();
        self.after.truncate(STATE);
        let mut out = Writer(std::mem::take(&mut self.after));
        list(&mut out, tables)?.raw(&rest);
        self.after = out.0;
        Ok(())
    }

    /// Notes the last state of the solid that was given out
    pub fn set_last_state(&mut self, state: u64) -> Result<()> {
        let place = self
            .after
            .first_chunk_mut::<8>()
            .ok_or_eyre("the context is too short")?;
        *place = state.to_le_bytes();
        Ok(())
    }
}

impl Table for Context {
    const TYPE: &'static str = CONTEXT;

    fn parse(record: &Record) -> Result<Self> {
        let mut r = Reader::new(&record.body);
        let before = r.take(10)?.to_vec();
        let nodes = references(&mut r)?;
        let mut counters: Vec<(String, u64)> = Vec::new();
        for _ in 0..r.count(12)? {
            let kind = r.ascii()?;
            ensure!(
                counters.iter().all(|(known, _)| *known != kind),
                "{kind} is counted twice"
            );
            counters.push((kind, r.u64()?));
        }
        Ok(Self {
            before,
            nodes,
            counters,
            after: r.rest().to_vec(),
        })
    }

    fn encode(&self) -> Result<Vec<u8>> {
        let mut out = Writer(self.before.clone());
        list(&mut out, &self.nodes)?.count(self.counters.len())?;
        for (kind, count) in &self.counters {
            out.ascii(kind)?.u64(*count);
        }
        out.raw(&self.after);
        Ok(out.0)
    }
}
