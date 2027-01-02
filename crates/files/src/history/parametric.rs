//! Parts and assemblies whose sizes follow from parameters
//!
//! A [`History`](super::History) says how a solid was made, with every size as a number. A
//! [`ParametricModel`] also keeps why the sizes are what they are: named parameters and their
//! equations, sketches with rules, steps that name the faces they work on, mates, and what the parts
//! have to do. After a change of one parameter, [`ParametricModel::rebuild`] makes everything anew
//! that depends on it.
//!
//! Parts retain their individual body recipes, filament assignments, print limits and
//! placements. Motion checks use the rebuilt occurrences, including any driven placement.
//! Surface recipes keep the section sketches or point grid and the finishing operations.

mod assembly;
mod checks_extra;
#[doc(hidden)]
pub mod split;
pub use checks_extra::*;
pub use shapes::advanced::{PlannedAdvancedOp, PlannedAdvancedShape, PlannedEdgeFilter};
pub use shapes::sampling::PlannedSampling;
pub use shapes::{freeform_topo, joinery, seams, solid_op, surface_detail, terms};
mod feature;
mod fits;
mod formula;
mod frame;
mod identity;
mod intent;
mod key;
mod mechanical;
mod motion;
pub use motion::*;
pub use shapes::seams::*;
pub use shapes::solid_op::{
    EdgeFinish, MAX_NESTED_SOLIDS, PlannedSolid, PlannedSolidEdit, PlannedWorm, SolidEdit, SolidOp,
    SolidRecipe, WormMember,
};
mod output;
mod profiles2d;
mod rebuild;
mod rename;
mod shapes;
mod sketch;
mod topo_ref;

use std::collections::{BTreeMap, BTreeSet};

pub use feruscad_kernel::ConstraintStatus;
use feruscad_kernel::FaceName;
use thiserror::Error;

use super::ids::Numbered;
pub use super::ids::{
    BodyId, FeatureId, IdTableError, ItemId, MateId, NumberedSnapshot, OccurrenceId, OutputId,
    ParamId, PartId, RequirementId, SketchId,
};
pub use super::origin::{IntentKind, Origin, Outcome, Transfer};

pub use assembly::*;
pub use feature::{
    Boolean, Depth, EdgeName, FirstFeature, FirstWork, Member, Operand, PartStep, PlannedBody,
    PlannedDrillHead, PlannedFeature, PlannedPart, StepOrigin, Support, Work,
};
pub use fits::GAP_WITHIN;
pub use formula::text_inputs::{
    ContentError, ContentInput, ContentKind, CurvedOutline, DrawingInput, DrawnBound, DrawnRule,
    FontInput, OutlineError, PathStroke, PlannedArea, PlannedDrawing, Reference, TextInput, Words,
};
pub use formula::{Edit, Formula, FormulaError, FormulaExpr, FormulaOp, Parameters};
pub use frame::{CardinalAxis, FacingPlane, PlannedDirection, PlannedPlane, PlannedTransform};
pub use identity::ModelIdsSnapshot;
pub use intent::{
    Check, Checker, Limit, Measurement, PlannedInsertStep, PlannedRequirement, Purpose, Status,
};
pub use key::{Key, KeyError};
pub use mechanical::{
    Manufacturing, PlannedFilament, PlannedGear, PlannedGearKind, PlannedLean, PlannedMechanical,
    PlannedPrintSettings, PlannedSupports, PlannedThreadProfile, PlannedTooth, PlannedTrain,
    PlannedTrainMember, PlannedTrainMesh, PlannedUndercut,
};
pub(crate) use output::ConstructionScope;
pub use output::{HistoryMode, OutputError, OutputFormat, PlannedOutput, WrittenOutput};
pub use profiles2d::{PlannedCornerJoin, PlannedProfile2d, PlannedSegment2d, ProfileBoolOp};
pub use rebuild::pattern::{MAX_PATTERN_INSTANCES, PatternLayout, PatternOp, PlannedPattern};
pub use rebuild::{
    PlacedPart, RebuildError, RebuildReport, Rebuilt, RebuiltBody, RebuiltPart, ResolvedAssembly,
    ResolvedOccurrence, SketchState,
};
pub use shapes::{PlannedPath3D, PlannedSection, PlannedShape, PlannedShapeOp};
pub(crate) use sketch::Sized;
pub use sketch::{
    NoDrawing, PlannedLoop, PlannedPoint, PlannedRule, PlannedSketch, SketchPlanError,
};
pub use topo_ref::{
    CurveKind, EdgeFingerprint, EdgeRef, EdgeResolution, FaceFingerprint, FaceRef, FaceResolution,
    FaceSource, LostReason, SurfaceKind, TopoRefError, TopoResolution, capture_edge_piece,
    capture_edge_ref, capture_face_piece, capture_face_ref, resolve_edge_ref, resolve_face_ref,
};

