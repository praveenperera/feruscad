//! One pair of `MetaStream.dat` and `BulkStream.dat` as a table of types and a list of records
//!
//! The first names the types and says where each record starts, the second holds the records. Here
//! records have no places, only numbers, and the places are made anew when the pair is written

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, WrapErr, bail, ensure};

use super::bytes::{Reader, Writer};
use super::package::Package;

/// The class tag of the first type of the table
const FIRST_TAG: usize = 256;

/// The magic of the newer serializer, after which three words follow in place of one
const NEWER: u32 = 1234;

/// A row of the type table
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Type {
    /// Its lasting name
    pub guid: String,
    /// The type that it extends, or nothing
    pub base: String,
    /// Its version
    pub version: u32,
    /// The module that made it
    pub module: String,
}

/// The place of a [`Type`] in the table of its segment
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TypeId(usize);

impl TypeId {
    /// The number that a record header shows
    fn tag(self) -> String {
        (FIRST_TAG + self.0).to_string()
    }
}

/// A record without its header
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Its number, which references name
    pub id: u64,
    /// What it is
    pub kind: TypeId,
    /// What it holds after its header of eleven bytes
    pub body: Vec<u8>,
    /// Where in `body` a second header starts, which ends the part of the most derived type
    pub paired: Option<usize>,
}

impl Record {
    /// Changes the values on one side of the second header, which moves with those after it
    pub fn replace(&mut self, body: Vec<u8>) -> Result<()> {
        if let Some(at) = self.paired {
            let is_after = body.starts_with(&self.body[..at + HEADER]);
            let rest = self.body.len() - at;
            if !is_after {
                ensure!(
                    body.ends_with(&self.body[at..]),
                    "record {} changed on both sides of its second header",
                    self.id
                );
                self.paired = Some(body.len() - rest);
            }
        }
        self.body = body;
        Ok(())
    }

    /// Whether the record refers to another one anywhere
    pub fn names(&self, other: u64) -> bool {
        let mut wanted = Writer::default();
        wanted.reference(other);
        self.body.windows(wanted.0.len()).any(|w| w == wanted.0)
    }
}

/// How long a record header is
pub const HEADER: usize = 11;

/// A stream of records with its types
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// All bytes before the type table
    head: Vec<u8>,
    /// The three words that name the version of the serializer
    pub generation: Vec<u32>,
    types: Vec<Type>,
    named: Vec<u64>,
    /// The next free number
    next: u64,
    /// What follows the next free number
    tail: Vec<u8>,
    /// The records in their stored order
    records: Vec<Record>,
    /// Bytes after the last record
    rest: Vec<u8>,
    /// The order in which each type lists its records, which some types give a meaning
    listed: Vec<Vec<u64>>,
}

