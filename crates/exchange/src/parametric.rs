//! Shared evidence for exporting a local definition from the parametric IR.

use crate::{Origin, Outcome, Refusal, Transfer, brep::BrepJob};
use feruscad_files::parametric::{
    Check, Depth, FirstWork, HistoryMode, Key, Operand, Origin as Source, ParametricModel,
    PatternOp, PlannedBody, PlannedDrillHead, PlannedLoop, PlannedPart, PlannedTransform, Rebuilt,
    Status, Work,
};

/// Available part writers for a parametric rebuild.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParametricTarget {
    /// STEP AP242, fixed geometry only.
    Step,
    /// Fusion part archive.
    #[cfg(feature = "fusion")]
    Fusion,
    /// Inventor part.
    #[cfg(feature = "inventor")]
    Inventor,
    /// SOLIDWORKS part.
    #[cfg(feature = "solidworks")]
    Solidworks,
}

/// How much construction survives offline readback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParametricEditability {
    /// All construction steps have editable equivalents.
    EditableHistory,
    /// A fixed base with later editable steps.
    CheckedIntermediateSolid,
    /// Only the rebuilt geometry.
    CheckedFixedSolid,
}

/// Checked bytes and evidence for a single part definition.
#[derive(Debug)]
pub struct ParametricExport {
    /// Complete document.
    pub bytes: Vec<u8>,
    /// Construction retained in the document.
    pub editability: ParametricEditability,
    /// Per-item translations and losses.
    pub transfers: Vec<Transfer>,
    /// Application validation status, where applicable.
    pub native_validation: Option<&'static str>,
}

