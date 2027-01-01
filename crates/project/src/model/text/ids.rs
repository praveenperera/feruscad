//! The ids of a model, by the names that things have in the same text

use feruscad_files::parametric::{IdTableError, ModelIdsSnapshot, NumberedSnapshot};

use super::*;

/// All ids of a model. An archive from before they were stored has none
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct IdsText {
    parameters: Table<Name>,
    parts: Table<Name>,
    /// By the part and the body
    bodies: Table<(Name, Name)>,
    /// By the part, the body and the step
    features: Table<(Name, Name, Name)>,
    sketches: Table<(Name, Name, Name)>,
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

/// A name as a fault tells it
trait Told: Ord {
    fn told(&self) -> String;
}

impl Told for Key {
    fn told(&self) -> String {
        self.to_string()
    }
}

impl Told for (Key, Key) {
    fn told(&self) -> String {
        format!("{} of {}", self.1, self.0)
    }
}

impl Told for (Key, Key, Key) {
    fn told(&self) -> String {
        format!("{} of {} in {}", self.2, self.1, self.0)
    }
}

impl<N: Text<Own: Told>> Table<N> {
    fn of(own: &NumberedSnapshot<N::Own>) -> Written<Self> {
        let entries = own.entries.iter();
        let entries = entries.map(|(name, id)| Ok((N::of(name, Room::ALL)?, *id)));
        Ok(Self {
            next: own.next,
            entries: entries.collect::<Written<_>>()?,
        })
    }

    fn snapshot(self, kind: &'static str) -> Read<NumberedSnapshot<N::Own>> {
        let mut entries = BTreeMap::new();
        for (name, id) in self.entries {
            let name = name.own(Room::ALL)?;
            if entries.contains_key(&name) {
                let name = name.told();
                return Err(ModelError::from(IdTableError::Twice { kind, name }).into());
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
    pub(super) fn of(own: &ModelIdsSnapshot) -> Written<Self> {
        Ok(Self {
            parameters: Table::of(&own.params)?,
            parts: Table::of(&own.parts)?,
            bodies: Table::of(&own.bodies)?,
            features: Table::of(&own.features)?,
            sketches: Table::of(&own.sketches)?,
            occurrences: Table::of(&own.occurrences)?,
            mates: Table::of(&own.mates)?,
            requirements: Table::of(&own.requirements)?,
            outputs: Table::of(&own.outputs)?,
        })
    }

    /// The ids as numbers, which only a model can check
    pub(super) fn snapshot(self) -> Read<ModelIdsSnapshot> {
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
