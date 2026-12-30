//! The identities in the records of a part, which have to differ from those of other parts

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, ensure};

use super::super::segment::Segment;

/// How many bytes an identity has as UTF-16
const LONG: usize = 2 * SHORT;
const SHORT: usize = 36;

/// Identities that are the same in all files start like this
const COMMON: &str = "00000000-";

/// Another identity for each number, which only depends on the first one
pub fn varied(identity: &str, number: u32) -> Result<String> {
    // the factor spreads small numbers over all digits
    const SPREAD: u32 = 0x9e37_79b1;
    let (first, rest) = identity.split_at_checked(8).ok_or_eyre("no identity")?;
    let first = u32::from_str_radix(first, 16)? ^ number.wrapping_mul(SPREAD);
    Ok(format!("{first:08x}{rest}"))
}

/// Where identities start in some values, with their texts
fn identities(values: &[u8]) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(own) = values.get(at..at + LONG) {
        match text(own) {
            Some(text) => {
                found.push((at, text));
                at += LONG;
            }
            None => at += 1,
        }
    }
    found
}

fn text(values: &[u8]) -> Option<String> {
    let mut out = String::with_capacity(SHORT);
    for (place, unit) in values.as_chunks::<2>().0.iter().enumerate() {
        let own = char::from(unit[0]);
        let fits = match place {
            8 | 13 | 18 | 23 => own == '-',
            _ => own.is_ascii_hexdigit(),
        };
        if !fits || unit[1] != 0 {
            return None;
        }
        out.push(own);
    }
    Some(out)
}

/// The new identities of a part
#[derive(Clone, Debug)]
pub struct Renamed {
    number: u32,
    /// The materials, which the design has already
    known: BTreeMap<String, String>,
}

/// The type of the record with the materials of a design
const MATERIALS: &str = "2C54F6D6-5C2B-4C4A-89A2-2AB486EF152D";

impl Renamed {
    /// Gives the part with a number its own identities, and the materials of the design
    pub fn new(number: u32, part: &Segment, design: &Segment) -> Result<Self> {
        let of = |segment: &Segment| -> Result<Vec<String>> {
            let found = identities(&segment.only(MATERIALS)?.body).into_iter();
            Ok(found.map(|own| own.1).collect())
        };
        let (own, all) = (of(part)?, of(design)?);
        ensure!(own.len() == all.len(), "a part has other materials");
        Ok(Self {
            number,
            known: own.into_iter().zip(all).collect(),
        })
    }

    /// The new form of an identity
    pub fn of(&self, identity: &str) -> Result<String> {
        if let Some(known) = self.known.get(identity) {
            return Ok(known.clone());
        }
        if identity.starts_with(COMMON) {
            return Ok(identity.to_owned());
        }
        varied(identity, self.number)
    }

    /// Changes all identities in some values
    pub fn apply(&self, values: &mut [u8]) -> Result<()> {
        for (at, old) in identities(values) {
            let new = self.of(&old)?;
            for (unit, byte) in values[at..at + LONG]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(new.bytes())
            {
                unit[0] = byte;
            }
        }
        Ok(())
    }
}
