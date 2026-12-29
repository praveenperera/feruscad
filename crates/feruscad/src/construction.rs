//! Drill definitions and the direct edits that depend on them

use std::f64::consts::PI;
use std::sync::Arc;

pub use feruscad_files::parametric::Origin;

use feruscad_kernel::{
    FaceNumber, Id, ORIGIN, Plane, Surface, Triangle, V2, V3, check_budget, closest_on_triangle,
};
use feruscad_units::{Angle, Length, Volume};

use crate::digest::{Digest, Digested, Digester};
use crate::fault::InStep;
use crate::parametric::ScopeTag;
use crate::{
    Axis, Design, Direction, Drill, EdgeFinish, Faces, Fault, FaultCode, Feature, FeatureKind,
    Point3, Result, Solid, Verified, features,
};
use crate::{OpaqueOperation, OperationKind};

// the kernel treats planes within this distance in mm as coincident
const PLANE_GAP: f64 = 1e-6;
// two independently faceted walls can each be 0.01 mm off the true wall
const FACET_GAP: f64 = 0.02;

/// A drill's identity within its construction chain, kept across resize and rebuild
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FeatureId(Digest);

/// The identity of the evaluated definition, including recorded intent
///
/// This identifies a definition, never permission to export it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DefinitionId(Digest);

/// How the drill ends when the material changes
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DepthPolicy {
    /// Cut through all material on the axis
    Through,
    /// Stop at this distance from the mouth
    Blind(Length),
}

/// The widening at the drill entrance
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DrillHead {
    /// A straight hole
    Plain,
    /// A flat seat
    Counterbore {
        /// Outer radius
        radius: Length,
        /// Distance down to the seat
        depth: Length,
    },
    /// A conical seat
    Countersink {
        /// Radius at the mouth
        radius: Length,
        /// Full included angle
        angle: Angle,
    },
}

/// What happened to a reference during an edit
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceChange {
    /// The same drill still defines the hole
    Preserved(FeatureId),
    /// A different feature took its place
    Replaced,
    /// More than one output took its place
    Split,
    /// Several sources now share one output
    Merged,
    /// No output remains
    Removed,
    /// No unique replayable instruction is known
    Unresolved,
}

/// A direct edit with its selection and arguments. Stored edits identify selections by digest
#[derive(Clone, Debug)]
pub enum DirectEdit<F = Faces, T = Feature> {
    /// Faces and their outward displacement
    Push(F, Length),
    /// Feature and translation
    Move(T, Point3),
    /// Feature and new radius
    Resize(T, Length),
    /// Feature and new finish
    ChangeEdge(T, EdgeFinish),
}

impl<F, T> DirectEdit<F, T> {
    /// The name used in diagnostics and fixed CAD steps
    pub fn operation(&self) -> &'static str {
        self.kind().name()
    }

    pub(crate) fn kind(&self) -> OperationKind {
        match self {
            Self::Push(..) => OperationKind::PushFaces,
            Self::Move(..) => OperationKind::MoveFeature,
            Self::Resize(..) => OperationKind::ResizeFeature,
            Self::ChangeEdge(..) => OperationKind::ChangeEdge,
        }
    }
}

/// A successful direct edit that needs its evaluated surface for further work
#[derive(Clone, Debug)]
pub struct OpaqueEdit {
    /// Construction before the edit, without retaining the input mesh
    pub parent: ConstructionNode,
    /// The geometry on which the faces were selected
    pub parent_geometry: Digest,
    /// The selected triangle numbers by digest and the requested change
    pub edit: DirectEdit<Digest, Digest>,
    /// Why rebuilding through this step is unavailable
    pub reason: &'static str,
    pub(crate) depth: usize,
}

impl OpaqueEdit {
    pub(crate) fn new(before: &Solid, edit: DirectEdit, reason: &'static str) -> Self {
        let selection = |triangles: &[Triangle]| {
            let mut d = Digester::default();
            d.count(triangles.len());
            for t in triangles {
                d.count(t.row());
            }
            d.end()
        };
        let edit = match edit {
            DirectEdit::Push(f, distance) => DirectEdit::Push(
                selection(f.0.triangles_on(before.kernel()).expect("successful push")),
                distance,
            ),
            DirectEdit::Move(f, by) => DirectEdit::Move(selection(f.kernel().triangles()), by),
            DirectEdit::Resize(f, r) => DirectEdit::Resize(selection(f.kernel().triangles()), r),
            DirectEdit::ChangeEdge(f, finish) => {
                DirectEdit::ChangeEdge(selection(f.kernel().triangles()), finish)
            }
        };
        let parent = before.construction().bounded(|| before.definition_id());
        let depth = parent.depth() + 1;
        Self {
            parent,
            parent_geometry: before.mesh_digest(),
            edit,
            reason,
            depth,
        }
    }
}

