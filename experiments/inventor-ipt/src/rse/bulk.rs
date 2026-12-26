//! The `B` stream of a segment: its records, one for each stored block of the metadata

use color_eyre::eyre::{Context as _, Result, bail, ensure};

use super::{Packing, meta::Meta};
use crate::bytes::{Id, Reader, Writer};

/// One record with the envelope that Inventor puts around it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Place of its block in the metadata
    pub block: usize,
    /// Index into the type table
    pub type_index: usize,
    /// Class of the record
    pub id: Id,
    /// The content
    pub payload: Vec<u8>,
    /// Whether the length is repeated behind the payload, which has zero otherwise
    pub repeats_len: bool,
    /// Extra properties that segments from version 19 on put behind a record
    pub trailer: Vec<u8>,
}

/// A whole `B` stream
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bulk {
    /// Identifier or checksum in front, whose use is unknown
    pub prefix: [u8; 16],
    /// Low byte of the form
    pub envelope: u8,
    /// How the body is packed
    pub packing: Packing,
    /// All records in the order of their blocks
    pub records: Vec<Record>,
    /// What follows the last record
    pub trailer: Vec<u8>,
}

impl Bulk {
    /// Reads a stream with the tables of its metadata
    pub fn read(stream: &[u8], meta: &Meta) -> Result<Self> {
        let mut r = Reader::new(stream);
        let prefix = r.array()?;
        let envelope = r.u8()?;
        let (packing, body) = Packing::read(&mut r)?;
        let mut r = Reader::new(&body);
        let mut records = Vec::new();
        for (block, entry) in meta
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.stored)
        {
            let selector = r.u32()? as usize;
            let page = selector >> 8;
            ensure!(
                (1..=0xff).contains(&page),
                "record {block} has the selector {selector:#x}"
            );
            let type_index = (page - 1) * 256 + (selector & 0xff);
            let Some(kind) = meta.types.get(type_index) else {
                bail!(
                    "record {block} selects type {type_index} of {}",
                    meta.types.len()
                );
            };
            let payload = r.take(entry.len as usize)?.to_vec();
            let repeated = r.u32()?;
            ensure!(
                repeated == 0 || repeated == entry.len,
                "record {block} repeats the length as {repeated}"
            );
            let start = r.position();
            if meta.version().major() > 18 {
                skip_trailer(&mut r).with_context(|| format!("trailer of record {block}"))?;
            }
            let trailer = body[start..r.position()].to_vec();
            records.push(Record {
                block,
                type_index,
                id: kind.id,
                payload,
                repeats_len: repeated != 0,
                trailer,
            });
        }
        let trailer = r.rest().to_vec();
        ensure!(trailer.starts_with(&[0xff; 4]), "the end mark is missing");
        let bulk = Self {
            prefix,
            envelope,
            packing,
            records,
            trailer,
        };
        ensure!(
            bulk.body() == body,
            "the records do not write back the same bytes"
        );
        Ok(bulk)
    }

    /// Writes the stream
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(&self.prefix).u8(self.envelope);
        self.packing.write(&mut w, &self.body());
        w.into_bytes()
    }

    fn body(&self) -> Vec<u8> {
        let mut body = Writer::default();
        for record in &self.records {
            body.len(((record.type_index / 256 + 1) << 8) | (record.type_index % 256))
                .put(&record.payload);
            body.len(if record.repeats_len {
                record.payload.len()
            } else {
                0
            })
            .put(&record.trailer);
        }
        body.put(&self.trailer);
        body.into_bytes()
    }
}

fn skip_trailer(r: &mut Reader<'_>) -> Result<()> {
    match r.u8()? {
        0 => return Ok(()),
        1 => {}
        other => bail!("the presence byte is {other}"),
    }
    let properties = r.u32()?;
    if properties >> 31 == 1 {
        return Ok(());
    }
    for _ in 0..properties {
        let name = r.count()?;
        r.take(name)?;
        let len = match r.u32()? {
            1 => 3,
            3 | 7 => 4,
            8 | 10 => 6,
            11 => 10,
            14 => {
                r.u16()?;
                r.count()?
            }
            other => bail!("unknown property type {other}"),
        };
        r.take(len)?;
    }
    ensure!(
        (r.u16()?, r.u16()?) == (6, 0x3000),
        "the reference list has another marker"
    );
    let references = r.u32()?;
    if references > 0 {
        r.take(8)?;
    }
    for _ in 0..references {
        let name = r.count()?;
        r.take(name + 4)?;
    }
    Ok(())
}
