//! The members of the archive

use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use eyre::{OptionExt, Result, bail, ensure};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipArchive, ZipWriter};

use crate::fusion::archive::{ExpansionLimit, Limits};

/// External ZIP attributes used by Autodesk Fusion for directory entries (`drwxrwxr-x` + DOS dir)
const FUSION_DIR_ATTRIBUTES: u32 = 0x41fd_0010;

/// External ZIP attributes used by Autodesk Fusion for regular file entries (`-rw-rw-r--`)
const FUSION_FILE_ATTRIBUTES: u32 = 0x81b4_0000;

/// The compression method of newer files, which the archive library does not know
const ZSTANDARD: u16 = 93;

/// One file of the archive
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its path
    pub name: String,
    /// What it holds, unpacked
    pub bytes: Vec<u8>,
}

/// All files of the archive in their order
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// The files. Folders have a name with `/` at its end and no bytes
    pub members: Vec<Member>,
}

impl Package {
    /// Unpacks an archive that this program made
    pub fn read(bytes: &[u8]) -> Result<Self> {
        Self::read_within(bytes, &Limits::OWN)
    }

    /// Unpacks an archive if it fits into some limits
    pub fn read_within(bytes: &[u8], limits: &Limits) -> Result<Self> {
        ensure!(bytes.len() as u64 <= limits.input, ExpansionLimit);
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        let sizes = (0..archive.len()).map(|index| Ok(archive.by_index_raw(index)?.size()));
        limits.admit(sizes.collect::<Result<Vec<_>>>()?)?;
        let mut members = Vec::with_capacity(archive.len());
        for index in 0..archive.len() {
            let mut file = archive.by_index_raw(index)?;
            let (name, size) = (file.name()?.into_owned(), file.size());
            // the raw reader checks no sum, so other methods go through the ordinary one
            #[expect(
                deprecated,
                reason = "the library names no method that it cannot unpack itself"
            )]
            let method = file.compression().to_u16();
            let mut out = Vec::with_capacity(usize::try_from(size)?);
            if method == ZSTANDARD {
                let mut packed = Vec::new();
                file.read_to_end(&mut packed)?;
                let decoder = ruzstd::decoding::StreamingDecoder::new(packed.as_slice())
                    .map_err(|e| eyre::eyre!("{name}: {e}"))?;
                decoder.take(size.saturating_add(1)).read_to_end(&mut out)?;
            } else {
                drop(file);
                archive
                    .by_index(index)?
                    .take(size.saturating_add(1))
                    .read_to_end(&mut out)?;
            }
            if out.len() as u64 != size {
                bail!("{name} unpacks to {} bytes and not to {size}", out.len());
            }
            members.push(Member { name, bytes: out });
        }
        Ok(Self { members })
    }

    /// Packs the archive again, without compression and with one fixed date. An archive that
    /// [`Self::read`] would not take is an error
    pub fn write(&self) -> Result<Vec<u8>> {
        Limits::OWN.admit(self.members.iter().map(|own| own.bytes.len() as u64))?;
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        let base = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(DateTime::default())
            .system(System::Unix);
        let dir_options = base.external_attributes(FUSION_DIR_ATTRIBUTES);
        let file_options = base.external_attributes(FUSION_FILE_ATTRIBUTES);

        // Fusion's BinaryDocumentStreamer requires explicit folder entries ahead of asset files
        let mut seen = BTreeSet::new();
        let mut dirs = Vec::new();
        for Member { name, .. } in &self.members {
            for (slash, _) in name.match_indices('/') {
                if slash == 0 {
                    continue;
                }
                let dir = &name[..=slash];
                if seen.insert(dir) {
                    dirs.push(dir);
                }
            }
        }
        for dir in dirs {
            out.add_directory(dir, dir_options)?;
        }
        for Member { name, bytes } in &self.members {
            if !name.ends_with('/') {
                out.start_file(name, file_options)?;
                out.write_all(bytes)?;
            }
        }
        Ok(out.finish()?.into_inner())
    }

    /// The names that contain a text and end with another
    pub fn find(&self, part: &str, ending: &str) -> Vec<&str> {
        let names = self.members.iter().map(|m| m.name.as_str());
        names
            .filter(|n| n.contains(part) && n.ends_with(ending))
            .collect()
    }

    /// The bytes of the member with a name
    pub fn get(&self, name: &str) -> Result<&[u8]> {
        let member = self.members.iter().find(|m| m.name == name);
        Ok(&member.ok_or_eyre(format!("no member {name}"))?.bytes)
    }

    /// Changes the bytes of the member with a name
    pub fn set(&mut self, name: &str, bytes: Vec<u8>) -> Result<()> {
        let member = self.members.iter_mut().find(|m| m.name == name);
        member.ok_or_eyre(format!("no member {name}"))?.bytes = bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_emits_explicit_fusion_directory_entries_before_files() -> Result<()> {
        let package = Package {
            members: vec![
                Member {
                    name: "Manifest.dat".into(),
                    bytes: b"root".to_vec(),
                },
                Member {
                    name: "FusionAssetName[Active]/Manifest.dat".into(),
                    bytes: b"asset".to_vec(),
                },
                Member {
                    name: "FusionAssetName[Active]/FusionDesignSegmentType1/MetaStream.dat".into(),
                    bytes: b"meta".to_vec(),
                },
                Member {
                    name: "FusionAssetName[Active]/Images.BlobParts/".into(),
                    bytes: Vec::new(),
                },
            ],
        };

        let bytes = package.write()?;
        let least = Limits {
            entries: 5,
            ..Limits::OWN
        };
        assert!(Package::read_within(&bytes, &least).is_err());
        let mut archive = ZipArchive::new(Cursor::new(bytes.as_slice()))?;
        let mut entries = Vec::new();
        for index in 0..archive.len() {
            let entry = archive.by_index(index)?;
            assert_eq!(entry.system(), System::Unix);
            entries.push((entry.name()?.into_owned(), entry.external_attributes()));
        }

        assert_eq!(
            entries,
            vec![
                ("FusionAssetName[Active]/".into(), FUSION_DIR_ATTRIBUTES),
                (
                    "FusionAssetName[Active]/FusionDesignSegmentType1/".into(),
                    FUSION_DIR_ATTRIBUTES,
                ),
                (
                    "FusionAssetName[Active]/Images.BlobParts/".into(),
                    FUSION_DIR_ATTRIBUTES,
                ),
                ("Manifest.dat".into(), FUSION_FILE_ATTRIBUTES),
                (
                    "FusionAssetName[Active]/Manifest.dat".into(),
                    FUSION_FILE_ATTRIBUTES,
                ),
                (
                    "FusionAssetName[Active]/FusionDesignSegmentType1/MetaStream.dat".into(),
                    FUSION_FILE_ATTRIBUTES,
                ),
            ]
        );

        let reread = Package::read(&bytes)?;
        assert_eq!(reread.get("Manifest.dat")?, b"root");
        assert_eq!(
            reread.get("FusionAssetName[Active]/Manifest.dat")?,
            b"asset"
        );
        assert_eq!(
            reread.get("FusionAssetName[Active]/FusionDesignSegmentType1/MetaStream.dat")?,
            b"meta"
        );
        Ok(())
    }
}
