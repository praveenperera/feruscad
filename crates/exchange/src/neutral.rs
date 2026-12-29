//! Closed solids from the open formats that FerusCAD reads itself

mod fcstd;
mod iges;
mod parasolid;

use feruscad_files::FileUnit;
use feruscad_kernel::{Painted, Placement};

use crate::{ExchangeError, Format, Inventory, Item, Model, Outcome, Refusal, Transfer};

/// One usable solid with a placement for each of its occurrences
#[derive(Debug)]
pub(super) struct Definition {
    pub shape: Painted,
    pub places: Vec<Placement>,
    /// The inventory already lists colors that could not be applied
    pub lost_colors: bool,
}

/// Recognize a file by its own signature, whatever its name says
pub(super) fn detect(bytes: &[u8]) -> Option<Format> {
    if bytes.starts_with(b"PK") {
        let package = zip_names(bytes).any(|name| name == b"3D/3dmodel.model");
        let document = zip_names(bytes).any(|name| name == b"Document.xml");
        return (document && !package).then_some(Format::Fcstd);
    }
    if is_iges(bytes) {
        return Some(Format::Iges);
    }
    transmission(bytes)
}

/// Trust the extension of a file without a readable signature, so its own reader explains the fault
pub(super) fn claimed(name: &str, bytes: &[u8]) -> Option<Format> {
    let format = Format::from_extension(name.rsplit_once('.')?.1)?;
    if !matches!(
        format,
        Format::Xt | Format::Xb | Format::Iges | Format::Fcstd
    ) {
        return None;
    }
    // another package under a FreeCAD name goes to the reader of that package
    let other = zip_names(bytes).any(|name| name == b"[Content_Types].xml");
    (!other).then_some(format)
}

/// Entry names in the central directory. The format reader checks the archive itself
fn zip_names(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    const RECORD: &[u8] = b"PK\x01\x02";
    let starts = bytes
        .windows(RECORD.len())
        .enumerate()
        .filter(|(_, window)| *window == RECORD);
    starts.filter_map(|(at, _)| {
        let length = bytes.get(at + 28..at + 30)?;
        let length = usize::from(u16::from_le_bytes([length[0], length[1]]));
        bytes.get(at + 46..at + 46 + length)
    })
}

/// The first record of an IGES file has `S` in column 73 and the number 1 behind it
fn is_iges(bytes: &[u8]) -> bool {
    bytes.get(72) == Some(&b'S')
        && bytes
            .get(73..80)
            .is_some_and(|n| n.ends_with(b"1") && n[..6].iter().all(|b| matches!(b, b' ' | b'0')))
        && bytes.get(80).is_none_or(u8::is_ascii_whitespace)
}

fn transmission(bytes: &[u8]) -> Option<Format> {
    const END: &[u8] = b"**END_OF_HEADER";
    let mut data = bytes.trim_ascii_start();
    if data.starts_with(b"**") {
        let end = data.windows(END.len()).position(|line| line == END)?;
        let rest = &data[end..];
        let line = rest.iter().position(|&b| b == b'\n')?;
        data = rest[line + 1..].trim_ascii_start();
    }
    if data.starts_with(b"PS\0\0") {
        return Some(Format::Xb);
    }
    let start = data.strip_prefix(b"T")?;
    let start = &start[..start.len().min(32)];
    let title = b": TRANSMIT FILE";
    start
        .windows(title.len())
        .any(|text| text == title)
        .then_some(Format::Xt)
}

pub(super) fn open(
    name: &str,
    bytes: &[u8],
    format: Format,
    unit: Option<FileUnit>,
    expanded_bytes: usize,
) -> Result<(Inventory, Model), ExchangeError> {
    let label = match format {
        Format::Iges => "IGES",
        Format::Fcstd => "FreeCAD",
        _ => "Parasolid",
    };
    if unit.is_some() {
        return Err(Refusal::InvalidInput {
            message: format!("{label} units come from the file"),
        }
        .into());
    }
    let mut found = Found {
        inventory: Inventory::new(name, format, None),
        definitions: Vec::new(),
    };
    match format {
        Format::Iges => iges::read(bytes, &mut found)?,
        Format::Fcstd => fcstd::read(bytes, expanded_bytes, &mut found)?,
        _ => parasolid::read(bytes, &mut found)?,
    }
    let Found {
        inventory,
        definitions,
    } = found;
    if inventory.items.is_empty() {
        return Err(ExchangeError::InvalidSource {
            reason: Refusal::InvalidInput {
                message: format!("the {label} file has no closed solid"),
            },
            inventory: Box::new(inventory),
        });
    }
    Ok((inventory, Model::Neutral(definitions)))
}

