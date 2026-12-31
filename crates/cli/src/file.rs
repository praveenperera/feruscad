//! Reading and replacing the files of a caller

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process;

use crate::crash::will_write;

/// The most that is read of one file, which is more than any model or font has
const MOST_BYTES: u64 = 64 << 20;

/// Reads a file whole, unless it is larger than anything that belongs here
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is no file"));
    }
    let mut bytes = Vec::new();
    file.take(MOST_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(io::Error::other("it is larger than 64 MB"));
    }
    Ok(bytes)
}

/// Puts a text or other bytes in the place of a file, so that at every moment the old one or the new one is there whole
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    Destination::Existing(fs::canonicalize(path)?)
        .stage(path, contents)?
        .commit()
}

/// Writes a file, in the place of one that is there or as a new one
pub fn put(path: &Path, contents: &[u8]) -> io::Result<()> {
    if path.try_exists()? {
        return replace(path, contents);
    }
    Destination::New(path.into())
        .stage(path, contents)?
        .commit()
}

/// Resolves the existing part of a path before an export creates its files
fn destination(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                // skipping a missing folder or a file before .. could replace an unrelated file;
                // macOS realpath collapses file/.. without checking for a directory
                if !fs::metadata(&resolved)?.is_dir() {
                    return Err(io::Error::from(io::ErrorKind::NotADirectory));
                }
                resolved = resolved.join(component).canonicalize()?;
                continue;
            }
            Component::Normal(_) => resolved.push(component),
            _ => {
                resolved.push(component);
                continue;
            }
        }
        match resolved.canonicalize() {
            Ok(target) => resolved = target,
            Err(e) if e.kind() == io::ErrorKind::NotFound && !resolved.is_symlink() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(resolved)
}

/// Why a file may not be replaced by one that a caller asks for beside an export
#[derive(Clone, Copy, Debug)]
pub enum Taken {
    /// The export writes it
    Written,
    /// An earlier export wrote it into the folder, and this design no longer has it
    Earlier,
    /// The design is made from it
    Read,
}

#[derive(Clone)]
struct Claim {
    why: Taken,
    /// The name that the caller knows
    path: PathBuf,
}

impl Claim {
    fn collision(&self) -> io::Error {
        let why = match self.why {
            Taken::Written => "the export already writes",
            Taken::Earlier => "an earlier export wrote",
            Taken::Read => "the export reads",
        };
        let reason = format!("{why} {}", self.path.display());
        io::Error::new(io::ErrorKind::AlreadyExists, reason)
    }
}

/// The name of a file, which is the same for all paths that lead to it
#[derive(Clone, PartialEq, Eq, Hash)]
enum Name {
    /// The system gives one name to a file that is there
    Existing(PathBuf),
    /// In small letters, as nobody knows yet whether the disk tells large ones apart
    New(OsString),
}

/// Where a path leads, and what tells whether another one leads there too
struct Spot {
    target: Destination,
    name: Name,
    /// Hard links have different names and the same file
    #[cfg(unix)]
    link: Option<(u64, u64)>,
}

impl Spot {
    fn of(path: &Path) -> io::Result<Self> {
        let target = destination(path)?;
        let metadata = match fs::metadata(&target) {
            Ok(metadata) => Some(metadata),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        #[cfg(unix)]
        let link = {
            use std::os::unix::fs::MetadataExt as _;
            let file = metadata.as_ref().filter(|own| own.is_file());
            file.map(|own| (own.dev(), own.ino()))
        };
        let (name, target) = match metadata {
            Some(_) => (
                Name::Existing(target.clone()),
                Destination::Existing(target),
            ),
            None => (
                Name::New(target.as_os_str().to_ascii_lowercase()),
                Destination::New(target),
            ),
        };
        Ok(Self {
            target,
            name,
            #[cfg(unix)]
            link,
        })
    }
}

/// The files that nothing beside an export may replace
#[derive(Default)]
pub struct Destinations {
    paths: HashMap<Name, Claim>,
    #[cfg(unix)]
    links: HashMap<(u64, u64), Claim>,
}

impl Destinations {
    /// Keeps files from being replaced by one that is reserved later
    ///
    /// They are not compared with each other, as the export replaces each of its files by itself, also
    /// where two are hard links to one. A path that leads nowhere is left out, since nothing can be
    /// reserved there either, and whoever writes it decides whether the export goes on without it
    pub fn protect(&mut self, why: Taken, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if let Ok(spot) = Spot::of(&path) {
                self.claim(&spot, Claim { why, path });
            }
        }
    }

