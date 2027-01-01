//! The ids of a model as data, so that a model that is stored comes back with the same ones

use std::collections::{BTreeMap, BTreeSet};

use super::{
    IdTableError, Ids, ItemId, Key, ModelError, ModelParts, NumberedSnapshot, ParametricModel,
    PartId,
};
use crate::history::ids::{ItemPath, Numbered};

/// Every id that a model gave out, by the names of now
///
/// It is unchecked, and [`ParametricModel::from_parts_with_ids`] is the only way back to a model
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelIdsSnapshot {
    /// Of the parameters
    pub params: NumberedSnapshot<Key>,
    /// Of the parts
    pub parts: NumberedSnapshot<Key>,
    /// By `(part, body)`
    pub bodies: NumberedSnapshot<(Key, Key)>,
    /// By `(part, body, step)`
    pub features: NumberedSnapshot<(Key, Key, Key)>,
    /// By `(part, body, step)` for steps that have a sketch
    pub sketches: NumberedSnapshot<(Key, Key, Key)>,
    /// Of the occurrences
    pub occurrences: NumberedSnapshot<Key>,
    /// Of the mates
    pub mates: NumberedSnapshot<Key>,
    /// Of the requirements
    pub requirements: NumberedSnapshot<Key>,
    /// Of the outputs
    pub outputs: NumberedSnapshot<Key>,
}

impl ItemPath for Key {
    fn path(&self) -> String {
        self.to_string()
    }
}

impl ItemPath for (Key, Key) {
    fn path(&self) -> String {
        format!("{} of {}", self.1, self.0)
    }
}

impl ItemPath for (Key, Key, Key) {
    fn path(&self) -> String {
        format!("{} of {} in {}", self.2, self.1, self.0)
    }
}

fn keep_first<T: Ord + Clone>(names: &mut Vec<T>) {
    let mut known = BTreeSet::new();
    names.retain(|own| known.insert(own.clone()));
}

/// The names of everything in a model that has an id, also in the definitions of a part that a
/// choice does not select now
pub(super) struct Names {
    pub(super) params: Vec<Key>,
    pub(super) parts: Vec<Key>,
    pub(super) bodies: Vec<(Key, Key)>,
    pub(super) features: Vec<(Key, Key, Key)>,
    pub(super) sketches: Vec<(Key, Key, Key)>,
    pub(super) occurrences: Vec<Key>,
    pub(super) mates: Vec<Key>,
    pub(super) requirements: Vec<Key>,
    pub(super) outputs: Vec<Key>,
}

impl Names {
    pub(super) fn of(own: &ModelParts) -> Self {
        let mut bodies = Vec::new();
        let mut features = Vec::new();
        let mut sketches = Vec::new();
        for part in &own.parts {
            for definition in part.definitions() {
                let names = definition.body_names();
                bodies.extend(names.map(|body| (part.name.clone(), body.clone())));
                for step in definition.steps() {
                    let path = (part.name.clone(), step.body.clone(), step.name.clone());
                    if step.has_sketch {
                        sketches.push(path.clone());
                    }
                    features.push(path);
                }
            }
        }
        // definitions of one part can share the names of bodies and steps
        for names in [&mut features, &mut sketches] {
            keep_first(names);
        }
        keep_first(&mut bodies);
        let params = own.parameters.formulas().iter();
        Self {
            params: params.map(|own| own.0.clone()).collect(),
            parts: own.parts.iter().map(|own| own.name.clone()).collect(),
            bodies,
            features,
            sketches,
            occurrences: own.occurrences.iter().map(|own| own.name.clone()).collect(),
            mates: own.mates.iter().map(|own| own.name.clone()).collect(),
            requirements: own
                .requirements
                .iter()
                .map(|own| own.name.clone())
                .collect(),
            outputs: own.outputs.iter().map(|own| own.name.clone()).collect(),
        }
    }
}

impl Ids {
    fn shares_any_lineage_with(&self, other: &Self) -> bool {
        self.params.shares_any_lineage_with(&other.params)
            || self.parts.shares_any_lineage_with(&other.parts)
            || self.bodies.shares_any_lineage_with(&other.bodies)
            || self.features.shares_any_lineage_with(&other.features)
            || self.sketches.shares_any_lineage_with(&other.sketches)
            || self.occurrences.shares_any_lineage_with(&other.occurrences)
            || self.mates.shares_any_lineage_with(&other.mates)
            || self
                .requirements
                .shares_any_lineage_with(&other.requirements)
            || self.outputs.shares_any_lineage_with(&other.outputs)
    }

