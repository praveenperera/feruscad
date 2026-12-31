//! Builds the solids of a parametric model from its sizes of now

#[path = "incremental.rs"]
mod incremental;
pub use incremental::RebuildReport;

#[path = "pattern.rs"]
pub(super) mod pattern;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

use feruscad_kernel::{
    Affine, Assembly, AssemblyError, Bounds, ChamferSize, ChosenEdges, ConstraintStatus, Direction,
    Drawing, DrillHead, DrillOptions, DrillRod, DrillTool, EdgeError, Face, FaceName,
    FaceNameError, FaceNameErrorKind, FeatureError, MateError, MateFailure, MateGeometry, MatePair,
    MateRule, Placement, Plane, PlaneName, PointId, SPECK, ShapeError, Solid, Surface, Tolerance,
    Triangle, V2, V3,
};
use feruscad_units::Dimension;
use thiserror::Error;

use super::assembly::{
    CouplingError, CouplingRule, EvaluatedCoupling, Expansion, NestedOccurrence, Occurrence,
    OccurrencePath, OccurrenceTarget, PlannedCoupling, Subassembly, SubassemblyError,
};
use super::feature::{
    Boolean, Depth, EdgeName, FirstWork, Operand, PlannedDrillHead, Support, Work,
};
use super::formula::{Parameters, Worked};
use super::frame::{FrameError, PlannedPlane};
use super::intent::{Check, Checker, Limit, Measurement, Status};
use super::sketch::SolvedPlan;
use super::{
    Formula, FormulaError, Key, NoDrawing, ParametricModel, PlannedBody, PlannedMate,
    PlannedMateRule, PlannedPart, PlannedSketch,
};
use crate::history::{Finish, FixedReason, History, Primitive, PrimitiveKind, Prism, corners_of};

/// Allow residuals from both solved poses, in mm for translation and unitless for rotation.
const RIGID_TOLERANCE: f64 = 1e-5;

/// How far a tool goes out of the part that it cuts through, in mm, so that no skin stays
const BEYOND: f64 = 1.0;

/// How far the facets of a drill are off its round wall at the standard tolerance, in mm
const ROUND: f64 = 0.01;

/// How far x of the part has to lean away from the normal of a face to be the x of its sketches
const LEANS: f64 = 1e-3;

/// How much a length in mm or an angle in degrees may miss its limit, which is only rounding
const MEASURED: f64 = 1e-6;

/// The share of its largest term that any formula may miss its limit by, which is only rounding
const ROUNDED: f64 = 1e-12;

/// Why a model cannot be built with its sizes of now. Nothing of it is there then
#[derive(Clone, Debug, PartialEq, Error)]
pub enum RebuildError {
    /// A nested placement or mechanical relation could not be resolved.
    #[error(transparent)]
    Assembly(#[from] SubassemblyError),
    /// The kernel rejected a mechanical construction.
    #[error("{of}: {why}")]
    Mechanical {
        /// The step.
        of: String,
        /// Kernel diagnostic.
        why: String,
    },
    /// A size without a value
    #[error("{of}: {why}")]
    Formula {
        /// What has the size
        of: String,
        /// What is wrong
        why: FormulaError,
    },
    /// A depth or a radius that is not above zero
    #[error("{of}: {size} is {amount} mm, and it has to be more than 0")]
    NoSize {
        /// The step
        of: String,
        /// Which size of it
        size: &'static str,
        /// What it is now
        amount: f64,
    },
    /// A sketch without a solution
    #[error("the sketch of {of}: {why}")]
    Sketch {
        /// The step
        of: String,
        /// What is wrong
        why: NoDrawing,
    },
    /// A face that a step, a mate or a requirement needs is not there any more
    #[error("{of} lost its face {why}")]
    LostFace {
        /// What needs it
        of: String,
        /// The face, and what became of it
        why: FaceNameError,
    },
    /// A sketch on a face that is not flat
    #[error("{of}: the face {face} is not flat")]
    NotFlat {
        /// The step
        of: String,
        /// The face
        face: FaceName,
    },
    /// A step that gives no sound solid
    #[error("{of}: {why}")]
    Shape {
        /// The step
        of: String,
        /// What is wrong
        why: ShapeError,
    },
    /// A sweep, hull or wall that the kernel could not make.
    #[error("{of}: {why}")]
    Operation {
        /// Owning step.
        of: String,
        /// The kernel diagnostic.
        why: String,
    },
    /// A drill that cannot enter or cut the stock.
    #[error("{of}: {why}")]
    Drill {
        /// The step
        of: String,
        /// Why the drill failed
        why: FeatureError,
    },
    /// A drill head that does not begin on the stock around the hole, so it would be cut short or lost
    #[error(
        "{of}: the stock does not reach the edge of the drill head at its mouth, so the head would be cut short or lost"
    )]
    LostHead {
        /// The step
        of: String,
    },
    /// A round or a chamfer that does not fit
    #[error("{of}: {why}")]
    Edge {
        /// The step
        of: String,
        /// What is wrong
        why: EdgeError,
    },
    /// Two faces that cannot be mated in this way
    #[error("{of}: {why}")]
    Mate {
        /// The mate
        of: Key,
        /// What is wrong
        why: String,
    },
    /// No places meet all mates
    #[error("the mates have no solution: {0}")]
    Unsolved(String),
}

/// A sketch as it is with the sizes of now
#[derive(Clone, Debug, PartialEq)]
pub struct SketchState {
    /// The step that has it
    pub feature: Key,
    /// Where it lies
    pub plane: Plane,
    /// Where its points are
    pub places: Vec<(Key, V2)>,
    /// In how many ways its points can still move. Above 0 the first guesses decide, and not only
    /// the rules
    pub freedom: usize,
    status: ConstraintStatus,
}

impl SketchState {
    pub(super) fn new(
        feature: Key,
        plane: Plane,
        places: Vec<(Key, V2)>,
        status: ConstraintStatus,
    ) -> Self {
        Self {
            feature,
            plane,
            places,
            freedom: status.freedom(),
            status,
        }
    }

    /// Local constraint status across all point groups at rebuild time
    pub fn status(&self) -> ConstraintStatus {
        self.status
    }
}

/// One rebuilt body as it is with the sizes of now
#[derive(Clone, Debug)]
pub struct RebuiltBody {
    /// Its name within its part
    pub name: Key,
    /// The solid. Its faces have the names of the steps that made them
    pub solid: Arc<Solid>,
    /// The steps with their sizes as numbers, for writers of other programs
    pub history: History,
    /// Its sketches in the order of the steps
    pub sketches: Vec<SketchState>,
    /// What there was after each step
    pub(crate) steps: Vec<Stage>,
    tools: BTreeMap<Key, RebuiltBody>,
}

fn stock_below(stock: &Solid, plane: Plane) -> bool {
    corners_of(stock.bounds())
        .into_iter()
        .all(|p| (p - plane.origin()).dot(plane.normal().vector()) <= 0.)
}

impl RebuiltBody {
    /// Independent chain consumed by a compound Boolean step
    pub fn tool(&self, step: &Key) -> Option<&Self> {
        self.tools.get(step)
    }

    /// The solid after step `index`, where `0` is the first feature and `1..` follow [`PlannedBody::then`]
    pub fn stage_solid(&self, index: usize) -> Option<&Arc<Solid>> {
        self.steps.get(index).map(|stage| &stage.solid)
    }

    pub(super) fn stock_below(&self, stage: usize, feature: &Key) -> bool {
        let Some(stock) = self.stage_solid(stage) else {
            return false;
        };
        let Some(sketch) = self.sketches.iter().find(|s| s.feature == *feature) else {
            return false;
        };
        stock_below(stock, sketch.plane)
    }

    /// The number of rebuilt stages (`1 + PlannedBody::then.len()`)
    pub fn stage_count(&self) -> usize {
        self.steps.len()
    }
}

