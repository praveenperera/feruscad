//! The files that a model gives, and what became of everything in it on the way there

use feruscad_kernel::{InspectError, Painted, Placement, Solid, Surface};
use thiserror::Error;

use super::{
    IntentKind, ItemId, Key, OutputId, ParametricModel, PlannedPart, Rebuilt, RebuiltPart,
};
use crate::fcstd::is_only_surface;
use crate::history::{Origin, Outcome, Transfer};
use crate::{
    BadStepId, FcstdBody, FcstdForm, FcstdModel, FcstdPaint, FcstdPart, FcstdWriteError, KeptPart,
    NameError, PartName, RoundFaces, StepChild, StepCopy, StepGroup, StepId, StepPart, StepSchema,
    StepWriteError, write_fcstd, write_step,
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
}

/// Why there is no file
#[derive(Debug, Error)]
pub enum OutputError {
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
    fn common(&mut self) {
        let model = self.model;
        for (name, _) in model.parameters().formulas() {
            let of = model.param_id(name).map(ItemId::Param);
            let why = "each size is a number of its own in the file";
            let (what, outcome) = (IntentKind::Equations, Outcome::Unsupported);
            self.say(what, of, Origin::Authored, outcome, why);
        }
        for own in model.mates() {
            let of = model.mate_id(&own.name).map(ItemId::Mate);
            let why = "the parts are at the places that it gave, and nothing holds them there";
            let (what, outcome) = (IntentKind::Mates, Outcome::Fixed);
            self.say(what, of, Origin::Authored, outcome, why);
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

    fn body(&mut self, part: &PlannedPart, outcome: Outcome, why: &str) {
        let of = self.model.body_id(&part.name).map(ItemId::Body);
        let origin = part.first.origin();
        self.say(IntentKind::Geometry, of, origin, outcome, why);
    }

    fn step(&mut self, part: &PlannedPart, row: usize, outcome: Outcome, why: &str) {
        let Some((name, origin)) = part.step(row) else {
            return;
        };
        let of = self.model.feature_id(&part.name, name);
        let of = of.map(ItemId::Feature);
        self.say(IntentKind::Features, of, origin, outcome, why);
    }

    fn sketch(&mut self, part: &PlannedPart, row: usize, outcome: Outcome, why: &str) {
        let Some((name, origin)) = part.step(row) else {
            return;
        };
        let of = self.model.sketch_id(&part.name, name);
        let of = of.map(ItemId::Sketch);
        self.say(IntentKind::Sketches, of, origin, outcome, why);
    }
}

fn is_flat(solid: &Solid) -> Result<bool, InspectError> {
    let topology = solid.topology()?;
    let mut faces = topology.faces().iter();
    Ok(faces.all(|own| matches!(own.surface(), Surface::Flat { .. })))
}

impl Rebuilt {
    /// Writes one of the outputs of the model
    ///
    /// The ids of parts and occurrences go into a STEP file, so that they are the same in the next
    /// version of it
    pub fn write(&self, output: &Key) -> Result<WrittenOutput, OutputError> {
        let model = self.model();
        let planned = model.outputs().iter().find(|own| own.name == *output);
        let (Some(planned), Some(id)) = (planned, model.output_id(output)) else {
            return Err(OutputError::Missing(output.clone()));
        };
        let mut told = Told {
            model,
            all: Vec::new(),
        };
        let bytes = match planned.format {
            OutputFormat::Step(schema) => self.step_file(schema, &mut told)?,
            OutputFormat::FreeCad => self.freecad_file(&mut told)?,
        };
        told.common();
        Ok(WrittenOutput {
            id,
            planned: planned.clone(),
            bytes,
            transfers: told.all,
        })
    }

    /// The places of a part, each with the name of its occurrence
    fn places_of(&self, row: usize) -> Vec<(&Key, Placement)> {
        let own = self.placed().iter().filter(|own| own.part == row);
        own.map(|own| (&own.name, own.place)).collect()
    }

    fn step_file(&self, schema: StepSchema, told: &mut Told) -> Result<Vec<u8>, OutputError> {
        let model = self.model();
        let shapes: Vec<Painted> = self.parts().iter().map(|own| own.solid.painted()).collect();
        let id = |text: Option<String>, name: &Key| -> Result<StepId, BadStepId> {
            text.unwrap_or_else(|| name.to_string()).parse()
        };
        let mut children = Vec::new();
        for (row, (own, shape)) in self.parts().iter().zip(&shapes).enumerate() {
            let body = model.body_id(&own.name).map(|own| own.to_string());
            let definition = id(body, &own.name)?;
            let copies = self.places_of(row).into_iter().map(|(name, place)| {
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
                shape,
                copies: copies.collect::<Result<_, BadStepId>>()?,
                definition,
            }));
        }
        let group = StepGroup {
            name: model.name().as_str().parse()?,
            children,
        };
        let file = write_step(&group, RoundFaces::Exact, schema)?;
        let has_facets = file.curved.facets > 0;
        for (row, (plan, shape)) in model.parts().iter().zip(&shapes).enumerate() {
            if self.places_of(row).is_empty() {
                told.body(plan, Outcome::Missing, "no occurrence puts it anywhere");
            } else if has_facets && faceted(plan, shape, schema)? {
                let why = "some of its curved faces are flat facets in the file";
                told.body(plan, Outcome::Approximated, why);
            } else {
                told.body(plan, Outcome::Preserved, "every face is exact");
            }
            for step in 0..=plan.then.len() {
                told.step(plan, step, Outcome::Fixed, "the file has finished faces");
                told.sketch(plan, step, Outcome::Unsupported, "the file has no sketches");
            }
        }
        for own in model.occurrences() {
            told.place(&own.name, Outcome::Preserved, "it is a copy of its part");
        }
        Ok(file.into_text().into_bytes())
    }

    fn freecad_file(&self, told: &mut Told) -> Result<Vec<u8>, OutputError> {
        let model = self.model();
        let mut parts = Vec::new();
        let mut rows = Vec::new();
        for (row, own) in self.parts().iter().enumerate() {
            for (name, place) in self.places_of(row) {
                rows.push(row);
                parts.push(FcstdPart {
                    name: name.as_str().parse()?,
                    place,
                    bodies: vec![FcstdBody {
                        name: own.name.as_str().parse::<PartName>()?,
                        solid: &own.solid,
                        history: &own.history,
                        paint: FcstdPaint::Plain,
                    }],
                });
            }
        }
        let file = write_fcstd(&FcstdModel {
            name: model.name().as_str().parse()?,
            parts,
        })?;
        for (row, (plan, own)) in model.parts().iter().zip(self.parts()).enumerate() {
            let written = rows.iter().position(|own| *own == row);
            match written.map(|at| file.bodies[at].form()) {
                None => told.body(plan, Outcome::Missing, "no occurrence puts it anywhere"),
                Some(form) => freecad_body(plan, own, form, told)?,
            }
        }
        for own in model.occurrences() {
            let why = "it is a part of its own, which does not follow the other copies";
            told.place(&own.name, Outcome::Translated, why);
        }
        Ok(file.bytes)
    }
}

/// Whether a part alone has facets for curved faces in a STEP file
fn faceted(plan: &PlannedPart, shape: &Painted, schema: StepSchema) -> Result<bool, OutputError> {
    let name: PartName = plan.name.as_str().parse()?;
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
    plan: &PlannedPart,
    own: &RebuiltPart,
    form: FcstdForm,
    told: &mut Told,
) -> Result<(), OutputError> {
    // everything up to a step that only its surface is left of
    let fixed = match form {
        FcstdForm::Parametric => 0,
        FcstdForm::Fixed => own.steps.len(),
        FcstdForm::Mixed => {
            let last = own
                .steps
                .iter()
                .rposition(|own| is_only_surface(&own.history));
            last.map_or(0, |last| last + 1)
        }
    };
    match fixed.checked_sub(1) {
        None => {
            let why = "FreeCAD builds it from the steps";
            told.body(plan, Outcome::Translated, why);
        }
        Some(last) if is_flat(&own.steps[last].solid)? => {
            let why = "its first steps are one finished surface";
            told.body(plan, Outcome::Fixed, why);
        }
        Some(_) => {
            let why = "its first steps are one finished surface with flat facets";
            told.body(plan, Outcome::Approximated, why);
        }
    }
    for step in 0..=plan.then.len() {
        let (outcome, why) = if step < fixed {
            (Outcome::Fixed, "it is a part of a finished surface")
        } else {
            (Outcome::Translated, "FreeCAD has a feature for it")
        };
        told.step(plan, step, outcome, why);
        let (outcome, why) = if step < fixed {
            (Outcome::Missing, "its step is a part of a finished surface")
        } else {
            (
                Outcome::Translated,
                "it has rules that were read from the lines, and not the ones of the model",
            )
        };
        told.sketch(plan, step, outcome, why);
    }
    Ok(())
}
