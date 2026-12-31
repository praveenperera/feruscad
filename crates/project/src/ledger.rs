//! What did not get into a model or a file as it was, by the names of the things

use std::collections::BTreeMap;
use std::fmt;

use feruscad_files::parametric::{
    IntentKind, ItemId, Key, Origin, Outcome, ParametricModel, PlannedBody, Transfer,
};
use serde::{Deserialize, Serialize};

use crate::file_name::FileName;
use crate::json::Name;
use crate::model::words::{IntentWord, OriginWord, OutcomeWord};

/// A thing in a model by its name, which means the same thing after the model was read again
///
/// An archive stores the ids of its model, and still names things here, so that a person can read it
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemName {
    /// All of the model
    Model,
    /// A parameter
    Parameter(Key),
    /// The sketch of a step
    Sketch {
        /// The part
        part: Key,
        /// The body within the part when distinct from the part name
        body: Option<Key>,
        /// The step
        step: Key,
    },
    /// A step
    Feature {
        /// The part
        part: Key,
        /// The body within the part when distinct from the part name
        body: Option<Key>,
        /// The step
        step: Key,
    },
    /// A part, whatever bodies it has
    Component(Key),
    /// The body of a single-body part that has the name of the part
    Part(Key),
    /// A named body inside a part
    Body {
        /// The part
        part: Key,
        /// The body within the part
        body: Key,
    },
    /// A copy of a part
    Occurrence(Key),
    /// A mate
    Mate(Key),
    /// A requirement
    Requirement(Key),
    /// A file that the model gives
    Output(Key),
}

impl fmt::Display for ItemName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model => f.write_str("the model"),
            Self::Parameter(own) => write!(f, "parameter {own}"),
            Self::Sketch {
                part,
                body: None,
                step,
            } => write!(f, "the sketch of {step} of {part}"),
            Self::Sketch {
                part,
                body: Some(body),
                step,
            } => write!(f, "the sketch of {step} of {body} in {part}"),
            Self::Feature {
                part,
                body: None,
                step,
            } => write!(f, "{step} of {part}"),
            Self::Feature {
                part,
                body: Some(body),
                step,
            } => write!(f, "{step} of {body} in {part}"),
            Self::Component(own) => write!(f, "all of part {own}"),
            Self::Part(own) => write!(f, "part {own}"),
            Self::Body { part, body } => write!(f, "body {body} of {part}"),
            Self::Occurrence(own) => write!(f, "occurrence {own}"),
            Self::Mate(own) => write!(f, "mate {own}"),
            Self::Requirement(own) => write!(f, "requirement {own}"),
            Self::Output(own) => write!(f, "output {own}"),
        }
    }
}

impl ItemName {
    /// The id that a model has for it. None if it is not in the model
    pub fn id_in(&self, model: &ParametricModel) -> Option<ItemId> {
        match self {
            Self::Model => Some(ItemId::Model),
            Self::Parameter(own) => model.param_id(own).map(ItemId::Param),
            Self::Sketch { part, body, step } => model
                .sketch_id(part, body.as_ref().unwrap_or(part), step)
                .map(ItemId::Sketch),
            Self::Feature { part, body, step } => model
                .feature_id(part, body.as_ref().unwrap_or(part), step)
                .map(ItemId::Feature),
            Self::Component(own) => model.part_id(own).map(ItemId::Part),
            Self::Part(own) => model.body_id(own, own).map(ItemId::Body),
            Self::Body { part, body } => model.body_id(part, body).map(ItemId::Body),
            Self::Occurrence(own) => model.occurrence_id(own).map(ItemId::Occurrence),
            Self::Mate(own) => model.mate_id(own).map(ItemId::Mate),
            Self::Requirement(own) => model.requirement_id(own).map(ItemId::Requirement),
            Self::Output(own) => model.output_id(own).map(ItemId::Output),
        }
    }
}

/// What became of one piece of knowledge, as a [`Transfer`] says it, by the name of the thing
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    /// The kind of knowledge
    pub what: IntentKind,
    /// The thing that it is about
    pub of: ItemName,
    /// Where it came from
    pub origin: Origin,
    /// What became of it. It can also say that nothing got lost
    pub outcome: Outcome,
    /// Why, for a person
    pub why: String,
}

impl Loss {
    pub(crate) fn transfer(&self, of: ItemId) -> Transfer {
        Transfer {
            what: self.what,
            of,
            origin: self.origin,
            outcome: self.outcome,
            why: self.why.clone(),
        }
    }
}

/// The names behind the ids of a model
pub(crate) struct Items(BTreeMap<ItemId, ItemName>);

