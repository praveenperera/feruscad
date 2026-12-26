//! Changes one size inside a file that Inventor saved, and keeps everything else as it was
//!
//! This is the other way to a native file: start from one that Inventor made, so that all segments that nobody has
//! described are there. The solid in the file stays the old one until Inventor updates it

use color_eyre::eyre::{Result, ensure, eyre};

use crate::{
    bytes::{Id, Reader},
    class,
    document::{Container, Segment},
    records::CM,
};

/// Reads a length parameter in millimetres
pub fn length(file: &[u8], name: &str) -> Result<f64> {
    let segment = design(&Container::read(file)?)?;
    let found = find(&segment, name)?;
    let mut r = Reader::new(&segment.bulk.records[found.record].payload[found.values..]);
    Ok(f64::from_le_bytes(r.array()?) * CM)
}

fn design(container: &Container) -> Result<Segment> {
    let mut segments = container
        .segments()?
        .into_iter()
        .filter(|segment| segment.kind == "PmDcSegmentType");
    match (segments.next(), segments.next()) {
        (Some(segment), None) => Ok(segment),
        _ => Err(eyre!("a part has one design segment")),
    }
}

/// Gives a length parameter a new value in millimetres. Its formula has to be a plain number
pub fn set_length(file: &[u8], name: &str, mm: f64) -> Result<Vec<u8>> {
    let container = Container::read(file)?;
    let mut segment = design(&container)?;
    let parameter = find(&segment, name)?;
    let number = parameter.formula - 1;
    ensure!(
        segment
            .bulk
            .records
            .get(number)
            .is_some_and(|record| record.id == class::NUMBER),
        "{name} has a formula, and this only changes plain numbers"
    );
    let value = (mm / CM).to_le_bytes();
    let mut put = |record: usize, at: usize| {
        segment.bulk.records[record].payload[at..at + 8].copy_from_slice(&value)
    };
    put(parameter.record, parameter.values);
    put(parameter.record, parameter.values + 8);
    // after the head and the unit
    put(number, 10);
    container.with_segment(&segment).write()
}

struct Found {
    record: usize,
    /// Offset of the nominal value, which the model value follows
    values: usize,
    /// Number of the formula, counted from one
    formula: usize,
}

fn find(segment: &Segment, name: &str) -> Result<Found> {
    let start = match segment.meta.version().major() {
        15..=22 => 22,
        23..=24 => 26,
        25..=27 => 30,
        28..=30 => 34,
        major => {
            return Err(eyre!(
                "parameters of version {major} are laid out in another way"
            ));
        }
    };
    let wanted: Vec<_> = name.encode_utf16().collect();
    let read = |payload: &[u8]| -> Result<Option<(usize, usize)>> {
        let mut r = Reader::new(payload);
        r.take(start)?;
        if r.utf16()? != wanted {
            return Ok(None);
        }
        r.take(8)?;
        let formula = r.u32()? & !(1 << 31);
        Ok(Some((r.position(), formula as usize)))
    };
    let of_class = |id: Id| {
        segment
            .bulk
            .records
            .iter()
            .enumerate()
            .filter(move |(_, record)| record.id == id)
    };
    for (record, payload) in
        of_class(class::PARAMETER).map(|(index, record)| (index, &record.payload))
    {
        if let Some((values, formula)) = read(payload)? {
            ensure!(
                formula > 0 && values + 16 <= payload.len(),
                "{name} is cut short"
            );
            return Ok(Found {
                record,
                values,
                formula,
            });
        }
    }
    Err(eyre!("there is no parameter {name}"))
}
