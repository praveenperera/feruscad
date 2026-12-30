//! The table that finds a parameter by its name
//!
//! Each list of parameters has a companion record with the same parameters by name

use super::super::formula::NameError;
use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::bytes::{Reader, Writer};
use super::parameter::Parameter;
use super::segment::{Record, Segment};

/// Names already used by the library or needed by later features
#[derive(Clone, Debug)]
pub struct Taken {
    names: BTreeSet<String>,
    next: u64,
}

impl Taken {
    /// Include library parameters already present in the base archive
    pub fn new(segment: &Segment, mut taken: BTreeSet<String>) -> Result<Self> {
        for (_, p) in super::parameter::all(segment)? {
            taken.insert(p.name.to_ascii_lowercase());
        }
        Ok(Self {
            names: taken,
            next: 0,
        })
    }

    /// Takes a name that nothing else has. The names that the file makes up are left to
    /// [`Self::next`]
    pub fn claim(&mut self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let is_made_up = |name: &str| {
            let number = name.strip_prefix('d').unwrap_or_default();
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        };
        !is_made_up(&name) && self.names.insert(name)
    }

    /// Skip both user names and previous automatic names
    pub fn next(&mut self, ordinal: u32) -> String {
        self.next = self.next.max(u64::from(ordinal));
        loop {
            let name = format!("d{}", self.next);
            self.next += 1;
            if !self.names.contains(&name) {
                return name;
            }
        }
    }
}

/// Rename library-generated parameters that collide with names reserved for later features
pub fn free_reserved(
    segment: &mut Segment,
    keep: &BTreeSet<String>,
    reserved: &BTreeSet<String>,
) -> Result<()> {
    let params = super::parameter::all(segment)?;
    let mut taken: BTreeSet<String> = reserved.clone();
    for (_, p) in &params {
        taken.insert(p.name.to_ascii_lowercase());
    }
    let mut next = 1_u64;
    for (id, mut p) in params {
        let lower = p.name.to_ascii_lowercase();
        if keep.contains(&lower) || !reserved.contains(&lower) {
            continue;
        }
        let fresh = loop {
            let candidate = format!("d{next}");
            next += 1;
            if taken.insert(candidate.clone()) {
                break candidate;
            }
        };
        p.name = fresh;
        segment.get_mut(id)?.body = p.encode()?;
    }
    Ok(())
}

/// The type of the list
pub const COLLECTION: &str = "B0556F58-EE09-46A7-B18F-E296F48E5B13";

/// The type of the table beside it
pub const COMPANION: &str = "E276745D-D84E-40D5-88BC-8C94DD4ACCDF";

/// Where a list states the last place that is taken, and its parameters
const LAST: usize = 19;
const MEMBERS: usize = 35;

/// The numbers of a list and its table, and of the parameters in the list
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    /// The list
    pub id: u64,
    /// The table
    pub companion: u64,
    /// The parameters in the list
    pub members: Vec<u64>,
}

/// Reads the lists of parameters, one for each component
pub fn collections(segment: &Segment) -> Result<Vec<Collection>> {
    segment
        .all_of(COLLECTION)
        .into_iter()
        .map(collection)
        .collect()
}

fn collection(record: &Record) -> Result<Collection> {
    let mut r = Reader::new(&record.body);
    ensure!(
        r.take(10)? == [0; 10],
        "the list of parameters has another start"
    );
    // a number and a counter that the table does not depend on
    r.take(13)?;
    let companion = r.reference()?.ok_or_eyre("the list has no table")?;
    r.take(1)?;
    let members = (0..r.count(11)?)
        .map(|_| r.reference()?.ok_or_eyre("the list has a gap"))
        .collect::<Result<_>>()?;
    Ok(Collection {
        id: record.id,
        companion,
        members,
    })
}

/// Puts parameters at the end of a list, and tells the list the last place that is taken
pub fn append(segment: &mut Segment, to: &Collection, ids: &[u64], last: u32) -> Result<()> {
    let body = &mut segment.get_mut(to.id)?.body;
    let end = MEMBERS + 4 + 11 * to.members.len();
    ensure!(body.len() >= end, "the list of parameters is too short");
    body[LAST..LAST + 4].copy_from_slice(&last.to_le_bytes());
    let total = u32::try_from(to.members.len() + ids.len())?;
    body[MEMBERS..MEMBERS + 4].copy_from_slice(&total.to_le_bytes());
    let mut added = Writer::default();
    for &id in ids {
        added.reference(id);
    }
    body.splice(end..end, added.0);
    Ok(())
}

