//! Static geometry in a FreeCAD archive

mod geometry;
mod topology;

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::time::Duration;

use feruscad_kernel::{Affine, Budget, Placement, Solid, v3};
use thiserror::Error;
use zip::ZipArchive;

use crate::ImportError;
use crate::history::{Origin, Outcome};
use crate::xml::{Element, Step, Walk};
use FcstdReadError::{Archive, Document, Limit};
pub use topology::Fault as FcstdShapeError;

const FILES: usize = 4096;
const BYTES: usize = 64 << 20;
const XML: usize = 8 << 20;
const OBJECTS: usize = 8192;
const DEPTH: usize = 64;

/// A snapshot of cached object shapes, without history, scripts or check results
#[derive(Debug)]
pub struct FcstdRead {
    /// Objects in declaration order, including intermediate features
    pub objects: Vec<FcstdObject>,
}

/// One named object in the document tree
#[derive(Debug)]
pub struct FcstdObject {
    /// Stable link target within this file
    pub name: String,
    /// Display text or the internal name when absent
    pub label: String,
    /// FreeCAD type as declared in the document
    pub kind: String,
    /// Index of the enclosing placed container or body in the same list
    pub parent: Option<usize>,
    /// Index of the plain document group, independent of the placement chain
    pub group: Option<usize>,
    /// Document placement including enclosing parts and bodies
    pub place: Placement,
    /// Cached geometry of this object alone
    pub cache: FcstdCache,
}

/// Whether the object supplies a usable solid
#[derive(Debug)]
pub enum FcstdCache {
    /// A container, sketch, datum or other object without a solid
    NotSolid,
    /// No saved result, for example before recomputation
    Unrecomputed,
    /// The named archive entry is absent
    Missing(String),
    /// The cache could not be decoded or converted to a closed solid
    Fault(FcstdShapeError),
    /// One or more imported solids in document coordinates
    Solids(Vec<Solid>),
}

impl FcstdCache {
    /// Provenance and result for objects that should supply geometry
    pub fn transfer(&self) -> Option<(Origin, Outcome)> {
        let outcome = match self {
            Self::NotSolid => return None,
            Self::Missing(_) | Self::Unrecomputed => Outcome::Missing,
            Self::Fault(_) => Outcome::Unsupported,
            Self::Solids(_) => Outcome::Fixed,
        };
        Some((Origin::Imported, outcome))
    }
}

/// Why a FreeCAD snapshot could not be read
#[derive(Debug, Error)]
pub enum FcstdReadError {
    /// Invalid archive, duplicate name or unsafe path
    #[error("invalid FreeCAD archive")]
    Archive,
    /// Invalid XML
    #[error("Document.xml: {0}")]
    Xml(#[from] ImportError),
    /// Missing document or invalid object graph
    #[error("invalid FreeCAD document or placement")]
    Document,
    /// A size or complexity limit was exceeded
    #[error("FreeCAD document exceeds the import limits")]
    Limit,
}

type Result<T> = std::result::Result<T, FcstdReadError>;

struct Package<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
}

impl<'a> Package<'a> {
    fn open(data: &'a [u8]) -> Result<Self> {
        // bound the central directory before the ZIP reader allocates its index
        if data.len() > BYTES
            || data
                .windows(4)
                .filter(|w| w == b"PK\x01\x02")
                .nth(FILES)
                .is_some()
        {
            return Err(Limit);
        }
        let zip = ZipArchive::new(Cursor::new(data)).map_err(|_| Archive)?;
        if zip.has_duplicate_names() {
            return Err(Archive);
        }
        for name in zip.file_names() {
            safe(&name.map_err(|_| Archive)?)?;
        }
        Ok(Self {
            zip,
            remaining: BYTES,
        })
    }

    fn entry(&mut self, name: &str, max: usize) -> Result<Option<Vec<u8>>> {
        safe(name)?;
        let file = match self.zip.by_name(name) {
            Ok(f) => f,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(_) => return Err(Archive),
        };
        let limit = max.min(self.remaining);
        if file.size() > limit as u64 {
            return Err(Limit);
        }
        let mut bytes = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Archive)?;
        if bytes.len() > limit {
            return Err(Limit);
        }
        self.remaining -= bytes.len();
        Ok(Some(bytes))
    }
}

