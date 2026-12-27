//! `manifest.json`: what is in an archive, and the digest of each file

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::artifact::{ArtifactFormat, ArtifactRole, MadeFrom};
use crate::digest::Digest;
use crate::file_name::FileName;
use crate::project::MetadataKind;

/// The mark of a project
pub(crate) const FORMAT: &str = "feruscad.project";

/// The version of the format that this crate writes, and the only one that it reads
pub(crate) const VERSION: u32 = 1;

/// Where a file is in the archive, which also says what it is
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Place {
    Manifest,
    Model,
    Ledger,
    Verifications,
    Source(FileName),
    Metadata(FileName),
    /// A STEP file that a part starts from
    Import(FileName),
    /// The triangles that a part starts from, by their digest
    Mesh(Digest),
    Artifact(FileName),
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest => f.write_str("manifest.json"),
            Self::Model => f.write_str("model.json"),
            Self::Ledger => f.write_str("ledger.json"),
            Self::Verifications => f.write_str("verifications.json"),
            Self::Source(own) => write!(f, "source/{own}"),
            Self::Metadata(own) => write!(f, "metadata/{own}"),
            Self::Import(own) => write!(f, "imports/{own}"),
            Self::Mesh(own) => write!(f, "solids/{own}.mesh"),
            Self::Artifact(own) => write!(f, "artifacts/{own}"),
        }
    }
}

/// The version of any manifest, also of one from a later version with other fields
#[derive(Debug, Deserialize)]
pub(crate) struct Heading {
    pub(crate) format: String,
    pub(crate) version: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) format: String,
    pub(crate) version: u32,
    /// The source file that the design starts from
    pub(crate) entry: FileName,
    /// The source that the model was made from, which can be another one than that in the archive
    pub(crate) model_made_from: Digest,
    pub(crate) members: Vec<Member>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Member {
    /// The name of the entry in the archive
    pub(crate) path: String,
    pub(crate) role: Role,
    pub(crate) bytes: u64,
    pub(crate) sha256: Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Role {
    Model,
    Ledger,
    Verifications,
    Source,
    Metadata(MetadataKind),
    Import,
    Mesh,
    Artifact {
        format: ArtifactFormat,
        purpose: ArtifactRole,
        made_from: MadeFrom,
    },
}

impl Member {
    /// Where the file is, if its role fits its folder
    pub(crate) fn place(&self) -> Option<Place> {
        let within = |folder: &str| {
            let name = self.path.strip_prefix(folder)?;
            name.parse::<FileName>().ok()
        };
        let place = match self.role {
            Role::Model => Place::Model,
            Role::Ledger => Place::Ledger,
            Role::Verifications => Place::Verifications,
            Role::Source => Place::Source(within("source/")?),
            Role::Metadata(_) => Place::Metadata(within("metadata/")?),
            Role::Import => Place::Import(within("imports/")?),
            Role::Mesh => {
                let name = self.path.strip_prefix("solids/")?.strip_suffix(".mesh")?;
                Place::Mesh(name.parse().ok()?)
            }
            Role::Artifact { .. } => Place::Artifact(within("artifacts/")?),
        };
        (place.to_string() == self.path).then_some(place)
    }
}
