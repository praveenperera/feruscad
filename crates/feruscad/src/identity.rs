//! Independent identities for evaluation, check assumptions and exported bytes

use feruscad_kernel::{Affine, Bounds, Id, Side, V3};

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
        d.text("feruscad check inputs 2");
        self.printer().digest_into(&mut d);
        d.count(self.parts().len());
        for part in self.parts() {
            part.digest_checks(&mut d);
        }
        self.fits().digest_into(&mut d);
        self.requirements().digest_into(&mut d);
        self.rigid_groups().digest_into(&mut d);
        let mut ids: Vec<_> = exceptions.iter().map(String::as_str).collect();
        ids.sort_unstable();
        ids.dedup();
        d.count(ids.len());
        for id in ids {
            d.text(id);
        }
        CheckInputsId(d.end())
    }

    /// Nominal and placed surfaces in part and body order, without names or print settings
    pub fn geometry_id(&self) -> GeometryId {
        let mut d = Digester::default();
        d.text("feruscad design geometry 2");
        d.count(self.parts().len());
        for part in self.parts() {
            let bodies = part.bodies();
            d.count(bodies.len());
            for body in bodies {
                let (nominal, placed) = body.solid().evaluated(part.place().0);
                nominal.id.0.digest_into(&mut d);
                placed.id.0.digest_into(&mut d);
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

// rotations round independently at each vertex. Test only the angle between
// directions that already share an edge or point. Never round vertex positions
fn parallel(a: V3, b: V3) -> bool {
    let cross = a.cross(b);
    const ROUNDING: f64 = 64.0 * f64::EPSILON;
    cross.dot(cross) <= ROUNDING * ROUNDING * a.dot(a) * b.dot(b)
}

#[derive(Default)]
struct Region {
    rings: Vec<Vec<V3>>,
    adjacent: Vec<usize>,
}

impl Region {
    fn surface(&self, by: Affine) -> Digest {
        let mut loops: Vec<Vec<Vertex>> = self
            .rings
            .iter()
            .map(|ring| {
                let mut vertices: Vec<_> = ring.iter().map(|&p| vertex(by.point(p))).collect();
                // retain winding, including the opposite winding of holes
                if let Some((least, _)) = vertices.iter().enumerate().min_by_key(|(_, v)| *v) {
                    vertices.rotate_left(least);
                }
                vertices
            })
            .collect();
        loops.sort_unstable();
        let mut d = Digester::default();
        d.count(loops.len());
        for ring in loops {
            d.count(ring.len());
            for point in ring {
                for coordinate in point {
                    d.number(f64::from_bits(coordinate));
                }
            }
        }
        d.end()
    }
}

// flood only through flat edges. Two faces in contact have coincident
// coordinates but no paired sides, and must keep separate outlines
fn regions(solid: &Solid) -> Vec<Region> {
    let mesh = solid.kernel();
    let corner = |side: Side| mesh.points()[mesh.corners()[side]];
    let mut owner = vec![None; mesh.triangle_count()];
    let mut faces = Vec::new();
    let mut pending = Vec::new();
    for seed in mesh.triangles() {
        if owner[seed.row()].is_some() {
            continue;
        }
        let id = faces.len();
        faces.push(Region::default());
        pending.push(seed);
        owner[seed.row()] = Some(id);
        while let Some(t) = pending.pop() {
            for side in t.sides() {
                let opposite = mesh.pair()[side];
                let next = opposite.triangle();
                if owner[next.row()].is_some() {
                    continue;
                }
                let a = corner(side);
                let edge = corner(opposite) - a;
                let normal = edge.cross(corner(side.before()) - a);
                let across = edge.cross(corner(opposite.before()) - a);
                if normal.dot(across) < 0.0 && parallel(normal, across) {
                    owner[next.row()] = Some(id);
                    pending.push(next);
                }
            }
        }
    }
    let region = |s: Side| owner[s.triangle().row()].expect("visited triangle");
    let mut seen = vec![false; mesh.corners().len()];
    let mut points = Vec::new();
    for first in mesh.corners().ids() {
        let id = region(first);
        if seen[first.row()] || id == region(mesh.pair()[first]) {
            continue;
        }
        let face = &mut faces[id];
        points.clear();
        let mut side = first;
        loop {
            seen[side.row()] = true;
            face.adjacent.push(region(mesh.pair()[side]));
            points.push(corner(side));
            side = side.after();
            while region(mesh.pair()[side]) == id {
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
                (!parallel(b - a, c - b) || (b - a).dot(c - b) <= 0.0).then_some(b)
            })
            .collect();
        face.rings.push(ring);
    }
    for face in &mut faces {
        face.adjacent.sort_unstable();
        face.adjacent.dedup();
    }
    faces
}

fn geometry(faces: &[Region], by: Affine) -> GeometryId {
    let surfaces: Vec<_> = faces.iter().map(|f| f.surface(by)).collect();
    let mut seen = vec![false; faces.len()];
    let mut shells = Vec::new();
    let mut pending = Vec::new();
    let mut neighbors = Vec::new();
    for seed in 0..faces.len() {
        if seen[seed] {
            continue;
        }
        let mut shell = Vec::new();
        pending.push(seed);
        seen[seed] = true;
        while let Some(i) = pending.pop() {
            neighbors.clear();
            for &next in &faces[i].adjacent {
                neighbors.push(surfaces[next]);
                if !seen[next] {
                    seen[next] = true;
                    pending.push(next);
                }
            }
            neighbors.sort_unstable();
            let mut d = Digester::default();
            surfaces[i].digest_into(&mut d);
            neighbors.digest_into(&mut d);
            shell.push(d.end());
        }
        shell.sort_unstable();
        shells.push(shell);
    }
    shells.sort_unstable();
    let mut d = Digester::default();
    d.text("feruscad body geometry 2");
    shells.digest_into(&mut d);
    GeometryId(d.end())
}

impl Solid {
    /// The evaluated surface in model coordinates
    pub fn geometry_id(&self) -> GeometryId {
        self.evaluated(Affine::IDENTITY).0.id
    }

    pub(crate) fn evaluated(&self, place: Affine) -> (GeometryDescriptor, GeometryDescriptor) {
        let cached = &self.ids().nominal;
        if place == Affine::IDENTITY
            && let Some(&nominal) = cached.get()
        {
            return (nominal, nominal);
        }
        let surface = regions(self);
        let mesh = self.kernel();
        let bounds = |by: Affine| {
            mesh.points().iter().fold(Bounds::NONE, |bounds, &p| {
                let p = by.point(p);
                bounds.join(Bounds { low: p, high: p })
            })
        };
        let nominal = *cached.get_or_init(|| {
            let mut used = vec![false; mesh.face_count()];
            for face in mesh.face_numbers().iter() {
                used[face.index()] = true;
            }
            GeometryDescriptor {
                id: geometry(&surface, Affine::IDENTITY),
                bounds: Bounds3(mesh.bounds()),
                triangles: mesh.triangle_count(),
                faces: used.into_iter().filter(|&live| live).count(),
            }
        });
        let placed = if place == Affine::IDENTITY {
            nominal
        } else {
            GeometryDescriptor {
                id: geometry(&surface, place),
                bounds: Bounds3(bounds(place)),
                ..nominal
            }
        };
        (nominal, placed)
    }
}
