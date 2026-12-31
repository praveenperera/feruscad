//! Why a body of trimmed faces is not a solid

use std::fmt;

use super::EdgeNumber;
use crate::budget::Limit;
use crate::error::{Located, Reason, ShapeErrorKind};
use crate::faces::FaceNumber;
use crate::ids::Id;
use crate::vector::V3;

/// Why the engine refuses a [`TrimmedBody`](super::TrimmedBody), and where, if that is known
///
/// The place of a face as a whole is the first corner of its outline
pub type TrimmedError = Located<TrimmedErrorKind>;

/// What is wrong with a body of trimmed faces
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum TrimmedErrorKind {
    /// An outline names an edge that is not there, or the next edge starts elsewhere than the last
    /// one ended
    BrokenOutline { face: FaceNumber },
    /// The edge names a corner that is not there
    NoCorner { edge: EdgeNumber },
    /// The edge that starts here does not have a face on both sides, equally often each way
    OpenEdge,
    /// The curve of the edge that starts here does not lead to the end of the edge
    BadEdge,
    /// A `Plain` surface that is none of the five plain ones
    NoPlainSurface { face: FaceNumber },
    /// The outlines of the face cross each other, or do not go around a piece of its surface
    BadOutlines { face: FaceNumber },
    /// The face has an edge twice, as a seam, and yet does not cover it
    BadSeam { face: FaceNumber },
    /// The body closes with the material on either side of this face
    EitherSide { face: FaceNumber },
    /// The body passes through itself near this place, which finer places along the edges may cure
    Tangled,
    /// The core refused a number, or the triangles do not make a solid
    Shape(ShapeErrorKind),
}

impl TrimmedError {
    /// The same error, with this place if it has none
    pub(super) fn or_at(self, place: Option<V3>) -> Self {
        Self {
            place: self.place.or(place),
            ..self
        }
    }
}

impl From<Limit> for TrimmedErrorKind {
    fn from(limit: Limit) -> Self {
        Self::Shape(ShapeErrorKind::OverBudget(limit))
    }
}

impl Reason for TrimmedErrorKind {}

impl From<ShapeErrorKind> for TrimmedErrorKind {
    fn from(kind: ShapeErrorKind) -> Self {
        Self::Shape(kind)
    }
}

impl fmt::Display for TrimmedErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BrokenOutline { face } => write!(
                f,
                "an outline of face {} names an edge that is not there or does not go on from \
                 the one before",
                face.row()
            ),
            Self::NoCorner { edge } => {
                write!(f, "edge {} names a corner that is not there", edge.row())
            }
            Self::OpenEdge => f.write_str("an edge does not have a face on both sides"),
            Self::BadEdge => {
                f.write_str("the curve of an edge does not lead from its start to its end")
            }
            Self::NoPlainSurface { face } => {
                write!(f, "the surface of face {} has no formula", face.row())
            }
            Self::BadOutlines { face } => write!(
                f,
                "the outlines of face {} cross, or do not go around a piece of its surface",
                face.row()
            ),
            Self::BadSeam { face } => {
                write!(f, "face {} does not reach its own seam", face.row())
            }
            Self::EitherSide { face } => write!(
                f,
                "the material can be on either side of face {}",
                face.row()
            ),
            Self::Tangled => f.write_str("the body passes through itself"),
            Self::Shape(e) => e.fmt(f),
        }
    }
}
