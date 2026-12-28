//! STL files, binary and text

use std::fmt::Write;

use feruscad_kernel::{
    Bounds, FileError, FileMesh, Mesh, ORIGIN, ShapeErrorKind::OutOfReach, Solid, V3,
    point_in_file, v3,
};

use crate::error::{FilePlace, ImportError, ImportErrorKind};
use crate::mesh::{MOST_TRIANGLES, mesh_of};
use crate::part_name::PartName;
use crate::text::{MOST_BYTES, Words, check_length, lines, name, without_mark};
use crate::unit::FileUnit;

/// Bytes before the first triangle of a binary file: a title and the number of triangles
const HEAD: usize = 84;
/// Bytes of a triangle: a normal, three corners and two spare bytes
const FACET: usize = 50;

/// Reads a binary or text STL file
///
/// STL has no unit, so `unit` says what its numbers mean. Corners at the same 32-bit place become
/// one point, and triangles with two corners in one place are left out. The normals in the file are
/// not used, as the order of the corners already says which side is out. A size that does not match
/// the number of triangles is refused. The result may hold several bodies, see
/// [`Mesh::to_solids`]
pub fn read_stl(data: &[u8], unit: FileUnit) -> Result<Mesh, ImportError> {
    mesh_of(read_stl_facets(data, unit)?)
}

/// The corners of each triangle that an STL file lists, in mm and in the order of the file
///
/// For numbers of triangles that another file gives. [`read_stl`] leaves some triangles out, and here
/// all of them are in
pub fn read_stl_facets(data: &[u8], unit: FileUnit) -> Result<Vec<[V3; 3]>, ImportError> {
    Ok(read_stl_details(data, unit)?.facets)
}

/// Facets in file order and the labels of text STL solids
pub struct StlFacets {
    /// All facets, including those with coincident corners
    pub facets: Vec<[V3; 3]>,
    /// One label per text solid, empty for a binary STL
    pub names: Vec<String>,
}

/// Reads STL facets with the names from text solid records
pub fn read_stl_details(data: &[u8], unit: FileUnit) -> Result<StlFacets, ImportError> {
    check_length(data)?;
    let scale = unit.millimeters();
    let wrong = |wanted: u64| ImportErrorKind::WrongLength {
        wanted,
        found: data.len() as u64,
    };
    // binary headers may start with the word solid too, so the size decides
    let binary = data.split_at_checked(HEAD).map(|(head, facets)| {
        let count = u32::from_le_bytes([head[80], head[81], head[82], head[83]]);
        (u64::from(count) * FACET as u64, facets)
    });
    if let Some((wanted, facets)) = binary
        && facets.len() as u64 == wanted
    {
        return Ok(StlFacets {
            facets: read_binary(facets, scale)?,
            names: Vec::new(),
        });
    }
    let text = without_mark(data);
    if is_text(text) {
        return read_text(text, scale);
    }
    let wanted = binary.map_or(0, |(facets, _)| facets);
    Err(wrong(HEAD as u64 + wanted).into())
}

fn is_text(data: &[u8]) -> bool {
    let start = data.trim_ascii_start().get(..5);
    // a damaged binary file has zeros in its header or its numbers
    start.is_some_and(|word| word.eq_ignore_ascii_case(b"solid")) && !data.contains(&0)
}

fn read_binary(facets: &[u8], scale: f64) -> Result<Vec<[V3; 3]>, ImportError> {
    let (facets, _) = facets.as_chunks::<FACET>();
    if facets.len() > MOST_TRIANGLES {
        return Err(ImportErrorKind::TooMany {
            most: MOST_TRIANGLES,
        }
        .into());
    }
    let mut places = Vec::with_capacity(facets.len());
    for (t, facet) in facets.iter().enumerate() {
        places.push(read_facet(facet, scale, t)?);
    }
    Ok(places)
}

