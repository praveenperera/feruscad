//! Bounded RSe metadata and bulk streams from an in-memory compound file

use super::{InventorHistory, Reader, assembly, text};
use crate::inventor::{bytes::Id, class, readback};
use crate::{ExactBody, Inventory, Outcome, Refusal, Transfer};
use cfb::CompoundFile;
use eyre::{Result, WrapErr, bail, ensure, eyre};
use feruscad_kernel::check_budget;
use flate2::{Decompress, FlushDecompress, Status};
use ruzstd::decoding::{StreamingDecoder, errors::FrameDecoderError};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
};

pub(super) enum File {
    Part(Vec<ExactBody>),
    Assembly(Vec<assembly::Occurrence>),
}

pub(super) struct Expansion(usize);

impl Expansion {
    pub fn new(input_limit: usize) -> Self {
        Self(input_limit.min(128 << 20))
    }

    fn unpack(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let (&codec, packed) = data
            .split_first()
            .ok_or_else(|| eyre!("missing compression"))?;
        let mut out = vec![];
        let mut buffer = [0; 16384];
        let window = self.0.min(16 << 20) as u64;
        let mut append = |bytes: &[u8]| -> Result<()> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or(Refusal::LimitExceeded)?;
            out.extend_from_slice(bytes);
            Ok(())
        };
        match codec {
            1 => {
                // Read::read_to_end alone accepts zlib streams with a missing trailer
                let mut decoder = Decompress::new(true);
                loop {
                    check_budget()?;
                    let start = decoder.total_in() as usize;
                    let offset = decoder.total_out();
                    let status =
                        decoder.decompress(&packed[start..], &mut buffer, FlushDecompress::None)?;
                    let n = (decoder.total_out() - offset) as usize;
                    append(&buffer[..n])?;
                    if status == Status::StreamEnd {
                        break;
                    }
                    ensure!(
                        n > 0 || decoder.total_in() as usize > start,
                        "truncated zlib stream"
                    );
                }
                ensure!(
                    decoder.total_in() as usize == packed.len(),
                    "trailing zlib bytes"
                );
            }
            2 => {
                let mut decoder = StreamingDecoder::new_with_max_window_size(packed, window)
                    .map_err(|e| match e {
                        FrameDecoderError::WindowSizeTooBig { .. } => eyre!(Refusal::LimitExceeded),
                        _ => eyre!(e),
                    })?;
                loop {
                    check_budget()?;
                    let n = decoder.read(&mut buffer)?;
                    if n == 0 {
                        break;
                    }
                    append(&buffer[..n])?;
                }
                ensure!(
                    decoder.get_ref().is_empty() && decoder.decoder.is_finished(),
                    "incomplete or trailing Zstd data"
                );
                let declared = decoder.decoder.content_size();
                ensure!(
                    declared == 0 || declared == out.len() as u64,
                    "Zstd content length mismatch"
                );
                if let Some(checksum) = decoder.decoder.get_checksum_from_data() {
                    ensure!(
                        decoder.decoder.get_calculated_checksum() == Some(checksum),
                        "Zstd checksum mismatch"
                    );
                }
            }
            _ => bail!("unknown RSe compression {codec}"),
        }
        Ok(out)
    }
}

fn compound(bytes: &[u8]) -> Result<CompoundFile<Cursor<&[u8]>>> {
    ensure!(bytes.len().is_multiple_of(512), "truncated compound sector");
    Ok(CompoundFile::open(Cursor::new(bytes))?)
}

fn stream(file: &mut CompoundFile<Cursor<&[u8]>>, path: &str) -> Result<Vec<u8>> {
    let mut stream = file.open_stream(path)?;
    let len = stream.len();
    ensure!(len <= 128 << 20, Refusal::LimitExceeded);
    let mut data = vec![];
    stream.read_to_end(&mut data)?;
    ensure!(data.len() as u64 == len, "short compound stream");
    Ok(data)
}

