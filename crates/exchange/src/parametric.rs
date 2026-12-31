//! Shared evidence for exporting a local definition from the parametric IR.

use crate::{Origin, Outcome, Refusal, Transfer, brep::BrepJob};
#[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
use feruscad_files::parametric::{Formula, Parameters};

use feruscad_files::parametric::{
    Check, HistoryMode, Key, Manufacturing, Origin as Source, ParametricModel, PlannedPart,
    PlannedSolid, PlannedSolidEdit, Rebuilt, SolidEdit, SolidOp, SolidRecipe, Status,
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

impl ParametricTarget {
    /// Whether the history has the widened mouth of a drilled hole as a step of its own
    fn keeps_drill_heads(self) -> bool {
        match self {
            #[cfg(feature = "fusion")]
            Self::Fusion => true,
            #[cfg(feature = "inventor")]
            Self::Inventor => false,
            #[cfg(feature = "solidworks")]
            Self::Solidworks => false,
            Self::Step => false,
        }
    }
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

/// Checked bytes and evidence for a single part definition or a whole model.
#[derive(Debug)]
pub struct ParametricExport {
    /// Complete document.
    pub bytes: Vec<u8>,
    /// Construction retained in the document.
    pub editability: ParametricEditability,
    /// Per-item translations and losses.
    pub transfers: Vec<Transfer>,
    /// What holds the parts of a whole model together.
    pub relationships: Option<AssemblyRelationships>,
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
    /// The format has files for one part.
    #[error("a {0:?} export holds one part. Select it by its name")]
    OnePartOnly(ParametricTarget),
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
                    relationships: None,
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

mod assembly;
pub use assembly::{
    AssemblyRelationships, DrivenFormula, DroppedMate, ExportScope, FixedReason, JointKind,
    JointSize, OccurrenceRelationship, OccurrenceStatus, RelationshipCounts,
    export_parametric_scope,
};
mod ellipse;
pub(crate) use ellipse::boundary;
mod losses;
pub(crate) use losses::history_losses;
use losses::is_rounded_pipe;

// Rebuild checked both diameters. Keep the arithmetic dependency in CAD
// without stripping unrelated positive-length constraints from the model.
#[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
pub(crate) fn printer_hole(parameters: &Parameters, name: &Key) -> Option<Formula> {
    let nominal = parameters.printer_rule(name)?.nominal()?;
    Some(nominal.clone() + Formula::mm(parameters.printer()?.hole_compensation))
}

/// A single local definition never carries assembly placement or check verdicts.
pub(crate) fn local_intent(
    model: &ParametricModel,
    part: &PlannedPart,
    target: ParametricTarget,
    items: &mut Vec<Transfer>,
) {
    left_out(model, part, items);
    part_intent(part, items);
    model_intent(model, target, items);
}

/// Everything in the model that is not this definition
fn left_out(model: &ParametricModel, part: &PlannedPart, items: &mut Vec<Transfer>) {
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
    assembly_plan_losses(model, items);
}

pub(crate) fn assembly_plan_losses(model: &ParametricModel, items: &mut Vec<Transfer>) {
    let plan = model.assembly();
    for instance in &plan.occurrences {
        items.push(omitted(
            &instance.name,
            "occurrence",
            "nested_occurrence_unsupported",
        ));
    }
    for coupling in &plan.couplings {
        items.push(omitted(&coupling.name, "coupling", "coupling_unsupported"));
    }
    for definition in &plan.subassemblies {
        items.push(omitted(
            &definition.name,
            "subassembly",
            "subassembly_unsupported",
        ));
        let scoped = |key: &Key, property, reason| Transfer {
            item: format!("{}/{key}", definition.name),
            ..omitted(key, property, reason)
        };
        for instance in &definition.occurrences {
            items.push(scoped(
                &instance.name,
                "occurrence",
                "nested_occurrence_unsupported",
            ));
        }
        for mate in &definition.mates {
            items.push(scoped(&mate.name, "mate", "local_mate_unsupported"));
        }
        for coupling in &definition.couplings {
            items.push(scoped(&coupling.name, "coupling", "coupling_unsupported"));
        }
    }
}

/// How one part is printed, which no CAD file keeps
pub(crate) fn part_intent(part: &PlannedPart, items: &mut Vec<Transfer>) {
    if part.print.is_some() {
        items.push(omitted(&part.name, "print", "print_orientation"));
    }
    if part.print_settings.is_some() {
        items.push(omitted(&part.name, "print", "print_settings").detail(
            "Support policy, piece count, brim, first-layer relief, walls and infill are not transferred",
        ));
    }
    let Manufacturing {
        filaments,
        least_width,
        auto_supports,
        auto_brim,
        brim,
        plate,
        spot,
        most_overhang,
        least_contact,
        most_reach,
        body_gap,
        auto_relief,
    } = &part.manufacturing;
    let rules: Vec<_> = [
        (!filaments.is_empty(), "filaments"),
        (least_width.is_some(), "least_width"),
        (*auto_supports, "auto_supports"),
        (*auto_brim, "auto_brim"),
        (brim.is_some(), "brim"),
        (plate.is_some(), "plate"),
        (spot.is_some(), "spot"),
        (most_overhang.is_some(), "most_overhang"),
        (least_contact.is_some(), "least_contact"),
        (most_reach.is_some(), "most_reach"),
        (body_gap.is_some(), "body_gap"),
        (*auto_relief, "auto_relief"),
    ]
    .into_iter()
    .filter_map(|(set, name)| set.then_some(name))
    .collect();
    if !rules.is_empty() {
        items.push(
            omitted(&part.name, "manufacturing", "manufacturing_rules").detail(format!(
                "These print rules remain local to FerusCAD: {}",
                rules.join(", ")
            )),
        );
    }
}

/// The choices, the printer and the requirements that all parts share
pub(crate) fn model_intent(
    model: &ParametricModel,
    target: ParametricTarget,
    items: &mut Vec<Transfer>,
) {
    let parameters = model.parameters();
    for (name, labels, selected) in parameters.choices() {
        items.push(omitted(name, "choice", "choice_selector").detail(format!(
            "Only the current selection ({selected}) drives export. The selector ({}) and lookup tables remain in FerusCAD",
            labels.join(", ")
        )));
    }
    if parameters.printer().is_some() {
        items.push(omitted(model.name(), "printer", "printer_calibration").detail(
            "The printer profile and calibration rules remain in FerusCAD. Export uses the current compensation and fit gaps",
        ));
    }
    for (name, _) in parameters.formulas() {
        if parameters
            .printer_rule(name)
            .and_then(|rule| rule.nominal())
            .is_some()
        {
            items.push(omitted(name, "printer", "hole_diameter_checks").detail(
                "Recheck that the nominal and compensated hole diameters are positive after edits",
            ));
        }
    }
    for (requirement, status) in model.requirements() {
        if *status == Status::Declared {
            items.push(
                omitted(&requirement.name, "assembly", "independent_parts")
                    .detail(requirement.reason.clone()),
            );
            continue;
        }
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
                    between: [a, b],
                    gap,
                    pulled,
                    ..
                },
                _,
            ) => {
                let swept = parameters.is_keeps_clear(&requirement.name);
                let check = if parameters.is_fit_of(&requirement.name) {
                    format!("calibrated per-side fit clearance ({gap})")
                } else if swept {
                    format!("swept motion clearance (minimum {gap}) throughout the travel")
                } else {
                    "clearance".into()
                };
                let motion = if pulled.is_some() && !swept {
                    " after the specified displacement"
                } else {
                    ""
                };
                Some(format!(
                    "Recheck {check} between {a} and {b} in the assembly{motion}"
                ))
            }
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

/// Whether the faces of a recipe come from a grid of cells
fn is_sampled_recipe(recipe: &SolidRecipe) -> bool {
    is_sampled(&recipe.first) || recipe.then.iter().any(|(_, edit)| is_sampled_edit(edit))
}

fn is_sampled(solid: &PlannedSolid) -> bool {
    match solid {
        SolidOp::Voxel { .. } => true,
        SolidOp::Edited { base, edit } => is_sampled(&base.0) || is_sampled_edit(edit),
        SolidOp::Steps { recipe } => is_sampled_recipe(&recipe.0),
        _ => false,
    }
}

fn is_sampled_edit(edit: &PlannedSolidEdit) -> bool {
    matches!(
        edit,
        SolidEdit::Lattice { .. }
            | SolidEdit::Infill { .. }
            | SolidEdit::VoxelOffset { .. }
            | SolidEdit::VoxelShell { .. }
            | SolidEdit::AnyShell { .. }
            | SolidEdit::AnyHollow { .. }
            | SolidEdit::AnyShellAround { .. }
            | SolidEdit::AnyOffset { .. }
    )
}

// Sweeps can leave the straight walls and tangent bends without recorded
// supports. Recover only surfaces the kernel can verify on the same mesh.
pub(crate) fn recipe_boundary(
    part: &PlannedPart,
    source: &std::sync::Arc<feruscad_kernel::Solid>,
    transfers: &mut Vec<Transfer>,
) -> std::sync::Arc<feruscad_kernel::Solid> {
    let Some(recipe) = part.first_recipe() else {
        return source.clone();
    };
    if let SolidOp::Sweep { path, .. } = &recipe.first
        && is_rounded_pipe(path)
        && let Ok(found) = source.with_surfaces_found(Some(1e-7))
        && crate::brep::check_surfaces(source, std::iter::once(&found)).is_ok()
    {
        transfers.push(Transfer {
            origin: Origin::Inferred,
            outcome: Outcome::Translated,
            ..omitted(&recipe.name, "geometry", "recovered_sweep_surfaces")
                .detail("Recovered supporting surfaces from the rebuilt sweep within 0.0000001 mm")
        });
        return std::sync::Arc::new(found);
    }
    if is_sampled_recipe(recipe)
        && let Some(faceted) = sampled_boundary(source)
    {
        transfers.push(Transfer {
            origin: Origin::Generated,
            outcome: Outcome::Translated,
            ..omitted(&recipe.name, "geometry", "sampled_boundary")
                .detail("Planar faces preserve the rebuilt sampling mesh")
        });
        return std::sync::Arc::new(faceted);
    }
    source.clone()
}

// Give sampled triangles planar supports without changing the mesh. Never
// replace a recorded curve or spline, or accept an unresolved sliver.
fn sampled_boundary(source: &feruscad_kernel::Solid) -> Option<feruscad_kernel::Solid> {
    use feruscad_kernel::Surface;
    let topology = source.topology().ok()?;
    let faces = topology.faces();
    if faces.iter().all(|face| face.is_exact())
        || faces.iter().any(|face| {
            face.spline().is_some()
                || (face.is_exact() && !matches!(face.surface(), Surface::Flat { .. }))
        })
    {
        return None;
    }
    let faceted = source.with_faces_by_angle(0.0).ok()?;
    let recorded = faceted.topology().ok()?;
    let planar = recorded
        .faces()
        .iter()
        .all(|face| face.is_exact() && matches!(face.surface(), Surface::Flat { .. }));
    planar.then_some(faceted)
}

pub(crate) fn fixed_intent(
    model: &ParametricModel,
    part: &PlannedPart,
    target: ParametricTarget,
    transfers: &mut Vec<Transfer>,
) {
    fixed_sizes(model, part, target, transfers);
    local_intent(model, part, target, transfers);
}

/// The sizes and sketch rules that a stored body no longer follows
pub(crate) fn fixed_sizes(
    model: &ParametricModel,
    part: &PlannedPart,
    target: ParametricTarget,
    transfers: &mut Vec<Transfer>,
) {
    let reason = if target == ParametricTarget::Step {
        "step_fixed_dimensions"
    } else {
        "fixed_dimensions"
    };
    for (name, _) in model.parameters().formulas() {
        transfers.push(omitted(name, "parameter", reason));
    }
    for (index, (step, origin, _)) in part.constraints().enumerate() {
        transfers.push(Transfer {
            item: format!("{step}/{}", index + 1),
            origin: origin.into(),
            outcome: Outcome::Invalidated,
            ..omitted(step, "constraint", "fixed_sketch")
        });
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
    let mut transfers = history_losses(part, ParametricTarget::Step);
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
    fixed_intent(model, part, ParametricTarget::Step, &mut transfers);
    let mut plans = part.bodies();
    let bodies: Vec<_> = rebuilt
        .part(key)
        .ok_or_else(missing)?
        .bodies()
        .map(|b| {
            // Kernel recipes have no classic extrusion plan to restore.
            let solid = plans.next().map_or_else(
                || recipe_boundary(part, &b.solid, &mut transfers),
                |plan| boundary(plan, &b.solid),
            );
            (b.name.to_string(), solid.painted())
        })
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
        relationships: None,
        native_validation: None,
    })
}