impl Segment {
    /// Reads a pair of streams
    pub fn read(meta: &[u8], bulk: &[u8]) -> Result<Self> {
        let mut r = Reader::new(meta);
        r.ascii()?;
        r.u32()?;
        r.utf16()?;
        let magic = r.u32()?;
        let words = if magic == NEWER { 3 } else { 1 };
        let generation = (0..words).map(|_| r.u32()).collect::<Result<_>>()?;
        r.ascii()?;
        r.ascii()?;
        r.take(8)?;
        let head = meta[..r.position()].to_vec();

        let (mut types, mut listed) = (Vec::new(), Vec::new());
        for _ in 0..r.count(20)? {
            types.push(Type {
                guid: r.ascii()?,
                base: r.ascii()?,
                version: r.u32()?,
                module: r.ascii()?,
            });
            let ids = r.count(8)?;
            listed.push((0..ids).map(|_| r.u64()).collect::<Result<Vec<_>>>()?);
        }
        let named = (0..r.count(8)?).map(|_| r.u64()).collect::<Result<_>>()?;
        let index = |r: &mut Reader| {
            (0..r.count(16)?)
                .map(|_| Ok((r.u64()?, usize::try_from(r.u64()?)?)))
                .collect::<Result<Vec<_>>>()
        };
        let primary = index(&mut r)?;
        let secondary: BTreeMap<_, _> = index(&mut r)?.into_iter().collect();
        let next = r.u64()?;
        let tail = r.rest().to_vec();

        let mut owner = BTreeMap::new();
        for (row, ids) in listed.iter().enumerate() {
            for &id in ids {
                ensure!(
                    owner.insert(id, TypeId(row)).is_none(),
                    "record {id} has two types"
                );
            }
        }
        // the stream may go on after the last record with bytes that no index names
        let mut records = Vec::with_capacity(primary.len());
        let mut rest = Vec::new();
        for (row, &(id, start)) in primary.iter().enumerate() {
            let kind = *owner
                .get(&id)
                .ok_or_eyre(format!("record {id} has no type"))?;
            let mut end = primary.get(row + 1).map_or(bulk.len(), |next| next.1);
            if row + 1 == primary.len() {
                let known = secondary
                    .get(&id)
                    .map_or(start, |&second| second.max(start));
                end = end_of_last(bulk, known + HEADER, id).unwrap_or(end);
                rest = bulk[end..].to_vec();
            }
            let own = bulk
                .get(start..end)
                .ok_or_eyre(format!("record {id} is out of bounds"))?;
            ensure!(
                own.get(..HEADER) == Some(&header(kind, id)?[..]),
                "record {id} at {start} has another header"
            );
            let paired = secondary.get(&id).map(|at| {
                at.checked_sub(start + HEADER)
                    .filter(|at| at + HEADER <= own.len() - HEADER)
                    .ok_or_eyre(format!("the second header of {id} is out of bounds"))
            });
            records.push(Record {
                id,
                kind,
                body: own[HEADER..].to_vec(),
                paired: paired.transpose()?,
            });
        }
        ensure!(
            primary.first().is_none_or(|first| first.1 == 0),
            "bytes stand before the records"
        );
        Ok(Self {
            head,
            generation,
            types,
            named,
            next,
            tail,
            records,
            rest,
            listed,
        })
    }

    /// Makes the pair of streams, `MetaStream.dat` first
    pub fn write(&self) -> Result<(Vec<u8>, Vec<u8>)> {
        let (mut bulk, mut primary, mut secondary) = (Vec::new(), Vec::new(), Vec::new());
        let mut left: BTreeSet<u64> = BTreeSet::new();
        for record in &self.records {
            ensure!(
                left.insert(record.id),
                "record {} is there twice",
                record.id
            );
            ensure!(
                record.id < self.next,
                "record {} is above the next number",
                record.id
            );
            primary.push((record.id, bulk.len() as u64));
            if let Some(at) = record.paired {
                secondary.push((record.id, (bulk.len() + HEADER + at) as u64));
            }
            bulk.extend(header(record.kind, record.id)?);
            bulk.extend_from_slice(&record.body);
        }
        bulk.extend_from_slice(&self.rest);

        let mut meta = Writer(self.head.clone());
        meta.count(self.types.len())?;
        for (kind, ids) in self.types.iter().zip(&self.listed) {
            meta.ascii(&kind.guid)?.ascii(&kind.base)?.u32(kind.version);
            meta.ascii(&kind.module)?.count(ids.len())?;
            for &id in ids {
                left.remove(&id);
                meta.u64(id);
            }
        }
        ensure!(left.is_empty(), "records {left:?} are in no list of a type");
        meta.count(self.named.len())?;
        for &id in &self.named {
            meta.u64(id);
        }
        for index in [primary, secondary] {
            meta.count(index.len())?;
            for (id, at) in index {
                meta.u64(id).u64(at);
            }
        }
        meta.u64(self.next).raw(&self.tail);
        Ok((meta.0, bulk))
    }

    /// The segment of an archive whose folder has a name such as `Design`
    pub fn of(package: &Package, folder: &str) -> Result<(String, Self)> {
        Self::find(package, folder)?.ok_or_eyre(format!("no segment {folder}"))
    }