/// Stock made by [`Solid::block`], before any cuts
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockRecord {
    /// Width, depth and height
    pub size: Point3,
    /// The point that stays fixed as the thickness changes
    pub center: Point3,
}

impl BlockRecord {
    fn accepts(&self, drill: Drill) -> bool {
        let way = drill.axis.direction;
        let start = self.center.z - self.size.z * (way.z() / 2.0);
        let anywhere = drill.depth == DepthPolicy::Through && drill.head == DrillHead::Plain;
        (way == Direction::Z || way == -Direction::Z)
            && (anywhere || (drill.axis.through.z - start).in_mm().abs() <= PLANE_GAP)
    }
}

/// The SDK operations recorded above the original stock
#[derive(Clone, Debug)]
pub enum ConstructionNode {
    /// Starting geometry with its existing CAD history
    Base,
    /// Stock read from a CAD or mesh file
    Imported,
    /// Stock evaluated from source, with the parameter digest when recorded
    SourceRequired(OperationKind, Option<Digest>),
    /// One or more evaluated inputs, without their meshes
    Operation(Arc<OpaqueOperation>),
    /// Earlier steps compacted at the opaque edit limit, identified by their definition
    Checkpoint(DefinitionId),
    /// A block that can be rebuilt from its sizes
    Block(Arc<BlockRecord>),
    /// A drill that can be applied to its parent again
    Replayable(Arc<DrillRecord>),
    /// A dependent edit whose effect cannot be regenerated safely
    Opaque(Arc<OpaqueEdit>),
}

impl ConstructionNode {
    /// The preceding step, including across an opaque edit
    pub fn parent(&self) -> Option<&Self> {
        match self {
            Self::Base
            | Self::Imported
            | Self::SourceRequired(..)
            | Self::Block(_)
            | Self::Checkpoint(_) => None,
            Self::Replayable(record) => Some(&record.parent),
            Self::Opaque(record) => Some(&record.parent),
            Self::Operation(op) => Some(&op.parents[0].construction),
        }
    }

    /// How this step carries its drill reference forward
    pub fn reference(&self) -> Option<ReferenceChange> {
        match self {
            Self::Base | Self::Imported | Self::SourceRequired(..) | Self::Block(_) => None,
            Self::Replayable(record) => Some(ReferenceChange::Preserved(record.id)),
            Self::Operation(op) => Some(match op.operation {
                OperationKind::Split | OperationKind::Lap | OperationKind::Inlay => {
                    ReferenceChange::Split
                }
                OperationKind::Join | OperationKind::VoxelJoin => ReferenceChange::Merged,
                _ => ReferenceChange::Unresolved,
            }),
            Self::Opaque(_) | Self::Checkpoint(_) => Some(ReferenceChange::Unresolved),
        }
    }

    fn drill(&self) -> Option<&DrillRecord> {
        match self {
            Self::Replayable(record) => Some(record.as_ref()),
            _ => None,
        }
    }

    pub(crate) fn drills(&self) -> impl Iterator<Item = &DrillRecord> {
        std::iter::successors(self.drill(), |record| record.parent.drill())
    }

    fn detach_parent(&mut self, pending: &mut Vec<Self>) -> Option<Self> {
        let parent = match self {
            Self::Replayable(record) => &mut Arc::get_mut(record)?.parent,
            Self::Opaque(record) => &mut Arc::get_mut(record)?.parent,
            Self::Operation(op) => {
                let parents = &mut Arc::get_mut(op)?.parents;
                if parents.is_empty() {
                    return None;
                }
                pending.extend(parents.drain(1..).map(|p| p.construction));
                &mut parents[0].construction
            }
            _ => return None,
        };
        if matches!(parent, Self::Base) {
            return None;
        }
        Some(std::mem::replace(parent, Self::Base))
    }
}

