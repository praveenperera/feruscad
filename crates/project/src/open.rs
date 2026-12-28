//! From the bytes of an archive that nobody has to trust to a project

use std::collections::BTreeMap;

use thiserror::Error;

use crate::archive::{ArchiveError, Contents, unpacked};
use crate::artifact::Artifact;
use crate::digest::{Blob, Digest};
use crate::file_name::FileName;
use crate::json;
use crate::ledger::{LedgerText, Loss};
use crate::limits::Limits;
use crate::manifest::{FORMAT, Heading, Manifest, Member, Place, Role, VERSION};
use crate::model::{ModelReadError, PortableModel, SolidFile};
use crate::project::{Metadata, Project, ProjectError, ReadParts, Sources, check_names};
use crate::report::{AlteredMember, ArtifactState, ReopenReport, VerificationState};
use crate::verification::{Revocation, VerificationsText};

/// Why an archive gives no project
#[derive(Debug, Error)]
pub enum OpenError {
    /// No archive, a damaged one, or one that breaks a limit
    #[error(transparent)]
    Archive(#[from] ArchiveError),
    /// An archive of something else
    #[error("this archive is no FerusCAD project")]
    NoProject,
    /// A version that this program does not know
    #[error(
        "this project has version {found} of its format, and this program reads version {VERSION}"
    )]
    Version {
        /// The version of the project
        found: u32,
    },
    /// A file without which there is no design
    #[error("the project has no {0}")]
    Missing(String),
    /// A file with something else in it than its place says
    #[error("{file} of the project: {why}")]
    Text {
        /// Its name in the archive
        file: String,
        /// What is wrong
        why: String,
    },
    /// The model is none
    #[error("the model of the project: {0}")]
    Model(#[from] ModelReadError),
    /// Files that do not go together
    #[error(transparent)]
    Project(#[from] ProjectError),
}

/// A project from an archive, and what was not as it had been saved
#[derive(Clone, Debug)]
#[must_use = "the report says what cannot be trusted any more"]
pub struct Reopened {
    /// The project with the bytes that are in the archive now
    pub project: Project,
    /// What changed since it was saved
    pub report: ReopenReport,
}

/// Opens an archive within [`Limits::STANDARD`]
///
/// All digests are worked out anew. Source, model and notes that somebody changed are taken as they
/// are now, and the verdicts about them do not count any more. A finished file that changed is left
/// out. The report names all of that
pub fn open_project_bytes(bytes: &[u8]) -> Result<Reopened, OpenError> {
    open_project_bytes_within(bytes, &Limits::STANDARD)
}

/// The same with other limits
pub fn open_project_bytes_within(bytes: &[u8], limits: &Limits) -> Result<Reopened, OpenError> {
    let files = unpacked(bytes, limits)?;
    let mut shelf = Shelf {
        files,
        json_bytes: limits.json_bytes,
        altered: Vec::new(),
    };
    let manifest = shelf.manifest()?;
    let mut read = Read::default();
    for own in &manifest.members {
        read.take(&mut shelf, own)?;
    }
    let sources = Sources::of_blobs(manifest.entry, read.sources)?;
    let solids = |file: SolidFile<'_>| match file {
        SolidFile::Mesh(digest) => read.meshes.get(&digest).cloned(),
        SolidFile::Import(name) => read.imports.get(name).cloned(),
    };
    let missing = |own: Place| OpenError::Missing(own.to_string());
    let text = read.model.ok_or_else(|| missing(Place::Model))?;
    let model = PortableModel::read(text, &solids)?;
    let ledger = read.ledger.ok_or_else(|| missing(Place::Ledger))?;
    let mut ledger: LedgerText = parsed(&Place::Ledger, &ledger)?;
    let notes: Vec<Loss> = ledger.model.into_iter().map(Loss::from).collect();
    let (model, unplaced_notes) = model.with_notes(notes);
    let mut artifacts = read.artifacts;
    let mut states = read.states;
    for (name, own) in &mut artifacts {
        let losses = ledger.artifacts.remove(name).unwrap_or_default();
        own.losses = losses.into_iter().map(Loss::from).collect();
    }
    if let Some(name) = ledger
        .artifacts
        .keys()
        .find(|own| !states.contains_key(own))
    {
        return Err(wrong(
            &Place::Ledger,
            &format!("it is about {name}, which is no finished file"),
        ));
    }
    let place = Place::Verifications;
    let own = read.verifications.ok_or_else(|| missing(place.clone()))?;
    let text: VerificationsText = parsed(&place, &own)?;
    let mut verifications = text.verifications().map_err(|why| wrong(&place, &why))?;
    if shelf.is_altered(&place) {
        verifications = verifications.revoked(&Revocation::RecordAltered);
    }
    check_names(read.metadata.keys())?;
    check_names(artifacts.keys())?;
    let project = Project::from(ReadParts {
        sources,
        model,
        model_source: manifest.model_made_from,
        metadata: read.metadata,
        artifacts,
        verifications,
    });
    for (name, state) in &mut states {
        if *state == ArtifactState::Fresh && project.is_fresh(name) == Some(false) {
            *state = ArtifactState::Stale;
        }
    }
    let verifications = project.verifications().map(|(own, standing)| {
        let (requirements, by) = (own.requirements().clone(), own.by().clone());
        VerificationState {
            requirements,
            by,
            standing,
        }
    });
    let report = ReopenReport {
        archive: Digest::of(bytes),
        altered: shelf.altered,
        missing_metadata: read.missing_metadata,
        unlisted: shelf.files.into_keys().collect(),
        unplaced_notes,
        is_model_behind_source: project.is_model_behind_source(),
        artifacts: states,
        verifications: verifications.collect(),
    };
    Ok(Reopened { project, report })
}