    /// The segment like [`Self::of`], or nothing if the archive has no such folder. One that is there
    /// and cannot be read is an error
    pub fn find(package: &Package, folder: &str) -> Result<Option<(String, Self)>> {
        const META: &str = "MetaStream.dat";
        const BULK: &str = "BulkStream.dat";
        let mut paths = Vec::new();
        for name in [META, BULK] {
            for found in package.find(folder, &format!("/{name}")) {
                paths.push(found.trim_end_matches(name).to_owned());
            }
        }
        paths.sort_unstable();
        paths.dedup();
        let path = match paths.as_slice() {
            [] => return Ok(None),
            [path] => path.clone(),
            all => bail!("{} segments {folder}", all.len()),
        };
        let get = |name: &str| package.get(&format!("{path}{name}"));
        let segment = Self::read(get(META)?, get(BULK)?).wrap_err_with(|| path.clone())?;
        Ok(Some((path, segment)))
    }

    /// Puts the segment back into its archive
    pub fn put(&self, package: &mut Package, path: &str) -> Result<()> {
        let (meta, bulk) = self.write()?;
        package.set(&format!("{path}MetaStream.dat"), meta)?;
        package.set(&format!("{path}BulkStream.dat"), bulk)
    }

    /// Names the newest migration of each module that the records went through, which the format
    /// library leaves out. Fusion warns about a file without them. A table that names anything else is
    /// an error, because its records went through other migrations
    pub fn ensure_migrators(&mut self, wanted: &[(&str, u32)]) -> Result<()> {
        let found = migrators(&self.tail)?;
        if found.is_empty() {
            let mut tail = Writer::default();
            tail.u32(0).count(wanted.len())?;
            for &(module, number) in wanted {
                tail.ascii(module)?.u32(number);
            }
            self.tail = tail.0;
            return Ok(());
        }
        let is_same = |(own, wanted): (&(String, u32), &(&str, u32))| {
            (own.0.as_str(), own.1) == (wanted.0, wanted.1)
        };
        ensure!(
            found.len() == wanted.len() && found.iter().zip(wanted).all(is_same),
            "the segment went through the migrations {found:?} and not {wanted:?}"
        );
        Ok(())
    }

    /// The type of a record
    pub fn type_of(&self, record: &Record) -> &Type {
        &self.types[record.kind.0]
    }

    /// The records in their stored order
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The record with a number
    pub fn get(&self, id: u64) -> Result<&Record> {
        let mut all = self.records.iter();
        all.find(|r| r.id == id)
            .ok_or_eyre(format!("no record {id}"))
    }

    /// The record with a number, for a change
    pub fn get_mut(&mut self, id: u64) -> Result<&mut Record> {
        let mut all = self.records.iter_mut();
        all.find(|r| r.id == id)
            .ok_or_eyre(format!("no record {id}"))
    }

    /// All records of a type, in the order that the type lists them
    pub fn all_of(&self, guid: &str) -> Vec<&Record> {
        let rows = self
            .types
            .iter()
            .zip(&self.listed)
            .filter(|(t, _)| t.guid == guid);
        rows.flat_map(|(_, ids)| ids)
            .filter_map(|&id| self.get(id).ok())
            .collect()
    }

    /// The only record of a type
    pub fn only(&self, guid: &str) -> Result<&Record> {
        match self.all_of(guid).as_slice() {
            [one] => Ok(one),
            all => bail!("{} records of type {guid}", all.len()),
        }
    }

    /// The row of a type, which is added when it is missing
    pub fn register(&mut self, wanted: &Type) -> TypeId {
        let same = |t: &Type| t.guid == wanted.guid && t.version == wanted.version;
        TypeId(self.types.iter().position(same).unwrap_or_else(|| {
            self.types.push(wanted.clone());
            self.listed.push(Vec::new());
            self.types.len() - 1
        }))
    }

    /// All rows of the type table, each with its records in the order that the row lists them
    pub fn types(&self) -> impl Iterator<Item = (&Type, &[u64])> {
        self.types.iter().zip(self.listed.iter().map(Vec::as_slice))
    }

    /// The type that the second header of a record names
    pub fn inner(&self, record: &Record) -> Result<Option<&Type>> {
        let Some(at) = record.paired else {
            return Ok(None);
        };
        let tag: usize = Reader::at(&record.body, at).ascii()?.parse()?;
        let row = tag
            .checked_sub(FIRST_TAG)
            .and_then(|row| self.types.get(row));
        row.map(Some).ok_or_eyre("a second header has no type")
    }