/// No file is returned on history loss in strict mode or failed geometry checks.
#[derive(Debug, thiserror::Error)]
pub enum ParametricExportError {
    /// Missing part definition.
    #[error("no rebuilt part named {0}")]
    UnknownPart(Key),
    /// The writer cannot preserve all editable construction.
    #[error("{target:?} cannot retain the complete history of {part}")]
    StrictHistoryRefused {
        /// Requested writer.
        target: ParametricTarget,
        /// Selected definition.
        part: Key,
        /// Affected features and reasons.
        reasons: Vec<Transfer>,
    },
    /// STEP encoding or readback failure.
    #[error(transparent)]
    Step(#[from] Refusal),
    /// Fusion archive encoding or readback failure.
    #[cfg(feature = "fusion")]
    #[error(transparent)]
    Fusion(crate::FusionExportError),
    /// Inventor encoding or readback failure.
    #[cfg(feature = "inventor")]
    #[error(transparent)]
    Inventor(crate::InventorExportError),
    /// SOLIDWORKS encoding or readback failure.
    #[cfg(feature = "solidworks")]
    #[error(transparent)]
    Solidworks(crate::SolidworksExportError),
}

// Preserve the existing format-specific types and their richer readback APIs.
#[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
macro_rules! native {
    ($target:ident, $file:ident, $state:ident, $error:ident) => {
        impl From<crate::$file> for ParametricExport {
            fn from(file: crate::$file) -> Self {
                use crate::$state::*;
                Self {
                    bytes: file.bytes,
                    editability: match file.editability {
                        EditableHistory => ParametricEditability::EditableHistory,
                        CheckedIntermediateSolid => ParametricEditability::CheckedIntermediateSolid,
                        CheckedFixedSolid => ParametricEditability::CheckedFixedSolid,
                    },
                    transfers: file.transfers,
                    native_validation: Some(file.native_validation),
                }
            }
        }

        impl From<crate::$error> for ParametricExportError {
            fn from(error: crate::$error) -> Self {
                match error {
                    crate::$error::UnknownPart(key) => Self::UnknownPart(key),
                    crate::$error::StrictHistoryRefused { part, reasons } => {
                        Self::StrictHistoryRefused {
                            target: ParametricTarget::$target,
                            part,
                            reasons,
                        }
                    }
                    other => Self::$target(other),
                }
            }
        }
    };
}

#[cfg(feature = "fusion")]
native!(Fusion, FusionExport, FusionEditability, FusionExportError);
#[cfg(feature = "inventor")]
native!(
    Inventor,
    InventorExport,
    InventorEditability,
    InventorExportError
);
#[cfg(feature = "solidworks")]
native!(
    Solidworks,
    SolidworksExport,
    SolidworksEditability,
    SolidworksExportError
);

impl From<Source> for Origin {
    fn from(value: Source) -> Self {
        match value {
            Source::Authored => Self::Authored,
            Source::Generated => Self::Generated,
            Source::Inferred => Self::Inferred,
            Source::Imported => Self::Imported,
        }
    }
}

fn omitted(key: &Key, property: &'static str, reason: &'static str) -> Transfer {
    Transfer {
        origin: Origin::Authored,
        ..Transfer::imported(key.as_str(), property, Outcome::Unsupported, reason)
    }
}

/// Construction outside all three native extrusion writers. Walk the original
/// plan so a refusal at one stage cannot hide losses in later or nested tools.
pub(crate) fn history_losses(part: &PlannedPart) -> Vec<Transfer> {
    let mut losses = Vec::new();
    for body in part.bodies() {
        construction(body, &mut losses);
        for member in body.members() {
            if let Some(sketch) = member.sketch
                && std::iter::once(sketch.outline())
                    .chain(sketch.holes())
                    .any(|outline| matches!(outline, PlannedLoop::Profile2d(_)))
            {
                losses.push(Transfer {
                    origin: member.origin.into(),
                    ..omitted(member.name, "profile", "computed_profile_2d")
                        .detail("The computed 2D profile requires a fixed boundary")
                });
            }
        }
    }
    losses
}

fn construction(body: &PlannedBody, losses: &mut Vec<Transfer>) {
    let first = &body.first;
    match first.work {
        FirstWork::Shape(_) => losses.push(
            omitted(&first.name, "history", "shape")
                .detail("The authored shape has no editable equivalent"),
        ),
        FirstWork::Mechanical(_) => losses.push(
            omitted(&first.name, "history", "mechanical")
                .detail("The mechanical primitive has no editable equivalent"),
        ),
        FirstWork::Pad { .. } | FirstWork::Imported(_) => {}
    }
    for step in &body.then {
        let mut loss = |reason, detail: &'static str| {
            losses.push(Transfer {
                origin: Source::from(step.origin).into(),
                ..omitted(&step.name, "history", reason).detail(detail)
            })
        };
        let tool = match &step.work {
            Work::Pattern(pattern) => {
                loss(
                    "pattern",
                    "Pattern placements and the seed cannot remain editable",
                );
                match &pattern.op {
                    PatternOp::Body => None,
                    PatternOp::Cut(tool) | PatternOp::Join(tool) => Some(tool),
                }
            }
            Work::Boolean { tool, .. } => Some(tool),
            Work::Move(PlannedTransform::ShapeOp(_)) => {
                loss(
                    "shape_operation",
                    "The shape operation requires a fixed boundary",
                );
                None
            }
            Work::Pocket {
                depth: Depth::Drill { head, .. },
                ..
            } => {
                match head {
                    PlannedDrillHead::Counterbore { .. } => loss(
                        "counterbore",
                        "A plain pocket cannot retain the counterbore step",
                    ),
                    PlannedDrillHead::Countersink { .. } => loss(
                        "countersink",
                        "A plain pocket cannot retain the countersink cone",
                    ),
                    PlannedDrillHead::Plain => {}
                }
                None
            }
            Work::Move(_)
            | Work::Pad { .. }
            | Work::Pocket { .. }
            | Work::Round { .. }
            | Work::Chamfer { .. } => None,
        };
        match tool {
            Some(Operand::Shape(_)) => {
                loss("shape_operand", "The shape tool cannot remain editable")
            }
            Some(Operand::Mechanical(_)) => loss(
                "mechanical_operand",
                "The mechanical tool cannot remain editable",
            ),
            Some(Operand::Construction(tool)) => construction(tool, losses),
            Some(Operand::Prism { .. }) | None => {}
        }
    }
}

