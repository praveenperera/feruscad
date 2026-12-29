//! Scenes in GLB files, the binary form of glTF

mod chunks;
mod json;
mod normals;
mod rows;
mod scene;
mod write;

use std::collections::{HashMap, hash_map::Entry};

use feruscad_kernel::{Affine, Bounds, Color, ORIGIN, ShapeErrorKind::OutOfReach, V3, v3};

use crate::colored::{ColoredMesh, ColoredTriangles};
use crate::error::{FilePlace, GlbList, ImportError, ImportErrorKind};
use crate::mesh::MOST_TRIANGLES;
use crate::text::check_length;
use crate::unit::{FileUnit, check_place};
use crate::{MeshAppearance, MeshAxes, MeshInstance};

use scene::{Form, Group, Mesh, Scene, Way};

pub use write::{GlbFile, GlbWriteError, write_glb};

/// Most groups of triangles over all placed meshes
const MOST_GROUPS: usize = 100_000;

/// What the scene of a GLB file places
#[derive(Clone, Debug, PartialEq)]
pub struct Glb {
    /// Every placed mesh, in the order of the scene
    pub parts: Vec<GlbPart>,
    /// Placed meshes that are hidden, that are only points or lines, or whose triangles cover
    /// nothing
    pub skipped: usize,
}

/// One placed mesh of a GLB file, in millimeters and with z up
#[derive(Clone, Debug, PartialEq)]
pub struct GlbPart {
    /// The name of its place in the scene, or else of the mesh, or empty
    pub name: String,
    /// The color of the largest area that has a plain one
    ///
    /// Pictures and colors of single corners are not read, so what they paint has no color here
    pub color: Option<Color>,
    /// Its triangles
    pub mesh: ColoredMesh,
}

/// Reads the scene of a GLB file, the binary form of glTF: triangles, places, names and plain
/// colors
///
/// The result has z up and is in millimeters. GLB files are in meters by definition, so
/// [`FileUnit::Meter`] is the unit unless an app wrote other lengths. Each place in the scene that
/// has a mesh gives a part. Fails with `Compressed` when the file has the triangles only packed,
/// and with `Posed` when a skeleton shapes them
pub fn read_glb(data: &[u8], unit: FileUnit) -> Result<Glb, ImportError> {
    let (parts, skipped) = decode(data, unit, |visit, room| {
        let Some((triangles, color)) = visit.place_mesh(visit.at, room)? else {
            return Ok(None);
        };
        Ok(Some(GlbPart {
            name: visit.name.into(),
            mesh: triangles.finish()?,
            color,
        }))
    })?;
    Ok(Glb { parts, skipped })
}

/// Reads shared local meshes and their world transforms in CAD axes, plus the skipped mesh count
pub fn read_glb_instances(data: &[u8]) -> Result<(Vec<MeshInstance>, usize), ImportError> {
    let mut definitions = HashMap::new();
    decode(data, FileUnit::Meter, |visit, room| {
        let at = visit.at;
        let meter = FileUnit::Meter.millimeters();
        let local = visit.definition(&mut definitions, room, |room| {
            // some exporters store millimeters under a 0.001 root scale. Fold the
            // common reduction into the mesh once, without folding rotation rounding
            const UNIT_BAND: f64 = 2e-6;
            let max = at.x.len().max(at.y.len()).max(at.z.len());
            let scale = match visit.uniform_scale {
                Some(u) if u < 1. - UNIT_BAND && (max / (meter * u) - 1.).abs() <= UNIT_BAND => {
                    meter * u
                }
                _ if max < meter * (1. - UNIT_BAND) => max,
                _ => meter,
            };
            let map = cad_axes(scale);
            check_place(map)?;
            let Some((triangles, _)) = visit.place_mesh(map, room)? else {
                return Ok(None);
            };
            let (mesh, basis) = triangles.finish_local()?;
            let mut appearance = MeshAppearance::default();
            for group in &visit.mesh.groups {
                appearance.non_plain |= group.appearance.non_plain;
                appearance.transparent |= group.appearance.transparent;
                appearance.named_material |= group.appearance.named_material;
            }
            Ok(Some(Local {
                basis,
                scale,
                mesh,
                appearance,
            }))
        })?;
        let Some(local_mesh) = &local.value else {
            return Ok(None);
        };
        let inverse = 1.0 / local_mesh.scale;
        let place = local_mesh.basis.then(Affine {
            x: at.x * inverse,
            y: at.z * -inverse,
            z: at.y * inverse,
            origin: at.origin,
        });
        let mesh = local_mesh.mesh.mesh();
        if mesh.points().iter().any(|&p| !place.point(p).is_in_reach()) {
            return Err(ImportErrorKind::Shape(OutOfReach.into()).into());
        }
        let folded_unit = local_mesh.scale / meter;
        let scale_folded = visit
            .uniform_scale
            .is_some_and(|u| (u - folded_unit).abs() <= folded_unit * 1e-12);
        let axes = if visit.axes == MeshAxes::Scaled && visit.has_matrix && scale_folded {
            MeshAxes::Matrix
        } else {
            visit.axes
        };
        Ok(Some(MeshInstance {
            definition: visit.index,
            name: visit.name.into(),
            mesh: local_mesh.mesh.clone(),
            appearance: local_mesh.appearance,
            place,
            axes,
            collapsed: local.triangles - mesh.triangles().len(),
        }))
    })
}

