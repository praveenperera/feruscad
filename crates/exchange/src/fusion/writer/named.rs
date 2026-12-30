//! Passes the names of faces from the engine on to the file
//!
//! The engine keeps a name on each face through all steps. Here every such name is known by the part
//! and the lasting number that the file has for it

use std::collections::HashMap;

use eyre::{Result, bail, ensure, eyre};
use feruscad_kernel::{
    Face, FaceName as Part, FaceSpot, Solid as Shape, Surface as Skin, Topology, trig, v3,
};

use super::structure::measure::{Angle, CM, FLUSH};
use super::structure::solid::{FaceName, FaceNames, Solid, Surface};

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
    // a whole ball or ring has no rim. The file cuts it open along a seam, which the engine has not
    let mut edges = topology.edges().iter();
    if !edges.any(|edge| edge.face_ids().contains(&face.id())) {
        return Ok(true);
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
    Ok(topology.spot_on(face, at, meet)? == FaceSpot::Border)
}

/// Whether a face of a file lies on a surface of the engine with its material on the same side
fn is_on(surface: &Surface, skin: Skin) -> bool {
    let vector = |[x, y, z]: [f64; 3]| v3(x, y, z);
    match (surface, skin) {
        (Surface::Plane { at, normal }, Skin::Flat { through, outward }) => {
            let outward = outward.vector();
            (vector(*normal) - outward).len() < FLUSH
                && (vector(*at) * CM - through).dot(outward).abs() < FLUSH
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
            vector(*axis).cross(way).len() < FLUSH
                && (vector(*at) * CM - own.through).cross(way).len() < FLUSH
                && (radius * CM - wide).abs() < FLUSH
                && *is_hollow == hollow
        }
        (
            Surface::Cone {
                tip,
                axis,
                degrees,
                is_hollow,
            },
            Skin::Cone {
                axis: own,
                degrees: lean,
                hollow,
            },
        ) => {
            // a tip lies far away from a cone that hardly leans, and moves as much farther
            let (sine, _) = trig::sin_cos(lean.to_radians());
            (vector(*axis) - own.direction.vector()).len() < FLUSH
                && (vector(*tip) * CM - own.through).len() * sine < FLUSH
                && (Angle::degrees(*degrees).in_radians() - lean.to_radians()).abs() < FLUSH
                && *is_hollow == hollow
        }
        (
            Surface::Torus {
                at,
                axis,
                ring_radius,
                tube_radius,
                is_hollow,
            },
            Skin::Torus {
                axis: own,
                ring_radius: ring,
                tube_radius: tube,
                hollow,
            },
        ) => {
            vector(*axis).cross(own.direction.vector()).len() < FLUSH
                && (vector(*at) * CM - own.through).len() < FLUSH
                && (ring_radius * CM - ring).abs() < FLUSH
                && (tube_radius * CM - tube).abs() < FLUSH
                && *is_hollow == hollow
        }
        // neither side has a formula. The corners tell these apart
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
            (vector(*at) * CM - center).len() < FLUSH
                && (radius * CM - wide).abs() < FLUSH
                && *is_hollow == hollow
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        archive, lower,
        structure::{kernel::Stream, package::Package},
    };
    use super::*;
    use feruscad_kernel::{
        Affine, Axis, Direction, RingOptions, RoundOptions, Solid as Shape, cone, cylinder, torus,
    };

    /// The surfaces of a body in a file
    fn stored(shape: &Shape) -> Result<Vec<Surface>> {
        let ir = lower::bodies_of(std::slice::from_ref(shape))?;
        let package = Package::read(&archive::library_file(&ir)?.0)?;
        let [path] = package.find("Breps.BlobParts", ".smbh")[..] else {
            bail!("one solid has one stream");
        };
        let solid = Solid::named(&Stream::read(package.get(path)?)?)?.remove(0);
        Ok(solid.faces()?.into_iter().map(|(_, own)| own).collect())
    }

    /// Whether all round faces of one body are on those of the other
    fn is_like(shape: &Shape, other: &Shape) -> Result<bool> {
        let topology = other.topology()?;
        let skins: Vec<_> = topology.faces().iter().map(Face::surface).collect();
        let surfaces = stored(shape)?;
        let mut round = surfaces
            .iter()
            .filter(|own| matches!(own, Surface::Cone { .. } | Surface::Torus { .. }))
            .peekable();
        ensure!(round.peek().is_some(), "no round face in {surfaces:?}");
        Ok(round.all(|own| skins.iter().any(|skin| is_on(own, skin.clone()))))
    }

    #[test]
    fn a_cone_or_ring_is_told_from_another_one() -> Result<()> {
        let options = RoundOptions::default;
        let cone = |low, high| cone(low, high, 10.0, options()).unwrap();
        let ring = |far, wide| torus(far, wide, RingOptions::default()).unwrap();
        let moved = |own: &Shape, x, z| own.moved(Affine::shift(v3(x, 0.0, z))).unwrap();
        let block = cylinder(30.0, 5.0, options()).unwrap();
        let (narrow, tube) = (cone(8.0, 4.0), ring(12.0, 3.0));
        let across = Axis {
            through: v3(0.0, 0.0, 0.0),
            direction: Direction::X,
        };
        let over = Affine::turn(180.0, across);
        for own in [
            narrow.clone(),
            cone(4.0, 8.0),
            cone(8.0, 0.0),
            narrow.moved(over)?,
            tube.clone(),
            // the material lies around these
            block.cut(&narrow)?,
            block.cut(&tube)?,
        ] {
            assert!(is_like(&own, &own)?);
        }
        for (own, other) in [
            (&narrow, cone(8.0, 4.01)),
            (&narrow, cone(4.0, 8.0)),
            (&narrow, moved(&narrow, 0.01, 0.0)),
            (&narrow, moved(&narrow, 0.0, 0.01)),
            (&narrow, block.cut(&narrow)?),
            (&tube, ring(12.01, 3.0)),
            (&tube, ring(12.0, 3.01)),
            (&tube, moved(&tube, 0.01, 0.0)),
            (&tube, moved(&tube, 0.0, 0.01)),
            (&tube, block.cut(&tube)?),
        ] {
            assert!(!is_like(own, &other)?);
        }
        Ok(())
    }
}
