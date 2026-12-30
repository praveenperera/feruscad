//! The records of a part under other numbers, so that several parts fit into one design
//!
//! A record names others by references, by bare numbers and by numbers in texts. It names steps by
//! lasting numbers, which are not those of records. The layout of its kind tells which is which

use eyre::{Result, bail};

use super::super::bytes::Writer;
use super::super::segment::HEADER;
use super::layout::{Design, Place, Value, key};

/// How the numbers of a part change
#[derive(Clone, Copy, Debug)]
pub struct Shift {
    /// What the numbers of the records of its component grow by
    pub records: u64,
    /// What the lasting numbers of its steps grow by
    pub steps: u64,
}

impl Shift {
    /// The new number of a record of the component
    pub fn record(self, id: u64) -> u64 {
        id + self.records
    }

    /// The new lasting number of a step
    pub fn step(self, identity: u64) -> u64 {
        identity + self.steps
    }
}

/// A record with new numbers, and without its second header
#[derive(Clone, Debug)]
pub struct Moved {
    /// Its values
    pub body: Vec<u8>,
    /// Where the second header goes
    pub second: Option<usize>,
}

/// Gives a record of a component its new numbers
pub fn moved(design: &Design, id: u64, by: Shift) -> Result<Moved> {
    // all files have the records of the design under the same numbers
    let new = |other: u64| match design.place(other)? {
        Place::Design => Ok(other),
        Place::Component => Ok(by.record(other)),
        Place::Root | Place::Assembly => {
            bail!(
                "record {id} names the {} {other}, which a component does not have",
                design.name(other)?
            )
        }
    };
    let read = design.read(id)?;
    let mut changes = Vec::new();
    for own in read.found() {
        let mut out = Writer::default();
        match own.value {
            Value::Reference(Some(id)) => out.reference(new(id)?),
            Value::Number(id) => out.u64(new(id)?),
            Value::NumberText(id) => out.utf16(&new(id)?.to_string())?,
            Value::Own => out.utf16(&key(new(id)?))?,
            Value::Step(step) => out.u64(by.step(step)),
            Value::StepToken(step) => out.ascii(&by.step(step).to_string())?,
            Value::Reference(None)
            | Value::Across(_)
            | Value::Long(_)
            | Value::Word(_)
            | Value::Text(_)
            | Value::Many => continue,
        };
        changes.push((own.at.clone(), out.0));
    }
    let (mut body, second) = read.changed(changes)?;
    if let Some(at) = second {
        body.drain(at..at + HEADER);
    }
    Ok(Moved { body, second })
}

#[cfg(test)]
mod tests;
