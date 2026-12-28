//! STEP files, which CAD programs exchange solids in

mod identity;
mod lines;
mod list;
mod read;
mod schema;
mod text;
mod write;

pub use crate::brep::{CurvedFaces, FacetReason, PatchExport, RoundFaces};
pub use identity::{BadStepId, StepId};
pub use list::{BodyNumber, NoSuchBody};
pub use read::{
    Incomplete, LostBody, MOST_EDGE_GAP, ReadBody, ReferenceKind, StepBody, StepCopy, StepFault,
    StepMissing, StepModel, StepReference, StepRepair, StepShape, WholeStep, read_step,
};
pub use schema::StepSchema;
pub use write::{
    KeptPart, StepChild, StepFile, StepForm, StepGroup, StepPart, StepWriteError, write_step,
};
