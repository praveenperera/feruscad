//! A parametric model with the files that it needs to come back as the same model

mod formula;
mod solid;
mod text;
pub(crate) mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use feruscad_files::parametric::{
    FirstWork, FormulaError, IntentKind, ItemId, Key, ModelError, ModelParts, Origin, Outcome,
    ParametricModel, PlannedPart, Rebuilt, SketchPlanError, Status, Transfer,
};
use feruscad_kernel::{PlacementError, Solid};
use thiserror::Error;

pub use formula::FormulaTextError;
pub use solid::{Facets, ImportedFile};

use crate::digest::{Blob, Digest};
use crate::file_name::FileName;
use crate::json;
use crate::ledger::{Items, Loss};
use solid::{ReaderText, SolidText};
use text::{ModelText, RequirementText};

// each level adds a part, its steps and an operand to the archive
const MAX_TOOL_DEPTH: usize = 8;

/// Why a model cannot go into a project and come back as the same model
#[derive(Clone, Debug, PartialEq, Error)]
pub enum NotPortable {
    /// The tool construction exceeds the project nesting limit
    #[error("a project can contain at most {MAX_TOOL_DEPTH} nested Boolean tools")]
    ToolNesting,
    /// A formula that no file keeps
    #[error(transparent)]
    Formula(#[from] FormulaTextError),
    /// A number that is not finite, or another value without JSON
    #[error("the model has no text: {0}")]
    Text(String),
    /// A finished solid that its triangles alone do not give back, such as one with exact round
    /// faces. It needs the STEP file that it came from, or [`with_portable_solids`]
    #[error(
        "the imported solid of part {part} is more than its triangles, so the project needs the STEP file that it came from"
    )]
    Solid {
        /// The part that starts from it
        part: Key,
    },
    /// A STEP file from which another solid comes out than the one in the model
    #[error("the file {file} does not give the imported solid of part {part}: {why}")]
    OtherSolid {
        /// The part that starts from it
        part: Key,
        /// The file
        file: FileName,
        /// What is wrong
        why: String,
    },
    /// A file for a part that does not start from an imported solid
    #[error("there is a file for part {part}, which does not start from an imported solid")]
    NoImport {
        /// The part
        part: Key,
    },
    /// A part-keyed file for a part with several imported bodies
    #[error("part {part} has multiple imported bodies; supply imports keyed by (part, body)")]
    MultipleImportedBodies {
        /// The part
        part: Key,
    },
    /// The text of the model could not be read again
    #[error("the model does not come back from its own text: {0}")]
    NotBack(#[source] Box<ModelReadError>),
    /// Another model came out of the text. This is a fault of this crate
    #[error("another model comes back from the text of this one")]
    Differs,
}