/// A rebuilt part containing one or more independent rebuilt bodies in preserved order
#[derive(Clone, Debug)]
pub struct RebuiltPart {
    /// Its name
    pub name: Key,
    /// Resolved print placement, separate from the assembly
    pub print: Option<Placement>,
    first_body: RebuiltBody,
    extra_bodies: Vec<RebuiltBody>,
}

impl RebuiltPart {
    /// All rebuilt bodies in their preserved authored order, never merged
    pub fn bodies(&self) -> impl Iterator<Item = &RebuiltBody> {
        std::iter::once(&self.first_body).chain(&self.extra_bodies)
    }

    /// Number of bodies in the part (always at least 1)
    pub fn body_count(&self) -> usize {
        1 + self.extra_bodies.len()
    }

    /// Whether this part contains more than one body
    pub fn is_multi_body(&self) -> bool {
        !self.extra_bodies.is_empty()
    }

    /// The sole body when this part has exactly one body, or None for multi-body parts
    pub fn single_body(&self) -> Option<&RebuiltBody> {
        self.extra_bodies.is_empty().then_some(&self.first_body)
    }

    /// The named body, if present
    pub fn body(&self, name: &Key) -> Option<&RebuiltBody> {
        self.bodies().find(|own| own.name == *name)
    }

    /// Body names in their preserved authored order
    pub fn body_names(&self) -> impl Iterator<Item = &Key> {
        self.bodies().map(|own| &own.name)
    }

    /// Union of bounding boxes across all bodies without merging solids
    pub fn bounds(&self) -> Bounds {
        self.bodies()
            .fold(Bounds::NONE, |box_, body| box_.join(body.solid.bounds()))
    }

    /// Sum of volumes across all bodies without merging solids
    pub fn volume(&self) -> f64 {
        self.bodies().map(|body| body.solid.volume()).sum()
    }

    /// Checks body count, exact body names in order, and per-body geometry equivalence
    pub fn matches_bodies(&self, expected: &[(&str, &Solid)]) -> bool {
        self.body_count() == expected.len()
            && self.bodies().zip(expected).all(|(actual, &(name, solid))| {
                actual.name.as_str() == name && actual.matches_solid(solid)
            })
    }
}

/// A body after one of its steps
#[derive(Clone, Debug)]
pub(crate) struct Stage {
    pub(crate) solid: Arc<Solid>,
    pub(crate) history: History,
}

/// A part at its final place
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedPart {
    /// The name of the occurrence, or of the part in a model without any
    pub name: Key,
    /// The part, by its place in [`Rebuilt::parts`]
    pub part: usize,
    /// Where it goes
    pub place: Placement,
    /// In how many ways it can still move. Without mates it is held where it is
    pub freedom: usize,
}

/// A model with the solids for its sizes of now
#[derive(Clone, Debug)]
pub struct Rebuilt {
    model: ParametricModel,
    parts: Vec<RebuiltPart>,
    placed: Placements,
}

#[derive(Debug)]
struct Placements {
    flat: Vec<PlacedPart>,
    resolved: OnceLock<Result<ResolvedAssembly, RebuildError>>,
}

impl Placements {
    fn new(flat: Vec<PlacedPart>) -> Self {
        Self {
            flat,
            resolved: OnceLock::new(),
        }
    }

    fn iter(&self) -> std::slice::Iter<'_, PlacedPart> {
        self.flat.iter()
    }
}

impl Clone for Placements {
    fn clone(&self) -> Self {
        // Incremental rebuilds may reuse flat poses across different assembly plans.
        Self::new(self.flat.clone())
    }
}

/// A leaf instance after solving its local mates.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedOccurrence {
    /// Fully qualified instance name.
    pub path: OccurrencePath,
    /// Part definition.
    pub part: Key,
    /// Pose in the root frame.
    pub world: Placement,
    /// Solved pose in the immediate parent frame.
    pub local: Placement,
    /// Degrees of freedom in the local solve.
    pub freedom: usize,
}

/// Resolved leaves and instantiated mechanical rules.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedAssembly {
    /// Leaves in traversal order.
    pub occurrences: Vec<ResolvedOccurrence>,
    /// Each local rule appears once per instance.
    pub couplings: Vec<EvaluatedCoupling>,
}

struct Resolver<'a> {
    built: &'a Rebuilt,
    rows: BTreeMap<&'a Key, usize>,
    frames: Vec<Placement>,
    defs: BTreeMap<&'a Key, &'a Subassembly>,
    poses: BTreeMap<OccurrencePath, (Placement, Placement)>,
    result: ResolvedAssembly,
    budget: Expansion,
}

impl Rebuilt {
    /// Resolve against this build's parts, including after incremental reuse.
    pub fn resolved_assembly(&self) -> Result<&ResolvedAssembly, RebuildError> {
        self.placed
            .resolved
            .get_or_init(|| self.resolve_assembly())
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Flat and nested part instances in world coordinates.
    pub fn resolved_occurrences(&self) -> Result<&[ResolvedOccurrence], RebuildError> {
        Ok(&self.resolved_assembly()?.occurrences)
    }

    /// Root and local mechanical relations with evaluated coordinates.
    pub fn evaluated_couplings(&self) -> Result<&[EvaluatedCoupling], RebuildError> {
        Ok(&self.resolved_assembly()?.couplings)
    }

    fn resolve_assembly(&self) -> Result<ResolvedAssembly, RebuildError> {
        let model = self.model();
        let mut resolver = Resolver {
            built: self,
            rows: self
                .parts
                .iter()
                .enumerate()
                .map(|(i, p)| (&p.name, i))
                .collect(),
            frames: model.part_frames()?,
            defs: model.subassemblies().iter().map(|d| (&d.name, d)).collect(),
            poses: BTreeMap::new(),
            result: ResolvedAssembly::default(),
            budget: Expansion::default(),
        };
        if !model.occurrences().is_empty() || model.nested_occurrences().is_empty() {
            resolver.budget.add(self.placed().len())?;
            for (index, placed) in self.placed.iter().enumerate() {
                let start = model
                    .occurrences()
                    .get(index)
                    .map_or(placed.place, |o| resolver.frames[placed.part].then(o.place));
                resolver.leaf(&[], Placement::STILL, start, placed);
            }
        }
        resolver.scope(
            &[],
            Placement::STILL,
            model.nested_occurrences(),
            &[],
            model.couplings(),
        )?;
        Ok(resolver.result)
    }
}

impl Resolver<'_> {
    fn leaf(&mut self, prefix: &[Key], parent: Placement, start: Placement, placed: &PlacedPart) {
        let path = OccurrencePath::child(prefix, &placed.name);
        let world = placed.place.then(parent);
        self.poses.insert(path.clone(), (start.then(parent), world));
        self.result.occurrences.push(ResolvedOccurrence {
            path,
            part: self.built.parts[placed.part].name.clone(),
            world,
            local: placed.place,
            freedom: placed.freedom,
        });
    }

