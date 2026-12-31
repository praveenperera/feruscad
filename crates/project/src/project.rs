//! A design with all that belongs to it

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    Checker, FirstWork, Key, ParametricModel, RebuildError, RebuildReport, Rebuilt,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::artifact::{Artifact, ArtifactDraft, MadeFrom};
use crate::digest::{Blob, Digest, Fields};
use crate::file_name::FileName;
use crate::ledger::Items;
use crate::model::{ImportedFile, NotPortable, PortableModel};
use crate::verification::{
    Binding, Cause, Evidence, GeometryBinding, Standing, VerdictDraft, Verification, Verifications,
    answers,
};

/// Why a project cannot be made or changed in this way
#[derive(Clone, Debug, PartialEq, Error)]
pub enum ProjectError {
    /// The first file of the source is not among its files
    #[error("the source has no file {0}, which it should start from")]
    NoEntry(FileName),
    /// Two names that are one on a system without capital letters
    #[error("the names {0} and {1} are the same on some systems")]
    Clash(FileName, FileName),
    /// A model that would not come back as it is
    #[error(transparent)]
    NotPortable(#[from] NotPortable),
    /// The source changed after the model was made from it. What is known about the model says
    /// nothing about the source then
    #[error("the source changed since the model was made from it")]
    ModelBehindSource,
    /// A verdict about nothing
    #[error("a verdict needs a requirement that it is about")]
    NoRequirement,
    /// A verdict about a requirement that the model does not have
    #[error("the model has no requirement {0}")]
    UnknownRequirement(Key),
    /// A verdict about a file that the project does not have
    #[error("the project has no finished file {0}")]
    UnknownArtifact(FileName),
    /// A verdict about a file that was made from another version of the design
    #[error("the file {0} was made from another version of the design")]
    StaleArtifact(FileName),
    /// A file that tells what became of a thing which is not in the model
    #[error("the file {0} tells about something that is not in the model")]
    UnknownItem(FileName),
    /// The model cannot be built with its sizes of now
    #[error(transparent)]
    Rebuild(#[from] RebuildError),
}

/// The `.fcad` files of a design, and the one that it starts from
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    entry: FileName,
    files: BTreeMap<FileName, Blob>,
}

/// Finds two names that one folder cannot hold on every system, including a file and a folder with
/// the same name
pub(crate) fn check_names<'a>(
    names: impl IntoIterator<Item = &'a FileName>,
) -> Result<(), ProjectError> {
    let mut files: BTreeMap<String, &FileName> = BTreeMap::new();
    let mut folders: BTreeMap<String, &FileName> = BTreeMap::new();
    for own in names {
        let folded = own.folded();
        if let Some(other) = files.insert(folded.clone(), own)
            && other != own
        {
            return Err(ProjectError::Clash(other.clone(), own.clone()));
        }
        if let Some(other) = folders.get(&folded) {
            return Err(ProjectError::Clash((*other).clone(), own.clone()));
        }
        for (i, _) in folded.match_indices('/') {
            let dir = &folded[..i];
            if let Some(other) = files.get(dir) {
                return Err(ProjectError::Clash((*other).clone(), own.clone()));
            }
            folders.entry(dir.into()).or_insert(own);
        }
    }
    Ok(())
}

impl Sources {
    /// Files by the names under which they include each other
    pub fn new(
        entry: FileName,
        files: impl IntoIterator<Item = (FileName, Vec<u8>)>,
    ) -> Result<Self, ProjectError> {
        let files = files.into_iter().map(|(name, own)| (name, own.into()));
        Self::of_blobs(entry, files.collect())
    }

    pub(crate) fn of_blobs(
        entry: FileName,
        files: BTreeMap<FileName, Blob>,
    ) -> Result<Self, ProjectError> {
        if !files.contains_key(&entry) {
            return Err(ProjectError::NoEntry(entry));
        }
        check_names(files.keys())?;
        Ok(Self { entry, files })
    }