fn read_facet(facet: &[u8; FACET], scale: f64, t: usize) -> Result<[V3; 3], ImportError> {
    let corner = |bytes: &[[u8; 4]]| {
        let at = |i: usize| f64::from(f32::from_le_bytes(bytes[i])) * scale;
        let p = v3(at(0), at(1), at(2));
        p.is_in_reach().then_some(p)
    };
    let (numbers, _) = facet.as_chunks::<4>();
    // the first three are the normal
    let corners = [3, 6, 9].map(|k| corner(&numbers[k..k + 3]));
    let [Some(a), Some(b), Some(c)] = corners else {
        let kind = ImportErrorKind::Shape(OutOfReach.into());
        return Err(kind.at(FilePlace::Triangle(t)));
    };
    Ok([a, b, c])
}

/// Binary STL in millimeters, assembled one checked placement at a time
pub struct StlWriter {
    bytes: Vec<u8>,
    limit: usize,
}

impl StlWriter {
    /// Reserves space for up to `triangles` facets within the caller's byte limit
    ///
    /// The actual number can be smaller when rounding joins two corners
    pub fn new(triangles: usize, byte_limit: usize) -> Result<Self, FileError> {
        let limit = byte_limit
            .min(MOST_BYTES)
            .min(HEAD + FACET * MOST_TRIANGLES);
        if limit < HEAD {
            return Err(FileError::TooLarge);
        }
        let size = HEAD + FACET * triangles.min((limit - HEAD) / FACET);
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| FileError::TooLarge)?;
        bytes.extend_from_slice(b"FerusCAD, millimeters");
        bytes.resize(HEAD, 0);
        Ok(Self { bytes, limit })
    }

    /// Appends the facets without keeping the mesh. Fails before writing if they do not fit
    pub fn push(&mut self, mesh: &FileMesh) -> Result<(), FileError> {
        let count = mesh.triangles().len();
        if count > (self.limit - self.bytes.len()) / FACET {
            return Err(FileError::TooLarge);
        }
        self.bytes
            .try_reserve_exact(count * FACET)
            .map_err(|_| FileError::TooLarge)?;
        for (triangle, &normal) in mesh.triangles().iter().zip(mesh.normals()) {
            let corners = triangle.iter().flat_map(|&p| mesh.points()[p as usize]);
            for n in in_file(normal).into_iter().chain(corners) {
                self.bytes.extend_from_slice(&n.to_le_bytes());
            }
            self.bytes.extend_from_slice(&[0, 0]);
        }
        Ok(())
    }

    /// Writes the final triangle count and returns the complete file
    pub fn finish(mut self) -> Result<Vec<u8>, FileError> {
        let count = (self.bytes.len() - HEAD) / FACET;
        if count == 0 {
            return Err(FileError::Empty);
        }
        self.bytes[80..HEAD].copy_from_slice(&(count as u32).to_le_bytes());
        Ok(self.bytes)
    }
}

/// Checks binary STL in millimeters against the emitted facet counts in placement order
///
/// Returns one box per placement without assembling an indexed mesh. Refuses a changed
/// count, missing or extra bytes, out-of-reach coordinates and coincident corners.
/// `counts` must sum to the file's facet count (`Truncated` when the sum exceeds the file,
/// `BadSyntax` when extra facets remain)
pub fn read_stl_bounds(data: &[u8], counts: &[usize]) -> Result<Vec<Bounds>, ImportError> {
    check_length(data)?;
    let (head, body) = data
        .split_at_checked(HEAD)
        .ok_or(ImportErrorKind::Truncated)?;
    let count = u32::from_le_bytes([head[80], head[81], head[82], head[83]]) as usize;
    let wanted = HEAD as u64 + count as u64 * FACET as u64;
    if wanted != data.len() as u64 {
        return Err(ImportErrorKind::WrongLength {
            wanted,
            found: data.len() as u64,
        }
        .into());
    }
    if count > MOST_TRIANGLES {
        return Err(ImportErrorKind::TooMany {
            most: MOST_TRIANGLES,
        }
        .into());
    }
    if count == 0 || counts.contains(&0) {
        return Err(ImportErrorKind::Empty.into());
    }
    let mut facets = body.as_chunks::<FACET>().0.iter().enumerate();
    let mut boxes = Vec::new();
    for &n in counts {
        if n > facets.len() {
            return Err(ImportErrorKind::Truncated.into());
        }
        let mut bounds = Bounds::NONE;
        for (i, facet) in facets.by_ref().take(n) {
            let [a, b, c] = read_facet(facet, 1.0, i)?;
            if a == b || b == c || c == a {
                return Err(ImportErrorKind::Shape(
                    feruscad_kernel::ShapeErrorKind::Degenerate.into(),
                )
                .at(FilePlace::Triangle(i)));
            }
            for p in [a, b, c] {
                bounds = bounds.join(Bounds { low: p, high: p });
            }
        }
        boxes.push(bounds);
    }
    if facets.len() != 0 {
        return Err(ImportErrorKind::BadSyntax.into());
    }
    Ok(boxes)
}

