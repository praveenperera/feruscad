//! A parametric model in JSON, and the way back to one that is checked

#[macro_use]
mod archived;
mod assembly;
mod drawing;
mod features;
mod heights;
mod ids;
mod mechanical;
mod requirements;
mod seams;
mod shapes;
mod sketches;
mod solids;
#[cfg(test)]
mod tests;
mod text_inputs;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use feruscad_files::parametric::{
    AssemblyPlan, Boolean, Depth, FirstFeature, FirstWork, Formula, Key, ModelError, ModelParts,
    Operand, OutputFormat, Parameters, ParametricModel, PlannedBody, PlannedDirection,
    PlannedOutput, PlannedPart, PlannedPlane, PlannedSketch, PrinterDerived, Support,
};
use feruscad_kernel::{FaceName, FacePart, Solid, v2};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};

use super::formula::FormulaText;
use super::solid::SolidText;
use super::words::{AxisWord, PlaneWord, SchemaWord, StepOriginWord};
use super::{MAX_TOOL_DEPTH, ModelReadError, NotPortable};
use crate::json::{Name, Number};
use archived::{Deeper, Later, Unread, Usual, each};
use assembly::{CouplingText, DefinitionText, MateText, NestedText, OccurrenceText};
use features::{StepText, TransformText};
use ids::IdsText;
use mechanical::{ManufacturingText, MechanicalText, PrintText};
use seams::SplitText;
use shapes::ShapeText;
use sketches::{DirectionText, FaceText, PlaneText, SketchText, SupportText, raised};
use solids::RecipeText;
use text_inputs::{ArmsText, ContentText, DrawnText};

pub(super) use archived::{Read, Room, Text, Written};
pub(super) use requirements::RequirementText;

/// Most parameters that need each other in a row. Working them out goes one call deeper for each
const MOST_IN_A_ROW: usize = 256;

/// All of a model but the answers to its requirements
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ModelText {
    name: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    printer: Option<PrinterText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    choices: Vec<ChoiceText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    contents: Vec<ContentText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    drawn: Vec<DrawnText>,
    parameters: Vec<ParameterText>,
    parts: Vec<PartText>,
    occurrences: Vec<OccurrenceText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subassemblies: Vec<DefinitionText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    nested_occurrences: Vec<NestedText>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    couplings: Vec<CouplingText>,
    mates: Vec<MateText>,
    requirements: Vec<RequirementText>,
    outputs: Vec<OutputText>,
    #[serde(
        default,
        deserialize_with = "present_ids",
        skip_serializing_if = "Option::is_none"
    )]
    ids: Option<IdsText>,
}