    /// Resolves links before staging so that the rename uses the same destination as the check
    pub fn reserve(&mut self, path: &Path) -> io::Result<Destination> {
        let spot = Spot::of(path)?;
        if let Some(other) = self.claimed(&spot) {
            return Err(other.collision());
        }
        let claim = Claim {
            why: Taken::Written,
            path: path.into(),
        };
        self.claim(&spot, claim);
        Ok(spot.target)
    }

    fn claimed(&self, spot: &Spot) -> Option<&Claim> {
        let named = self.paths.get(&spot.name);
        #[cfg(unix)]
        let named = named.or_else(|| self.links.get(&spot.link?));
        named
    }

    /// The first claim to a file stays, so a refusal names what the export does with it
    fn claim(&mut self, spot: &Spot, claim: Claim) {
        #[cfg(unix)]
        if let Some(link) = spot.link {
            self.links.entry(link).or_insert_with(|| claim.clone());
        }
        self.paths.entry(spot.name.clone()).or_insert(claim);
    }
}

/// A file at its resolved location
pub enum Destination {
    /// An implicit assembly dependency must never replace another file.
    Sibling(PathBuf),
    Existing(PathBuf),
    New(PathBuf),
}

impl Destination {
    /// Stages replacements beside their targets and creates siblings exclusively in place.
    pub fn stage(&self, path: &Path, contents: &[u8]) -> io::Result<Staged> {
        let staged = match self {
            Self::Existing(target) => {
                // a rename only needs permission on the folder
                let file = OpenOptions::new().write(true).open(target)?;
                let staged = Staged::new(target.clone())?;
                staged
                    .file
                    .set_permissions(file.metadata()?.permissions())?;
                staged
            }
            Self::Sibling(target) => {
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(target)?;
                Staged {
                    target: None,
                    path: target.clone(),
                    file,
                    remove_on_drop: true,
                }
            }
            Self::New(target) => Staged::new(target.clone())?,
        };
        if let Err(error) = staged.write(contents) {
            return Err(match staged.discard() {
                Ok(()) => error,
                Err(leftover) => io::Error::other(format!("{error}; {leftover}")),
            });
        }
        will_write(path, contents);
        Ok(staged)
    }
}

/// Writes a file, unless something of this name is there. What stops halfway leaves nothing behind
pub fn create(path: &Path, text: &str) -> io::Result<()> {
    will_write(path, text.as_bytes());
    let mut file = File::create_new(path)?;
    file.write_all(text.as_bytes()).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })
}

/// An uncommitted file. Siblings already occupy their final names and need no rename.
#[must_use = "the file goes away unless committed"]
pub struct Staged {
    remove_on_drop: bool,
    target: Option<PathBuf>,
    path: PathBuf,
    file: File,
}

impl Staged {
    fn new(target: PathBuf) -> io::Result<Self> {
        let mut name = target.file_name().unwrap_or_default().to_os_string();
        name.push(format!(".{}.tmp", process::id()));
        let path = target.with_file_name(name);
        let file = File::create_new(&path)?;
        Ok(Self {
            target: Some(target),
            path,
            file,
            remove_on_drop: true,
        })
    }

    fn write(&self, contents: &[u8]) -> io::Result<()> {
        (&self.file).write_all(contents)?;
        self.file.sync_all()
    }

    /// Roll back explicitly so the caller can report any file left behind.
    pub fn discard(mut self) -> Result<(), String> {
        self.remove_on_drop = false;
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("could not remove {}: {e}", self.path.display())),
        }
    }

    /// Publish a replacement or keep a successfully written sibling.
    pub fn commit(mut self) -> io::Result<()> {
        if let Some(target) = &self.target {
            fs::rename(&self.path, target)?;
        }
        self.remove_on_drop = false;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.remove_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}
