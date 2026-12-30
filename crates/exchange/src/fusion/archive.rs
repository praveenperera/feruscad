//! Admit only structural members, with one shared budget for the package and its documents

use crate::Format;
use cadmpeg_container::{ArchiveSnapshot, member_options};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, View};
use cadmpeg_ir::DecodeOptions;
use eyre::{Result, ensure};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter};

const INPUT: u64 = 128 << 20;
const MEMBER: u64 = 8 << 20;
const TOTAL: u64 = 32 << 20;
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

pub(super) fn options() -> DecodeOptions {
    options_within(TOTAL as usize)
}

pub(super) fn options_within(expanded_bytes: usize) -> DecodeOptions {
    let total = total_limit(expanded_bytes);
    let mut options = crate::geometry::decode_options();
    let limits = &mut options.policy.limits;
    limits.max_input_bytes = INPUT;
    limits.max_decompressed_bytes_per_expand = MEMBER.min(total);
    limits.max_decompressed_bytes_total = total;
    options
}

/// For a file that this program just wrote itself, whose whole history is read back
pub(super) fn own_options() -> DecodeOptions {
    let mut options = options();
    let limits = &mut options.policy.limits;
    limits.max_retained_bytes = 1 << 30;
    limits.max_entities = 8_000_000;
    options
}

fn structural_options(expanded_bytes: usize) -> DecodeOptions {
    let total = total_limit(expanded_bytes);
    let mut options = crate::geometry::decode_options();
    let limits = &mut options.policy.limits;
    limits.max_input_bytes = INPUT;
    // nested .f3d containers may exceed MEMBER while leaf streams stay capped at MEMBER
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
            let keep = nested
                || [".smb", ".smbh"].iter().any(|s| has_suffix(name, s))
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
                .any(|s| name.ends_with(s));
            if !keep {
                continue;
            }
            // the decoder must never open thumbnails, materials, or other embedded assets
            if nested {
                // bound container extraction separately so inner leaf streams are not double-counted
                if entry.uncompressed_size > self.containers {
                    return Err(ExpansionLimit.into());
                }
                self.containers -= entry.uncompressed_size;
            } else {
                let member = MEMBER.min(self.limit);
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
