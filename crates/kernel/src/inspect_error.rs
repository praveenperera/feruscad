//! Why a selection or a measurement has no answer

use std::fmt;

use crate::error::{Located, Reason, ShapeErrorKind};

/// Why a question about a solid has no answer, and where, if that is known
pub type InspectError = Located<InspectErrorKind>;

/// What is wrong with a question about a solid
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectErrorKind {
    /// No face, edge, corner or place fits the request
    NotFound,
    /// More than one fits, or several are equally near, where exactly one was asked for
    Several,
    /// A face, edge or corner of another solid, or of the same solid grouped in another way
    Foreign,
    /// A length, area, angle or place that is not a number, negative or out of range
    BadNumber,
    /// A question that only a flat face can answer
    NotFlat,
    /// An edge whose ends are at one place, which runs in no direction
    NoLength,
    /// A list without anything in it
    Empty,
    /// A face whose curvature is not known, such as a free one or the tip of a cone
    UnknownCurve,
    /// A name that the solid does not have, or a part that the feature does not have
    NoSuchName,
    /// A step on the way to the answer went wrong, or the budget of the run is used up
    Shape(ShapeErrorKind),
}

impl Reason for InspectErrorKind {}

impl From<ShapeErrorKind> for InspectErrorKind {
    fn from(kind: ShapeErrorKind) -> Self {
        Self::Shape(kind)
    }
}

impl fmt::Display for InspectErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "nothing fits",
            Self::Several => "more than one fits, or several are equally near",
            Self::Foreign => "a face, edge or corner belongs to another solid",
            Self::BadNumber => "a size, angle or place is negative, too large or not a number",
            Self::NotFlat => "only a flat face can answer this",
            Self::NoLength => "the edge has no length, so it runs nowhere",
            Self::Empty => "the list has nothing in it",
            Self::UnknownCurve => "nobody knows how the face bends there",
            Self::NoSuchName => "the solid has no such name",
            Self::Shape(kind) => return kind.fmt(f),
        })
    }
}
