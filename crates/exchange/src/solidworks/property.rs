//! OLE property sets, as MS-OLEPS lays them out

use eyre::{Result, ensure};

/// Windows Latin 1, whose first half is ASCII
const CODE_PAGE: u16 = 1252;
const DICTIONARY: u32 = 0;
const CODE_PAGE_ID: u32 = 1;
/// The first number that a named property can have
const FIRST_NAMED: u32 = 2;

/// The format of a section
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Summary,
    Document,
    Custom,
}

impl Format {
    // a GUID stores its first three fields little-endian
    fn guid(self) -> [u8; 16] {
        let document = |first: u8| {
            [
                first, 0xd5, 0xcd, 0xd5, 0x9c, 0x2e, 0x1b, 0x10, 0x93, 0x97, 0x08, 0x00, 0x2b,
                0x2c, 0xf9, 0xae,
            ]
        };
        match self {
            Self::Summary => [
                0xe0, 0x85, 0x9f, 0xf2, 0xf9, 0x4f, 0x68, 0x10, 0xab, 0x91, 0x08, 0x00, 0x2b, 0x27,
                0xb3, 0xd9,
            ],
            Self::Document => document(0x02),
            Self::Custom => document(0x05),
        }
    }
}

/// A saved value
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Text(String),
    /// Ticks of 100 nanoseconds since 1601
    Time(u64),
}

/// One section: numbered values for the standard formats, or named ones
#[derive(Debug, Clone, PartialEq)]
pub enum Section {
    Standard(Format, Vec<(u32, Value)>),
    Named(Vec<(String, Value)>),
}

/// A whole stream
pub fn stream(sections: &[Section]) -> Result<Vec<u8>> {
    const HEADER: usize = 28;
    const ENTRY: usize = 20;
    let bodies = sections
        .iter()
        .map(Section::body)
        .collect::<Result<Vec<_>>>()?;
    let mut out = vec![0xfe, 0xff, 0, 0];
    // Windows, and no class
    out.extend(2_u32.to_le_bytes());
    out.extend([0; 16]);
    out.extend((sections.len() as u32).to_le_bytes());
    let mut at = HEADER + ENTRY * sections.len();
    for (section, body) in sections.iter().zip(&bodies) {
        out.extend(section.format().guid());
        out.extend((at as u32).to_le_bytes());
        at += body.len();
    }
    out.extend(bodies.concat());
    Ok(out)
}

impl Section {
    fn format(&self) -> Format {
        match self {
            Self::Standard(format, _) => *format,
            Self::Named(_) => Format::Custom,
        }
    }

    fn body(&self) -> Result<Vec<u8>> {
        let mut values = Vec::new();
        let mut page = 2_u32.to_le_bytes().to_vec();
        page.extend(CODE_PAGE.to_le_bytes());
        values.push((CODE_PAGE_ID, padded(page)));
        match self {
            Self::Standard(_, entries) => {
                for (id, value) in entries {
                    values.push((*id, value.bytes()?));
                }
            }
            Self::Named(entries) => {
                let mut names = (entries.len() as u32).to_le_bytes().to_vec();
                for (id, (name, value)) in (FIRST_NAMED..).zip(entries) {
                    names.extend(id.to_le_bytes());
                    names.extend(text(name)?);
                    values.push((id, value.bytes()?));
                }
                values.insert(0, (DICTIONARY, padded(names)));
            }
        }
        let mut at = 8 + 8 * values.len();
        let size = at + values.iter().map(|(_, bytes)| bytes.len()).sum::<usize>();
        let mut out = Vec::with_capacity(size);
        out.extend((size as u32).to_le_bytes());
        out.extend((values.len() as u32).to_le_bytes());
        for (id, bytes) in &values {
            out.extend(id.to_le_bytes());
            out.extend((at as u32).to_le_bytes());
            at += bytes.len();
        }
        out.extend(values.into_iter().flat_map(|(_, bytes)| bytes));
        Ok(out)
    }
}

impl Value {
    fn bytes(&self) -> Result<Vec<u8>> {
        let (kind, value): (u32, _) = match self {
            Self::Text(value) => (0x1e, text(value)?),
            Self::Time(ticks) => (0x40, ticks.to_le_bytes().to_vec()),
        };
        let mut out = kind.to_le_bytes().to_vec();
        out.extend(value);
        Ok(padded(out))
    }
}

/// Text after its length, which counts the zero at the end
fn text(value: &str) -> Result<Vec<u8>> {
    ensure!(
        value.is_ascii() && !value.contains('\0'),
        "a property must be plain ASCII text"
    );
    let mut out = (value.len() as u32 + 1).to_le_bytes().to_vec();
    out.extend(value.bytes());
    out.push(0);
    Ok(out)
}

fn padded(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}