    /// The file that the design starts from
    pub fn entry(&self) -> &FileName {
        &self.entry
    }

    /// All files with their names
    pub fn files(&self) -> &BTreeMap<FileName, Blob> {
        &self.files
    }

    /// The digest over all files with their names, and which one is the first
    pub fn digest(&self) -> Digest {
        let all = Fields::new("feruscad.project source 1").with(self.entry.as_str().as_bytes());
        let with = |all: Fields, (name, own): (&FileName, &Blob)| {
            all.with(name.as_str().as_bytes()).with_digest(own.digest())
        };
        self.files.iter().fold(all, with).end()
    }
}

/// What a note beside the design is about
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataKind {
    /// The profile of a printer, such as `printer.json`
    Printer,
    /// The filament or another material
    Material,
    /// Anything else that a checker or a person should know
    Note,
}

/// A note beside the design. Every verdict is bound to all of them, as each can change an answer
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// What it is about
    pub kind: MetadataKind,
    /// Its bytes
    pub contents: Blob,
}

/// What a project starts with
#[derive(Clone, Debug)]
pub struct ProjectParts {
    /// The `.fcad` files
    pub sources: Sources,
    /// The model that they give, with the answers to its requirements
    pub model: ParametricModel,
    /// The STEP files of the parts that start from an imported solid. A part without one here keeps
    /// the triangles of its solid, if those are all that there is to it
    pub imports: BTreeMap<Key, ImportedFile>,
    /// Notes about printers and materials
    pub metadata: BTreeMap<FileName, Metadata>,
}

/// A design with its source, model, notes, finished files and verdicts
///
/// Nothing in it can change without a look at what that means for the rest: a verdict that is about
/// other bytes than those of now is [`Standing::Invalidated`], and a finished file that was made from
/// another design is no longer [fresh](Self::is_fresh)
#[derive(Clone, Debug)]
pub struct Project {
    sources: Sources,
    model: PortableModel,
    /// The source that the model was made from
    model_source: Digest,
    metadata: BTreeMap<FileName, Metadata>,
    artifacts: BTreeMap<FileName, Artifact>,
    verifications: Verifications,
}

/// What an archive says about a project, which was read and not yet put together
pub(crate) struct ReadParts {
    pub(crate) sources: Sources,
    pub(crate) model: PortableModel,
    pub(crate) model_source: Digest,
    pub(crate) metadata: BTreeMap<FileName, Metadata>,
    pub(crate) artifacts: BTreeMap<FileName, Artifact>,
    pub(crate) verifications: Verifications,
}

impl From<ReadParts> for Project {
    fn from(own: ReadParts) -> Self {
        let ReadParts {
            sources,
            model,
            model_source,
            metadata,
            artifacts,
            verifications,
        } = own;
        Self {
            sources,
            model,
            model_source,
            metadata,
            artifacts,
            verifications,
        }
    }
}

impl Project {
    /// A project without finished files
    ///
    /// The answers that the model has to its requirements become verdicts about this very project, so
    /// a claim in it has to be about these sources and notes. Later answers from outside come through
    /// [`with_verdict`](Self::with_verdict) alone. Fails when the model would not come back as it is
    pub fn new(own: ProjectParts) -> Result<Self, ProjectError> {
        let ProjectParts {
            sources,
            model,
            imports,
            metadata,
        } = own;
        Self::build(sources, portable(model, imports)?, metadata)
    }

    /// A project without finished files whose imported STEP files are keyed by `(part, body)`
    ///
    /// Use this instead of [`Self::new`] when a part has several imported bodies. Fails when the
    /// model would not come back as it is
    pub fn new_with_body_imports(
        sources: Sources,
        model: ParametricModel,
        body_imports: BTreeMap<(Key, Key), ImportedFile>,
        metadata: BTreeMap<FileName, Metadata>,
    ) -> Result<Self, ProjectError> {
        Self::build(sources, portable_by_body(model, body_imports)?, metadata)
    }