/// Why something is no parametric model
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ModelError {
    /// Invalid assembly graph or mechanical relation.
    #[error(transparent)]
    Assembly(#[from] SubassemblyError),
    /// A mechanical size or printing instruction outside its domain.
    #[error("{label} of {of} has invalid value {value}")]
    InvalidSize {
        /// Part or step.
        of: String,
        /// Field name.
        label: &'static str,
        /// Evaluated value.
        value: f64,
    },
    /// Two parts, bodies, steps, occurrences, mates or requirements have one name
    #[error("the name {name} is there twice")]
    Twice {
        /// The name
        name: Key,
    },
    /// Something is about a part, a body, a step, an occurrence or a requirement that is not there
    #[error("{by}: there is no {name}")]
    Missing {
        /// What needs it
        by: String,
        /// What is missing
        name: String,
    },
    /// A step to rename is in another operand of a recipe than the one that was asked for
    #[error("{body}: step {step} is in operand {known} of a definition, not in operand {index}")]
    OtherOperand {
        /// The body of the recipe
        body: Key,
        /// The step
        step: Key,
        /// The operand that was asked for
        index: usize,
        /// The first operand that has the step
        known: usize,
    },
    /// A step works on a face that no step before it makes
    #[error("{feature}: no earlier step has the face {face}")]
    NotYet {
        /// The step
        feature: Key,
        /// The face
        face: FaceName,
    },
    /// A size without a value, or of another kind than its place needs
    #[error("{of}: {why}")]
    Formula {
        /// What has the size
        of: String,
        /// What is wrong with it
        why: FormulaError,
    },
    /// A solid feature has invalid dimensions or inputs.
    #[error("{feature}: {why}")]
    InvalidShape {
        /// Owning step.
        feature: Key,
        /// Failed precondition.
        why: &'static str,
    },
    /// Drills require a circular profile without inner loops.
    #[error("{0} needs one circle for its drill")]
    DrillProfile(Key),
    /// A tool must have its own construction
    #[error("{0}: an imported solid has no tool construction")]
    ImportedTool(Key),
    /// A step to rename in a part that a choice switches, one of whose definitions is imported
    #[error(
        "{0}: a choice switches this part, and one of its definitions has an imported solid with \
         face names of its own, so its steps cannot get other names"
    )]
    SwitchedImport(Key),
    /// The model has no part
    #[error("the model has no part")]
    Empty,
    /// A part has no bodies
    #[error("part {0} has no bodies")]
    EmptyBodies(Key),
    /// An operation requiring a single-body part was given a multi-body part
    #[error("{by}: part {part} has multiple bodies")]
    MultiBodyReference {
        /// What referenced the part
        by: Key,
        /// The multi-body part
        part: Key,
    },
    /// A requirement names one placed part twice, such as a gap between a part and itself
    #[error("{by} names {name} twice")]
    Repeated {
        /// The requirement
        by: Key,
        /// The part or occurrence
        name: Key,
    },
    /// An assembly order that puts nothing together
    #[error("{by}: the assembly order has no {what}")]
    EmptyOrder {
        /// The requirement
        by: Key,
        /// What it lacks, its base or its steps
        what: &'static str,
    },
    /// An independent-parts declaration without a reason
    #[error("{by}: independent_parts needs a reason")]
    EmptyIndependentReason {
        /// The requirement
        by: Key,
    },
    /// Independent parts declared alongside an assembly order or a second independent-parts entry
    #[error("{by}: a model can have either an assembly order or one independent_parts reason")]
    ConflictingAssembly {
        /// The requirement
        by: Key,
    },
    /// An authored declaration has no verdict
    #[error("{name}: a declaration cannot have a verdict")]
    Declaration {
        /// The declaration
        name: Key,
    },
    /// Nobody outside can judge a requirement that a rebuild measures
    #[error("{name}: a rebuild measures this requirement, so nobody can answer it from outside")]
    Measured {
        /// The requirement
        name: Key,
    },
    /// A note about a thing that is not in the model
    #[error("there is no {0}")]
    NoItem(ItemId),
    /// Stored ids that are not those of the model
    #[error(transparent)]
    Ids(#[from] IdTableError),
}

/// What a model consists of, before anybody looked whether it fits together
#[derive(Clone, Debug, Default)]
pub struct ModelParts {
    /// Named sizes with their equations
    pub parameters: Parameters,
    /// The parts
    pub parts: Vec<PlannedPart>,
    /// Where the parts go. Without any, each part is there once where it was made
    pub occurrences: Vec<Occurrence>,
    /// What holds the occurrences together
    pub mates: Vec<PlannedMate>,
    /// What the parts have to do
    pub requirements: Vec<PlannedRequirement>,
    /// The files that it gives
    pub outputs: Vec<PlannedOutput>,
}

/// A model that can be built again with other sizes
///
/// Every size has a value of the right kind, every step works on faces of steps before it, and every
/// mate and requirement is about something that is there. This is the definition that a solid can be
/// made from again. A [`FeatureGraph`](super::graph::FeatureGraph) only reports about it. Nothing in it can change without all
/// verdicts about its requirements getting [`Status::Invalidated`]
#[derive(Clone, Debug)]
pub struct ParametricModel {
    name: Key,
    own: ModelParts,
    assembly: AssemblyPlan,
    ids: Ids,
    /// One for each requirement
    status: Vec<Status>,
    /// What was known elsewhere and is not in this model
    noted: Vec<Transfer>,
    /// The parameters that a new line of the source can name
    source_names: BTreeSet<Key>,
}

/// The ids of all that is in a model
#[derive(Clone, Debug, Default)]
struct Ids {
    params: Numbered<Key, ParamId>,
    parts: Numbered<Key, PartId>,
    /// By `(part, body)`
    bodies: Numbered<(Key, Key), BodyId>,
    /// By `(part, body, step)`
    features: Numbered<(Key, Key, Key), FeatureId>,
    /// By `(part, body, step)` for steps that have a sketch
    sketches: Numbered<(Key, Key, Key), SketchId>,
    occurrences: Numbered<Key, OccurrenceId>,
    mates: Numbered<Key, MateId>,
    requirements: Numbered<Key, RequirementId>,
    outputs: Numbered<Key, OutputId>,
}