    fn scope(
        &mut self,
        prefix: &[Key],
        parent: Placement,
        children: &[NestedOccurrence],
        mates: &[PlannedMate],
        rules: &[PlannedCoupling],
    ) -> Result<(), RebuildError> {
        self.budget.add(children.len())?;
        self.budget.add(mates.len())?;
        self.budget.add(rules.len())?;
        let model = self.built.model();
        let mut parts = Vec::new();
        let mut ordered = Vec::with_capacity(children.len());
        for child in children {
            let place = child.place.resolve(model.parameters(), &child.name)?;
            let row = parts.len();
            if let Some(part) = child.target.part() {
                parts.push(Occurrence {
                    name: child.name.clone(),
                    part: part.clone(),
                    place,
                    is_held: !matches!(child.target, OccurrenceTarget::MovingPart(_)),
                });
            }
            ordered.push((child, place, row));
        }
        let solved =
            model.solve_occurrences(&self.built.parts, &self.rows, &self.frames, &parts, mates)?;
        for (child, place, row) in ordered {
            match &child.target {
                OccurrenceTarget::Part(_) | OccurrenceTarget::MovingPart(_) => {
                    let placed = &solved[row];
                    self.leaf(prefix, parent, self.frames[placed.part].then(place), placed);
                }
                OccurrenceTarget::Subassembly(key) => {
                    let def = self.defs[key];
                    let world = place.then(parent);
                    let path = OccurrencePath::child(prefix, &child.name);
                    self.poses.insert(path.clone(), (world, world));
                    self.scope(
                        path.keys(),
                        world,
                        &def.occurrences,
                        &def.mates,
                        &def.couplings,
                    )?;
                }
            }
        }
        for rule in rules {
            let evaluated = rule
                .evaluate(model.parameters(), prefix)
                .map_err(SubassemblyError::from)?;
            if let CouplingRule::RigidGroup { members } = &evaluated.rule {
                let (base, solved) = self.poses[&members[0]];
                for member in &members[1..] {
                    let (before, after) = self.poses[member];
                    let expected = before.then(base.inverse()).numbers();
                    let actual = after.then(solved.inverse()).numbers();
                    if !same_rigid_pose(expected, actual) {
                        return Err(SubassemblyError::Coupling(CouplingError::NotRigid(
                            evaluated.path,
                        ))
                        .into());
                    }
                }
            }
            self.result.couplings.push(evaluated);
        }
        Ok(())
    }
}

fn same_rigid_pose(expected: [f64; 12], actual: [f64; 12]) -> bool {
    let (axes, translation) = expected.split_at(9);
    let (solved_axes, solved_translation) = actual.split_at(9);
    axes.iter()
        .zip(solved_axes)
        .all(|(a, b)| (a - b).abs() <= RIGID_TOLERANCE)
        && translation
            .iter()
            .zip(solved_translation)
            .all(|(a, b)| (a - b).abs() <= RIGID_TOLERANCE + ROUNDED * a.abs().max(b.abs()))
}

/// What a pocket leaves and what it takes away
struct Pocket {
    made: Solid,
    /// The hole itself, which can go all the way through
    shaft: History,
    /// The pieces of a drill head, which end inside
    seats: Vec<History>,
}

/// One piece of a drill, with its axis along that of the tool
fn rod_of(tool: &DrillTool, rod: &DrillRod) -> Result<History, ShapeError> {
    let along = tool.mouth.normal().vector() * rod.from;
    let foot = tool.mouth.at(tool.mouth.origin() + along)?;
    let height = rod.to - rod.from;
    let kind = if rod.start_radius == rod.end_radius {
        PrimitiveKind::Cylinder {
            radius: rod.start_radius,
            height,
        }
    } else {
        PrimitiveKind::Cone {
            bottom: rod.start_radius,
            top: rod.end_radius,
            height,
        }
    };
    Ok(History::primitive(Primitive {
        kind,
        place: Placement::onto(foot),
    }))
}

/// Whether facets stand for a curved face, and so lie a little beside it
fn is_round(face: &Face) -> bool {
    !matches!(
        face.surface(),
        Surface::Flat { .. } | Surface::Unknown { flat: true, .. }
    )
}

/// The step that is being built
pub(super) struct Step<'a> {
    pub(super) part: &'a str,
    pub(super) name: &'a Key,
}

impl fmt::Display for Step<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {}", self.name, self.part)
    }
}