// Only an absent field denotes a legacy model. A present value must be a full table.
fn present_ids<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<IdsText>, D::Error> {
    IdsText::deserialize(input).map(Some)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PrinterText {
    nozzle: f64,
    layer_height: f64,
    hole_compensation: f64,
    press: f64,
    snug: f64,
    sliding: f64,
    loose: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bed_room: Option<f64>,
    rules: Vec<(Name, PrinterRuleText)>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum PrinterRuleText {
    Hole { nominal: FormulaText },
    Gap { fit: String },
    FirstLayer,
    Nozzle,
    BedRoom,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoiceText {
    name: Name,
    variants: Vec<String>,
    selected: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ChoiceRuleText {
    Lookup {
        choice: Name,
        arms: Vec<(String, FormulaText)>,
    },
    FitGap {
        choice: Name,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ParameterText {
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<ChoiceRuleText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    integer: Option<[i32; 2]>,
    name: Name,
    formula: FormulaText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyText {
    name: Name,
    first: FirstText,
    then: Vec<StepText>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FirstText {
    name: Name,
    work: FirstWorkText,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum FirstWorkText {
    Mechanical(MechanicalText),
    Shape(ShapeText),
    Pad {
        on: PlaneText,
        sketch: SketchText,
        height: FormulaText,
        origin: StepOriginWord,
    },
    Imported(SolidText),
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartText {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    reference: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    place: Option<TransformText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipes: Option<Vec<RecipeText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    split: Option<Box<SplitText>>,
    name: Name,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print: Option<TransformText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print_settings: Option<PrintText>,
    #[serde(skip_serializing_if = "Usual::is_usual")]
    manufacturing: Usual<ManufacturingText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first: Option<FirstText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    then: Option<Vec<StepText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bodies: Option<Vec<BodyText>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    arms: Option<Box<ArmsText>>,
}

archived! {
    struct OutputText for PlannedOutput {
        name: Name,
        format: OutputFormatText,
    }

    enum OutputFormatText for OutputFormat {
        Step(schema: SchemaWord),
        FreeCad,
    }
}

impl PrinterText {
    fn of(p: &Parameters) -> Written<Option<Self>> {
        let Some(profile) = p.printer() else {
            return Ok(None);
        };
        let rules = p.formulas().iter();
        let rules = rules.filter_map(|(name, _)| Some((name, p.printer_rule(name)?)));
        let rules = rules.map(|(name, rule)| Ok((name.into(), PrinterRuleText::of(rule)?)));
        Ok(Some(Self {
            nozzle: profile.nozzle,
            layer_height: profile.layer_height,
            hole_compensation: profile.hole_compensation,
            press: profile.press,
            snug: profile.snug,
            sliding: profile.sliding,
            loose: profile.loose,
            bed_room: profile.bed_room,
            rules: rules.collect::<Written<_>>()?,
        }))
    }

    /// The parameters with those that follow from the printer, once none of them comes after a very
    /// long row
    fn parameters(
        self,
        own: Vec<(Key, Formula)>,
        alternatives: BTreeMap<Key, BTreeSet<Key>>,
    ) -> Read<Parameters> {
        let mut printer = Parameters::calibration(
            self.nozzle,
            self.layer_height,
            self.hole_compensation,
            [self.press, self.snug, self.sliding, self.loose],
        )?;
        if let Some(room) = self.bed_room {
            printer = printer.with_bed_room(room)?;
        }
        let rules = self.rules.into_iter().map(|(name, rule)| {
            let rule = rule.rule()?;
            printer.supports(&rule)?;
            Ok((name.0, rule))
        });
        let rules = rules.collect::<Read<Vec<_>>>()?;
        let derived = rules.iter();
        let derived = derived.map(|(name, rule)| (name.clone(), rule.equation(printer)));
        let all: Vec<_> = own.iter().cloned().chain(derived).collect();
        check_rows(&all, alternatives)?;
        Ok(Parameters::for_printer(own, printer, rules)?)
    }
}

impl PrinterRuleText {
    fn of(own: &PrinterDerived) -> Written<Self> {
        Ok(match own {
            PrinterDerived::Hole { nominal } => Self::Hole {
                nominal: FormulaText::of(nominal)?,
            },
            PrinterDerived::Gap { fit } => Self::Gap {
                fit: own
                    .fit()
                    .ok_or_else(|| NotPortable::Text(format!("{fit:?} has no name")))?
                    .into(),
            },
            PrinterDerived::FirstLayer => Self::FirstLayer,
            PrinterDerived::Nozzle => Self::Nozzle,
            PrinterDerived::BedRoom => Self::BedRoom,
        })
    }

    fn rule(self) -> Read<PrinterDerived> {
        Ok(match self {
            Self::Hole { nominal } => Parameters::hole(nominal.formula()?),
            Self::Gap { fit } => Parameters::gap(&fit)?,
            Self::FirstLayer => PrinterDerived::FirstLayer,
            Self::Nozzle => PrinterDerived::Nozzle,
            Self::BedRoom => PrinterDerived::BedRoom,
        })
    }
}

impl ParameterText {
    fn of(name: &Key, formula: &Formula, p: &Parameters) -> Written<Self> {
        let rule = match p.choice_rule(name) {
            None => None,
            Some((choice, None)) => Some(ChoiceRuleText::FitGap {
                choice: choice.into(),
            }),
            Some((choice, Some(arms))) => Some(ChoiceRuleText::Lookup {
                choice: choice.into(),
                arms: each(arms, Room::ALL)?,
            }),
        };
        let bounds = p.integer_bounds(name);
        Ok(Self {
            rule,
            integer: bounds.map(|own| [*own.start(), *own.end()]),
            name: name.into(),
            formula: FormulaText::of(formula)?,
        })
    }
}

impl ModelText {
    /// `solids` has the text of each `(part, body)` that starts from an imported solid
    pub(super) fn of(
        model: &ParametricModel,
        mut solids: BTreeMap<(Key, Key), SolidText>,
    ) -> Written<Self> {
        let p = model.parameters();
        let choices = p.choices().map(|(name, variants, selected)| ChoiceText {
            name: name.into(),
            variants: variants.to_vec(),
            selected: selected.into(),
        });
        let authored = p.formulas().iter();
        let authored = authored.filter(|(name, _)| p.printer_rule(name).is_none());
        let parameters = authored.map(|(name, formula)| ParameterText::of(name, formula, p));
        let parts = model.parts().iter();
        let parts = parts.map(|own| PartText::of(own, &mut solids));
        let requirements = model.requirements();
        let requirements = requirements.map(|(own, _)| RequirementText::of(own, p));
        Ok(Self {
            name: model.name().into(),
            printer: PrinterText::of(p)?,
            choices: choices.collect(),
            contents: p.contents().map(ContentText::of).collect(),
            drawn: p.drawn_rules().map(DrawnText::of).collect::<Written<_>>()?,
            parameters: parameters.collect::<Written<_>>()?,
            parts: parts.collect::<Written<_>>()?,
            occurrences: each(model.occurrences(), Room::ALL)?,
            subassemblies: each(model.subassemblies(), Room::ALL)?,
            nested_occurrences: each(model.nested_occurrences(), Room::ALL)?,
            couplings: each(model.couplings(), Room::ALL)?,
            mates: each(model.mates(), Room::ALL)?,
            requirements: requirements.collect::<Written<_>>()?,
            outputs: each(model.outputs(), Room::ALL)?,
            ids: Some(IdsText::of(&model.ids_snapshot())?),
        })
    }

    /// The solids that the model starts from, by `(part, body)`
    pub(super) fn solids(&self) -> impl Iterator<Item = ((&Key, &Key), &SolidText)> {
        self.parts.iter().flat_map(|own| {
            let single = own.first.iter().map(|first| (&own.name, first));
            let bodies = own.bodies.iter().flatten();
            let firsts = single.chain(bodies.map(|body| (&body.name, &body.first)));
            let firsts = firsts.filter_map(|(body, first)| match &first.work {
                FirstWorkText::Imported(solid) => Some((&body.0, solid)),
                FirstWorkText::Pad { .. }
                | FirstWorkText::Mechanical(_)
                | FirstWorkText::Shape(_) => None,
            });
            let recipes = own.recipes.iter().flatten().filter_map(RecipeText::solid);
            let all = firsts.chain(recipes);
            all.map(|(body, solid)| ((&own.name.0, body), solid))
        })
    }

    /// The model with the solids that were read for it. Nobody has looked at its requirements yet
    pub(super) fn model(self, solids: &BTreeMap<(Key, Key), Arc<Solid>>) -> Read<ParametricModel> {
        let contents = self.contents.into_iter().map(ContentText::content);
        let contents = contents.collect::<Read<Vec<_>>>()?;
        let drawn = self.drawn.into_iter().map(DrawnText::rule);
        let drawn = drawn.collect::<Read<Vec<_>>>()?;
        // what parameters need in other cases than the one of now, as later edits can select those
        let mut alternatives: BTreeMap<Key, BTreeSet<Key>> = drawn
            .iter()
            .map(|(name, rule)| (name.clone(), rule.needs()))
            .collect();
        let mut integers = Vec::new();
        let mut bindings = Vec::new();
        let mut authored = Vec::new();
        for own in self.parameters {
            let name = own.name.0;
            if let Some(rule) = own.rule {
                let (choice, arms) = match rule {
                    ChoiceRuleText::FitGap { choice } => (choice, None),
                    ChoiceRuleText::Lookup { choice, arms } => (choice, Some(arms)),
                };
                let arms = arms.own(Room::ALL)?;
                if let Some(table) = &arms {
                    let needs = table.iter().flat_map(|(_, own)| own.parameters());
                    alternatives.insert(name.clone(), needs.collect());
                }
                bindings.push((name.clone(), choice.0, arms));
            }
            if let Some([min, max]) = own.integer {
                integers.push((name.clone(), min..=max));
            }
            authored.push((name, own.formula.formula()?));
        }
        let mut parameters = match self.printer {
            Some(printer) => printer.parameters(authored, alternatives)?,
            None => {
                check_rows(&authored, alternatives)?;
                Parameters::new(authored)?
            }
        };
        for c in self.choices {
            parameters = parameters.with_choice(c.name.0, c.variants, &c.selected)?;
        }
        parameters = parameters
            .restore_choice_rules(bindings)?
            .restore_drawn(contents, drawn)?;
        for (name, bounds) in integers {
            parameters = parameters.with_integer(&name, bounds)?;
        }
        let requirements = self.requirements.into_iter();
        let requirements = requirements.map(|own| own.requirement(&mut parameters));
        let requirements = requirements.collect::<Read<_>>()?;
        let parts = self.parts.into_iter().map(|own| own.part(solids));
        let parts = ModelParts {
            parameters,
            parts: parts.collect::<Read<_>>()?,
            occurrences: self.occurrences.own(Room::ALL)?,
            mates: self.mates.own(Room::ALL)?,
            requirements,
            outputs: self.outputs.own(Room::ALL)?,
        };
        let model = match self.ids {
            Some(ids) => ParametricModel::from_parts_with_ids(self.name.0, parts, ids.snapshot()?)?,
            None => ParametricModel::new(self.name.0, parts)?,
        };
        let model = model.with_assembly(AssemblyPlan {
            subassemblies: self.subassemblies.own(Room::ALL)?,
            occurrences: self.nested_occurrences.own(Room::ALL)?,
            couplings: self.couplings.own(Room::ALL)?,
        })?;
        model.check_pattern_counts()?;
        Ok(model)
    }
}

/// Refuses parameters that need each other in a very long row, before anybody follows the row
fn check_rows(all: &[(Key, Formula)], mut alternatives: BTreeMap<Key, BTreeSet<Key>>) -> Read<()> {
    let needs: BTreeMap<&Key, _> = all
        .iter()
        .map(|(name, own)| {
            let mut deps = own.parameters();
            if let Some(others) = alternatives.remove(name) {
                deps.extend(others);
            }
            (name, deps)
        })
        .collect();
    let mut wait: BTreeMap<&Key, usize> = BTreeMap::new();
    let mut waiting: BTreeMap<&Key, Vec<&Key>> = BTreeMap::new();
    for (name, own) in &needs {
        // one that is not there makes no row, and the model says later that it is missing
        let known: Vec<&Key> = own.iter().filter(|own| needs.contains_key(own)).collect();
        wait.insert(name, known.len());
        for need in known {
            waiting.entry(need).or_default().push(name);
        }
    }
    let free = wait.iter().filter(|own| *own.1 == 0);
    let mut ready: Vec<&Key> = free.map(|own| *own.0).collect();
    let mut left = needs.len();
    for _ in 0..MOST_IN_A_ROW {
        left -= ready.len();
        let mut next = Vec::new();
        for name in ready
            .into_iter()
            .flat_map(|own| waiting.remove(own))
            .flatten()
        {
            let count = wait.get_mut(name).expect("every parameter waits");
            *count -= 1;
            if *count == 0 {
                next.push(name);
            }
        }
        ready = next;
        if ready.is_empty() {
            break;
        }
    }
    // what is left goes in a circle or comes after a very long row
    if ready.is_empty() && left <= MOST_IN_A_ROW {
        Ok(())
    } else {
        Err(ModelReadError::LongRow)
    }
}

impl BodyText {
    /// `imported` has the text of the solid that the body starts from, if it is from a file
    fn of_part(
        part: &Key,
        own: &PlannedBody,
        imported: Option<SolidText>,
        room: Room,
    ) -> Written<Self> {
        let work = match &own.first.work {
            FirstWork::Pad {
                on,
                sketch,
                height,
                origin,
            } => FirstWorkText::Pad {
                on: Text::of(on, room)?,
                sketch: Text::of(sketch, room)?,
                height: Text::of(height, room)?,
                origin: (*origin).into(),
            },
            FirstWork::Mechanical(own) => FirstWorkText::Mechanical(Text::of(own, room)?),
            FirstWork::Shape(own) => FirstWorkText::Shape(Text::of(own, room)?),
            FirstWork::Imported(_) => FirstWorkText::Imported(
                imported.ok_or_else(|| NotPortable::Solid { part: part.clone() })?,
            ),
        };
        Ok(Self {
            name: (&own.name).into(),
            first: FirstText {
                name: (&own.first.name).into(),
                work,
            },
            then: each(&own.then, room)?,
        })
    }

    fn of_bodies(
        part: &PlannedPart,
        solids: &mut BTreeMap<(Key, Key), SolidText>,
    ) -> Written<Vec<Self>> {
        let bodies = part.bodies().map(|own| {
            let imported = solids.remove(&(part.name.clone(), own.name.clone()));
            Self::of_part(&part.name, own, imported, Room::ALL)
        });
        bodies.collect()
    }

    fn body(self, part: &Key, imported: Option<&Arc<Solid>>, room: Room) -> Read<PlannedBody> {
        let work = match self.first.work {
            FirstWorkText::Pad {
                on,
                sketch,
                height,
                origin,
            } => {
                let (on, sketch) = raised(on, sketch)?;
                FirstWork::Pad {
                    on: on.own(room)?,
                    sketch: sketch.own(room)?,
                    height: height.own(room)?,
                    origin: origin.into(),
                }
            }
            FirstWorkText::Mechanical(own) => FirstWork::Mechanical(own.own(room)?),
            FirstWorkText::Shape(own) => FirstWork::Shape(own.own(room)?),
            FirstWorkText::Imported(_) => {
                let missing = || ModelReadError::NoSolid { part: part.clone() };
                FirstWork::Imported(imported.cloned().ok_or_else(missing)?)
            }
        };
        Ok(PlannedBody {
            name: self.name.0,
            first: FirstFeature {
                name: self.first.name.0,
                work,
            },
            then: self.then.own(room)?,
        })
    }
}

/// A body that is a tool, which cannot start from a file
impl Text for BodyText {
    type Own = PlannedBody;

    fn of(own: &PlannedBody, room: Room) -> Written<Self> {
        Self::of_part(&own.name, own, None, room)
    }
    fn own(self, room: Room) -> Read<PlannedBody> {
        let name = self.name.0.clone();
        self.body(&name, None, room)
    }
}

impl PartText {
    fn of(own: &PlannedPart, solids: &mut BTreeMap<(Key, Key), SolidText>) -> Written<Self> {
        let mut text = Self {
            name: (&own.name).into(),
            print: Text::of(&own.print, Room::ALL)?,
            print_settings: Text::of(&own.print_settings, Room::ALL)?,
            manufacturing: Text::of(&own.manufacturing, Room::ALL)?,
            reference: own.reference,
            place: Text::of(&own.place, Room::ALL)?,
            recipes: None,
            split: own
                .planned_split()
                .map(|own| SplitText::of(own, Room::ALL).map(Box::new))
                .transpose()?,
            first: None,
            then: None,
            bodies: None,
            arms: ArmsText::of(own)?,
        };
        if own.first_recipe().is_some() {
            let recipes = own.recipes();
            let recipes = recipes.map(|body| RecipeText::of(&own.name, body, solids));
            text.recipes = Some(recipes.collect::<Written<_>>()?);
            return Ok(text);
        }
        let mut bodies = BodyText::of_bodies(own, solids)?;
        if let Some(single) = own.single_body()
            && single.name == own.name
            && let Some(body) = bodies.pop()
        {
            text.first = Some(body.first);
            text.then = Some(body.then);
        } else {
            text.bodies = Some(bodies);
        }
        Ok(text)
    }

    fn part(self, solids: &BTreeMap<(Key, Key), Arc<Solid>>) -> Read<PlannedPart> {
        let name = self.name.0;
        let read = |own: BodyText| {
            let imported = solids.get(&(name.clone(), own.name.0.clone()));
            own.body(&name, imported, Room::ALL)
        };
        let mut part = match (self.first, self.then, self.bodies, self.recipes) {
            (None, None, None, Some(recipes)) => {
                let recipes = recipes.into_iter().map(|own| own.recipe(&name, solids));
                PlannedPart::from_recipes(name.clone(), recipes.collect::<Read<_>>()?)?
            }
            (Some(first), Some(then), None, None) => {
                let body = BodyText {
                    name: (&name).into(),
                    first,
                    then,
                };
                PlannedPart::from_body(name.clone(), read(body)?)
            }
            (None, None, Some(bodies), None) => {
                let bodies = bodies.into_iter().map(read);
                PlannedPart::new_bodies(name.clone(), bodies.collect::<Read<_>>()?)?
            }
            _ => {
                return Err(ModelReadError::Text(
                    "a part has first and then, bodies or recipes".into(),
                ));
            }
        };
        if let Some(split) = self.split {
            part = part.with_split((*split).own(Room::ALL)?);
        }
        part.manufacturing = self.manufacturing.own(Room::ALL)?;
        part.print_settings = self.print_settings.own(Room::ALL)?;
        part.reference = self.reference;
        part.place = self.place.own(Room::ALL)?;
        part.print = self.print.own(Room::ALL)?;
        match self.arms {
            Some(arms) => arms.part(part),
            None => Ok(part),
        }
    }
}