    fn build(
        sources: Sources,
        model: PortableModel,
        metadata: BTreeMap<FileName, Metadata>,
    ) -> Result<Self, ProjectError> {
        check_names(metadata.keys())?;
        let model_source = sources.digest();
        let mut made = Self {
            sources,
            model,
            model_source,
            metadata,
            artifacts: BTreeMap::new(),
            verifications: Verifications::default(),
        };
        for own in made.answers() {
            made.verifications.put(own);
        }
        Ok(made)
    }

    /// The `.fcad` files
    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    /// The model. What it says about its requirements is what was known when it got here. The answers
    /// of the project are its [`verifications`](Self::verifications), and a model that was opened from
    /// an archive has no others
    pub fn model(&self) -> &ParametricModel {
        self.model.model()
    }

    /// The digest of the text of the model, which also stands for its imported solids
    pub fn model_digest(&self) -> Digest {
        self.model.text().digest()
    }

    /// The STEP files for parts that have a single imported body
    ///
    /// Use [`Self::body_imports`] to inspect all imported STEP files, including multi-body parts
    pub fn imports(&self) -> &BTreeMap<Key, ImportedFile> {
        self.model.imports()
    }

    /// All imported STEP files keyed by `(part, body)`
    pub fn body_imports(&self) -> &BTreeMap<(Key, Key), ImportedFile> {
        self.model.body_imports()
    }

    /// Notes about printers and materials
    pub fn metadata(&self) -> &BTreeMap<FileName, Metadata> {
        &self.metadata
    }

    /// Finished files, also those that were made from another version of the design
    pub fn artifacts(&self) -> &BTreeMap<FileName, Artifact> {
        &self.artifacts
    }

    /// Whether the source changed since the model was made from it
    pub fn is_model_behind_source(&self) -> bool {
        self.model_source != self.sources.digest()
    }

    /// Whether a finished file was made from the source and the model as they are now. None if there
    /// is no such file
    pub fn is_fresh(&self, artifact: &FileName) -> Option<bool> {
        let own = self.artifacts.get(artifact)?;
        Some(own.made_from == self.design())
    }

    /// Every verdict that anybody gave, each with whether it counts for the project as it is now
    pub fn verifications(&self) -> impl ExactSizeIterator<Item = (&Verification, Standing)> {
        let all = self.verifications.iter();
        all.map(|own| (own, self.standing(own)))
    }

    /// Whether a verdict is about this project as it is now
    pub fn standing(&self, own: &Verification) -> Standing {
        let bound = match &own.evidence {
            Evidence::Bound(own) => own,
            Evidence::Revoked(why) => {
                return Standing::Invalidated(vec![Cause::Revoked(why.clone())]);
            }
        };
        let geometry = match &bound.geometry {
            None => true,
            Some(own) => self.geometry_digest(&own.artifacts) == Some(own.digest),
        };
        let inputs = self.inputs_digest(&own.requirements, &own.settings);
        let same = [
            (Cause::Source, bound.source == self.sources.digest()),
            (Cause::Model, bound.model == self.model_digest()),
            (Cause::Geometry, geometry),
            (Cause::CheckInputs, inputs == Some(bound.check_inputs)),
        ];
        let causes = same.into_iter().filter(|(_, is_same)| !is_same);
        let causes: Vec<Cause> = causes.map(|own| own.0).collect();
        if causes.is_empty() {
            Standing::Current
        } else {
            Standing::Invalidated(causes)
        }
    }

    // retain the specific digest mismatches, but never let undo revive a matching record
    fn edited(mut self, change: &str) -> Self {
        self.model.invalidate_verdicts(change);
        let mut old = std::mem::take(&mut self.verifications);
        old.invalidate(change, |own| self.standing(own).is_current());
        self.verifications = old;
        self
    }

    /// The project with other source files. The model stays behind until
    /// [`with_model`](Self::with_model) brings the one that they give
    pub fn with_sources(self, sources: Sources) -> Self {
        if sources == self.sources {
            return self;
        }
        Self { sources, ..self }.edited("source files changed")
    }

