use crate::{Origin, Outcome, Transfer};
use cadmpeg_ir::{CadIr, schema::ArenaRecord};
use feruscad_files::parametric as p;

/// Transfers that prevent a faithful round trip.
pub fn partition_losses(transfers: &[Transfer]) -> Vec<Transfer> {
    transfers
        .iter()
        .filter(|t| match t.outcome {
            Outcome::Preserved | Outcome::Translated => false,
            Outcome::Unsupported
            | Outcome::Missing
            | Outcome::Invalidated
            | Outcome::Fixed
            | Outcome::Approximated => true,
        })
        .cloned()
        .collect()
}

pub(super) fn record(
    item: impl ToString,
    property: &'static str,
    origin: Origin,
    outcome: Outcome,
    reason: &'static str,
) -> Transfer {
    Transfer {
        item: item.to_string(),
        property,
        origin,
        outcome,
        reason,
        consequence: None,
        remedy: None,
    }
}
pub(super) fn unsupported(
    item: impl ToString,
    property: &'static str,
    reason: &'static str,
) -> Transfer {
    record(
        item,
        property,
        Origin::Imported,
        Outcome::Unsupported,
        reason,
    )
}
pub(super) fn omit(item: impl ToString, property: &'static str, reason: &'static str) -> Transfer {
    record(
        item,
        property,
        Origin::Authored,
        Outcome::Unsupported,
        reason,
    )
}
pub(super) fn origin(o: p::Origin) -> Origin {
    match o {
        p::Origin::Authored => Origin::Authored,
        p::Origin::Imported => Origin::Imported,
        p::Origin::Inferred => Origin::Inferred,
        p::Origin::Generated => Origin::Generated,
    }
}

pub(super) fn intent(model: &p::ParametricModel, rebuilt: &p::Rebuilt, out: &mut Vec<Transfer>) {
    for (r, status) in model.requirements() {
        out.push(omit(&r.name, "requirement", "requirement_unsupported"));
        let current = rebuilt.model().status(&r.name).unwrap_or(status);
        for verdict in std::iter::once(status).chain((current != status).then_some(current)) {
            let source = match verdict {
                p::Status::Declared | p::Status::Unchecked => continue,
                p::Status::Claimed { .. }
                | p::Status::Failed {
                    by: p::Checker::Outside(_),
                    ..
                }
                | p::Status::Invalidated {
                    by: p::Checker::Outside(_),
                    ..
                } => Origin::Imported,
                _ => Origin::Generated,
            };
            let outcome = if matches!(verdict, p::Status::Invalidated { .. }) {
                Outcome::Invalidated
            } else {
                Outcome::Unsupported
            };
            out.push(record(
                &r.name,
                "verdict",
                source,
                outcome,
                "verification_verdict_unsupported",
            ));
        }
    }
    for output in model.outputs() {
        out.push(omit(&output.name, "output", "output_unsupported"));
    }
    for part in model.parts() {
        let name = &part.name;
        if part.reference {
            out.push(omit(name, "reference", "reference_role_unsupported"));
        }
        if part.place.is_some() {
            out.push(omit(name, "placement", "placement_formula_unsupported"));
        }
        if part.print.is_some() {
            out.push(omit(
                name,
                "print_orientation",
                "print_orientation_unsupported",
            ));
        }
        if let Some(settings) = &part.print_settings {
            out.push(omit(name, "print_settings", "print_settings_unsupported"));
            for (present, field) in [
                (settings.supports.is_some(), "supports"),
                (settings.pieces.is_some(), "pieces"),
                (settings.brim.is_some(), "brim"),
                (settings.first_layer_relief.is_some(), "first_layer_relief"),
                (settings.walls.is_some(), "walls"),
                (settings.infill.is_some(), "infill"),
            ] {
                if present {
                    out.push(omit(
                        format!("{name}/{field}"),
                        "print_setting",
                        "print_setting_unsupported",
                    ));
                }
            }
        }
        for (arm, _) in part.other_arms() {
            out.push(omit(
                format!("{name}/{arm}"),
                "choice",
                "alternate_part_unsupported",
            ));
        }
        let m = &part.manufacturing;
        for body in m.filaments.keys() {
            out.push(omit(
                format!("{name}/{body}"),
                "manufacturing",
                "filament_unsupported",
            ));
        }
        for (present, rule) in [
            (m.least_width.is_some(), "least_width"),
            (m.auto_supports, "auto_supports"),
            (m.auto_brim, "auto_brim"),
            (m.brim.is_some(), "brim"),
            (m.plate.is_some(), "plate"),
            (m.spot.is_some(), "spot"),
            (m.most_overhang.is_some(), "most_overhang"),
            (m.least_contact.is_some(), "least_contact"),
            (m.most_reach.is_some(), "most_reach"),
            (m.body_gap.is_some(), "body_gap"),
            (m.auto_relief, "auto_relief"),
        ] {
            if present {
                out.push(omit(
                    format!("{name}/{rule}"),
                    "manufacturing",
                    "manufacturing_rule_unsupported",
                ));
            }
        }
    }
    let params = model.parameters();
    if params.printer().is_some() {
        out.push(omit(model.name(), "printer", "printer_unsupported"));
    }
    for (key, _, _) in params.choices() {
        out.push(omit(key, "choice", "choice_unsupported"));
    }
    for (key, _) in params.contents() {
        out.push(omit(key, "content", "content_unsupported"));
    }
    for (key, _) in params.drawn_rules() {
        out.push(omit(key, "drawing", "drawing_rule_unsupported"));
    }
}

