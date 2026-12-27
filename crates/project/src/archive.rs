//! The zip archive around a project

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read as _, Write as _};

use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipArchive, ZipWriter};

use crate::file_name::{FileName, FileNameError};
use crate::limits::Limits;

/// Why an archive is not read or not written
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ArchiveError {
    /// No zip archive, or one that is cut short or contradicts itself
    #[error("this is no zip archive, or it is damaged: {0}")]
    Damaged(String),
    /// The archive has more bytes than the limit
    #[error("the archive has {bytes} bytes, and {most} are the most")]
    TooLong {
        /// How many it has
        bytes: u64,
        /// The limit
        most: u64,
    },
    /// The entries together have more bytes than the limit
    #[error("the archive unpacks to more than {most} bytes, the most that it may")]
    UnpacksTooLong {
        /// The limit
        most: u64,
    },
    /// One entry has more bytes than the limit
    #[error("{name} has more than {most} bytes, the most that it may")]
    EntryTooLong {
        /// The entry
        name: String,
        /// The limit
        most: u64,
    },
    /// An entry that gets suspiciously large, as in an archive that is made to fill the memory
    #[error("{name} gets more than {most} times larger when it is unpacked")]
    Swells {
        /// The entry, or `the archive`
        name: String,
        /// The limit
        most: u64,
    },
    /// More entries than the limit
    #[error("the archive has more than {most} entries, the most that it may")]
    TooManyEntries {
        /// The limit
        most: usize,
    },
    /// A name that leads out of the project, or that some system does not take
    #[error(transparent)]
    Name(#[from] FileNameError),
    /// Two entries with one name, so nobody can tell which one is meant
    #[error("the archive has the entry {name} twice")]
    Twice {
        /// The name
        name: String,
    },
    /// An entry that is no plain file, such as a link or one behind a password
    #[error("{name} is no plain file")]
    NoPlainFile {
        /// The entry
        name: String,
    },
}

fn damaged(why: impl ToString) -> ArchiveError {
    ArchiveError::Damaged(why.to_string())
}

/// An archive whose bytes follow from the entries alone
///
/// The entries are stored as they are. Packed ones would depend on the version of the packer, and
/// then the same project would not give the same archive after an update
pub(crate) fn packed(
    entries: &BTreeMap<String, &[u8]>,
    limits: &Limits,
) -> Result<Vec<u8>, ArchiveError> {
    let sizes = entries
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.len() as u64));
    check_sizes(sizes, limits)?;
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .last_modified_time(DateTime::default())
        .system(System::Unix);
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        archive
            .start_file(name.as_str(), options)
            .map_err(damaged)?;
        archive.write_all(bytes).map_err(damaged)?;
    }
    let bytes = archive.finish().map_err(damaged)?.into_inner();
    check_length(bytes.len(), limits)?;
    Ok(bytes)
}

fn check_length(bytes: usize, limits: &Limits) -> Result<(), ArchiveError> {
    let (bytes, most) = (bytes as u64, limits.archive_bytes);
    if bytes > most {
        return Err(ArchiveError::TooLong { bytes, most });
    }
    Ok(())
}

/// Adds up the entries, and stops at the first one that is too many or too long
fn check_sizes<'a>(
    entries: impl ExactSizeIterator<Item = (&'a str, u64)>,
    limits: &Limits,
) -> Result<u64, ArchiveError> {
    if entries.len() > limits.entries {
        let most = limits.entries;
        return Err(ArchiveError::TooManyEntries { most });
    }
    let mut all: u64 = 0;
    for (name, bytes) in entries {
        if bytes > limits.entry_bytes {
            return Err(ArchiveError::EntryTooLong {
                name: name.into(),
                most: limits.entry_bytes,
            });
        }
        all = all.saturating_add(bytes);
        if all > limits.unpacked_bytes {
            let most = limits.unpacked_bytes;
            return Err(ArchiveError::UnpacksTooLong { most });
        }
    }
    Ok(all)
}

