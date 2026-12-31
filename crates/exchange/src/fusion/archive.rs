//! Admit only structural members, with one shared budget for the package and its documents

use crate::Format;
use cadmpeg_container::{ArchiveSnapshot, member_options};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, View};
use cadmpeg_ir::DecodeOptions;
use eyre::{Result, ensure};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter};

/// What a Fusion archive may hold. The reader admits files by the same limits that the writer keeps
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    /// Most bytes of the archive itself
    pub packed: u64,
    /// Most bytes that all members may unpack to
    pub expanded: u64,
    /// Most members, with the folder entries that Fusion writes too
    pub entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self::expanding(crate::Limits::default().expanded_bytes)
    }
}

impl Limits {
    /// The defaults with another bound on what the members unpack to, which can be higher
    pub fn expanding(expanded_bytes: usize) -> Self {
        let expanded = u64::try_from(expanded_bytes).unwrap_or(u64::MAX);
        Self {
            packed: expanded.max(128 << 20),
            expanded,
            entries: 4096,
        }
    }

    /// Fails when an archive has too many members
    pub fn admit_entries(self, count: usize) -> Result<()> {
        ensure!(
            count <= self.entries,
            "the archive has {count} members, and {} are the most",
            self.entries
        );
        Ok(())
    }

    /// The same limits for the format library
    pub fn options(self) -> DecodeOptions {
        let mut options = crate::geometry::decode_options();
        let limits = &mut options.policy.limits;
        limits.max_input_bytes = self.packed;
        limits.max_decompressed_bytes_per_expand = self.expanded;
        limits.max_decompressed_bytes_total = self.expanded;
        options
    }

    /// For a file that this program just wrote itself, whose whole history is read back
    pub fn own_options(self) -> DecodeOptions {
        let mut options = self.options();
        let limits = &mut options.policy.limits;
        limits.max_retained_bytes = 1 << 30;
        limits.max_entities = 8_000_000;
        options
    }

    fn structural_options(self) -> DecodeOptions {
        let mut options = self.options();
        // containers and their leaf streams are extracted under independent budgets
        options.policy.limits.max_decompressed_bytes_total = self.expanded.saturating_mul(2);
        options
    }
}

fn has_suffix(name: &str, suffix: &str) -> bool {
    name.len()
        .checked_sub(suffix.len())
        .and_then(|start| name.get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
}

/// The options for a file that this program just wrote
pub(super) fn own_options() -> DecodeOptions {
    Limits::default().own_options()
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
    let limits = Limits::default();
    let options = limits.options();
    let (ctx, root) = DecodeContext::from_root_bytes(bytes, &arena, &options.policy).ok()?;
    ArchiveSnapshot::admit_directory(root, limits.entries as u64, 1 << 20)?;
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

pub(super) fn structural(bytes: &[u8], limits: Limits) -> Result<Structural> {
    let arena = DecodeArena::new();
    let (ctx, root) =
        DecodeContext::from_root_bytes(bytes, &arena, &limits.structural_options().policy)?;
    let mut budget = Budget {
        bytes: limits.expanded,
        containers: limits.expanded,
        entries: limits.entries,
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
                if entry.uncompressed_size > self.bytes {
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
