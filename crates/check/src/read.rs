//! Reads files that nobody vouches for. What comes out has been checked once and as a whole

mod folder;
mod listed;
mod stl;
mod threemf;

use std::fs::{File, metadata};
use std::io::Read as _;
use std::path::{Path, PathBuf};

pub use folder::PartsError;
pub(crate) use folder::{
    Corner, Files, PartFile, PartList, Role, Told, digest, listed_bytes, listed_corners, rigid,
};
pub(crate) use listed::{Listed, alone, load};
pub use listed::{Part, read_parts};
pub use stl::StlError;
pub use threemf::{Body, Item, Material, Plate, Project, Settings, ThreeMfError};

use crate::mesh::Mesh;

/// How much work is allowed to read a file or a folder
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum total bytes read, including lists, certificates and repeated files
    ///
    /// For 3MF files, both the archive read from disk and the bytes unpacked count
    pub bytes: u64,
    /// The most triangles of all meshes, each counted as often as the file places it
    ///
    /// Each certificate separation witness can also visit at most three times this many corners,
    /// counting repeat visits by different planes.
    pub triangles: usize,
    /// The most objects of a 3MF file inside each other
    pub depth: usize,
    /// The most elements of an XML file inside each other
    pub nesting: usize,
}

impl Limits {
    /// 1.5 GB across all files and unpacked 3MF contents, and 30 million triangles
    pub const USUAL: Self = Self {
        bytes: 1_500_000_000,
        triangles: 30_000_000,
        depth: 40,
        nesting: 256,
    };

    pub(crate) fn budget(self) -> ReadBudget {
        ReadBudget {
            total_bytes: self.bytes,
            left: self,
        }
    }
}

/// A single load keeps its original byte limit for errors as the allowance shrinks
pub(crate) struct ReadBudget {
    total_bytes: u64,
    pub(crate) left: Limits,
}

impl ReadBudget {
    /// Charge the bytes actually read, even when a file changed size during the read
    pub(crate) fn read(&mut self, path: &Path) -> Result<Vec<u8>, ReadError> {
        let data = bytes(path, self)?;
        self.left.bytes = self.left.bytes.saturating_sub(data.len() as u64);
        Ok(data)
    }

    /// Archive readers see only the remaining bytes, but the caller set a limit for the whole load
    fn read_as<T>(
        &mut self,
        path: &Path,
        parse: impl FnOnce(&[u8], &mut Limits) -> Result<T, ReadError>,
    ) -> Result<T, ReadError> {
        let data = self.read(path)?;
        parse(&data, &mut self.left).map_err(|why| match why {
            ReadError::ThreeMf(ThreeMfError::TooLarge(_)) => {
                ThreeMfError::TooLarge(self.total_bytes).into()
            }
            other => other,
        })
    }
}

