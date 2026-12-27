//! Which step made each face of a finished solid

use std::f64::consts::PI;

use feruscad_kernel::{
    EdgeKind, Face, FaceName, Id, InspectError, Solid, Surface, Topology, Triangle, V3,
};

use super::{GraphEdge, GraphFace, GraphFaceName};
use crate::history::{EdgeTrace, Finish};

/// How far a facet may lie from the face that it came from, in mm. The same circle can have other
/// facets in another size, and both follow it within 0.01 mm
const OFF: f64 = 0.02;

/// Most places of a face that are looked at. Flush faces of two steps are one face, so one place is
/// not enough
const PLACES: usize = 24;

/// How far a round goes along the faces beside its edge at most, for its radius
const WIDEST: f64 = 4.0;

/// The surface that a step made by itself, before other steps changed it
pub(super) struct Leaf {
    pub(super) name: String,
    pub(super) solid: Solid,
    /// Whether it was taken away, so that its faces look the other way
    pub(super) is_tool: bool,
    /// Whether its faces only have numbers, as those of a file
    pub(super) is_numbered: bool,
}

/// Work on edges, which makes faces that no leaf has
pub(super) struct Dressing {
    pub(super) name: String,
    pub(super) edges: Vec<EdgeTrace>,
    pub(super) finish: Finish,
}

impl From<&FaceName> for GraphFaceName {
    fn from(own: &FaceName) -> Self {
        let feature = own.feature_name().to_string();
        let whole = own.to_string();
        let part = whole.strip_prefix(&feature).unwrap_or_default().trim();
        Self {
            part: if part.is_empty() { "any" } else { part }.into(),
            feature,
        }
    }
}

fn kind_of(surface: Surface) -> (&'static str, Option<f64>) {
    match surface {
        Surface::Flat { .. } => ("plane", None),
        Surface::Cylinder { radius, .. } => ("cylinder", Some(radius)),
        Surface::Cone { .. } => ("cone", None),
        Surface::Sphere { radius, .. } => ("sphere", Some(radius)),
        Surface::Torus { tube_radius, .. } => ("torus", Some(tube_radius)),
        Surface::Turned { .. } => ("turned", None),
        Surface::Free | Surface::Unknown { .. } => ("free", None),
    }
}

/// The faces and edges of a solid. `names` finds the steps behind a face
pub(super) fn described(
    solid: &Solid,
    mut names: impl FnMut(&Topology<'_>, &Face) -> Result<Vec<GraphFaceName>, InspectError>,
) -> Result<(Vec<GraphFace>, Vec<GraphEdge>), InspectError> {
    let topology = solid.topology()?;
    let mut faces = Vec::with_capacity(topology.faces().len());
    for face in topology.faces() {
        let (surface, radius) = kind_of(face.surface());
        let V3 { x, y, z } = face.center();
        faces.push(GraphFace {
            surface,
            radius,
            area: face.area(),
            center: [x, y, z],
            names: names(&topology, face)?,
        });
    }
    let edges = topology.edges().iter().map(|edge| GraphEdge {
        between: edge.face_ids().map(Id::row),
        kind: match edge.kind() {
            EdgeKind::Straight { .. } => "line",
            EdgeKind::Round { .. } => "circle",
            EdgeKind::Curved => "other",
        },
        // the facets of a circle are a little shorter than the circle
        length: match edge.kind() {
            EdgeKind::Round {
                radius,
                whole: true,
                ..
            } => 2.0 * PI * radius,
            _ => edge.length(),
        },
    });
    let edges = edges.collect();
    Ok((faces, edges))
}

/// Finds the steps behind the faces of a solid that is made of leaves
pub(super) struct Finder<'a> {
    leaves: Vec<(&'a Leaf, Topology<'a>)>,
    dressings: &'a [Dressing],
}

impl<'a> Finder<'a> {
    pub(super) fn new(leaves: &'a [Leaf], dressings: &'a [Dressing]) -> Result<Self, InspectError> {
        let leaves = leaves
            .iter()
            .map(|own| Ok((own, own.solid.topology()?)))
            .collect::<Result<_, InspectError>>()?;
        Ok(Self { leaves, dressings })
    }

