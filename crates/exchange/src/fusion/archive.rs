//! Admit only structural members, with one shared budget for the package and its documents

use crate::Format;
use cadmpeg_container::{ArchiveSnapshot, member_options};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, View};
use cadmpeg_ir::DecodeOptions;
use eyre::{Result, ensure};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter};

/// How much of an archive may be read, for the reader of this crate and for its writer
///
/// Both take the same type, so a file that the writer makes under some limits can be read back under
/// them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most bytes of the archive as it is stored
    pub input: u64,
    /// Most bytes that one member unpacks to
    pub member: u64,
    /// Most bytes that all members unpack to
    pub total: u64,
    /// Most members, folders included. A part from Fusion has about 19 of them
    pub entries: usize,
    /// Most bytes that the decoder keeps
    pub retained: u64,
    /// Most entities that the decoder makes
    pub entities: u64,
}

impl Limits {
    /// For a file from somewhere else, when the caller asks for nothing more
    pub const UNTRUSTED: Self = Self {
        input: 128 << 20,
        member: 8 << 20,
        total: 32 << 20,
        entries: 4096,
        retained: 64 << 20,
        entities: 200_000,
    };

    /// For a file that this program writes, whose whole history is read back
    pub const OWN: Self = Self {
        input: 1 << 30,
        member: 1 << 30,
        total: 1 << 30,
        entries: 4096,
        retained: 1 << 30,
        entities: 8_000_000,
    };

    /// For a file from somewhere else, of which the caller allows to unpack some bytes. Only a number
    /// above the default of the crate raises the caps of [`Self::UNTRUSTED`], and a lower one tightens
    /// them
    pub fn unpacked(bytes: usize) -> Self {
        let wanted = u64::try_from(bytes).unwrap_or(u64::MAX);
        let base = Self::UNTRUSTED;
        if bytes <= crate::Limits::default().expanded_bytes {
            let total = wanted.min(base.total);
            return Self {
                member: base.member.min(total),
                total,
                ..base
            };
        }
        Self {
            input: base.input.max(wanted),
            member: wanted,
            total: wanted,
            entries: base.entries,
            retained: base.retained.max(wanted.min(Self::OWN.retained)),
            entities: Self::OWN.entities,
        }
    }

    /// Fails unless members of some sizes fit
    pub fn admit(&self, sizes: impl IntoIterator<Item = u64>) -> Result<(), ExpansionLimit> {
        let (mut entries, mut total) = (0_usize, 0_u64);
        for size in sizes {
            entries += 1;
            total = total.saturating_add(size);
            if entries > self.entries || size > self.member || total > self.total {
                return Err(ExpansionLimit);
            }
        }
        Ok(())
    }

    /// The same limits for the decoder
    pub(super) fn options(&self) -> DecodeOptions {
        let mut options = crate::geometry::decode_options();
        let limits = &mut options.policy.limits;
        limits.max_input_bytes = self.input;
        limits.max_decompressed_bytes_per_expand = self.member;
        limits.max_decompressed_bytes_total = self.total;
        limits.max_retained_bytes = self.retained;
        limits.max_entities = self.entities;
        options
    }

    /// For a look at the members of an archive and of the documents in it
    fn structural(&self) -> DecodeOptions {
        let mut options = self.options();
        let limits = &mut options.policy.limits;
        // nested .f3d containers may exceed a member while leaf streams stay capped
        limits.max_decompressed_bytes_per_expand = self.total;
        // containers and leaf streams each have an independent budget
        limits.max_decompressed_bytes_total = self.total.saturating_mul(2);
        options
    }
}

/// For a file from somewhere else
pub(super) fn options() -> DecodeOptions {
    Limits::UNTRUSTED.options()
}

/// For a file that this program just wrote itself
pub(super) fn own_options() -> DecodeOptions {
    Limits::OWN.options()
}

fn has_suffix(name: &str, suffix: &str) -> bool {
    name.len()
        .checked_sub(suffix.len())
        .and_then(|start| name.get(start..))
        .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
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
    ArchiveSnapshot::admit_directory(root, Limits::UNTRUSTED.entries as u64, 1 << 20)?;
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

/// An archive has more members or bytes than its [`Limits`] admit
#[derive(Debug, thiserror::Error)]
#[error("Fusion archive expansion limit exceeded")]
pub struct ExpansionLimit;

pub(super) struct Structural {
    pub data: Vec<u8>,
    pub meshes: Vec<String>,
}

pub(super) fn structural(bytes: &[u8], limits: Limits) -> Result<Structural> {
    let arena = DecodeArena::new();
    let (ctx, root) = DecodeContext::from_root_bytes(bytes, &arena, &limits.structural().policy)?;
    let mut budget = Budget {
        member: limits.member,
        bytes: limits.total,
        containers: limits.total,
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
    member: u64,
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
                if entry.uncompressed_size > self.member || entry.uncompressed_size > self.bytes {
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
    use super::*;

    #[test]
    fn a_caller_can_lower_and_raise_what_a_file_unpacks_to() {
        let standard = crate::Limits::default().expanded_bytes;
        assert_eq!(Limits::unpacked(standard), Limits::UNTRUSTED);
        let tight = Limits::unpacked(1024);
        assert_eq!((tight.member, tight.total), (1024, 1024));
        let wide = Limits::unpacked(256 << 20);
        assert_eq!((wide.member, wide.total), (256 << 20, 256 << 20));
        assert!(wide.input >= wide.total && wide.retained >= Limits::UNTRUSTED.retained);
        let size = Limits::UNTRUSTED.member + 1;
        assert!(Limits::UNTRUSTED.admit([size]).is_err());
        assert!(wide.admit([size]).is_ok());
        assert!(Limits::OWN.admit([size]).is_ok());
        assert!(Limits::OWN.admit(vec![0; 4097]).is_err());
    }
}
