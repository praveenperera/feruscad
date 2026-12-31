//! Bounded RSe metadata and bulk streams from an in-memory compound file

use super::{
    DocumentId, InventorHistory, Reader, assembly,
    history::DesignLayout,
    segment::{Registry, Segment},
    text,
};
use crate::inventor::{bytes::Id, class, readback, rse::Version};
use crate::{ExactBody, Format, Inventory, Outcome, Refusal, Transfer};
use cfb::CompoundFile;
use eyre::{Result, WrapErr, bail, ensure, eyre};
use feruscad_kernel::check_budget;
use flate2::{Decompress, FlushDecompress, Status};
use ruzstd::decoding::{StreamingDecoder, errors::FrameDecoderError};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io::{Cursor, Read},
};

pub(super) enum File {
    Part(Vec<ExactBody>),
    Assembly(Vec<assembly::Occurrence>),
}

pub(super) struct Allowance(usize);

impl Allowance {
    pub fn new(input_limit: usize) -> Self {
        Self(input_limit.min(128 << 20))
    }

    fn charge(&mut self, amount: usize) -> Result<()> {
        self.0 = self.0.checked_sub(amount).ok_or(Refusal::LimitExceeded)?;
        Ok(())
    }

    fn unpack(&mut self, data: &[u8]) -> Result<Vec<u8>> {
        let (&codec, packed) = data
            .split_first()
            .ok_or_else(|| eyre!("missing compression"))?;
        let mut out = vec![];
        let mut buffer = [0; 16384];
        let window = self.0.min(16 << 20) as u64;
        let mut append = |bytes: &[u8]| -> Result<()> {
            self.charge(bytes.len())?;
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

type Compound<'a> = CompoundFile<Cursor<&'a [u8]>>;

fn stream(file: &mut Compound<'_>, path: &str, allowance: &mut Allowance) -> Result<Vec<u8>> {
    let mut stream = file.open_stream(path)?;
    let len = stream.len();
    allowance.charge(usize::try_from(len).map_err(|_| Refusal::LimitExceeded)?)?;
    let mut data = vec![];
    stream.read_to_end(&mut data)?;
    ensure!(data.len() as u64 == len, "short compound stream");
    Ok(data)
}

fn registry(file: &mut Compound<'_>, allowance: &mut Allowance) -> Result<Option<Registry>> {
    let path = "/RSeStorage/RSeSegInfo";
    if !file.exists(path) {
        return Ok(None);
    }
    Ok(Some(Registry::read(&stream(file, path, allowance)?)?))
}

fn metadata(r: &mut Reader<'_>) -> Result<(Version, String, Id)> {
    let size = r.count()?;
    ensure!(
        r.take(size)? == b"RSe Meta Stream Version 8",
        "unknown RSe metadata"
    );
    r.take(10)?;
    Ok((Version(r.array()?), text(r)?, r.id()?))
}

pub(super) fn identify(bytes: &[u8], allowance: &mut Allowance) -> Result<Option<Format>> {
    let mut file = compound(bytes)?;
    if let Some(registry) = registry(&mut file, allowance)? {
        return Ok(registry.format());
    }
    let names = file
        .read_storage("/RSeStorage")?
        .filter(|e| e.is_stream() && e.name().starts_with('M'))
        .map(|e| e.name().to_owned())
        .collect::<Vec<_>>();
    for name in names {
        check_budget()?;
        let raw = stream(&mut file, &format!("/RSeStorage/{name}"), allowance)?;
        let (_, name, _) = metadata(&mut Reader::new(&raw))?;
        if let Some(format) = Segment::from_name(&name).format() {
            return Ok(Some(format));
        }
    }
    Ok(None)
}

pub(super) fn read(
    bytes: &[u8],
    allowance: &mut Allowance,
    inv: &mut Inventory,
    label: &str,
    format: Format,
    expected: Option<DocumentId>,
) -> Result<(Option<DocumentId>, File)> {
    let mut file = compound(bytes)?;
    let mut registry = registry(&mut file, allowance)?;
    let mut meta = BTreeSet::new();
    let mut bulk = BTreeSet::new();
    let mut databases = Vec::new();
    for entry in file.read_storage("/RSeStorage")? {
        if entry.is_storage() {
            // Inventor numbers the save folders V1, V2, ... RSeDb starts with
            // the same document ID that the schema 12 UFRxDoc header repeats
            if entry
                .name()
                .strip_prefix(['V', 'v'])
                .is_some_and(|n| n.parse::<u32>().is_ok())
            {
                let path = entry.path().join("RSeDb");
                if file.is_stream(&path) {
                    databases.push(path);
                }
            }
            continue;
        }
        if let Some(token) = entry.name().strip_prefix('M') {
            meta.insert(token.to_owned());
        } else if let Some(token) = entry.name().strip_prefix('B') {
            bulk.insert(token.to_owned());
        }
    }
    let mut document_id = None;
    for path in databases {
        let mut bytes = [0; 16];
        allowance.charge(bytes.len())?;
        file.open_stream(path)?
            .read_exact(&mut bytes)
            .wrap_err("short RSeDb document ID")?;
        if let Some(id) = DocumentId::from_bytes(bytes) {
            ensure!(
                document_id.is_none_or(|previous| previous == id),
                "conflicting RSeDb document IDs"
            );
            document_id = Some(id);
        }
    }
    if let Some(id) = expected {
        id.verify(document_id, label)?;
    }
    ensure!(
        !meta.is_empty() && meta == bulk,
        "missing RSe metadata or bulk stream"
    );
    let mut bodies = vec![];
    let mut graphics = None;
    let mut suppressed = HashSet::new();
    let mut suppression_checked = false;
    for token in meta {
        check_budget()?;
        let raw = stream(&mut file, &format!("/RSeStorage/M{token}"), allowance)?;
        let mut header = Reader::new(&raw);
        let (version, name, id) = metadata(&mut header)?;
        let segment = match &mut registry {
            Some(index) => index.take(id)?,
            None => Segment::from_name(&name),
        };
        ensure!(
            segment.format().is_none_or(|f| f == format),
            "wrong Inventor document type for {label}"
        );
        header.take(12)?;
        for _ in 0..2 {
            let len = header.count()?;
            header.take(len)?;
        }
        let tables = allowance
            .unpack(header.rest())
            .wrap_err_with(|| format!("{name} metadata"))?;
        let raw = stream(&mut file, &format!("/RSeStorage/B{token}"), allowance)?;
        let data = allowance
            .unpack(raw.get(17..).ok_or_else(|| eyre!("short bulk header"))?)
            .wrap_err_with(|| format!("{name} bulk"))?;
        match segment {
            Segment::PartGeometry => {
                let start = bodies.len();
                let mut carriers = Vec::new();
                let mut descriptors: HashMap<(u32, i32), u8> = HashMap::new();
                records(version, &tables, &data, |index, kind, payload| {
                    if kind == class::KERNEL_LINK && version.major() >= 15 && payload.len() == 23 {
                        let desc = assembly::parse_descriptor(payload)?;
                        if desc.carrier != 0
                            && desc.key >= 0
                            && let Some(prev) =
                                descriptors.insert((desc.carrier, desc.key), desc.kind)
                        {
                            ensure!(
                                prev == desc.kind,
                                "conflicting body descriptor kinds {prev} and {} for body {} in carrier {}",
                                desc.kind,
                                desc.key,
                                desc.carrier
                            );
                        }
                    } else if let Some(sab) = kernel(version, kind, payload)? {
                        ensure!(!sab.is_empty(), "empty SAB carrier");
                        carriers.push((u32::try_from(index)?, sab.to_vec()));
                    }
                    Ok(())
                })
                .wrap_err("B-Rep records")?;
                let map = (!descriptors.is_empty()).then_some(&descriptors);
                let (mut skipped_non_final, mut unclassified) = (0usize, 0usize);
                for (carrier, sab) in &carriers {
                    let (skipped, plain) = readback::import_part(*carrier, sab, map, &mut bodies)
                        .wrap_err("B-Rep records")?;
                    skipped_non_final += skipped;
                    unclassified += plain;
                }
                if skipped_non_final > 0 {
                    inv.transfers.push(
                        Transfer::imported(
                            label,
                            "geometry",
                            Outcome::Unsupported,
                            "inventor_non_final_body_skipped",
                        )
                        .detail(format!(
                            "Skipped {skipped_non_final} stored non-final body (construction, mould, surface or source body)."
                        )),
                    );
                }
                if unclassified > 0 {
                    inv.transfers.push(
                        Transfer::imported(
                            label,
                            "geometry",
                            Outcome::Translated,
                            "inventor_unclassified_body",
                        )
                        .detail(format!(
                            "Imported {unclassified} stored body without a kind descriptor."
                        )),
                    );
                }
                ensure!(bodies.len() > start, "empty or suppressed B-Rep segment");
            }
            Segment::PartDesign => inventory(inv, label, version, &tables, &data)?,
            Segment::AssemblyDesign => {
                match read_suppressed_occurrences(version, &tables, &data) {
                    Ok(found) => {
                        suppressed.extend(found);
                        suppression_checked = true;
                    }
                    Err(error)
                        if error.is::<Refusal>() || error.is::<feruscad_kernel::ShapeError>() =>
                    {
                        return Err(error);
                    }
                    Err(_) => {}
                }
                inv.transfers.push(
                    Transfer::imported(
                        label,
                        "inventory",
                        Outcome::Unsupported,
                        "inventor_assembly_design_omitted",
                    )
                    .detail(
                        "Assembly parameters, sketches and features are omitted from the inventory.",
                    ),
                );
            }
            Segment::AssemblyGeometry => {
                let mut carriers = Vec::new();
                let mut cosmetic = HashSet::new();
                records(version, &tables, &data, |index, kind, payload| {
                    if kind == class::KERNEL_LINK {
                        let desc = assembly::parse_descriptor(payload)?;
                        if desc.kind == 4 {
                            if desc.carrier != 0 && desc.key >= 0 {
                                cosmetic.insert((desc.carrier, desc.key));
                            }
                        } else {
                            ensure!(
                                desc.carrier == 0 || desc.key < 0,
                                "assembly descriptor names body {} in carrier {} (possible cut or weld)",
                                desc.key,
                                desc.carrier
                            );
                        }
                    } else if let Some(sab) = kernel(version, kind, payload)? {
                        carriers.push((u32::try_from(index)?, sab.to_vec()));
                    }
                    Ok(())
                })
                .wrap_err("assembly-level B-Rep")?;
                let mut cosmetic_omitted = 0usize;
                for (carrier, sab) in &carriers {
                    cosmetic_omitted += readback::require_no_solid_bodies(*carrier, sab, &cosmetic)
                        .wrap_err("assembly-level B-Rep")?;
                }
                if cosmetic_omitted > 0 || !cosmetic.is_empty() {
                    inv.transfers.push(
                        Transfer::imported(
                            label,
                            "geometry",
                            Outcome::Unsupported,
                            "inventor_cosmetic_weld_omitted",
                        )
                        .detail("Cosmetic weld geometry is omitted."),
                    );
                }
            }
            Segment::AssemblyGraphics => {
                ensure!(
                    graphics.replace(data).is_none(),
                    "multiple graphics segments"
                );
            }
            Segment::PartGraphics | Segment::Other => {}
        }
    }
    if let Some(registry) = registry {
        registry.finish()?;
    }
    if format == Format::Ipt {
        ensure!(!bodies.is_empty(), "no active solid");
        return Ok((document_id, File::Part(bodies)));
    }
    let graphics = graphics.ok_or_else(|| eyre!("no assembly graphics"))?;
    let links = stream(&mut file, "/UFRxDoc", allowance)?;
    if !suppression_checked {
        inv.transfers.push(
            Transfer::imported(
                label,
                "assembly",
                Outcome::Unsupported,
                "inventor_suppression_unread",
            )
            .detail("Could not read assembly occurrence suppression flags from AmDc."),
        );
    }
    let members = assembly::read(&links, &graphics, &suppressed, &mut inv.transfers)?;
    Ok((document_id, File::Assembly(members)))
}

fn read_suppressed_occurrences(
    version: Version,
    tables: &[u8],
    data: &[u8],
) -> Result<HashSet<u32>> {
    let prefix = match version.major() {
        15..=27 => 30,
        28..=31 => 34,
        other => bail!("unsupported AmDc version {other}"),
    };
    let mut occurrences: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut states: HashMap<u32, u32> = HashMap::new();
    records(version, tables, data, |index, kind, payload| {
        if kind == class::ASSEMBLY_OCCURRENCE {
            let mut r = Reader::new(payload);
            r.take(prefix)?;
            ensure!(
                r.u32()? == 0x3000_0002,
                "unexpected occurrence relation marker"
            );
            let rel_count = r.count()?;
            if rel_count > 0 {
                r.take(8)?;
                r.take(rel_count.checked_mul(4).ok_or(Refusal::LimitExceeded)?)?;
            }
            let _ordinal = r.u32()?;
            ensure!(
                r.u32()? == 0x3000_0002,
                "unexpected occurrence state marker"
            );
            let related_count = r.count()?;
            let mut refs = Vec::with_capacity(related_count.min(64));
            if related_count > 0 {
                r.take(8)?;
                for _ in 0..related_count {
                    refs.push(r.u32()? & 0x7fff_ffff);
                }
            }
            let _child = r.u32()?;
            let _mode = r.u16()?;
            let occ_id = r.u32()?;
            occurrences.push((occ_id, refs));
        } else if kind == class::OCCURRENCE_STATE {
            let mut r = Reader::new(payload);
            r.take(10)?;
            let flags = r.u32()?;
            states.insert(u32::try_from(index)?, flags);
        }
        Ok(())
    })?;
    let mut suppressed = HashSet::new();
    for (occ_id, refs) in occurrences {
        if refs
            .iter()
            .any(|id| states.get(id).is_some_and(|flags| flags & 0x100 != 0))
        {
            suppressed.insert(occ_id);
        }
    }
    Ok(suppressed)
}

fn kernel(version: Version, kind: Id, payload: &[u8]) -> Result<Option<&[u8]>> {
    if kind != class::KERNEL {
        return Ok(payload.starts_with(readback::MAGIC).then_some(payload));
    }
    // the plain carrier gained a reserved footer byte in version 23
    let footer = if version.major() >= 23 { 18 } else { 17 };
    let stream = payload
        .get(14..payload.len().saturating_sub(footer))
        .ok_or_else(|| eyre!("short SAB carrier"))?;
    Ok(Some(stream))
}

fn inventory(
    inv: &mut Inventory,
    label: &str,
    version: Version,
    tables: &[u8],
    data: &[u8],
) -> Result<()> {
    let mut history = InventorHistory {
        document: label.to_owned(),
        ..Default::default()
    };
    let mut first_loss = None;
    let mut skipped = 0;
    let result = DesignLayout::for_version(version.major()).and_then(|layout| {
        records(version, tables, data, |index, kind, payload| {
            // each payload has its own frame, so a bad list cannot hide later parameters
            if let Err(error) = history.record(index, kind, payload, layout) {
                if error.is::<Refusal>() {
                    return Err(error);
                }
                skipped += 1;
                first_loss.get_or_insert_with(|| format!("record {index} ({error:#})"));
            }
            Ok(())
        })
    });
    let loss = match result {
        Err(error) if error.is::<Refusal>() || error.is::<feruscad_kernel::ShapeError>() => {
            return Err(error);
        }
        Err(error) => Some(format!(
            "Could not finish reading design records. {error:#}"
        )),
        Ok(()) => first_loss.map(|first| match skipped {
            1 => format!("Skipped {first}."),
            _ => format!("Skipped {skipped} design records, starting with {first}."),
        }),
    };
    if let Some(detail) = loss {
        let empty = history.parameters.is_empty()
            && history.sketches.is_empty()
            && history.features.is_empty();
        let (reason, status) = if empty {
            ("inventor_inventory_unavailable", "unavailable")
        } else {
            ("inventor_inventory_incomplete", "incomplete")
        };
        inv.transfers.push(
            Transfer::imported(label, "inventory", Outcome::Unsupported, reason)
                .detail(format!("Read-only design inventory {status}. {detail}")),
        );
        if empty {
            return Ok(());
        }
    } else {
        inv.transfers.push(
            Transfer::imported(label, "inventory", Outcome::Preserved, "inventor_inventory")
                .detail(format!(
                    "Read-only inventory of {} parameters, {} sketches and {} features",
                    history.parameters.len(),
                    history.sketches.len(),
                    history.features.len()
                )),
        );
    }
    inv.inventor_history.push(history);
    Ok(())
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
    version: Version,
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
    let mut stored = 0usize;
    for (i, word) in blocks.as_chunks::<4>().0.iter().enumerate() {
        if i.is_multiple_of(1024) {
            check_budget()?;
        }
        let word = u32::from_le_bytes(*word);
        if word >> 31 == 0 {
            continue;
        }
        stored += 1;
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
        if version.major() > 18 {
            trailer(&mut r)?;
        }
        // versions 15 and below number only stored records; 16+ use block ordinals
        let record_id = if version.major() <= 15 { stored } else { i + 1 };
        record(record_id, Id(class[..16].try_into()?), payload)?;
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
        let links = stream(&mut file, "/UFRxDoc", &mut Allowance::new(bytes.len()))?;
        let targets = assembly::targets(&mut Reader::new(&links))?;
        Ok(targets
            .into_values()
            .map(|target| target.member)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    };
    list().map_err(|e| {
        e.downcast_ref::<Refusal>()
            .cloned()
            .unwrap_or_else(|| Refusal::InvalidInput {
                message: format!("Inventor links: {e:#}"),
            })
    })
}
