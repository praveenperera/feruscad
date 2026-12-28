//! Why a solid has no faces that a CAD program can work with, before a format gives it its own words

use feruscad_kernel::ShapeErrorKind::OverBudget;
use feruscad_kernel::{InspectError, InspectErrorKind, Limit, ShapeError, V3};

use super::FacetReason;

/// Why the faces of a solid cannot be told at all, not even as flat ones
#[derive(Clone, Copy, Debug)]
pub(crate) enum FaceError {
    /// A wall, a slit or an edge at this place is so thin that programs take its two sides for one
    TooThin(V3),
    /// The kernel cannot tell the faces or the bodies
    Faces(InspectError),
    /// The budget is used up
    OverBudget(Limit),
}

impl From<Limit> for FaceError {
    fn from(limit: Limit) -> Self {
        Self::OverBudget(limit)
    }
}

impl From<InspectError> for FaceError {
    fn from(e: InspectError) -> Self {
        match e.kind {
            InspectErrorKind::Shape(OverBudget(limit)) => Self::OverBudget(limit),
            _ => Self::Faces(e),
        }
    }
}

/// Why a solid has no closed boundary that is exact all around
#[derive(Clone, Debug)]
pub(crate) enum ExactError {
    /// It has no faces at all
    Faces(FaceError),
    /// A ball is too small for lines that follow its borders
    Tolerance(ShapeError),
    /// A mesh without a recorded surface
    UnknownSurface,
    /// Patches that would need facets, with one reason for each
    Facets(Vec<FacetReason>),
    /// A border without a frame that a CAD program can work with
    Boundary,
}

impl From<FaceError> for ExactError {
    fn from(e: FaceError) -> Self {
        Self::Faces(e)
    }
}

impl From<InspectError> for ExactError {
    fn from(e: InspectError) -> Self {
        Self::Faces(e.into())
    }
}
