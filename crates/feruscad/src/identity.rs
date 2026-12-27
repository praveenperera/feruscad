//! Independent identities for evaluation, check assumptions and exported bytes

use feruscad_kernel::{Affine, Bounds, Id, ORIGIN, Side, V3};

use crate::digest::{Digest, Digested, Digester};
use crate::{Bounds3, DefinitionId, Design, Exceptions, Solid, Verified};

/// The evaluated surface, independent of the way it was made
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GeometryId(Digest);

/// Inputs to verification, including the requested exceptions
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CheckInputsId(Digest);

/// The exact bytes of one file
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArtifactId(Digest);

/// The definition, evaluation and assumptions checked together
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VerificationIdentity {
    /// Design intent and construction
    pub definition: DefinitionId,
    /// Nominal and assembly geometry
    pub geometry: GeometryId,
    /// Printer, material, rules and exceptions
    pub check_inputs: CheckInputsId,
}

/// A claim about a file, with no authority to construct a verified design
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArtifactBinding {
    /// Digest of the bytes as written
    pub artifact: ArtifactId,
    /// Evaluation associated with these bytes
    pub verification: VerificationIdentity,
}

impl ArtifactId {
    /// Identifies a file independently of its path and format
    pub fn of(bytes: &[u8]) -> Self {
        let mut d = Digester::default();
        d.text("feruscad artifact 1");
        d.bytes(bytes);
        Self(d.end())
    }
}

impl ArtifactBinding {
    /// Binds one exact byte sequence to an evaluation
    pub fn new(bytes: &[u8], verification: VerificationIdentity) -> Self {
        Self {
            artifact: ArtifactId::of(bytes),
            verification,
        }
    }

    /// Whether the file and the verification still agree with the binding
    pub fn matches(&self, bytes: &[u8], verification: VerificationIdentity) -> bool {
        self.verification == verification && self.artifact == ArtifactId::of(bytes)
    }
}

impl Verified {
    /// The legacy digest recorded by the original verification
    pub fn digest(&self) -> Digest {
        self.report().digest
    }

    /// What this immutable verification covered
    pub fn identity(&self) -> VerificationIdentity {
        VerificationIdentity {
            definition: self.definition_id(),
            geometry: self.geometry_id(),
            check_inputs: self.check_inputs_id(),
        }
    }

    /// Nominal and placed surfaces of the checked parts
    pub fn geometry_id(&self) -> GeometryId {
        self.design().geometry_id()
    }

    /// The assumptions and exceptions used for this verification
    pub fn check_inputs_id(&self) -> CheckInputsId {
        self.design().check_inputs(&self.report().exceptions)
    }

    /// Associates a file with this verification
    pub fn bind_artifact(&self, bytes: &[u8]) -> ArtifactBinding {
        ArtifactBinding::new(bytes, self.identity())
    }
}

impl Design {
    /// Check assumptions for a proposed verification
    ///
    /// The exception IDs count even when unused. The policy for refusing unknown IDs
    /// does not change the checks performed for a given list
    pub fn check_inputs_id(&self, exceptions: &Exceptions) -> CheckInputsId {
        self.check_inputs(exceptions.ids())
    }

    fn check_inputs(&self, exceptions: &[String]) -> CheckInputsId {
        let mut d = Digester::default();
        d.text("feruscad check inputs 1");
        self.printer().digest_into(&mut d);
        d.count(self.parts().len());
        for part in self.parts() {
            part.digest_checks(&mut d);
        }
        self.fits().digest_into(&mut d);
        self.requirements().digest_into(&mut d);
        self.rigid_groups().digest_into(&mut d);
        exceptions.digest_into(&mut d);
        CheckInputsId(d.end())
    }

    /// Nominal and placed surfaces in part and body order, without names or print settings
    pub fn geometry_id(&self) -> GeometryId {
        let mut d = Digester::default();
        d.text("feruscad design geometry 1");
        d.count(self.parts().len());
        for part in self.parts() {
            let bodies = part.bodies();
            d.count(bodies.len());
            for body in bodies {
                let (nominal, placed) = body.solid().evaluated(part.place().0);
                d.text(&nominal.id.0.to_string());
                d.text(&placed.id.0.to_string());
            }
        }
        GeometryId(d.end())
    }
}