fn wrong(place: &Place, why: &str) -> OpenError {
    OpenError::Text {
        file: place.to_string(),
        why: why.into(),
    }
}

fn parsed<T: serde::de::DeserializeOwned>(place: &Place, own: &Blob) -> Result<T, OpenError> {
    json::read(own.bytes()).map_err(|e| wrong(place, &e.to_string()))
}

/// The files of an archive that nobody has asked for yet
struct Shelf {
    files: BTreeMap<FileName, Contents>,
    json_bytes: u64,
    altered: Vec<AlteredMember>,
}

/// What an archive has where its list names a file
enum Found {
    AsSaved(Blob),
    Altered(Blob, AlteredMember),
    Missing,
    Damaged(ArchiveError),
}

impl Shelf {
    /// Takes a file out. None if it is not there
    fn take(&mut self, path: &str) -> Option<Contents> {
        self.files.remove(&FileName::of_entry(path).ok()?)
    }

    fn check_text(&self, path: &str, bytes: usize) -> Result<(), ArchiveError> {
        if bytes as u64 <= self.json_bytes {
            return Ok(());
        }
        Err(ArchiveError::EntryTooLong {
            name: path.into(),
            most: self.json_bytes,
        })
    }

    fn manifest(&mut self) -> Result<Manifest, OpenError> {
        let place = Place::Manifest;
        let path = place.to_string();
        let text = self.take(&path).ok_or(OpenError::NoProject)??;
        self.check_text(&path, text.len())?;
        let text = Blob::from(text);
        let heading: Heading = parsed(&place, &text)?;
        if heading.format != FORMAT {
            return Err(OpenError::NoProject);
        }
        if heading.version != VERSION {
            let found = heading.version;
            return Err(OpenError::Version { found });
        }
        parsed(&place, &text)
    }

    fn find(&mut self, own: &Member) -> Found {
        let bytes = match self.take(&own.path) {
            None => return Found::Missing,
            Some(Err(why)) => return Found::Damaged(why),
            Some(Ok(bytes)) => Blob::from(bytes),
        };
        if bytes.digest() == own.sha256 && bytes.bytes().len() as u64 == own.bytes {
            return Found::AsSaved(bytes);
        }
        let altered = AlteredMember {
            path: own.path.clone(),
            recorded: own.sha256,
            found: bytes.digest(),
        };
        Found::Altered(bytes, altered)
    }

