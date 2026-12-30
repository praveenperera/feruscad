//! Admit only structural members, with one shared budget for the package and its documents

use crate::Format;
use cadmpeg_container::{ArchiveSnapshot, member_options};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, View};
use cadmpeg_ir::DecodeOptions;
use eyre::{Result, ensure};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter};

/// The most bytes that all members together unpack to, whatever a caller allows
const TOTAL: u64 = 256 << 20;
/// The writer stores its members without compression, so a file is as large as what it unpacks to
const INPUT: u64 = TOTAL + (16 << 20);
/// The most bytes of a stream of solids. One with a history holds the solids after every step
const SOLIDS: u64 = 64 << 20;
/// The most bytes of any other member, such as the records of a design
const MEMBER: u64 = 32 << 20;
/// How many bytes the records of a decoded file may take for each byte that it unpacks to
const RETAINED: u64 = 4;
/// How many unpacked bytes there are at least for each decoded entity
const ENTITY: u64 = 32;
// real Fusion .f3d archives include explicit folder entries alongside files (~19+ entries per part)
const MAX_ENTRIES: usize = 4096;

fn total_limit(expanded_bytes: usize) -> u64 {
    u64::try_from(expanded_bytes).unwrap_or(u64::MAX).min(TOTAL)
}

fn has_suffix(name: &str, suffix: &str) -> bool {
    name.len()
        .checked_sub(suffix.len())
        .and_then(|start| name.get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
}

/// The most bytes that a member of an archive may unpack to
fn member_limit(name: &str) -> u64 {
    if is_solids(name) { SOLIDS } else { MEMBER }
}

fn is_solids(name: &str) -> bool {
    [".smb", ".smbh"].iter().any(|own| has_suffix(name, own))
}

/// Whether the decoder needs a member. It never opens thumbnails, materials or other assets
fn is_structural(name: &str) -> bool {
    is_solids(name)
        || [
            "Manifest.dat",
            "Properties.dat",
            "MetaStream.dat",
            "BulkStream.dat",
            "RedirectionsStream.dat",
            "ComponentReferenceData.json",
            "Manifest.json",
            "DesignDescription.json",
        ]
        .iter()
        .any(|own| name.ends_with(own))
}

/// The limits for a file that unpacks to so many bytes as [`Limits`](crate::Limits) allow by default
pub(super) fn options() -> DecodeOptions {
    options_within(crate::Limits::default().expanded_bytes)
}

pub(super) fn options_within(expanded_bytes: usize) -> DecodeOptions {
    let total = total_limit(expanded_bytes);
    let mut options = crate::geometry::decode_options();
    let limits = &mut options.policy.limits;
    limits.max_input_bytes = INPUT;
    limits.max_decompressed_bytes_per_expand = SOLIDS.min(total);
    limits.max_decompressed_bytes_total = total;
    limits.max_retained_bytes = limits.max_retained_bytes.max(total * RETAINED);
    limits.max_entities = limits.max_entities.max(total / ENTITY);
    options
}

/// For a file that this program just wrote itself, whose whole history is read back
pub(super) fn own_options() -> DecodeOptions {
    let mut options = options_within(TOTAL as usize);
    let limits = &mut options.policy.limits;
    limits.max_retained_bytes = 2 << 30;
    limits.max_entities = 16_000_000;
    options
}

/// Fails for a file of this program that no one could open with the default [`Limits`](crate::Limits)
pub(super) fn check_own(bytes: &[u8]) -> Result<()> {
    let most = crate::Limits::default();
    ensure!(
        bytes.len() <= most.input_bytes,
        "the Fusion file has {} bytes, and only {} can be opened again",
        bytes.len(),
        most.input_bytes
    );
    let arena = DecodeArena::new();
    let (ctx, root) = DecodeContext::from_root_bytes(bytes, &arena, &own_options().policy)?;
    let archive = ArchiveSnapshot::new(&ctx, root)?;
    let (mut left, total) = (total_limit(most.expanded_bytes), most.expanded_bytes);
    let entries = archive.entries().iter();
    for entry in entries.filter(|entry| is_structural(&entry.name)) {
        let (name, size) = (&entry.name, entry.uncompressed_size);
        let limit = member_limit(name);
        ensure!(
            size <= limit,
            "{name} of the Fusion file has {size} bytes, and only {limit} can be opened again"
        );
        left = left.checked_sub(size).ok_or_else(|| {
            eyre::eyre!("the Fusion file has more than the {total} bytes that can be opened again")
        })?;
    }
    Ok(())
}

fn structural_options(expanded_bytes: usize) -> DecodeOptions {
    let total = total_limit(expanded_bytes);
    let mut options = crate::geometry::decode_options();
    let limits = &mut options.policy.limits;
    limits.max_input_bytes = INPUT;
    // nested .f3d containers may exceed the limit of a member, which their own members keep to
    limits.max_decompressed_bytes_per_expand = total;
    // container extraction and leaf stream extraction each have an independent `total` budget
    limits.max_decompressed_bytes_total = total.saturating_mul(2);
    options
}

pub(crate) fn detect(name: &str, bytes: &[u8]) -> Option<Format> {
    if !bytes.starts_with(b"PK") && !bytes.is_empty() {
        return None;
    }
    match identify(bytes) {
        Some(Format::Threemf) => None,
        Some(format) => Some(format),
        None => match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "f3d" => Some(Format::F3d),
            "f3z" => Some(Format::F3z),
            _ => None,
        },
    }
}