impl Items {
    pub(crate) fn of(model: &ParametricModel) -> Self {
        let mut names = vec![ItemName::Model];
        let parameters = model.parameters().formulas().iter();
        names.extend(parameters.map(|own| ItemName::Parameter(own.0.clone())));
        for own in model.parts() {
            names.push(ItemName::Component(own.name.clone()));
            let multi = own.is_multi_body();
            let steps = |body: &PlannedBody| -> Vec<Key> {
                let members = body.members().into_iter();
                members.map(|own| own.name.clone()).collect()
            };
            let bodies = own.bodies().map(|own| (&own.name, steps(own)));
            let recipes = own.recipes().map(|(name, own)| {
                let then = own.then.iter().map(|(step, _)| step);
                let steps = std::iter::once(&own.name).chain(then);
                (name, steps.cloned().collect())
            });
            for (body, steps) in bodies.chain(recipes) {
                let body_opt = (multi || *body != own.name).then(|| body.clone());
                if body_opt.is_none() {
                    names.push(ItemName::Part(own.name.clone()));
                } else {
                    names.push(ItemName::Body {
                        part: own.name.clone(),
                        body: body.clone(),
                    });
                }
                for step in steps {
                    let part = own.name.clone();
                    names.push(ItemName::Sketch {
                        part: part.clone(),
                        body: body_opt.clone(),
                        step: step.clone(),
                    });
                    names.push(ItemName::Feature {
                        part,
                        body: body_opt.clone(),
                        step,
                    });
                }
            }
        }
        let occurrences = model.occurrences().iter().map(|own| own.name.clone());
        names.extend(occurrences.map(ItemName::Occurrence));
        let mates = model.mates().iter().map(|own| own.name.clone());
        names.extend(mates.map(ItemName::Mate));
        let requirements = model.requirements().map(|own| own.0.name.clone());
        names.extend(requirements.map(ItemName::Requirement));
        let outputs = model.outputs().iter().map(|own| own.name.clone());
        names.extend(outputs.map(ItemName::Output));
        // a step without a sketch has no id for one
        let known = names
            .into_iter()
            .filter_map(|own| Some((own.id_in(model)?, own)));
        Self(known.collect())
    }

    /// None for a thing that is not in the model
    pub(crate) fn loss(&self, own: &Transfer) -> Option<Loss> {
        Some(Loss {
            what: own.what,
            of: self.0.get(&own.of)?.clone(),
            origin: own.origin,
            outcome: own.outcome,
            why: own.why.clone(),
        })
    }
}

/// `ledger.json`: all that is known about losses
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LedgerText {
    /// About the model, in the order in which it tells them
    pub(crate) model: Vec<LossText>,
    /// About each file that was made from the model
    pub(crate) artifacts: BTreeMap<FileName, Vec<LossText>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LossText {
    what: IntentWord,
    of: ItemText,
    origin: OriginWord,
    outcome: OutcomeWord,
    why: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ItemText {
    Model,
    Parameter(Name),
    Sketch {
        part: Name,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<Name>,
        step: Name,
    },
    Feature {
        part: Name,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<Name>,
        step: Name,
    },
    Component(Name),
    Part(Name),
    Body {
        part: Name,
        body: Name,
    },
    Occurrence(Name),
    Mate(Name),
    Requirement(Name),
    Output(Name),
}

impl From<&Loss> for LossText {
    fn from(own: &Loss) -> Self {
        Self {
            what: own.what.into(),
            of: match &own.of {
                ItemName::Model => ItemText::Model,
                ItemName::Parameter(own) => ItemText::Parameter(own.into()),
                ItemName::Sketch { part, body, step } => ItemText::Sketch {
                    part: part.into(),
                    body: body.as_ref().map(Name::from),
                    step: step.into(),
                },
                ItemName::Feature { part, body, step } => ItemText::Feature {
                    part: part.into(),
                    body: body.as_ref().map(Name::from),
                    step: step.into(),
                },
                ItemName::Component(own) => ItemText::Component(own.into()),
                ItemName::Part(own) => ItemText::Part(own.into()),
                ItemName::Body { part, body } => ItemText::Body {
                    part: part.into(),
                    body: body.into(),
                },
                ItemName::Occurrence(own) => ItemText::Occurrence(own.into()),
                ItemName::Mate(own) => ItemText::Mate(own.into()),
                ItemName::Requirement(own) => ItemText::Requirement(own.into()),
                ItemName::Output(own) => ItemText::Output(own.into()),
            },
            origin: own.origin.into(),
            outcome: own.outcome.into(),
            why: own.why.clone(),
        }
    }
}

impl From<LossText> for Loss {
    fn from(own: LossText) -> Self {
        Self {
            what: own.what.into(),
            of: match own.of {
                ItemText::Model => ItemName::Model,
                ItemText::Parameter(own) => ItemName::Parameter(own.0),
                ItemText::Sketch { part, body, step } => ItemName::Sketch {
                    part: part.0,
                    body: body.map(|b| b.0),
                    step: step.0,
                },
                ItemText::Feature { part, body, step } => ItemName::Feature {
                    part: part.0,
                    body: body.map(|b| b.0),
                    step: step.0,
                },
                ItemText::Component(own) => ItemName::Component(own.0),
                ItemText::Part(own) => ItemName::Part(own.0),
                ItemText::Body { part, body } => ItemName::Body {
                    part: part.0,
                    body: body.0,
                },
                ItemText::Occurrence(own) => ItemName::Occurrence(own.0),
                ItemText::Mate(own) => ItemName::Mate(own.0),
                ItemText::Requirement(own) => ItemName::Requirement(own.0),
                ItemText::Output(own) => ItemName::Output(own.0),
            },
            origin: own.origin.into(),
            outcome: own.outcome.into(),
            why: own.why,
        }
    }
}