fn safe(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 1024
        || name.starts_with('/')
        || name.contains(['\\', ':', '\0'])
        || name.split('/').any(|p| matches!(p, "." | ".."))
    {
        return Err(Archive);
    }
    Ok(())
}

fn placement(e: &Element<'_>) -> Result<Placement> {
    let origin = v3(e.number("Px")?, e.number("Py")?, e.number("Pz")?);
    let a = v3(e.number("Q0")?, e.number("Q1")?, e.number("Q2")?);
    let w = e.number("Q3")?;
    let norm = a.dot(a) + w * w;
    if (norm - 1.).abs() > 1e-5 {
        return Err(Document);
    }
    let rotate = |p| p + a.cross(a.cross(p) + p * w) * (2. / norm);
    let map = Affine {
        x: rotate(v3(1., 0., 0.)),
        y: rotate(v3(0., 1., 0.)),
        z: rotate(v3(0., 0., 1.)),
        origin,
    };
    Placement::new(map).map_err(|_| Document)
}

struct Record {
    object: FcstdObject,
    file: Option<String>,
    loaded: bool,
    placed: bool,
}

fn required(e: &Element<'_>, key: &str) -> Result<String> {
    e.text(key)?
        .filter(|s| !s.is_empty())
        .map(|s| s.into_owned())
        .ok_or(Document)
}

fn records(text: &str) -> Result<Vec<Record>> {
    let mut xml = Walk::new(text);
    let mut objects: Vec<Record> = Vec::new();
    let mut ids = HashMap::new();
    let mut members = Vec::new();
    let mut current = None;
    let mut property = None;
    loop {
        let e = match xml.next()? {
            Step::Open(e) => e,
            Step::Close { .. } => {
                if xml.depth() < 3 {
                    current = None;
                }
                if xml.depth() < 5 {
                    property = None;
                }
                continue;
            }
            Step::End => break,
        };
        let depth = xml.depth();
        if depth == 1 && e.name() != "Document" {
            return Err(Document);
        }
        if depth == 3 && xml.is_inside(&["Objects", "Object"]) {
            if objects.len() >= OBJECTS {
                return Err(Limit);
            }
            let name = required(&e, "name")?;
            if ids.insert(name.clone(), objects.len()).is_some() {
                return Err(Document);
            }
            let kind = required(&e, "type")?;
            let cache = if kind.starts_with("Part::") || kind.starts_with("PartDesign::") {
                FcstdCache::Unrecomputed
            } else {
                FcstdCache::NotSolid
            };
            let placed = matches!(
                kind.as_str(),
                "App::Part"
                    | "PartDesign::Body"
                    | "Assembly::AssemblyObject"
                    | "Assembly::Assembly"
            );
            objects.push(Record {
                placed,
                object: FcstdObject {
                    label: name.clone(),
                    name,
                    kind,
                    parent: None,
                    group: None,
                    place: Placement::STILL,
                    cache,
                },
                file: None,
                loaded: false,
            });
        }
        if depth == 3 && xml.is_inside(&["ObjectData", "Object"]) {
            let id = *ids.get(&required(&e, "name")?).ok_or(Document)?;
            if objects[id].loaded {
                return Err(Document);
            }
            objects[id].loaded = true;
            current = Some(id);
        }
        let Some(id) = current else { continue };
        if depth == 5 && xml.is_inside(&["Properties", "Property"]) {
            property = Some(required(&e, "name")?);
        }
        let record = &mut objects[id];
        match (property.as_deref(), depth, e.name()) {
            (Some("Label"), 6, "String") => {
                if let Some(label) = e.text("value")? {
                    record.object.label = label.into_owned();
                }
            }
            (Some("Placement"), 6, "PropertyPlacement") => {
                record.placed = true;
                record.object.place = placement(&e)?;
            }
            (Some("Shape"), 6, "Part") if !record.object.kind.starts_with("Sketcher::") => {
                record.object.cache = FcstdCache::Unrecomputed;
                if let Some(file) = e.text("file")?.filter(|s| !s.is_empty())
                    && record.file.replace(file.into_owned()).is_some()
                {
                    return Err(Document);
                }
            }
            (Some("Group"), 7, "Link") if xml.is_inside(&["LinkList", "Link"]) => {
                let child = *ids.get(&required(&e, "value")?).ok_or(Document)?;
                members.push((id, child));
            }
            _ => {}
        }
    }
    if objects.is_empty() {
        return Err(Document);
    }
    // Placement can follow Group in the property list
    for (id, child) in members {
        let placed = objects[id].placed;
        let member = &mut objects[child].object;
        let owner = if placed {
            &mut member.parent
        } else {
            &mut member.group
        };
        if owner.replace(id).is_some() {
            return Err(Document);
        }
    }
    let mut heights = vec![0; objects.len()];
    for id in 0..objects.len() {
        height(&objects, &mut heights, id, 0)?;
    }
    Ok(objects)
}