struct Local {
    basis: Affine,
    scale: f64,
    mesh: ColoredMesh,
    appearance: MeshAppearance,
}

/// Measurements of one visible GLB mesh after applying its full node transform
#[derive(Debug, PartialEq)]
pub struct GlbPlacement {
    /// Node label, or the mesh label when the node has none
    pub name: String,
    /// Triangles with three distinct corners in world space
    pub triangles: usize,
    /// Bounds of their corners in millimeters
    pub bounds: Bounds,
}

/// Checks the scene as in [`read_glb`] and returns placed measurements and the skipped count
///
/// Streams each placement directly from the binary buffer without retaining triangle arrays,
/// applying the same quotas, transforms, reach checks, coincident-corner skips and cover checks
pub fn read_glb_placements(
    data: &[u8],
    unit: FileUnit,
) -> Result<(Vec<GlbPlacement>, usize), ImportError> {
    decode(data, unit, |visit, room| {
        let mut triangles = 0;
        let mut bounds = Bounds::NONE;
        let mut covers = false;
        for group in &visit.mesh.groups {
            visit.read_group(group, room, |facet| {
                let [a, b, c] = transformed(facet, visit.at)?;
                if a == b || b == c || c == a {
                    return Ok(());
                }
                triangles += 1;
                covers |= triangle_cover([a, b, c]).1;
                for p in [a, b, c] {
                    bounds = bounds.join(Bounds { low: p, high: p });
                }
                Ok(())
            })?;
        }
        Ok(covers.then(|| GlbPlacement {
            name: visit.name.into(),
            triangles,
            bounds,
        }))
    })
}

struct Definition<T> {
    value: T,
    triangles: usize,
}

struct Visit<'a> {
    axes: MeshAxes,
    has_matrix: bool,
    uniform_scale: Option<f64>,
    body: &'a [u8],
    scene: &'a Scene,
    mesh: &'a Mesh,
    index: usize,
    name: &'a str,
    at: Affine,
}

impl Visit<'_> {
    fn definition<'a, T>(
        &self,
        cache: &'a mut HashMap<usize, Definition<T>>,
        room: &mut Room,
        read: impl FnOnce(&mut Room) -> Result<T, ImportError>,
    ) -> Result<&'a Definition<T>, ImportError> {
        match cache.entry(self.index) {
            Entry::Vacant(entry) => {
                let before = room.triangles;
                let value = read(room)?;
                Ok(entry.insert(Definition {
                    value,
                    triangles: before - room.triangles,
                }))
            }
            Entry::Occupied(entry) => {
                let known = entry.into_mut();
                // quotas include every instance, even if all its triangles collapsed
                room.take(self.mesh.groups.len(), known.triangles)?;
                Ok(known)
            }
        }
    }
}

