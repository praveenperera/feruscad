//! What holds the parts of a FreeCAD document at their places

pub use crate::{
    RelationshipLoss as FcstdUnsupportedRelationship, RelationshipSource as FcstdRelationshipSource,
};

use super::joint::FcstdJointType;
use crate::PartName;
use crate::parametric::Key;

/// The relationships that FreeCAD solves or computes again, apart from places that are only numbers
///
/// A mate or placement expression that FreeCAD cannot follow is not among
/// the functioning ones, even where the parts are at the right places in the file
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FcstdAssemblyReport {
    /// What FreeCAD follows again after a change of a size
    pub functioning_relationships: Vec<FcstdRelationship>,
    /// Occurrences moved by the solver through the surviving joints
    pub joint_driven_placements: Vec<Key>,
    /// Parts at a place that nothing in the document computes
    pub fixed_placements: Vec<PartName>,
    /// What the model asks for and the document does not have
    pub unsupported_relationships: Vec<FcstdUnsupportedRelationship>,
}

/// A native object or expression that relates parts
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FcstdRelationship {
    /// The internal name of the object that has it
    pub object: String,
    /// What it does
    pub kind: FcstdRelationshipKind,
    /// Whether formulas of the model drive it through the expressions of FreeCAD
    pub is_driven: bool,
}

/// How FreeCAD relates parts
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FcstdRelationshipKind {
    /// A joint that the assembly solver keeps
    Joint {
        /// The mate that it stands for
        mate: Key,
        /// Its type in FreeCAD
        joint: FcstdJointType,
    },
    /// A part that the assembly solver may not move
    Grounded {
        /// The occurrence that is held
        occurrence: Key,
    },
    /// A place that follows from the shared sizes, without a joint
    Placement {
        /// The occurrence at that place
        occurrence: Key,
    },
}

impl FcstdAssemblyReport {
    /// The joints among the functioning relationships, each with its mate
    pub fn functioning_joints(&self) -> impl Iterator<Item = (&Key, FcstdJointType)> {
        self.functioning_relationships
            .iter()
            .filter_map(|own| match &own.kind {
                FcstdRelationshipKind::Joint { mate, joint } => Some((mate, *joint)),
                FcstdRelationshipKind::Grounded { .. }
                | FcstdRelationshipKind::Placement { .. } => None,
            })
    }

    /// Why the document does not keep a mate or a place, if that is so
    pub fn why_unsupported(&self, of: &FcstdRelationshipSource) -> Option<&str> {
        let own = self.unsupported_relationships.iter().find(|o| o.of == *of);
        own.map(|own| own.why.as_str())
    }
}