// both links belong to the containment graph, but only one carries placement
fn height(records: &[Record], heights: &mut [usize], id: usize, depth: usize) -> Result<usize> {
    if depth > DEPTH {
        return Err(Document);
    }
    if heights[id] == 0 {
        let object = &records[id].object;
        let mut h = 1;
        for owner in [object.parent, object.group].into_iter().flatten() {
            h = h.max(1 + height(records, heights, owner, depth + 1)?);
        }
        heights[id] = h;
    }
    if heights[id] > DEPTH + 1 {
        return Err(Document);
    }
    Ok(heights[id])
}

/// Reads only cached ASCII Open CASCADE solids from a FreeCAD ZIP file
///
/// No object code, expression, link to another file or macro runs. Each cache stands on
/// its own, including intermediate features. A body and its tip may describe the same
/// material. No editable steps, materials or verification results transfer
pub fn read_fcstd(bytes: &[u8]) -> Result<FcstdRead> {
    Budget {
        time: Some(Duration::from_secs(30)),
        ..Budget::default()
    }
    .run(|| snapshot(bytes))
    .map_err(|_| Limit)?
}

fn snapshot(bytes: &[u8]) -> Result<FcstdRead> {
    let mut zip = Package::open(bytes)?;
    let xml = zip.entry("Document.xml", XML)?.ok_or(Document)?;
    let records = records(std::str::from_utf8(&xml).map_err(|_| Document)?)?;
    let mut objects = Vec::with_capacity(records.len());
    let mut total = topology::Room::default();
    for record in &records {
        let mut parent = record.object.parent;
        let mut group = Placement::STILL;
        while let Some(i) = parent {
            group = group.then(records[i].object.place);
            parent = records[i].object.parent;
        }
        objects.push(group);
    }
    let objects = records
        .into_iter()
        .zip(objects)
        .map(|(record, group)| {
            let mut object = record.object;
            if let Some(file) = record.file {
                object.cache = match zip.entry(&file, BYTES)? {
                    None => FcstdCache::Missing(file),
                    Some(data) if data.is_empty() => FcstdCache::Unrecomputed,
                    Some(_) if file.to_ascii_lowercase().ends_with(".bin") => {
                        FcstdCache::Fault(FcstdShapeError::Unsupported)
                    }
                    Some(data) => {
                        let mut room = topology::Room::default();
                        let result = topology::read(&data, object.place, group, &mut room);
                        total.include(room)?;
                        match result {
                            Ok((place, solids)) => {
                                object.place = place;
                                if solids.is_empty() {
                                    FcstdCache::NotSolid
                                } else {
                                    FcstdCache::Solids(solids)
                                }
                            }
                            Err(error) => FcstdCache::Fault(error),
                        }
                    }
                };
            }
            object.place = Placement::new(object.place.then(group).map()).map_err(|_| Document)?;
            Ok(object)
        })
        .collect::<Result<_>>()?;
    Ok(FcstdRead { objects })
}