impl Step<'_> {
    pub(super) fn shape(&self) -> impl Fn(ShapeError) -> RebuildError {
        let of = self.to_string();
        move |why| RebuildError::Shape {
            of: of.clone(),
            why,
        }
    }

    pub(super) fn frame(&self, error: FrameError) -> RebuildError {
        let of = self.to_string();
        match error {
            FrameError::Formula(why) => RebuildError::Formula { of, why },
            FrameError::Shape(why) => RebuildError::Shape { of, why },
        }
    }

    pub(super) fn lost(&self) -> impl Fn(FaceNameError) -> RebuildError {
        let of = self.to_string();
        move |why| RebuildError::LostFace {
            of: of.clone(),
            why,
        }
    }

    pub(super) fn edge(&self) -> impl Fn(EdgeError) -> RebuildError {
        let of = self.to_string();
        move |why| RebuildError::Edge {
            of: of.clone(),
            why,
        }
    }

    /// The size, which has to be more than zero
    fn size(
        &self,
        parameters: &Parameters,
        size: &'static str,
        formula: &Formula,
    ) -> Result<f64, RebuildError> {
        let of = self.to_string();
        match parameters.as_kind(formula, Dimension::LENGTH) {
            Ok(amount) if amount > 0.0 => Ok(amount),
            Ok(amount) => Err(RebuildError::NoSize { of, size, amount }),
            Err(why) => Err(RebuildError::Formula { of, why }),
        }
    }

    pub(super) fn solved(
        &self,
        parameters: &Parameters,
        sketch: &PlannedSketch,
    ) -> Result<SolvedPlan, RebuildError> {
        sketch
            .solved(parameters)
            .map_err(|why| RebuildError::Sketch {
                of: self.to_string(),
                why,
            })
    }

    /// The prism over a drawing with the name of the step on its faces
    fn prism(
        &self,
        drawing: Drawing,
        plane: Plane,
        height: f64,
    ) -> Result<(Solid, History), RebuildError> {
        let sheet = drawing.clone().on(plane);
        let made = sheet.extrude(height, Tolerance::STANDARD);
        let made = made.map_err(self.shape())?;
        let made = made.named(self.name.as_str()).map_err(self.lost())?;
        let history = History::prism(Prism {
            drawing: Arc::new(drawing),
            plane,
            height,
        });
        Ok((made, history))
    }

    fn pocket(
        &self,
        before: &Solid,
        plane: Plane,
        sketch: &PlannedSketch,
        depth: &Depth,
        solved: SolvedPlan,
        parameters: &Parameters,
    ) -> Result<Pocket, RebuildError> {
        let height = match depth {
            Depth::Drill {
                depth: length,
                head,
            } => {
                let super::PlannedLoop::Circle { center, radius } = sketch.outline() else {
                    unreachable!("validated drill profile")
                };
                let point = solved
                    .places
                    .iter()
                    .find(|(key, _)| key == center)
                    .expect("solved center")
                    .1;
                let mut drill = DrillOptions::through(
                    plane.to_world(point),
                    plane.normal().reversed(),
                    self.size(parameters, "radius", radius)?,
                );
                drill.depth = length
                    .as_ref()
                    .map(|d| self.size(parameters, "depth", d))
                    .transpose()?;
                drill.head = self.drill_head(parameters, head)?;
                let (made, trace) =
                    before
                        .drill_traced(&drill)
                        .map_err(|why| RebuildError::Drill {
                            of: self.to_string(),
                            why,
                        })?;
                let made = made
                    .with_new_faces_named(self.name.as_str(), before)
                    .map_err(self.lost())?;
                self.check_head(&made, &drill)?;
                let (rod, seats) = trace.rods.split_first().expect("a drill has a shaft");
                // Omit travel through air above the datum so a pocket's depth starts at its sketch.
                let from = if stock_below(before, plane) {
                    0.
                } else {
                    rod.from
                };
                let start = plane
                    .at(plane.origin() + drill.axis.vector() * from)
                    .map_err(self.shape())?;
                let shaft = History::prism(Prism {
                    drawing: Arc::new(solved.drawing),
                    plane: start,
                    height: from - rod.to,
                });
                let seats = seats.iter().map(|rod| rod_of(&trace, rod));
                return Ok(Pocket {
                    made,
                    shaft,
                    seats: seats.collect::<Result<_, _>>().map_err(self.shape())?,
                });
            }
            Depth::Blind(depth) => -self.size(parameters, "depth", depth)?,
            Depth::AlongNormal(depth) => self.size(parameters, "depth", depth)?,
            Depth::Through => {
                let up = plane.normal().vector();
                let below = |p: V3| (plane.origin() - p).dot(up);
                -(corners_of(before.bounds())
                    .map(below)
                    .into_iter()
                    .fold(0.0, f64::max)
                    + BEYOND)
            }
        };
        let (tool, shaft) = self.prism(solved.drawing, plane, height)?;
        Ok(Pocket {
            made: before.cut(&tool).map_err(self.shape())?,
            shaft,
            seats: Vec::new(),
        })
    }

    /// Refuses a drill head that an edit has separated from the stock
    ///
    /// The kernel lets a mouth lie in the open when the tool meets the solid further down, or on
    /// stock that the shaft takes away. So the cut has to show that the head begins at the mouth. Its
    /// wall or cone has the full radius there, and is out of the reach of the shaft
    pub(super) fn check_head(
        &self,
        made: &Solid,
        drill: &DrillOptions,
    ) -> Result<(), RebuildError> {
        if drill.head == DrillHead::Plain {
            return Ok(());
        }
        let along = drill.axis.vector();
        let shaft = drill.radius + ROUND;
        let corners = made.corners();
        let own: HashSet<Triangle> = made
            .named_triangles()
            .into_iter()
            .filter(|(name, _)| name.feature_name() == self.name.as_str())
            .flat_map(|(_, all)| all)
            .collect();
        // how far below the mouth the points of the head lie
        let head: Vec<(PointId, f64)> = own
            .iter()
            .flat_map(|t| t.sides())
            .map(|h| (corners[h], made.points()[corners[h]] - drill.at))
            .filter(|(_, from)| from.cross(along).len() > shaft)
            .map(|(p, from)| (p, from.dot(along)))
            .collect();
        if head.iter().any(|&(_, below)| below <= SPECK) {
            return Ok(());
        }
        // the facets of a round face lie a little below the true one, where the mouth is
        let near: HashSet<PointId> = head
            .into_iter()
            .filter(|&(_, below)| below <= ROUND + SPECK)
            .map(|(p, _)| p)
            .collect();
        let is_near = |t: &Triangle| {
            let facing_mouth = {
                let n = made.normal(*t);
                n.dot(along) < -1e-6 * n.len()
            };
            facing_mouth && t.sides().iter().any(|&h| near.contains(&corners[h]))
        };
        let is_on_round = !near.is_empty()
            && made.topology().is_ok_and(|topology| {
                let mut round = topology.faces().iter().filter(|face| is_round(face));
                round.any(|face| {
                    let mut others = face.triangles().iter().filter(|t| !own.contains(t));
                    others.any(is_near)
                })
            });
        if is_on_round {
            Ok(())
        } else {
            Err(RebuildError::LostHead {
                of: self.to_string(),
            })
        }
    }

    /// The head with its sizes of now. The drill refuses one that is no wider than the hole, that goes
    /// deeper than it, or whose cone is too flat or too steep
    pub(super) fn drill_head(
        &self,
        parameters: &Parameters,
        head: &PlannedDrillHead,
    ) -> Result<DrillHead, RebuildError> {
        Ok(match head {
            PlannedDrillHead::Plain => DrillHead::Plain,
            PlannedDrillHead::Counterbore { radius, depth } => DrillHead::Counterbore {
                radius: self.size(parameters, "head radius", radius)?,
                depth: self.size(parameters, "head depth", depth)?,
            },
            PlannedDrillHead::Countersink { radius, angle } => DrillHead::Countersink {
                radius: self.size(parameters, "head radius", radius)?,
                degrees: parameters.as_kind(angle, Dimension::ANGLE).map_err(|why| {
                    RebuildError::Formula {
                        of: self.to_string(),
                        why,
                    }
                })?,
            },
        })
    }

    pub(super) fn plane_on(
        &self,
        solid: &Solid,
        on: &Support,
        parameters: &Parameters,
    ) -> Result<Plane, RebuildError> {
        match on {
            Support::Plane(plane) => plane.resolve(parameters).map_err(|e| self.frame(e)),
            Support::Face(face) => self.face_plane(solid, face, None, parameters),
            Support::FaceOffset { face, offset } => {
                self.face_plane(solid, face, Some(offset), parameters)
            }
        }
    }

    fn face_plane(
        &self,
        solid: &Solid,
        face: &FaceName,
        offset: Option<&Formula>,
        parameters: &Parameters,
    ) -> Result<Plane, RebuildError> {
        let plane = match solid.named_surface(face).map_err(self.lost())? {
            Surface::Flat { through, outward } => {
                plane_of_face(through, outward).map_err(self.shape())?
            }
            _ => {
                return Err(RebuildError::NotFlat {
                    of: self.to_string(),
                    face: face.clone(),
                });
            }
        };
        let Some(offset) = offset else {
            return Ok(plane);
        };
        let distance = parameters
            .as_kind(offset, Dimension::LENGTH)
            .map_err(|why| RebuildError::Formula {
                of: self.to_string(),
                why,
            })?;
        plane
            .at(plane.origin() + plane.normal().vector() * distance)
            .map_err(self.shape())
    }

    fn edges(&self, solid: &Solid, edges: &[EdgeName]) -> Result<ChosenEdges, RebuildError> {
        let mut sides = Vec::new();
        for EdgeName([a, b]) in edges {
            let found = solid.named_edges(a, b).map_err(self.lost())?;
            sides.extend_from_slice(found.sides_on(solid).map_err(self.shape())?);
        }
        solid.choose_edges(&sides).map_err(self.shape())
    }
}

/// A plane on a face that depends on nothing but where the face is
fn plane_of_face(through: V3, outward: Direction) -> Result<Plane, ShapeError> {
    let up = outward.vector();
    let along = |axis: V3| axis - up * axis.dot(up);
    let x = along(Direction::X.vector());
    let x = if x.len() < LEANS {
        along(Direction::Y.vector())
    } else {
        x
    };
    Plane::new(up * through.dot(up), Direction::new(x)?, outward)
}

/// A body while its steps go on
pub(super) struct Growing {
    pub(super) solid: Arc<Solid>,
    pub(super) history: History,
    pub(super) sketches: Vec<SketchState>,
    pub(super) tools: BTreeMap<Key, RebuiltBody>,
}

impl Growing {
    fn mechanical(
        step: &Step<'_>,
        m: &super::PlannedMechanical,
        p: &Parameters,
    ) -> Result<Self, RebuildError> {
        let solid = Arc::new(
            m.solid(step, p)?
                .named(step.name.as_str())
                .map_err(step.lost())?,
        );
        Ok(Self {
            history: History::fixed(Arc::clone(&solid), FixedReason::Step("mechanical feature")),
            solid,
            sketches: Vec::new(),
            tools: BTreeMap::new(),
        })
    }

    pub(super) fn operand(
        &mut self,
        step: &Step<'_>,
        tool: &Operand,
        parameters: &Parameters,
    ) -> Result<(Arc<Solid>, History), RebuildError> {
        Ok(match tool {
            Operand::Mechanical(m) => {
                let tool = Self::mechanical(step, m, parameters)?;
                (tool.solid, tool.history)
            }
            Operand::Shape(shape) => {
                let tool = shape.build(step, parameters)?;
                self.sketches.extend(tool.sketches);
                (tool.solid, tool.history)
            }
            Operand::Prism { on, sketch, height } => {
                let prism = first_pad(step, on, sketch, height, parameters)?;
                self.sketches.extend(prism.sketches);
                (prism.solid, prism.history)
            }
            Operand::Construction(plan) => {
                let built = plan.built(plan.name.as_str(), parameters)?;
                let solid = built.solid.named(step.name.as_str()).map_err(step.lost())?;
                let history = built.history.clone();
                self.tools.insert(step.name.clone(), built);
                (Arc::new(solid), history)
            }
        })
    }
    pub(super) fn stage(&self) -> Stage {
        Stage {
            solid: Arc::clone(&self.solid),
            history: self.history.clone(),
        }
    }

