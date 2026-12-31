//! Why a solid could not get fewer triangles

use std::fmt::{self, Display, Formatter};

use crate::budget::Limit;
use crate::error::{Located, Reason};

/// Why [`Solid::with_fewer_triangles`](crate::Solid::with_fewer_triangles) failed, and where
pub type SimplifyError = Located<SimplifyErrorKind>;

/// The reasons why a solid cannot get fewer triangles
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimplifyErrorKind {
    /// A distance outside 0.0001 to 10 mm
    BadDistance,
    /// An angle outside 1 to 90 degrees
    BadAngle,
    /// A solid whose surface passes through itself already
    Tangled,
    /// A distance or a clean surface that could not be shown even with the hard places left alone
    Unproven,
    /// The budget of the run is used up
    OverBudget(Limit),
}

impl From<Limit> for SimplifyError {
    fn from(limit: Limit) -> Self {
        SimplifyErrorKind::OverBudget(limit).into()
    }
}

impl Reason for SimplifyErrorKind {}

impl Display for SimplifyErrorKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadDistance => "the distance has to be from 0.0001 to 10 mm",
            Self::BadAngle => "the angle of a sharp edge has to be from 1 to 90 degrees",
            Self::Tangled => "the surface passes through itself",
            Self::Unproven => {
                "the distance or a clean surface could not be shown, even with the hard places left \
                 alone"
            }
            Self::OverBudget(limit) => return limit.fmt(f),
        })
    }
}
