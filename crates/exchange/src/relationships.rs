//! Relationship evidence shared by the assembly writers. Keep native records,
//! placements and losses distinct even when they concern the same occurrence.

use feruscad_files::{FcstdAssemblyReport, FcstdRelationshipKind, parametric::Key};
pub use feruscad_files::{RelationshipLoss, RelationshipSource};

#[cfg(any(feature = "inventor", feature = "solidworks"))]
mod native;
#[cfg(any(feature = "inventor", feature = "solidworks"))]
pub use native::*;

/// A solver record in the saved document, checked offline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeJoint {
    /// Model mate or grounded occurrence
    pub name: Key,
    /// Name of the native object
    pub object: String,
    /// Native joint type or mate rule
    pub kind: &'static str,
    /// A formula drives the value, frame or ground
    pub is_driven: bool,
}

/// Common view of FreeCAD, SOLIDWORKS and Inventor assembly evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssemblyReport {
    /// Native joints and mates, including actual FreeCAD ground objects
    pub functioning_joints: Vec<NativeJoint>,
    /// Occurrences moved by a solver or placement expression
    pub driven_placements: Vec<Key>,
    /// Labels of occurrences with only a saved position or a fixed flag
    pub fixed_placements: Vec<String>,
    /// Each dropped mate or placement expression with its reason
    pub unsupported_relationships: Vec<RelationshipLoss>,
}

impl AssemblyReport {
    /// Record every known relationship when a whole assembly falls back to numeric bodies.
    pub fn record_numeric_fallback(&mut self, rebuilt: &feruscad_files::parametric::Rebuilt) {
        let model = rebuilt.model();
        let mates = model
            .mates()
            .iter()
            .map(|m| RelationshipSource::Mate(m.name.clone()));
        let places = rebuilt
            .placed()
            .iter()
            .filter(|p| model.parts()[p.part].has_driven_placement())
            .map(|p| RelationshipSource::Placement(p.name.clone()));
        self.unsupported_relationships
            .extend(mates.chain(places).map(|of| RelationshipLoss {
                of,
                why: "numeric geometry retains only the saved position".into(),
            }));
    }
}

impl From<&FcstdAssemblyReport> for AssemblyReport {
    fn from(own: &FcstdAssemblyReport) -> Self {
        let mut report = Self {
            driven_placements: own.joint_driven_placements.clone(),
            fixed_placements: own
                .fixed_placements
                .iter()
                .map(ToString::to_string)
                .collect(),
            unsupported_relationships: own.unsupported_relationships.clone(),
            ..Self::default()
        };
        for record in &own.functioning_relationships {
            let (name, kind) = match &record.kind {
                FcstdRelationshipKind::Joint { mate, joint } => (mate, joint.label()),
                FcstdRelationshipKind::Grounded { occurrence } => {
                    if record.is_driven {
                        report.driven_placements.push(occurrence.clone());
                    }
                    (occurrence, "GroundedJoint")
                }
                FcstdRelationshipKind::Placement { occurrence } => {
                    report.driven_placements.push(occurrence.clone());
                    continue;
                }
            };
            report.functioning_joints.push(NativeJoint {
                name: name.clone(),
                object: record.object.clone(),
                kind,
                is_driven: record.is_driven,
            });
        }
        report
    }
}
