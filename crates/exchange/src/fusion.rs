//! Read Fusion assemblies and write checked part archives

mod archive;
mod assembly;
mod history;
mod writer;
pub(super) use archive::detect;
pub use history::*;
pub use writer::{
    FusionAssembly, FusionEditability, FusionExport, FusionExportError, FusionOccurrence,
    RefusedPart, write_fusion, write_fusion_assembly, write_fusion_fixed,
};

use crate::{
    ExchangeError, Format, Inventory, Item, Model, Outcome, Transfer, exact::ExactAssembly,
    geometry,
};
use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{Codec, index::ModelIndex, tessellation::Tessellation, topology::BodyKind};
use eyre::{OptionExt, Result, ensure};
use std::{collections::HashMap, io::Cursor};

#[derive(Debug, PartialEq, Eq)]
enum Loss {
    MissingBody,
    MissingMember,
    MissingPlacement,
    Notice,
}

impl Loss {
    fn is_omitted_history(code: &str) -> bool {
        [
            "appearance.",
            "constraint.",
            "design.sketch-",
            "dimension.",
            "feature.",
            "history.",
            "material.",
            "parameter.",
            "sketch.",
            "timeline.",
            "work-plane.",
        ]
        .iter()
        .any(|prefix| code.starts_with(prefix))
    }

    fn is_harmless_operation_table(code: &str, message: &str) -> bool {
        code == "assembly.operation-table-pose-native"
            && message.ends_with(
                "operation table(s) have no unique admitted direct occurrence frame; they stay native",
            )
    }

    // A direct NURBS carrier has a solved surface but no generating
    // operation. Keep the decoder's notice. Other untyped records still
    // refuse import, including mixed lists of missing record kinds.
    fn is_spline_history(code: &str, message: &str) -> bool {
        if code != "geometry.solved-record-untyped" {
            return false;
        }
        let Some((total, surfaces)) = message.trim_end_matches('.').split_once(
            " solved-record application/refinement record(s) were not transferred: cached-procedural-surface-untyped="
        ) else { return false };
        total == surfaces && total.parse::<usize>().is_ok()
    }

    fn from_code(code: &str) -> Self {
        match code {
            "xref.member-missing" | "xref.member-undecoded" | "assembly.components-external" => {
                Self::MissingMember
            }
            "geometry.brep-blob-undecoded"
            | "design.body-binding-unresolved"
            | "mesh.container-undecoded"
            | "mesh.inline-undecoded"
            | "mesh.container-missing"
            | "mesh.body-unjoined"
            | "mesh.container-unjoined"
            | "mesh.record-unjoined" => Self::MissingBody,
            // allow only known display, supported spline carrier and resolved placement notices
            "assembly.joint-activation-assumed"
            | "assembly.joint-motion-record-assumed"
            | "assembly.local-occurrence-current-pose"
            | "assembly.local-occurrence-envelope-superseded"
            | "assembly.local-occurrence-path-pose"
            | "assembly.local-occurrence-path-pose-superseded"
            | "assembly.occurrence-visibility-native"
            | "assembly.operation-table-pose"
            | "assembly.operation-table-pose-superseded"
            | "assembly.saved-free-edge-body-unowned"
            | "design.body-physical-material-unresolved"
            | "design.bodyless-carrier"
            | "design.history-only-body-omitted"
            | "design.mesh-only-untransferred"
            | "geometry.nurbs-curve-carrier"
            | "geometry.nurbs-surface-carrier"
            | "mesh.attribute-not-transferred"
            | "mesh.body-bytes-uninterpreted"
            | "mesh.body-words-native"
            | "mesh.collection-words-native"
            | "mesh.component-flag-uninterpreted"
            | "mesh.face-groups-assumed"
            | "mesh.guid-bytes-uninterpreted"
            | "mesh.inline-current-assumed"
            | "mesh.inline-frame-assumed"
            | "mesh.operation-records-native"
            | "mesh.owner-bytes-uninterpreted"
            | "mesh.scope-prefix-uninterpreted"
            | "mesh.texture-unresolved"
            | "mesh.vertex-precision-reduced"
            | "mesh.wrapper-bytes-uninterpreted"
            | "source.unindexed-records-retained"
            | "xref.contained-pose"
            | "xref.owned-pose"
            | "xref.placement-current-pose"
            | "xref.placement-superseded"
            | "xref.placement-metadata-native" => Self::Notice,
            // these losses affect inspection but do not invalidate a saved solid
            code if Self::is_omitted_history(code) => Self::Notice,
            // unknown geometry, placement, assembly, xref or container diagnostics stop import
            _ => Self::MissingPlacement,
        }
    }
}