    /// A file without which there is no design, as it is now
    fn need(&mut self, own: &Member) -> Result<Blob, OpenError> {
        match self.find(own) {
            Found::AsSaved(bytes) => Ok(bytes),
            Found::Altered(bytes, altered) => {
                self.altered.push(altered);
                Ok(bytes)
            }
            Found::Missing => Err(OpenError::Missing(own.path.clone())),
            Found::Damaged(why) => Err(why.into()),
        }
    }

    fn need_text(&mut self, own: &Member) -> Result<Option<Blob>, OpenError> {
        let bytes = self.need(own)?;
        self.check_text(&own.path, bytes.bytes().len())?;
        Ok(Some(bytes))
    }

    fn is_altered(&self, place: &Place) -> bool {
        let path = place.to_string();
        self.altered.iter().any(|own| own.path == path)
    }
}

/// The files of an archive by what they are
#[derive(Default)]
struct Read {
    model: Option<Blob>,
    ledger: Option<Blob>,
    verifications: Option<Blob>,
    sources: BTreeMap<FileName, Blob>,
    metadata: BTreeMap<FileName, Metadata>,
    missing_metadata: Vec<FileName>,
    imports: BTreeMap<FileName, Blob>,
    meshes: BTreeMap<Digest, Blob>,
    /// Those that are as they were saved
    artifacts: BTreeMap<FileName, Artifact>,
    /// All that the list names
    states: BTreeMap<FileName, ArtifactState>,
}

impl Read {
    fn take(&mut self, shelf: &mut Shelf, own: &Member) -> Result<(), OpenError> {
        let list = Place::Manifest;
        let place = own.place();
        let place = place.ok_or_else(|| wrong(&list, &format!("{} is no place", own.path)))?;
        let twice = || Err(wrong(&list, &format!("it names {} twice", own.path)));
        match (place, &own.role) {
            (Place::Model, _) if self.model.is_none() => self.model = shelf.need_text(own)?,
            (Place::Ledger, _) if self.ledger.is_none() => self.ledger = shelf.need_text(own)?,
            (Place::Verifications, _) if self.verifications.is_none() => {
                self.verifications = shelf.need_text(own)?;
            }
            (Place::Source(name), _) if !self.sources.contains_key(&name) => {
                self.sources.insert(name, shelf.need(own)?);
            }
            (Place::Import(name), _) if !self.imports.contains_key(&name) => {
                self.imports.insert(name, shelf.need(own)?);
            }
            (Place::Mesh(digest), _) if !self.meshes.contains_key(&digest) => {
                self.meshes.insert(digest, shelf.need(own)?);
            }
            (Place::Metadata(name), Role::Metadata(kind))
                if !self.metadata.contains_key(&name) && !self.missing_metadata.contains(&name) =>
            {
                match shelf.need(own) {
                    Ok(contents) => {
                        let kind = *kind;
                        self.metadata.insert(name, Metadata { kind, contents });
                    }
                    Err(OpenError::Missing(_)) => self.missing_metadata.push(name),
                    Err(why) => return Err(why),
                }
            }
            (Place::Artifact(name), role) if !self.states.contains_key(&name) => {
                let state = self.artifact(&name, role, shelf.find(own));
                self.states.insert(name, state);
            }
            _ => return twice(),
        }
        Ok(())
    }

    fn artifact(&mut self, name: &FileName, role: &Role, found: Found) -> ArtifactState {
        let contents = match found {
            Found::AsSaved(contents) => contents,
            Found::Altered(_, own) => return ArtifactState::Altered(own),
            Found::Missing => return ArtifactState::Missing,
            Found::Damaged(why) => {
                let why = why.to_string();
                return ArtifactState::Damaged { why };
            }
        };
        if let Role::Artifact {
            format,
            purpose,
            made_from,
        } = role
        {
            let made = Artifact {
                format: *format,
                role: *purpose,
                contents,
                made_from: *made_from,
                losses: Vec::new(),
            };
            self.artifacts.insert(name.clone(), made);
        }
        ArtifactState::Fresh
    }
}
