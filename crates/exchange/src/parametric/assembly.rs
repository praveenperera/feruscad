//! How the occurrences of an assembly keep their places in a file of another program

use std::fmt;

use feruscad_files::parametric::{HistoryMode, Key, Rebuilt};
use serde::Serialize;

use super::{ParametricExport, ParametricExportError, ParametricTarget};
use crate::{Origin, Outcome, Transfer};

/// What a joint lets one component still do against the other one. All directions are those of the
/// frame that the joint stands in
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    /// Nothing
    Rigid,
    /// A turn around z
    Revolute,
    /// A slide along one axis
    Slider,
    /// A turn around z and a slide along it
    Cylindrical,
    /// A slide along x and y, and a turn around z
    Planar,
}

impl JointKind {
    /// Its name in a report
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rigid => "rigid",
            Self::Revolute => "revolute",
            Self::Slider => "slider",
            Self::Cylindrical => "cylindrical",
            Self::Planar => "planar",
        }
    }

    /// In how many ways one component can move against the other one
    pub fn freedom(self) -> usize {
        match self {
            Self::Rigid => 0,
            Self::Revolute | Self::Slider => 1,
            Self::Cylindrical => 2,
            Self::Planar => 3,
        }
    }
}

impl fmt::Display for JointKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A size of a joint, or of one of the frames that it stands in
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JointSize {
    /// The angle around z of the frame
    Angle,
    /// The angle around x of the frame
    Tilt,
    /// The offset along x of the frame
    OffsetX,
    /// The offset along y of the frame
    OffsetY,
    /// The offset along z of the frame
    OffsetZ,
}

impl JointSize {
    /// Its name in a report
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Angle => "angle",
            Self::Tilt => "tilt",
            Self::OffsetX => "offset x",
            Self::OffsetY => "offset y",
            Self::OffsetZ => "offset z",
        }
    }
}

impl fmt::Display for JointSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A size of a joint that the file computes from parameters
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DrivenFormula {
    /// Which size it is
    pub size: JointSize,
    /// Its equation in the file
    pub equation: String,
}

/// Why an occurrence has a fixed place in the file
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum FixedReason {
    /// The model gives it a place that nothing drives and no mate
    Authored,
    /// The file cannot have the mates that place it in the model
    MatesNotWritten {
        /// These mates
        #[serde(serialize_with = "names")]
        mates: Vec<Key>,
        /// What stands in the way
        because: String,
    },
    /// The file cannot have the formulas that place it in the model
    FormulasNotWritten {
        /// What stands in the way
        because: String,
    },
    /// The written model has no steps of its part, and does not know what places it
    PartNotCaptured,
}

/// What holds an occurrence of the model at its place in the file
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OccurrenceRelationship {
    /// It stands on the ground, and others can hang on it
    GroundedBase,
    /// A joint of the program keeps what the mates of the model ask for
    FunctioningNativeJoint {
        /// What it lets the occurrence do
        kind: JointKind,
        /// The first of its mates, whose name it goes by in reports
        #[serde(serialize_with = "name")]
        joint_name: Key,
        /// All mates that it keeps
        #[serde(serialize_with = "names")]
        mates: Vec<Key>,
        /// The occurrence that it hangs on
        #[serde(serialize_with = "name")]
        holds_to: Key,
        /// Its sizes that follow parameters
        driven_formulas: Vec<DrivenFormula>,
    },
    /// A joint to the design computes the place that the formulas of the part give it. The model has
    /// no mate there
    DrivenPlacementJoint {
        /// Its sizes that follow parameters
        driven_formulas: Vec<DrivenFormula>,
    },
    /// It stays where it was at the export
    FixedPlacement {
        /// Why nothing moves it
        reason: FixedReason,
    },
}

/// An occurrence and what holds it
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OccurrenceStatus {
    /// Its name in the model
    #[serde(serialize_with = "name")]
    pub occurrence: Key,
    /// What holds it
    #[serde(flatten)]
    pub relationship: OccurrenceRelationship,
}

/// A mate that no joint of the file keeps
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DroppedMate {
    /// Its name
    #[serde(serialize_with = "name")]
    pub mate: Key,
    /// The occurrences that lose it
    #[serde(serialize_with = "names")]
    pub occurrences: Vec<Key>,
    /// What stands in the way
    pub because: String,
}