pub(super) fn tolerance() -> feruscad_kernel::Tolerance {
    feruscad_kernel::Tolerance::new(0.001, 3.).expect("fixed Fusion tolerance")
}

pub(super) fn open(
    name: &str,
    bytes: &[u8],
    format: Format,
    expanded_bytes: usize,
) -> Result<(Inventory, Model), ExchangeError> {
    let mut inv = Inventory::new(name, format, Some(10.));
    inv.transfers.push(
        Transfer::imported(
            "document",
            "appearance",
            Outcome::Unsupported,
            "fusion_appearance_omitted",
        )
        .detail("Fusion display colors and materials omitted"),
    );
    for property in [
        "timeline",
        "sketches",
        "constraints",
        "parameters",
        "joints",
    ] {
        inv.transfers.push(
            Transfer::imported(
                "document",
                property,
                Outcome::Unsupported,
                "fusion_history_omitted",
            )
            .detail(format!("Fusion {property} omitted")),
        );
    }
    inv.transfers.push(
        Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        )
        .detail("Fusion stores lengths in cm. The decoded geometry uses mm."),
    );
    match inspect(bytes, expanded_bytes, &mut inv) {
        Ok(model) => Ok((inv, Model::Fusion(Box::new(model)))),
        Err(error) => Err(ExchangeError::InvalidSource {
            reason: if error.is::<archive::ExpansionLimit>()
                || matches!(
                    error.downcast_ref::<crate::Refusal>(),
                    Some(crate::Refusal::LimitExceeded)
                )
                || error.chain().any(|cause| {
                    cause
                        .downcast_ref::<cadmpeg_core::CodecError>()
                        .is_some_and(|e| matches!(e, cadmpeg_core::CodecError::ResourceLimit(_)))
                }) {
                crate::Refusal::LimitExceeded
            } else {
                crate::Refusal::InvalidInput {
                    message: format!("Fusion archive: {error:#}"),
                }
            },
            inventory: Box::new(inv),
        }),
    }
}

fn inspect(bytes: &[u8], expanded_bytes: usize, inv: &mut Inventory) -> Result<ExactAssembly> {
    let archive::Structural { data, meshes } = archive::structural(bytes, expanded_bytes)?;
    for mesh in &meshes {
        omit_mesh(inv, mesh, "Fusion .paramesh container omitted");
    }
    let decoded = F3dCodec
        .decode(
            &mut Cursor::new(data),
            &archive::options_within(expanded_bytes),
        )
        .map_err(|error| {
            if meshes.is_empty() {
                eyre::Report::new(error)
            } else {
                eyre::eyre!("Unsupported .paramesh bodies omitted. Cannot decode the remaining Fusion data: {error}")
            }
        })?;
    let ir = decoded.ir();
    let rolled_back = history::inspect(ir, inv)?;
    let assembly = assembly::Assembly::resolve(ir)?;
    for unresolved in &assembly.unresolved {
        inv.occurrences.unknown += 1;
        inv.transfers.push(
            Transfer::imported(
                &serde_json::to_string(&unresolved.path)?,
                "occurrence",
                Outcome::Missing,
                "unresolved_path",
            )
            .detail(serde_json::to_string(&unresolved.cause)?),
        );
    }
    let mut refused = Vec::new();
    let mut missing_member = false;
    for loss in &decoded.report().losses {
        let code = loss.code.local_code();
        if Loss::is_harmless_operation_table(code, &loss.message)
            || (code == "mesh.container-missing" && !meshes.is_empty())
        {
            continue;
        }
        inv.transfers.push(
            Transfer::imported("document", "decoder", Outcome::Unsupported, "fusion_loss")
                .detail(format!("{code}: {}", loss.message)),
        );
        if Loss::is_spline_history(code, &loss.message)
            && ir.geometry.surfaces.iter().any(|s| {
                matches!(
                    s.geometry.solved(),
                    Some(cadmpeg_ir::geometry::SolvedSurfaceGeometry::Nurbs(_))
                )
            })
        {
            continue;
        }
        match Loss::from_code(code) {
            Loss::MissingBody => inv.definitions.unknown += 1,
            Loss::MissingMember => missing_member = true,
            Loss::MissingPlacement => inv.occurrences.unknown += 1,
            Loss::Notice => continue,
        }
        refused.push(format!("{code}: {}", loss.message));
    }
    // member and document diagnostics can both describe the same missing path
    if missing_member
        && !assembly
            .unresolved
            .iter()
            .any(|u| matches!(u.cause, assembly::Missing::ExternalOrCloudOnly(_)))
    {
        inv.occurrences.unknown += 1;
    }
    ensure!(
        assembly.unresolved.is_empty(),
        "missing external member or placement: {}",
        serde_json::to_string(&assembly.unresolved)?
    );
    if !refused.is_empty() {
        eyre::bail!(
            "unsupported or incomplete Fusion data: {}",
            refused.join(", ")
        );
    }
    for note in &decoded.report().notes {
        inv.transfers.push(
            Transfer::imported("document", "decoder", Outcome::Translated, "fusion_note")
                .detail(note),
        );
    }
    active(ir, assembly, rolled_back, inv)
}