/// Makes the only list hold other parameters, and tells it the last place that is taken
pub fn replace(segment: &mut Segment, ids: &[u64], last: u32) -> Result<()> {
    let all = collections(segment)?;
    let [of] = all.as_slice() else {
        bail!("{} lists of parameters", all.len());
    };
    let body = &mut segment.get_mut(of.id)?.body;
    let end = MEMBERS + 4 + 11 * of.members.len();
    ensure!(body.len() >= end, "the list of parameters is too short");
    body.splice(MEMBERS + 4..end, []);
    let none = Collection {
        members: Vec::new(),
        ..of.clone()
    };
    append(segment, &none, ids, last)
}

/// The last place that is taken in a list
pub fn last_place(segment: &Segment, of: &Collection) -> Result<u32> {
    Reader::at(&segment.get(of.id)?.body, LAST).u32()
}

/// The entries of a table by number, after a check of the numbers that stand before them
pub fn read(segment: &Segment, of: &Collection) -> Result<BTreeMap<u64, String>> {
    let mut r = Reader::new(&segment.get(of.companion)?.body);
    ensure!(
        r.take(8)? == [0; 8] && r.u8()? == 1,
        "the table has another start"
    );
    let total = r.count(15)?;
    let mut listed = Vec::with_capacity(total);
    for _ in 0..total {
        listed.push(r.reference()?.ok_or_eyre("the table has a gap")?);
        r.take(4)?;
    }
    ensure!(
        listed.first() == Some(&of.id),
        "the table does not name its list first"
    );
    r.take(1)?;
    let mut names = BTreeMap::new();
    for _ in 0..r.count(15)? {
        let name = r.utf16()?;
        let id = r.reference()?.ok_or_eyre("a name has no parameter")?;
        ensure!(
            names.insert(id, name).is_none(),
            "parameter {id} has two names"
        );
    }
    ensure!(r.left() == 0, "bytes follow the table");
    Ok(names)
}

/// Fills the tables from the names that the parameters hold, and says how many names they have now
pub fn fill(segment: &mut Segment) -> Result<usize> {
    let mut bound = 0;
    for of in collections(segment)? {
        let mut names = BTreeMap::new();
        let mut taken = BTreeMap::new();
        for &id in &of.members {
            let name = Parameter::read(segment, id)?.name;
            if let Some(first) = taken.insert(name.to_ascii_lowercase(), name.clone()) {
                return Err(NameError::Conflict(first, name).into());
            }
            ensure!(id != of.id && id != of.companion, "the list holds itself");
            ensure!(
                names.insert(id, name).is_none(),
                "parameter {id} is in the list twice"
            );
        }
        bound += names.len();
        segment.get_mut(of.companion)?.body = encode(of.id, &names)?;
    }
    Ok(bound)
}

/// Checks that each table holds the name of each parameter in its list and no other, and says how
/// many there are
pub fn check(segment: &Segment) -> Result<usize> {
    let mut bound = 0;
    for list in collections(segment)? {
        ensure!(
            segment.type_of(segment.get(list.companion)?).guid == COMPANION,
            "wrong parameter table type"
        );
        let mut table = read(segment, &list)?;
        for &id in &list.members {
            let (own, listed) = (Parameter::read(segment, id)?.name, table.remove(&id));
            ensure!(
                listed.as_ref() == Some(&own),
                "{id} is {own} and not {listed:?}"
            );
        }
        ensure!(table.is_empty(), "the table names others: {table:?}");
        bound += list.members.len();
    }
    Ok(bound)
}

/// The table for a list and its parameters, in the order of their numbers
fn encode(list: u64, names: &BTreeMap<u64, String>) -> Result<Vec<u8>> {
    let mut out = Writer::default();
    out.zeros(8).u8(1).count(names.len() + 1)?;
    for &id in std::iter::once(&list).chain(names.keys()) {
        out.reference(id).zeros(4);
    }
    out.zeros(1).count(names.len())?;
    for (&id, name) in names {
        out.utf16(name)?.reference(id);
    }
    Ok(out.0)
}