/// The line that a text STL needs next
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Solid,
    FacetOrEnd,
    Loop,
    Corner(usize),
    LoopEnd,
    FacetEnd,
}

fn read_text(data: &[u8], scale: f64) -> Result<StlFacets, ImportError> {
    let mut names = Vec::new();
    let mut out = Vec::new();
    let mut next = Next::Solid;
    let mut corners = [ORIGIN; 3];
    let mut last = 0;
    for (i, line) in lines(data).enumerate() {
        last = i + 1;
        let mut words = Words::new(line, last);
        let word = words.next();
        if word.is_empty() {
            continue;
        }
        let is = |wanted: &str| word.eq_ignore_ascii_case(wanted.as_bytes());
        next = match next {
            Next::Solid if is("solid") => {
                names.push(name(words.rest()));
                Next::FacetOrEnd
            }
            Next::FacetOrEnd if is("facet") => Next::Loop,
            Next::FacetOrEnd if is("endsolid") => Next::Solid,
            Next::Loop if is("outer") => Next::Corner(0),
            Next::Corner(k) if is("vertex") => {
                // as in a binary file, so that two ways to write one place meet
                let p = point_in_file(words.numbers()?) * scale;
                if !p.is_in_reach() {
                    return Err(words.fault(ImportErrorKind::Shape(OutOfReach.into())));
                }
                corners[k] = p;
                if k == 2 {
                    Next::LoopEnd
                } else {
                    Next::Corner(k + 1)
                }
            }
            Next::LoopEnd if is("endloop") => Next::FacetEnd,
            Next::FacetEnd if is("endfacet") => {
                if out.len() == MOST_TRIANGLES {
                    let most = MOST_TRIANGLES;
                    return Err(words.fault(ImportErrorKind::TooMany { most }));
                }
                out.push(corners);
                Next::FacetOrEnd
            }
            _ => return Err(words.fault(ImportErrorKind::BadSyntax)),
        };
    }
    if next != Next::Solid {
        return Err(ImportErrorKind::Truncated.on_line(last));
    }
    Ok(StlFacets { facets: out, names })
}

/// Several solids in one text STL, in millimeters, for tools that do not read the binary form. It
/// is about five times as large
///
/// Holds the same numbers as [`FileMesh::to_stl`] and fails in the same cases as [`FileMesh::new`]
pub fn write_stl_text(solids: &[Solid], name: &PartName) -> Result<String, FileError> {
    let m = FileMesh::new(solids)?;
    let mut out = format!("solid {name}\n");
    for (t, n) in m.triangles().iter().zip(m.normals()) {
        out.push_str("facet normal");
        push_numbers(&mut out, in_file(*n));
        out.push_str("\nouter loop\n");
        for &corner in t {
            out.push_str("vertex");
            push_numbers(&mut out, m.points()[corner as usize]);
            out.push('\n');
        }
        out.push_str("endloop\nendfacet\n");
    }
    out.push_str("endsolid ");
    out.push_str(&name.to_string());
    out.push('\n');
    Ok(out)
}

/// The numbers of a direction as a file holds them
pub(crate) fn in_file(v: V3) -> [f32; 3] {
    let p = point_in_file(v);
    [p.x as f32, p.y as f32, p.z as f32]
}

/// The shortest digits that read back as the same 32-bit numbers
pub(crate) fn push_numbers(out: &mut String, numbers: [f32; 3]) {
    for x in numbers {
        write!(out, " {x:?}").expect("a string takes everything");
    }
}

#[cfg(kani)]
mod proofs;