    /// The project with the model that its source files give now
    ///
    /// Replacing the model invalidates prior verification, even when undo restores its bytes.
    /// Use [`Self::rechecked`] for new measurements and [`Self::with_verdict`] for outside answers.
    /// `imports` has files for new imported solids of single-import parts. Use
    /// [`Self::with_model_body_imports`] for multi-body parts
    pub fn with_model(
        self,
        model: ParametricModel,
        imports: BTreeMap<Key, ImportedFile>,
    ) -> Result<Self, ProjectError> {
        let mut by_body = BTreeMap::new();
        for (part, own) in imports {
            let bodies: Vec<Key> = model
                .parts()
                .iter()
                .find(|p| p.name == part)
                .into_iter()
                .flat_map(|p| p.bodies())
                .filter(|b| matches!(b.first.work, FirstWork::Imported(_)))
                .map(|b| b.name.clone())
                .collect();
            match bodies.as_slice() {
                [] => return Err(NotPortable::NoImport { part }.into()),
                [body] => {
                    by_body.insert((part, body.clone()), own);
                }
                _ => return Err(NotPortable::MultipleImportedBodies { part }.into()),
            }
        }
        self.with_model_body_imports(model, by_body)
    }

    /// The project with a replacement model and per-body STEP imports keyed by `(part, body)`
    ///
    /// Unchanged imported bodies keep their previous STEP files unless replaced in `body_imports`,
    /// also under another name
    pub fn with_model_body_imports(
        self,
        mut model: ParametricModel,
        body_imports: BTreeMap<(Key, Key), ImportedFile>,
    ) -> Result<Self, ProjectError> {
        let solid_of = |model: &ParametricModel, part: &Key, body_name: &Key| {
            let own = model.parts().iter().find(|own| own.name == *part)?;
            let body = own.bodies().find(|body| body.name == *body_name)?;
            match &body.first.work {
                FirstWork::Imported(solid) => Some(solid.clone()),
                FirstWork::Pad { .. } | FirstWork::Mechanical(_) | FirstWork::Shape(_) => None,
            }
        };
        let imported_paths = |model: &ParametricModel| {
            let mut paths = BTreeMap::new();
            for part in model.parts() {
                for body in part.bodies() {
                    if matches!(body.first.work, FirstWork::Imported(_))
                        && let Some(id) = model.body_id(&part.name, &body.name)
                    {
                        paths.insert(id, (part.name.clone(), body.name.clone()));
                    }
                }
            }
            paths
        };
        let incoming = imported_paths(&model);
        model.reserve_ids_from(self.model());
        let reconciled = imported_paths(&model);

        // A held model can still carry the numbers from before a reorder.
        // Give reconciled ids priority even when two solids are equal.
        let mut all = BTreeMap::new();
        for paths in [&reconciled, &incoming] {
            for ((part, body), own) in self.model.body_imports() {
                if let Some(id) = self.model().body_id(part, body)
                    && let Some(path) = paths.get(&id)
                    && let Some(solid) = solid_of(self.model(), part, body)
                    && solid_of(&model, &path.0, &path.1) == Some(solid)
                {
                    all.entry(path.clone()).or_insert_with(|| own.clone());
                }
            }
        }
        // An equal copy may have taken the original body's incoming id.
        for (path, own) in self.model.body_imports() {
            if let Some(solid) = solid_of(self.model(), &path.0, &path.1)
                && solid_of(&model, &path.0, &path.1) == Some(solid)
            {
                all.entry(path.clone()).or_insert_with(|| own.clone());
            }
        }
        all.extend(body_imports);
        Ok(Self {
            model: portable_by_body(model, all)?,
            model_source: self.sources.digest(),
            ..self
        }
        .edited("model replaced"))
    }

    /// The project after a new look at each requirement that the model can measure itself
    ///
    /// The answers from outside stay as they are, and one that does not count any more needs a new
    /// look outside. Fails when the model cannot be built
    pub fn rechecked(mut self) -> Result<Self, ProjectError> {
        self.check_model()?;
        self.apply_rebuild(&self.model().rebuild()?);
        Ok(self)
    }