/// Why nothing can be said about a file
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The file or folder cannot be opened or read
    #[error("cannot read {}", path.display())]
    Io {
        /// The file or folder
        path: PathBuf,
        /// What the system says
        source: std::io::Error,
    },
    /// Reading the file would exceed the total byte limit
    #[error("reading {} exceeds the total read limit of {limit} bytes", path.display())]
    TooLarge {
        /// The file
        path: PathBuf,
        /// The total limit in bytes for this load
        limit: u64,
    },
    /// An STL file that does not hold a mesh
    #[error("{name} {why}")]
    Stl {
        /// The name of the file
        name: String,
        /// What is wrong with it
        why: StlError,
    },
    /// A 3MF file that does not hold placed meshes
    #[error(transparent)]
    ThreeMf(#[from] ThreeMfError),
    /// A folder whose `parts.json` cannot be used
    #[error(transparent)]
    Parts(#[from] PartsError),
    /// A folder without anything to measure
    #[error("{} has no parts.json, and no STL or 3MF files", .0.display())]
    EmptyFolder(PathBuf),
    /// A mesh of which nothing is left without the triangles that are lines
    #[error("{0} has a mesh without any area")]
    NoArea(String),
}

/// A mesh with its name in the file
#[derive(Clone, Debug)]
pub struct NamedMesh {
    /// The name in a 3MF file, or that of the file
    pub name: String,
    /// The item of the build of a 3MF file that it belongs to. Meshes of one item are bodies of one part
    pub item: usize,
    /// The mesh where it lies, in mm
    pub mesh: Mesh,
}

/// Reads an STL file in either form, or the placed meshes of a 3MF file
pub fn read_file(path: &Path, limits: &Limits) -> Result<Vec<NamedMesh>, ReadError> {
    let name = file_name(path);
    limits
        .budget()
        .read_as(path, |data, left| read_bytes(data, &name, left))
}

/// Reads the bytes of a file with this name. Its ending tells a 3MF file from an STL file
pub fn read_bytes(data: &[u8], name: &str, limits: &Limits) -> Result<Vec<NamedMesh>, ReadError> {
    let stem = stem(name);
    if has_ending(name, ".3mf") {
        let mut left = *limits;
        return threemf::read(data, &mut left)?
            .into_iter()
            .map(|p| {
                let name = if p.name.is_empty() {
                    stem.to_owned()
                } else {
                    p.name
                };
                match Mesh::new(&p.corners) {
                    Some(mesh) => Ok(NamedMesh {
                        name,
                        item: p.item,
                        mesh,
                    }),
                    None => Err(ReadError::NoArea(name)),
                }
            })
            .collect();
    }
    let corners = corners_of(data, name, limits)?;
    let mesh = Mesh::new(&corners).ok_or_else(|| ReadError::Stl {
        name: name.to_owned(),
        why: StlError::Empty,
    })?;
    Ok(vec![NamedMesh {
        name: stem.to_owned(),
        item: 0,
        mesh,
    }])
}

/// Reads all that a slicer finds in a 3MF file, supports and modifiers included
pub fn read_project(path: &Path, limits: &Limits) -> Result<Project, ReadError> {
    limits
        .budget()
        .read_as(path, |data, left| threemf::read_project(data, left))
}

/// The corners of each triangle of an STL file in either form
pub(crate) fn corners_of(
    data: &[u8],
    name: &str,
    limits: &Limits,
) -> Result<Vec<[crate::Point; 3]>, ReadError> {
    stl::read(data, limits.triangles).map_err(|why| ReadError::Stl {
        name: name.to_owned(),
        why,
    })
}

/// The corners of each triangle of a binary STL file
pub(crate) fn binary_corners(
    data: &[u8],
    limits: &Limits,
) -> Result<Vec<[crate::Point; 3]>, StlError> {
    stl::binary(data, limits.triangles)
}

/// All bytes of a file that is no larger than the limit
fn bytes(path: &Path, budget: &ReadBudget) -> Result<Vec<u8>, ReadError> {
    let io = |source| ReadError::Io {
        path: path.to_owned(),
        source,
    };
    let too_large = || ReadError::TooLarge {
        path: path.to_owned(),
        limit: budget.total_bytes,
    };
    let about = metadata(path).map_err(io)?;
    if about.len() > budget.left.bytes {
        return Err(too_large());
    }
    let mut out = Vec::with_capacity(usize::try_from(about.len()).unwrap_or(0));
    // a pipe or a file that grows tells no length beforehand
    File::open(path)
        .map_err(io)?
        .take(budget.left.bytes.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(io)?;
    if out.len() as u64 > budget.left.bytes {
        Err(too_large())
    } else {
        Ok(out)
    }
}

/// Whether a name ends like this, in capitals or small letters, with something before it
pub(crate) fn has_ending(name: &str, ending: &str) -> bool {
    let (name, ending) = (name.as_bytes(), ending.as_bytes());
    name.len() > ending.len() && name[name.len() - ending.len()..].eq_ignore_ascii_case(ending)
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn stem(name: &str) -> &str {
    name.rfind('.').map_or(name, |dot| &name[..dot])
}