impl Drop for ConstructionNode {
    fn drop(&mut self) {
        // detach one uniquely owned link at a time and leave shared prefixes intact
        let mut pending = Vec::new();
        let mut next = self.detach_parent(&mut pending);
        while let Some(mut step) = next {
            next = step.detach_parent(&mut pending).or_else(|| pending.pop());
        }
    }
}

/// One drill, with a persistent identity and the definition it depends on
#[derive(Clone, Debug)]
pub struct DrillRecord {
    /// Its identity before and after replay
    pub id: FeatureId,
    /// How the instruction was obtained
    pub origin: Origin,
    /// The mouth (any point on the axis for a plain through drill) and direction into the stock
    pub axis: Axis,
    /// The radius below the head
    pub radius: Length,
    /// The requested depth, independent of the observed exit
    pub depth: DepthPolicy,
    /// The requested seat
    pub head: DrillHead,
    pub(crate) tool: feruscad_kernel::DrillTool,
    pub(crate) room: feruscad_kernel::Bounds,
    pub(crate) clear_approach: bool,
    parent: ConstructionNode,
    stock_geometry: Digest,
    // exact shaft numbers in this evaluation, independent of the construction ID
    shaft_faces: Vec<FaceNumber>,
}

/// Whether the cylinder the drill sweeps in front of its mouth is clear of the parent solid
fn approach_is_clear(
    solid: &feruscad_kernel::Solid,
    mouth: Plane,
    tool: &feruscad_kernel::DrillTool,
    drill: Drill,
) -> bool {
    let origin = mouth.origin();
    let normal = mouth.normal().vector();
    let head_radius = match drill.head {
        DrillHead::Plain => 0.0,
        DrillHead::Counterbore { radius, .. } | DrillHead::Countersink { radius, .. } => {
            radius.in_mm()
        }
    };
    let radius = tool
        .rods
        .iter()
        .fold(drill.radius.in_mm().max(head_radius), |r, rod| {
            r.max(rod.start_radius).max(rod.end_radius)
        });
    let limit = radius + PLANE_GAP;
    let limit_sq = limit * limit;

    for tri in solid.places() {
        let depths = tri.map(|p| (p - origin).dot(normal));
        if depths.iter().all(|&d| d >= -PLANE_GAP) {
            continue;
        }
        // clip the triangle to the half-space in front of the mouth (`along <= -PLANE_GAP`)
        let mut poly = [V2 { x: 0.0, y: 0.0 }; 4];
        let mut len = 0;
        for i in 0..3 {
            let j = (i + 1) % 3;
            let (p0, d0) = (tri[i], depths[i]);
            let (p1, d1) = (tri[j], depths[j]);
            let in0 = d0 <= -PLANE_GAP;
            let in1 = d1 <= -PLANE_GAP;
            if in0 {
                poly[len] = mouth.to_local(p0);
                len += 1;
            }
            if in0 != in1 {
                let t = (-PLANE_GAP - d0) / (d1 - d0);
                poly[len] = mouth.to_local(p0 + (p1 - p0) * t);
                len += 1;
            }
        }
        if polygon_hits_origin_disk(&poly[..len], limit_sq) {
            return false;
        }
    }
    true
}

fn polygon_hits_origin_disk(poly: &[V2], limit_sq: f64) -> bool {
    if poly.is_empty() {
        return false;
    }
    if poly.len() == 1 {
        return poly[0].x * poly[0].x + poly[0].y * poly[0].y <= limit_sq;
    }
    let mut pos = false;
    let mut neg = false;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let seg_sq = dx * dx + dy * dy;
        let dist_sq = if seg_sq == 0.0 {
            a.x * a.x + a.y * a.y
        } else {
            let t = (-(a.x * dx + a.y * dy) / seg_sq).clamp(0.0, 1.0);
            let px = a.x + dx * t;
            let py = a.y + dy * t;
            px * px + py * py
        };
        if dist_sq <= limit_sq {
            return true;
        }
        // signed cross product of edge (b - a) with (-a)
        let cross = dx * (-a.y) - dy * (-a.x);
        if cross > 0.0 {
            pos = true;
        } else if cross < 0.0 {
            neg = true;
        }
    }
    poly.len() >= 3 && pos != neg
}

impl Drill {
    fn shaft(self) -> Surface {
        Surface::Cylinder {
            axis: self.axis.into(),
            radius: self.radius.in_mm(),
            hollow: true,
        }
    }
}