/// What a parameter changes
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Affected {
    /// The parameter itself and those that follow from it
    pub parameters: BTreeSet<Key>,
    /// Steps by `(part, body, step)` which get another size or work on a face of such a step
    pub features: BTreeSet<(Key, Key, Key)>,
    /// Mates with another gap or angle, or on a face that may move
    pub mates: BTreeSet<Key>,
    /// Requirements with another limit, or about a face that may move
    pub requirements: BTreeSet<Key>,
}

fn unique<'a>(names: impl IntoIterator<Item = &'a Key>) -> Result<BTreeSet<&'a Key>, ModelError> {
    let mut known = BTreeSet::new();
    for name in names {
        if !known.insert(name) {
            return Err(ModelError::Twice { name: name.clone() });
        }
    }
    Ok(known)
}

impl ModelParts {
    fn part(&self, name: &Key, by: impl ToString) -> Result<&PlannedPart, ModelError> {
        let found = self.parts.iter().find(|own| own.name == *name);
        found.ok_or_else(|| ModelError::Missing {
            by: by.to_string(),
            name: format!("part {name}"),
        })
    }

    fn occurrence(&self, name: &Key, by: impl ToString) -> Result<&Occurrence, ModelError> {
        let found = self.occurrences.iter().find(|own| own.name == *name);
        found.ok_or_else(|| ModelError::Missing {
            by: by.to_string(),
            name: format!("occurrence {name}"),
        })
    }

    /// Finds a name in [`Rebuilt::placed`], which has occurrences only if the model has any
    fn check_placed(&self, name: &Key, by: &Key) -> Result<(), ModelError> {
        if self.occurrences.is_empty() {
            self.part(name, by).map(|_| ())
        } else {
            self.occurrence(name, by).map(|_| ())
        }
    }

    fn check(&self) -> Result<(), ModelError> {
        if self.parts.is_empty() {
            return Err(ModelError::Empty);
        }
        unique(self.parts.iter().map(|own| &own.name))?;
        unique(self.occurrences.iter().map(|own| &own.name))?;
        unique(self.mates.iter().map(|own| &own.name))?;
        unique(self.requirements.iter().map(|own| &own.name))?;
        unique(self.outputs.iter().map(|own| &own.name))?;
        for part in &self.parts {
            self.check_part(part)?;
        }
        for own in &self.occurrences {
            self.part(&own.part, &own.name)?;
        }
        for mate in &self.mates {
            for side in [&mate.stays, &mate.moves] {
                let part_name = &self.occurrence(&side.of, &mate.name)?.part;
                let part = self.part(part_name, &mate.name)?;
                has_face(part, &side.face, &mate.name)?;
            }
            self.check_sizes(&mate.name.to_string(), mate.sizes())?;
        }
        let mut has_order = false;
        let mut has_independent = false;
        for own in &self.requirements {
            match &own.check {
                Check::AssemblyOrder { .. } => {
                    if has_independent {
                        return Err(ModelError::ConflictingAssembly {
                            by: own.name.clone(),
                        });
                    }
                    has_order = true;
                }
                Check::IndependentParts => {
                    if own.reason.trim().is_empty() {
                        return Err(ModelError::EmptyIndependentReason {
                            by: own.name.clone(),
                        });
                    }
                    if has_order || has_independent {
                        return Err(ModelError::ConflictingAssembly {
                            by: own.name.clone(),
                        });
                    }
                    has_independent = true;
                }
                _ => {}
            }
            if let Some((part_name, faces)) = own.check.geometry() {
                let part = self.part(part_name, &own.name)?;
                for face in faces {
                    has_face(part, face, &own.name)?;
                }
            }
            own.check.check_placed(&own.name)?;
            for name in own.check.placed() {
                self.check_placed(name, &own.name)?;
            }
            for tool in own.check.tools() {
                self.check_body(own.name.as_str(), tool)?;
            }
            self.check_sizes(&own.name.to_string(), own.check.sizes())?;
            own.check.check_values(&own.name, self)?;
            if let Check::Formula { left, right, .. } = &own.check {
                let of = own.name.to_string();
                let quantity = self.parameters.value_of(left);
                let quantity = quantity.map_err(|why| formula_error(&of, why))?.dimension;
                let same = self.parameters.as_kind(right, quantity);
                same.map_err(|why| formula_error(&of, why))?;
            }
        }
        Ok(())
    }

    fn check_part(&self, part: &PlannedPart) -> Result<(), ModelError> {
        unique(part.body_names())?;
        part.check_arms(&self.parameters)?;
        part.check_print(&self.parameters)?;
        for print in part.print.iter().chain(&part.place) {
            print.check_rigid(&part.name)?;
            self.check_sizes(part.name.as_str(), print.sizes())?;
        }
        for body in part.bodies() {
            let owner = if part.is_multi_body() {
                format!("{} of {}", body.name, part.name)
            } else {
                part.name.to_string()
            };
            self.check_body(&owner, body)?;
        }
        Ok(())
    }

