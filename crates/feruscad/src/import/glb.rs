//! Parts for a page, a phone or a renderer, as GLB files

use feruscad_files::{self as files, GlbWriteError};
use feruscad_kernel::{FileError, Limit};

use super::step::StepAssembly;
use crate::fault::{Fault, FaultCode, FaultPlace, Result};
use crate::painted::Painted;

/// A finished GLB file and what is in it
///
/// The file is in meters with y up, as glTF 2.0 wants it, and the front of the model faces the viewer.
/// [`MeshFile::glb`](crate::MeshFile::glb) reads it back in millimeters
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenGlb(files::GlbFile);

impl WrittenGlb {
    /// The contents, for a file that ends in `.glb`
    pub fn bytes(&self) -> &[u8] {
        self.0.bytes()
    }

    /// The same as [`bytes`](Self::bytes), without a copy
    pub fn into_bytes(self) -> Vec<u8> {
        self.0.into_bytes()
    }

    /// How many parts it shows. A part of several bodies counts once for each, and every copy counts
    pub fn part_count(&self) -> usize {
        self.0.parts
    }

    /// How many different shapes there are. Copies share theirs
    pub fn mesh_count(&self) -> usize {
        self.0.meshes
    }

    /// How many triangles all parts have, with those of every copy
    pub fn triangle_count(&self) -> usize {
        self.0.triangles
    }

    /// How many different colors there are, with the light gray of what has none
    pub fn color_count(&self) -> usize {
        self.0.colors
    }
}

fn refused(name: &str, e: GlbWriteError) -> Fault {
    let subject = format!("GLB file {name}");
    let over = |limit: Limit| Fault::of_shape(&subject, limit.into());
    let fault = |code, reason: String| Fault::new(code, &subject, reason);
    match e {
        GlbWriteError::Empty => fault(FaultCode::File, e.to_string()).hint("add at least one part"),
        // the fault says the place itself
        GlbWriteError::TooThin(place) => fault(
            FaultCode::BadMesh,
            "a wall, a slit or an edge is too thin for the 32-bit numbers of a GLB file".into(),
        )
        .at(FaultPlace::Space(place.into()))
        .hint("make the wall or the slit there thicker, or close it"),
        GlbWriteError::Unsound(FileError::OverBudget(limit)) | GlbWriteError::OverBudget(limit) => {
            over(limit)
        }
        GlbWriteError::Unsound(_) => fault(FaultCode::BadMesh, e.to_string())
            .hint("a wall or gap may be too thin, or two surfaces touch along an edge"),
        GlbWriteError::OutOfReach => {
            fault(FaultCode::OutOfReach, e.to_string()).hint("move it by less than 1 km")
        }
        GlbWriteError::TooManyTriangles { .. }
        | GlbWriteError::TooManyParts { .. }
        | GlbWriteError::TooLong { .. } => fault(FaultCode::FileTooLarge, e.to_string())
            .hint("write fewer parts, or give round shapes a coarser tolerance"),
    }
}

impl StepAssembly {
    /// The same parts, groups, names, places and colors as a GLB file, for a page, a phone or a renderer
    ///
    /// Round faces look round and edges stay sharp, as each corner has the direction of its surface. Copies share
    /// their triangles. Unlike in a STEP file nothing is exact: the triangles are those of the solids, with
    /// 32-bit numbers. Fails without any part, with one that is no solid after rounding, and beyond 4,000,000
    /// triangles
    pub fn write_glb(&self) -> Result<WrittenGlb> {
        let written = files::write_glb(&self.group());
        written
            .map(WrittenGlb)
            .map_err(|e| refused(&self.name(), e))
    }
}

/// One solid as a GLB file. [`StepAssembly::write_glb`] takes several, or copies
pub fn write_glb(name: &str, part: impl Into<Painted>) -> Result<WrittenGlb> {
    StepAssembly::new(name)?.with(name, part)?.write_glb()
}