impl DrillRecord {
    pub(crate) fn new(
        parent: &Solid,
        drill: Drill,
        tool: feruscad_kernel::DrillTool,
        made: &feruscad_kernel::Solid,
        id: Option<FeatureId>,
    ) -> Self {
        let previous = parent.construction().drill();
        let stock_geometry = previous.map_or_else(|| parent.mesh_digest(), |p| p.stock_geometry);
        let id = id.unwrap_or_else(|| {
            let mut key = Digester::default();
            key.text("feruscad drill 1");
            // a new local key comes from the owner and axis, never from the feature search order
            let owner = std::iter::successors(Some(parent.construction()), |step| step.parent())
                .find_map(|step| match step {
                    ConstructionNode::Replayable(record) => Some(record.id.0),
                    ConstructionNode::Checkpoint(id) => Some(id.0),
                    _ => None,
                });
            if let Some(owner) = owner {
                key.text(&owner.to_string());
            }
            drill.axis.digest_into(&mut key);
            FeatureId(key.end())
        });
        Self {
            id,
            origin: Origin::Authored,
            axis: drill.axis,
            radius: drill.radius,
            depth: drill.depth,
            head: drill.head,
            clear_approach: approach_is_clear(parent.kernel(), tool.mouth, &tool, drill),
            room: parent.kernel().bounds(),
            tool,
            parent: parent.construction().clone(),
            stock_geometry,
            // the initial Boolean appends the cutter's faces after the stock
            shaft_faces: (parent.kernel().face_count()..made.face_count())
                .map(FaceNumber::new)
                .filter(|&face| {
                    made.surface(face)
                        .is_some_and(|s| drill.shaft().is_flush_with(s))
                })
                .collect(),
        }
    }

    fn drill(&self) -> Drill {
        Drill {
            axis: self.axis,
            radius: self.radius,
            depth: self.depth,
            head: self.head,
        }
    }

    fn outer_radius(&self) -> f64 {
        match self.head {
            DrillHead::Plain => self.radius,
            DrillHead::Counterbore { radius, .. } | DrillHead::Countersink { radius, .. } => radius,
        }
        .in_mm()
    }

    // distance between infinite axes is a lower bound even for blind tools
    fn clears(&self, other: &Self, radius: Length) -> bool {
        let delta = V3::from(other.axis.through - self.axis.through);
        let a = self.axis.direction.0.vector();
        let b = other.axis.direction.0.vector();
        let normal = a.cross(b);
        let distance = if a == b || a == -b {
            delta.cross(a).len()
        } else if normal.len() > 1e-9 {
            delta.dot(normal).abs() / normal.len()
        } else {
            return false;
        };
        distance > self.outer_radius().max(radius.in_mm()) + other.outer_radius() + FACET_GAP
    }
}

impl Solid {
    fn drilled_plate(&self) -> Result<BlockRecord> {
        let ConstructionNode::Block(block) = self.stock().construction() else {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "rebuild",
                "the stock is not a block",
            ));
        };
        Ok(**block)
    }

    /// Rebuilds a block about its center and repeats its vertical drills from the new faces
    ///
    /// Refuses named faces, a different base, an intervening direct edit or a drill without a
    /// known attachment
    pub fn with_plate_thickness(&self, thickness: Length) -> Result<Self> {
        if !self.kernel().face_names().is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "rebuild",
                "a thickness change cannot preserve face names",
            ));
        }
        if self.recipe().tag() != ScopeTag::Literal {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "rebuild",
                "parameters give the sizes of this plate, and a new thickness would cut them off",
            )
            .hint("build it again with another value of the parameter"));
        }
        let drills: Vec<_> = self.construction().drills().collect();
        if drills.is_empty() {
            return Err(Fault::new(
                FaultCode::BadOptions,
                "rebuild",
                "no replayable drill on this stock",
            ));
        }
        let block = self.drilled_plate()?;
        let BlockRecord { size, center } = block;
        let mut plate = Self::block(size.x, size.y, thickness, center)?;
        for record in drills.into_iter().rev() {
            let mut drill = record.drill();
            let way = drill.axis.direction;
            if !block.accepts(drill) {
                return Err(Fault::new(
                    FaultCode::BadPlace,
                    "rebuild",
                    "the drill must enter a horizontal face at a right angle",
                ));
            }
            drill.axis.through.z = center.z - thickness * (way.z() / 2.0);
            plate = plate.drill_with_id(drill, Some(record.id))?;
        }
        Ok(plate)
    }

    /// Nominal volume of a block with one complete straight vertical bore, before tessellation
    ///
    /// Returns none for a head, an open side or another construction. [`Solid::volume`] measures
    /// the facets that print
    pub fn exact_drilled_volume(&self) -> Option<Volume> {
        let mut drills = self.construction().drills();
        let record = drills.next()?;
        let block = self.drilled_plate().ok()?;
        let BlockRecord { size, center } = block;
        let offset = record.axis.through - center;
        let r = record.radius.in_mm();
        if drills.next().is_some()
            || record.head != DrillHead::Plain
            || !block.accepts(record.drill())
            || offset.x.in_mm().abs() + r > size.x.in_mm() / 2.0
            || offset.y.in_mm().abs() + r > size.y.in_mm() / 2.0
        {
            return None;
        }
        let h = size.z.in_mm();
        let depth = match record.depth {
            DepthPolicy::Through => h,
            DepthPolicy::Blind(d) => d.in_mm().min(h),
        };
        Some(Volume::mm3(
            size.x.in_mm() * size.y.in_mm() * h - PI * r * r * depth,
        ))
    }
}