fn active(
    ir: &cadmpeg_ir::CadIr,
    assembly: assembly::Assembly,
    rolled_back: usize,
    inv: &mut Inventory,
) -> Result<ExactAssembly> {
    for mesh in &ir.model.tessellations {
        omit_inline(inv, mesh);
    }
    if rolled_back > 0 {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "timeline",
                Outcome::Unsupported,
                "rolled_back_steps",
            )
            .detail(format!("{rolled_back} rolled-back timeline steps")),
        );
    }
    for (path, reason) in assembly.excluded {
        inv.transfers.push(
            Transfer::imported(
                &serde_json::to_string(&path)?,
                "occurrence",
                Outcome::Unsupported,
                "inactive_occurrence",
            )
            .detail(reason),
        );
    }
    ensure!(
        !assembly.instances.is_empty()
            || !inv
                .transfers
                .iter()
                .any(|t| t.reason == "fusion_mesh_omitted"),
        "Fusion mesh bodies are unsupported. No active solid"
    );
    ensure!(
        !assembly.instances.is_empty(),
        "no active solid ({rolled_back} rolled-back timeline steps)"
    );
    let bodies = &ir.geometry.bodies;
    let by_id: HashMap<_, _> = bodies.iter().map(|b| (&b.id, b)).collect();
    ensure!(by_id.len() == bodies.len(), "duplicate body ID");
    let mut groups = Vec::new();
    let mut indices = HashMap::new();
    for instance in assembly.instances {
        let index = *indices.entry(instance.body.clone()).or_insert_with(|| {
            groups.push((instance.body, Vec::new()));
            groups.len() - 1
        });
        groups[index]
            .1
            .push(geometry::placement(instance.world.affine_rows())?);
    }
    for body in bodies.iter().filter(|b| !indices.contains_key(&b.id)) {
        inv.transfers.push(
            Transfer::imported(
                body.id.as_str(),
                "body",
                Outcome::Unsupported,
                "inactive_definition",
            )
            .detail(format!("Inactive {:?} body omitted", body.kind)),
        );
    }
    let index = ModelIndex::new_model_only(ir);
    let mut labels = HashMap::new();
    for definition in &ir.model.product_definitions {
        if let Some(label) = definition
            .label
            .as_ref()
            .or(definition.source_name.as_ref())
        {
            for key in &definition.bodies {
                labels.insert(key, label);
            }
        }
    }
    let mut model = ExactAssembly::new()?;
    for (i, (key, places)) in groups.into_iter().enumerate() {
        let body = by_id.get(&key).ok_or_eyre("unknown body")?;
        let id = format!("body-{}", i + 1);
        let name = body
            .name
            .as_ref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| labels.get(&key).copied().filter(|s| !s.trim().is_empty()))
            .cloned()
            .unwrap_or_else(|| id.clone());
        let occurrences = (1..=places.len()).map(|n| format!("{id}.{n}")).collect();
        let build = || {
            match body.kind {
                BodyKind::Solid => ensure!(body.unstated.is_none(), "incomplete solid"),
                BodyKind::Wire => eyre::bail!("loose edges or vertices without solid faces"),
                BodyKind::Sheet => eyre::bail!("open sheet without a closed volume"),
                BodyKind::General => eyre::bail!("mixed-dimensional body"),
            }
            geometry::build(&ir.geometry, &index, &key, tolerance())
        };
        let exact = match build() {
            Ok(exact) => exact,
            Err(error) => {
                let reason = format!("{name}: {error:#}");
                inv.definitions.incomplete += 1;
                inv.occurrences.incomplete += places.len();
                inv.transfers.push(
                    Transfer::imported(&id, "body", Outcome::Unsupported, "unavailable_body")
                        .detail(&reason),
                );
                inv.items.push(Item {
                    id,
                    name,
                    occurrences,
                    missing: Some(reason),
                });
                continue;
            }
        };
        inv.transfers.push(
            Transfer::imported(&id, "boundary", Outcome::Translated, "fusion_solid").detail(
                format!(
                    "{} faces, {} edges, {} cone tips",
                    exact.boundary().faces.len(),
                    exact.boundary().edges.len(),
                    exact.point_loops().len()
                ),
            ),
        );
        inv.definitions.known += 1;
        inv.occurrences.known += places.len();
        model = model.with_body(&id, exact, places)?;
        inv.items.push(Item {
            id,
            name,
            occurrences,
            missing: None,
        });
    }
    ensure!(
        inv.definitions.known != 0,
        "no supported active solid. {}",
        inv.items
            .iter()
            .filter_map(|i| i.missing.as_deref())
            .next()
            .unwrap_or_default()
    );
    Ok(model)
}