    fn check_body(&self, owner: &str, body: &PlannedBody) -> Result<(), ModelError> {
        body.check_mechanical(&self.parameters)?;
        let members = body.members();
        let names = || members.iter().map(|m| m.name);
        unique(names())?;
        // imported names cannot be taken a second time
        let brought: BTreeSet<String> = body.imported_names().into_iter().collect();
        if let Some(name) = names().find(|own| brought.contains(own.as_str())) {
            return Err(ModelError::Twice { name: name.clone() });
        }
        let mut known = brought;
        known.insert(body.first.name.to_string());
        for own in &body.then {
            if let Work::Pocket {
                sketch,
                depth: Depth::Drill { .. },
                ..
            } = &own.work
                && (!matches!(sketch.outline(), PlannedLoop::Circle { .. })
                    || !sketch.holes().is_empty())
            {
                return Err(ModelError::DrillProfile(own.name.clone()));
            }
            for face in own.faces() {
                if !known.contains(face.feature_name()) {
                    return Err(ModelError::NotYet {
                        feature: own.name.clone(),
                        face: face.clone(),
                    });
                }
            }
            if let Some(tool) = own.construction() {
                if matches!(tool.first.work, FirstWork::Imported(_)) {
                    return Err(ModelError::ImportedTool(own.name.clone()));
                }
                self.check_body(tool.name.as_str(), tool)?;
                known.extend(tool.face_owners());
            }
            known.insert(own.name.to_string());
        }
        let first = &body.first;
        let of = |name: &Key| format!("{name} of {owner}");
        self.check_sizes(&of(&first.name), first.sizes())?;
        let sketched = first.sketch().map(PlannedSketch::sizes);
        self.check_sizes(&of(&first.name), sketched.unwrap_or_default())?;
        for own in &body.then {
            self.check_sizes(&of(&own.name), own.sizes())?;
            let sketched = own.sketch().map(PlannedSketch::sizes);
            self.check_sizes(&of(&own.name), sketched.unwrap_or_default())?;
        }
        self.check_shapes(body)
    }

    fn check_sizes(&self, of: &str, sizes: Vec<sketch::Sized<'_>>) -> Result<(), ModelError> {
        for own in sizes {
            let value = self.parameters.as_kind(own.formula, own.dimension);
            let value =
                value.map_err(|why| formula_error(&format!("{} of {of}", own.label), why))?;
            if own.positive && value <= 0. {
                return Err(ModelError::InvalidSize {
                    of: of.into(),
                    label: own.label,
                    value,
                });
            }
        }
        Ok(())
    }
}

impl ModelParts {
    /// The occurrences that can go elsewhere when these mates change
    ///
    /// A held one stays, so it passes nothing on to the others that it is mated with
    fn displaced_by(&self, mates: &BTreeSet<Key>) -> BTreeSet<Key> {
        let is_free = |name: &Key| {
            self.occurrences
                .iter()
                .any(|own| own.name == *name && !own.is_held)
        };
        let mut found: BTreeSet<Key> = BTreeSet::new();
        for mate in &self.mates {
            if mates.contains(&mate.name) {
                for name in [&mate.stays.of, &mate.moves.of] {
                    if is_free(name) {
                        found.insert(name.clone());
                    }
                }
            }
        }
        loop {
            let before = found.len();
            for mate in &self.mates {
                let (a, b) = (&mate.stays.of, &mate.moves.of);
                if found.contains(a) && is_free(b) {
                    found.insert(b.clone());
                }
                if found.contains(b) && is_free(a) {
                    found.insert(a.clone());
                }
            }
            if found.len() == before {
                return found;
            }
        }
    }

    fn formulas_mut(&mut self) -> impl Iterator<Item = &mut Formula> {
        let parts = self.parts.iter_mut().flat_map(PlannedPart::formulas_mut);
        let mates = self.mates.iter_mut().filter_map(PlannedMate::formula_mut);
        let checks = self.requirements.iter_mut();
        let checks = checks.flat_map(|own| own.check.formulas_mut());
        parts.chain(mates).chain(checks)
    }
}

impl Ids {
    /// The ids after a change. What was there before keeps its own
    fn with(&self, own: &ModelParts) -> Self {
        let names = identity::Names::of(own);
        Self {
            params: self.params.with(names.params),
            parts: self.parts.with(names.parts),
            bodies: self.bodies.with(names.bodies),
            features: self.features.with(names.features),
            sketches: self.sketches.with(names.sketches),
            occurrences: self.occurrences.with(names.occurrences),
            mates: self.mates.with(names.mates),
            requirements: self.requirements.with(names.requirements),
            outputs: self.outputs.with(names.outputs),
        }
    }

    fn has(&self, item: ItemId) -> bool {
        match item {
            ItemId::Model => true,
            ItemId::Param(own) => self.params.has(own),
            ItemId::Sketch(own) => self.sketches.has(own),
            ItemId::Feature(own) => self.features.has(own),
            ItemId::Part(own) => self.parts.has(own),
            ItemId::Body(own) => self.bodies.has(own),
            ItemId::Occurrence(own) => self.occurrences.has(own),
            ItemId::Mate(own) => self.mates.has(own),
            ItemId::Requirement(own) => self.requirements.has(own),
            ItemId::Output(own) => self.outputs.has(own),
        }
    }
}

fn formula_error(of: &str, why: FormulaError) -> ModelError {
    ModelError::Formula { of: of.into(), why }
}

fn has_face(part: &PlannedPart, face: &FaceName, by: &Key) -> Result<(), ModelError> {
    let Some(body) = part.single_body() else {
        return Err(ModelError::MultiBodyReference {
            by: by.clone(),
            part: part.name.clone(),
        });
    };
    if body.face_owners().contains(face.feature_name()) {
        Ok(())
    } else {
        Err(ModelError::Missing {
            by: by.to_string(),
            name: format!("face {face} on part {}", part.name),
        })
    }
}

