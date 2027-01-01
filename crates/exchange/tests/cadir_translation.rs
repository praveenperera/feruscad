//! Round trips and loss reports between parametric models and CADIR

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
fn nested_export_keeps_world_poses_and_reports_each_lost_relationship() {
    let shift = |x| Placement::shift(v3(x, 0., 0.)).unwrap();
    let child = |name, x| NestedOccurrence {
        name: key(name),
        target: OccurrenceTarget::Part(key("Puck")),
        place: PlannedPlacement::Static(shift(x)),
    };
    let pair = Subassembly {
        name: key("Pair"),
        occurrences: vec![child("Left", 0.), child("Right", 32.)],
        mates: vec![],
        couplings: vec![PlannedCoupling {
            name: key("Lock"),
            rule: CouplingRule::RigidGroup {
                members: vec!["Left".parse().unwrap(), "Right".parse().unwrap()],
            },
        }],
    };
    let plan = AssemblyPlan {
        subassemblies: vec![pair],
        occurrences: vec![NestedOccurrence {
            name: key("Row"),
            target: OccurrenceTarget::Subassembly(key("Pair")),
            place: PlannedPlacement::Static(
                Placement::new(Affine::turn_z(90.))
                    .unwrap()
                    .then(shift(80.)),
            ),
        }],
        couplings: vec![],
    };
    let plain = ParametricModel::new(
        key("Tray"),
        ModelParts {
            parts: vec![disk("Puck", Formula::mm(4.))],
            ..Default::default()
        },
    )
    .unwrap();
    let model = plain.with_assembly(plan).unwrap();
    let built = model.rebuild().unwrap();
    assert!(matches!(
        export_parametric_to_cadir(&plain, &built, AllowLossy),
        Err(CadirTranslationError::Geometry(_))
    ));
    let CadirTranslationError::StrictLossRefused { losses } =
        export_parametric_to_cadir(&model, &built, Strict).unwrap_err()
    else {
        panic!("expected nested intent refusal")
    };
    let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
    assert_eq!(
        serde_json::to_value(&losses).unwrap(),
        serde_json::to_value(partition_losses(&export.transfers)).unwrap()
    );
    for (item, reason) in [
        ("Pair", "subassembly_unsupported"),
        ("Row", "nested_occurrence_unsupported"),
        ("Pair/Left", "nested_occurrence_unsupported"),
        ("Pair/Right", "nested_occurrence_unsupported"),
        ("Pair/Lock", "coupling_unsupported"),
        ("Row/Left", "nested_world_placement"),
        ("Row/Right", "nested_world_placement"),
    ] {
        assert_eq!(
            losses
                .iter()
                .filter(|t| t.item == item && t.reason == reason)
                .count(),
            1,
            "{losses:?}"
        );
    }
    let decoded = import_parametric_from_cadir_json(&export.json, AllowLossy)
        .unwrap()
        .model;
    let rebuilt = decoded.rebuild().unwrap();
    let mut positions = decoded
        .occurrences()
        .iter()
        .map(|o| {
            assert!(o.is_held);
            let pose = rebuilt.place(&o.name).unwrap();
            let base = pose.point(v3(0., 0., 0.));
            assert!((pose.point(v3(1., 0., 0.)) - base).distance_to(v3(0., 1., 0.)) < 1e-9);
            base
        })
        .collect::<Vec<_>>();
    positions.sort_by(|a, b| a.y.total_cmp(&b.y));
    assert_eq!(positions, [v3(80., 0., 0.), v3(80., 32., 0.)]);
}

#[test]
fn unsupported_sketch_relations_and_split_seams_are_explicit() {
    let mut part = disk("Puck", Formula::mm(4.));
    let FirstWork::Pad { sketch, .. } = &mut part.single_body_mut().unwrap().first.work else {
        unreachable!()
    };
    *sketch = PlannedSketch::new(
        vec![
            PlannedPoint {
                name: key("Datum"),
                near: v2(0., 0.),
            },
            PlannedPoint {
                name: key("Center"),
                near: v2(5., 2.),
            },
        ],
        vec![
            PlannedRule::Coordinates {
                point: key("Datum"),
                x: Formula::mm(0.),
                y: Formula::mm(0.),
            },
            PlannedRule::DistanceX {
                a: key("Datum"),
                b: key("Center"),
                offset: Formula::mm(5.),
            },
            PlannedRule::DistanceY {
                a: key("Datum"),
                b: key("Center"),
                offset: Formula::mm(2.),
            },
        ],
        PlannedLoop::Circle {
            center: key("Center"),
            radius: Formula::mm(12.),
        },
        vec![],
    )
    .unwrap();
    let split = PlannedSplit::new(PlannedSeams::Listed(vec![PlannedSeam {
        plane: PlannedPlane::xy_offset(Formula::mm(2.)),
        joint: Picked::always(SeamJoint::Flat),
    }]))
    .unwrap();
    let model = ParametricModel::new(
        key("Fixture"),
        ModelParts {
            parts: vec![part.with_split(split)],
            ..Default::default()
        },
    )
    .unwrap();
    let built = model.rebuild().unwrap();
    let CadirTranslationError::StrictLossRefused { losses } =
        export_parametric_to_cadir(&model, &built, Strict).unwrap_err()
    else {
        panic!("expected rule and seam losses")
    };
    assert_eq!(
        losses
            .iter()
            .filter(|t| t.item == "Puck" && t.reason == "split_seams_unsupported")
            .count(),
        1
    );
    for i in 0..3 {
        assert!(
            losses.iter().any(|t| t.item == format!("Puck/Puck/Pad/{i}")
                && t.reason == "sketch_constraint_unsupported"),
            "{losses:?}"
        );
    }
    let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
    assert!(
        !export
            .transfers
            .iter()
            .any(|t| t.reason == "editable_primitive")
    );
    let recovered = import_parametric_from_cadir_json(&export.json, AllowLossy)
        .unwrap()
        .model;
    let rebuilt = recovered.rebuild().unwrap();
    let bounds = rebuilt.part(&key("Puck")).unwrap().bounds();
    assert!(bounds.low.distance_to(v3(-7., -10., 0.)) < 0.02);
    assert!(bounds.high.distance_to(v3(17., 14., 4.)) < 0.02);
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
    let spare = product("Spare");
    instance(&mut ir, &mut orphan, &spare, "Other", shift(2.));
    ir.model
        .product_definitions
        .extend([root, leaf, external, orphan, spare]);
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
fn parameter_cache_comparison_uses_canonical_quantities() {
    use cadmpeg_ir::{design::parameter::ParameterValue, scalar::FiniteReal};

    let model = ParametricModel::new(
        key("Fixture"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("Density"), Formula::value("7.85g/cm3".parse().unwrap())),
                (key("Zero"), Formula::mm(0.)),
                (key("Width"), Formula::mm(12.)),
            ])
            .unwrap(),
            parts: vec![disk("Puck", Formula::mm(4.))],
            ..Default::default()
        },
    )
    .unwrap();
    let export = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy).unwrap();
    for (name, cache, retained, mismatch) in [
        ("Density", 7.85e-6, 7.85e-9, false),
        ("Density", 7.85e-6 + 1e-15, 7.85e-9, false),
        ("Density", 8.35e-6, 8.35e-9, true),
        ("Zero", f64::EPSILON, 0., false),
        ("Zero", 1e-10, 1e-10, true),
        ("Width", 12.000000001, 12., false),
        ("Width", 12.001, 12.001, true),
    ] {
        let mut ir = export.ir.clone();
        let param = ir
            .design
            .parameters
            .iter_mut()
            .find(|p| p.name.as_ref().unwrap().as_str() == name)
            .unwrap();
        let id = param.id.clone();
        param.value = Some(ParameterValue::Number(FiniteReal::new(cache).unwrap()));
        let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
        let actual = imported.model.parameters().value(&key(name)).unwrap();
        assert_eq!(
            actual.dimension,
            model.parameters().value(&key(name)).unwrap().dimension
        );
        assert!(
            (actual.value - retained).abs() <= 1e-14 * retained.abs(),
            "{name} {actual:?}"
        );
        let reported = |reason| {
            imported
                .transfers
                .iter()
                .any(|t| t.item == id.as_str() && t.reason == reason)
        };
        assert_eq!(reported("parameter_formula_mismatch"), mismatch);
        assert_eq!(reported("cached_parameter_value"), mismatch);
        assert_eq!(reported("formula"), !mismatch);
        if mismatch {
            refused(&ir, "parameter_formula_mismatch");
        }
    }
}