/// A surface at one placement, before print preparation
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometryDescriptor {
    /// Identity of the surface at this placement
    pub id: GeometryId,
    /// Bounds of all evaluated vertices
    pub bounds: Bounds3,
    /// Number of facets in this evaluation
    pub triangles: usize,
    /// Number of distinct faces with at least one facet
    pub faces: usize,
}

type Vertex = [u64; 3];

fn vertex(p: V3) -> Vertex {
    [p.x, p.y, p.z].map(|x| (x + 0.0).to_bits())
}

// a planar face can be triangulated many ways. Follow its oriented boundary across
// interior diagonals and remove collinear subdivisions, without rounding coordinates
fn outlines(solid: &Solid) -> Vec<Vec<V3>> {
    let mesh = solid.kernel();
    let corner = |side: Side| mesh.points()[mesh.corners()[side]];
    let mut boundary = vec![false; mesh.corners().len()];
    for side in mesh.corners().ids() {
        let opposite = mesh.pair()[side];
        if side > opposite {
            continue;
        }
        let a = corner(side);
        let edge = corner(opposite) - a;
        let normal = edge.cross(corner(side.before()) - a);
        let adjacent = edge.cross(corner(opposite.before()) - a);
        if normal.cross(adjacent) != ORIGIN || normal.dot(adjacent) >= 0.0 {
            boundary[side.row()] = true;
            boundary[opposite.row()] = true;
        }
    }
    let mut seen = vec![false; boundary.len()];
    let mut rings = Vec::new();
    let mut points = Vec::new();
    for first in mesh.corners().ids() {
        if !boundary[first.row()] || seen[first.row()] {
            continue;
        }
        points.clear();
        let mut side = first;
        loop {
            seen[side.row()] = true;
            points.push(corner(side));
            side = side.after();
            while !boundary[side.row()] {
                side = mesh.pair()[side].after();
            }
            if side == first {
                break;
            }
        }
        let n = points.len();
        let ring = (0..n)
            .filter_map(|i| {
                let a = points[(i + n - 1) % n];
                let b = points[i];
                let c = points[(i + 1) % n];
                ((b - a).cross(c - b) != ORIGIN || (b - a).dot(c - b) <= 0.0).then_some(b)
            })
            .collect();
        rings.push(ring);
    }
    rings
}

impl Solid {
    /// The evaluated surface in model coordinates
    pub fn geometry_id(&self) -> GeometryId {
        self.evaluated(Affine::IDENTITY).0.id
    }

    pub(crate) fn evaluated(&self, place: Affine) -> (GeometryDescriptor, GeometryDescriptor) {
        let rings = outlines(self);
        let mesh = self.kernel();
        let mut used = vec![false; mesh.face_count()];
        for face in mesh.face_numbers().iter() {
            used[face.index()] = true;
        }
        let faces = used.into_iter().filter(|&live| live).count();
        let at = |by: Affine| {
            let mut loops: Vec<Vec<Vertex>> = rings
                .iter()
                .map(|ring| {
                    let mut vertices: Vec<_> = ring.iter().map(|&p| vertex(by.point(p))).collect();
                    let least = vertices
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, v)| *v)
                        .expect("closed boundary")
                        .0;
                    vertices.rotate_left(least);
                    vertices
                })
                .collect();
            loops.sort_unstable();
            let mut d = Digester::default();
            d.text("feruscad body geometry 1");
            d.count(loops.len());
            for ring in loops {
                d.count(ring.len());
                for point in ring {
                    for coordinate in point {
                        d.number(f64::from_bits(coordinate));
                    }
                }
            }
            let bounds = mesh.points().iter().fold(Bounds::NONE, |bounds, &p| {
                let p = by.point(p);
                bounds.join(Bounds { low: p, high: p })
            });
            GeometryDescriptor {
                id: GeometryId(d.end()),
                bounds: Bounds3(bounds),
                triangles: mesh.triangle_count(),
                faces,
            }
        };
        let nominal = at(Affine::IDENTITY);
        let placed = if place == Affine::IDENTITY {
            nominal
        } else {
            at(place)
        };
        (nominal, placed)
    }
}