fn identify(bytes: &[u8]) -> Option<Format> {
    let arena = DecodeArena::new();
    let (ctx, root) = DecodeContext::from_root_bytes(bytes, &arena, &options().policy).ok()?;
    ArchiveSnapshot::admit_directory(root, MAX_ENTRIES as u64, 1 << 20)?;
    let archive = ArchiveSnapshot::new(&ctx, root).ok()?;
    let mut format = None;
    for entry in archive.entries() {
        let name = entry.name.as_str();
        if name == "3D/3dmodel.model" || name == "[Content_Types].xml" {
            return Some(Format::Threemf);
        }
        if name == "DesignDescription.json" {
            return Some(Format::F3z);
        }
        if name == "Manifest.dat"
            || name.starts_with("FusionAssetName[")
            || has_suffix(name, ".smb")
        {
            format = Some(Format::F3d);
        }
    }
    format
}

#[derive(Debug, thiserror::Error)]
#[error("Fusion archive expansion limit exceeded")]
pub(super) struct ExpansionLimit;

pub(super) struct Structural {
    pub data: Vec<u8>,
    pub meshes: Vec<String>,
}

pub(super) fn structural(bytes: &[u8], expanded_bytes: usize) -> Result<Structural> {
    let total = total_limit(expanded_bytes);
    let arena = DecodeArena::new();
    let (ctx, root) =
        DecodeContext::from_root_bytes(bytes, &arena, &structural_options(expanded_bytes).policy)?;
    let mut budget = Budget {
        limit: total,
        bytes: total,
        containers: total,
        entries: MAX_ENTRIES,
        meshes: Vec::new(),
    };
    let result = budget.filter(&ctx, root, true)?;
    ctx.finish_session()?;
    Ok(Structural {
        data: result,
        meshes: budget.meshes,
    })
}

struct Budget {
    limit: u64,
    bytes: u64,
    containers: u64,
    entries: usize,
    meshes: Vec<String>,
}

impl Budget {
    fn filter<'a>(
        &mut self,
        ctx: &DecodeContext<'a>,
        root: View<'a>,
        top: bool,
    ) -> Result<Vec<u8>> {
        ensure!(
            ArchiveSnapshot::admit_directory(root, self.entries as u64, 1 << 20).is_some(),
            "Invalid or oversized ZIP directory"
        );
        let archive = ArchiveSnapshot::new(ctx, root)?;
        ensure!(archive.recovery_reason().is_none(), "Damaged ZIP directory");
        self.entries = self
            .entries
            .checked_sub(archive.entries().len())
            .ok_or_else(|| eyre::eyre!("Too many archive members"))?;
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let package = archive
            .entries()
            .iter()
            .any(|e| has_suffix(&e.name, ".f3d") || e.name == "DesignDescription.json");
        let mut documents = 0;
        for entry in archive.entries() {
            let name = &entry.name;
            let nested = has_suffix(name, ".f3d");
            ensure!(
                ![".sat", ".sab", "BinaryFile8"]
                    .iter()
                    .any(|s| has_suffix(name, s)),
                "standalone stream without active-body evidence: {name}"
            );
            ensure!(
                !has_suffix(name, ".f3z") && (!nested || top),
                "Nested Fusion archive"
            );
            if has_suffix(name, ".paramesh") {
                self.meshes.push(name.clone());
                continue;
            }
            if !nested && !is_structural(name) {
                continue;
            }
            if nested {
                // bound container extraction separately so inner leaf streams are not double-counted
                if entry.uncompressed_size > self.containers {
                    return Err(ExpansionLimit.into());
                }
                self.containers -= entry.uncompressed_size;
            } else {
                let member = member_limit(name).min(self.limit);
                if entry.uncompressed_size > member || entry.uncompressed_size > self.bytes {
                    return Err(ExpansionLimit.into());
                }
                self.bytes -= entry.uncompressed_size;
            }
            let data = archive.open(ctx, name)?;
            zip.start_file(name.as_str(), member_options(CompressionMethod::Stored))?;
            if nested {
                documents += 1;
                zip.write_all(&self.filter(ctx, data, false)?)?;
            } else {
                zip.write_all(data.window())?;
            }
        }
        ensure!(!package || documents > 0, "No embedded Fusion documents");
        Ok(zip.finish()?.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::{CompressionMethod, Cursor, MEMBER, SOLIDS, Write, ZipWriter, check_own};
    use zip::write::SimpleFileOptions;

    fn archive(members: &[(&str, u64)]) -> Vec<u8> {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, size) in members {
            out.start_file(*name, options).unwrap();
            out.write_all(&vec![0; usize::try_from(*size).unwrap()])
                .unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn a_file_that_no_one_could_open_is_not_written() {
        check_own(&archive(&[("a.smbh", SOLIDS), ("BulkStream.dat", MEMBER)])).unwrap();
        for (members, words) in [
            (vec![("a.smbh", SOLIDS + 1)], "a.smbh of the Fusion file"),
            (
                vec![("BulkStream.dat", MEMBER + 1)],
                "BulkStream.dat of the",
            ),
            (
                vec![("a.smbh", SOLIDS), ("b.smbh", SOLIDS), ("c.smb", 1)],
                "more than the 134217728 bytes",
            ),
        ] {
            let why = check_own(&archive(&members)).unwrap_err().to_string();
            assert!(why.contains(words), "{why}");
        }
    }
}