#[test]
fn absent_parameter_cache_keeps_the_equation_and_its_dependents() {
    use cadmpeg_ir::design::units::{Quantity, ValueKind};
    let model = ParametricModel::new(key("Fixture"), plate()).unwrap();
    let mut ir = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy)
        .unwrap()
        .ir;
    let index = ir
        .design
        .parameters
        .iter()
        .position(|p| p.name.as_ref().unwrap().as_str() == "Thickness")
        .unwrap();
    let param = &mut ir.design.parameters[index];
    param.value = None;
    let id = param.id.clone();
    refused(&ir, "parameter_value_unverified");
    let recovered = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
    assert!(recovered.transfers.iter().any(|t| t.item == id.as_str()
        && t.reason == "parameter_value_unverified"
        && t.outcome == Outcome::Missing));
    assert!(!recovered.transfers.iter().any(|t| t.item == id.as_str()
        && matches!(
            t.reason,
            "parameter_formula_mismatch" | "cached_parameter_value"
        )));
    let edited = recovered
        .model
        .with_parameter(&key("Gauge"), Formula::mm(5.))
        .unwrap();
    assert_eq!(
        edited.parameters().value(&key("Thickness")).unwrap().value,
        10.
    );
    ir.design.parameters[index].kind = Some(ValueKind::Quantity(Quantity::ANGLE));
    assert!(matches!(
        import_parametric_from_cadir(&ir, AllowLossy),
        Err(CadirTranslationError::Validation(_))
    ));
}

#[test]
fn missing_driver_cannot_turn_an_unresolved_formula_into_a_verified_value() {
    use cadmpeg_ir::design::parameter::ParameterDefinition;
    let model = ParametricModel::new(key("Fixture"), plate()).unwrap();
    let mut ir = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), AllowLossy)
        .unwrap()
        .ir;
    let gauge = ir
        .design
        .parameters
        .iter_mut()
        .find(|p| p.name.as_ref().unwrap().as_str() == "Gauge")
        .unwrap();
    gauge.definition = ParameterDefinition::Unset;
    gauge.value = None;
    let index = ir
        .design
        .parameters
        .iter()
        .position(|p| p.name.as_ref().unwrap().as_str() == "Thickness")
        .unwrap();
    let id = ir.design.parameters[index].id.clone();
    for has_cache in [true, false] {
        if !has_cache {
            ir.design.parameters[index].value = None;
        }
        refused(&ir, "parameter_unresolved");
        let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
        let reported = |reason| {
            imported
                .transfers
                .iter()
                .any(|t| t.item == id.as_str() && t.reason == reason)
        };
        assert!(reported("parameter_unresolved"));
        assert!(!reported("parameter_value_unverified"));
        assert!(!reported("formula"));
        assert_eq!(reported("cached_parameter_value"), has_cache);
        assert_eq!(reported("parameter_unsupported"), !has_cache);
        assert_eq!(
            imported
                .model
                .parameters()
                .value(&key("Thickness"))
                .ok()
                .map(|v| v.value),
            has_cache.then_some(6.)
        );
    }
}

#[test]
fn default_axis_and_visible_mesh_do_not_lose_display_settings() {
    use cadmpeg_ir::up_axis::UpAxis;
    for (axis, visibility) in [
        (None, None),
        (Some(UpAxis::Z), Some(true)),
        (Some(UpAxis::Y), Some(false)),
    ] {
        let mut ir = CadIr::empty();
        let root = ProductDefinition::root(product("Root").id, ExternalDocument::default());
        let mut mesh = tetrahedron(&root);
        let Meshed::Definition { visible, .. } = &mut mesh.of else {
            unreachable!()
        };
        *visible = visibility;
        ir.model.tessellations.push(mesh);
        ir.model.product_definitions.push(root);
        ir.up_axis = axis;
        ir.finalize();
        let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
        assert_eq!(imported.model.parts().len(), 1);
        for (reason, lost) in [
            ("document_up_axis_unsupported", axis == Some(UpAxis::Y)),
            ("mesh_display_unsupported", visibility == Some(false)),
        ] {
            assert_eq!(imported.transfers.iter().any(|t| t.reason == reason), lost);
            if lost {
                refused(&ir, reason);
            }
        }
    }
}