pub(super) fn other_arenas(ir: &CadIr, out: &mut Vec<Transfer>) {
    macro_rules! omitted {
        ($home:ident, $($field:ident),+ $(,)?) => {
            $(
                for row in &ir.$home.$field {
                    out.push(unsupported(
                        row.record_identity(),
                        stringify!($field),
                        concat!("cadir_", stringify!($field), "_unsupported"),
                    ));
                }
            )+
        };
    }
    omitted!(geometry, subds, procedural_surfaces, procedural_curves);
    omitted!(
        model,
        assets,
        drawings,
        appearances,
        appearance_bindings,
        attributes,
        pmi,
        presentation_layers,
        physical_materials,
        mass_properties,
        rigid_bodies,
        colliders,
        articulations,
        physics_scenes,
        solver_settings,
        declared_measures,
        point_clouds
    );
    omitted!(
        design,
        sketches,
        sketch_entities,
        sketch_constraints,
        spatial_sketches,
        spatial_sketch_entities,
        spatial_sketch_constraints,
        spreadsheets,
        sheet_metal_rules,
        programs,
        configurations,
        arrangements,
        publications,
        evaluations
    );
    omitted!(
        process, setups, operations, features, groups, tools, presets, machines, programs,
        parameters, toolpaths, states
    );
    for scope in &ir.design.scopes {
        for (i, state) in scope.current.iter().enumerate() {
            let item = format!("{}/state{i}", scope.definition.as_str());
            if state.status != cadmpeg_ir::design::evaluation::EvaluationStatus::Current {
                out.push(Transfer::imported(
                    &item,
                    "evaluation",
                    Outcome::Invalidated,
                    "evaluation_not_current",
                ));
            }
            for path in state.poses.keys() {
                out.push(unsupported(
                    format!("{item}/{path:?}"),
                    "pose",
                    "state_pose_unsupported",
                ));
            }
        }
        if scope.unstated.is_some() {
            out.push(Transfer::imported(
                scope.definition.as_str(),
                "scope",
                Outcome::Missing,
                "incomplete_scope",
            ));
        }
    }
    for face in &ir.geometry.faces {
        if face.color.is_some() {
            out.push(unsupported(
                face.id.as_str(),
                "appearance",
                "face_color_unsupported",
            ));
        }
        if face.name.as_deref().is_some_and(|s| !s.is_empty()) {
            out.push(unsupported(
                face.id.as_str(),
                "name",
                "face_name_unsupported",
            ));
        }
    }
    for entity in ir.design.names.entries().keys() {
        out.push(unsupported(
            entity.id(),
            "name",
            "topology_name_unsupported",
        ));
    }
    for (format, ns) in ir.native.iter_any() {
        out.push(unsupported(
            format,
            "native",
            "native_namespace_unsupported",
        ));
        for (arena, records) in ns.arenas() {
            for row in records {
                out.push(if arena.as_str() == "unknowns" {
                    unsupported(row.id(), "unknown", "unknown_record_unsupported")
                } else {
                    unsupported(row.id(), "native", "native_record_unsupported")
                });
            }
        }
    }
}

pub(super) fn history(body: &p::PlannedBody, item: &str, out: &mut Vec<Transfer>) {
    for member in body.members() {
        let name = format!("{item}/{}", member.name);
        let source = origin(member.origin);
        let fixed = source == Origin::Imported;
        out.push(record(
            &name,
            "feature",
            source,
            if fixed {
                Outcome::Preserved
            } else {
                Outcome::Unsupported
            },
            if fixed {
                "imported_solid"
            } else {
                "feature_history_unsupported"
            },
        ));
        if let Some(sketch) = member.sketch {
            out.push(record(
                &name,
                "sketch",
                source,
                Outcome::Unsupported,
                "sketch_unsupported",
            ));
            for (i, _) in sketch.rules().iter().enumerate() {
                out.push(record(
                    format!("{name}/{i}"),
                    "constraint",
                    source,
                    Outcome::Unsupported,
                    "sketch_constraint_unsupported",
                ));
            }
        }
    }
    if let p::FirstWork::Shape(shape) = &body.first.work {
        match shape {
            p::PlannedShape::Loft { sections } => {
                for (i, section) in sections.iter().enumerate().skip(1) {
                    extra_sketch(item, i, &section.sketch, out);
                }
            }
            p::PlannedShape::Advanced(shape) => {
                if let p::PlannedAdvancedShape::SweepBetween { stops, .. } = shape.as_ref() {
                    for (i, (_, sketch)) in stops.iter().enumerate().skip(1) {
                        extra_sketch(item, i, sketch, out);
                    }
                }
            }
            _ => {}
        }
    }
    if !matches!(body.first.work, p::FirstWork::Imported(_)) || !body.then.is_empty() {
        out.push(record(
            item,
            "editability",
            origin(body.first.origin()),
            Outcome::Fixed,
            "editable_history_fixed",
        ));
    }
}

fn extra_sketch(item: &str, i: usize, sketch: &p::PlannedSketch, out: &mut Vec<Transfer>) {
    let name = format!("{item}/section{i}");
    out.push(omit(&name, "sketch", "sketch_unsupported"));
    for j in 0..sketch.rules().len() {
        out.push(omit(
            format!("{name}/{j}"),
            "constraint",
            "sketch_constraint_unsupported",
        ));
    }
}
