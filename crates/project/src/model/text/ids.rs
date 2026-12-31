//! The ids of a model, by the names that things have in the same text

use std::collections::BTreeMap;

use feruscad_files::parametric::{
    IdTableError, Key, ModelIdsSnapshot, NumberedSnapshot, ParametricModel,
};
use serde::{Deserialize, Serialize};

use crate::json::Name;

/// All ids of a model. An archive from before they were stored has none
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct IdsText {
    parameters: Table<Name>,
    parts: Table<Name>,
    bodies: Table<BodyText>,
    features: Table<StepText>,
    sketches: Table<StepText>,
    occurrences: Table<Name>,
    mates: Table<Name>,
    requirements: Table<Name>,
    outputs: Table<Name>,
}

/// The ids of one kind of thing
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table<N> {
    /// The id of the next new thing, above those of all things that were ever there
    next: u32,
    entries: Vec<(N, u32)>,
}

/// The part and the body
#[derive(Debug, Serialize, Deserialize)]
struct BodyText(Name, Name);

/// The part, the body and the step
#[derive(Debug, Serialize, Deserialize)]
struct StepText(Name, Name, Name);

/// A name in this text for one in a model
trait NameText: Sized {
    type Own: Ord;

    fn of(own: &Self::Own) -> Self;
    fn own(self) -> Self::Own;
    fn words(own: &Self::Own) -> String;
}

impl NameText for Name {
    type Own = Key;

    fn of(own: &Key) -> Self {
        own.into()
    }

    fn own(self) -> Key {
        self.0
    }

    fn words(own: &Key) -> String {
        own.to_string()
    }
}

impl NameText for BodyText {
    type Own = (Key, Key);

    fn of((part, body): &Self::Own) -> Self {
        Self(part.into(), body.into())
    }

    fn own(self) -> Self::Own {
        (self.0.0, self.1.0)
    }

    fn words((part, body): &Self::Own) -> String {
        format!("{body} of {part}")
    }
}

impl NameText for StepText {
    type Own = (Key, Key, Key);

    fn of((part, body, step): &Self::Own) -> Self {
        Self(part.into(), body.into(), step.into())
    }

    fn own(self) -> Self::Own {
        (self.0.0, self.1.0, self.2.0)
    }

    fn words((part, body, step): &Self::Own) -> String {
        format!("{step} of {body} in {part}")
    }
}

impl<N: NameText> Table<N> {
    fn of(own: &NumberedSnapshot<N::Own>) -> Self {
        let entries = own.entries.iter().map(|(name, id)| (N::of(name), *id));
        Self {
            next: own.next,
            entries: entries.collect(),
        }
    }

    fn snapshot(self, kind: &'static str) -> Result<NumberedSnapshot<N::Own>, IdTableError> {
        let mut entries = BTreeMap::new();
        for (name, id) in self.entries {
            let name = name.own();
            if entries.contains_key(&name) {
                return Err(IdTableError::Twice {
                    kind,
                    name: N::words(&name),
                });
            }
            entries.insert(name, id);
        }
        Ok(NumberedSnapshot {
            entries,
            next: self.next,
        })
    }
}

impl IdsText {
    pub(super) fn of(model: &ParametricModel) -> Self {
        let own = model.ids_snapshot();
        Self {
            parameters: Table::of(&own.params),
            parts: Table::of(&own.parts),
            bodies: Table::of(&own.bodies),
            features: Table::of(&own.features),
            sketches: Table::of(&own.sketches),
            occurrences: Table::of(&own.occurrences),
            mates: Table::of(&own.mates),
            requirements: Table::of(&own.requirements),
            outputs: Table::of(&own.outputs),
        }
    }

    /// The ids as numbers, which only a model can check
    pub(super) fn snapshot(self) -> Result<ModelIdsSnapshot, IdTableError> {
        Ok(ModelIdsSnapshot {
            params: self.parameters.snapshot("parameter")?,
            parts: self.parts.snapshot("part")?,
            bodies: self.bodies.snapshot("body")?,
            features: self.features.snapshot("feature")?,
            sketches: self.sketches.snapshot("sketch")?,
            occurrences: self.occurrences.snapshot("occurrence")?,
            mates: self.mates.snapshot("mate")?,
            requirements: self.requirements.snapshot("requirement")?,
            outputs: self.outputs.snapshot("output")?,
        })
    }
}
