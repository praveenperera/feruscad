// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to connect streamed FreeCAD joint properties to checked document objects.
// Upstream codec: cadmpeg-codec-freecad by the cadmpeg contributors.

//! Static geometry in a FreeCAD archive

mod geometry;
mod topology;

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::time::Duration;

use feruscad_kernel::{Affine, Budget, Placement, Solid, check_budget, v3};
use thiserror::Error;
use zip::ZipArchive;

use super::document::Names;
use super::joint::{StoredJoint, is_near};
use super::object::{Id, Kind, Objects};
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
    /// Indices of all organizational groups, independent of the placement chain
    pub groups: Vec<usize>,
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
        Self::open_within(data, BYTES)
    }

    fn open_within(data: &'a [u8], max_expanded: usize) -> Result<Self> {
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
            remaining: max_expanded.min(BYTES),
        })
    }

    fn cache(
        &mut self,
        file: &str,
        place: &mut Placement,
        group: Placement,
        room: &mut topology::Room,
    ) -> Result<FcstdCache> {
        let Some(data) = self.entry(file, BYTES)? else {
            return Ok(FcstdCache::Missing(file.to_owned()));
        };
        if data.is_empty() {
            return Ok(FcstdCache::Unrecomputed);
        }
        if file.to_ascii_lowercase().ends_with(".bin") {
            return Ok(FcstdCache::Fault(FcstdShapeError::Unsupported));
        }
        Ok(match topology::read(&data, *place, group, room) {
            Ok((local, solids)) => {
                *place = local;
                if solids.is_empty() {
                    FcstdCache::NotSolid
                } else {
                    FcstdCache::Solids(solids)
                }
            }
            Err(error) => FcstdCache::Fault(error),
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
    frame: bool,
}

fn required(e: &Element<'_>, key: &str) -> Result<String> {
    e.text(key)?
        .filter(|s| !s.is_empty())
        .map(|s| s.into_owned())
        .ok_or(Document)
}

fn records(
    text: &str,
    mut inspect: impl FnMut(usize, Option<&str>, &Element) -> Result<()>,
) -> Result<Vec<Record>> {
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
            // built-in containers also appear in older documents without Extensions
            let frame = matches!(
                kind.as_str(),
                "App::Part"
                    | "PartDesign::Body"
                    | "Assembly::AssemblyObject"
                    | "Assembly::Assembly"
            );
            objects.push(Record {
                frame,
                object: FcstdObject {
                    label: name.clone(),
                    name,
                    kind,
                    parent: None,
                    groups: Vec::new(),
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
        inspect(id, property.as_deref(), &e)?;
        let record = &mut objects[id];
        if depth == 5 && xml.is_inside(&["Extensions", "Extension"]) {
            record.frame |= matches!(
                e.text("type")?.as_deref(),
                Some(
                    "App::GeoFeatureGroupExtension"
                        | "App::OriginGroupExtension"
                        | "App::GeoFeatureGroupExtensionPython"
                        | "App::OriginGroupExtensionPython"
                )
            );
        }
        match (property.as_deref(), depth, e.name()) {
            (Some("Label"), 6, "String") => {
                if let Some(label) = e.text("value")? {
                    record.object.label = label.into_owned();
                }
            }
            (Some("Placement"), 6, "PropertyPlacement") => {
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
    // extensions and members can appear in either order
    for (id, child) in members {
        let frame = objects[id].frame;
        let member = &mut objects[child].object;
        if frame {
            if member.parent.replace(id).is_some_and(|other| other != id) {
                return Err(Document);
            }
        } else {
            member.groups.push(id);
        }
    }
    let mut heights = vec![0; objects.len()];
    for id in 0..objects.len() {
        height(&objects, &mut heights, id, 0)?;
    }
    Ok(objects)
}

// only a coordinate frame carries placement through the containment graph
fn height(records: &[Record], heights: &mut [usize], id: usize, depth: usize) -> Result<usize> {
    if depth > DEPTH {
        return Err(Document);
    }
    if heights[id] == 0 {
        let object = &records[id].object;
        let mut h = 1;
        for owner in object
            .parent
            .into_iter()
            .chain(object.groups.iter().copied())
        {
            h = h.max(1 + height(records, heights, owner, depth + 1)?);
        }
        heights[id] = h;
    }
    if heights[id] > DEPTH + 1 {
        return Err(Document);
    }
    Ok(heights[id])
}

// Check authored properties independently of any cached solid.
pub(super) fn check_authored(bytes: &[u8], expected: &Objects) -> Result<()> {
    let mut zip = Package::open(bytes)?;
    let xml = zip.entry("Document.xml", XML)?.ok_or(Document)?;
    let text = std::str::from_utf8(&xml).map_err(|_| Document)?;
    let mut expressions = expected.all().flat_map(|(id, object)| {
        object
            .expressions
            .iter()
            .map(move |(path, formula)| (id.row(), path, formula))
    });
    let mut cells = expected
        .all()
        .find_map(|(_, object)| match &object.kind {
            Kind::Sheet(cells) => Some(cells.iter().enumerate()),
            _ => None,
        })
        .into_iter()
        .flatten();
    let mut variables = expected
        .all()
        .find_map(|(_, object)| match &object.kind {
            Kind::Variables(values) => Some(values.iter()),
            _ => None,
        })
        .into_iter()
        .flatten();
    let mut constraints = expected
        .all()
        .filter_map(|(id, object)| match &object.kind {
            Kind::Sketch { drawn, ellipse, .. } => Some((
                id.row(),
                drawn.rules.len() + if ellipse.is_some() { 2 } else { 0 },
            )),
            _ => None,
        });
    let mut ellipses = expected.all().filter_map(|(id, o)| match &o.kind {
        Kind::Sketch {
            ellipse: Some(e), ..
        } => Some((id.row(), e)),
        _ => None,
    });
    let names = Names::of(expected);
    let mut joints: HashMap<usize, StoredJoint> = HashMap::new();
    let actual = records(text, |row, property, element| {
        let scripted = expected.at(row).map(|own| &own.kind);
        if let (Some(property), Some(Kind::Joint(_) | Kind::Ground(_))) = (property, scripted) {
            let stored = joints.entry(row).or_default();
            stored
                .take(property, element, |own| placement(own).ok())
                .map_err(|_| Document)?;
        }
        match (property, element.name()) {
            (Some("Geometry"), "Ellipse") => {
                let (owner, e) = ellipses.next().ok_or(Document)?;
                if row != owner
                    || element.number("CenterX")? != e.center.x
                    || element.number("CenterY")? != e.center.y
                    || element.number("MajorRadius")? != e.major
                    || element.number("MinorRadius")? != e.minor
                    || element.number("AngleXU")? != e.angle()
                {
                    return Err(Document);
                }
            }
            (Some("cells"), "Cell") => {
                let (index, (alias, content)) = cells.next().ok_or(Document)?;
                if row != 0
                    || required(element, "alias")? != *alias
                    || required(element, "content")? != *content
                    || required(element, "address")? != format!("A{}", index + 1)
                {
                    return Err(Document);
                }
            }
            (Some("ExpressionEngine"), "Expression") => {
                let (owner, path, formula) = expressions.next().ok_or(Document)?;
                if row != owner
                    || required(element, "path")?.strip_prefix('.') != Some(path.as_str())
                    || required(element, "expression")? != *formula
                {
                    return Err(Document);
                }
            }
            (Some(name), "Float") if name.starts_with("p_") => {
                let (key, value) = variables.next().ok_or(Document)?;
                if row != 0 || name != key || element.number("value")? != *value {
                    return Err(Document);
                }
            }
            (Some("Constraints"), "ConstraintList") => {
                let (owner, count) = constraints.next().ok_or(Document)?;
                if row != owner || element.index("count")? != count {
                    return Err(Document);
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    if ellipses.next().is_some()
        || expressions.next().is_some()
        || cells.next().is_some()
        || variables.next().is_some()
        || constraints.next().is_some()
        || actual.len() != expected.len()
    {
        return Err(Document);
    }
    for (record, (id, object)) in actual.iter().zip(expected.all()) {
        let is_in = |all: &[Id]| {
            all.iter().all(|child| {
                actual[child.row()].object.parent == Some(id.row())
                    || actual[child.row()].object.groups.contains(&id.row())
            })
        };
        let joint = || joints.get(&id.row())?.record().ok();
        let name_of = |id| names.get(id).to_owned();
        let is_kept = match &object.kind {
            Kind::Joint(own) => joint().is_some_and(|read| read.is(own, name_of)),
            Kind::Ground(part) => {
                joint().is_some_and(|read| read.grounds(names.get(*part), object.place))
            }
            Kind::Group { children, .. } | Kind::Assembly { children, .. } => {
                is_near(record.object.place, object.place) && is_in(children)
            }
            Kind::JointGroup(children) => is_in(children),
            _ => true,
        };
        if !is_kept {
            return Err(Document);
        }
        if let Some(surface) = &object.cache {
            let file = record.file.as_deref().ok_or(Document)?;
            if zip.entry(file, BYTES)?.as_deref() != Some(surface.text.as_bytes()) {
                return Err(Document);
            }
        }
        if !record.loaded
            || record.object.kind != object.kind.names().0
            || object
                .label
                .as_ref()
                .is_some_and(|label| *label != record.object.label)
        {
            return Err(Document);
        }
    }
    Ok(())
}

/// Reads only cached ASCII Open CASCADE solids from a FreeCAD ZIP file
///
/// No object code, expression, link to another file or macro runs. Each cache stands on
/// its own, including intermediate features. A body and its tip may describe the same
/// material. No editable steps, materials or verification results transfer
pub fn read_fcstd(bytes: &[u8]) -> Result<FcstdRead> {
    read_fcstd_within(bytes, BYTES)
}

/// Reads cached ASCII Open CASCADE solids while capping unpacked archive bytes to
/// `max_expanded` (clamped to the built-in 64 MiB ceiling)
pub fn read_fcstd_within(bytes: &[u8], max_expanded: usize) -> Result<FcstdRead> {
    let budget = Budget {
        time: Some(Duration::from_secs(30)),
        ..Budget::default()
    };
    read_fcstd_budgeted(bytes, max_expanded, budget)
}

pub(super) fn read_fcstd_budgeted(
    bytes: &[u8],
    max_expanded: usize,
    budget: Budget,
) -> Result<FcstdRead> {
    let mut zip = Package::open_within(bytes, max_expanded)?;
    let xml = zip.entry("Document.xml", XML)?.ok_or(Document)?;
    let mut records = records(
        std::str::from_utf8(&xml).map_err(|_| Document)?,
        |_, _, _| Ok(()),
    )?;
    let mut parents = Vec::with_capacity(records.len());
    for record in &records {
        let mut parent = record.object.parent;
        let mut group = Placement::STILL;
        while let Some(i) = parent {
            group = group.then(records[i].object.place);
            parent = records[i].object.parent;
        }
        parents.push(group);
    }
    let mut room = topology::Room::new();
    // keep the snapshot and archive errors outside the timed run so an expired budget
    // cancels further conversions without masking a corrupt archive or completed objects
    let mut fault = None;
    let _ = budget.run(|| {
        for (record, &group) in records.iter_mut().zip(&parents) {
            if check_budget().is_err() || room.exhausted() {
                break;
            }
            if let Some(file) = record.file.as_deref() {
                match zip.cache(file, &mut record.object.place, group, &mut room) {
                    Ok(cache) => {
                        record.object.cache = cache;
                        record.file = None;
                    }
                    Err(error) => {
                        fault = Some(error);
                        break;
                    }
                }
            }
        }
    });
    if let Some(error) = fault {
        return Err(error);
    }
    let mut objects = Vec::with_capacity(records.len());
    for (record, group) in records.into_iter().zip(parents) {
        let mut object = record.object;
        // unconsumed references never finished decoding
        if record.file.is_some() {
            object.cache = FcstdCache::Fault(FcstdShapeError::Limit);
        }
        object.place = Placement::new(object.place.then(group).map()).map_err(|_| Document)?;
        objects.push(object);
    }
    Ok(FcstdRead { objects })
}

/// Read the actual boundary representation before relying on a fixed feature
pub(super) fn matches_solid(bytes: &[u8], solid: &Solid) -> bool {
    let Ok((_, read)) = topology::read(
        bytes,
        Placement::STILL,
        Placement::STILL,
        &mut topology::Room::new(),
    ) else {
        return false;
    };
    let Ok(expected) = solid.bodies() else {
        return false;
    };
    if expected.len() != read.len() || read.is_empty() {
        return false;
    }
    let mut left = read;
    for body in expected {
        let size = body.bounds().size().len().max(1.);
        let Some(i) = left.iter().position(|got| {
            (got.volume() - body.volume()).abs() <= body.volume() * 1e-7
                && (got.bounds().low - body.bounds().low).len() <= size * 1e-7
                && (got.bounds().high - body.bounds().high).len() <= size * 1e-7
                && got.topology().is_ok()
        }) else {
            return false;
        };
        left.swap_remove(i);
    }
    true
}
