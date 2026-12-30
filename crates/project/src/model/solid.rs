//! Finished solids that a model starts from, as files from which the very same solid comes back

use std::collections::HashSet;
use std::fmt;

use feruscad_files::parametric::Key;
use feruscad_files::read_step;
use feruscad_kernel::{FaceName, FacePart, Id, Mesh, Solid, Tolerance, Triangle, V3, v3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::digest::{Blob, Digest};
use crate::file_name::FileName;
use crate::json::Number;

/// How closely flat facets follow the round faces of an imported file
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Facets {
    /// [`Tolerance::STANDARD`]
    #[default]
    Standard,
    /// As [`Tolerance::new`] takes them
    Custom {
        /// The largest gap between curve and facet in mm
        chord: f64,
        /// The largest turn per facet in degrees
        degrees: f64,
    },
}

/// The STEP file that the first solid of a part came from, and which body of it
///
/// The file keeps the exact round faces, which no list of triangles has. The project reads it again
/// and refuses it when another solid comes out
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedFile {
    /// What it is called in the project
    pub name: FileName,
    /// The bytes of the file
    pub contents: Blob,
    /// The place of the body in [`StepModel::bodies`](feruscad_files::StepModel::bodies)
    pub body: usize,
    /// How it was read
    pub facets: Facets,
}

/// Why no solid comes out of a file
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0}")]
pub(crate) struct NoSolid(String);

fn refused(why: impl fmt::Display) -> NoSolid {
    NoSolid(why.to_string())
}

/// Where the solid of a part is in the archive, and how to read it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SolidText {
    pub(super) sha256: Digest,
    pub(super) reader: ReaderText,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum ReaderText {
    /// Triangles with the names of their faces
    Mesh,
    Step {
        file: FileName,
        body: usize,
        facets: FacetsText,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum FacetsText {
    Standard,
    Custom { chord: Number, degrees: Number },
}

impl From<Facets> for FacetsText {
    fn from(own: Facets) -> Self {
        match own {
            Facets::Standard => Self::Standard,
            Facets::Custom { chord, degrees } => Self::Custom {
                chord: Number(chord),
                degrees: Number(degrees),
            },
        }
    }
}

impl From<FacetsText> for Facets {
    fn from(own: FacetsText) -> Self {
        match own {
            FacetsText::Standard => Self::Standard,
            FacetsText::Custom { chord, degrees } => Self::Custom {
                chord: chord.0,
                degrees: degrees.0,
            },
        }
    }
}

impl ImportedFile {
    pub(super) fn text(&self) -> SolidText {
        SolidText {
            sha256: self.contents.digest(),
            reader: ReaderText::Step {
                file: self.name.clone(),
                body: self.body,
                facets: self.facets.into(),
            },
        }
    }

    pub(super) fn solid(&self) -> Result<Solid, NoSolid> {
        let tolerance = match self.facets {
            Facets::Standard => Tolerance::STANDARD,
            Facets::Custom { chord, degrees } => Tolerance::new(chord, degrees).map_err(refused)?,
        };
        let model = read_step(self.contents.bytes(), tolerance).map_err(refused)?;
        let body = model.bodies.get(self.body);
        let body = body.ok_or_else(|| refused(format!("it has no body {}", self.body)))?;
        let shape = body.shape.as_ref().map_err(refused)?;
        Ok(shape.painted.solid().clone())
    }
}

/// The first bytes of a mesh in the archive
const MESH: &[u8; 8] = b"FCMESH1\n";

/// Maximum face-name entries accepted in one mesh
const MAX_FACE_NAMES: usize = 65_536;

/// The triangles of a solid and the names of its faces
///
/// Counts are 32-bit numbers and coordinates 64-bit floats, the lowest byte first: the mark, the
/// counts of points, triangles and names, the points, three point numbers for each triangle, and for
/// each name its text, its part tag (`0` whole, `1` start, `2` end, `3` side with `n` and `of`), and
/// its triangles, both with their count in front
pub(super) fn mesh_of(solid: &Solid) -> Result<Blob, NoSolid> {
    let mut out = MESH.to_vec();
    let count = |own: usize| {
        let own = u32::try_from(own).map_err(|_| refused("it has too many triangles"))?;
        Ok::<_, NoSolid>(own.to_le_bytes())
    };
    let all = solid.named_triangles();
    let mut named: Vec<(FaceName, Vec<Triangle>)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let feature = all[i].0.feature_name();
        let start = i;
        while i < all.len() && all[i].0.feature_name() == feature {
            i += 1;
        }
        let group = &all[start..i];
        let mut covered = HashSet::new();
        for (name, triangles) in group {
            if name.selection() != FacePart::All && !triangles.is_empty() {
                covered.extend(triangles.iter().copied());
                named.push((name.clone(), triangles.clone()));
            }
        }
        for (name, triangles) in group {
            if name.selection() == FacePart::All {
                let extra: Vec<Triangle> = triangles
                    .iter()
                    .copied()
                    .filter(|t| !covered.contains(t))
                    .collect();
                if !extra.is_empty() {
                    named.push((name.clone(), extra));
                }
            }
        }
    }
    if named.len() > MAX_FACE_NAMES {
        return Err(refused("it has too many face names"));
    }
    let corners = solid.corners().as_slice();
    for own in [solid.points().len(), corners.len() / 3, named.len()] {
        out.extend(count(own)?);
    }
    for V3 { x, y, z } in solid.points().as_slice() {
        out.extend([x, y, z].into_iter().flat_map(|own| own.to_le_bytes()));
    }
    for corner in corners {
        out.extend(count(corner.row())?);
    }
    for (name, triangles) in named {
        let text = name.feature_name();
        out.extend(count(text.len())?);
        out.extend(text.as_bytes());
        match name.selection() {
            FacePart::All => out.push(0),
            FacePart::Start => out.push(1),
            FacePart::End => out.push(2),
            FacePart::Side { n, of } => {
                out.push(3);
                out.extend(count(n)?);
                out.extend(count(of)?);
            }
        }
        out.extend(count(triangles.len())?);
        for own in triangles {
            out.extend(count(own.row())?);
        }
    }
    Ok(out.into())
}

/// What is left to read of a mesh. No count takes memory before the bytes behind it are there
struct Rest<'a>(&'a [u8]);

