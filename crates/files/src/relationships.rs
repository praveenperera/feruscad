//! Relationships omitted from a native assembly, independent of its file format.

use crate::parametric::Key;
use std::fmt;

/// A relationship that the document lacks
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelationshipLoss {
    /// What the model asks for
    pub of: RelationshipSource,
    /// Why the target cannot keep it
    pub why: String,
}

/// What a relationship of a model comes from
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelationshipSource {
    /// A mate
    Mate(Key),
    /// The formulas for the place of an occurrence
    Placement(Key),
}

impl fmt::Display for RelationshipSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mate(name) => write!(f, "mate {name}"),
            Self::Placement(name) => write!(f, "place of {name}"),
        }
    }
}

impl fmt::Display for RelationshipLoss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.of, self.why)
    }
}