    fn sketched(&mut self, name: &Key, plane: Plane, solved: &SolvedPlan) {
        self.sketches.push(SketchState::new(
            name.clone(),
            plane,
            solved.places.clone(),
            solved.status,
        ));
    }

    fn work(
        &mut self,
        step: &Step<'_>,
        work: &Work,
        parameters: &Parameters,
    ) -> Result<(), RebuildError> {
        let before = Arc::clone(&self.solid);
        match work {
            Work::Pattern(plan) => plan.apply(self, step, parameters)?,
            Work::Move(super::PlannedTransform::ShapeOp(op)) => op.apply(step, parameters, self)?,
            Work::Move(by) => {
                let map = by.resolve(parameters).map_err(|e| step.frame(e))?.map();
                let moved = Arc::new(before.moved(map).map_err(step.shape())?);
                let by = crate::history::Similarity::new(map).ok_or_else(|| {
                    step.shape()(feruscad_kernel::ShapeErrorKind::Singular.into())
                })?;
                self.history = self.history.moved(by, &moved);
                self.solid = moved;
            }
            Work::Boolean { op, tool } => {
                let (solid, history) = self.operand(step, tool, parameters)?;
                let made = match op {
                    Boolean::Join => before.union(&solid),
                    Boolean::Cut => before.cut(&solid),
                    Boolean::Common => before.intersect(&solid),
                };
                let made = Arc::new(made.map_err(step.shape())?);
                self.history = match op {
                    Boolean::Join => History::join(vec![self.history.clone(), history], &made),
                    Boolean::Cut => {
                        History::cut_blind(&self.history, vec![history], before.bounds(), &made)
                    }
                    Boolean::Common => History::common(vec![self.history.clone(), history], &made),
                };
                self.solid = made;
            }
            Work::Pad { on, sketch, height } => {
                let plane = step.plane_on(&before, on, parameters)?;
                let height = parameters
                    .as_kind(height, Dimension::LENGTH)
                    .map_err(|why| RebuildError::Formula {
                        of: step.to_string(),
                        why,
                    })?;
                let solved = step.solved(parameters, sketch)?;
                self.sketched(step.name, plane, &solved);
                let (added, history) = step.prism(solved.drawing, plane, height)?;
                let made = Arc::new(before.union(&added).map_err(step.shape())?);
                self.history = History::join(vec![self.history.clone(), history], &made);
                self.solid = made;
            }
            Work::Pocket { on, sketch, depth } => {
                let plane = step.plane_on(&before, on, parameters)?;
                let room = before.bounds();
                let solved = step.solved(parameters, sketch)?;
                self.sketched(step.name, plane, &solved);
                let is_through = matches!(depth, Depth::Through | Depth::Drill { depth: None, .. });
                let Pocket { made, shaft, seats } =
                    step.pocket(&before, plane, sketch, depth, solved, parameters)?;
                let made = Arc::new(made);
                let bored = if is_through {
                    History::cut_through(&self.history, vec![shaft], room, &made)
                } else {
                    History::cut_blind(&self.history, vec![shaft], room, &made)
                };
                // a history that got too long has the finished solid, with the head in it
                self.history = if bored.is_described() {
                    History::cut_blind(&bored, seats, room, &made)
                } else {
                    bored
                };
                self.solid = made;
            }
            Work::Round { edges, radius } => {
                let radius = step.size(parameters, "radius", radius)?;
                let edges = step.edges(&before, edges)?;
                let made = before.fillet(&edges, radius, Tolerance::STANDARD);
                let made = made.map_err(step.edge())?;
                self.dressed(step, &edges, Finish::Round(radius), &made)?;
            }
            Work::Chamfer { edges, size } => {
                let size = step.size(parameters, "size", size)?;
                let edges = step.edges(&before, edges)?;
                let made = before.chamfer(&edges, ChamferSize::Even(size), None);
                let made = made.map_err(step.edge())?;
                self.dressed(step, &edges, Finish::Chamfer(size), &made)?;
            }
        }
        Ok(())
    }

    fn dressed(
        &mut self,
        step: &Step<'_>,
        edges: &ChosenEdges,
        finish: Finish,
        made: &Solid,
    ) -> Result<(), RebuildError> {
        let before = Arc::clone(&self.solid);
        let made = made.with_new_faces_named(step.name.as_str(), &before);
        let made = Arc::new(made.map_err(step.lost())?);
        let history = self.history.finished(&before, edges, finish, &made);
        self.history = history.map_err(step.shape())?;
        self.solid = made;
        Ok(())
    }
}

impl PlannedBody {
    pub(super) fn built(
        &self,
        owner: &str,
        parameters: &Parameters,
    ) -> Result<RebuiltBody, RebuildError> {
        let step = Step {
            part: owner,
            name: &self.first.name,
        };
        let mut growing = match &self.first.work {
            FirstWork::Mechanical(m) => Growing::mechanical(&step, m, parameters)?,
            FirstWork::Pad {
                on, sketch, height, ..
            } => first_pad(&step, on, sketch, height, parameters)?,
            FirstWork::Shape(shape) => shape.build(&step, parameters)?,
            FirstWork::Imported(solid) => {
                let named = solid.named(step.name.as_str()).map_err(step.lost())?;
                let solid = Arc::new(named);
                Growing {
                    history: History::fixed(Arc::clone(&solid), FixedReason::Imported),
                    solid,
                    sketches: Vec::new(),
                    tools: BTreeMap::new(),
                }
            }
        };
        let mut steps = vec![growing.stage()];
        for own in &self.then {
            let step = Step {
                part: owner,
                name: &own.name,
            };
            growing.work(&step, &own.work, parameters)?;
            steps.push(growing.stage());
        }
        Ok(RebuiltBody {
            name: self.name.clone(),
            solid: growing.solid,
            history: growing.history,
            sketches: growing.sketches,
            tools: growing.tools,
            steps,
        })
    }
}

impl PlannedPart {
    fn built(&self, parameters: &Parameters) -> Result<RebuiltPart, RebuildError> {
        let built_bodies = self.bodies().map(|body| {
            let owner = if self.is_multi_body() {
                format!("{} of {}", body.name, self.name)
            } else {
                self.name.to_string()
            };
            body.built(&owner, parameters)
        });
        let recipes = self.recipes().map(|(name, body)| {
            let owner = self.name.to_string();
            let (growing, past) = body.grown(&owner, parameters)?;
            let steps = past.into_iter().map(|(_, stage)| stage).collect();
            Ok(RebuiltBody {
                name: name.clone(),
                solid: growing.solid,
                history: growing.history,
                sketches: growing.sketches,
                tools: growing.tools,
                steps,
            })
        });
        let mut built_bodies = built_bodies.chain(recipes);
        let first_body = built_bodies.next().expect("PlannedPart is non-empty")?;
        let extra_bodies = built_bodies.collect::<Result<Vec<_>, _>>()?;
        let print = self
            .print
            .as_ref()
            .map(|motion| motion.resolve(parameters))
            .transpose()
            .map_err(|error| {
                let of = format!("print orientation of {}", self.name);
                match error {
                    FrameError::Formula(why) => RebuildError::Formula { of, why },
                    FrameError::Shape(why) => RebuildError::Shape { of, why },
                }
            })?;
        Ok(RebuiltPart {
            print,
            name: self.name.clone(),
            first_body,
            extra_bodies,
        })
    }
}