/// The inventory together with the geometry behind each of its items
struct Found {
    inventory: Inventory,
    definitions: Vec<Option<Definition>>,
}

/// Whether an item is certainly a finished part of the file
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Part,
    /// It can also be the input of another item, so a whole file cannot count it
    Unclear,
}

impl Found {
    fn next_id(&self) -> String {
        format!("body-{}", self.inventory.items.len() + 1)
    }

    /// Lists a solid that can be selected and returns its ID
    fn solid(&mut self, name: String, role: Role, definition: Definition) -> String {
        let id = self.next_id();
        let places = definition.places.len();
        let Inventory {
            definitions,
            occurrences,
            ..
        } = &mut self.inventory;
        match role {
            Role::Part => {
                definitions.known += 1;
                occurrences.known += places;
            }
            Role::Unclear => {
                definitions.unknown += 1;
                occurrences.unknown += places;
            }
        }
        self.inventory.items.push(Item {
            id: id.clone(),
            name,
            occurrences: occurrence_ids(&id, places),
            missing: None,
        });
        self.definitions.push(Some(definition));
        id
    }

    /// Lists geometry that the file has and this reader cannot give
    fn missing(&mut self, name: String, places: usize, reason: &'static str, why: String) {
        let id = self.next_id();
        self.inventory.definitions.incomplete += 1;
        self.inventory.occurrences.incomplete += places;
        self.inventory
            .transfers
            .push(Transfer::imported(&id, "solid", Outcome::Missing, reason).detail(why.as_str()));
        self.inventory.items.push(Item {
            occurrences: occurrence_ids(&id, places),
            id,
            name,
            missing: Some(why),
        });
        self.definitions.push(None);
    }

    fn note(&mut self, transfer: Transfer) {
        self.inventory.transfers.push(transfer);
    }
}

fn occurrence_ids(id: &str, places: usize) -> Vec<String> {
    (1..=places).map(|n| format!("{id}.{n}")).collect()
}

fn damaged(error: impl std::fmt::Display) -> ExchangeError {
    Refusal::InvalidInput {
        message: error.to_string(),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::{claimed, detect};
    use crate::Format;

    #[test]
    fn signatures_win_over_names_and_names_only_explain_faults() {
        let header = format!("{:<72}S      1\n", "0 an IGES title can look like DXF");
        assert_eq!(detect(header.as_bytes()), Some(Format::Iges));
        let padded = header.replace("S      1", "S0000001");
        assert_eq!(detect(padded.as_bytes()), Some(Format::Iges));
        let second = header.replace("S      1", "S     11");
        assert_eq!(detect(second.as_bytes()), None);
        assert_eq!(detect(b"PS\0\0\0\x33: TRANSMIT"), Some(Format::Xb));
        let text = b"T51 : TRANSMIT FILE created by modeller version 1300000";
        assert_eq!(detect(text), Some(Format::Xt));
        let headed = [b"**ABC\r\n**END_OF_HEADER***\r\n".as_slice(), text].concat();
        assert_eq!(detect(&headed), Some(Format::Xt));
        // words that only start like a transmission
        for other in ["Title of a page", "**ABC", "ISO-10303-21;", "PK\x03\x04"] {
            assert_eq!(detect(other.as_bytes()), None, "{other}");
        }
        for (name, format) in [
            ("a.X_T", Some(Format::Xt)),
            ("a.x_b", Some(Format::Xb)),
            ("a.IGS", Some(Format::Iges)),
            ("a.iges", Some(Format::Iges)),
            ("a.FCStd", Some(Format::Fcstd)),
            ("a.step", None),
            ("iges", None),
        ] {
            assert_eq!(claimed(name, b"damaged"), format, "{name}");
        }
    }
}
