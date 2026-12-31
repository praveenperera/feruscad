#![cfg(any(feature = "fusion", feature = "inventor"))]

use CadirTranslationMode::{AllowLossy, Strict};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
use cadmpeg_ir::{
    CadIr, ExternalDocument, NativeUnknownRecord, ProductDefinition, ProductDefinitionKind,
    ReadOptions, Storage,
    design::{
        evaluation::{Evaluation, EvaluationStatus, StateBase, StateContent, StateDelta},
        feature::FeatureOperation,
        ids::EvaluationId,
        refs::{Evaluated, Position, StateRef},
        scope::OccurrenceDesign,
    },
    ids::{OccurrenceId, ProductDefinitionId, UnknownId},
    tessellation::{Meshed, Tessellation, TessellationId, TessellationMesh},
    transform::Transform,
    validate::validate_neutral,
};
use feruscad_exchange::{Outcome, cadir::*};
use feruscad_files::parametric::*;
use feruscad_kernel::{Affine, FaceName, Placement, v2, v3};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn circle(radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("Center"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("Center"),
            x: Formula::mm(0.),
            y: Formula::mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("Center"),
            radius,
        },
        vec![],
    )
    .unwrap()
}

fn disk(name: &str, height: Formula) -> PlannedPart {
    PlannedPart::single(
        key(name),
        FirstFeature {
            name: key("Pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: circle(Formula::mm(12.)),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn plate() -> ModelParts {
    let parameters = Parameters::new(vec![
        (key("Gauge"), Formula::mm(3.)),
        (key("Thickness"), Formula::parameter(key("Gauge")) * 2.),
        (key("Bore"), Formula::mm(2.)),
        (key("Tilt"), Formula::degrees(45.)),
        (key("Load"), Formula::value("2kg".parse().unwrap())),
        (key("Duration"), Formula::value("3s".parse().unwrap())),
        (
            key("Speed"),
            Formula::of(&key("Gauge")) / Formula::of(&key("Duration")),
        ),
    ])
    .unwrap();
    let mut part = disk("Plate", Formula::parameter(key("Thickness")));
    part.single_body_mut().unwrap().then.push(PlannedFeature {
        name: key("Drill"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("Pad").end()),
            sketch: circle(Formula::parameter(key("Bore"))),
            depth: Depth::Drill {
                depth: None,
                head: PlannedDrillHead::Plain,
            },
        },
    });
    ModelParts {
        parameters,
        parts: vec![part],
        ..Default::default()
    }
}

#[test]
fn drilled_plate_retains_exact_geometry_and_equations() {
    let model = ParametricModel::new(key("Fixture"), plate()).unwrap();
    let built = model.rebuild().unwrap();
    let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
    assert!(validate_neutral(&export.ir).unwrap().is_ok());
    assert!(
        export
            .transfers
            .iter()
            .any(|t| t.item.ends_with("/Drill") && t.outcome == Outcome::Unsupported)
    );
    assert!(
        export
            .transfers
            .iter()
            .any(|t| t.property == "geometry" && t.outcome == Outcome::Preserved)
    );
    let (ir, notes, _) = CadIr::read(export.json.as_bytes(), &ReadOptions::default())
        .unwrap()
        .without_sidecar();
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(export.json, ir.to_canonical_json().unwrap());
    let recovered = import_parametric_from_cadir(&ir, AllowLossy).unwrap().model;
    let rebuilt = recovered.rebuild().unwrap();
    let a = built.part(&key("Plate")).unwrap();
    let b = rebuilt.part(&key("Plate")).unwrap();
    assert_eq!(b.single_body().unwrap().name, key("Plate"));
    assert!(a.bounds().low.distance_to(b.bounds().low) < 0.02);
    assert!(a.bounds().high.distance_to(b.bounds().high) < 0.02);
    assert!((a.volume() - b.volume()).abs() < a.volume() * 0.004);
    for (name, _) in model.parameters().formulas() {
        let before = model.parameters().value(name).unwrap();
        let after = recovered.parameters().value(name).unwrap();
        assert_eq!(after.dimension, before.dimension);
        assert!((before.value - after.value).abs() < 1e-9);
    }
    let edited = recovered
        .with_parameter(&key("Gauge"), Formula::mm(4.))
        .unwrap();
    assert_eq!(
        edited.parameters().value(&key("Thickness")).unwrap().value,
        8.
    );
}

fn assembly() -> ParametricModel {
    let place = Placement::new(Affine::turn_z(90.))
        .unwrap()
        .then(Placement::shift(v3(3., 4., 5.)).unwrap());
    ParametricModel::new(
        key("Stack"),
        ModelParts {
            parts: vec![
                disk("Lower", Formula::mm(5.)),
                disk("Upper", Formula::mm(3.)),
            ],
            occurrences: vec![
                Occurrence {
                    name: key("Base"),
                    part: key("Lower"),
                    place: Placement::STILL,
                    is_held: true,
                },
                Occurrence {
                    name: key("Cap"),
                    part: key("Upper"),
                    place,
                    is_held: false,
                },
            ],
            mates: vec![PlannedMate {
                name: key("Seat"),
                stays: OccurrenceFace {
                    of: key("Base"),
                    face: FaceName::feature("Pad").end(),
                },
                moves: OccurrenceFace {
                    of: key("Cap"),
                    face: FaceName::feature("Pad").start(),
                },
                rule: PlannedMateRule::Coincident,
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn placed_assembly_retains_joint_and_rotation() {
    let model = assembly();
    let built = model.rebuild().unwrap();
    let export = export_parametric_to_cadir(&model, &built, Strict).unwrap();
    assert_eq!(export.ir.model.product_definitions.len(), 3);
    assert_eq!(export.ir.model.occurrences.len(), 2);
    assert!(
        export
            .ir
            .design
            .features
            .iter()
            .any(|f| matches!(f.definition.operation, FeatureOperation::Joint(_)))
    );
    let recovered = import_parametric_from_cadir_json(&export.json, Strict).unwrap();
    assert_eq!(recovered.model.mates(), model.mates());
    assert_eq!(recovered.model.parts().len(), 2);
    for o in recovered.model.occurrences() {
        assert_eq!(Some(o.place), built.place(&o.name));
    }
}

#[test]
fn strict_refuses_the_entire_intent_ledger() {
    let mut parts = plate();
    let part = &mut parts.parts[0];
    part.print = Some(PlannedTransform::Translate([
        Formula::mm(0.),
        Formula::mm(0.),
        Formula::mm(1.),
    ]));
    part.print_settings = Some(PlannedPrintSettings {
        walls: Some(Formula::number(3.)),
        ..Default::default()
    });
    part.manufacturing.plate = Some(2);
    part.manufacturing.auto_supports = true;
    parts.outputs.push(PlannedOutput {
        name: key("Drawing"),
        format: OutputFormat::FreeCad,
    });
    parts.requirements.push(PlannedRequirement {
        name: key("Minimum"),
        purpose: Purpose::Functional,
        reason: "Provide bearing area".into(),
        check: Check::Formula {
            left: Formula::parameter(key("Thickness")),
            limit: Limit::AtLeast,
            right: Formula::mm(2.),
        },
    });
    let model = ParametricModel::new(key("Print"), parts).unwrap();
    let built = model.rebuild().unwrap();
    let CadirTranslationError::StrictLossRefused { losses } =
        export_parametric_to_cadir(&model, &built, Strict).unwrap_err()
    else {
        panic!("expected loss refusal")
    };
    let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
    assert_eq!(
        serde_json::to_value(&losses).unwrap(),
        serde_json::to_value(partition_losses(&export.transfers)).unwrap()
    );
    for property in [
        "print_orientation",
        "print_settings",
        "requirement",
        "verdict",
        "output",
        "sketch",
        "feature",
        "editability",
    ] {
        assert!(losses.iter().any(|t| t.property == property), "{property}");
    }
    assert_eq!(
        losses
            .iter()
            .filter(|t| t.property == "manufacturing")
            .count(),
        2
    );
}

#[test]
fn unknown_native_record_retains_its_identity_in_both_modes() {
    let model = assembly();
    let mut ir = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy)
        .unwrap()
        .ir;
    let arena = DecodeArena::new();
    let (ctx, _) =
        DecodeContext::from_root_bytes(b"synthetic", &arena, &DecodePolicy::default()).unwrap();
    let item = "synthetic:model:unknown#fixture";
    ir.set_native_unknowns(
        &ctx,
        "synthetic",
        &[NativeUnknownRecord {
            id: UnknownId::mint(item).unwrap(),
            links: vec![],
        }],
    )
    .unwrap();
    ir.finalize();
    let CadirTranslationError::StrictLossRefused { losses } =
        import_parametric_from_cadir(&ir, Strict).unwrap_err()
    else {
        panic!("expected unknown record refusal")
    };
    let recovered = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    for ledger in [&losses, &recovered.transfers] {
        assert!(ledger.iter().any(|t| t.item == item
            && t.reason == "unknown_record_unsupported"
            && t.outcome == Outcome::Unsupported));
    }
    assert_eq!(recovered.model.parts().len(), 2);
    assert_eq!(recovered.model.occurrences().len(), 2);
    assert!(matches!(
        import_parametric_from_cadir_json("{", AllowLossy),
        Err(CadirTranslationError::Decode(_))
    ));
}

#[test]
fn editable_pad_rebuilds_after_import_and_invalid_product_is_refused() {
    let model = ParametricModel::new(
        key("Driver"),
        ModelParts {
            parameters: Parameters::new(vec![(key("Height"), Formula::mm(4.))]).unwrap(),
            parts: vec![disk("Puck", Formula::parameter(key("Height")))],
            ..Default::default()
        },
    )
    .unwrap();
    let mut export = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict).unwrap();
    let recovered = import_parametric_from_cadir(&export.ir, Strict)
        .unwrap()
        .model;
    let edited = recovered
        .with_parameter(&key("Height"), Formula::mm(8.))
        .unwrap();
    let height = edited
        .rebuild()
        .unwrap()
        .part(&key("Puck"))
        .unwrap()
        .bounds()
        .size()
        .z;
    assert!((height - 8.).abs() < 1e-8);
    export.ir.model.product_definitions[0].bodies.clear();
    assert!(matches!(
        import_parametric_from_cadir(&export.ir, AllowLossy),
        Err(CadirTranslationError::Validation(_))
    ));
}

fn refused(ir: &CadIr, reason: &str) {
    let CadirTranslationError::StrictLossRefused { losses } =
        import_parametric_from_cadir(ir, Strict).unwrap_err()
    else {
        panic!("expected strict refusal for {reason}")
    };
    assert!(losses.iter().any(|t| t.reason == reason), "{losses:?}");
}

fn product(name: &str) -> ProductDefinition {
    let id = ProductDefinitionId::mint(format!("fixture:model:product#{name}")).unwrap();
    let mut p = ProductDefinition::new(id, Storage::Embedded);
    p.source_name = Some(name.into());
    p
}

fn tetrahedron(owner: &ProductDefinition) -> Tessellation {
    let id = TessellationId::mint("fixture:mesh:tessellation#tetrahedron").unwrap();
    Tessellation::new(
        id,
        TessellationMesh::List {
            vertices: vec![
                [0., 0., 0.].into(),
                [1., 0., 0.].into(),
                [0., 1., 0.].into(),
                [0., 0., 1.].into(),
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        },
        vec![],
    )
    .unwrap()
    .with_of(Meshed::definition(owner.id.clone()))
}

fn instance(
    ir: &mut CadIr,
    owner: &mut ProductDefinition,
    child: &ProductDefinition,
    name: &str,
    rows: [[f64; 4]; 3],
) {
    let id = OccurrenceId::mint(format!("fixture:model:occurrence#{name}")).unwrap();
    let mut occurrence = cadmpeg_ir::Occurrence::new(
        id.clone(),
        child.id.clone(),
        Some(Transform::affine(rows).unwrap()),
    );
    occurrence.name = Some(name.into());
    owner.occurrences.push(id.clone());
    ir.scope_entry(&owner.id)
        .occurrences
        .insert(id, OccurrenceDesign::grounded());
    ir.model.occurrences.push(occurrence);
}

fn shift(x: f64) -> [[f64; 4]; 3] {
    [[1., 0., 0., x], [0., 1., 0., 0.], [0., 0., 1., 0.]]
}

#[test]
fn repeated_subassemblies_compose_rotation_and_translation_per_path() {
    let mut ir = CadIr::empty();
    let mut root = ProductDefinition::root(product("Root").id, ExternalDocument::default());
    let mut group = product("Module");
    let leaf = product("Peg");
    ir.model.tessellations.push(tetrahedron(&leaf));
    instance(&mut ir, &mut group, &leaf, "Pin", shift(3.));
    instance(&mut ir, &mut root, &group, "Left", shift(7.));
    instance(
        &mut ir,
        &mut root,
        &group,
        "Right",
        [[0., -1., 0., 20.], [1., 0., 0., 4.], [0., 0., 1., 0.]],
    );
    ir.model.product_definitions.extend([root, group, leaf]);
    ir.finalize();
    refused(&ir, "nested_assembly_flattened");
    let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    let model = imported.model;
    let built = model.rebuild().unwrap();
    let [left, right] = model.occurrences() else {
        panic!("expected two pins")
    };
    assert_ne!(left.name, right.name);
    let mut positions = model
        .occurrences()
        .iter()
        .map(|o| built.place(&o.name).unwrap().point(v3(0., 0., 0.)))
        .collect::<Vec<_>>();
    positions.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(positions, [v3(10., 0., 0.), v3(20., 7., 0.)]);
    assert!(
        imported
            .transfers
            .iter()
            .all(|t| t.reason != "rigid_placement")
    );
}

fn puck() -> CadIr {
    let model = ParametricModel::new(
        key("Fixture"),
        ModelParts {
            parts: vec![disk("Puck", Formula::mm(4.))],
            ..Default::default()
        },
    )
    .unwrap();
    export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy)
        .unwrap()
        .ir
}

#[test]
fn root_body_and_child_mesh_are_both_placed() {
    let mut ir = puck();
    let mut root = ir.model.product_definitions.pop().unwrap();
    root.kind = Some(ProductDefinitionKind::Assembly);
    let leaf = product("Peg");
    ir.model.tessellations.push(tetrahedron(&leaf));
    instance(&mut ir, &mut root, &leaf, "Pin", shift(30.));
    ir.scope_entry(&root.id).occurrences.clear();
    ir.model.product_definitions.extend([root, leaf]);
    ir.finalize();
    let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    let built = imported.model.rebuild().unwrap();
    assert!(
        imported
            .transfers
            .iter()
            .any(|t| t.reason == "grounding_unknown")
    );
    assert_eq!(built.placed().len(), 2);
    assert_eq!(built.place(&key("Puck")), Some(Placement::STILL));
    assert!(built.solid(&key("Puck")).unwrap().unwrap().volume() > 1.);
    let pin = built.solid(&key("Pin")).unwrap().unwrap();
    assert_eq!(pin.bounds().low.x, 30.);
    assert!((pin.volume() - 1. / 6.).abs() < 1e-9);
    assert!(
        imported
            .transfers
            .iter()
            .any(|t| t.reason == "tessellated_solid")
    );
}

#[test]
fn partial_document_does_not_promote_a_stale_mesh() {
    let mut ir = puck();
    ir.omitted_mut()
        .insert(cadmpeg_core::decode::Product::StoredStates);
    refused(&ir, "document_omission");
    *ir.omitted_mut() = Default::default();
    let root = &mut ir.model.product_definitions[0];
    root.unstated = Some(cadmpeg_ir::topology::Unstated::Members);
    let mut mesh = tetrahedron(root);
    let of = Evaluated::State(Position::Start(ir.design.containers[0].id().clone()));
    mesh.state = Some(StateRef {
        configuration: None,
        of: of.clone(),
    });
    ir.design.evaluations.push(Evaluation {
        id: EvaluationId::mint("fixture:design:evaluation#earlier").unwrap(),
        scope: root.id.clone(),
        configuration: None,
        of,
        status: EvaluationStatus::Stale,
        content: Some(StateContent {
            base: StateBase::Empty,
            delta: StateDelta::default(),
        }),
        native_ref: None,
    });
    ir.model.tessellations.push(mesh);
    ir.finalize();
    refused(&ir, "incomplete_product");
    refused(&ir, "non_current_mesh");
    let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    assert_eq!(imported.model.parts()[0].body_count(), 1);
    assert!(
        !imported
            .transfers
            .iter()
            .any(|t| t.reason == "tessellated_solid")
    );
}

#[test]
fn invalid_placements_and_external_prototypes_do_not_appear_at_the_origin() {
    let mut ir = puck();
    let mut root = ir.model.product_definitions.pop().unwrap();
    let leaf = product("Peg");
    ir.model.tessellations.push(tetrahedron(&leaf));
    let mut scaled = shift(3.);
    scaled[0][0] = 2.;
    instance(&mut ir, &mut root, &leaf, "Scaled", scaled);
    let mut external = product("Linked");
    external.storage = Storage::External(ExternalDocument::path("fixture.step"));
    instance(&mut ir, &mut root, &external, "Link", shift(9.));
    let mut orphan = product("Detached");
    instance(&mut ir, &mut orphan, &leaf, "Other", shift(2.));
    ir.model
        .product_definitions
        .extend([root, leaf, external, orphan]);
    ir.finalize();
    let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    assert_eq!(imported.model.rebuild().unwrap().placed().len(), 1);
    for reason in [
        "non_rigid_occurrence",
        "external_document_unresolved",
        "unreachable_product",
    ] {
        assert!(
            imported.transfers.iter().any(|t| t.reason == reason),
            "{reason}"
        );
    }
}

#[test]
fn inconsistent_formulas_keep_the_stored_quantity() {
    use cadmpeg_ir::design::{
        parameter::ParameterValue,
        units::{Quantity, UnitSymbol, ValueKind},
    };
    let model = ParametricModel::new(key("Fixture"), plate()).unwrap();
    let mut ir = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy)
        .unwrap()
        .ir;
    for dimension_mismatch in [false, true] {
        let p = ir
            .design
            .parameters
            .iter_mut()
            .find(|p| p.name.as_ref().unwrap().as_str() == "Thickness")
            .unwrap();
        p.value = Some(ParameterValue::Number(
            cadmpeg_ir::scalar::FiniteReal::new(9.).unwrap(),
        ));
        if dimension_mismatch {
            p.kind = Some(ValueKind::Quantity(Quantity::ANGLE));
            p.unit = Some(UnitSymbol::Deg.into());
        }
        refused(&ir, "parameter_formula_mismatch");
        let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
        let edited = imported
            .model
            .with_parameter(&key("Gauge"), Formula::mm(5.))
            .unwrap();
        let after = edited.parameters().value(&key("Thickness")).unwrap();
        let expected = if dimension_mismatch {
            Formula::degrees(9_f64.to_degrees())
        } else {
            Formula::mm(9.)
        };
        let expected = edited.parameters().value_of(&expected).unwrap();
        assert_eq!(after.dimension, expected.dimension);
        assert!((after.value - expected.value).abs() < 1e-9);
    }
}

#[test]
fn separate_lumps_fall_back_to_one_closed_mesh_and_retain_source_losses() {
    use feruscad_kernel::{BoxPosition, block};
    let cube = |x| block(v3(2., 2., 2.), BoxPosition::Corner(v3(x, 0., 0.))).unwrap();
    let solid = cube(0.).union(&cube(5.)).unwrap();
    let part = PlannedPart::single(
        key("Pair"),
        FirstFeature {
            name: key("Imported"),
            work: FirstWork::Imported(std::sync::Arc::new(solid)),
        },
        vec![],
    );
    let model = ParametricModel::new(
        key("Fixture"),
        ModelParts {
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap();
    let built = model.rebuild().unwrap();
    let CadirTranslationError::StrictLossRefused { losses } =
        export_parametric_to_cadir(&model, &built, Strict).unwrap_err()
    else {
        panic!("expected mesh refusal")
    };
    assert!(
        losses
            .iter()
            .any(|t| t.reason == "tessellated_fallback" && t.outcome == Outcome::Approximated)
    );
    let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
    assert!(validate_neutral(&export.ir).unwrap().is_ok());
    assert!(export.ir.geometry.bodies.is_empty());
    assert_eq!(export.ir.model.tessellations.len(), 1);
    assert_eq!(
        export
            .transfers
            .iter()
            .filter(|t| t.reason == "source_model_loss")
            .count(),
        model.transfers().len()
    );
    let imported = import_parametric_from_cadir_json(&export.json, AllowLossy).unwrap();
    assert!(
        (imported
            .model
            .rebuild()
            .unwrap()
            .part(&key("Pair"))
            .unwrap()
            .volume()
            - 16.)
            .abs()
            < 1e-8
    );
}

#[test]
fn partial_scope_and_document_settings_are_explicit_losses() {
    let mut ir = puck();
    ir.fragment = true;
    ir.set_scope(cadmpeg_core::decode::ContentScope::design());
    ir.up_axis = Some(cadmpeg_ir::up_axis::UpAxis::Y);
    ir.tolerances = cadmpeg_ir::units::Tolerances::new(0.001, 0.0001).unwrap();
    for reason in [
        "partial_document",
        "partial_content_scope",
        "document_up_axis_unsupported",
        "document_tolerances_unsupported",
    ] {
        refused(&ir, reason);
    }
}