pub(super) fn first_pad(
    step: &Step<'_>,
    on: &PlannedPlane,
    sketch: &PlannedSketch,
    height: &Formula,
    parameters: &Parameters,
) -> Result<Growing, RebuildError> {
    let plane = on.resolve(parameters).map_err(|e| step.frame(e))?;
    let height = parameters
        .as_kind(height, Dimension::LENGTH)
        .map_err(|why| RebuildError::Formula {
            of: step.to_string(),
            why,
        })?;
    let solved = step.solved(parameters, sketch)?;
    let state = SketchState::new(
        step.name.clone(),
        plane,
        solved.places.clone(),
        solved.status,
    );
    let (solid, history) = step.prism(solved.drawing, plane, height)?;
    Ok(Growing {
        solid: Arc::new(solid),
        history,
        sketches: vec![state],
        tools: BTreeMap::new(),
    })
}

/// The name of a node for the solver of mates, which takes fewer letters than a [`Key`] has
fn node(row: usize) -> String {
    format!("n{row}")
}

impl ParametricModel {
    /// Builds every part with the sizes of now, puts the parts where the mates want them, and
    /// measures the requirements
    ///
    /// Stops at the first step that does not work any more, with what it needs. It never leaves out
    /// a step in silence
    pub fn rebuild(&self) -> Result<Rebuilt, RebuildError> {
        let parameters = self.parameters();
        let parts = self
            .parts()
            .iter()
            .map(|own| own.built(parameters))
            .collect::<Result<Vec<_>, _>>()?;
        let placed = self.placed(&parts)?;
        let mut built = self.finish_assembly(parts, placed)?;
        for row in 0..built.model.own.requirements.len() {
            if let Some(status) = built.verdict(row) {
                built.model.status[row] = status;
            }
        }
        Ok(built)
    }

    fn finish_assembly(
        &self,
        parts: Vec<RebuiltPart>,
        placed: Placements,
    ) -> Result<Rebuilt, RebuildError> {
        let built = Rebuilt {
            model: self.clone(),
            parts,
            placed,
        };
        if !self.nested_occurrences().is_empty() || !self.couplings().is_empty() {
            built.resolved_assembly()?;
        }
        Ok(built)
    }

    fn placed(&self, parts: &[RebuiltPart]) -> Result<Placements, RebuildError> {
        let rows: BTreeMap<&Key, usize> = parts
            .iter()
            .enumerate()
            .map(|(row, own)| (&own.name, row))
            .collect();
        let frames = self.part_frames()?;
        let occurrences = self.occurrences();
        if occurrences.is_empty() {
            let once = |(part, own): (usize, &RebuiltPart)| PlacedPart {
                name: own.name.clone(),
                part,
                place: frames[part],
                freedom: 0,
            };
            return Ok(Placements::new(
                parts.iter().enumerate().map(once).collect(),
            ));
        }
        self.solve_occurrences(parts, &rows, &frames, occurrences, self.mates())
            .map(Placements::new)
    }

    fn part_frames(&self) -> Result<Vec<Placement>, RebuildError> {
        self.parts()
            .iter()
            .map(|part| {
                part.place
                    .as_ref()
                    .map(|motion| motion.resolve(self.parameters()))
                    .transpose()
                    .map(|p| p.unwrap_or(Placement::STILL))
                    .map_err(|e| {
                        Step {
                            part: part.name.as_str(),
                            name: &part.name,
                        }
                        .frame(e)
                    })
            })
            .collect()
    }
    fn solve_occurrences(
        &self,
        parts: &[RebuiltPart],
        rows: &BTreeMap<&Key, usize>,
        frames: &[Placement],
        occurrences: &[Occurrence],
        rules: &[PlannedMate],
    ) -> Result<Vec<PlacedPart>, RebuildError> {
        let mut placed: Vec<PlacedPart> = occurrences
            .iter()
            .map(|own| PlacedPart {
                name: own.name.clone(),
                part: rows[&own.part],
                place: frames[rows[&own.part]].then(own.place),
                freedom: 0,
            })
            .collect();
        if rules.is_empty() {
            return Ok(placed);
        }
        let tree = |e: AssemblyError| RebuildError::Unsolved(e.to_string());
        let mut assembly = Assembly::new("assembly").map_err(tree)?;
        for (row, own) in placed.iter().enumerate() {
            let child = Assembly::new(&node(row)).map_err(tree)?;
            assembly = assembly
                .with_child(child.with_placement(own.place))
                .map_err(tree)?;
        }
        let row_of = |name: &Key| occurrences.iter().position(|own| own.name == *name);
        let mut mates = assembly.mates();
        for (row, own) in occurrences.iter().enumerate() {
            if own.is_held {
                mates = mates.fix(&node(row)).map_err(|e| unsolved(&e))?;
            }
        }
        for mate in rules {
            let refused = |why: String| RebuildError::Mate {
                of: mate.name.clone(),
                why,
            };
            let side = |own: &super::OccurrenceFace| {
                let row =
                    row_of(&own.of).ok_or_else(|| refused(format!("there is no {}", own.of)))?;
                let part = &parts[placed[row].part];
                let body = part
                    .single_body()
                    .ok_or_else(|| refused(format!("part {} has multiple bodies", part.name)))?;
                let geometry = geometry(&body.solid, &own.face, mate)?;
                Ok::<_, RebuildError>((node(row), geometry))
            };
            let ((stays, first), (moves, second)) = (side(&mate.stays)?, side(&mate.moves)?);
            let rule = self.mate_rule(mate, first, second)?;
            mates = mates
                .mate(&stays, &moves, rule)
                .map_err(|e| refused(e.to_string()))?;
        }
        let told = |e: MateFailure| {
            // the solver knows its nodes by number
            let mut text = e.to_string();
            for (row, own) in occurrences.iter().enumerate().rev() {
                text = text.replace(&node(row), own.name.as_str());
            }
            RebuildError::Unsolved(text)
        };
        let solved = mates.solve().map_err(told)?;
        for (row, own) in placed.iter_mut().enumerate() {
            own.place = solved.pose(&node(row)).map_err(|e| unsolved(&e))?;
            own.freedom = solved.freedom_of(&node(row)).map_err(|e| unsolved(&e))?;
        }
        Ok(placed)
    }

    fn mate_rule(
        &self,
        mate: &PlannedMate,
        stays: MateGeometry,
        moves: MateGeometry,
    ) -> Result<MateRule, RebuildError> {
        let refused = |why: &str| RebuildError::Mate {
            of: mate.name.clone(),
            why: why.into(),
        };
        let amount = |formula: &Formula, dimension: Dimension| {
            let amount = self.parameters().as_kind(formula, dimension);
            amount.map_err(|why| RebuildError::Formula {
                of: mate.name.to_string(),
                why,
            })
        };
        let pair = MatePair::new(stays, moves);
        let pair = pair.map_err(|e| refused(&e.to_string()));
        Ok(match (&mate.rule, stays, moves) {
            (PlannedMateRule::Coincident, ..) => MateRule::Coincident(pair?),
            (PlannedMateRule::Distance(gap), ..) => MateRule::Distance {
                pair: pair?,
                gap: amount(gap, Dimension::LENGTH)?,
            },
            (PlannedMateRule::Concentric, MateGeometry::Line(stays), MateGeometry::Line(moves)) => {
                MateRule::Concentric { stays, moves }
            }
            (PlannedMateRule::Concentric, ..) => return Err(refused("it needs two round faces")),
            (
                PlannedMateRule::Angle(angle),
                MateGeometry::Flat(stays),
                MateGeometry::Flat(moves),
            ) => MateRule::Angle {
                stays,
                moves,
                degrees: amount(angle, Dimension::ANGLE)?,
            },
            (PlannedMateRule::Angle(_), ..) => return Err(refused("it needs two flat faces")),
        })
    }
}

fn unsolved(e: &MateError) -> RebuildError {
    RebuildError::Unsolved(e.to_string())
}