fn omit_mesh(inv: &mut Inventory, id: &str, reason: &str) {
    inv.transfers.push(
        Transfer::imported(id, "mesh", Outcome::Unsupported, "fusion_mesh_omitted").detail(reason),
    );
}

fn omit_inline(inv: &mut Inventory, mesh: &Tessellation) {
    omit_mesh(
        inv,
        mesh.id.as_str(),
        &format!(
            "Inline Fusion mesh omitted ({} triangles)",
            mesh.triangle_count()
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::{Format, Inventory, Loss, active, assembly};
    use cadmpeg_ir::{
        examples::unit_cube,
        math::Point3,
        tessellation::{Tessellation, TessellationMesh},
        topology::BodyKind,
    };

    #[test]
    fn inline_mesh_is_reported_even_when_a_solid_survives() {
        let mut ir = unit_cube().unwrap();
        ir.model.tessellations.push(
            Tessellation::new(
                "synthetic:cube:tessellation#1".try_into().unwrap(),
                TessellationMesh::List {
                    vertices: vec![
                        Point3::new(0., 0., 0.),
                        Point3::new(1., 0., 0.),
                        Point3::new(0., 1., 0.),
                    ],
                    triangles: vec![[0, 1, 2]],
                },
                vec![],
            )
            .unwrap(),
        );
        let mut inv = Inventory::new("mixed", Format::F3d, Some(10.));
        let assembly = assembly::Assembly::resolve(&ir).unwrap();
        let model = active(&ir, assembly, 0, &mut inv).unwrap();
        assert!(model.definition("body-1").is_some());
        assert!(inv.transfers.iter().any(
            |t| t.item == "synthetic:cube:tessellation#1" && t.reason == "fusion_mesh_omitted"
        ));
        let mut inv = Inventory::new("mesh", Format::F3d, Some(10.));
        assert!(
            active(&ir, assembly::Assembly::default(), 0, &mut inv)
                .unwrap_err()
                .to_string()
                .contains("mesh bodies")
        );
    }

    #[test]
    fn a_step_plan_counts_a_shared_solid_once_against_the_encoded_limit() {
        use crate::{
            Limits, Model, Policy, Refusal, Selection, Session, Target, supported_formats,
        };
        let ir = unit_cube().unwrap();
        let session = |encoded_triangles| {
            let mut inventory = Inventory::new("cube", Format::F3d, Some(10.));
            let assembly = assembly::Assembly::resolve(&ir).unwrap();
            let model = active(&ir, assembly, 0, &mut inventory).unwrap();
            inventory.targets = supported_formats()
                .iter()
                .find(|c| c.source == Format::F3d)
                .unwrap()
                .targets;
            Session {
                inventory,
                model: Model::Fusion(Box::new(model)),
                limits: Limits {
                    encoded_triangles,
                    ..Limits::default()
                },
            }
        };
        for (limit, admitted) in [(12, true), (11, false)] {
            let session = session(limit);
            let selected = session.select(Selection::Whole).unwrap();
            let plan = session.plan(selected, Target::Step, Policy::Standard);
            match plan {
                Ok(_) => assert!(admitted),
                Err(error) => assert_eq!((error, admitted), (Refusal::LimitExceeded, false)),
            }
        }
    }

    #[test]
    fn loose_wires_do_not_change_the_next_solids_selection_id() {
        let mut ir = unit_cube().unwrap();
        let mut wire = ir.geometry.bodies[0].clone();
        wire.id = "synthetic:cube:body#2".try_into().unwrap();
        wire.kind = BodyKind::Wire;
        ir.model.product_definitions[0]
            .bodies
            .insert(0, wire.id.clone());
        ir.geometry.bodies.push(wire);
        let mut inv = Inventory::new("mixed", Format::F3d, Some(10.));
        let assembly = assembly::Assembly::resolve(&ir).unwrap();
        let model = active(&ir, assembly, 0, &mut inv).unwrap();
        assert!(model.definition("body-1").is_none());
        assert!(
            inv.items[0]
                .missing
                .as_ref()
                .unwrap()
                .contains("loose edges")
        );
        assert_eq!(
            model.definition("body-2").unwrap().0.boundary().faces.len(),
            6
        );
        assert_eq!(inv.definitions.incomplete, 1);
    }

    #[test]
    fn a_rollback_with_no_active_instances_refuses_the_saved_cube() {
        let ir = unit_cube().unwrap();
        let mut inv = Inventory::new("rolled", Format::F3d, Some(10.));
        let error = active(&ir, assembly::Assembly::default(), 2, &mut inv).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no active solid (2 rolled-back timeline steps)")
        );
        assert_eq!(inv.transfers[0].reason, "rolled_back_steps");
    }

    #[test]
    fn spline_notice_excludes_unresolved_geometry() {
        let code = "geometry.solved-record-untyped";
        let message = "2 solved-record application/refinement record(s) were not transferred: cached-procedural-surface-untyped=2";
        assert!(Loss::is_spline_history(code, message));
        assert!(!Loss::is_spline_history(
            code,
            &format!("{message}, other=1")
        ));
        assert!(!Loss::is_spline_history(code, &message.replace("=2", "=1")));
    }

    #[test]
    fn resolved_poses_are_distinct_from_dropped_occurrences() {
        for code in [
            "xref.placement-current-pose",
            "xref.placement-superseded",
            "assembly.occurrence-visibility-native",
            "xref.contained-pose",
            "xref.owned-pose",
            "feature.thread-detail-native",
            "feature.profile-region-hole-inferred",
            "history.future-step-omitted",
            "appearance.body-opacity-native",
            "design.sketch-derivation-source-assumed",
            "sketch.unhandled-constraint",
            "work-plane.offset-native",
            "geometry.nurbs-surface-carrier",
        ] {
            assert_eq!(Loss::from_code(code), Loss::Notice, "{code}");
        }
        for code in [
            "assembly.local-occurrence-unplaced",
            "assembly.local-occurrence-current-pose-ambiguous",
            "assembly.local-occurrence-path-pose-disagrees",
            "assembly.local-occurrence-path-pose-unresolved",
            "assembly.operation-table-pose-disagrees",
            "assembly.operation-table-pose-native",
            "geometry.unknown-surface",
            "topology.unknown-shell",
            "design.unknown-reference",
            "mesh.unknown-error",
            "unknown.diagnostic",
            "assembly.component-insert-order-unknown",
            "xref.placement-identity-assumed",
        ] {
            assert_eq!(Loss::from_code(code), Loss::MissingPlacement, "{code}");
        }
        for code in [
            "xref.member-missing",
            "xref.member-undecoded",
            "assembly.components-external",
        ] {
            assert_eq!(Loss::from_code(code), Loss::MissingMember, "{code}");
        }
        assert!(Loss::is_harmless_operation_table(
            "assembly.operation-table-pose-native",
            "2 operation table(s) have no unique admitted direct occurrence frame; they stay native",
        ));
        assert!(!Loss::is_harmless_operation_table(
            "assembly.operation-table-pose-native",
            "occurrence 1: the component-path record of its containing chain states another pose than its operation table and takes precedence",
        ));
        assert_eq!(
            Loss::from_code("geometry.brep-blob-undecoded"),
            Loss::MissingBody
        );
    }
}
