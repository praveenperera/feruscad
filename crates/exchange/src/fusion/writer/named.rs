//! Passes the names of faces from the engine on to the file
//!
//! The engine keeps a name on each face through all steps. Here every such name is known by the part
//! and the lasting number that the file has for it

use std::collections::HashMap;

use eyre::{Result, bail, ensure, eyre};
use feruscad_kernel::trig::tan;
use feruscad_kernel::{
    Bounds, Face, FaceName as Part, FaceSpot, Solid as Shape, Surface as Skin, Topology, V3, v3,
};

use super::structure::solid::{FaceName, FaceNames, Solid, Surface};
use super::tolerance::{CM, SURFACE_SPECK as SPECK};

/// How far a corner may be off a round face, in mm. The engine draws such a face with facets
const MEET: f64 = 0.03;

/// The names of the file by those of the engine
#[derive(Clone, Debug, Default)]
pub struct Names(HashMap<Part, FaceName>);

impl Names {
    /// Learns the name of a part that a step made
    pub fn learn(&mut self, part: Part, name: FaceName) -> Result<()> {
        let is_new = self.0.insert(part.clone(), name).is_none();
        ensure!(is_new, "{part} is there twice");
        Ok(())
    }

    /// Learns all names of a body that has them already
    pub fn learn_all(&mut self, solid: &Solid, shape: &Shape) -> Result<()> {
        let topology = shape.topology()?;
        for (face, own) in paired(solid, &topology)? {
            let names = solid.face_names(face)?;
            let parts = names_of(&topology, &own)?;
            let ([name], [part]) = (names.as_slice(), parts.as_slice()) else {
                bail!("a face of a new body has {names:?} for {parts:?}");
            };
            self.learn(part.clone(), name.clone())?;
        }
        Ok(())
    }

    /// Follows the faces of a body that a combination uses up
    pub fn take_over(&mut self, tool: &Shape, combination: u64) -> Result<()> {
        let topology = tool.topology()?;
        let mut parts = Vec::new();
        for face in topology.faces() {
            for part in topology.names_of(face)? {
                if !parts.contains(&part) {
                    parts.push(part);
                }
            }
        }
        for part in parts {
            let name = self.0.get_mut(&part);
            let name = name.ok_or_else(|| eyre!("nothing made {part}"))?;
            *name = name.taken_over(combination)?;
        }
        Ok(())
    }

    /// Names all faces of a solid
    pub fn give(&self, solid: &mut Solid, shape: &Shape) -> Result<()> {
        let topology = shape.topology()?;
        for (face, own) in paired(solid, &topology)? {
            let mut names = FaceNames::new();
            for part in names_of(&topology, &own)? {
                let name = self.0.get(&part);
                names.push(name.ok_or_else(|| eyre!("nothing made {part}"))?.clone());
            }
            ensure!(
                !names.is_empty(),
                "a step made a face that nothing explains"
            );
            // those of the body itself come before those of its tools, and older ones first
            names.sort_by_key(FaceName::age);
            solid.name_face(face, &names)?;
        }
        Ok(())
    }
}