pub(super) fn read(
    bytes: &[u8],
    expansion: &mut Expansion,
    inv: &mut Inventory,
    label: &str,
) -> Result<File> {
    let mut file = compound(bytes)?;
    let mut meta = BTreeSet::new();
    let mut bulk = BTreeSet::new();
    for entry in file.read_storage("/RSeStorage")?.filter(|e| e.is_stream()) {
        if let Some(token) = entry.name().strip_prefix('M') {
            meta.insert(token.to_owned());
        } else if let Some(token) = entry.name().strip_prefix('B') {
            bulk.insert(token.to_owned());
        }
    }
    ensure!(
        !meta.is_empty() && meta == bulk,
        "missing RSe metadata or bulk stream"
    );
    let mut bodies = vec![];
    let mut graphics = None;
    for token in meta {
        check_budget()?;
        let raw = stream(&mut file, &format!("/RSeStorage/M{token}"))?;
        let mut header = Reader::new(&raw);
        let size = header.count()?;
        ensure!(
            header.take(size)? == b"RSe Meta Stream Version 8",
            "unknown RSe metadata"
        );
        header.take(18)?;
        let name = text(&mut header)?;
        header.take(28)?;
        for _ in 0..2 {
            let len = header.count()?;
            header.take(len)?;
        }
        let tables = expansion
            .unpack(header.rest())
            .wrap_err_with(|| format!("{name} metadata"))?;
        let raw = stream(&mut file, &format!("/RSeStorage/B{token}"))?;
        let data = expansion
            .unpack(raw.get(17..).ok_or_else(|| eyre!("short bulk header"))?)
            .wrap_err_with(|| format!("{name} bulk"))?;
        match name.as_str() {
            "PmBRepSegment" => {
                let start = bodies.len();
                records(&tables, &data, |_, kind, payload| {
                    if kind == class::KERNEL {
                        let sab = payload
                            .get(14..payload.len().saturating_sub(18))
                            .ok_or_else(|| eyre!("short SAB carrier"))?;
                        ensure!(!sab.is_empty(), "empty SAB carrier");
                        readback::import(sab, &mut bodies)?;
                    } else if payload.starts_with(readback::MAGIC) {
                        readback::import(payload, &mut bodies)?;
                    }
                    Ok(())
                })
                .wrap_err("B-Rep records")?;
                ensure!(bodies.len() > start, "empty or suppressed B-Rep segment");
            }
            "PmDCSegment" => {
                let mut history = InventorHistory {
                    document: label.to_owned(),
                    ..Default::default()
                };
                records(&tables, &data, |index, kind, payload| {
                    history.record(index, kind, payload)
                })
                .wrap_err("design records")?;
                inv.transfers.push(
                    Transfer::imported(
                        label,
                        "inventory",
                        Outcome::Preserved,
                        "inventor_inventory",
                    )
                    .detail(format!(
                        "Read-only inventory of {} parameters, {} sketches and {} features",
                        history.parameters.len(),
                        history.sketches.len(),
                        history.features.len()
                    )),
                );
                inv.inventor_history.push(history);
            }
            "PmGraphicsSegment" => {
                ensure!(
                    graphics.replace(data).is_none(),
                    "multiple graphics segments"
                );
            }
            _ => {}
        }
    }
    if !bodies.is_empty() {
        return Ok(File::Part(bodies));
    }
    let graphics = graphics.ok_or_else(|| eyre!("no active solid or assembly graphics"))?;
    let links = stream(&mut file, "/UFRxDoc")?;
    Ok(File::Assembly(assembly::read(&links, &graphics)?))
}

fn table<'a>(r: &mut Reader<'a>, width: usize) -> Result<&'a [u8]> {
    let bytes = r
        .count()?
        .checked_mul(width)
        .ok_or(Refusal::LimitExceeded)?;
    let data = r.take(bytes)?;
    ensure!(r.count()? == bytes + 4, "incorrect RSe table size");
    Ok(data)
}

fn records(
    tables: &[u8],
    data: &[u8],
    mut record: impl FnMut(usize, Id, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut meta = Reader::new(tables);
    meta.take(14)?;
    let blocks = table(&mut meta, 4)?;
    table(&mut meta, 10)?;
    table(&mut meta, 28)?;
    let types = meta
        .count()?
        .checked_mul(28)
        .ok_or(Refusal::LimitExceeded)?;
    let classes = meta.take(types)?.as_chunks::<28>().0;
    let mut r = Reader::new(data);
    for (i, word) in blocks.as_chunks::<4>().0.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_budget()?;
        }
        let word = u32::from_le_bytes(*word);
        if word >> 31 == 0 {
            continue;
        }
        let index = r
            .count()?
            .checked_sub(256)
            .ok_or_else(|| eyre!("bad class selector"))?;
        let class = classes
            .get(index)
            .ok_or_else(|| eyre!("missing record class"))?;
        let size = (word & 0x7fff_ffff) as usize;
        let payload = r.take(size)?;
        let repeated = r.count()?;
        ensure!(repeated == 0 || repeated == size, "record length mismatch");
        trailer(&mut r)?;
        record(i + 1, Id(class[..16].try_into()?), payload)?;
    }
    ensure!(r.u32()? == u32::MAX, "missing end of RSe records");
    Ok(())
}
fn trailer(r: &mut Reader<'_>) -> Result<()> {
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
        r.take(name)?;
        r.take(4)?;
    }
    Ok(())
}

/// List direct IAM dependencies as case-folded basenames for matching against
/// a host's directory listing. Only Exchange::open resolves the supplied bytes
pub fn inventor_members(bytes: &[u8]) -> Result<Vec<String>, Refusal> {
    let list = || -> Result<_> {
        let mut file = compound(bytes)?;
        let links = stream(&mut file, "/UFRxDoc")?;
        let targets = assembly::targets(&mut Reader::new(&links))?;
        Ok(targets
            .into_values()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    };
    list().map_err(|e| Refusal::InvalidInput {
        message: format!("Inventor links: {e:#}"),
    })
}