fn geometry(
    solid: &Solid,
    face: &FaceName,
    mate: &PlannedMate,
) -> Result<MateGeometry, RebuildError> {
    let faces = solid
        .choose_named(face)
        .map_err(|why| RebuildError::LostFace {
            of: mate.name.to_string(),
            why,
        })?;
    solid.mate_faces(&faces).map_err(|e| RebuildError::Mate {
        of: mate.name.clone(),
        why: format!("{face}: {e}"),
    })
}

impl ParametricModel {
    fn required_bound(&self, size: &Formula, direction: Limit) -> Option<f64> {
        let current = self.parameters().value_of(size).ok()?.value;
        if size.is_fixed() {
            return Some(current);
        }
        self.requirements()
            .filter_map(|(requirement, status)| {
                let Check::Formula { left, limit, right } = &requirement.check else {
                    return None;
                };
                if *limit != direction
                    || left != size
                    || !right.is_fixed()
                    || *status != Status::Measured
                {
                    return None;
                }
                Some(self.parameters().value_of(right).ok()?.value)
            })
            .reduce(if direction == Limit::LessOrEqual {
                f64::min
            } else {
                f64::max
            })
    }

    /// Highest permitted value from a checked inclusive bound or a constant
    pub fn required_ceiling(&self, size: &Formula) -> Option<f64> {
        self.required_bound(size, Limit::LessOrEqual)
    }

    fn floor(&self, size: &Formula) -> Option<f64> {
        self.required_bound(size, Limit::GreaterOrEqual)
    }
}

impl PlannedBody {
    // a tool as tall as the stock, starting strictly inside it, removes exactly
    // the interval from the tool's base to the stock cap for every permitted size
    fn capped_cut(
        &self,
        model: &ParametricModel,
        height: &Formula,
        cap: &FaceName,
    ) -> Option<Work> {
        let Work::Boolean {
            op: Boolean::Cut,
            tool:
                Operand::Prism {
                    on:
                        PlannedPlane::Canonical {
                            plane: PlaneName::Xy,
                            offset: Some(offset),
                        },
                    sketch,
                    height: travel,
                },
        } = &self.then.first()?.work
        else {
            return None;
        };
        let floor = offset.translated_origin();
        if *height != travel.travel()
            || model.floor(&floor)? <= 0.
            || model.required_ceiling(&floor)? >= model.floor(height)?
        {
            return None;
        }
        Some(Work::Pocket {
            on: Support::Face(cap.clone()),
            sketch: sketch.clone(),
            depth: Depth::Blind(height.clone() - offset.as_ref().clone()),
        })
    }

    // a drill at stock height still has a valid datum if earlier cuts removed
    // or split the cap. Only a writer's copy may acquire a face dependency
    fn on_caps(&self, model: &ParametricModel, built: &RebuiltBody, source: &Self) -> Option<Self> {
        let FirstWork::Pad {
            on:
                PlannedPlane::Canonical {
                    plane: PlaneName::Xy,
                    offset: None,
                },
            height,
            ..
        } = &self.first.work
        else {
            return None;
        };
        let cap = FaceName::feature(self.first.name.as_str()).end();
        let mut plan = Cow::Borrowed(self);
        if let Some(work) = source.capped_cut(model, height, &cap) {
            plan.to_mut().then[0].work = work;
        }
        for (index, step) in self.then.iter().enumerate() {
            let Work::Pocket {
                on:
                    Support::Plane(PlannedPlane::Canonical {
                        plane: PlaneName::Xy,
                        offset: Some(offset),
                    }),
                depth: Depth::Blind(_) | Depth::Through,
                ..
            } = &step.work
            else {
                continue;
            };
            if offset.as_ref() == height
                && built
                    .stage_solid(index)
                    .is_some_and(|s| unique_cap(s, &cap))
                && let Work::Pocket { on, .. } = &mut plan.to_mut().then[index].work
            {
                *on = Support::Face(cap.clone());
            }
        }
        match plan {
            Cow::Borrowed(_) => None,
            Cow::Owned(changed) => Some(changed),
        }
    }
}

fn unique_cap(solid: &Solid, cap: &FaceName) -> bool {
    let Ok(topology) = solid.topology() else {
        return false;
    };
    let Ok(face) = topology.named_face(cap) else {
        return false;
    };
    face.is_exact()
        && matches!(face.surface(), Surface::Flat { outward, .. } if outward.vector().z == 1.)
        && topology
            .faces()
            .iter()
            .filter(|f| f.surface().is_flush_with(face.surface()))
            .count()
            == 1
}

impl Rebuilt {
    /// A matching single-body plan and replay for writers that cut from a cap or a datum
    ///
    /// Returns `None` if no part has this name or if the part has multiple bodies.
    /// A finite tool can become a cap pocket only when its limits prove the
    /// same cut for the whole declared range and the new replay matches
    pub fn extrusions(&self, name: &Key) -> Option<(Cow<'_, PlannedBody>, Cow<'_, RebuiltBody>)> {
        let part = self.model.parts().iter().find(|p| p.name == *name)?;
        let body = part.single_body()?;
        let built = self.part(name)?.single_body()?;
        let parameters = self.model.parameters();
        let plan = body.extrusion_plan(parameters, built);
        if let Some(capped) = plan.on_caps(&self.model, built, body)
            && let Ok(replay) = capped.built(part.name.as_str(), parameters)
            && replay.matches_solid(&built.solid)
        {
            return Some((Cow::Owned(capped), Cow::Owned(replay)));
        }
        Some((plan, Cow::Borrowed(built)))
    }

    /// The model with the verdicts of this rebuild on its requirements
    pub fn model(&self) -> &ParametricModel {
        &self.model
    }

    /// The parts, each once and where it was made
    pub fn parts(&self) -> &[RebuiltPart] {
        &self.parts
    }

    /// The part with this name
    pub fn part(&self, name: &Key) -> Option<&RebuiltPart> {
        self.parts.iter().find(|own| own.name == *name)
    }

    /// Legacy flat placements. Use [Self::resolved_occurrences] for the assembly tree.
    pub fn placed(&self) -> &[PlacedPart] {
        &self.placed.flat
    }

    /// Where an occurrence went
    pub fn place(&self, occurrence: &Key) -> Option<Placement> {
        let found = self.placed.iter().find(|own| own.name == *occurrence);
        found.map(|own| own.place)
    }

    /// A single-body part's solid at its final place. Returns `None` for multi-body parts
    pub fn solid(&self, occurrence: &Key) -> Option<Result<Solid, ShapeError>> {
        let own = self.placed.iter().find(|own| own.name == *occurrence)?;
        let body = self.parts[own.part].single_body()?;
        let map: Affine = own.place.map();
        Some(body.solid.moved(map))
    }

    /// Every named body of an occurrence at its final place in authored order, never merged
    pub fn solids(&self, occurrence: &Key) -> Option<Result<Vec<(&Key, Solid)>, ShapeError>> {
        let own = self.placed.iter().find(|own| own.name == *occurrence)?;
        let map: Affine = own.place.map();
        Some(
            self.parts[own.part]
                .bodies()
                .map(|body| body.solid.moved(map).map(|solid| (&body.name, solid)))
                .collect(),
        )
    }

    /// What this rebuild measures. Declarations and outside checks have no rebuild verdict.
    fn verdict(&self, row: usize) -> Option<Status> {
        let check = &self.model.own.requirements[row].check;
        let checked = match check {
            Check::Outside | Check::IndependentParts => return None,
            Check::Motion(_)
            | Check::Clearance { .. }
            | Check::RestsOn { .. }
            | Check::AssemblyOrder { .. } => self.fits(&self.model.own.requirements[row])?,
            Check::Formula { left, limit, right } => self.compared(left, *limit, right),
            Check::Measured {
                part,
                measurement,
                limit,
                size,
            } => self.measured(part, *measurement, *limit, size),
            Check::Diameter {
                part,
                face,
                limit,
                size,
            } => self
                .diameter(part, face)
                .and_then(|own| self.within(own, *limit, size)),
            Check::Distance {
                part,
                between,
                limit,
                size,
            } => self
                .distance(part, between)
                .and_then(|own| self.within(own, *limit, size)),
        };
        Some(match checked {
            Ok(()) => Status::Measured,
            Err(reason) => Status::Failed {
                by: Checker::Rebuild,
                reason,
            },
        })
    }