    /// Whether the table has a type
    pub fn has_type(&self, guid: &str) -> bool {
        self.types.iter().any(|known| known.guid == guid)
    }

    /// Reads and writes all records of a type in another version
    pub fn set_version(&mut self, guid: &str, version: u32) -> Result<()> {
        let mut rows = self.types.iter_mut().filter(|row| row.guid == guid);
        let row = rows.next().ok_or_eyre(format!("no type {guid}"))?;
        row.version = version;
        Ok(())
    }

    /// The next free number
    pub fn next(&self) -> u64 {
        self.next
    }

    /// Leaves out all numbers below one, so that a range of them can go to other records
    pub fn skip_to(&mut self, next: u64) {
        self.next = self.next.max(next);
    }

    /// Takes the next free number
    pub fn reserve(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Adds a record under a number that [`Self::reserve`] gave. Records stand in the order of their
    /// numbers
    ///
    /// `second` is the ancestor type of a second header and the place in `body` where it goes
    pub fn add(
        &mut self,
        id: u64,
        kind: &Type,
        body: Vec<u8>,
        second: Option<(&Type, usize)>,
    ) -> Result<()> {
        let kind = self.insert(id, kind, body, second)?;
        let ids = &mut self.listed[kind.0];
        let place = ids.partition_point(|&other| other < id);
        ids.insert(place, id);
        Ok(())
    }

    /// Adds a record like [`Self::add`], as the last one in the list of its type
    pub fn add_last(
        &mut self,
        id: u64,
        kind: &Type,
        body: Vec<u8>,
        second: Option<(&Type, usize)>,
    ) -> Result<()> {
        let kind = self.insert(id, kind, body, second)?;
        self.listed[kind.0].push(id);
        Ok(())
    }

    fn insert(
        &mut self,
        id: u64,
        kind: &Type,
        mut body: Vec<u8>,
        second: Option<(&Type, usize)>,
    ) -> Result<TypeId> {
        ensure!(id < self.next, "record {id} was not reserved");
        ensure!(self.get(id).is_err(), "record {id} is there already");
        let kind = self.register(kind);
        let paired = second.map(|(ancestor, at)| {
            let ancestor = self.register(ancestor);
            body.splice(at..at, header(ancestor, id)?);
            Ok::<_, eyre::Report>(at)
        });
        let record = Record {
            id,
            kind,
            body,
            paired: paired.transpose()?,
        };
        let place = self.records.partition_point(|r| r.id < id);
        self.records.insert(place, record);
        Ok(kind)
    }

    /// Takes records out. Nothing may refer to them any more
    pub fn remove(&mut self, gone: &BTreeSet<u64>) {
        self.records.retain(|record| !gone.contains(&record.id));
        for ids in self.listed.iter_mut().chain([&mut self.named]) {
            ids.retain(|id| !gone.contains(id));
        }
    }

    /// The numbers that a type lists without a record. The format library leaves some for sketches,
    /// and Fusion drops them when it saves
    pub fn unrecorded(&self) -> BTreeSet<u64> {
        let known: BTreeSet<u64> = self.records.iter().map(|record| record.id).collect();
        let listed = self.listed.iter().flatten().copied();
        listed.filter(|id| !known.contains(id)).collect()
    }

    /// Names another type in the second header of a record, and says whether that changed anything
    pub fn set_inner(&mut self, id: u64, ancestor: &Type) -> Result<bool> {
        let ancestor = self.register(ancestor);
        let record = self.get_mut(id)?;
        let at = record
            .paired
            .ok_or_eyre(format!("record {id} has no second header"))?;
        let wanted = header(ancestor, id)?;
        let own = record
            .body
            .get_mut(at..at + HEADER)
            .ok_or_eyre("a header is out of bounds")?;
        let is_changed = own != wanted;
        own.copy_from_slice(&wanted);
        Ok(is_changed)
    }
}

/// Reads the last table of a `MetaStream.dat`: 0, then each module with a number
fn migrators(tail: &[u8]) -> Result<Vec<(String, u32)>> {
    let mut r = Reader::new(tail);
    ensure!(r.u32()? == 0, "another table stands before the migrations");
    let count = r.count(8)?;
    let all = (0..count).map(|_| Ok((r.ascii()?, r.u32()?)));
    let all = all.collect::<Result<Vec<_>>>()?;
    ensure!(r.left() == 0, "values follow the migrations");
    Ok(all)
}

/// The eleven bytes that start a record
fn header(kind: TypeId, id: u64) -> Result<Vec<u8>> {
    let mut out = Writer::default();
    out.ascii(&kind.tag())?.u32(u32::try_from(id)?);
    ensure!(out.0.len() == HEADER, "the type table is too long");
    Ok(out.0)
}

/// Where the last indexed record ends, if a record header with a smaller number follows. It is left
/// over from an older state of the file
///
/// `from` is after all known headers of the record, because values before them can look like one
fn end_of_last(bulk: &[u8], from: usize, id: u64) -> Option<usize> {
    let mut places = from..bulk.len().saturating_sub(HEADER);
    let number = |at: usize| {
        let own = &bulk[at..at + HEADER];
        let is_header = own[..4] == [3, 0, 0, 0] && own[4..7].iter().all(u8::is_ascii_digit);
        is_header.then(|| u64::from(u32::from_le_bytes([own[7], own[8], own[9], own[10]])))
    };
    places.find(|&at| number(at).is_some_and(|other| other < id))
}

#[cfg(test)]
mod tests {
    use super::super::package::Member;
    use super::*;

