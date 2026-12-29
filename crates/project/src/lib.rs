//! A whole design in one file, which opens again as the same design
//!
//! A [`Project`] holds the `.fcad` source, the [`ParametricModel`] with its sketches, mates and
//! requirements, notes about materials and printers, finished files such as STEP, and the answers to
//! the requirements. [`save_project_bytes`] makes a `.ferus` archive of it, and the same project
//! always gives the same bytes. [`open_project_bytes`] reads one that nobody has to trust.
//!
//! An answer counts for exactly the bytes that it was given for. It is stored with the digests of
//! the source, the model, the files and the inputs of the check, and never with a word that it is
//! still good. That is worked out from the bytes that are there, each time anew, so whoever changes
//! one of them gets [`Standing::Invalidated`] and not an old yes. `docs/project-format.md` describes
//! the file
//!
//! [`ParametricModel`]: feruscad_files::parametric::ParametricModel

mod archive;
mod artifact;
mod digest;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod file_name;
mod json;
mod ledger;
mod limits;
mod manifest;
mod model;
mod open;
mod project;
mod report;
mod save;
mod verification;

pub use archive::ArchiveError;
pub use artifact::{Artifact, ArtifactDraft, ArtifactFormat, ArtifactRole};
pub use digest::{Blob, Digest, DigestError};
#[cfg(not(target_arch = "wasm32"))]
pub use disk::{DiskError, open_project, save_project};
pub use feruscad_files::parametric::RebuildReport;
pub use file_name::{FileName, FileNameError};
pub use ledger::{ItemName, Loss};
pub use limits::Limits;
pub use model::{
    Facets, FormulaTextError, ImportedFile, ModelReadError, NotPortable, with_portable_solids,
};
pub use open::{OpenError, Reopened, open_project_bytes, open_project_bytes_within};
pub use project::{Metadata, MetadataKind, Project, ProjectError, ProjectParts, Sources};
pub use report::{AlteredMember, ArtifactState, ReopenReport, VerificationState};
pub use save::{SaveError, SavedProject, save_project_bytes, save_project_bytes_within};
pub use verification::{
    Binding, Cause, Evidence, GeometryBinding, Revocation, Standing, Verdict, VerdictDraft,
    Verification,
};