    /// The names of a face of the finished solid
    pub(super) fn names(
        &self,
        solid: &Solid,
        face: &Face,
    ) -> Result<Vec<GraphFaceName>, InspectError> {
        let places = places_of(solid, face);
        let mut found = Vec::new();
        for (leaf, topology) in &self.leaves {
            for own in topology.faces() {
                let surface = if leaf.is_tool {
                    other_side(own.surface())
                } else {
                    own.surface()
                };
                if is_same(surface, face.surface()) && is_on(topology, own, &places)? {
                    found.push(leaf.name_of(topology, own)?);
                }
            }
        }
        if found.is_empty() {
            let near = self.dressings.iter().filter(|own| own.made(face, &places));
            found.extend(near.map(|own| GraphFaceName {
                feature: own.name.clone(),
                part: "any".into(),
            }));
        }
        Ok(found)
    }
}

impl Leaf {
    fn name_of(&self, topology: &Topology<'_>, face: &Face) -> Result<GraphFaceName, InspectError> {
        if !self.is_numbered
            && let Some(own) = topology.names_of(face)?.first()
        {
            return Ok(own.into());
        }
        Ok(GraphFaceName {
            feature: self.name.clone(),
            part: format!("face {}", face.id().row()),
        })
    }
}

/// The middles of some facets, spread over all of the face
fn places_of(solid: &Solid, face: &Face) -> Vec<V3> {
    let all = face.triangles();
    let step = 1 + all.len() / PLACES;
    let middle = |&t: &Triangle| {
        let [a, b, c] = solid.triangle(t);
        (a + b + c) * (1.0 / 3.0)
    };
    all.iter().step_by(step).map(middle).collect()
}

/// Whether a face of a step covers one of the places
fn is_on(topology: &Topology<'_>, face: &Face, places: &[V3]) -> Result<bool, InspectError> {
    let room = face.bounds();
    for &p in places {
        let is_inside = |low: f64, at: f64, high: f64| low - OFF <= at && at <= high + OFF;
        let is_near = is_inside(room.low.x, p.x, room.high.x)
            && is_inside(room.low.y, p.y, room.high.y)
            && is_inside(room.low.z, p.z, room.high.z);
        if is_near && topology.nearest_on(face, p)?.distance_to(p) <= OFF {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether both can be one surface. Two free ones can, and then only the place tells
fn is_same(a: Surface, b: Surface) -> bool {
    match (a, b) {
        (Surface::Free | Surface::Unknown { .. }, Surface::Free | Surface::Unknown { .. }) => true,
        _ => a.is_flush_with(b),
    }
}

/// The surface that a tool leaves behind in the part
fn other_side(surface: Surface) -> Surface {
    match surface {
        Surface::Flat { through, outward } => Surface::Flat {
            through,
            outward: outward.reversed(),
        },
        Surface::Cylinder {
            axis,
            radius,
            hollow,
        } => Surface::Cylinder {
            axis,
            radius,
            hollow: !hollow,
        },
        Surface::Cone {
            axis,
            degrees,
            hollow,
        } => Surface::Cone {
            axis,
            degrees,
            hollow: !hollow,
        },
        Surface::Sphere {
            center,
            radius,
            hollow,
        } => Surface::Sphere {
            center,
            radius,
            hollow: !hollow,
        },
        Surface::Torus {
            axis,
            ring_radius,
            tube_radius,
            hollow,
        } => Surface::Torus {
            axis,
            ring_radius,
            tube_radius,
            hollow: !hollow,
        },
        Surface::Turned { axis, curve, off } => Surface::Turned {
            axis,
            curve: curve.reversed(),
            off: -off,
        },
        Surface::Free | Surface::Unknown { .. } => surface,
    }
}

impl Dressing {
    /// Whether a face that no other step made is its work: it has the right shape and lies along the
    /// edges
    fn made(&self, face: &Face, places: &[V3]) -> bool {
        let is_size = |own: f64, size: f64| (own - size).abs() <= OFF;
        let (fits, size) = match self.finish {
            Finish::Round(size) => {
                let fits = match face.surface() {
                    Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => {
                        is_size(radius, size)
                    }
                    Surface::Torus { tube_radius, .. } => is_size(tube_radius, size),
                    Surface::Turned { .. } | Surface::Free | Surface::Unknown { .. } => true,
                    Surface::Flat { .. } | Surface::Cone { .. } => false,
                };
                (fits, size)
            }
            Finish::Chamfer(size) => (!matches!(face.surface(), Surface::Sphere { .. }), size),
        };
        let is_near = |&p: &V3| {
            let mut all = self.edges.iter();
            all.any(|own| own.distance_to(p) <= size * WIDEST + OFF)
        };
        fits && places.iter().all(is_near)
    }
}