    const WANTED: &[(&str, u32)] = &[("Application", 9), ("Server", 7)];

    fn segment(tail: Vec<u8>) -> Segment {
        Segment {
            head: Vec::new(),
            generation: Vec::new(),
            types: Vec::new(),
            named: Vec::new(),
            next: 1,
            tail,
            records: Vec::new(),
            rest: Vec::new(),
            listed: Vec::new(),
        }
    }

    fn table(of: &[(&str, u32)]) -> Vec<u8> {
        let mut out = Writer::default();
        out.u32(0).count(of.len()).unwrap();
        for &(module, number) in of {
            out.ascii(module).unwrap().u32(number);
        }
        out.0
    }

    #[test]
    fn an_empty_table_of_migrations_is_filled_once() {
        let mut own = segment(table(&[]));
        assert_eq!(own.tail, [0; 8]);
        own.ensure_migrators(WANTED).unwrap();
        assert_eq!(own.tail, table(WANTED));
        own.ensure_migrators(WANTED).unwrap();
        assert_eq!(own.tail, table(WANTED));
    }

    #[test]
    fn another_table_of_migrations_is_an_error() {
        let mut longer = table(WANTED);
        longer.push(0);
        for tail in [
            Vec::new(),
            vec![0; 4],
            vec![0; 12],
            vec![1, 0, 0, 0, 0, 0, 0, 0],
            table(&WANTED[..1]),
            table(&[("Application", 9), ("Server", 8)]),
            table(&[("Server", 7), ("Application", 9)]),
            longer,
        ] {
            let mut own = segment(tail.clone());
            assert!(own.ensure_migrators(WANTED).is_err(), "{tail:?}");
            assert_eq!(own.tail, tail);
        }
    }

    #[test]
    fn a_broken_segment_is_not_a_missing_one() {
        let member = |name: &str| Member {
            name: format!("Asset/FusionACTSegmentType1/{name}"),
            bytes: vec![1, 2, 3],
        };
        let find = |members: Vec<Member>| Segment::find(&Package { members }, "ACT");
        assert!(find(Vec::new()).unwrap().is_none());
        let [meta, bulk] = ["MetaStream.dat", "BulkStream.dat"].map(member);
        assert!(find(vec![meta.clone(), bulk.clone()]).is_err());
        assert!(find(vec![meta]).is_err(), "the records are missing");
        assert!(find(vec![bulk]).is_err(), "the types are missing");
        assert!(
            Segment::of(
                &Package {
                    members: Vec::new()
                },
                "ACT"
            )
            .is_err()
        );
    }
}
