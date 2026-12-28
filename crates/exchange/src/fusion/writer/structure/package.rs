//! The members of the archive

use std::io::{Cursor, Read, Write};

use eyre::{OptionExt, Result, bail};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

/// The compression method of newer files, which the archive library does not know
const ZSTANDARD: u16 = 93;

/// Most bytes that one member may unpack to
const MOST_BYTES: u64 = 1 << 30;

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
    /// Unpacks an archive
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        let mut members = Vec::with_capacity(archive.len());
        for index in 0..archive.len() {
            let mut file = archive.by_index_raw(index)?;
            let (name, size) = (file.name()?.into_owned(), file.size());
            if size > MOST_BYTES {
                bail!("{name} is too large");
            }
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
                decoder.take(MOST_BYTES).read_to_end(&mut out)?;
            } else {
                drop(file);
                archive
                    .by_index(index)?
                    .take(MOST_BYTES)
                    .read_to_end(&mut out)?;
            }
            if out.len() as u64 != size {
                bail!("{name} unpacks to {} bytes and not to {size}", out.len());
            }
            members.push(Member { name, bytes: out });
        }
        Ok(Self { members })
    }

    /// Packs the archive again, without compression and with one fixed date
    pub fn write(&self) -> Result<Vec<u8>> {
        let mut out = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(DateTime::default());
        for Member { name, bytes } in &self.members {
            if name.ends_with('/') {
                out.add_directory(name.trim_end_matches('/'), options)?;
            } else {
                out.start_file(name, options)?;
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