    /// Like [Self::rechecked], reusing unaffected geometry, placements and checks.
    /// Keep the returned build for the next edit. Outside verdicts retain their
    /// [standing](Self::standing), even when an edit is undone.
    pub fn rechecked_from(
        mut self,
        previous: &Rebuilt,
    ) -> Result<(Self, Rebuilt, RebuildReport), ProjectError> {
        self.check_model()?;
        let (rebuilt, report) = self.model().rebuild_from(previous)?;
        self.apply_rebuild(&rebuilt);
        Ok((self, rebuilt, report))
    }

    fn apply_rebuild(&mut self, rebuilt: &Rebuilt) {
        self.model.apply_rebuild(rebuilt);
        // Even reused measurements need bindings to the current project.
        for own in self.answers() {
            self.verifications.put_measured(own);
        }
    }

    /// The project with a note, in place of one with the same name. Verdicts from before it do not
    /// count any more
    pub fn with_metadata(self, name: FileName, own: Metadata) -> Result<Self, ProjectError> {
        if self.metadata.get(&name) == Some(&own) {
            return Ok(self);
        }
        let mut metadata = self.metadata;
        metadata.insert(name, own);
        check_names(metadata.keys())?;
        Ok(Self { metadata, ..self }.edited("check inputs changed"))
    }

    /// The project without a note
    pub fn without_metadata(mut self, name: &FileName) -> Self {
        if self.metadata.remove(name).is_some() {
            self.edited("check inputs changed")
        } else {
            self
        }
    }

    /// The project with a file that somebody made from it as it is now, in place of one with the same
    /// name
    pub fn with_artifact(mut self, own: ArtifactDraft) -> Result<Self, ProjectError> {
        self.check_model()?;
        let items = Items::of(self.model());
        let losses = own.transfers.iter().map(|own| items.loss(own)).collect();
        let losses: Option<Vec<_>> = losses;
        let made = Artifact {
            format: own.format,
            role: own.role,
            contents: own.contents.into(),
            made_from: self.design(),
            losses: losses.ok_or_else(|| ProjectError::UnknownItem(own.name.clone()))?,
        };
        let unchanged = self.artifacts.get(&own.name).is_some_and(|previous| {
            previous.format == made.format && previous.contents == made.contents
        });
        if !unchanged {
            self.verifications.artifact_changed(&own.name);
        }
        let mut artifacts = self.artifacts;
        artifacts.insert(own.name, made);
        check_names(artifacts.keys())?;
        Ok(Self { artifacts, ..self })
    }

    /// The project without a finished file. Verdicts about it do not count any more
    pub fn without_artifact(mut self, name: &FileName) -> Self {
        if self.artifacts.remove(name).is_some() {
            self.verifications.artifact_changed(name);
        }
        self
    }

    /// The project with the word of a checker, in place of the one that it gave about the same
    /// requirements before
    ///
    /// The digests come from the project itself, so nobody can give a verdict about bytes that are
    /// not here
    pub fn with_verdict(mut self, own: VerdictDraft) -> Result<Self, ProjectError> {
        self.check_model()?;
        if own.requirements.is_empty() {
            return Err(ProjectError::NoRequirement);
        }
        for name in &own.requirements {
            if self.model().requirement_id(name).is_none() {
                return Err(ProjectError::UnknownRequirement(name.clone()));
            }
        }
        for name in &own.artifacts {
            match self.is_fresh(name) {
                Some(true) => {}
                Some(false) => return Err(ProjectError::StaleArtifact(name.clone())),
                None => return Err(ProjectError::UnknownArtifact(name.clone())),
            }
        }
        let binding = self.binding(&own.requirements, &own.settings, own.artifacts);
        self.model.drop_verdict_notes(&own.requirements);
        let made = Verification {
            requirements: own.requirements,
            by: Checker::Outside(own.by),
            settings: own.settings,
            verdict: own.verdict,
            evidence: Evidence::Bound(binding),
        };
        self.verifications.put(made);
        Ok(self)
    }