/// What became of the relationships of an assembly
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct AssemblyRelationships {
    /// Every occurrence once, in the order of the model
    pub occurrences: Vec<OccurrenceStatus>,
    /// Every mate that the file does not keep
    pub dropped_mates: Vec<DroppedMate>,
}

/// How many occurrences are held in each way
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RelationshipCounts {
    /// Occurrences on the ground
    pub grounded_bases: usize,
    /// Joints that keep mates
    pub functioning_joints: usize,
    /// Joints that compute the place of a part
    pub driven_placements: usize,
    /// Occurrences that nothing moves any more
    pub fixed_placements: usize,
    /// Mates that no joint keeps
    pub dropped_mates: usize,
}

impl AssemblyRelationships {
    /// How many there are of each kind
    pub fn counts(&self) -> RelationshipCounts {
        let mut counts = RelationshipCounts {
            dropped_mates: self.dropped_mates.len(),
            ..RelationshipCounts::default()
        };
        for own in &self.occurrences {
            *match own.relationship {
                OccurrenceRelationship::GroundedBase => &mut counts.grounded_bases,
                OccurrenceRelationship::FunctioningNativeJoint { .. } => {
                    &mut counts.functioning_joints
                }
                OccurrenceRelationship::DrivenPlacementJoint { .. } => {
                    &mut counts.driven_placements
                }
                OccurrenceRelationship::FixedPlacement { .. } => &mut counts.fixed_placements,
            } += 1;
        }
        counts
    }

    /// Adds a mate that the written model did not have any more. Its occurrences only have their
    /// places if nothing else holds them
    pub fn lose(&mut self, lost: DroppedMate) {
        for own in &mut self.occurrences {
            if !lost.occurrences.contains(&own.occurrence) {
                continue;
            }
            match &mut own.relationship {
                OccurrenceRelationship::FixedPlacement {
                    reason: FixedReason::MatesNotWritten { mates, .. },
                } => mates.push(lost.mate.clone()),
                own @ (OccurrenceRelationship::GroundedBase
                | OccurrenceRelationship::FixedPlacement { .. }) => {
                    *own = OccurrenceRelationship::FixedPlacement {
                        reason: FixedReason::MatesNotWritten {
                            mates: vec![lost.mate.clone()],
                            because: lost.because.clone(),
                        },
                    };
                }
                OccurrenceRelationship::FunctioningNativeJoint { .. }
                | OccurrenceRelationship::DrivenPlacementJoint { .. } => {}
            }
        }
        self.dropped_mates.push(lost);
    }

    /// Notes that the written model only had the finished solid and the place of an occurrence
    pub fn not_captured(&mut self, occurrence: &Key) {
        for own in &mut self.occurrences {
            if own.occurrence == *occurrence {
                own.relationship = OccurrenceRelationship::FixedPlacement {
                    reason: FixedReason::PartNotCaptured,
                };
            }
        }
    }

    /// What holds an occurrence
    pub fn of(&self, occurrence: &str) -> Option<&OccurrenceRelationship> {
        let mut all = self.occurrences.iter();
        let own = all.find(|own| own.occurrence.as_str() == occurrence)?;
        Some(&own.relationship)
    }
}

impl fmt::Display for RelationshipCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} functioning joints, {} driven placements, {} fixed placements, {} grounded bases, {} dropped mates",
            self.functioning_joints,
            self.driven_placements,
            self.fixed_placements,
            self.grounded_bases,
            self.dropped_mates
        )
    }
}

fn name<S: serde::Serializer>(own: &Key, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(own.as_str())
}

fn names<S: serde::Serializer>(own: &[Key], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(own.iter().map(Key::as_str))
}