    fn snapshot(&self) -> ModelIdsSnapshot {
        ModelIdsSnapshot {
            params: self.params.snapshot(),
            parts: self.parts.snapshot(),
            bodies: self.bodies.snapshot(),
            features: self.features.snapshot(),
            sketches: self.sketches.snapshot(),
            occurrences: self.occurrences.snapshot(),
            mates: self.mates.snapshot(),
            requirements: self.requirements.snapshot(),
            outputs: self.outputs.snapshot(),
        }
    }

    fn restored(ids: ModelIdsSnapshot, own: &ModelParts) -> Result<Self, IdTableError> {
        let names = Names::of(own);
        Ok(Self {
            params: Numbered::restored("parameter", ids.params, names.params)?,
            parts: Numbered::restored("part", ids.parts, names.parts)?,
            bodies: Numbered::restored("body", ids.bodies, names.bodies)?,
            features: Numbered::restored("feature", ids.features, names.features)?,
            sketches: Numbered::restored("sketch", ids.sketches, names.sketches)?,
            occurrences: Numbered::restored("occurrence", ids.occurrences, names.occurrences)?,
            mates: Numbered::restored("mate", ids.mates, names.mates)?,
            requirements: Numbered::restored("requirement", ids.requirements, names.requirements)?,
            outputs: Numbered::restored("output", ids.outputs, names.outputs)?,
        })
    }
}

impl ParametricModel {
    /// Reserve previously issued ids and move conflicting bindings and their
    /// transfer notes to fresh ids. The construction itself refers to names.
    pub fn reserve_ids_from(&mut self, previous: &Self) {
        let ids = &mut self.ids;
        let old = &previous.ids;
        // A surviving allocation anywhere distinguishes a derived model from
        // a rebuild, even if every item in one table was replaced.
        let disconnected = !ids.shares_any_lineage_with(old);
        let mut changes = BTreeMap::new();
        ids.params
            .reconcile(&old.params, disconnected, ItemId::Param, &mut changes);
        ids.parts
            .reconcile(&old.parts, disconnected, ItemId::Part, &mut changes);
        ids.bodies
            .reconcile(&old.bodies, disconnected, ItemId::Body, &mut changes);
        ids.features
            .reconcile(&old.features, disconnected, ItemId::Feature, &mut changes);
        ids.sketches
            .reconcile(&old.sketches, disconnected, ItemId::Sketch, &mut changes);
        ids.occurrences.reconcile(
            &old.occurrences,
            disconnected,
            ItemId::Occurrence,
            &mut changes,
        );
        ids.mates
            .reconcile(&old.mates, disconnected, ItemId::Mate, &mut changes);
        ids.requirements.reconcile(
            &old.requirements,
            disconnected,
            ItemId::Requirement,
            &mut changes,
        );
        ids.outputs
            .reconcile(&old.outputs, disconnected, ItemId::Output, &mut changes);
        for note in &mut self.noted {
            if let Some(&id) = changes.get(&note.of) {
                note.of = id;
            }
        }
    }

    /// The id of a part, whatever bodies it has
    pub fn part_id(&self, name: &Key) -> Option<PartId> {
        self.ids.parts.get(name)
    }

    /// Every id that the model gave out, to store them beside it
    pub fn ids_snapshot(&self) -> ModelIdsSnapshot {
        self.ids.snapshot()
    }

    /// The same as [`new`](Self::new) for a model that was stored with its ids
    ///
    /// Each thing gets the id that it had, and one that has none gets a new id. No id comes back that
    /// belonged to something that is gone. Fails when the ids are not those of this model
    pub fn from_parts_with_ids(
        name: Key,
        own: ModelParts,
        ids: ModelIdsSnapshot,
    ) -> Result<Self, ModelError> {
        let made = Self::new(name, own)?;
        let ids = Ids::restored(ids, &made.own)?;
        Ok(Self { ids, ..made })
    }
}
