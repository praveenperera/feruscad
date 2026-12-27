//! What somebody has to know about an archive before going on with it

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{Checker, Key};

use crate::digest::Digest;
use crate::file_name::FileName;
use crate::ledger::Loss;
use crate::verification::Standing;

/// A file whose bytes are others than the archive says
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlteredMember {
    /// Its name in the archive
    pub path: String,
    /// The digest that the archive has for it
    pub recorded: Digest,
    /// The digest of the bytes that are there
    pub found: Digest,
}

/// What became of a finished file
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactState {
    /// It has the bytes that were saved, and was made from the design in the archive
    Fresh,
    /// It has the bytes that were saved, and was made from another version of the design
    Stale,
    /// It has other bytes than those that were saved. It is not in the project
    Altered(AlteredMember),
    /// It could not be unpacked. It is not in the project
    Damaged {
        /// What is wrong
        why: String,
    },
    /// The archive names it and does not have it
    Missing,
}

/// A verdict of the archive, and whether it counts for the design in it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationState {
    /// What was checked together
    pub requirements: BTreeSet<Key>,
    /// Who checked it
    pub by: Checker,
    /// Whether it counts
    pub standing: Standing,
}

/// What was not as it had been saved, when a project was opened
///
/// Digests in the archive itself show what changed by accident or by hand. Somebody who wants to
/// deceive can write new ones. Compare [`archive`](Self::archive) with a digest that was kept
/// somewhere else to find that out
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReopenReport {
    /// The digest of the whole archive
    pub archive: Digest,
    /// Files with other bytes than the archive says, but no finished ones. The project has them as
    /// they are now
    pub altered: Vec<AlteredMember>,
    /// Notes about printers and materials that the archive names and does not have
    pub missing_metadata: Vec<FileName>,
    /// Files in the archive that its list does not name. They are not in the project
    pub unlisted: Vec<FileName>,
    /// Notes about losses that are about nothing in the model
    pub unplaced_notes: Vec<Loss>,
    /// Whether the source changed since the model was made from it
    pub is_model_behind_source: bool,
    /// Each finished file that the archive names
    pub artifacts: BTreeMap<FileName, ArtifactState>,
    /// Each verdict
    pub verifications: Vec<VerificationState>,
}

impl ReopenReport {
    /// Whether the archive has exactly what was saved, every finished file is fresh and every verdict
    /// counts. It says nothing about what the verdicts are
    pub fn is_clean(&self) -> bool {
        let Self {
            archive: _,
            altered,
            missing_metadata,
            unlisted,
            unplaced_notes,
            is_model_behind_source,
            artifacts,
            verifications,
        } = self;
        altered.is_empty()
            && missing_metadata.is_empty()
            && unlisted.is_empty()
            && unplaced_notes.is_empty()
            && !is_model_behind_source
            && artifacts.values().all(|own| *own == ArtifactState::Fresh)
            && verifications.iter().all(|own| own.standing.is_current())
    }

    /// The verdicts that do not count for the design in the archive
    pub fn invalidated(&self) -> impl Iterator<Item = &VerificationState> {
        let all = self.verifications.iter();
        all.filter(|own| !own.standing.is_current())
    }
}
