//! STEP files, which CAD programs exchange solids in

mod exact;
pub(crate) mod flat;
mod identity;
mod lines;
mod list;
mod read;
mod schema;
mod text;
mod write;

pub use identity::{BadStepId, StepId};
pub use list::{BodyNumber, NoSuchBody};
pub use read::{
    Incomplete, LostBody, MOST_EDGE_GAP, ReadBody, ReferenceKind, StepBody, StepCopy, StepFault,
    StepMissing, StepModel, StepReference, StepRepair, StepShape, WholeStep, read_step,
};
pub use schema::StepSchema;
pub use write::{
    CurvedFaces, FacetReason, KeptPart, PatchExport, RoundFaces, StepChild, StepFile, StepForm,
    StepGroup, StepPart, StepWriteError, write_step,
};

// share the checked boundary without exposing the recovery internals
#[path = "iges/recover.rs"]
pub(crate) mod recover;
