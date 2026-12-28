//! Projects in files

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

use crate::archive::ArchiveError;
use crate::digest::Digest;
use crate::limits::Limits;
use crate::open::{OpenError, Reopened, open_project_bytes};
use crate::project::Project;
use crate::save::{SaveError, save_project_bytes};

/// Why a file is not written or not read
#[derive(Debug, Error)]
pub enum DiskError {
    /// The file system says no
    #[error("{}: {why}", path.display())]
    File {
        /// The file
        path: PathBuf,
        /// What it says
        why: io::Error,
    },
    /// The project cannot be saved
    #[error(transparent)]
    Save(#[from] SaveError),
    /// The file gives no project
    #[error("{}: {why}", path.display())]
    Open {
        /// The file
        path: PathBuf,
        /// Why
        #[source]
        why: Box<OpenError>,
    },
}

/// Saves a project in a file, and gives the digest of it
///
/// The file is there whole or as it was before, also when the program is stopped halfway
pub fn save_project(project: &Project, path: &Path) -> Result<Digest, DiskError> {
    let saved = save_project_bytes(project)?;
    let refused = |why| DiskError::File {
        path: path.into(),
        why,
    };
    let name = path.file_name();
    let name = name.ok_or_else(|| refused(io::ErrorKind::InvalidFilename.into()))?;
    static NEXT_PART: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let mut attempt = 0u32;
    let (beside, mut file) = loop {
        let seq = NEXT_PART.fetch_add(1, Ordering::Relaxed);
        let mut beside = OsString::from(".");
        beside.push(name);
        beside.push(format!(".{pid}.{seq}.part"));
        let beside = path.with_file_name(beside);
        match File::create_new(&beside) {
            Ok(file) => break (beside, file),
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists && attempt < 64 => {
                attempt += 1;
            }
            Err(why) => return Err(refused(why)),
        }
    };
    let written = file
        .write_all(&saved.bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&beside, path));
    if written.is_err() {
        // the first fault is the one to tell about
        let _ = fs::remove_file(&beside);
    }
    written.map_err(refused)?;
    Ok(saved.digest)
}

/// Opens a project from a file. Reads no more of it than [`Limits::STANDARD`] allows
pub fn open_project(path: &Path) -> Result<Reopened, DiskError> {
    let refused = |why| DiskError::File {
        path: path.into(),
        why,
    };
    let most = Limits::STANDARD.archive_bytes;
    let file = File::open(path).map_err(refused)?;
    let mut bytes = Vec::new();
    let mut start = file.take(most + 1);
    start.read_to_end(&mut bytes).map_err(refused)?;
    let opened = if bytes.len() as u64 > most {
        let bytes = bytes.len() as u64;
        Err(ArchiveError::TooLong { bytes, most }.into())
    } else {
        open_project_bytes(&bytes)
    };
    opened.map_err(|why| DiskError::Open {
        path: path.into(),
        why: why.into(),
    })
}