impl<'a> Rest<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], NoSolid> {
        let split = self.0.split_at_checked(count);
        let (own, rest) = split.ok_or_else(|| refused("the mesh is cut short"))?;
        self.0 = rest;
        Ok(own)
    }

    fn rows<const N: usize>(&mut self, count: usize) -> Result<&'a [[u8; N]], NoSolid> {
        let bytes = count.checked_mul(N);
        let bytes = bytes.ok_or_else(|| refused("the mesh is too long"))?;
        Ok(self.take(bytes)?.as_chunks().0)
    }

    fn count(&mut self) -> Result<usize, NoSolid> {
        let [own] = self.rows::<4>(1)? else {
            return Err(refused("the mesh is cut short"));
        };
        usize::try_from(u32::from_le_bytes(*own)).map_err(refused)
    }
}

pub(super) fn solid_of(mesh: &[u8]) -> Result<Solid, NoSolid> {
    let mut rest = Rest(mesh);
    if rest.take(MESH.len())? != MESH {
        return Err(refused("this is no mesh of a project"));
    }
    let (points, triangles, names) = (rest.count()?, rest.count()?, rest.count()?);
    if names > MAX_FACE_NAMES {
        return Err(refused("the mesh has too many face names"));
    }
    let numbers = points.checked_mul(3);
    let numbers = rest.rows::<8>(numbers.ok_or_else(|| refused("the mesh is too long"))?)?;
    let points = numbers.as_chunks::<3>().0.iter();
    let points = points.map(|own| {
        let [x, y, z] = own.map(f64::from_le_bytes);
        v3(x, y, z)
    });
    let corners = triangles.checked_mul(3);
    let corners = rest.rows::<4>(corners.ok_or_else(|| refused("the mesh is too long"))?)?;
    let corners = corners.as_chunks::<3>().0.iter();
    let corners = corners.map(|own| own.map(u32::from_le_bytes));
    let mesh = Mesh::new(points.collect(), corners.collect()).map_err(refused)?;
    let solid = mesh.to_solid().map_err(refused)?;
    let mut entries = Vec::with_capacity(names);
    for _ in 0..names {
        let length = rest.count()?;
        let text = std::str::from_utf8(rest.take(length)?).map_err(refused)?;
        let [tag] = *rest.take(1)? else {
            return Err(refused("the mesh is cut short"));
        };
        let base = FaceName::feature(text);
        let name = match tag {
            0 => base,
            1 => base.start(),
            2 => base.end(),
            3 => {
                let n = rest.count()?;
                let of = rest.count()?;
                base.side(n, of)
            }
            _ => return Err(refused("the mesh has an unknown face part")),
        };
        let count = rest.count()?;
        let rows = rest.rows::<4>(count)?.iter();
        let rows = rows.map(|own| u32::from_le_bytes(*own) as usize);
        let named: Vec<Triangle> = rows.map(Triangle::new).collect();
        entries.push((name, named));
    }
    if !rest.0.is_empty() {
        return Err(refused("the mesh goes on behind its end"));
    }
    let refs: Vec<(&FaceName, &[Triangle])> = entries
        .iter()
        .map(|(name, tris)| (name, tris.as_slice()))
        .collect();
    solid.with_named_parts(&refs).map_err(refused)
}

/// The solid that stays when only its triangles and the names of its faces are kept
pub(super) fn plain(solid: &Solid) -> Result<Solid, NoSolid> {
    solid_of(mesh_of(solid)?.bytes())
}

/// Says which part a fault is about
pub(super) fn of_part(part: &Key, why: &NoSolid) -> String {
    format!("{part}: {why}")
}