/// What an entry has, or why its bytes are not those that were packed
pub(crate) type Contents = Result<Vec<u8>, ArchiveError>;

/// What the list at the end of an archive says about an entry
struct Listed {
    row: usize,
    name: FileName,
    bytes: u64,
}

/// The files of an archive that nobody has to trust. Folders are left out
///
/// All that the archive says about sizes is checked before anything is unpacked, and again while it
/// is. An entry that is damaged on its own leaves the others readable
pub(crate) fn unpacked(
    data: &[u8],
    limits: &Limits,
) -> Result<BTreeMap<FileName, Contents>, ArchiveError> {
    check_length(data.len(), limits)?;
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(damaged)?;
    let listed = listed(&mut archive, data.len() as u64, limits)?;
    let mut files = BTreeMap::new();
    for own in listed {
        let contents = contents(&mut archive, &own);
        files.insert(own.name, contents);
    }
    Ok(files)
}

fn listed(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    length: u64,
    limits: &Limits,
) -> Result<Vec<Listed>, ArchiveError> {
    if archive.len() > limits.entries {
        let most = limits.entries;
        return Err(ArchiveError::TooManyEntries { most });
    }
    // the reader keeps only the last of several entries with one name
    if archive.has_duplicate_names() {
        let name = "with one name".into();
        return Err(ArchiveError::Twice { name });
    }
    let mut files = Vec::with_capacity(archive.len());
    let mut names = BTreeSet::new();
    for row in 0..archive.len() {
        let entry = archive.by_index_data(row).map_err(damaged)?;
        let raw = std::str::from_utf8(entry.name_raw());
        let raw = raw.map_err(|_| damaged("the name of an entry is no UTF-8"))?;
        let is_folder = raw.ends_with('/');
        let name = FileName::of_entry(raw.strip_suffix('/').unwrap_or(raw))?;
        if !names.insert(name.folded()) {
            let name = name.to_string();
            return Err(ArchiveError::Twice { name });
        }
        let is_empty_folder = is_folder && entry.size() == 0;
        if entry.is_symlink() || entry.encrypted() || (is_folder && !is_empty_folder) {
            let name = name.to_string();
            return Err(ArchiveError::NoPlainFile { name });
        }
        if is_folder {
            continue;
        }
        let (bytes, from) = (entry.size(), entry.compressed_size());
        if bytes > Limits::FREE_BYTES && bytes > from.saturating_mul(limits.growth) {
            return Err(ArchiveError::Swells {
                name: name.to_string(),
                most: limits.growth,
            });
        }
        files.push(Listed { row, name, bytes });
    }
    let sizes = files.iter().map(|own| (own.name.as_str(), own.bytes));
    let all = check_sizes(sizes, limits)?;
    if all > Limits::FREE_BYTES && all > length.saturating_mul(limits.growth) {
        return Err(ArchiveError::Swells {
            name: "the archive".into(),
            most: limits.growth,
        });
    }
    // several entries over the same bytes unpack to far more than the archive holds
    if archive.has_overlapping_entries().map_err(damaged)? {
        return Err(damaged("two entries share their bytes"));
    }
    Ok(files)
}

fn contents(archive: &mut ZipArchive<Cursor<&[u8]>>, own: &Listed) -> Contents {
    let refused = |why: String| ArchiveError::Damaged(format!("{}: {why}", own.name));
    let entry = archive.by_index(own.row);
    let entry = entry.map_err(|e| refused(e.to_string()))?;
    let mut bytes = Vec::new();
    // one more than it should have, which shows an entry that goes on
    let mut entry = entry.take(own.bytes + 1);
    let read = entry.read_to_end(&mut bytes);
    read.map_err(|e| refused(e.to_string()))?;
    if bytes.len() as u64 != own.bytes {
        return Err(refused(
            "it has another length than the archive says".into(),
        ));
    }
    Ok(bytes)
}
