//! From a project to the bytes of an archive

use std::collections::BTreeMap;

use thiserror::Error;

use crate::archive::{ArchiveError, packed};
use crate::digest::{Blob, Digest};
use crate::json;
use crate::ledger::LedgerText;
use crate::limits::Limits;
use crate::manifest::{FORMAT, Manifest, Member, Place, Role, VERSION};
use crate::project::Project;
use crate::verification::VerificationsText;

/// Why a project is not saved
#[derive(Debug, Error)]
pub enum SaveError {
    /// The archive would be larger than one that can be opened again
    #[error(transparent)]
    Archive(#[from] ArchiveError),
    /// A text without JSON
    #[error("a part of the project has no text")]
    Text(#[from] serde_json::Error),
}

/// The bytes of a `.ferus` archive
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedProject {
    /// The archive
    pub bytes: Vec<u8>,
    /// Its digest. Whoever keeps it somewhere else can tell later that nobody changed the archive
    pub digest: Digest,
}

/// The archive of a project, which is the same for the same project on every system
///
/// It can be opened again within [`Limits::STANDARD`]
pub fn save_project_bytes(project: &Project) -> Result<SavedProject, SaveError> {
    save_project_bytes_within(project, &Limits::STANDARD)
}

/// The same for whoever opens it with other limits
pub fn save_project_bytes_within(
    project: &Project,
    limits: &Limits,
) -> Result<SavedProject, SaveError> {
    let mut files: BTreeMap<String, (Role, Blob)> = BTreeMap::new();
    let mut put = |place: &Place, role: Role, own: Blob| {
        files.insert(place.to_string(), (role, own));
    };
    for (name, own) in project.sources().files() {
        put(&Place::Source(name.clone()), Role::Source, own.clone());
    }
    for (name, own) in project.metadata() {
        let place = Place::Metadata(name.clone());
        put(&place, Role::Metadata(own.kind), own.contents.clone());
    }
    let model = project.portable_model();
    for own in model.body_imports().values() {
        let place = Place::Import(own.name.clone());
        put(&place, Role::Import, own.contents.clone());
    }
    for (digest, own) in model.meshes() {
        put(&Place::Mesh(digest), Role::Mesh, own.clone());
    }
    for (name, own) in project.artifacts() {
        let role = Role::Artifact {
            format: own.format,
            purpose: own.role,
            made_from: own.made_from,
        };
        let place = Place::Artifact(name.clone());
        put(&place, role, own.contents.clone());
    }
    let losses = project.artifacts().iter();
    let ledger = LedgerText {
        model: model.notes().iter().map(Into::into).collect(),
        artifacts: losses
            .map(|(name, own)| (name.clone(), own.losses.iter().map(Into::into).collect()))
            .collect(),
    };
    let verifications = VerificationsText::from(project.all_verifications());
    let ledger = json::written(&ledger)?;
    let verifications = json::written(&verifications)?;
    put(&Place::Model, Role::Model, model.text().clone());
    put(&Place::Ledger, Role::Ledger, ledger.into());
    let place = Place::Verifications;
    put(&place, Role::Verifications, verifications.into());
    let member = |(path, (role, own)): (&String, &(Role, Blob))| Member {
        path: path.clone(),
        role: role.clone(),
        bytes: own.bytes().len() as u64,
        sha256: own.digest(),
    };
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        entry: project.sources().entry().clone(),
        model_made_from: project.model_source(),
        members: files.iter().map(member).collect(),
    };
    let manifest = json::written(&manifest)?;
    let mut entries: BTreeMap<String, &[u8]> = files
        .iter()
        .map(|(path, own)| (path.clone(), own.1.bytes()))
        .collect();
    entries.insert(Place::Manifest.to_string(), &manifest);
    let texts = [
        Place::Manifest,
        Place::Model,
        Place::Ledger,
        Place::Verifications,
    ];
    for place in texts {
        let name = place.to_string();
        if entries[&name].len() as u64 > limits.json_bytes {
            let most = limits.json_bytes;
            return Err(ArchiveError::EntryTooLong { name, most }.into());
        }
    }
    let bytes = packed(&entries, limits)?;
    Ok(SavedProject {
        digest: Digest::of(&bytes),
        bytes,
    })
}
