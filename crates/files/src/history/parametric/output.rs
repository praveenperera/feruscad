//! The files that a model gives, and what became of everything in it on the way there

use std::collections::HashMap;

use feruscad_kernel::{InspectError, Painted, Placement, ShapeErrorKind, Solid, Surface};
use thiserror::Error;

use super::{
    IntentKind, ItemId, Key, Member, OutputId, ParametricModel, PlannedBody, PlannedPart,
    PlannedTransform, Rebuilt, RebuiltBody, RebuiltPart,
};
use crate::fcstd::authored;
use crate::history::{Origin, Outcome, Transfer};
use crate::{
    BadStepId, FcstdAssemblyReport, FcstdFile, FcstdModel, FcstdRelationshipSource,
    FcstdWriteError, KeptPart, NameError, PartName, RoundFaces, StepChild, StepCopy, StepGroup,
    StepId, StepPart, StepSchema, StepWriteError, write_step,
};

/// A file that a model gives
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedOutput {
    /// Its name
    pub name: Key,
    /// What it is
    pub format: OutputFormat,
}

/// The formats that a model can be written in
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    /// Finished faces for any CAD program
    Step(StepSchema),
    /// Sketches and features that FreeCAD builds again
    FreeCad,
}

impl OutputFormat {
    /// Its name in a feature graph
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Step(StepSchema::Ap214) => "step_ap214",
            Self::Step(StepSchema::Ap242) => "step_ap242",
            Self::FreeCad => "fcstd",
        }
    }
}

/// A finished file of a model, with what became of each thing in the model
///
/// The file says nothing about whether the model was checked. Whoever opens it has to check again
#[derive(Clone, Debug)]
pub struct WrittenOutput {
    /// Which output of the model it is
    pub id: OutputId,
    /// Which one that is
    pub planned: PlannedOutput,
    /// The contents of the file
    pub bytes: Vec<u8>,
    /// What became of every part, step, sketch, parameter, occurrence, mate and requirement
    pub transfers: Vec<Transfer>,
    /// What holds the parts of a FreeCAD document at their places. None for other formats
    pub assembly: Option<FcstdAssemblyReport>,
}

/// How to handle an unrepresentable construction step
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryMode {
    /// Permit checked fixed solids and describe all lost dependencies
    AllowFixed,
    /// Refuse to produce a file that loses editable construction history
    Strict,
}