fn decode<T>(
    data: &[u8],
    unit: FileUnit,
    mut part: impl FnMut(Visit<'_>, &mut Room) -> Result<Option<T>, ImportError>,
) -> Result<(Vec<T>, usize), ImportError> {
    check_length(data)?;
    let file = chunks::split(data)?;
    let scene = scene::read(&file)?;
    let mut parts = Vec::new();
    let mut skipped = 0;
    let mut room = Room {
        groups: MOST_GROUPS,
        triangles: MOST_TRIANGLES,
    };
    let mut waiting = Waiting::new(scene.nodes.len());
    waiting.add(
        &scene.roots,
        from_file(unit),
        MeshAxes::Rigid,
        false,
        Some(1.0),
        false,
    )?;
    while let Some(next) = waiting.places.pop() {
        let node = &scene.nodes[next.node];
        let at = node.place.then(next.around);
        // a hidden node hides all that it holds
        let is_hidden = next.is_hidden || node.is_hidden;
        let has_matrix = next.has_matrix || node.axes == MeshAxes::Matrix;
        let uniform_scale = next
            .uniform_scale
            .zip(node.uniform_scale)
            .map(|(a, b)| a * b)
            .filter(|s| s.is_finite() && *s > 0.0);
        let axes = match (next.axes, node.axes) {
            (MeshAxes::Scaled, _) | (_, MeshAxes::Scaled) => MeshAxes::Scaled,
            (MeshAxes::Matrix, _) | (_, MeshAxes::Matrix) => MeshAxes::Matrix,
            _ => MeshAxes::Rigid,
        };
        waiting.add(
            &node.children,
            at,
            axes,
            has_matrix,
            uniform_scale,
            is_hidden,
        )?;
        let Some(definition) = node.mesh else {
            continue;
        };
        let mesh = &scene.meshes[definition];
        if is_hidden {
            skipped += 1;
            continue;
        }
        let place = FilePlace::Entry(GlbList::Node, next.node);
        match node.form {
            Form::AsStored => {}
            Form::Posed => return Err(ImportErrorKind::Posed.at(place)),
            Form::Repeated => return Err(ImportErrorKind::Unsupported.at(place)),
        }
        // apps hide nodes by scaling them to nothing
        if [at.x, at.y, at.z].iter().all(|v| v.len() == 0.0) {
            skipped += 1;
            continue;
        }
        check_place(at).map_err(|e| e.at(place))?;
        let name = if node.name.is_empty() {
            &mesh.name
        } else {
            &node.name
        };
        let visit = Visit {
            axes,
            has_matrix,
            uniform_scale,
            body: file.body,
            scene: &scene,
            mesh,
            index: definition,
            name,
            at,
        };
        match part(visit, &mut room).map_err(|e| ImportError {
            place: e.place.or(Some(place)),
            ..e
        })? {
            Some(placed) => parts.push(placed),
            None => skipped += 1,
        }
    }
    if parts.is_empty() {
        return Err(ImportErrorKind::Empty.into());
    }
    Ok((parts, skipped))
}

/// From y up in the file to z up in millimeters
fn from_file(unit: FileUnit) -> Affine {
    cad_axes(unit.millimeters())
}

fn cad_axes(k: f64) -> Affine {
    Affine {
        x: v3(k, 0.0, 0.0),
        y: v3(0.0, 0.0, k),
        z: v3(0.0, -k, 0.0),
        origin: ORIGIN,
    }
}

/// A node that still has to be placed, and what the ones around it say
struct Next {
    axes: MeshAxes,
    has_matrix: bool,
    uniform_scale: Option<f64>,
    node: usize,
    around: Affine,
    is_hidden: bool,
}

/// The nodes that still have to be placed, the next one last
struct Waiting {
    places: Vec<Next>,
    seen: Vec<bool>,
}

impl Waiting {
    fn new(nodes: usize) -> Self {
        Self {
            places: Vec::new(),
            seen: vec![false; nodes],
        }
    }

    /// Puts nodes on the pile so that the first one comes off first
    fn add(
        &mut self,
        nodes: &[usize],
        around: Affine,
        axes: MeshAxes,
        has_matrix: bool,
        uniform_scale: Option<f64>,
        is_hidden: bool,
    ) -> Result<(), ImportError> {
        for &node in nodes.iter().rev() {
            // no node stands in two others, which also rules out one that contains itself
            if std::mem::replace(&mut self.seen[node], true) {
                return Err(ImportErrorKind::BadEntry.at(FilePlace::Entry(GlbList::Node, node)));
            }
            self.places.push(Next {
                axes,
                has_matrix,
                uniform_scale,
                node,
                around,
                is_hidden,
            });
        }
        Ok(())
    }
}

/// How much more may be placed
struct Room {
    groups: usize,
    triangles: usize,
}

impl Room {
    fn take(&mut self, groups: usize, triangles: usize) -> Result<(), ImportError> {
        let too_many = |most| ImportErrorKind::TooMany { most };
        let groups = self.groups.checked_sub(groups);
        self.groups = groups.ok_or(too_many(MOST_GROUPS))?;
        let left = self.triangles.checked_sub(triangles);
        self.triangles = left.ok_or(too_many(MOST_TRIANGLES))?;
        Ok(())
    }
}

impl Visit<'_> {
    /// The triangles of a mesh at a place with the color of the largest area, or nothing when they
    /// cover nothing
    fn place_mesh(
        &self,
        at: Affine,
        room: &mut Room,
    ) -> Result<Option<(ColoredTriangles, Option<Color>)>, ImportError> {
        let mesh = self.mesh;
        let mut triangles = ColoredTriangles::default();
        let mut areas: HashMap<Color, f64> = HashMap::new();
        let mut covers = false;
        for group in &mesh.groups {
            let mut area = 0.0;
            let mirrored = at.mirrors();
            self.read_group(group, room, |corners| {
                let world = transformed(corners, self.at)?;
                let [a, b, c] = if at == self.at {
                    world
                } else {
                    corners.map(|p| at.point(p))
                };
                let turned = if mirrored { [a, c, b] } else { [a, b, c] };
                if triangles.push(turned, group.color) {
                    let (twice, wide) = triangle_cover([a, b, c]);
                    covers |= wide;
                    area += twice;
                }
                Ok(())
            })?;
            if let Some(c) = group.color {
                *areas.entry(c).or_default() += area;
            }
        }
        if !covers {
            return Ok(None);
        }
        // in the order of the file, so that equal areas give the first
        let (mut color, mut most) = (None, 0.0);
        for c in mesh.groups.iter().filter_map(|g| g.color) {
            if areas[&c] > most {
                (color, most) = (Some(c), areas[&c]);
            }
        }
        Ok(Some((triangles, color)))
    }

    fn read_group(
        &self,
        group: &Group,
        room: &mut Room,
        mut visit: impl FnMut([V3; 3]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let (scene, body) = (self.scene, self.body);
        let bad = |i| ImportErrorKind::BadEntry.at(FilePlace::Entry(GlbList::Accessor, i));
        let points = scene.places(group)?;
        let order = scene.order(group)?;
        let corners = order.map_or(points.count, |(_, o)| o.count);
        let count = match group.way {
            Way::Threes => corners / 3,
            Way::Strip | Way::Fan => corners.saturating_sub(2),
        };
        room.take(1, count)?;
        for t in 0..count {
            let mut places = [ORIGIN; 3];
            for (place, corner) in places.iter_mut().zip(group.way.corners(t)) {
                let i = match order {
                    None => corner,
                    Some((accessor, o)) => o.index(body, corner).ok_or(bad(accessor))?,
                };
                if i >= points.count {
                    return Err(bad(group.order.unwrap_or(group.places)));
                }
                let p = points.place(body, i);
                if !p.is_finite() {
                    return Err(bad(group.places));
                }
                *place = p;
            }
            visit(places)?;
        }
        Ok(())
    }
}

fn transformed(corners: [V3; 3], at: Affine) -> Result<[V3; 3], ImportError> {
    let places = corners.map(|p| at.point(p));
    if places.iter().any(|p| !p.is_in_reach()) {
        return Err(ImportErrorKind::Shape(OutOfReach.into()).into());
    }
    Ok(places)
}

/// Twice a triangle's area, and whether it is wider than a needle
fn triangle_cover([a, b, c]: [V3; 3]) -> (f64, bool) {
    let (u, v) = (b - a, c - a);
    let twice = u.cross(v).len();
    (twice, twice > 1e-9 * (u.dot(u) + v.dot(v)))
}
