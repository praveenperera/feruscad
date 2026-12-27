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

/// The same closed shells and shared trims used for exact STEP faces
pub(crate) fn recovered(
    solid: &feruscad_kernel::Solid,
    faces: usize,
) -> Result<Option<crate::fcstd::Recovered>, StepWriteError> {
    let colors = feruscad_kernel::Table::filled(faces, None);
    Ok(
        match exact::Rounds::of(solid, &colors, RoundFaces::Exact)? {
            exact::Rounds::Exact(b) => Some(crate::fcstd::Recovered {
                body: b.body,
                shells: b.shells,
                off: b.off,
            }),
            exact::Rounds::Facets { .. } => None,
        },
    )
}