/// Why there is no file
#[derive(Debug, Error)]
pub enum OutputError {
    /// Editable history or a checked replacement could not be written
    #[error("cannot transfer construction history: {0}")]
    History(String),
    /// The model gives no file with this name
    #[error("the model has no output {0}")]
    Missing(Key),
    /// A name that the file cannot have
    #[error(transparent)]
    Name(#[from] NameError),
    /// An id that the file cannot have
    #[error(transparent)]
    Id(#[from] BadStepId),
    /// A shape that no CAD program could read
    #[error(transparent)]
    Step(#[from] StepWriteError),
    /// A model that FreeCAD could not read
    #[error(transparent)]
    FreeCad(#[from] FcstdWriteError),
    /// A solid whose faces cannot be told apart
    #[error(transparent)]
    Inspect(#[from] InspectError),
}

/// Collects what became of each thing
struct Told<'a> {
    model: &'a ParametricModel,
    all: Vec<Transfer>,
}

impl Told<'_> {
    fn say(
        &mut self,
        what: IntentKind,
        of: Option<ItemId>,
        origin: Origin,
        outcome: Outcome,
        why: &str,
    ) {
        // everything in a model has an id, as nothing gets into one without
        self.all.extend(of.map(|of| Transfer {
            what,
            of,
            origin,
            outcome,
            why: why.into(),
        }));
    }

    /// What is about the whole model, and what no format here has
    fn common(&mut self, format: OutputFormat, assembly: Option<&FcstdAssemblyReport>) {
        let model = self.model;
        for (name, _) in model.parameters().formulas() {
            let of = model.param_id(name).map(ItemId::Param);
            let what = IntentKind::Equations;
            let (outcome, why) = match format {
                OutputFormat::Step(_) => (
                    Outcome::Unsupported,
                    "each size is a number of its own in the file",
                ),
                OutputFormat::FreeCad => (
                    Outcome::Translated,
                    "a variable in Parameters, with formulas on editable features",
                ),
            };
            self.say(what, of, Origin::Authored, outcome, why);
        }
        if model.printer().is_some() {
            self.say(
                IntentKind::Requirements,
                Some(ItemId::Model),
                Origin::Authored,
                Outcome::Unsupported,
                "printer calibration is evaluated but the profile is not stored",
            );
        }
        for part in model.parts().iter().filter(|p| p.print.is_some()) {
            self.say(
                IntentKind::Requirements,
                Some(ItemId::Model),
                Origin::Authored,
                Outcome::Unsupported,
                &format!("print orientation of {} is not stored", part.name),
            );
        }
        for part in model.parts().iter().filter(|p| p.print_settings.is_some()) {
            self.say(
                IntentKind::Requirements,
                Some(ItemId::Model),
                Origin::Authored,
                Outcome::Unsupported,
                &format!("print settings of {} are not stored", part.name),
            );
        }
        for own in model.mates() {
            let of = model.mate_id(&own.name).map(ItemId::Mate);
            let source = FcstdRelationshipSource::Mate(own.name.clone());
            let fixed = "the parts are at the places that it gave, and nothing holds them there";
            let (outcome, why) = match assembly.map(|own| own.why_unsupported(&source)) {
                None => (Outcome::Fixed, fixed.to_owned()),
                Some(Some(why)) => (Outcome::Fixed, format!("{fixed}: {why}")),
                Some(None) => (
                    Outcome::Translated,
                    "a native joint that the assembly solver of FreeCAD keeps".to_owned(),
                ),
            };
            self.say(IntentKind::Mates, of, Origin::Authored, outcome, &why);
        }
        for (own, status) in model.requirements() {
            let of = model.requirement_id(&own.name).map(ItemId::Requirement);
            let why = "the file does not say what the part is for";
            let (what, outcome) = (IntentKind::Requirements, Outcome::Unsupported);
            self.say(what, of, Origin::Authored, outcome, why);
            if let Some(by) = status.answered_by() {
                let why = "it counts for this model alone, so the file has to be checked anew";
                let (what, outcome) = (IntentKind::Verdicts, Outcome::Unsupported);
                self.say(what, of, by.origin(), outcome, why);
            }
        }
    }

    fn place(&mut self, occurrence: &Key, outcome: Outcome, why: &str) {
        let of = self.model.occurrence_id(occurrence).map(ItemId::Occurrence);
        self.say(IntentKind::Places, of, Origin::Authored, outcome, why);
    }

    fn body(&mut self, part: &Key, body: &PlannedBody, outcome: Outcome, why: &str) {
        let of = self.model.body_id(part, &body.name).map(ItemId::Body);
        let origin = body.first.origin();
        self.say(IntentKind::Geometry, of, origin, outcome, why);
    }

    fn step(
        &mut self,
        part: &Key,
        body: &PlannedBody,
        member: Member<'_>,
        outcome: Outcome,
        why: &str,
    ) {
        let Member { name, origin, .. } = member;
        let of = self.model.feature_id(part, &body.name, name);
        let of = of.map(ItemId::Feature);
        self.say(IntentKind::Features, of, origin, outcome, why);
    }

    fn sketch(
        &mut self,
        part: &Key,
        body: &PlannedBody,
        member: Member<'_>,
        outcome: Outcome,
        why: &str,
    ) {
        let Member { name, origin, .. } = member;
        let of = self.model.sketch_id(part, &body.name, name);
        let of = of.map(ItemId::Sketch);
        self.say(IntentKind::Sketches, of, origin, outcome, why);
    }
}

fn is_flat(solid: &Solid) -> Result<bool, InspectError> {
    let topology = solid.topology()?;
    let mut faces = topology.faces().iter();
    Ok(faces.all(|own| matches!(own.surface(), Surface::Flat { .. })))
}

impl RebuiltBody {
    /// Checks the rebuilt geometry against a nominal solid in the same local coordinates
    pub fn matches_solid(&self, verified: &Solid) -> bool {
        let actual = self.solid.as_ref();
        if actual.is_same_as(verified) {
            return true;
        }
        let (a, b) = (actual.bounds(), verified.bounds());
        let (ap, bp) = (actual.volume_props(), verified.volume_props());
        let tol = 1e-6 * bp.volume.abs().max(1.0);
        if a.low.distance_to(b.low) > 1e-6
            || a.high.distance_to(b.high) > 1e-6
            || (ap.volume - bp.volume).abs() > tol
            || ap.center.distance_to(bp.center) > 1e-5
        {
            return false;
        }
        // symmetric difference catches equal-volume, equal-center rearrangements
        let excess = |left: &Solid, right: &Solid| match left.cut(right) {
            Ok(diff) => diff.volume() <= tol,
            Err(err) if err.kind == ShapeErrorKind::Nothing => true,
            Err(_) => false,
        };
        excess(actual, verified) && excess(verified, actual)
    }
}

impl RebuiltPart {
    /// Checks a single-body part's rebuilt geometry against a nominal solid in local coordinates
    pub fn matches_solid(&self, verified: &Solid) -> bool {
        self.single_body()
            .is_some_and(|body| body.matches_solid(verified))
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ConstructionScope {
    Assembly,
    Definition,
}

impl PlannedBody {
    pub(crate) fn uses_freecad_spreadsheet(&self) -> bool {
        self.non_extrusion().is_some() || self.has_pattern() || self.has_mechanical()
    }
}

impl Rebuilt {
    /// Writes editable history for a checked assembly with one occurrence and body per part
    ///
    /// Each nominal solid must match its rebuilt definition. The assembly supplies the
    /// original labels, placements and colors, including names that differ from model keys
    pub fn write_editable_freecad(
        &self,
        assembly: &FcstdModel,
        keys: &HashMap<PartName, Key>,
    ) -> Result<(FcstdFile, Vec<Transfer>), OutputError> {
        self.write_editable_freecad_assembly(assembly, keys, HistoryMode::Strict)
    }

    /// Checks all bodies against the verified assembly and applies the requested
    /// policy to its joints and placement expressions. Construction stays editable.
    pub fn write_editable_freecad_assembly(
        &self,
        assembly: &FcstdModel,
        keys: &HashMap<PartName, Key>,
        mode: HistoryMode,
    ) -> Result<(FcstdFile, Vec<Transfer>), OutputError> {
        self.checked_freecad(assembly, keys, ConstructionScope::Assembly, mode)
    }

    /// Writes one editable definition in local coordinates, outside its assembly mates
    pub fn write_editable_freecad_part(
        &self,
        document: &FcstdModel,
        key: Key,
    ) -> Result<(FcstdFile, Vec<Transfer>), OutputError> {
        let [part] = document.parts.as_slice() else {
            return Err(OutputError::History(format!("{key}: expected one part")));
        };
        if part.place != Placement::STILL {
            return Err(OutputError::History(format!(
                "{key}: expected local coordinates"
            )));
        }
        let keys = HashMap::from([(part.name.clone(), key)]);
        self.checked_freecad(
            document,
            &keys,
            ConstructionScope::Definition,
            HistoryMode::Strict,
        )
    }

    fn checked_freecad(
        &self,
        assembly: &FcstdModel,
        keys: &HashMap<PartName, Key>,
        scope: ConstructionScope,
        mode: HistoryMode,
    ) -> Result<(FcstdFile, Vec<Transfer>), OutputError> {
        let model = self.model();
        self.require_editable(scope)?;
        let file = authored::editable(self, assembly, keys, scope, mode)?;
        let mut told = Told {
            model,
            all: Vec::new(),
        };
        for (plan, part) in model.parts().iter().zip(self.parts()) {
            for (body_plan, body) in plan.bodies().zip(part.bodies()) {
                freecad_body(&plan.name, body_plan, body, &[], &mut told)?;
            }
        }
        let position = match scope {
            ConstructionScope::Assembly => "placed at the verified assembly position",
            ConstructionScope::Definition => "in the part's local coordinates",
        };
        for own in model.occurrences() {
            let driven = matches!(scope, ConstructionScope::Definition)
                && model
                    .parts()
                    .iter()
                    .find(|p| p.name == own.part)
                    .is_some_and(PlannedPart::has_driven_placement);
            let source = FcstdRelationshipSource::Placement(own.name.clone());
            if let Some(why) = file.assembly.why_unsupported(&source) {
                told.place(&own.name, Outcome::Fixed, why);
            } else if driven {
                told.place(
                    &own.name,
                    Outcome::Unsupported,
                    "parametric placement omitted in local part coordinates",
                );
            } else {
                told.place(&own.name, Outcome::Translated, position);
            }
        }
        told.common(OutputFormat::FreeCad, Some(&file.assembly));
        told.all.extend(model.noted.iter().cloned());
        Ok((file, told.all))
    }

    fn require_editable(&self, scope: ConstructionScope) -> Result<(), OutputError> {
        let model = self.model();
        if let Some(part) = model.parts().iter().find(|p| p.wave2e_body().is_some()) {
            return Err(OutputError::History(format!(
                "{}: {}",
                part.name,
                authored::WAVE_LOSS
            )));
        }
        if matches!(scope, ConstructionScope::Definition) && !model.mates().is_empty() {
            return Err(OutputError::History(
                "mates would become fixed placements".into(),
            ));
        }
        if let Some(loss) = model.noted.iter().find(|note| {
            note.outcome.is_loss()
                && match note.what {
                    IntentKind::Verdicts | IntentKind::Requirements => false,
                    IntentKind::Choices => !note.is_fixed_choice(),
                    IntentKind::Places | IntentKind::Mates => {
                        matches!(scope, ConstructionScope::Assembly)
                    }
                    _ => true,
                }
        }) {
            return Err(OutputError::History(loss.why.clone()));
        }
        Ok(())
    }

    /// Writes one of the outputs of the model
    ///
    /// The ids of parts and occurrences go into a STEP file, so that they are the same in the next
    /// version of it
    pub fn write(&self, output: &Key) -> Result<WrittenOutput, OutputError> {
        self.write_with_history(output, HistoryMode::AllowFixed)
    }

    /// Writes a named output under the requested construction history policy
    pub fn write_with_history(
        &self,
        output: &Key,
        mode: HistoryMode,
    ) -> Result<WrittenOutput, OutputError> {
        let model = self.model();
        let planned = model.outputs().iter().find(|own| own.name == *output);
        let (Some(planned), Some(id)) = (planned, model.output_id(output)) else {
            return Err(OutputError::Missing(output.clone()));
        };
        let mut told = Told {
            model,
            all: Vec::new(),
        };
        if mode == HistoryMode::Strict {
            if planned.format != OutputFormat::FreeCad {
                return Err(OutputError::History(
                    "STEP has no editable construction history".into(),
                ));
            }
            self.require_editable(ConstructionScope::Assembly)?;
        }
        let (bytes, assembly) = match planned.format {
            OutputFormat::Step(schema) => (self.step_file(schema, &mut told)?, None),
            OutputFormat::FreeCad => {
                let (bytes, assembly) = self.freecad_file(&mut told, mode)?;
                (bytes, Some(assembly))
            }
        };
        told.common(planned.format, assembly.as_ref());
        told.all.extend(model.noted.iter().cloned());
        Ok(WrittenOutput {
            id,
            planned: planned.clone(),
            bytes,
            transfers: told.all,
            assembly,
        })
    }

    /// The places of a part, each with the name of its occurrence
    fn places_of(&self, row: usize) -> Vec<(&Key, Placement)> {
        let own = self.placed().iter().filter(|own| own.part == row);
        own.map(|own| (&own.name, own.place)).collect()
    }

    fn step_file(&self, schema: StepSchema, told: &mut Told) -> Result<Vec<u8>, OutputError> {
        let model = self.model();
        let part_shapes: Vec<Vec<Painted>> = self
            .parts()
            .iter()
            .map(|part| part.bodies().map(|body| body.solid.painted()).collect())
            .collect();
        let id = |text: Option<String>, name: &Key| -> Result<StepId, BadStepId> {
            text.unwrap_or_else(|| name.to_string()).parse()
        };
        let mut children = Vec::new();
        for (row, (own, shapes)) in self.parts().iter().zip(&part_shapes).enumerate() {
            let places = self.places_of(row);
            if let Some(body) = own.single_body()
                && body.name == own.name
            {
                let body_id = model
                    .body_id(&own.name, &body.name)
                    .map(|own| own.to_string());
                let definition = id(body_id, &own.name)?;
                let copies = places.into_iter().map(|(name, place)| {
                    // without occurrences the part is there once, as itself
                    let copy = model.occurrence_id(name);
                    let id = match copy {
                        Some(copy) => copy.to_string().parse()?,
                        None => definition.clone(),
                    };
                    Ok(StepCopy { id, place })
                });
                children.push(StepChild::Kept(KeptPart {
                    name: own.name.as_str().parse()?,
                    shape: &shapes[0],
                    copies: copies.collect::<Result<_, BadStepId>>()?,
                    definition,
                }));
            } else {
                // keep multi-body parts as grouped independent named bodies, never merged, with
                // stable occurrence/body identities across both 1 and N placements
                for (occ_name, place) in places {
                    let occ_id = model.occurrence_id(occ_name).map(|own| own.to_string());
                    let group_id = id(occ_id, occ_name)?;
                    let mut group_children = Vec::with_capacity(shapes.len());
                    for (body, shape) in own.bodies().zip(shapes) {
                        let body_id = model
                            .body_id(&own.name, &body.name)
                            .map(|own| own.to_string());
                        let definition = id(body_id, &body.name)?;
                        group_children.push(StepChild::Kept(KeptPart {
                            name: body.name.as_str().parse()?,
                            shape,
                            copies: vec![StepCopy {
                                id: definition.clone(),
                                place: Placement::STILL,
                            }],
                            definition,
                        }));
                    }
                    children.push(StepChild::KeptGroup {
                        group: StepGroup {
                            name: occ_name.as_str().parse()?,
                            children: group_children,
                        },
                        id: group_id,
                        place,
                    });
                }
            }
        }
        let group = StepGroup {
            name: model.name().as_str().parse()?,
            children,
        };
        let file = write_step(&group, RoundFaces::Exact, schema)?;
        let has_facets = file.curved.facets > 0;
        for (row, (plan, shapes)) in model.parts().iter().zip(&part_shapes).enumerate() {
            let unplaced = self.places_of(row).is_empty();
            for (body, shape) in plan.bodies().zip(shapes) {
                if unplaced {
                    told.body(
                        &plan.name,
                        body,
                        Outcome::Missing,
                        "no occurrence puts it anywhere",
                    );
                } else if has_facets && faceted(&body.name, shape, schema)? {
                    let why = "some of its curved faces are flat facets in the file";
                    told.body(&plan.name, body, Outcome::Approximated, why);
                } else {
                    told.body(&plan.name, body, Outcome::Preserved, "every face is exact");
                }
                for step in body.members() {
                    told.step(
                        &plan.name,
                        body,
                        step,
                        Outcome::Fixed,
                        "the file has finished faces",
                    );
                    told.sketch(
                        &plan.name,
                        body,
                        step,
                        Outcome::Unsupported,
                        "the file has no sketches",
                    );
                }
            }
        }
        for own in model.occurrences() {
            told.place(&own.name, Outcome::Preserved, "it is a copy of its part");
        }
        Ok(file.into_text().into_bytes())
    }

    fn freecad_file(
        &self,
        told: &mut Told,
        mode: HistoryMode,
    ) -> Result<(Vec<u8>, FcstdAssemblyReport), OutputError> {
        let written = authored::write(self, mode)?;
        let parts = self.model().parts().iter().zip(self.parts());
        for ((plan, part), report) in parts.zip(written.parts) {
            if let Some(wave) = plan.wave2e_body() {
                // Kernel recipes don't yet have individual body or feature IDs.
                let name = &plan.name;
                let (outcome, why) = if report.is_some() {
                    (Outcome::Fixed, authored::WAVE_LOSS)
                } else {
                    (Outcome::Missing, "no occurrence puts it anywhere")
                };
                told.say(
                    IntentKind::Geometry,
                    Some(ItemId::Model),
                    Origin::Authored,
                    outcome,
                    &format!("{name}: {why}"),
                );
                for step in std::iter::once(&wave.name).chain(wave.then.iter().map(|(key, _)| key))
                {
                    told.say(
                        IntentKind::Features,
                        Some(ItemId::Model),
                        Origin::Authored,
                        outcome,
                        &format!("{name} / {step}: {why}"),
                    );
                }
            } else if let Some(body_reports) = report {
                for ((body_plan, body), body_report) in
                    plan.bodies().zip(part.bodies()).zip(body_reports)
                {
                    freecad_body(&plan.name, body_plan, body, &body_report.losses, told)?;
                }
            } else {
                let why = "no occurrence puts it anywhere";
                for body_plan in plan.bodies() {
                    told.body(&plan.name, body_plan, Outcome::Missing, why);
                    for row in body_plan.members() {
                        told.step(&plan.name, body_plan, row, Outcome::Missing, why);
                        told.sketch(&plan.name, body_plan, row, Outcome::Missing, why);
                    }
                }
            }
        }
        for own in self.model().occurrences() {
            let driven = self
                .model()
                .parts()
                .iter()
                .find(|p| p.name == own.part)
                .is_some_and(PlannedPart::has_driven_placement);
            let source = FcstdRelationshipSource::Placement(own.name.clone());
            if let Some(why) = written.assembly.why_unsupported(&source) {
                told.place(
                    &own.name,
                    Outcome::Fixed,
                    &format!("parametric placement written as a fixed position: {why}"),
                );
            } else if driven {
                told.place(
                    &own.name,
                    Outcome::Translated,
                    "FreeCAD computes the place from the shared parameters",
                );
            } else {
                told.place(
                    &own.name,
                    Outcome::Translated,
                    "placed copy sharing document parameters, with independent local features",
                );
            }
        }
        Ok((written.bytes, written.assembly))
    }
}

impl PlannedPart {
    /// Whether the assembly place depends on a formula in this definition.
    pub fn has_driven_placement(&self) -> bool {
        fn is_driven(motion: &PlannedTransform) -> bool {
            match motion {
                PlannedTransform::ShapeOp(_) => true,
                PlannedTransform::Translate(by) => by.iter().any(|own| !own.is_fixed()),
                PlannedTransform::RotateAxis { angle, .. } => !angle.is_fixed(),
                PlannedTransform::Compose(all) => all.iter().any(is_driven),
            }
        }
        self.place.as_ref().is_some_and(is_driven)
    }
}

/// Whether a body alone has facets for curved faces in a STEP file
fn faceted(name: &Key, shape: &Painted, schema: StepSchema) -> Result<bool, OutputError> {
    let name: PartName = name.as_str().parse()?;
    let alone = StepGroup {
        name: name.clone(),
        children: vec![StepChild::Part(StepPart {
            name,
            shape,
            places: vec![Placement::STILL],
        })],
    };
    Ok(write_step(&alone, RoundFaces::Exact, schema)?.curved.facets > 0)
}

fn freecad_body(
    part: &Key,
    plan: &PlannedBody,
    own: &RebuiltBody,
    losses: &[String],
    told: &mut Told,
) -> Result<(), OutputError> {
    let fixed = losses.len();
    match fixed.checked_sub(1) {
        None => {
            let why = "FreeCAD builds it from the steps";
            told.body(part, plan, Outcome::Translated, why);
        }
        Some(last) if is_flat(&own.steps[last].solid)? => {
            let why = if fixed == own.steps.len() {
                "checked final fixed solid"
            } else {
                "checked intermediate solid followed by independent features"
            };
            told.body(part, plan, Outcome::Fixed, why);
        }
        Some(_) => {
            let why = if fixed == own.steps.len() {
                "checked final fixed solid, curved faces may have flat facets"
            } else {
                "checked intermediate solid, curved faces may have flat facets"
            };
            told.body(part, plan, Outcome::Approximated, why);
        }
    }
    for step in plan.members() {
        if let Some(why) = losses.get(step.stage) {
            told.step(part, plan, step, Outcome::Fixed, why);
            told.sketch(part, plan, step, Outcome::Missing, why);
        } else {
            let inferred = step.origin == Origin::Inferred;
            let why = if inferred {
                "inferred feature and rules, check design intent"
            } else {
                "editable feature with its driving dimensions"
            };
            told.step(part, plan, step, Outcome::Translated, why);
            told.sketch(
                part,
                plan,
                step,
                Outcome::Translated,
                if inferred {
                    why
                } else {
                    "constraints from the model, without inferred rules"
                },
            );
        }
    }
    Ok(())
}