impl OccurrenceRelationship {
    /// What becomes of the relationship, why, and the details
    fn evidence(&self) -> (Outcome, &'static str, String) {
        let driven = |formulas: &[DrivenFormula]| {
            let all = formulas.iter();
            let all: Vec<_> = all
                .map(|own| format!("{} = {}", own.size, own.equation))
                .collect();
            if all.is_empty() {
                "nothing drives it".to_owned()
            } else {
                all.join(", ")
            }
        };
        match self {
            Self::GroundedBase => (
                Outcome::Preserved,
                "grounded_base",
                "It stands on the ground".into(),
            ),
            Self::FunctioningNativeJoint {
                kind,
                mates,
                holds_to,
                driven_formulas,
                ..
            } => {
                let mates: Vec<_> = mates.iter().map(Key::as_str).collect();
                let detail = format!(
                    "A {kind} joint to {holds_to} keeps {}: {}",
                    mates.join(", "),
                    driven(driven_formulas)
                );
                (Outcome::Translated, "functioning_native_joint", detail)
            }
            Self::DrivenPlacementJoint { driven_formulas } => (
                Outcome::Translated,
                "driven_placement_joint",
                format!("Its place follows {}", driven(driven_formulas)),
            ),
            Self::FixedPlacement { reason } => {
                let (outcome, detail) = match reason {
                    FixedReason::Authored => (
                        Outcome::Preserved,
                        "The model gives it a fixed place".to_owned(),
                    ),
                    FixedReason::MatesNotWritten { mates, because } => {
                        let mates: Vec<_> = mates.iter().map(Key::as_str).collect();
                        let mates = mates.join(", ");
                        (Outcome::Fixed, format!("No joint keeps {mates}: {because}"))
                    }
                    FixedReason::FormulasNotWritten { because } => (
                        Outcome::Fixed,
                        format!("Its place has no formulas: {because}"),
                    ),
                    FixedReason::PartNotCaptured => (
                        Outcome::Fixed,
                        "Its part has no captured steps, so that nothing says what places it"
                            .to_owned(),
                    ),
                };
                (outcome, "fixed_placement", detail)
            }
        }
    }
}

impl AssemblyRelationships {
    /// Every occurrence as an entry of a report
    pub fn transfers(&self) -> Vec<Transfer> {
        let entry = |own: &OccurrenceStatus| {
            let (outcome, reason, detail) = own.relationship.evidence();
            let item = own.occurrence.as_str();
            Transfer {
                origin: Origin::Generated,
                consequence: Some(detail),
                ..Transfer::imported(item, "relationship", outcome, reason)
            }
        };
        self.occurrences.iter().map(entry).collect()
    }
}

/// What an export takes from a model
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportScope {
    /// All parts at their places, with what holds them together
    WholeModel,
    /// One part in its own space
    Part(Key),
}

/// Writes a part or the whole model with as much of its construction as the target can keep
///
/// Only Fusion has files for a whole model here. Strict mode refuses every loss of construction, of
/// a mate or of a formula of a place. `AllowFixed` permits checked fixed solids and places, and
/// reports each of them
pub fn export_parametric_scope(
    rebuilt: &Rebuilt,
    scope: &ExportScope,
    target: ParametricTarget,
    mode: HistoryMode,
) -> Result<ParametricExport, ParametricExportError> {
    match (scope, target) {
        (ExportScope::Part(part), _) => crate::export_parametric(rebuilt, part, target, mode),
        #[cfg(feature = "fusion")]
        (ExportScope::WholeModel, ParametricTarget::Fusion) => {
            match crate::write_fusion_assembly(rebuilt, mode) {
                Ok(file) => Ok(ParametricExport {
                    relationships: Some(file.relationships),
                    ..file.export.into()
                }),
                Err(crate::FusionExportError::AssemblyRefused(parts)) => {
                    Err(ParametricExportError::StrictHistoryRefused {
                        target,
                        part: rebuilt.model().name().clone(),
                        reasons: parts.into_iter().flat_map(named).collect(),
                    })
                }
                Err(why) => Err(why.into()),
            }
        }
        (ExportScope::WholeModel, _) => Err(ParametricExportError::OnePartOnly(target)),
    }
}

/// The reasons of a refused part with its name before those of its steps
#[cfg(feature = "fusion")]
fn named(refused: crate::RefusedPart) -> impl Iterator<Item = Transfer> {
    let part = refused.part;
    refused.reasons.into_iter().map(move |own| Transfer {
        item: if own.item == part.as_str() {
            own.item
        } else {
            format!("{part}/{}", own.item)
        },
        ..own
    })
}