impl ParametricModel {
    /// Checks that all of it fits together. Nobody has looked at its requirements yet
    pub fn new(name: Key, own: ModelParts) -> Result<Self, ModelError> {
        own.check()?;
        let status = own
            .requirements
            .iter()
            .map(|req| Status::initial(&req.check))
            .collect();
        Ok(Self {
            name,
            assembly: AssemblyPlan::default(),
            ids: Ids::default().with(&own),
            own,
            status,
            noted: Vec::new(),
            source_names: BTreeSet::new(),
        })
    }

    /// The name of the model
    pub fn name(&self) -> &Key {
        &self.name
    }

    /// Its parameters with their equations and values
    pub fn parameters(&self) -> &Parameters {
        &self.own.parameters
    }

    /// Its parts
    pub fn parts(&self) -> &[PlannedPart] {
        &self.own.parts
    }

    /// A part by name
    pub fn part(&self, name: &Key) -> Option<&PlannedPart> {
        self.own.parts.iter().find(|own| own.name == *name)
    }

    /// The parts at their places
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.own.occurrences
    }

    /// What holds the occurrences together
    pub fn mates(&self) -> &[PlannedMate] {
        &self.own.mates
    }

    /// The files that it gives
    pub fn outputs(&self) -> &[PlannedOutput] {
        &self.own.outputs
    }

    /// The id of a parameter
    pub fn param_id(&self, name: &Key) -> Option<ParamId> {
        self.ids.params.get(name)
    }

    /// The step of a part as a choice selects it now. None for a step that only another definition
    /// has, although that one has an id
    pub(crate) fn selected_step(&self, part: &Key, body: &Key, step: &Key) -> Option<PartStep<'_>> {
        let steps = self.part(part)?.steps().into_iter();
        let mut named = steps.filter(|own| own.body == body && own.name == step);
        named.next()
    }

    /// The notes about what the model has with the selections of now
    pub(crate) fn selected_notes(&self) -> impl Iterator<Item = &Transfer> {
        let step_of = |(part, body, step): &(Key, Key, Key)| self.selected_step(part, body, step);
        self.noted.iter().filter(move |note| match note.of {
            ItemId::Body(own) => self.ids.bodies.name_of(own).is_some_and(|(part, body)| {
                let part = self.part(part);
                part.is_some_and(|own| own.body_names().any(|name| name == body))
            }),
            ItemId::Feature(own) => self.ids.features.name_of(own).and_then(step_of).is_some(),
            ItemId::Sketch(own) => {
                let step = self.ids.sketches.name_of(own).and_then(step_of);
                step.is_some_and(|own| own.has_sketch)
            }
            ItemId::Model
            | ItemId::Param(_)
            | ItemId::Part(_)
            | ItemId::Occurrence(_)
            | ItemId::Mate(_)
            | ItemId::Requirement(_)
            | ItemId::Output(_) => true,
        })
    }

    /// The id of a named body within a part, which can be one that a choice does not select now
    pub fn body_id(&self, part: &Key, body: &Key) -> Option<BodyId> {
        self.ids.bodies.get(&(part.clone(), body.clone()))
    }

    /// The id of a step of a named body within a part, which can be one that a choice does not
    /// select now
    pub fn feature_id(&self, part: &Key, body: &Key, step: &Key) -> Option<FeatureId> {
        self.ids
            .features
            .get(&(part.clone(), body.clone(), step.clone()))
    }

    /// The id of the sketch that a step of a named body within a part has, which can be one that a
    /// choice does not select now
    pub fn sketch_id(&self, part: &Key, body: &Key, step: &Key) -> Option<SketchId> {
        self.ids
            .sketches
            .get(&(part.clone(), body.clone(), step.clone()))
    }

    /// The id of an occurrence
    pub fn occurrence_id(&self, name: &Key) -> Option<OccurrenceId> {
        self.ids.occurrences.get(name)
    }

    /// The id of a mate
    pub fn mate_id(&self, name: &Key) -> Option<MateId> {
        self.ids.mates.get(name)
    }

    /// The id of a requirement
    pub fn requirement_id(&self, name: &Key) -> Option<RequirementId> {
        self.ids.requirements.get(name)
    }

    /// The id of an output
    pub fn output_id(&self, name: &Key) -> Option<OutputId> {
        self.ids.outputs.get(name)
    }

    /// What a person calls something in the model, such as `hole of plate`. None for a thing that is
    /// not there any more
    pub fn name_of(&self, item: ItemId) -> Option<String> {
        let ids = &self.ids;
        let is_single_same = |part: &Key, body: &Key| {
            part == body && self.part(part).is_some_and(|p| !p.is_multi_body())
        };
        let stepped = |own: Option<&(Key, Key, Key)>| {
            own.map(|(part, body, step)| {
                if is_single_same(part, body) {
                    format!("{step} of {part}")
                } else {
                    format!("{step} of {body} in {part}")
                }
            })
        };
        let body_named = |own: Option<&(Key, Key)>| {
            own.map(|(part, body)| {
                if is_single_same(part, body) {
                    part.to_string()
                } else {
                    format!("{body} of {part}")
                }
            })
        };
        let named = |own: Option<&Key>| own.map(Key::to_string);
        match item {
            ItemId::Model => Some(self.name.to_string()),
            ItemId::Param(own) => named(ids.params.name_of(own)),
            ItemId::Sketch(own) => stepped(ids.sketches.name_of(own)),
            ItemId::Feature(own) => stepped(ids.features.name_of(own)),
            ItemId::Part(own) => named(ids.parts.name_of(own)),
            ItemId::Body(own) => body_named(ids.bodies.name_of(own)),
            ItemId::Occurrence(own) => named(ids.occurrences.name_of(own)),
            ItemId::Mate(own) => named(ids.mates.name_of(own)),
            ItemId::Requirement(own) => named(ids.requirements.name_of(own)),
            ItemId::Output(own) => named(ids.outputs.name_of(own)),
        }
    }

    /// Its requirements, each with what is known about it for the model as it is now
    pub fn requirements(&self) -> impl ExactSizeIterator<Item = (&PlannedRequirement, &Status)> {
        self.own.requirements.iter().zip(&self.status)
    }

    /// What is known about one requirement
    pub fn status(&self, requirement: &Key) -> Result<&Status, ModelError> {
        Ok(&self.status[self.requirement(requirement)?])
    }

    /// Checks still awaiting a successful measurement, including outside claims
    ///
    /// None left does not make a verified design, as a model says nothing about what it leaves out
    pub fn open_requirements(&self) -> impl Iterator<Item = (&PlannedRequirement, &Status)> {
        self.requirements().filter(|(_, status)| status.is_open())
    }

    fn requirement(&self, name: &Key) -> Result<usize, ModelError> {
        let found = self
            .own
            .requirements
            .iter()
            .position(|own| own.name == *name);
        found.ok_or_else(|| ModelError::Missing {
            by: self.name.to_string(),
            name: format!("requirement {name}"),
        })
    }

    /// The model after a change, which has no verdict of the model before it
    fn changed(&self, own: ModelParts, change: &str) -> Result<Self, ModelError> {
        own.check()?;
        self.assembly.check(&own)?;
        let known: BTreeMap<&Key, &Status> = self
            .requirements()
            .map(|(own, status)| (&own.name, status))
            .collect();
        let after =
            |name: &Key, check: &Check| match (Status::initial(check), known.get(name).copied()) {
                (Status::Unchecked, Some(before)) if *before != Status::Declared => {
                    before.clone().after(change)
                }
                (initial, _) => initial,
            };
        let status = own
            .requirements
            .iter()
            .map(|own| after(&own.name, &own.check))
            .collect();
        let ids = self.ids.with(&own);
        let noted = self.noted.iter().filter(|note| ids.has(note.of));
        Ok(Self {
            name: self.name.clone(),
            status,
            assembly: self.assembly.clone(),
            noted: noted.cloned().collect(),
            source_names: self.source_names.clone(),
            own,
            ids,
        })
    }

    /// Invalidates all answers when the surrounding project inputs change
    pub fn invalidate_verdicts(&mut self, change: &str) {
        for status in &mut self.status {
            *status = status.clone().after(change);
        }
    }

    /// Adds a named output and invalidates earlier verdicts
    pub fn with_output(&self, output: PlannedOutput) -> Result<Self, ModelError> {
        let mut own = self.own.clone();
        own.outputs.push(output);
        self.changed(own, "added an output")
    }

    /// The model with another number or equation for a parameter
    pub fn with_parameter(&self, name: &Key, formula: Formula) -> Result<Self, ModelError> {
        self.with_edits(&[Edit::Parameter(name.clone(), formula)])
    }

    /// Switch a choice, re-solve the equations, and invalidate previous verdicts.
    pub fn with_choice(&self, name: &Key, selected: &str) -> Result<Self, ModelError> {
        self.with_edits(&[Edit::Choice(name.clone(), selected.into())])
    }

    /// The model after several changes at once
    ///
    /// The equations are solved only for the final values, so an equation may have no value after
    /// some of the changes alone
    pub fn with_edits(&self, edits: &[Edit]) -> Result<Self, ModelError> {
        if edits.is_empty() {
            return Ok(self.clone());
        }
        let names: Vec<_> = edits.iter().map(|edit| edit.name().as_str()).collect();
        let changes: Vec<_> = edits.iter().map(Edit::to_string).collect();
        let parameters = self.own.parameters.edited(edits);
        let parameters = parameters.map_err(|why| formula_error(&names.join(", "), why))?;
        let parts = self.own.parts.iter().cloned();
        let parts = parts.map(|part| part.switched(&parameters));
        let own = ModelParts {
            parts: parts.collect::<Result<_, _>>()?,
            parameters,
            ..self.own.clone()
        };
        self.changed(own, &changes.join(", "))
    }

    /// The model with another name for a parameter, which all equations and sizes follow. It keeps
    /// its id
    pub fn with_parameter_renamed(&self, from: &Key, to: &Key) -> Result<Self, ModelError> {
        let mut own = self.own.clone();
        let parameters = own.parameters.renamed(from, to);
        own.parameters = parameters.map_err(|why| formula_error(from.as_str(), why))?;
        let mut known = Self {
            ids: Ids {
                params: self.ids.params.clone().renamed(from, to.clone()),
                ..self.ids.clone()
            },
            ..self.clone()
        };
        for formula in own.formulas_mut().chain(known.assembly.formulas_mut()) {
            *formula = formula.renamed(from, to);
        }
        known.changed(own, &format!("{from} renamed to {to}"))
    }

    /// The model with one more step at the end of a single-body part
    pub fn with_feature(&self, part: &Key, feature: PlannedFeature) -> Result<Self, ModelError> {
        let existing = self.own.part(part, &feature.name)?;
        let Some(body) = existing.single_body() else {
            return Err(ModelError::MultiBodyReference {
                by: feature.name,
                part: part.clone(),
            });
        };
        self.with_body_feature(part, &body.name.clone(), feature)
    }

    /// The model with one more step at the end of one named body within a part
    pub fn with_body_feature(
        &self,
        part: &Key,
        body: &Key,
        feature: PlannedFeature,
    ) -> Result<Self, ModelError> {
        let existing = self.own.part(part, &feature.name)?;
        if existing.body(body).is_none() {
            return Err(ModelError::Missing {
                by: feature.name.to_string(),
                name: format!("body {body} of {part}"),
            });
        }
        let change = if existing.is_multi_body() {
            format!("{} added to {body} of {part}", feature.name)
        } else {
            format!("{} added to {part}", feature.name)
        };
        let mut own = self.own.clone();
        for known in own.parts.iter_mut().filter(|own| own.name == *part) {
            for target in known.bodies_mut().filter(|own| own.name == *body) {
                target.then.push(feature.clone());
            }
        }
        self.changed(own, &change)
    }

    /// The model without a later step of a single-body part. Fails when something still needs a face of it
    pub fn without_feature(&self, part: &Key, feature: &Key) -> Result<Self, ModelError> {
        let existing = self.own.part(part, feature)?;
        let Some(body) = existing.single_body() else {
            return Err(ModelError::MultiBodyReference {
                by: feature.clone(),
                part: part.clone(),
            });
        };
        self.without_body_feature(part, &body.name.clone(), feature)
    }

    /// The model without a later step of a named body within a part
    pub fn without_body_feature(
        &self,
        part: &Key,
        body: &Key,
        feature: &Key,
    ) -> Result<Self, ModelError> {
        let existing = self.own.part(part, feature)?;
        let Some(target) = existing.body(body) else {
            return Err(ModelError::Missing {
                by: feature.to_string(),
                name: format!("body {body} of {part}"),
            });
        };
        if !target.then.iter().any(|own| own.name == *feature) {
            return Err(ModelError::Missing {
                by: part.to_string(),
                name: format!("later step {feature}"),
            });
        }
        let change = if existing.is_multi_body() {
            format!("{feature} removed from {body} of {part}")
        } else {
            format!("{feature} removed from {part}")
        };
        let mut own = self.own.clone();
        for known in own.parts.iter_mut().filter(|own| own.name == *part) {
            for target in known.bodies_mut().filter(|own| own.name == *body) {
                target.then.retain(|own| own.name != *feature);
            }
        }
        self.changed(own, &change)
    }

    /// The model with the word of somebody outside on a requirement that no rebuild can measure
    ///
    /// It is kept as [`Status::Claimed`] with their name, and verifies nothing. It is about this
    /// version alone. The next change makes it [`Status::Invalidated`]
    pub fn with_claim(
        &self,
        requirement: &Key,
        by: &str,
        claim: Result<(), String>,
    ) -> Result<Self, ModelError> {
        let row = self.requirement(requirement)?;
        if self.status[row] == Status::Declared {
            return Err(ModelError::Declaration {
                name: requirement.clone(),
            });
        }
        if self.own.requirements[row].check != Check::Outside {
            let name = requirement.clone();
            return Err(ModelError::Measured { name });
        }
        let mut next = self.clone();
        next.status[row] = match claim {
            Ok(()) => Status::Claimed { by: by.into() },
            Err(reason) => Status::Failed {
                by: Checker::Outside(by.into()),
                reason,
            },
        };
        Ok(next)
    }

    /// The model with a note about something that did not get into it as it was, such as what a
    /// reader of a file could not take over
    pub fn with_note(mut self, note: Transfer) -> Result<Self, ModelError> {
        if !self.ids.has(note.of) {
            return Err(ModelError::NoItem(note.of));
        }
        self.noted.push(note);
        Ok(self)
    }

    /// The model with the parameters that a new line of its source can name
    pub fn with_source_names(mut self, names: BTreeSet<Key>) -> Self {
        self.source_names = names;
        self
    }

    /// The parameters whose name means the same in a new line of the source. All others have a name
    /// that only this model has, or none that can be told apart. Empty without a source
    pub fn source_names(&self) -> &BTreeSet<Key> {
        &self.source_names
    }

    /// Drops stored invalidation notes for the named requirements without changing item IDs
    pub fn clear_verdict_notes(&mut self, requirements: &BTreeSet<Key>) {
        if requirements.is_empty() {
            return;
        }
        let cleared: BTreeSet<ItemId> = requirements
            .iter()
            .filter_map(|name| self.requirement_id(name).map(ItemId::Requirement))
            .collect();
        self.noted.retain(|note| {
            !(note.what == IntentKind::Verdicts
                && note.outcome == Outcome::Invalidated
                && cleared.contains(&note.of))
        });
    }

    /// What did not get into this model as it was: all that an imported solid never had, the
    /// verdicts that a change took away, and the [notes](Self::with_note), also those about what a
    /// choice does not select now
    pub fn transfers(&self) -> Vec<Transfer> {
        self.own_transfers()
            .chain(self.noted.iter().cloned())
            .collect()
    }

    /// The transfers about what the model has with the selections of now
    pub(crate) fn selected_transfers(&self) -> Vec<Transfer> {
        self.own_transfers()
            .chain(self.selected_notes().cloned())
            .collect()
    }

    fn own_transfers(&self) -> impl Iterator<Item = Transfer> {
        let imported = self.own.parts.iter().flat_map(|part| {
            let bodies = part.bodies().filter_map(|body| {
                let is_imported = body.first.origin() == Origin::Imported;
                is_imported.then_some((&body.name, &body.first.name))
            });
            let recipes = part
                .recipes()
                .filter_map(|(name, body)| body.has_fixed_faces().then_some((name, &body.name)));
            bodies.chain(recipes).filter_map(|(body, first)| {
                let id = self.feature_id(&part.name, body, first)?;
                Some(ItemId::Feature(id))
            })
        });
        let imported = imported.flat_map(|of| {
            [
                (IntentKind::Features, Outcome::Fixed),
                (IntentKind::Sketches, Outcome::Missing),
                (IntentKind::Equations, Outcome::Missing),
                (IntentKind::Requirements, Outcome::Missing),
            ]
            .map(|(what, outcome)| Transfer {
                what,
                of,
                origin: Origin::Imported,
                outcome,
                why: "it came as finished faces".into(),
            })
        });
        let gone = self.requirements().filter_map(|(own, status)| {
            let Status::Invalidated { by, by_change, .. } = status else {
                return None;
            };
            Some(Transfer {
                what: IntentKind::Verdicts,
                of: ItemId::Requirement(self.requirement_id(&own.name)?),
                origin: by.origin(),
                outcome: Outcome::Invalidated,
                why: format!("nobody checked it since the change {by_change}"),
            })
        });
        imported.chain(gone)
    }

    /// What another number for a parameter changes
    pub fn affected_by(&self, parameter: &Key) -> Result<Affected, ModelError> {
        let own = &self.own;
        let known = own.parameters.value(parameter);
        known.map_err(|why| formula_error(parameter.as_str(), why))?;
        let parameters = own.parameters.driven_by(parameter);
        let mut found = Affected::default();
        let mut moved_faces = BTreeMap::new();
        let mut placed_parts = BTreeSet::new();
        for part in &own.parts {
            if part.placement_driven(&parameters) {
                placed_parts.insert(part.name.clone());
            }
            for (body, step) in part.driven_recipes(&parameters) {
                found
                    .features
                    .insert((part.name.clone(), body.clone(), step.clone()));
            }
            for body in part.bodies() {
                moved_faces
                    .entry(&part.name)
                    .or_insert_with(BTreeSet::new)
                    .extend(body.moved_faces(&parameters));
                for (name, driving, faces) in body.driven() {
                    let is_moved = |face: &&FaceName| {
                        found.features.iter().any(|(owner, owner_body, own)| {
                            *owner == part.name
                                && *owner_body == body.name
                                && own.as_str() == face.feature_name()
                        })
                    };
                    if !driving.is_disjoint(&parameters) || faces.iter().any(is_moved) {
                        found
                            .features
                            .insert((part.name.clone(), body.name.clone(), name.clone()));
                    }
                }
            }
        }
        let is_moved = |part: &Key, face: &FaceName| {
            moved_faces
                .get(part)
                .is_some_and(|owners| owners.contains(face.feature_name()))
                || found
                    .features
                    .iter()
                    .any(|(owner, _, own)| owner == part && own.as_str() == face.feature_name())
        };
        let is_driven = |formulas: Vec<&Formula>| {
            let mut all = formulas.into_iter();
            all.any(|own| !own.parameters().is_disjoint(&parameters))
        };
        let part_of = |occurrence: &Key| {
            let mut all = own.occurrences.iter();
            all.find(|own| own.name == *occurrence).map(|own| &own.part)
        };
        let mates = own.mates.iter().filter(|mate| {
            is_driven(mate.sizes().iter().map(|own| own.formula).collect())
                || [&mate.stays, &mate.moves].into_iter().any(|side| {
                    let part = part_of(&side.of);
                    placed_parts.contains(part.unwrap_or(&side.of))
                        || part.is_some_and(|part| is_moved(part, &side.face))
                })
        });
        let mates: BTreeSet<Key> = mates.map(|own| own.name.clone()).collect();
        let displaced = own.displaced_by(&mates);
        let is_reshaped = |part: &Key| found.features.iter().any(|(owner, _, _)| owner == part);
        // a name is an occurrence, or a part in a model without any
        let is_placed_anew = |name: &Key| {
            let part = part_of(name).unwrap_or(name);
            placed_parts.contains(part) || displaced.contains(name) || is_reshaped(part)
        };
        let assembly_changed = self.assembly.driven_by(&parameters, |part| {
            placed_parts.contains(part) || is_reshaped(part)
        });
        let requirements = own.requirements.iter().filter(|own| {
            (assembly_changed && matches!(own.check, Check::Outside))
                || !own.check.parameters().is_disjoint(&parameters)
                || own.check.geometry().is_some_and(|(part, faces)| {
                    if faces.is_empty() {
                        is_reshaped(part)
                    } else {
                        faces.iter().any(|face| is_moved(part, face))
                    }
                })
                || own.check.placed().into_iter().any(is_placed_anew)
        });
        let requirements = requirements.map(|own| own.name.clone()).collect();
        Ok(Affected {
            parameters,
            features: found.features,
            mates,
            requirements,
        })
    }
}