/// Every name of some faces, once
fn names_of(topology: &Topology<'_>, faces: &[&Face]) -> Result<Vec<Part>> {
    let mut names = Vec::new();
    for face in faces {
        for name in topology.names_of(face)? {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Ok(names)
}

/// How far a corner may be off where a round face ends in a sharp tip, in mm. The facets of two
/// surfaces that meet at a small angle cross far from where the surfaces do. The nearest wins
const TIPS: [f64; 2] = [0.1, 0.3];

/// The faces of the engine for each face of a solid in a file. An exact body has one face where
/// two flush ones meet, and several where one winds around its axis
fn paired<'a>(solid: &Solid, topology: &'a Topology<'_>) -> Result<Vec<(usize, Vec<&'a Face>)>> {
    let mut left: Vec<&Face> = topology.faces().iter().collect();
    let (mut pairs, mut merged) = (Vec::new(), Vec::new());
    for (face, surface) in solid.faces()? {
        let corners = solid.corners(face)?;
        let mut found = Vec::new();
        for (place, own) in left.iter().enumerate() {
            if is_on(&surface, own.surface()) && is_around(&corners, topology, own, MEET)? {
                found.push(place);
            }
        }
        if found.len() > 1 {
            // the corners of a narrow face also lie along the border of a wide one beside it
            let mut own = Vec::new();
            for place in found {
                if has_no_other_corner(&corners, topology, left[place])? {
                    own.push(place);
                }
            }
            found = own;
        }
        // the two halves of a wire have the same corners, and any of them does if both are one part
        if let [first, ref more @ ..] = found[..]
            && !more.is_empty()
        {
            let names = names_of(topology, &[left[first]])?;
            let mut is_one = !names.is_empty();
            for &place in more {
                is_one &= names_of(topology, &[left[place]])? == names;
            }
            if is_one {
                found.truncate(1);
            }
        }
        match found[..] {
            [place] => pairs.push((face, vec![left.swap_remove(place)])),
            [] => merged.push((face, surface, corners)),
            _ => bail!("{} faces are like one of the file", found.len()),
        }
    }
    for (face, surface, corners) in merged {
        let mut parts = Vec::new();
        for meet in std::iter::once(MEET).chain(TIPS) {
            if parts.is_empty() {
                parts = parts_of(&surface, &corners, topology, &left, meet)?;
            }
            if parts.is_empty() {
                parts = patched(&surface, &corners, topology, meet)?;
            }
        }
        ensure!(!parts.is_empty(), "no face is like one of the file");
        left.retain(|own| !parts.iter().any(|part| part.id() == own.id()));
        pairs.push((face, parts));
    }
    for face in left {
        ensure!(
            is_sliver(topology, face)?,
            "a face of {:.4} mm² is not in the file",
            face.area()
        );
    }
    Ok(pairs)
}

/// The face that one of a file is only a patch of
fn patched<'a>(
    surface: &Surface,
    corners: &[[f64; 3]],
    topology: &'a Topology<'_>,
    meet: f64,
) -> Result<Vec<&'a Face>> {
    let mut found = Vec::new();
    for own in topology.faces() {
        if !corners.is_empty()
            && is_on(surface, own.surface())
            && is_around(corners, topology, own, meet)?
        {
            found.push(own);
        }
    }
    ensure!(found.len() < 2, "a patch is on {} faces", found.len());
    Ok(found)
}

/// The faces that make up one of a file, or none if a corner of it is on none of them
fn parts_of<'a>(
    surface: &Surface,
    corners: &[[f64; 3]],
    topology: &Topology<'_>,
    left: &[&'a Face],
    meet: f64,
) -> Result<Vec<&'a Face>> {
    let mut is_met = vec![false; corners.len()];
    let mut parts = Vec::new();
    for own in left {
        if !is_on(surface, own.surface()) {
            continue;
        }
        let mut is_part = false;
        for (at, is_met) in corners.iter().zip(&mut is_met) {
            if is_at_border(at, topology, own, meet)? {
                (is_part, *is_met) = (true, true);
            }
        }
        if is_part {
            parts.push(*own);
        }
    }
    if is_met.contains(&false) {
        parts.clear();
    }
    Ok(parts)
}

/// Whether a face only fills the gap between the facets of its neighbors, which an exact body has
/// not
fn is_sliver(topology: &Topology<'_>, face: &Face) -> Result<bool> {
    let edges = topology.edges_of(face)?;
    let around: f64 = edges.as_slice().iter().map(|edge| edge.length()).sum();
    Ok(face.area() <= MEET * around / 2.0)
}

/// Whether each corner of a face is one of these
fn has_no_other_corner(corners: &[[f64; 3]], topology: &Topology<'_>, face: &Face) -> Result<bool> {
    let vertices = topology.vertices_of(face)?;
    Ok(vertices.as_slice().iter().all(|vertex| {
        let mut all = corners.iter();
        all.any(|&[x, y, z]| (v3(x, y, z) * CM - vertex.at()).len() < MEET)
    }))
}

