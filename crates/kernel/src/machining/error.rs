//! Why work on a finished solid fails

use std::fmt;

use crate::error::{Located, Reason, ShapeErrorKind};

/// Why a hole, a pocket or another change of a finished solid cannot be made, and where
pub type FeatureError = Located<FeatureErrorKind>;

/// What is wrong with a change of a finished solid
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureErrorKind {
    /// A size that is not a usable number, or a head that is no wider than its hole or goes deeper
    BadSize,
    /// The angle of a countersink outside 10 to 170 degrees
    BadAngle,
    /// The tool does not reach the solid
    Missed,
    /// The axis of a hole leaves the solid at the mouth. Reverse the axis
    Backwards,
    /// The mouth of a hole lies inside the solid, or the axis runs along the surface there. Put the
    /// mouth where the drill enters
    Buried,
    /// The chosen face is not flat, or the solid has no flat face to work on
    NotFlat,
    /// Two flat faces in different planes are equally high, so nothing says which one is meant
    SeveralHighest,
    /// Rows of a relief with different numbers of heights, or fewer than two of either
    Mismatch,
    /// The engine refused a shape on the way, or the face is one of another solid
    Shape(ShapeErrorKind),
}

impl FeatureErrorKind {}

impl Reason for FeatureErrorKind {}

impl From<ShapeErrorKind> for FeatureErrorKind {
    fn from(kind: ShapeErrorKind) -> Self {
        Self::Shape(kind)
    }
}

impl fmt::Display for FeatureErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BadSize => {
                "a size is not a usable number, or a head is no wider than its hole or goes deeper"
            },
            Self::BadAngle => "the angle of a countersink is not from 10 to 170 degrees",
            Self::Missed => "the tool does not reach the solid",
            Self::Backwards => "the axis of the hole leaves the solid at its mouth",
            Self::Buried => {
                "the mouth of the hole lies inside the solid, or its axis runs along the surface"
            }
            Self::NotFlat => "there is no flat face to work on",
            Self::SeveralHighest => "two flat faces in different planes are equally high",
            Self::Mismatch => {
                "a relief needs two rows or more, each with the same number of heights, at least two"
            }
            Self::Shape(kind) => return kind.fmt(f),
        })
    }
}