/// Why the text of a model gives no model
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ModelReadError {
    /// The tool construction exceeds the project nesting limit
    #[error("a project can contain at most {MAX_TOOL_DEPTH} nested Boolean tools")]
    ToolNesting,
    /// No JSON, or not that of a model
    #[error("{0}")]
    Text(String),
    /// A list that is no formula
    #[error(transparent)]
    FormulaText(#[from] FormulaTextError),
    /// Parameters without a value
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// Too many parameters that need each other, one after the other
    #[error("too many parameters need each other in a row")]
    LongRow,
    /// A sketch about points that are not there
    #[error(transparent)]
    Sketch(#[from] SketchPlanError),
    /// A map that stretches a part
    #[error("the place of {occurrence}: {why}")]
    Place {
        /// The occurrence
        occurrence: Key,
        /// What is wrong
        why: PlacementError,
    },
    /// Things that do not fit together
    #[error(transparent)]
    Model(#[from] ModelError),
    /// The file with the solid of a part is not in the archive
    #[error("the solid of part {part} is not there")]
    NoSolid {
        /// The part
        part: Key,
    },
    /// The file with the solid of a part is another one than the model names
    #[error("the solid of part {part} is not the one that the model was made with")]
    AlteredSolid {
        /// The part
        part: Key,
    },
    /// The file with the solid of a part gives none
    #[error("the solid of part {0}")]
    BadSolid(String),
}

/// A model with its text in the archive and the files that the text names
///
/// Whoever holds one knows that the text gives this very model back
#[derive(Clone, Debug)]
pub(crate) struct PortableModel {
    model: ParametricModel,
    text: Blob,
    body_imports: BTreeMap<(Key, Key), ImportedFile>,
    part_imports: BTreeMap<Key, ImportedFile>,
    meshes: BTreeMap<Digest, Blob>,
}

fn part_imports_of(
    body_imports: &BTreeMap<(Key, Key), ImportedFile>,
) -> BTreeMap<Key, ImportedFile> {
    let mut counts: BTreeMap<&Key, usize> = BTreeMap::new();
    for (part, _) in body_imports.keys() {
        *counts.entry(part).or_insert(0) += 1;
    }
    body_imports
        .iter()
        .filter(|((part, _), _)| counts.get(part) == Some(&1))
        .map(|((part, _), own)| (part.clone(), own.clone()))
        .collect()
}

fn imported(parts: &[PlannedPart]) -> impl Iterator<Item = ((&Key, &Key), &Arc<Solid>)> {
    parts.iter().flat_map(|own| {
        own.bodies().filter_map(move |body| match &body.first.work {
            FirstWork::Imported(solid) => Some(((&own.name, &body.name), solid)),
            FirstWork::Pad { .. } | FirstWork::Mechanical(_) | FirstWork::Shape(_) => None,
        })
    })
}

impl PortableModel {
    /// Writes the model down, reads it back and compares both
    pub(crate) fn new(
        model: ParametricModel,
        imports: BTreeMap<Key, ImportedFile>,
    ) -> Result<Self, NotPortable> {
        let mut imported_bodies: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
        for ((part, body), _) in imported(model.parts()) {
            imported_bodies
                .entry(part.clone())
                .or_default()
                .push(body.clone());
        }
        let mut body_imports = BTreeMap::new();
        for (part, own) in imports {
            let Some(bodies) = imported_bodies.get(&part) else {
                return Err(NotPortable::NoImport { part });
            };
            if bodies.len() > 1 {
                return Err(NotPortable::MultipleImportedBodies { part });
            }
            body_imports.insert((part, bodies[0].clone()), own);
        }
        Self::new_by_body(model, body_imports)
    }

    /// Writes the model down with per-body imported source files, reads it back and compares both
    pub(crate) fn new_by_body(
        model: ParametricModel,
        body_imports: BTreeMap<(Key, Key), ImportedFile>,
    ) -> Result<Self, NotPortable> {
        let solids: BTreeMap<(&Key, &Key), &Arc<Solid>> = imported(model.parts()).collect();
        if let Some((part, _)) = body_imports
            .keys()
            .find(|(part, body)| !solids.contains_key(&(part, body)))
        {
            return Err(NotPortable::NoImport { part: part.clone() });
        }
        let mut texts = BTreeMap::new();
        let mut meshes = BTreeMap::new();
        for (&(part, body), solid) in &solids {
            let key = (part.clone(), body.clone());
            let text = if let Some(own) = body_imports.get(&key) {
                own.text()
            } else {
                let lost = |_| NotPortable::Solid { part: part.clone() };
                let mesh = solid::mesh_of(solid).map_err(lost)?;
                let sha256 = mesh.digest();
                meshes.insert(sha256, mesh);
                SolidText {
                    sha256,
                    reader: ReaderText::Mesh,
                }
            };
            texts.insert(key, text);
        }
        let text = ModelText::of(&model, texts)?;
        let text = json::written(&text).map_err(|e| NotPortable::Text(e.to_string()))?;
        let part_imports = part_imports_of(&body_imports);
        let own = Self {
            text: text.into(),
            body_imports,
            part_imports,
            meshes,
            model,
        };
        own.check()?;
        Ok(own)
    }

    fn check(&self) -> Result<(), NotPortable> {
        let back = Self::read(self.text.clone(), &|file| self.file(file));
        let back = match back {
            Ok(own) => own.model,
            Err(ModelReadError::BadSolid(why)) => return Err(self.other_solid(&why)),
            Err(why) => return Err(NotPortable::NotBack(why.into())),
        };
        let known: BTreeMap<(&Key, &Key), &Arc<Solid>> = imported(back.parts()).collect();
        for ((part, body), solid) in imported(self.model.parts()) {
            if known.get(&(part, body)).is_none_or(|own| *own != solid) {
                return Err(self
                    .body_imports
                    .get(&(part.clone(), body.clone()))
                    .map_or_else(
                        || NotPortable::Solid { part: part.clone() },
                        |own| NotPortable::OtherSolid {
                            part: part.clone(),
                            file: own.name.clone(),
                            why: "another one comes out".into(),
                        },
                    ));
            }
        }
        let original = &self.model;
        if original.name() == back.name()
            && original.parameters() == back.parameters()
            && original.parts() == back.parts()
            && original.occurrences() == back.occurrences()
            && original.mates() == back.mates()
            && original.assembly() == back.assembly()
            && original
                .requirements()
                .map(|r| r.0)
                .eq(back.requirements().map(|r| r.0))
            && original.outputs() == back.outputs()
            && original.ids_snapshot() == back.ids_snapshot()
        {
            Ok(())
        } else {
            Err(NotPortable::Differs)
        }
    }

    /// Which of the imported solids does not come back at all
    fn other_solid(&self, why: &str) -> NotPortable {
        for ((part, body), solid) in imported(self.model.parts()) {
            let Some(own) = self.body_imports.get(&(part.clone(), body.clone())) else {
                if solid::plain(solid).is_err() {
                    return NotPortable::Solid { part: part.clone() };
                }
                continue;
            };
            if let Err(why) = own.solid() {
                return NotPortable::OtherSolid {
                    part: part.clone(),
                    file: own.name.clone(),
                    why: why.to_string(),
                };
            }
        }
        NotPortable::NotBack(ModelReadError::BadSolid(why.into()).into())
    }

    /// The model behind a text of the archive. `files` has what is in the archive beside it
    pub(crate) fn read(
        text: Blob,
        files: &impl Fn(SolidFile<'_>) -> Option<Blob>,
    ) -> Result<Self, ModelReadError> {
        let own: ModelText = json::read(text.bytes()).map_err(|e| {
            // the line and the place are in the text of the error
            ModelReadError::Text(e.to_string())
        })?;
        let mut solids = BTreeMap::new();
        let mut body_imports = BTreeMap::new();
        let mut meshes = BTreeMap::new();
        for ((part, body_name), text) in own.solids() {
            let file = match &text.reader {
                ReaderText::Mesh => SolidFile::Mesh(text.sha256),
                ReaderText::Step { file, .. } => SolidFile::Import(file),
            };
            let contents = files(file);
            let contents =
                contents.ok_or_else(|| ModelReadError::NoSolid { part: part.clone() })?;
            if contents.digest() != text.sha256 {
                return Err(ModelReadError::AlteredSolid { part: part.clone() });
            }
            let solid = match &text.reader {
                ReaderText::Mesh => {
                    let solid = solid::solid_of(contents.bytes());
                    meshes.insert(text.sha256, contents);
                    solid
                }
                ReaderText::Step { file, body, facets } => {
                    let import = ImportedFile {
                        name: file.clone(),
                        contents,
                        body: *body,
                        facets: (*facets).into(),
                    };
                    let solid = import.solid();
                    body_imports.insert((part.clone(), body_name.clone()), import);
                    solid
                }
            };
            let bad = |why| ModelReadError::BadSolid(solid::of_part(part, &why));
            solids.insert(
                (part.clone(), body_name.clone()),
                Arc::new(solid.map_err(bad)?),
            );
        }
        let part_imports = part_imports_of(&body_imports);
        Ok(Self {
            model: own.model(&solids)?,
            text,
            body_imports,
            part_imports,
            meshes,
        })
    }

    pub(crate) fn invalidate_verdicts(&mut self, change: &str) {
        self.model.invalidate_verdicts(change);
    }

    pub(crate) fn model(&self) -> &ParametricModel {
        &self.model
    }

    /// The JSON of the model, whose digest stands for the model and the solids that it starts from
    pub(crate) fn text(&self) -> &Blob {
        &self.text
    }

    pub(crate) fn imports(&self) -> &BTreeMap<Key, ImportedFile> {
        &self.part_imports
    }

    pub(crate) fn body_imports(&self) -> &BTreeMap<(Key, Key), ImportedFile> {
        &self.body_imports
    }

    pub(crate) fn meshes(&self) -> impl Iterator<Item = (Digest, &Blob)> {
        self.meshes.iter().map(|(digest, own)| (*digest, own))
    }

    fn file(&self, file: SolidFile<'_>) -> Option<Blob> {
        match file {
            SolidFile::Mesh(digest) => self.meshes.get(&digest).cloned(),
            SolidFile::Import(name) => {
                let mut all = self.body_imports.values();
                all.find(|own| own.name == *name)
                    .map(|own| own.contents.clone())
            }
        }
    }

    /// What nobody can work out again from the model itself: the notes about it, and the answers
    /// that a change took away
    pub(crate) fn notes(&self) -> Vec<Loss> {
        notes_of(&self.model)
    }

    /// The model with the notes that were kept, and those that are about nothing in it
    pub(crate) fn with_notes(mut self, notes: Vec<Loss>) -> (Self, Vec<Loss>) {
        let (model, lost) = noted(self.model, notes);
        self.model = model;
        (self, lost)
    }

    /// Drops stored invalidation notes for requirements that now have fresh verdicts, keeping item
    /// IDs, serialized model text, and digest unchanged
    pub(crate) fn drop_verdict_notes(&mut self, requirements: &BTreeSet<Key>) {
        self.model.clear_verdict_notes(requirements);
    }

    /// Install fresh verdicts without changing item IDs, serialized model text or digest.
    pub(crate) fn apply_rebuild(&mut self, rebuilt: &Rebuilt) {
        let mut built = rebuilt.model().clone();
        let checked: BTreeSet<Key> = built
            .requirements()
            .filter(|(_, status)| matches!(status, Status::Measured | Status::Failed { .. }))
            .map(|(req, _)| req.name.clone())
            .collect();
        built.clear_verdict_notes(&checked);
        self.model = built;
    }

    /// What a verdict about some requirements is about, as text. None if one is not in the model
    pub(crate) fn requirement_texts<'a>(
        &self,
        names: impl IntoIterator<Item = &'a Key>,
    ) -> Option<Vec<Vec<u8>>> {
        let text = |name: &Key| {
            let mut all = self.model.requirements().map(|own| own.0);
            let own =
                RequirementText::of(all.find(|own| own.name == *name)?, self.model.parameters())
                    .ok()?;
            json::written(&own).ok()
        };
        names.into_iter().map(text).collect()
    }
}

/// All that a model is made of, without its answers and notes
fn parts_of(model: &ParametricModel) -> ModelParts {
    ModelParts {
        parameters: model.parameters().clone(),
        parts: model.parts().to_vec(),
        occurrences: model.occurrences().to_vec(),
        mates: model.mates().to_vec(),
        requirements: model.requirements().map(|own| own.0.clone()).collect(),
        outputs: model.outputs().to_vec(),
    }
}

fn is_cleared_verdict_note(own: &Loss, cleared: &BTreeSet<Key>) -> bool {
    own.what == IntentKind::Verdicts
        && own.outcome == Outcome::Invalidated
        && matches!(&own.of, crate::ledger::ItemName::Requirement(name) if cleared.contains(name))
}

fn notes_of(model: &ParametricModel) -> Vec<Loss> {
    // a model first tells what its imported solids lack, and tells that anew whenever it is made
    let fresh = ParametricModel::new(model.name().clone(), parts_of(model));
    let known = fresh.map_or(0, |own| own.transfers().len());
    let gone: BTreeSet<Key> = model
        .requirements()
        .filter(|(_, status)| matches!(status, Status::Invalidated { .. }))
        .map(|(req, _)| req.name.clone())
        .collect();
    let items = Items::of(model);
    // a model keeps no note about something that it does not have; keep the fresh invalidation
    // entries ahead of any older stored invalidation note for the same requirement
    let mut seen_gone = BTreeSet::new();
    let notes = model.transfers().into_iter().skip(known);
    notes
        .filter_map(|own| items.loss(&own))
        .filter(|own| {
            if is_cleared_verdict_note(own, &gone)
                && let crate::ledger::ItemName::Requirement(name) = &own.of
            {
                return seen_gone.insert(name.clone());
            }
            true
        })
        .collect()
}

fn noted(mut model: ParametricModel, notes: Vec<Loss>) -> (ParametricModel, Vec<Loss>) {
    let mut lost = Vec::new();
    for own in notes {
        match own.of.id_in(&model) {
            Some(of) => {
                model = model
                    .with_note(own.transfer(of))
                    .expect("id_in returned an id present in the model");
            }
            None => lost.push(own),
        }
    }
    (model, lost)
}

/// A file with a solid, by what the text of a model says about it
#[derive(Clone, Copy, Debug)]
pub(crate) enum SolidFile<'a> {
    Mesh(Digest),
    Import(&'a FileName),
}

/// The model with only the triangles and the names of faces for each imported solid that has more,
/// and the parts whose solids lost something
///
/// Use it for a solid without a STEP file, such as one that another program made in memory. Each loss
/// gets a note in the model. It is another model than before, so nobody has looked at its
/// requirements yet
pub fn with_portable_solids(
    model: &ParametricModel,
) -> Result<(ParametricModel, Vec<Key>), NotPortable> {
    let mut parts = model.parts().to_vec();
    let mut lost = Vec::new();
    for own in &mut parts {
        let part_name = own.name.clone();
        for body in own.bodies_mut() {
            let FirstWork::Imported(solid) = &mut body.first.work else {
                continue;
            };
            let part = || NotPortable::Solid {
                part: part_name.clone(),
            };
            let plain = Arc::new(solid::plain(solid).map_err(|_| part())?);
            if plain != *solid {
                *solid = plain;
                lost.push((
                    part_name.clone(),
                    body.name.clone(),
                    body.first.name.clone(),
                ));
            }
        }
    }
    if lost.is_empty() {
        return Ok((model.clone(), Vec::new()));
    }
    let own = ModelParts {
        parts,
        ..parts_of(model)
    };
    let back = |why| NotPortable::NotBack(ModelReadError::Model(why).into());
    let ids = model.ids_snapshot();
    let made =
        ParametricModel::from_parts_with_ids(model.name().clone(), own, ids).map_err(back)?;
    let made = made.with_assembly(model.assembly().clone()).map_err(back)?;
    let (mut made, _) = noted(made, notes_of(model));
    for (part, body, step) in &lost {
        if let Some(id) = made.feature_id(part, body, step) {
            let note = Transfer {
                what: IntentKind::Geometry,
                of: ItemId::Feature(id),
                origin: Origin::Imported,
                outcome: Outcome::Approximated,
                why: "only the triangles and the names of its faces are kept".into(),
            };
            made = made.with_note(note).map_err(back)?;
        }
    }
    let mut seen = BTreeSet::new();
    let affected = lost
        .into_iter()
        .map(|own| own.0)
        .filter(|part| seen.insert(part.clone()))
        .collect();
    Ok((made, affected))
}