    pub(crate) fn portable_model(&self) -> &PortableModel {
        &self.model
    }

    pub(crate) fn model_source(&self) -> Digest {
        self.model_source
    }

    pub(crate) fn all_verifications(&self) -> &Verifications {
        &self.verifications
    }

    fn design(&self) -> MadeFrom {
        MadeFrom {
            source: self.sources.digest(),
            model: self.model_digest(),
        }
    }

    fn check_model(&self) -> Result<(), ProjectError> {
        if self.is_model_behind_source() {
            Err(ProjectError::ModelBehindSource)
        } else {
            Ok(())
        }
    }

    /// What the model says about its requirements, as if it was said about this project
    fn answers(&self) -> Vec<Verification> {
        let none = BTreeSet::new;
        answers(self.model(), |own| self.binding(own, "", none()))
    }

    /// What a verdict of now is about. The requirements and the files have to be there
    fn binding(
        &self,
        requirements: &BTreeSet<Key>,
        settings: &str,
        artifacts: BTreeSet<FileName>,
    ) -> Binding {
        let geometry = (!artifacts.is_empty()).then(|| GeometryBinding {
            digest: self
                .geometry_digest(&artifacts)
                .expect("the files were found in the project"),
            artifacts,
        });
        Binding {
            source: self.sources.digest(),
            model: self.model_digest(),
            geometry,
            check_inputs: self
                .inputs_digest(requirements, settings)
                .expect("the requirements were found in the model"),
        }
    }

    /// None if one of the files is not there
    fn geometry_digest(&self, artifacts: &BTreeSet<FileName>) -> Option<Digest> {
        let mut all = Fields::new("feruscad.project geometry 1");
        for name in artifacts {
            let own = self.artifacts.get(name)?;
            all = all
                .with(name.as_str().as_bytes())
                .with(&word_of(&own.format))
                .with_digest(own.contents.digest());
        }
        Some(all.end())
    }

    /// None if one of the requirements is not in the model
    fn inputs_digest(&self, requirements: &BTreeSet<Key>, settings: &str) -> Option<Digest> {
        let mut all = Fields::new("feruscad.project check inputs 1").with(settings.as_bytes());
        let texts = self.model.requirement_texts(requirements)?;
        // the count keeps the requirements and the notes behind them apart
        all = all.with(&(texts.len() as u64).to_le_bytes());
        for own in texts {
            all = all.with(&own);
        }
        for (name, own) in &self.metadata {
            all = all
                .with(name.as_str().as_bytes())
                .with(&word_of(&own.kind))
                .with_digest(own.contents.digest());
        }
        Some(all.end())
    }
}

/// The word that the archive has for one of a list of choices
fn word_of(own: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(own).expect("a word is always written")
}

fn check_import_files<'a>(
    imports: impl Iterator<Item = &'a ImportedFile>,
) -> Result<(), ProjectError> {
    let mut known: BTreeMap<&FileName, &ImportedFile> = BTreeMap::new();
    for own in imports {
        // several bodies can come from one file, but not from two files with one name
        if let Some(other) = known.insert(&own.name, own)
            && other.contents != own.contents
        {
            return Err(ProjectError::Clash(own.name.clone(), own.name.clone()));
        }
    }
    check_names(known.into_keys())
}

fn portable(
    model: ParametricModel,
    imports: BTreeMap<Key, ImportedFile>,
) -> Result<PortableModel, ProjectError> {
    check_import_files(imports.values())?;
    Ok(PortableModel::new(model, imports)?)
}

fn portable_by_body(
    model: ParametricModel,
    imports: BTreeMap<(Key, Key), ImportedFile>,
) -> Result<PortableModel, ProjectError> {
    check_import_files(imports.values())?;
    Ok(PortableModel::new_by_body(model, imports)?)
}