/// A single local definition never carries assembly placement or check verdicts.
pub(crate) fn local_intent(
    model: &ParametricModel,
    part: &PlannedPart,
    target: ParametricTarget,
    items: &mut Vec<Transfer>,
) {
    for other in model.parts().iter().filter(|other| other.name != part.name) {
        items.push(Transfer {
            origin: other
                .bodies()
                .next()
                .map_or(Origin::Authored, |b| b.first.origin().into()),
            ..omitted(&other.name, "part", "other_definition")
        });
    }
    for (name, property) in model
        .occurrences()
        .iter()
        .map(|o| (&o.name, "occurrence"))
        .chain(model.mates().iter().map(|m| (&m.name, "mate")))
        .chain(model.outputs().iter().map(|o| (&o.name, "output")))
    {
        items.push(omitted(name, property, "local_definition_only"));
    }
    if part.print.is_some() {
        items.push(omitted(&part.name, "print", "print_orientation"));
    }
    if part.print_settings.is_some() {
        items.push(omitted(&part.name, "print", "print_settings").detail(
            "Support policy, piece count, brim and first-layer relief are not transferred",
        ));
    }
    for (requirement, status) in model.requirements() {
        let reason = match status {
            Status::Failed { .. } => "source_requirement_failed",
            Status::Measured => "recheck_after_export",
            _ => "source_requirement_open",
        };
        let mut item = omitted(&requirement.name, "requirement", reason);
        item.outcome = Outcome::Invalidated;
        item.consequence = match (&requirement.check, target) {
            (
                Check::Clearance {
                    between: [a, b], ..
                },
                _,
            ) => Some(format!(
                "Recheck clearance between {a} and {b} in the assembly"
            )),
            (Check::RestsOn { upper, lower, .. }, _) => Some(format!(
                "Recheck that {upper} rests on {lower} in the assembly"
            )),
            (Check::AssemblyOrder { .. }, _) => {
                Some("Recheck the assembly order after export".into())
            }
            // Existing IPT consumers read the source verdict from this field.
            #[cfg(feature = "inventor")]
            (_, ParametricTarget::Inventor) => Some(status.as_str().into()),
            (Check::Formula { left, limit, right }, _) => {
                Some(format!("{left} {} {right}", limit.as_str()))
            }
            _ => None,
        };
        items.push(item);
    }
}

pub(super) fn step(
    rebuilt: &Rebuilt,
    key: &Key,
    mode: HistoryMode,
) -> Result<ParametricExport, ParametricExportError> {
    let model = rebuilt.model();
    let missing = || ParametricExportError::UnknownPart(key.clone());
    let part = model.part(key).ok_or_else(missing)?;
    let mut transfers = history_losses(part);
    for body in part.bodies() {
        for member in body.members() {
            for property in std::iter::once("feature").chain(member.sketch.map(|_| "sketch")) {
                transfers.push(Transfer {
                    origin: member.origin.into(),
                    ..omitted(member.name, property, "step_fixed_brep")
                        .detail("STEP AP242 stores the finished boundary without editable history")
                });
            }
        }
    }
    if mode == HistoryMode::Strict {
        return Err(ParametricExportError::StrictHistoryRefused {
            target: ParametricTarget::Step,
            part: key.clone(),
            reasons: transfers,
        });
    }
    for (name, _) in model.parameters().formulas() {
        transfers.push(omitted(name, "parameter", "step_fixed_dimensions"));
    }
    for (index, (step, origin, _)) in part.constraints().enumerate() {
        transfers.push(Transfer {
            item: format!("{step}/{}", index + 1),
            origin: origin.into(),
            outcome: Outcome::Invalidated,
            ..omitted(step, "constraint", "fixed_sketch")
        });
    }
    local_intent(model, part, ParametricTarget::Step, &mut transfers);
    let bodies: Vec<_> = rebuilt
        .part(key)
        .ok_or_else(missing)?
        .bodies()
        .map(|b| (b.name.to_string(), b.solid.painted()))
        .collect();
    let bytes = BrepJob::rebuilt_step(&bodies, &mut transfers)?;
    transfers.push(Transfer {
        origin: Origin::Generated,
        outcome: Outcome::Translated,
        ..omitted(key, "geometry", "step_brep_readback")
    });
    Ok(ParametricExport {
        bytes,
        editability: ParametricEditability::CheckedFixedSolid,
        transfers,
        native_validation: None,
    })
}
