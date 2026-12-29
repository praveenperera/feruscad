//! Checked topology and source identities for imported definitions

mod body;
mod input;
mod records;
mod shape;

use crate::StepRepair;
use feruscad_kernel::{Color, Id, PaintError, Painted, Placement, Solid, Triangle};
use records::{Record, Records};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use thiserror::Error;

type Result<T> = std::result::Result<T, ParasolidReadError>;

/// Why a stream or a body cannot be imported
#[derive(Debug, Error)]
pub enum ParasolidReadError {
    /// Unsupported encoding, version or user fields
    #[error("unsupported Parasolid transmission header")]
    Header,
    /// Invalid field or premature end, measured from the unfolded record stream
    #[error("invalid Parasolid data at byte {0}")]
    Malformed(usize),
    /// Unsupported record layout
    #[error("unsupported layout for record kind {0}")]
    Unsupported(u16),
    /// File, array, topology or expansion limit
    #[error("Parasolid work limit exceeded")]
    Limit,
    /// A required reference has the wrong type or is missing
    #[error("invalid reference to record {0}")]
    Reference(u32),
    /// An assembly or list reaches the same item twice
    #[error("cycle at record {0}")]
    Cycle(u32),
    /// A transform cannot represent a rigid placement
    #[error("invalid rigid placement")]
    Placement,
    /// No closed solid in the definition
    #[error("not a solid body")]
    NonSolid,
    /// A shared edge has no supported curve
    #[error("face {face}, edge {edge} has no supported shared curve (record {curve})")]
    Curve {
        /// Source face
        face: u32,
        /// Source edge
        edge: u32,
        /// Source curve, zero when absent
        curve: u32,
    },
    /// An unavailable or unsupported surface
    #[error("unsupported surface {0}")]
    Surface(u32),
    /// The supplied geometry is invalid
    #[error("invalid geometry at record {0}")]
    Geometry(u32),
    /// Invalid knots, weights, control net or continuity
    #[error("invalid or unsupported spline")]
    Spline,
    /// A face misses one of its edges
    #[error("edge gap of {0} mm exceeds 0.00001 mm")]
    Gap(f64),
    /// Kernel geometry error
    #[error(transparent)]
    Shape(#[from] feruscad_kernel::ShapeError),
    /// The boundary does not close
    #[error(transparent)]
    Boundary(#[from] feruscad_kernel::TrimmedError),
}

/// One complete definition in local coordinates
#[derive(Debug, Clone)]
pub struct ParasolidBody {
    /// Body record number
    pub id: u32,
    /// Source definition name
    pub name: Option<String>,
    /// Closed, editable geometry in millimeters
    pub solid: Solid,
    /// Boundary repairs required to close this definition, shared by all its occurrences
    pub repair: StepRepair,
    /// Base color for faces without an explicit color
    pub color: Option<Color>,
    /// Source face records and their explicit colors, in boundary order
    pub faces: Vec<(u32, Option<Color>)>,
}

impl ParasolidBody {
    /// Applies the body color and explicit face colors to the editable solid
    pub fn painted(&self) -> std::result::Result<Painted, PaintError> {
        let mut painted = self.solid.painted();
        if let Some(color) = self.color {
            painted = painted.with_color(color);
        }
        if self.faces.iter().all(|(_, color)| color.is_none()) {
            return Ok(painted);
        }
        // a single selection per color avoids copying the solid for every painted face
        let mut groups = BTreeMap::<Color, Vec<Triangle>>::new();
        for (triangle, face) in self.solid.face_numbers().numbered() {
            if let Some(&(_, Some(color))) = self.faces.get(face.row()) {
                groups.entry(color).or_default().push(triangle);
            }
        }
        for (color, triangles) in groups {
            let chosen = self
                .solid
                .choose_faces(&triangles)
                .map_err(|_| PaintError::Foreign)?;
            painted = painted.with_face_color(&chosen, color)?;
        }
        Ok(painted)
    }
}

/// One local placement shared by all occurrences of the parent assembly
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParasolidInstance {
    /// Parent assembly record number
    pub parent: u32,
    /// Body or subassembly record number
    pub part: u32,
    /// Transform from part coordinates to parent coordinates
    pub placement: Placement,
}

/// One leaf instance, retaining the path from the outermost assembly
#[derive(Debug, Clone, PartialEq)]
pub struct ParasolidOccurrence {
    /// Body record number
    pub body: u32,
    /// Instance record numbers from root to leaf
    pub path: Vec<u32>,
    /// Local body coordinates to world coordinates in millimeters
    pub placement: Placement,
}

/// A body omitted in full
#[derive(Debug)]
pub struct ParasolidMissing {
    /// Source body record number
    pub id: u32,
    /// All omitted face records
    pub faces: Vec<u32>,
    /// First failure in this definition
    pub reason: ParasolidReadError,
}

/// Scope of the import, including every missing definition and occurrence
#[derive(Debug)]
pub struct ParasolidReadReport {
    /// Schema identifier from the stream
    pub schema: String,
    /// Bodies that could not be made into closed solids
    pub missing: Vec<ParasolidMissing>,
    /// Placements whose geometry is unavailable
    pub missing_occurrences: Vec<ParasolidOccurrence>,
    /// Owners with name attributes but no usable name of at most 1,024 UTF-8 bytes
    pub missing_names: Vec<u32>,
    /// Owners of colors that could not be read or applied
    pub missing_colors: Vec<u32>,
}

/// Geometry and placements read from one transmission
#[derive(Debug)]
pub struct ParasolidModel {
    /// Complete definitions only, in source record order
    pub bodies: Vec<ParasolidBody>,
    /// Local placements by instance record, including links to omitted bodies
    pub instances: BTreeMap<u32, ParasolidInstance>,
    /// One placement for each usable leaf, including standalone parts
    pub occurrences: Vec<ParasolidOccurrence>,
    /// Labels by source record, including groups and instance overrides
    pub names: BTreeMap<u32, String>,
    /// Coverage and omissions
    pub report: ParasolidReadReport,
}

use ParasolidReadError::{Cycle, Limit, Reference};

fn get(records: &Records, id: u32) -> Result<&Record> {
    records.get(&id).ok_or(Reference(id))
}

#[derive(Default)]
struct Attributes {
    missing_names: BTreeSet<u32>,
    missing_colors: BTreeSet<u32>,
    names: BTreeMap<u32, String>,
    colors: BTreeMap<u32, Color>,
}

impl Attributes {
    fn body(
        &mut self,
        id: u32,
        solid: Solid,
        faces: Vec<u32>,
        repair: StepRepair,
    ) -> ParasolidBody {
        let color = self.colors.remove(&id);
        let faces: Vec<_> = faces
            .into_iter()
            .map(|f| (f, self.colors.remove(&f)))
            .collect();
        // the kernel keeps boundary indices but can merge flush faces under one number
        if faces.iter().any(|(_, rgb)| rgb.is_some()) {
            let mut used = vec![false; faces.len()];
            for number in solid.face_numbers() {
                if let Some(slot) = used.get_mut(number.row()) {
                    *slot = true;
                }
            }
            for (&(face, rgb), used) in faces.iter().zip(used) {
                if !used && rgb.is_some() {
                    self.missing_colors.insert(face);
                }
            }
        }
        ParasolidBody {
            id,
            name: self.names.get(&id).cloned(),
            solid,
            repair,
            color,
            faces,
        }
    }
}

fn color(record: &Record) -> Option<Color> {
    let Record::Reals(values) = record else {
        return None;
    };
    Color::from_shares(values.as_slice().try_into().ok()?).ok()
}

fn attributes(records: &Records) -> Attributes {
    let mut tags = Attributes::default();
    for node in records.values() {
        let &Record::Attribute {
            definition,
            owner,
            value,
        } = node
        else {
            continue;
        };
        let value = value.and_then(|id| records.get(&id));
        match records.get(&definition) {
            Some(Record::Definition(kind @ (8017 | 8038))) => {
                if let Some(Record::Text(name)) = value
                    && name.len() <= 1024
                    && !name.trim().is_empty()
                {
                    // prefer the Unicode spelling regardless of record order
                    if *kind == 8038 || !tags.names.contains_key(&owner) {
                        tags.names.insert(owner, name.clone());
                    }
                } else {
                    tags.missing_names.insert(owner);
                }
            }
            Some(Record::Definition(8001 | 8040)) => {
                let Some(rgb) = value.and_then(color) else {
                    tags.missing_colors.insert(owner);
                    continue;
                };
                tags.colors.insert(owner, rgb);
            }
            _ => (),
        }
    }
    tags.missing_names.retain(|id| !tags.names.contains_key(id));
    tags
}

#[derive(Default)]
struct Assembly {
    instances: BTreeMap<u32, ParasolidInstance>,
    leaves: Vec<ParasolidOccurrence>,
}

fn assembly(records: &Records) -> Result<Assembly> {
    let roots = match get(records, 1)? {
        Record::List(ids) => ids.as_slice(),
        _ => &[1][..],
    };
    let mut stack = Vec::new();
    let mut remaining = 100_000usize;
    let mut assembly = Assembly::default();
    let mut reached = HashSet::new();
    for &root in roots.iter().rev() {
        remaining = remaining.checked_sub(1).ok_or(Limit)?;
        stack.push((root, Placement::STILL, Vec::new()));
    }
    while let Some((id, placement, path)) = stack.pop() {
        reached.insert(id);
        match *get(records, id)? {
            Record::Body { .. } => assembly.leaves.push(ParasolidOccurrence {
                body: id,
                path,
                placement,
            }),
            Record::Assembly(mut child) => {
                let mut seen = HashSet::new();
                let start = stack.len();
                if child == 0 {
                    return Err(Reference(id));
                }
                while child != 0 {
                    if !seen.insert(child) || path.contains(&child) {
                        return Err(Cycle(child));
                    }
                    remaining = remaining.checked_sub(1).ok_or(Limit)?;
                    if path.len() >= super::MAX_DEPTH {
                        return Err(Limit);
                    }
                    let Record::Instance {
                        parent,
                        part,
                        transform,
                        next,
                    } = *get(records, child)?
                    else {
                        return Err(Reference(child));
                    };
                    if parent != id {
                        return Err(Reference(parent));
                    }
                    let local = if transform == 0 {
                        Placement::STILL
                    } else {
                        let Record::Transform(p) = *get(records, transform)? else {
                            return Err(Reference(transform));
                        };
                        p
                    };
                    let world = Placement::new(local.then(placement).map())
                        .map_err(|_| ParasolidReadError::Placement)?;
                    assembly.instances.insert(
                        child,
                        ParasolidInstance {
                            parent,
                            part,
                            placement: local,
                        },
                    );
                    let mut chain = path.clone();
                    chain.push(child);
                    stack.push((part, world, chain));
                    child = next;
                }
                stack[start..].reverse();
            }
            _ => return Err(Reference(id)),
        }
    }
    for (&id, node) in records {
        if matches!(node, Record::Instance { .. }) && !assembly.instances.contains_key(&id) {
            return Err(Reference(id));
        }
        if matches!(node, Record::Assembly(_) | Record::Body { .. }) && !reached.contains(&id) {
            return Err(Reference(id));
        }
    }
    if assembly.leaves.is_empty() {
        return Err(Reference(1));
    }
    Ok(assembly)
}

/// Reads XT or neutral XB and reports unsupported bodies without publishing partial solids
///
/// Check the omission lists and each body's repairs before using the model as a complete assembly
pub fn read_parasolid(bytes: &[u8]) -> Result<ParasolidModel> {
    let budget = feruscad_kernel::Budget {
        triangles: Some(2_000_000),
        ..Default::default()
    };
    budget.run(|| import(bytes)).map_err(|_| Limit)?
}

fn import(bytes: &[u8]) -> Result<ParasolidModel> {
    let (schema, records) = records::parse(bytes)?;
    let Assembly { instances, leaves } = assembly(&records)?;
    let mut tags = attributes(&records);
    let mut missing = Vec::new();
    let mut bodies = Vec::new();
    let mut accepted = HashSet::new();
    let mut budget = body::Budget::default();
    let topology = body::index(&records)?;
    for (&id, node) in &records {
        if let Record::Body {
            solid,
            region,
            edge,
        } = *node
        {
            let own = topology.get(&id).ok_or(Reference(id))?;
            let result = if solid {
                body::build(&records, id, region, edge, own, &mut budget)
            } else {
                Err(ParasolidReadError::NonSolid)
            };
            match result {
                Ok((solid, faces, repair)) => {
                    accepted.insert(id);
                    bodies.push(tags.body(id, solid, faces, repair));
                }
                Err(reason @ (Cycle(_) | Limit)) => return Err(reason),
                Err(reason) => missing.push(ParasolidMissing {
                    id,
                    faces: own.faces.iter().copied().collect(),
                    reason,
                }),
            }
        }
    }
    let (occurrences, missing_occurrences) =
        leaves.into_iter().partition(|p| accepted.contains(&p.body));
    tags.missing_colors.extend(tags.colors.into_keys());
    Ok(ParasolidModel {
        bodies,
        instances,
        occurrences,
        names: tags.names,
        report: ParasolidReadReport {
            schema,
            missing,
            missing_occurrences,
            missing_names: tags.missing_names.into_iter().collect(),
            missing_colors: tags.missing_colors.into_iter().collect(),
        },
    })
}