fn same_hole(a: &Feature, b: &Feature) -> bool {
    let FeatureKind::Hole {
        radius,
        depth,
        mouth,
        floor,
    } = a.kind()
    else {
        return false;
    };
    let FeatureKind::Hole {
        radius: r,
        depth: h,
        mouth: start,
        floor: end,
    } = b.kind()
    else {
        return false;
    };
    a.axis() == b.axis()
        && a.at().distance_to(b.at()).in_mm() <= PLANE_GAP
        && (radius - r).in_mm().abs() <= PLANE_GAP
        && (depth - h).in_mm().abs() <= PLANE_GAP
        && mouth == start
        && floor == end
}

impl Solid {
    // a face number belongs to the tool that introduced it, even when later cuts split it
    fn source(&self, feature: &Feature) -> Option<&DrillRecord> {
        let FeatureKind::Hole { radius, .. } = feature.kind() else {
            return None;
        };
        let faces = self.kernel().face_numbers();
        let selected = feature.kernel().triangles();
        let shaft = |face| matches!(self.kernel().surface(face), Some(Surface::Cylinder { radius: r, hollow: true, .. }) if (r - radius.in_mm()).abs() <= PLANE_GAP);
        let wall = selected.iter().map(|&t| faces[t]).find(|&f| shaft(f))?;
        let record = self
            .construction()
            .drills()
            .find(|d| d.shaft_faces.contains(&wall))?;
        if (record.radius - radius).in_mm().abs() > PLANE_GAP {
            return None;
        }
        // the entire shaft must belong to this selection, and vice versa
        for t in faces.ids() {
            let f = faces[t];
            if shaft(f) && (record.shaft_faces.contains(&f) != selected.binary_search(&t).is_ok()) {
                return None;
            }
        }
        Some(record)
    }
}

// bound a local comparison by the cylinder swept by both tools, with one
// facet margin. Extending it along the entire axis includes sloping entrances
// and exits without including a disjoint drill in a corner of a square box
#[derive(Clone, Copy)]
enum Region {
    Whole,
    Drill {
        origin: V3,
        direction: V3,
        reach: f64,
    },
}

impl Region {
    fn contains(self, p: V3) -> bool {
        match self {
            Self::Whole => true,
            Self::Drill {
                origin,
                direction,
                reach,
            } => (p - origin).cross(direction).len() <= reach,
        }
    }

    fn touches(self, triangle: [V3; 3]) -> bool {
        let Self::Drill {
            origin,
            direction,
            reach,
        } = self
        else {
            return true;
        };
        // a broad face can span the axis without a single vertex near it
        let projected = triangle.map(|p| (p - origin).cross(direction));
        closest_on_triangle(ORIGIN, projected).len() <= reach
    }
}

// keep face numbers and samples tied to the same evaluation
struct LiveFaces<'s> {
    solid: &'s Solid,
    faces: Vec<(FaceNumber, Surface)>,
}

