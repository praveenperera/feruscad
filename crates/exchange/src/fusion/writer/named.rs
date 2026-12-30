//! Passes the names of faces from the engine on to the file
//!
//! The engine keeps a name on each face through all steps. Here every such name is known by the part
//! and the lasting number that the file has for it

use std::collections::HashMap;

use eyre::{Result, bail, ensure, eyre};
use feruscad_kernel::{
    Face, FaceName as Part, FaceSpot, Solid as Shape, Surface as Skin, Topology, v3,
};

use super::structure::solid::{FaceName, FaceNames, Solid, Surface};

/// How many mm a cm has
const CM: f64 = 10.0;

/// What counts as nothing between two surfaces, in mm or as a sine
const SPECK: f64 = 1e-5;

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
            let (names, parts) = (solid.face_names(face)?, topology.names_of(own)?);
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
            for part in topology.names_of(own)? {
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

/// The face of the engine for each face of a solid in a file
fn paired<'a>(solid: &Solid, topology: &'a Topology<'_>) -> Result<Vec<(usize, &'a Face)>> {
    let faces = solid.faces()?;
    ensure!(
        faces.len() == topology.faces().len(),
        "{} faces became {}",
        topology.faces().len(),
        faces.len()
    );
    let mut left: Vec<&Face> = topology.faces().iter().collect();
    let mut pairs = Vec::with_capacity(faces.len());
    for (face, surface) in faces {
        let corners = solid.corners(face)?;
        let mut found = Vec::new();
        for (place, own) in left.iter().enumerate() {
            if is_on(&surface, own.surface()) && is_around(&corners, topology, own)? {
                found.push(place);
            }
        }
        let [place] = found[..] else {
            bail!("{} faces are like one of the file", found.len());
        };
        pairs.push((face, left.swap_remove(place)));
    }
    Ok(pairs)
}

fn is_around(corners: &[[f64; 3]], topology: &Topology<'_>, face: &Face) -> Result<bool> {
    // a whole ball or ring has no rim. The file cuts it open along a seam, which the engine has not
    let mut edges = topology.edges().iter();
    if !edges.any(|edge| edge.face_ids().contains(&face.id())) {
        return Ok(true);
    }
    for &[x, y, z] in corners {
        let at = v3(x * CM, y * CM, z * CM);
        if topology.spot_on(face, at, MEET)? != FaceSpot::Border {
            return Ok(false);
        }
    }
    Ok(true)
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
        // the corners tell cones apart, as they lie on the rims
        (Surface::Cone, Skin::Cone { .. }) | (Surface::Torus, Skin::Torus { .. }) => true,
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