    fn measured(
        &self,
        part: &Key,
        measurement: Measurement,
        limit: Limit,
        size: &Formula,
    ) -> Result<(), String> {
        let built = self.part(part).ok_or_else(|| format!("no part {part}"))?;
        let value = measurement.of_part(built);
        let bound = self
            .model
            .parameters()
            .worked(size)
            .map_err(|e| e.to_string())?;
        let allowed = bound.value;
        let label = measurement.label();
        // a scalar guard can compare a size to zero, but SDK fit and volume limits must be positive
        let needs_positive =
            measurement == Measurement::Volume || matches!(limit, Limit::AtMost | Limit::AtLeast);
        if needs_positive && allowed.value <= 0. {
            return Err(format!(
                "{label} limit for {part} must be positive, got {allowed}"
            ));
        }
        let fits = match measurement {
            // compare the excess in mm just as the SDK judges the three sides of a fit
            Measurement::SizeX | Measurement::SizeY | Measurement::SizeZ if needs_positive => {
                is_allowed(value.value - allowed.value, limit, 0., 1e-9)
            }
            Measurement::SizeX | Measurement::SizeY | Measurement::SizeZ => {
                is_allowed(value.value, limit, allowed.value, 0.)
            }
            Measurement::Volume => {
                let slack = slack_of(
                    Worked {
                        value,
                        largest: value.value.abs(),
                    },
                    bound,
                );
                is_allowed(value.value, limit, allowed.value, slack)
            }
        };
        if fits {
            Ok(())
        } else {
            let sign = limit.as_str();
            Err(format!(
                "{label} of {part} is {value}, expected {sign} {allowed}"
            ))
        }
    }

    fn compared(&self, left: &Formula, limit: Limit, right: &Formula) -> Result<(), String> {
        let value = |own: &Formula| {
            let value = self.model.parameters().worked(own);
            value.map_err(|e| e.to_string())
        };
        let (own, most) = (value(left)?, value(right)?);
        let slack = slack_of(own, most);
        let (own, most) = (own.value, most.value);
        if is_allowed(own.value, limit, most.value, slack) {
            Ok(())
        } else {
            Err(format!("{left} is {own}, and the limit is {most}"))
        }
    }

    pub(super) fn within(&self, measured: f64, limit: Limit, size: &Formula) -> Result<(), String> {
        let size = self.model.parameters().as_kind(size, Dimension::LENGTH);
        let size = size.map_err(|e| e.to_string())?;
        if is_allowed(measured, limit, size, MEASURED) {
            Ok(())
        } else {
            let sign = limit.as_str();
            Err(format!(
                "measured {measured} mm, which is not {sign} {size} mm"
            ))
        }
    }

    fn surface(&self, part: &Key, face: &FaceName) -> Result<Surface, String> {
        let part = self.part(part).ok_or_else(|| format!("no part {part}"))?;
        let body = part
            .single_body()
            .ok_or_else(|| format!("part {} has multiple bodies", part.name))?;
        body.solid.named_surface(face).map_err(|e| match e.kind {
            FaceNameErrorKind::Gone => format!("the face {face} is gone"),
            _ => e.to_string(),
        })
    }

    fn diameter(&self, part: &Key, face: &FaceName) -> Result<f64, String> {
        match self.surface(part, face)? {
            Surface::Cylinder { radius, .. } | Surface::Sphere { radius, .. } => Ok(radius * 2.0),
            _ => Err(format!("the face {face} is not round")),
        }
    }

    fn distance(&self, part: &Key, [a, b]: &[FaceName; 2]) -> Result<f64, String> {
        let flat = |face: &FaceName| match self.surface(part, face)? {
            Surface::Flat { through, outward } => Ok((through, outward.vector())),
            _ => Err(format!("the face {face} is not flat")),
        };
        let ((from, up), (to, other)) = (flat(a)?, flat(b)?);
        if up.cross(other).len() > MEASURED {
            return Err(format!("the faces {a} and {b} are not parallel"));
        }
        Ok((to - from).dot(up).abs())
    }
}

/// How far apart two values of one kind can be when only rounding makes them differ
///
/// Quantities are stored in units of very different size, such as tonnes for a mass, so no fixed
/// amount fits all of them. It is a share of the largest term behind both, which also holds where
/// terms cancel out and for products that have no unit of their own
fn slack_of(own: Worked, most: Worked) -> f64 {
    let measured = match own.value.dimension {
        Dimension::LENGTH | Dimension::ANGLE => MEASURED,
        _ => 0.0,
    };
    measured.max(ROUNDED * own.largest.max(most.largest))
}

pub(super) fn is_allowed(own: f64, limit: Limit, most: f64, slack: f64) -> bool {
    match limit {
        Limit::AtLeast => own >= most - slack,
        Limit::AtMost => own <= most + slack,
        Limit::Greater => own > most,
        Limit::Less => own < most,
        Limit::Equal => own == most,
        Limit::NotEqual => own != most,
        Limit::GreaterOrEqual => own >= most,
        Limit::LessOrEqual => own <= most,
    }
}

#[cfg(test)]
mod capture_tests {
    use super::{Formula, Key, Limit, Parameters, is_allowed};
    use crate::parametric::Edit;

    #[test]
    fn rigid_group_rounding_scales_only_with_translation() {
        use feruscad_kernel::{Affine, Placement, v3};
        let at = |x| Placement::shift(v3(x, 0., 0.)).unwrap();
        let agrees = |a: Placement, b: Placement| super::same_rigid_pose(a.numbers(), b.numbers());
        let far = at(900_000.);
        assert!(agrees(far, at(900_000. + 1.05e-5)));
        assert!(!agrees(at(0.), at(1.05e-5)));
        assert!(!agrees(far, at(900_000. + 0.001)));
        let turn = Placement::new(Affine::turn_z(1.05e-5_f64.to_degrees())).unwrap();
        assert!(!agrees(far, turn.then(far)));
    }

    #[test]
    fn scalar_guards_do_not_borrow_manufacturing_slack() {
        assert!(is_allowed(1., Limit::AtLeast, 1.00001, 0.001));
        assert!(!is_allowed(1., Limit::GreaterOrEqual, 1.00001, 0.001));
        assert!(!is_allowed(1., Limit::Greater, 1., 0.001));
        assert!(!is_allowed(1., Limit::Less, 1., 0.001));
        assert!(is_allowed(1., Limit::Equal, 1., 0.001));
        assert!(!is_allowed(1., Limit::NotEqual, 1., 0.001));
    }

    #[test]
    fn separating_axis_keeps_units_and_dependencies() {
        let x: Key = "x".parse().unwrap();
        let y: Key = "y".parse().unwrap();
        let params = Parameters::new(vec![(x.clone(), Formula::mm(2.))]).unwrap();
        let gap = Formula::of(&x).maximum(Formula::mm(4.));
        assert_eq!(params.value_of(&gap).unwrap().value, 4.);
        assert_eq!(
            params
                .edited(&[Edit::Parameter(x.clone(), Formula::mm(5.))])
                .unwrap()
                .value_of(&gap)
                .unwrap()
                .value,
            5.
        );
        assert!(gap.renamed(&x, &y).parameters().contains(&y));
        assert!(params.value_of(&gap.maximum(Formula::degrees(1.))).is_err());
    }
}