#[test]
fn unusable_assembly_reports_reader_and_placement_losses_in_both_modes() {
    let mut ir = CadIr::empty();
    let mut root = ProductDefinition::root(product("Root").id, ExternalDocument::default());
    let leaf = product("Peg");
    ir.model.tessellations.push(tetrahedron(&leaf));
    let mut scaled = shift(3.);
    scaled[0][0] = 2.;
    instance(&mut ir, &mut root, &leaf, "Scaled", scaled);
    ir.model.product_definitions.extend([root, leaf]);
    ir.finalize();
    let json = ir.to_canonical_json().unwrap();
    let repeated = json.replacen(
        r#""name": "Scaled""#,
        r#""name": "Scaled", "name": "Scaled""#,
        1,
    );
    assert_ne!(json, repeated);
    for mode in [Strict, AllowLossy] {
        let error = import_parametric_from_cadir_json(&repeated, mode).unwrap_err();
        let losses = match (mode, error) {
            (Strict, CadirTranslationError::StrictLossRefused { losses })
            | (AllowLossy, CadirTranslationError::NoUsableModel { losses }) => losses,
            other => panic!("{other:?}"),
        };
        for reason in [
            "cadir_reader_loss",
            "non_rigid_occurrence",
            "unreachable_product",
        ] {
            assert!(losses.iter().any(|t| t.reason == reason), "{losses:?}");
        }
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
fn parts_without_history_belong_to_the_scope_that_spans_them() {
    let drilled = || {
        let ModelParts {
            mut parts,
            parameters,
            ..
        } = plate();
        parts.push(disk("Puck", Formula::mm(4.)));
        (parts, parameters)
    };
    let occurrences = ["Plate", "Puck"].map(|part| Occurrence {
        name: key(&format!("{part}1")),
        part: key(part),
        place: Placement::STILL,
        is_held: true,
    });
    for occurrences in [vec![], occurrences.to_vec()] {
        let (parts, parameters) = drilled();
        let model = ParametricModel::new(
            key("Kit"),
            ModelParts {
                parameters,
                parts,
                occurrences,
                ..Default::default()
            },
        )
        .unwrap();
        let built = model.rebuild().unwrap();
        let CadirTranslationError::StrictLossRefused { losses } =
            export_parametric_to_cadir(&model, &built, Strict).unwrap_err()
        else {
            panic!("expected history refusal")
        };
        assert!(losses.iter().any(|t| t.item == "Plate/Plate/Drill"
            && t.reason == "feature_history_unsupported"
            && t.outcome == Outcome::Unsupported));
        let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
        let holder = |body: &str| {
            export
                .ir
                .design
                .scopes
                .iter()
                .filter(|s| s.unproduced.iter().any(|b| b.as_str() == body))
                .map(|s| s.definition.as_str())
                .collect::<Vec<_>>()
        };
        let body = |name: &str| {
            export
                .ir
                .model
                .product_definitions
                .iter()
                .find(|p| p.source_name.as_deref() == Some(name))
                .unwrap()
                .bodies[0]
                .as_str()
        };
        let root = (export.ir.model.product_definitions.iter())
            .find(|p| p.is_root())
            .unwrap();
        assert_eq!(holder(body("Plate")), [root.id.as_str()]);
        assert!(holder(body("Puck")).is_empty());
        let imported = import_parametric_from_cadir_json(&export.json, Strict).unwrap();
        let rebuilt = imported.model.rebuild().unwrap();
        for name in ["Plate", "Puck"] {
            let (a, b) = (
                built.part(&key(name)).unwrap().volume(),
                rebuilt.part(&key(name)).unwrap().volume(),
            );
            assert!((a - b).abs() < a * 0.004, "{name} {a} {b}");
        }
        assert!(
            imported
                .model
                .parts()
                .iter()
                .any(|p| matches!(p.single_body().unwrap().first.work, FirstWork::Pad { .. }))
        );
    }
}

#[test]
fn inferred_step_is_not_exported_as_authored_intent() {
    for (source, lost) in [
        (StepOrigin::Authored, false),
        (StepOrigin::Inferred, true),
        (StepOrigin::Generated, true),
    ] {
        let mut part = disk("Puck", Formula::mm(4.));
        let FirstWork::Pad { origin, .. } = &mut part.single_body_mut().unwrap().first.work else {
            unreachable!()
        };
        *origin = source;
        let model = ParametricModel::new(
            key("Fixture"),
            ModelParts {
                parts: vec![part],
                ..Default::default()
            },
        )
        .unwrap();
        let built = model.rebuild().unwrap();
        let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
        let reasons: Vec<_> = partition_losses(&export.transfers)
            .iter()
            .map(|t| (t.item.clone(), t.reason))
            .collect();
        let expected = if lost {
            vec![("Puck/Puck/Pad".to_string(), "step_origin_unsupported")]
        } else {
            vec![]
        };
        assert_eq!(reasons, expected);
        assert_eq!(
            export_parametric_to_cadir(&model, &built, Strict).is_err(),
            lost
        );
    }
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

fn strict_round_trip(model: &ParametricModel) -> ParametricModel {
    let built = model.rebuild().unwrap();
    let export = export_parametric_to_cadir(model, &built, Strict).unwrap();
    import_parametric_from_cadir_json(&export.json, Strict)
        .unwrap()
        .model
}

fn only_parameters(formulas: Vec<(Key, Formula)>) -> ParametricModel {
    ParametricModel::new(
        key("Sizes"),
        ModelParts {
            parameters: Parameters::new(formulas).unwrap(),
            parts: vec![disk("Puck", Formula::mm(4.))],
            ..Default::default()
        },
    )
    .unwrap()
}

// Spread over the full mantissa, and the same on every run
fn full_precision(count: u64) -> impl Iterator<Item = f64> {
    (1..=count).map(|n| {
        let bits = n.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 12;
        let scale = [1e-9, 1e-3, 1., 1e3][(n % 4) as usize];
        f64::from_bits(0x3ff0_0000_0000_0000 | bits) * scale
    })
}

#[test]
fn rounding_sensitive_equations_survive_a_strict_round_trip() {
    let model = only_parameters(vec![
        (key("Sweep"), Formula::degrees(120.)),
        (key("Pitch"), Formula::degrees(10.)),
        (
            key("Count"),
            (Formula::of(&key("Sweep")) / Formula::of(&key("Pitch"))).floor(),
        ),
        (key("A"), Formula::mm(8.466666666666667)),
        (key("B"), Formula::of(&key("A")) * 3. - Formula::mm(25.4)),
    ]);
    let recovered = strict_round_trip(&model);
    assert_eq!(recovered.parameters(), model.parameters());
    let edited = recovered
        .with_parameter(&key("Sweep"), Formula::degrees(90.))
        .unwrap();
    assert_eq!(edited.parameters().value(&key("Count")).unwrap().value, 9.);
}

#[test]
fn every_literal_comes_back_as_the_same_number() {
    let degrees = (0..=360).map(|n| Formula::degrees(f64::from(n)));
    let precise = full_precision(400).flat_map(|n| {
        let scaled = |unit: &str| {
            let FormulaExpr::Value(mut amount) = *Formula::value(unit.parse().unwrap()).view()
            else {
                unreachable!()
            };
            amount.value = n;
            Formula::value(amount)
        };
        [
            Formula::mm(n),
            Formula::mm(-n),
            Formula::degrees(n),
            Formula::number(n),
            scaled("1s"),
            scaled("1kg"),
            scaled("1g/cm3"),
        ]
    });
    let model = only_parameters(
        degrees
            .chain(precise)
            .enumerate()
            .map(|(i, f)| (key(&format!("P{i}")), f))
            .collect(),
    );
    let recovered = strict_round_trip(&model);
    for (before, after) in model
        .parameters()
        .formulas()
        .iter()
        .zip(recovered.parameters().formulas())
    {
        assert_eq!(before, after);
    }
    assert_eq!(recovered.parameters(), model.parameters());
}

fn angled(degrees: f64) -> ParametricModel {
    let plain = assembly();
    let mut mate = plain.mates()[0].clone();
    mate.rule = PlannedMateRule::Angle(Formula::degrees(degrees));
    ParametricModel::new(
        key("Stack"),
        ModelParts {
            parts: plain.parts().to_vec(),
            occurrences: plain.occurrences().to_vec(),
            mates: vec![mate],
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn angle_mates_keep_the_written_degrees() {
    let whole = (0..=180).map(f64::from);
    let precise = full_precision(60).map(|n| (n * 1e3) % 180.);
    for degrees in whole.chain(precise) {
        let model = angled(degrees);
        assert_eq!(
            strict_round_trip(&model).mates(),
            model.mates(),
            "{degrees}"
        );
    }
}

#[test]
fn degrees_beside_a_joint_angle_have_to_agree_with_it() {
    use cadmpeg_ir::{
        design::{dimension::Dimension, options::NativeOption},
        scalar::FiniteReal,
    };
    // 1.9 * 2^5 degrees shares its radians with a neighbor, so the radians alone are ambiguous
    let near = 60.8_f64;
    let model = [near.next_up(), near.next_down()]
        .map(angled)
        .into_iter()
        .find_map(|model| {
            let export =
                export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict).unwrap();
            export.json.contains("feruscad:degrees").then_some(export)
        })
        .expect("an angle that needs its degrees");
    let mut ir = model.ir;
    assert_eq!(
        import_parametric_from_cadir(&ir, Strict)
            .unwrap()
            .model
            .mates()
            .len(),
        1
    );
    let FeatureOperation::Joint(joint) = &mut ir
        .design
        .features
        .iter_mut()
        .find(|f| matches!(f.definition.operation, FeatureOperation::Joint(_)))
        .unwrap()
        .definition
        .operation
    else {
        unreachable!()
    };
    for value in joint.native_options.values_mut() {
        *value = NativeOption::Real(Dimension::Literal(FiniteReal::new(45.).unwrap()));
    }
    refused(&ir, "joint_or_face_reference_unsupported");
}

fn shape(shape: PlannedShape) -> PlannedPart {
    PlannedPart::single(
        key("Form"),
        FirstFeature {
            name: key("Solid"),
            work: FirstWork::Shape(shape),
        },
        vec![],
    )
}

fn cone(bottom: f64, top: f64, height: f64) -> PlannedPart {
    shape(PlannedShape::Cone {
        on: PlannedPlane::xy(),
        bottom_radius: Formula::mm(bottom),
        top_radius: Formula::mm(top),
        height: Formula::mm(height),
    })
}

fn torus(major: f64, minor: f64) -> PlannedPart {
    shape(PlannedShape::Torus {
        on: PlannedPlane::xy(),
        major_radius: Formula::mm(major),
        minor_radius: Formula::mm(minor),
    })
}

fn rectangle(width: f64, depth: f64, height: f64) -> PlannedPart {
    let corners = [(0., 0.), (width, 0.), (width, depth), (0., depth)];
    let named = |i: usize| key(&format!("Corner{i}"));
    let sketch = PlannedSketch::new(
        (0..4)
            .map(|i| PlannedPoint {
                name: named(i),
                near: v2(0., 0.),
            })
            .collect(),
        corners
            .iter()
            .enumerate()
            .map(|(i, &(x, y))| PlannedRule::Coordinates {
                point: named(i),
                x: Formula::mm(x),
                y: Formula::mm(y),
            })
            .collect(),
        PlannedLoop::Polygon((0..4).map(named).collect()),
        vec![],
    )
    .unwrap();
    PlannedPart::single(
        key("Form"),
        FirstFeature {
            name: key("Solid"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: Formula::mm(height),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn alone(part: PlannedPart) -> ParametricModel {
    ParametricModel::new(
        key("Single"),
        ModelParts {
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap()
}

#[test]
fn every_primitive_stays_exact_and_editable() {
    for part in [
        rectangle(20., 10., 3.),
        disk("Form", Formula::mm(4.)),
        cone(8., 3., 10.),
        cone(3., 8., 10.),
        cone(5., 0., 12.),
        shape(PlannedShape::Sphere {
            center: [0., 0., 0.].map(Formula::mm),
            radius: Formula::mm(7.5),
        }),
        torus(9., 2.),
        torus(20., 5.),
        torus(30., 1.),
    ] {
        let model = alone(part);
        let built = model.rebuild().unwrap();
        let export = export_parametric_to_cadir(&model, &built, Strict).unwrap();
        assert!(
            export
                .transfers
                .iter()
                .any(|t| t.reason == "exact_brep" && t.outcome == Outcome::Preserved)
        );
        let recovered = import_parametric_from_cadir_json(&export.json, Strict)
            .unwrap()
            .model;
        assert_eq!(recovered.parts(), model.parts());
    }
}

#[test]
fn an_edited_feature_never_replaces_the_stored_solid() {
    use cadmpeg_ir::{
        design::{dimension::Dimension, ops::swept::PrimitiveShape},
        scalar::PositiveLength,
    };
    type Edit = fn(&mut PrimitiveShape);
    let taller: Edit = |shape| match shape {
        PrimitiveShape::Cylinder { height, .. } => {
            *height = Some(Dimension::Literal(PositiveLength::new(2.015).unwrap()));
        }
        other => panic!("{other:?}"),
    };
    let flipped: Edit = |shape| match shape {
        PrimitiveShape::Cone { radii, .. } => radii.swap(0, 1),
        other => panic!("{other:?}"),
    };
    let thicker: Edit = |shape| match shape {
        PrimitiveShape::Torus { radii, .. } => radii.swap(0, 1),
        other => panic!("{other:?}"),
    };
    for (part, edit) in [
        (disk("Form", Formula::mm(2.)), taller),
        (cone(8., 3., 10.), flipped),
        (torus(9., 2.), thicker),
    ] {
        let model = alone(part);
        let built = model.rebuild().unwrap();
        let mut ir = export_parametric_to_cadir(&model, &built, Strict)
            .unwrap()
            .ir;
        let FeatureOperation::Primitive(op) = &mut ir.design.features[0].definition.operation
        else {
            panic!("expected a primitive")
        };
        edit(&mut op.shape);
        refused(&ir, "feature_geometry_mismatch");
        let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
        let body = imported.model.parts()[0].single_body().unwrap();
        assert!(matches!(body.first.work, FirstWork::Imported(_)));
        let kept = imported.model.rebuild().unwrap();
        let [stored, kept] = [&built, &kept].map(|model| {
            let part = model.part(&key("Form")).unwrap();
            part.single_body().unwrap().solid.clone()
        });
        let (stored, kept) = (stored.topology().unwrap(), kept.topology().unwrap());
        assert_eq!(stored.faces().len(), kept.faces().len());
        for face in stored.faces().iter() {
            assert!(
                kept.faces()
                    .iter()
                    .any(|k| k.surface().is_flush_with(face.surface())),
                "{:?}",
                face.surface()
            );
        }
    }
}

#[test]
fn a_mate_never_moves_an_occurrence_from_its_stored_place() {
    let model = assembly();
    let mut ir = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict)
        .unwrap()
        .ir;
    let moved = ir
        .model
        .occurrences
        .iter_mut()
        .find(|o| o.name.as_deref() == Some("Cap"))
        .unwrap();
    let mut rows = shift(3.);
    rows[2][3] = 40.;
    moved.transform = Some(Transform::affine(rows).unwrap());
    refused(&ir, "joint_placement_mismatch");
    let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap().model;
    assert!(imported.mates().is_empty());
    let at = imported.rebuild().unwrap().place(&key("Cap")).unwrap();
    assert_eq!(at.point(v3(0., 0., 0.)), v3(3., 0., 40.));
}

#[test]
fn an_unplaced_part_survives_without_appearing_in_the_assembly() {
    for spare in [disk("Spare", Formula::mm(3.)), cone(5., 2., 4.)] {
        let name = spare.name.clone();
        let model = ParametricModel::new(
            key("Kit"),
            ModelParts {
                parts: vec![disk("Used", Formula::mm(5.)), spare],
                occurrences: vec![Occurrence {
                    name: key("Base"),
                    part: key("Used"),
                    place: Placement::STILL,
                    is_held: true,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        let recovered = strict_round_trip(&model);
        assert_eq!(recovered.parts(), model.parts());
        assert_eq!(recovered.occurrences(), model.occurrences());
        let built = recovered.rebuild().unwrap();
        assert_eq!(built.placed().len(), 1);
        assert!(built.part(&name).unwrap().volume() > 1.);
    }
}

#[test]
fn model_order_survives_past_ten_items() {
    let numbered = |i: usize| key(&format!("N{}", 30 - i));
    let parameters = (0..12)
        .map(|i| {
            let f = if i == 0 {
                Formula::of(&numbered(11)) * 2.
            } else {
                Formula::mm(i as f64)
            };
            (numbered(i), f)
        })
        .collect::<Vec<_>>();
    let parts = (0..12)
        .map(|i| disk(numbered(i).as_str(), Formula::mm(1. + i as f64)))
        .collect::<Vec<_>>();
    let flat = ParametricModel::new(
        key("Flat"),
        ModelParts {
            parameters: Parameters::new(parameters.clone()).unwrap(),
            parts: parts.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let occurrences = (0..12)
        .map(|i| Occurrence {
            name: key(&format!("O{}", 30 - i)),
            part: numbered(i),
            place: Placement::STILL,
            is_held: i == 0,
        })
        .collect();
    let mates = (1..12)
        .map(|i| PlannedMate {
            name: key(&format!("M{}", 30 - i)),
            stays: OccurrenceFace {
                of: key(&format!("O{}", 31 - i)),
                face: FaceName::feature("Pad").end(),
            },
            moves: OccurrenceFace {
                of: key(&format!("O{}", 30 - i)),
                face: FaceName::feature("Pad").start(),
            },
            rule: PlannedMateRule::Coincident,
        })
        .collect();
    let placed = ParametricModel::new(
        key("Placed"),
        ModelParts {
            parameters: Parameters::new(parameters).unwrap(),
            parts,
            occurrences,
            mates,
            ..Default::default()
        },
    )
    .unwrap();
    for model in [flat, placed] {
        let recovered = strict_round_trip(&model);
        assert_eq!(recovered.parameters(), model.parameters());
        assert_eq!(recovered.parts(), model.parts());
        assert_eq!(recovered.mates(), model.mates());
        let names = |m: &ParametricModel| {
            m.occurrences()
                .iter()
                .map(|o| (o.name.clone(), o.is_held))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&recovered), names(&model));
    }
}

fn driven(formulas: Vec<(Key, Formula)>, part: PlannedPart) -> ParametricModel {
    ParametricModel::new(
        key("Single"),
        ModelParts {
            parameters: Parameters::new(formulas).unwrap(),
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap()
}

fn allow_lossy(model: &ParametricModel) -> CadirExport {
    export_parametric_to_cadir(model, &model.rebuild().unwrap(), AllowLossy).unwrap()
}

fn strict_losses(model: &ParametricModel) -> Vec<&'static str> {
    match export_parametric_to_cadir(model, &model.rebuild().unwrap(), Strict) {
        Ok(_) => vec![],
        Err(CadirTranslationError::StrictLossRefused { losses }) => {
            losses.iter().map(|t| t.reason).collect()
        }
        Err(e) => panic!("{e}"),
    }
}

// The facets of two equal balls can turn against each other, so their boxes differ
#[test]
fn the_facets_of_a_ball_or_a_ring_never_decide_what_it_is() {
    let balls = [
        0.5, 2.25, 5., 5.5, 6.5, 7.5, 11., 12., 17.3, 23.5, 30., 40., 50., 60.,
    ]
    .map(|radius| {
        shape(PlannedShape::Sphere {
            center: [0., 0., 0.].map(Formula::mm),
            radius: Formula::mm(radius),
        })
    });
    let rings = [(6., 5.), (12., 5.5), (35., 11.), (60., 6.5)].map(|(a, b)| torus(a, b));
    for part in balls.into_iter().chain(rings) {
        let model = alone(part);
        assert_eq!(strict_round_trip(&model).parts(), model.parts());
    }
}

fn touching(name: &str, stays: &str, moves: &str) -> PlannedMate {
    PlannedMate {
        name: key(name),
        stays: OccurrenceFace {
            of: key(stays),
            face: FaceName::feature("Pad").end(),
        },
        moves: OccurrenceFace {
            of: key(moves),
            face: FaceName::feature("Pad").start(),
        },
        rule: PlannedMateRule::Coincident,
    }
}

/// Three disks on top of each other, where only `A` stands still
fn stack(mates: Vec<PlannedMate>) -> ParametricModel {
    ParametricModel::new(
        key("Stack"),
        ModelParts {
            parts: vec![disk("Puck", Formula::mm(5.))],
            occurrences: ["A", "B", "C"]
                .map(|name| Occurrence {
                    name: key(name),
                    part: key("Puck"),
                    place: Placement::STILL,
                    is_held: name == "A",
                })
                .to_vec(),
            mates,
            ..Default::default()
        },
    )
    .unwrap()
}

fn back_to_b() -> PlannedMate {
    let PlannedMate {
        name: _,
        stays,
        moves,
        rule,
    } = touching("Back", "B", "C");
    PlannedMate {
        name: key("Back"),
        stays: moves,
        moves: stays,
        rule,
    }
}

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

#[test]
fn valid_mates_survive_in_every_order() {
    let mates = [
        touching("Up", "B", "C"),
        back_to_b(),
        touching("Base", "A", "B"),
    ];
    for order in ORDERS {
        let model = stack(order.map(|i| mates[i].clone()).to_vec());
        let built = model.rebuild().unwrap();
        let recovered = strict_round_trip(&model);
        assert_eq!(recovered.mates(), model.mates(), "{order:?}");
        let rebuilt = recovered.rebuild().unwrap();
        for (name, z) in [("A", 0.), ("B", 5.), ("C", 10.)] {
            for model in [&built, &rebuilt] {
                let at = model.place(&key(name)).unwrap().point(v3(0., 0., 0.));
                assert!(at.distance_to(v3(0., 0., z)) < 1e-6, "{order:?} {name}");
            }
        }
    }
}

#[test]
fn a_wrong_mate_takes_no_valid_one_with_it_in_any_order() {
    use cadmpeg_ir::design::{
        ops::shared::JointConnector,
        selection::{Members, OrderedSelection, Picks},
    };
    let mates = [
        touching("Up", "B", "C"),
        back_to_b(),
        touching("Base", "A", "B"),
    ];
    for order in ORDERS {
        let model = stack(order.map(|i| mates[i].clone()).to_vec());
        for (wrong, kept, unanchored) in [
            ("Up", vec!["Back", "Base"], vec![]),
            ("Back", vec!["Base", "Up"], vec![]),
            ("Base", vec![], vec!["Back", "Up"]),
        ] {
            let mut ir = allow_lossy(&model).ir;
            let feature = ir
                .design
                .features
                .iter_mut()
                .find(|f| f.name.as_deref() == Some(wrong))
                .unwrap();
            let id = feature.id.to_string();
            let FeatureOperation::Joint(joint) = &mut feature.definition.operation else {
                unreachable!()
            };
            // the start of one disk now touches the start of the other
            let [JointConnector::Entity(stays), JointConnector::Entity(moves)] =
                &mut joint.connectors
            else {
                unreachable!()
            };
            let pick = |s: &OrderedSelection| match &s.picks {
                Picks::Named(picks) => picks.as_slice()[0].clone(),
                other => panic!("{other:?}"),
            };
            let mut edited = pick(stays);
            edited.native = pick(moves).native;
            stays.picks = Picks::Named(Members::one(edited));
            refused(&ir, "joint_placement_mismatch");
            let imported = import_parametric_from_cadir(&ir, AllowLossy).unwrap();
            let mut names: Vec<_> = (imported.model.mates().iter())
                .map(|m| m.name.as_str())
                .collect();
            names.sort();
            assert_eq!(names, kept, "{order:?} without {wrong}");
            let lost = |reason: &str| {
                let mut lost: Vec<_> = imported
                    .transfers
                    .iter()
                    .filter(|t| t.reason == reason)
                    .map(|t| t.item.clone())
                    .collect();
                lost.sort();
                lost
            };
            assert_eq!(lost("joint_placement_mismatch"), [id]);
            assert_eq!(lost("joint_unanchored").len(), unanchored.len());
        }
    }
}

#[test]
fn an_equation_that_cadir_cannot_nest_keeps_its_value() {
    let deep = |join: fn(Formula, Formula) -> Formula| {
        (0..70).fold(Formula::of(&key("Gauge")), |f, i| {
            join(Formula::mm(f64::from(i) / 8.), f)
        })
    };
    for (join, is_deep) in [
        ((|a, b| a.max(b)) as fn(Formula, Formula) -> Formula, true),
        (|a, b| a - b, true),
        (|a, b| b + a, false),
    ] {
        let model = driven(
            vec![
                (key("Gauge"), Formula::mm(3.)),
                (key("Deep"), deep(join)),
                (key("After"), Formula::of(&key("Gauge")) * 2.),
            ],
            disk("Puck", Formula::mm(4.)),
        );
        let expected = if is_deep {
            vec!["expression_replaced_by_value"]
        } else {
            vec![]
        };
        assert_eq!(strict_losses(&model), expected);
        let export = allow_lossy(&model);
        let recovered = import_parametric_from_cadir_json(&export.json, AllowLossy).unwrap();
        for name in ["Gauge", "Deep", "After"] {
            let value = |m: &ParametricModel| m.parameters().value(&key(name)).unwrap();
            assert_eq!(value(&recovered.model), value(&model), "{name}");
        }
        assert_eq!(
            recovered.model.parameters().formulas()[2],
            model.parameters().formulas()[2]
        );
    }
}

#[test]
fn a_size_from_a_parameter_follows_the_same_rule_as_a_literal() {
    let height = key("Height");
    for (value, is_editable) in [(4., true), (-4., false)] {
        for (formula, formulas) in [
            (
                Formula::of(&height),
                vec![(height.clone(), Formula::mm(value))],
            ),
            (
                -Formula::of(&height),
                vec![(height.clone(), Formula::mm(-value))],
            ),
        ] {
            let model = driven(formulas, disk("Puck", formula));
            let export = allow_lossy(&model);
            assert_eq!(!export.ir.design.features.is_empty(), is_editable);
            assert_eq!(validate_neutral(&export.ir).unwrap().findings, []);
            let losses = strict_losses(&model);
            assert_eq!(losses.is_empty(), is_editable, "{losses:?}");
            assert_eq!(losses.contains(&"size_not_positive"), !is_editable);
            let recovered = import_parametric_from_cadir_json(&export.json, Strict).unwrap();
            let bounds = |m: &ParametricModel| {
                let built = m.rebuild().unwrap();
                built.part(&key("Puck")).unwrap().bounds()
            };
            let (a, b) = (bounds(&model), bounds(&recovered.model));
            assert!(a.low.distance_to(b.low) < 1e-9 && a.high.distance_to(b.high) < 1e-9);
        }
    }
}

#[test]
fn a_distance_keeps_its_side() {
    use cadmpeg_ir::design::ops::shared::JointKind;
    let gap = key("Gap");
    for formula in [
        Formula::mm(3.),
        Formula::mm(-3.),
        Formula::mm(0.),
        Formula::of(&gap),
        -Formula::of(&gap),
    ] {
        let mut mates = vec![touching("Base", "A", "B"), touching("Up", "B", "C")];
        mates[1].rule = PlannedMateRule::Distance(formula.clone());
        let plain = stack(vec![]);
        let model = ParametricModel::new(
            key("Stack"),
            ModelParts {
                parameters: Parameters::new(vec![(gap.clone(), Formula::mm(2.5))]).unwrap(),
                parts: plain.parts().to_vec(),
                occurrences: plain.occurrences().to_vec(),
                mates,
                ..Default::default()
            },
        )
        .unwrap();
        let export = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict).unwrap();
        for f in &export.ir.design.features {
            if let FeatureOperation::Joint(joint) = &f.definition.operation {
                // the distance of CADIR has no sign, so a gap between flat faces is an offset
                assert!(
                    matches!(joint.kind, JointKind::Coincident { .. }),
                    "{joint:?}"
                );
            }
        }
        let recovered = import_parametric_from_cadir_json(&export.json, Strict)
            .unwrap()
            .model;
        assert_eq!(recovered.mates(), model.mates());
        let gap = model.parameters().value_of(&formula).unwrap().value;
        let at = recovered.rebuild().unwrap().place(&key("C")).unwrap();
        assert!((at.point(v3(0., 0., 0.)).z - (10. + gap)).abs() < 1e-6);
    }
}

#[test]
fn a_negative_distance_without_a_sign_is_refused() {
    use cadmpeg_ir::design::ops::shared::JointKind;
    for (gap, is_read) in [(3., true), (-3., false)] {
        let mut mates = vec![touching("Base", "A", "B"), touching("Up", "B", "C")];
        mates[1].rule = PlannedMateRule::Distance(Formula::mm(gap));
        let mut ir = allow_lossy(&stack(mates)).ir;
        let joint = (ir.design.features.iter_mut())
            .find_map(|f| match &mut f.definition.operation {
                FeatureOperation::Joint(joint) if f.name.as_deref() == Some("Up") => Some(joint),
                _ => None,
            })
            .unwrap();
        let JointKind::Coincident { offset } = joint.kind.clone() else {
            panic!("{joint:?}");
        };
        joint.alignment = None;
        joint.kind = JointKind::Distance {
            distance: offset,
            limits: None,
        };
        if is_read {
            let read = import_parametric_from_cadir(&ir, Strict).unwrap().model;
            assert_eq!(
                read.mates()[1].rule,
                PlannedMateRule::Distance(Formula::mm(gap))
            );
        } else {
            refused(&ir, "joint_or_face_reference_unsupported");
        }
    }
}

#[test]
fn a_distance_between_axes_has_no_side() {
    use cadmpeg_ir::design::ops::shared::JointKind;
    let wall = |of: &str| OccurrenceFace {
        of: key(of),
        face: FaceName::feature("Pad").side(0, 1),
    };
    let mut plain = stack(vec![]).occurrences().to_vec();
    plain[1].place = Placement::shift(v3(30., 0., 0.)).unwrap();
    plain.pop();
    let model = ParametricModel::new(
        key("Pair"),
        ModelParts {
            parts: vec![disk("Puck", Formula::mm(5.))],
            occurrences: plain,
            mates: vec![PlannedMate {
                name: key("Apart"),
                stays: wall("A"),
                moves: wall("B"),
                rule: PlannedMateRule::Distance(Formula::mm(28.)),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let export = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict).unwrap();
    assert!(export.ir.design.features.iter().any(|f| matches!(
        &f.definition.operation,
        FeatureOperation::Joint(j) if matches!(j.kind, JointKind::Distance { .. })
    )));
    let recovered = import_parametric_from_cadir_json(&export.json, Strict)
        .unwrap()
        .model;
    assert_eq!(recovered.mates(), model.mates());
}

#[test]
fn a_body_without_history_passes_strict_again_and_again() {
    let model = ParametricModel::new(key("Fixture"), plate()).unwrap();
    let export = allow_lossy(&model);
    let mut model = import_parametric_from_cadir_json(&export.json, Strict)
        .unwrap()
        .model;
    for _ in 0..2 {
        let body = model.parts()[0].single_body().unwrap();
        assert!(matches!(body.first.work, FirstWork::Imported(_)));
        model = strict_round_trip(&model);
    }
}

#[test]
fn a_part_of_an_assembly_says_why_its_parameters_cannot_drive_it() {
    let height = key("Height");
    let mut parts = vec![disk("Driven", Formula::of(&height))];
    parts.push(disk("Fixed", Formula::mm(4.)));
    let occurrences = ["Driven", "Fixed"].map(|part| Occurrence {
        name: key(&format!("{part}1")),
        part: key(part),
        place: Placement::STILL,
        is_held: true,
    });
    let model = ParametricModel::new(
        key("Kit"),
        ModelParts {
            parameters: Parameters::new(vec![(height, Formula::mm(6.))]).unwrap(),
            parts,
            occurrences: occurrences.to_vec(),
            ..Default::default()
        },
    )
    .unwrap();
    let export = allow_lossy(&model);
    let losses = partition_losses(&export.transfers);
    let about: Vec<_> = (losses.iter())
        .filter(|t| t.reason == "parameter_outside_part_scope")
        .map(|t| t.item.as_str())
        .collect();
    assert_eq!(about, ["Driven/Driven/Pad"]);
    assert!(losses.iter().all(|t| t.item.starts_with("Driven")));
    assert_eq!(export.ir.design.features.len(), 1);
}

/// A pad over the points of a drawing, each at its own place
fn drawn(
    on: PlannedPlane,
    points: &[(&str, Formula, Formula)],
    others: Vec<PlannedRule>,
    radius: Option<Formula>,
    height: Formula,
) -> PlannedPart {
    let names: Vec<_> = points.iter().map(|(name, _, _)| key(name)).collect();
    let rules = (points.iter())
        .map(|(name, x, y)| PlannedRule::Coordinates {
            point: key(name),
            x: x.clone(),
            y: y.clone(),
        })
        .chain(others);
    let outline = match radius {
        Some(radius) => PlannedLoop::Circle {
            center: names[0].clone(),
            radius,
        },
        None => PlannedLoop::Polygon(names.clone()),
    };
    let near = |name: &Key| PlannedPoint {
        name: name.clone(),
        near: v2(0., 0.),
    };
    PlannedPart::single(
        key("Form"),
        FirstFeature {
            name: key("Solid"),
            work: FirstWork::Pad {
                on,
                sketch: PlannedSketch::new(
                    names.iter().map(near).collect(),
                    rules.collect(),
                    outline,
                    vec![],
                )
                .unwrap(),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

fn is_editable(export: &CadirExport) -> bool {
    (export.transfers.iter()).any(|t| t.reason == "editable_primitive")
}

#[test]
fn a_primitive_is_known_by_its_meaning() {
    let width = Formula::of(&key("Width"));
    let zero = || Formula::mm(0.);
    let up = || PlannedDirection::Cardinal(CardinalAxis::PosZ);
    let plain = |on, height| {
        drawn(
            on,
            &[("P7", zero(), zero())],
            vec![],
            Some(width.clone()),
            height,
        )
    };
    let square = |[left, right]: [Formula; 2], others, height| {
        let points = [
            ("A", left.clone(), zero()),
            ("B", right.clone(), zero()),
            ("C", right, width.clone()),
            ("D", left, width.clone()),
        ];
        drawn(PlannedPlane::xy(), &points, others, None, height)
    };
    let half = || width.clone() * Formula::number(0.5);
    let side = |length| PlannedRule::Distance {
        a: key("A"),
        b: key("B"),
        length,
    };
    let level = PlannedRule::Horizontal {
        a: key("C"),
        b: key("D"),
    };
    for part in [
        plain(PlannedPlane::xy(), width.clone()),
        plain(PlannedPlane::xy(), width.clone().positive_length()),
        plain(PlannedPlane::xy_offset(zero()), width.clone()),
        plain(PlannedPlane::xy_offset(Formula::mm(2.3)), width.clone()),
        plain(
            PlannedPlane::facing([1., 2., 3.].map(Formula::mm), up()),
            width.clone(),
        ),
        square([zero(), width.clone()], vec![], width.clone()),
        square([zero(), half() + half()], vec![level], Formula::mm(4.)),
        square(
            [Formula::mm(7.), width.clone() + Formula::mm(7.)],
            vec![side(width.clone())],
            width.clone(),
        ),
    ] {
        let model = driven(vec![(key("Width"), Formula::mm(7.3))], part);
        let export = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict).unwrap();
        assert!(is_editable(&export), "{model:?}");
        let read = import_parametric_from_cadir_json(&export.json, Strict).unwrap();
        for value in [7.3, 11.9] {
            let [a, b] = [&model, &read.model].map(|model| {
                let edited = model.with_parameter(&key("Width"), Formula::mm(value));
                edited.unwrap().rebuild().unwrap()
            });
            let [a, b] = [&a, &b].map(|built| built.part(&key("Form")).unwrap());
            assert!(
                a.matches_solid(&b.single_body().unwrap().solid),
                "{value} {model:?}"
            );
        }
    }

    // a CADIR box holds no half of a parameter, and no second rule for a side
    for part in [
        square([-half(), half()], vec![], width.clone()),
        square(
            [zero(), width.clone()],
            vec![side(Formula::mm(7.3))],
            width.clone(),
        ),
        square([zero(), width.clone()], vec![], half()),
    ] {
        let model = driven(vec![(key("Width"), Formula::mm(7.3))], part);
        let Ok(built) = model.rebuild() else {
            panic!("{model:?}")
        };
        let export = export_parametric_to_cadir(&model, &built, AllowLossy).unwrap();
        assert!(!is_editable(&export), "{model:?}");
        assert!(export_parametric_to_cadir(&model, &built, Strict).is_err());
        let read = import_parametric_from_cadir_json(&export.json, Strict).unwrap();
        let read = read.model.rebuild().unwrap();
        let solid = &built
            .part(&key("Form"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid;
        assert!(read.part(&key("Form")).unwrap().matches_solid(solid));
    }
}

#[test]
fn a_group_of_mates_that_fails_leaves_the_others() {
    let side = |of: &str| OccurrenceFace {
        of: key(of),
        face: FaceName::feature("Pad").side(0, 1),
    };
    let gap = key("Gap");
    let mut lift = touching("Lift", "A", "B");
    lift.rule = PlannedMateRule::Distance(Formula::of(&gap) * Formula::number(0.5));
    // without `Lift` the solver slides `B` along the axis, and `D` stands on `B`
    let mates = [
        PlannedMate {
            name: key("Shaft"),
            stays: side("A"),
            moves: side("B"),
            rule: PlannedMateRule::Concentric,
        },
        lift,
        touching("On", "B", "D"),
        touching("Other", "A", "C"),
    ];
    for is_held in [true, false] {
        for turn in 0..mates.len() {
            for is_reversed in [false, true] {
                let mut mates = mates.to_vec();
                mates.rotate_left(turn);
                if is_reversed {
                    mates.reverse();
                }
                let parts = ModelParts {
                    parameters: Parameters::new(vec![(gap.clone(), Formula::mm(6.))]).unwrap(),
                    parts: vec![disk("Puck", Formula::mm(5.))],
                    occurrences: ["A", "B", "C", "D"]
                        .map(|name| Occurrence {
                            name: key(name),
                            part: key("Puck"),
                            place: Placement::STILL,
                            is_held: is_held && name == "A",
                        })
                        .to_vec(),
                    mates,
                    ..Default::default()
                };
                let model = ParametricModel::new(key("Groups"), parts).unwrap();
                let export = allow_lossy(&model);
                let read = import_parametric_from_cadir_json(&export.json, AllowLossy).unwrap();
                let names: Vec<_> = (read.model.mates().iter())
                    .map(|mate| mate.name.as_str())
                    .collect();
                assert_eq!(names, ["Other"], "{turn} {is_reversed}");
                let lost = (read.transfers.iter())
                    .filter(|t| t.reason == "joint_placement_mismatch")
                    .count();
                assert_eq!(lost, 2);
                let read = read.model.rebuild().unwrap();
                for (name, z) in [("A", 0.), ("B", 8.), ("C", 5.), ("D", 13.)] {
                    let at = read.place(&key(name)).unwrap().point(v3(0., 0., 0.));
                    assert!(at.distance_to(v3(0., 0., z)) < 1e-6, "{name} {at:?}");
                }
            }
        }
    }
}

#[test]
fn another_name_of_an_imported_step_is_a_loss() {
    let solid = alone(rectangle(4., 5., 6.)).rebuild().unwrap();
    let solid = solid.parts()[0].single_body().unwrap().solid.clone();
    for (name, is_kept) in [("Imported", true), ("Casting", false)] {
        let model = alone(PlannedPart::single(
            key("Block"),
            FirstFeature {
                name: key(name),
                work: FirstWork::Imported(solid.clone()),
            },
            vec![],
        ));
        let result = export_parametric_to_cadir(&model, &model.rebuild().unwrap(), Strict);
        if is_kept {
            assert!(result.is_ok());
            continue;
        }
        let Err(CadirTranslationError::StrictLossRefused { losses }) = result else {
            panic!("{result:?}")
        };
        let losses: Vec<_> = (losses.iter())
            .map(|t| (t.item.as_str(), t.property, t.reason))
            .collect();
        assert_eq!(losses.len(), 1, "{losses:?}");
        assert!(losses[0].0.ends_with("/Casting"));
        assert_eq!(
            (losses[0].1, losses[0].2),
            ("feature", "readback_difference")
        );
    }
}

#[test]
fn a_rectangle_from_another_corner_reports_its_history() {
    let width = || Formula::of(&key("Width"));
    let zero = || Formula::mm(0.);
    let drawings = [
        [[zero(), zero()], [width(), width()]],
        [[zero(), zero()], [Formula::mm(9.), Formula::mm(7.3)]],
        [[-width(), -width()], [zero(), zero()]],
    ];
    for (row, [[left, near], [right, back]]) in drawings.into_iter().enumerate() {
        let corners = [
            ("A", left.clone(), near.clone()),
            ("B", right.clone(), near),
            ("C", right, back.clone()),
            ("D", left, back),
        ];
        // a CADIR place holds no parameter, so the last one keeps its solid from every corner
        let editable = (row < 2).then_some(0);
        for first in 0..4 {
            let mut corners = corners.to_vec();
            corners.rotate_left(first);
            let part = drawn(PlannedPlane::xy(), &corners, vec![], None, Formula::mm(4.));
            let model = driven(vec![(key("Width"), Formula::mm(7.3))], part);
            assert_eq!(is_editable(&allow_lossy(&model)), Some(first) == editable);
            let losses = strict_losses(&model);
            assert_eq!(
                losses.is_empty(),
                Some(first) == editable,
                "{row} {first} {losses:?}"
            );
            assert_eq!(
                losses.contains(&"feature_history_unsupported"),
                Some(first) != editable,
                "{row} {first} {losses:?}"
            );
            assert!(!losses.contains(&"size_not_positive"));
        }
    }
}
