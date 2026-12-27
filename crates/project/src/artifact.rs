//! Finished files that were made from a model

use serde::{Deserialize, Serialize};

use feruscad_files::parametric::Transfer;

use crate::digest::{Blob, Digest};
use crate::file_name::FileName;
use crate::ledger::Loss;

/// The format of a finished file. A project only keeps the bytes and does not look into them
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "each is the usual name of a format")]
pub enum ArtifactFormat {
    Step,
    Iges,
    FreeCad,
    ThreeMf,
    Stl,
    Obj,
    Glb,
    Dxf,
    Svg,
}

/// What a finished file is for
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRole {
    /// To go on with in another CAD program
    Exchange,
    /// To print or to cut
    Production,
    /// To look at, such as in a viewer
    Preview,
}

/// A finished file that somebody made from the model of a project as it is now
#[derive(Clone, Debug)]
pub struct ArtifactDraft {
    /// What it is called in the project
    pub name: FileName,
    /// Its format
    pub format: ArtifactFormat,
    /// What it is for
    pub role: ArtifactRole,
    /// Its bytes
    pub contents: Vec<u8>,
    /// What became of the things in the model, as
    /// [`WrittenOutput::transfers`](feruscad_files::parametric::WrittenOutput::transfers) says it
    pub transfers: Vec<Transfer>,
}

/// A finished file with the source and the model that it was made from
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub(crate) format: ArtifactFormat,
    pub(crate) role: ArtifactRole,
    pub(crate) contents: Blob,
    pub(crate) made_from: MadeFrom,
    pub(crate) losses: Vec<Loss>,
}

/// The design that a file was made from
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MadeFrom {
    pub(crate) source: Digest,
    pub(crate) model: Digest,
}

impl Artifact {
    /// Its format
    pub fn format(&self) -> ArtifactFormat {
        self.format
    }

    /// What it is for
    pub fn role(&self) -> ArtifactRole {
        self.role
    }

    /// Its bytes with their digest
    pub fn contents(&self) -> &Blob {
        &self.contents
    }

    /// What became of the things in the model on the way into it
    pub fn losses(&self) -> &[Loss] {
        &self.losses
    }
}