fn is_around(
    corners: &[[f64; 3]],
    topology: &Topology<'_>,
    face: &Face,
    meet: f64,
) -> Result<bool> {
    // a whole ball or ring has no rim. The file cuts a ring open along a seam, which the engine has
    // not
    let has_rim = !topology.edges_of(face)?.as_slice().is_empty();
    if !has_rim || corners.is_empty() {
        return Ok(!has_rim);
    }
    for at in corners {
        if !is_at_border(at, topology, face, meet)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_at_border(
    &[x, y, z]: &[f64; 3],
    topology: &Topology<'_>,
    face: &Face,
    meet: f64,
) -> Result<bool> {
    let at = v3(x * CM, y * CM, z * CM);
    if is_beyond(at, face.bounds(), meet + SPECK) {
        return Ok(false);
    }
    Ok(topology.spot_on(face, at, meet)? == FaceSpot::Border)
}

/// Whether a place is farther than this from a box along one of the axes, and so from all in it
fn is_beyond(at: V3, room: Bounds, far: f64) -> bool {
    let axes = [
        (at.x, room.low.x, room.high.x),
        (at.y, room.low.y, room.high.y),
        (at.z, room.low.z, room.high.z),
    ];
    axes.iter()
        .any(|&(at, low, high)| at < low - far || at > high + far)
}

/// Whether a face of a file lies on a surface of the engine with its material on the same side
fn is_on(surface: &Surface, skin: Skin) -> bool {
    let vector = |[x, y, z]: [f64; 3]| v3(x, y, z);
    match (surface, skin) {
        (Surface::Plane { at, normal }, Skin::Flat { through, outward }) => {
            let outward = outward.vector();
            (vector(*normal) - outward).len() < SPECK
                && (vector(*at) * CM - through).dot(outward).abs() < SPECK
        }
        (
            Surface::Cylinder {
                at,
                axis,
                radius,
                is_hollow,
            },
            Skin::Cylinder {
                axis: own,
                radius: wide,
                hollow,
            },
        ) => {
            let way = own.direction.vector();
            vector(*axis).cross(way).len() < SPECK
                && (vector(*at) * CM - own.through).cross(way).len() < SPECK
                && (radius * CM - wide).abs() < SPECK
                && *is_hollow == hollow
        }
        (
            Surface::Cone {
                at,
                axis,
                radius,
                degrees,
                is_hollow,
            },
            Skin::Cone {
                axis: own,
                degrees: slope,
                hollow,
            },
        ) => {
            let way = own.direction.vector();
            let from_tip = vector(*at) * CM - own.through;
            // the tip of a slim cone is far from any place where both can be measured
            let wide = from_tip.dot(way) * tan(slope.to_radians());
            (vector(*axis) - way).len() < SPECK
                && from_tip.cross(way).len() < SPECK
                && (degrees - slope).abs() < SPECK
                && (radius * CM - wide).abs() < SPECK
                && *is_hollow == hollow
        }
        (
            Surface::Torus {
                at,
                axis,
                ring,
                tube,
                is_hollow,
            },
            Skin::Torus {
                axis: own,
                ring_radius,
                tube_radius,
                hollow,
            },
        ) => {
            vector(*axis).cross(own.direction.vector()).len() < SPECK
                && (vector(*at) * CM - own.through).len() < SPECK
                && (ring * CM - ring_radius).abs() < SPECK
                && (tube * CM - tube_radius).abs() < SPECK
                && *is_hollow == hollow
        }
        // no two smooth faces of a step share the corners that tell them apart
        (Surface::Spline, Skin::Free) => true,
        (
            Surface::Sphere {
                at,
                radius,
                is_hollow,
            },
            Skin::Sphere {
                center,
                radius: wide,
                hollow,
            },
        ) => {
            (vector(*at) * CM - center).len() < SPECK
                && (radius * CM - wide).abs() < SPECK
                && *is_hollow == hollow
        }
        _ => false,
    }
}
