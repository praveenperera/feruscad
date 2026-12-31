#![cfg(any(feature = "fusion", feature = "inventor"))]

use CadirTranslationMode::{AllowLossy, Strict};
use cadmpeg_core::decode::{DecodeArena, DecodeContext, DecodePolicy};
use cadmpeg_ir::{
    CadIr, NativeUnknownRecord, ReadOptions, design::feature::FeatureOperation, ids::UnknownId,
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