impl<'s> LiveFaces<'s> {
    // face tables retain removed faces. Only a surface that still carries triangles
    // can disprove a replay or identify a shaft
    fn new(solid: &'s Solid, region: Region) -> Self {
        let mut seen = vec![false; solid.kernel().face_count()];
        let mut faces = Vec::new();
        for (t, &face) in solid.kernel().face_numbers().iter().enumerate() {
            if !seen[face.index()]
                && (matches!(region, Region::Whole)
                    || region.touches(solid.kernel().triangle(Triangle::new(t))))
            {
                seen[face.index()] = true;
                if let Some(surface) = solid.kernel().surface(face) {
                    faces.push((face, surface));
                }
            }
        }
        Self { solid, faces }
    }

    // a groove can be too small for hole recognition, but its cylinder is still
    // a distinct analytic surface. Compare supports independently of tessellation
    fn covers(&self, other: &Self, region: Region) -> Result<bool> {
        for &(_, surface) in &other.faces {
            check_budget().step("resize")?;
            // imported and free walls have no analytic equation. Their samples
            // still participate in the two distance checks below
            if matches!(surface, Surface::Free | Surface::Unknown { .. }) {
                continue;
            }
            if !self
                .faces
                .iter()
                .any(|&(_, candidate)| candidate.is_flush_with(surface))
            {
                return Ok(false);
            }
        }
        let near = self.solid.kernel().nearby();
        let mesh = other.solid.kernel();
        let centers = mesh.places().map(|[a, b, c]| (a + b + c) * (1. / 3.));
        let samples = mesh.points().iter().copied().chain(centers);
        for (i, p) in samples.enumerate() {
            if i % 256 == 0 {
                check_budget().step("resize")?;
            }
            if region.contains(p) && p.distance_to(near.nearest(p)) > FACET_GAP {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn agrees_with(&self, other: &Self, region: Region) -> Result<bool> {
        if matches!(region, Region::Whole) {
            let (a, b) = (self.solid.bounds(), other.solid.bounds());
            if a.low().distance_to(b.low()).in_mm() > PLANE_GAP
                || a.high().distance_to(b.high()).in_mm() > PLANE_GAP
            {
                return Ok(false);
            }
        }
        if !self.covers(other, region)? || !other.covers(self, region)? {
            return Ok(false);
        }
        let mut holes = self.solid.find_features(&features().holes())?;
        let inside = |hole: &Feature| region.contains(hole.at().into());
        holes.retain(inside);
        if holes.is_empty() {
            return Ok(false);
        }
        for hole in other
            .solid
            .find_features(&features().holes())?
            .into_iter()
            .filter(inside)
        {
            check_budget().step("resize")?;
            let Some(index) = holes.iter().position(|other| same_hole(&hole, other)) else {
                return Ok(false);
            };
            holes.swap_remove(index);
        }
        Ok(holes.is_empty())
    }

    // a direct edit on a curved wall can redrill the shaft under new numbers.
    // Bind to the edited solid, never to face numbers from a temporary replay
    fn rebind(&self, before: &Solid, replay: &Solid) -> Result<Option<Arc<DrillRecord>>> {
        let mut visible = vec![false; before.kernel().face_count()];
        for &face in before.kernel().face_numbers().iter() {
            visible[face.index()] = true;
        }
        let mut assigned = vec![false; self.faces.len()];
        let mut previous = None;
        let replacements: std::collections::HashMap<_, _> =
            replay.construction().drills().map(|r| (r.id, r)).collect();
        let drills: Vec<_> = before.construction().drills().collect();
        for record in drills.into_iter().rev() {
            check_budget().step("resize")?;
            let mut next = replacements
                .get(&record.id)
                .copied()
                .unwrap_or(record)
                .clone();
            next.parent = previous.map_or_else(
                || before.stock().construction().clone(),
                ConstructionNode::Replayable,
            );
            // a later cut may have removed the entire shaft of this drill
            next.shaft_faces.clear();
            if record.shaft_faces.iter().any(|face| visible[face.index()]) {
                let wall = next.drill().shaft();
                for (i, &(face, surface)) in self.faces.iter().enumerate() {
                    if wall.is_flush_with(surface) {
                        if assigned[i] {
                            return Ok(None);
                        }
                        assigned[i] = true;
                        next.shaft_faces.push(face);
                    }
                }
                if next.shaft_faces.is_empty() {
                    return Ok(None);
                }
            }
            previous = Some(Arc::new(next));
        }
        Ok(previous)
    }
}

impl Solid {
    pub(crate) fn resized_drill(
        &self,
        feature: &Feature,
        radius: Length,
        made: &Self,
    ) -> Result<Option<Self>> {
        let Some(source) = self.source(feature) else {
            return Ok(None);
        };
        let live = LiveFaces::new(made, Region::Whole);
        let replay = if self
            .construction()
            .drills()
            .all(|d| d.id == source.id || source.clears(d, radius))
        {
            let mut drill = source.drill();
            drill.radius = radius;
            let traced = self.stock().drill_with_id(drill, Some(source.id))?;
            let region = Region::Drill {
                origin: source.axis.through.into(),
                direction: source.axis.direction.0.vector(),
                reach: source.outer_radius().max(radius.in_mm()) + FACET_GAP,
            };
            // stock can contain a void that the original drill covered
            if !LiveFaces::new(made, region)
                .agrees_with(&LiveFaces::new(&traced, region), region)?
            {
                return Ok(None);
            }
            traced
        } else {
            let drills: Vec<_> = self.construction().drills().collect();
            let mut rebuilt = self.stock().clone();
            for record in drills.into_iter().rev() {
                let mut drill = record.drill();
                if record.id == source.id {
                    drill.radius = radius;
                }
                rebuilt = rebuilt.drill_with_id(drill, Some(record.id))?;
            }
            if !live.agrees_with(&LiveFaces::new(&rebuilt, Region::Whole), Region::Whole)? {
                return Ok(None);
            }
            rebuilt
        };
        Ok(live.rebind(self, &replay)?.map(|node| {
            self.drilled(made.0.clone(), node)
                .with_recipe(made.recipe().clone())
        }))
    }

    /// The definition of this stock and its recorded construction
    pub fn definition_id(&self) -> DefinitionId {
        *self.ids().definition.get_or_init(|| {
            let mut d = Digester::default();
            d.text("feruscad solid definition 4");
            self.mesh_digest().digest_into(&mut d);
            self.construction().digest_into(&mut d);
            let names = self.kernel().named_triangles();
            d.count(names.len());
            for (name, triangles) in names {
                // the feature alone can contain words such as "end" or "side"
                d.text(name.feature_name());
                d.text(&name.to_string());
                d.count(triangles.len());
                for t in triangles {
                    d.count(t.row());
                }
            }
            DefinitionId(d.end())
        })
    }
}

impl Digested for ConstructionNode {
    fn digest_into(&self, d: &mut Digester) {
        let mut step = self;
        loop {
            match step {
                Self::Imported => {
                    d.text("import");
                    break;
                }
                Self::SourceRequired(kind, parameters) => {
                    d.text("source");
                    d.text(kind.name());
                    parameters.digest_into(d);
                    break;
                }
                Self::Operation(op) => {
                    d.text("operation");
                    d.text(op.operation.name());
                    op.arguments.digest_into(d);
                    d.count(op.parents.len());
                    for p in &op.parents {
                        p.geometry.digest_into(d);
                        p.definition.0.digest_into(d);
                    }
                    break;
                }
                Self::Base => {
                    d.text("base");
                    break;
                }
                Self::Block(block) => {
                    d.text("block");
                    d.all(&[&block.size, &block.center]);
                    break;
                }
                Self::Replayable(record) => {
                    d.text("drill");
                    d.text(&record.id.0.to_string());
                    d.text(record.origin.as_str());
                    d.all(&[&record.axis, &record.radius]);
                    match record.depth {
                        DepthPolicy::Through => d.text("through"),
                        DepthPolicy::Blind(depth) => {
                            d.text("blind");
                            depth.digest_into(d);
                        }
                    }
                    match record.head {
                        DrillHead::Plain => d.text("plain"),
                        DrillHead::Counterbore { radius, depth } => {
                            d.text("counterbore");
                            d.all(&[&radius, &depth]);
                        }
                        DrillHead::Countersink { radius, angle } => {
                            d.text("countersink");
                            d.all(&[&radius, &angle]);
                        }
                    }
                    if !matches!(record.parent, Self::Replayable(_)) {
                        d.text(&record.stock_geometry.to_string());
                    }
                    step = &record.parent;
                }
                Self::Opaque(record) => {
                    d.text(record.edit.operation());
                    d.text(&record.parent_geometry.to_string());
                    let selection = match &record.edit {
                        DirectEdit::Push(selection, distance)
                        | DirectEdit::Resize(selection, distance) => {
                            distance.digest_into(d);
                            selection
                        }
                        DirectEdit::Move(selection, by) => {
                            by.digest_into(d);
                            selection
                        }
                        DirectEdit::ChangeEdge(selection, finish) => {
                            match finish {
                                EdgeFinish::Sharp => d.text("sharp"),
                                EdgeFinish::Round(r) => {
                                    d.text("round");
                                    r.digest_into(d);
                                }
                                EdgeFinish::Chamfer(width) => {
                                    d.text("chamfer");
                                    width.digest_into(d);
                                }
                            }
                            selection
                        }
                    };
                    d.text(&selection.to_string());
                    step = &record.parent;
                }
                Self::Checkpoint(id) => {
                    d.text("checkpoint");
                    d.text(&id.0.to_string());
                    break;
                }
            }
        }
    }
}

impl Design {
    /// The legacy design inputs and each modeled body's recorded construction
    pub fn definition_id(&self) -> DefinitionId {
        let mut d = Digester::default();
        d.text("feruscad design definition 4");
        d.text(&self.digest().to_string());
        for input in self.inputs() {
            d.text(input.value().kind());
            input.is_default().digest_into(&mut d);
            match input.value() {
                crate::InputValue::Quantity(q) => {
                    d.number(q.value);
                    d.text(&q.dimension.stored_unit());
                }
                crate::InputValue::File(file) => d.bytes(&file.bytes().to_le_bytes()),
                _ => {}
            }
        }
        for part in self.parts() {
            let bodies = part.bodies();
            d.count(bodies.len());
            for body in bodies {
                d.text(&body.solid().definition_id().0.to_string());
            }
        }
        DefinitionId(d.end())
    }
}

impl Verified {
    /// The definition that was evaluated by this verification
    pub fn definition_id(&self) -> DefinitionId {
        self.design().definition_id()
    }
}

#[cfg(test)]
mod tests {
    use crate::{ConstructionNode, Direction, Point3, Solid, faces, mm};
    use std::sync::Arc;

    #[test]
    fn an_opaque_edit_releases_its_input_mesh() {
        let plate = Solid::block(mm(60.), mm(40.), mm(10.), Point3::ORIGIN).unwrap();
        let mesh = Arc::downgrade(&plate.0);
        let top = plate.find_face(&faces().facing(Direction::Z)).unwrap();
        let edited = plate.push_faces(&top, mm(1.)).unwrap();
        drop(plate);
        assert!(mesh.upgrade().is_none());
        assert_eq!(edited.bounds().size().z, mm(11.));
    }

    #[test]
    fn opaque_lineage_releases_both_drill_output_and_replay_stock() {
        let stock = Solid::block(mm(60.), mm(40.), mm(10.), Point3::ORIGIN).unwrap();
        let mesh = Arc::downgrade(&stock.0);
        let cut = stock
            .drill(crate::Drill::through(Point3::ORIGIN, Direction::Z, mm(2.)))
            .unwrap();
        let output = Arc::downgrade(&cut.0);
        let rounded = cut.simplified().unwrap();
        drop((stock, cut));
        assert!(mesh.upgrade().is_none());
        assert!(output.upgrade().is_none());
        assert!(matches!(
            rounded.construction().parent(),
            Some(ConstructionNode::Replayable(_))
        ));
    }

    #[test]
    fn even_an_uncompacted_chain_drops_on_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let s = Solid::block(mm(60.), mm(40.), mm(10.), Point3::ORIGIN).unwrap();
                let top = s.find_face(&faces().facing(Direction::Z)).unwrap();
                let pushed = s.push_faces(&top, mm(1.)).unwrap();
                let ConstructionNode::Opaque(edit) = pushed.construction() else {
                    panic!("expected a push")
                };
                // build the links directly to exercise destruction independently of compaction
                let mut node = ConstructionNode::Base;
                for _ in 0..100_000 {
                    let mut next = edit.as_ref().clone();
                    next.parent = node;
                    node = ConstructionNode::Opaque(Arc::new(next));
                }
                let weak = match &node {
                    ConstructionNode::Opaque(head) => Arc::downgrade(head),
                    _ => unreachable!(),
                };
                drop(node);
                assert!(weak.upgrade().is_none());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
