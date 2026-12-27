//! The `M` stream of a segment: which blocks its `B` stream holds, and of which types

use eyre::{Context as _, Result, ensure};

use super::super::bytes::{Id, Reader, Writer};
use super::Version;

const REVERSE_SECTIONS: usize = 7;
const LAST_SECTION: usize = 72;

/// One entry of the block table
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// Whether the bulk stream holds the block at all
    pub stored: bool,
    /// Length of its payload in bytes
    pub len: u32,
}

/// One entry of the type table
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeEntry {
    /// The class of the records that select this entry
    pub id: Id,
    /// A number that the class has in every segment
    pub revision: u16,
    /// How many direct bases the class has, which section 5 then names
    pub bases: u32,
    /// Zero in every measured entry
    pub reserved: u16,
    /// How many records of the class this segment and all segments before it in the registry store
    pub total: u32,
}

/// One of the sections 5 to 11, whose items are mostly unknown
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// A count in some sections and something else in others
    pub discriminator: u32,
    /// The bytes as stored
    pub payload: Vec<u8>,
}

/// A whole `M` stream
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Text that names the version of the stream
    pub marker: Vec<u8>,
    /// Version number, eight header values
    pub header: [u8; 18],
    /// Name of the segment
    pub name: Vec<u16>,
    /// Identifier that joins the segment to the registry
    pub segment: Id,
    /// The last number that a record was given, then two of unknown use
    pub state: [u32; 3],
    /// When the segment was made and saved, as text
    pub times: [Vec<u8>; 2],
    /// Number of records, a number of groups, one more than there are outside references, and a number of unknown use
    pub body_header: [u8; 14],
    /// Section 1
    pub blocks: Vec<Block>,
    /// Section 2: for each save the place of its revision, and the last number given before it
    pub section2: Vec<[u8; 10]>,
    /// Section 3, whose items are unknown
    pub section3: Vec<[u8; 28]>,
    /// Section 4
    pub types: Vec<TypeEntry>,
    /// Sections 5 to 11
    pub reverse: [Section; REVERSE_SECTIONS],
    /// Identifier at the very end, which is the same in all measured segments
    pub terminal: Id,
}

impl Meta {
    /// Reads a stream of metadata version 8
    pub fn read(stream: &[u8]) -> Result<Self> {
        let mut r = Reader::new(stream);
        let count = r.count()?;
        let marker = r.take(count)?.to_vec();
        ensure!(
            marker == b"RSe Meta Stream Version 8",
            "only version 8 is supported"
        );
        let header = r.array()?;
        let name = r.utf16()?;
        let segment = r.id()?;
        let state = [r.u32()?, r.u32()?, r.u32()?];
        let mut time = || -> Result<_> {
            let count = r.count()?;
            Ok(r.take(count)?.to_vec())
        };
        let times = [time()?, time()?];
        let body = super::unpack(&mut r)?;

        // sections 5 to 11 can only be found from the end, as each one tells the length of the one before it
        let mut end = body
            .len()
            .checked_sub(16)
            .ok_or_else(|| eyre::eyre!("the body is too short"))?;
        let terminal = Reader::new(&body[end..]).id()?;
        let mut len = LAST_SECTION;
        let mut reverse = Vec::with_capacity(REVERSE_SECTIONS);
        for section in (5..=11).rev() {
            let start = end.checked_sub(len).filter(|start| *start >= 8);
            let start =
                start.ok_or_else(|| eyre::eyre!("section {section} starts before the body"))?;
            let mut head = Reader::new(&body[start - 8..start]);
            let previous = head.count()?;
            reverse.push(Section {
                discriminator: head.u32()?,
                payload: body[start..end].to_vec(),
            });
            if section > 5 {
                len = previous
                    .checked_sub(4)
                    .ok_or_else(|| eyre::eyre!("section {section} is cut"))?;
                end = start - 8;
            } else {
                end = start - 4;
            }
        }
        reverse.reverse();

        let mut r = Reader::new(&body[..end]);
        let body_header = r.array()?;
        let blocks = counted(&mut r, |r| {
            let word = r.u32()?;
            Ok(Block {
                stored: word >> 31 == 1,
                len: word & 0x7fff_ffff,
            })
        })
        .context("section 1")?;
        let section2 = counted(&mut r, Reader::array).context("section 2")?;
        let section3 = counted(&mut r, Reader::array).context("section 3")?;
        let types = counted(&mut r, |r| {
            Ok(TypeEntry {
                id: r.id()?,
                revision: r.u16()?,
                bases: r.u32()?,
                reserved: r.u16()?,
                total: r.u32()?,
            })
        })
        .context("section 4")?;
        r.finish().context("between sections 4 and 5")?;
        let meta = Self {
            marker,
            header,
            name,
            segment,
            state,
            times,
            body_header,
            blocks,
            section2,
            section3,
            types,
            reverse: reverse
                .try_into()
                .expect("the loop above pushes seven sections"),
            terminal,
        };
        ensure!(
            meta.body() == body,
            "the metadata does not write back the same bytes"
        );
        Ok(meta)
    }

    /// The version that the registry repeats for this segment
    pub fn version(&self) -> Version {
        Version(self.header[10..18].try_into().expect("eight bytes"))
    }

    /// Writes the head and the packed body
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.len(self.marker.len())
            .put(&self.marker)
            .put(&self.header)
            .utf16(&self.name);
        w.put(&self.segment.0);
        for value in self.state {
            w.u32(value);
        }
        for time in &self.times {
            w.len(time.len()).put(time);
        }
        super::pack(&mut w, &self.body());
        w.into_bytes()
    }

    fn body(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(&self.body_header);
        put_counted(&mut w, &self.blocks, 4, |w, block| {
            w.u32(u32::from(block.stored) << 31 | block.len);
        });
        put_counted(&mut w, &self.section2, 10, |w, item| {
            w.put(item);
        });
        put_counted(&mut w, &self.section3, 28, |w, item| {
            w.put(item);
        });
        put_counted(&mut w, &self.types, 28, |w, item| {
            w.put(&item.id.0)
                .u16(item.revision)
                .u32(item.bases)
                .u16(item.reserved)
                .u32(item.total);
        });
        let mut previous = None;
        for section in &self.reverse {
            if let Some(len) = previous {
                w.len(len + 4);
            }
            w.u32(section.discriminator).put(&section.payload);
            previous = Some(section.payload.len());
        }
        w.put(&self.terminal.0);
        w.into_bytes()
    }
}

fn counted<'a, T>(
    r: &mut Reader<'a>,
    mut item: impl FnMut(&mut Reader<'a>) -> Result<T>,
) -> Result<Vec<T>> {
    let start = r.position();
    let count = r.count()?;
    let items = (0..count).map(|_| item(r)).collect::<Result<_>>()?;
    let len = r.position() - start;
    let span = r.count()?;
    ensure!(span == len, "the section says {span} bytes and holds {len}");
    Ok(items)
}

fn put_counted<T>(w: &mut Writer, items: &[T], size: usize, mut put: impl FnMut(&mut Writer, &T)) {
    w.len(items.len());
    for item in items {
        put(w, item);
    }
    w.len(4 + items.len() * size);
}
