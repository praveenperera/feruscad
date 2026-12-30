//! Small designs that tests make by hand

use eyre::{OptionExt, Result, eyre};

use super::super::super::bytes::Writer;
use super::super::super::segment::{Segment, Type};
use super::LAYOUTS;

/// A record as its number, its kind, its values and where a second header goes in them
pub type Own<'a> = (u64, &'a str, Vec<u8>, Option<usize>);

/// More than all numbers of records in tests
const NEXT: u64 = 0x1_0000;

/// A design without records
fn blank() -> Result<Segment> {
    let mut meta = Writer::default();
    meta.ascii("")?.u32(0).utf16("")?.u32(0).u32(0);
    meta.ascii("")?.ascii("")?.zeros(8);
    // no types, no names and no places of records
    meta.zeros(4 * 4).u64(NEXT).zeros(8);
    Segment::read(&meta.0, &[])
}

/// The type with a layout
pub fn kind(name: &str) -> Result<Type> {
    let layouts = LAYOUTS.as_ref().map_err(|error| eyre!("{error:#}"))?;
    let mut all = layouts.kinds.iter();
    let own = all.find(|(_, kind)| layouts.of(**kind).name == name);
    let (&(guid, version), _) = own.ok_or_eyre(format!("no kind {name}"))?;
    Ok(Type {
        guid: guid.to_owned(),
        base: String::new(),
        version,
        module: "Test".to_owned(),
    })
}

/// A design with some records
pub fn segment(records: Vec<Own>) -> Result<Segment> {
    let mut segment = blank()?;
    for (id, name, body, second) in records {
        let kind = kind(name)?;
        segment.add(id, &kind, body, second.map(|at| (&kind, at)))?;
    }
    Ok(segment)
}
