//! Differential replay of free shapes and changes to stock.

#[path = "shapes/cases.rs"]
mod cases;
use cases::*;
use feruscad_files::parametric::*;

#[test]
fn nominal_and_edited_solids_match_direct_kernel_calls() {
    for case in cases() {
        let model = case.initial();
        let size = key("size");
        assert!(
            model.parts()[0].parameters().contains(&size),
            "{}",
            case.name
        );
        assert!(
            !model.affected_by(&size).unwrap().features.is_empty(),
            "{}",
            case.name
        );
        case.compare(&model, case.values[0]);
        let renamed = model.with_parameter_renamed(&size, &key("edited")).unwrap();
        for value in &case.values[1..] {
            let edited = renamed
                .with_parameter(&key("edited"), (case.unit)(*value))
                .unwrap();
            case.compare(&edited, *value);
        }
    }
}

#[test]
fn invalid_edits_never_return_a_finished_solid() {
    for case in cases() {
        let model = case.initial();
        match model.with_parameter(&key("size"), (case.unit)(case.invalid)) {
            Err(ModelError::InvalidShape { .. }) => {}
            Ok(edited) => assert!(edited.rebuild().is_err(), "{}", case.name),
            Err(e) => panic!("{}: {e}", case.name),
        }
    }
}

#[test]
fn malformed_shapes_fail_at_definition() {
    use PlannedShape::*;
    let mm = Formula::mm;
    for shape in [
        Loft { sections: vec![] },
        Hull(vec![]),
        Cone {
            on: PlannedPlane::xy(),
            bottom_radius: mm(0.),
            top_radius: mm(0.),
            height: mm(1.),
        },
        Cone {
            on: PlannedPlane::xy(),
            bottom_radius: mm(1.),
            top_radius: mm(0.),
            height: mm(0.),
        },
        Pipe {
            path: PlannedPath3D::Polyline(vec![[0.; 3].map(mm)]),
            radius: mm(1.),
        },
    ] {
        assert!(matches!(
            model(part(shape), mm(1.)),
            Err(ModelError::InvalidShape { .. })
        ));
    }
    for mut case in cases() {
        let body = case.part.single_body_mut().unwrap();
        let bad = match &mut body.first.work {
            FirstWork::Shape(Revolve { axis_dir, .. }) => {
                *axis_dir = [0., 0.].map(Formula::number);
                true
            }
            FirstWork::Shape(Loft { sections }) => {
                sections.truncate(1);
                true
            }
            FirstWork::Shape(Hull(operands)) => {
                operands.truncate(1);
                true
            }
            _ => false,
        };
        if bad {
            assert!(matches!(
                model(case.part, (case.unit)(case.values[0])),
                Err(ModelError::InvalidShape { .. })
            ));
        }
    }
}

#[test]
fn strict_history_matches_native_freecad_support_and_step_keeps_geometry() {
    for case in cases() {
        let built = case.initial().rebuild().unwrap();
        let strict = built.write_with_history(&key("native"), HistoryMode::Strict);
        match case.name {
            "cone" | "sphere" | "torus" | "revolve" | "loft" | "mirror" => {
                let written = strict.unwrap_or_else(|e| panic!("{}: {e}", case.name));
                assert!(!written.bytes.is_empty(), "{}", case.name);
                assert!(
                    written.transfers.iter().all(|t| !t.outcome.is_loss()),
                    "{}: {:?}",
                    case.name,
                    written.transfers
                );
            }
            _ => {
                assert!(
                    matches!(strict, Err(OutputError::History(_))),
                    "{}: expected strict history refusal, got {:?}",
                    case.name,
                    strict.map(|w| w.bytes.len())
                );
            }
        }
        assert!(
            !built
                .write(&key("step"))
                .unwrap_or_else(|e| panic!("{}: {e}", case.name))
                .bytes
                .is_empty()
        );
    }
}

#[test]
fn all_loft_profiles_keep_their_rules_and_solved_points() {
    let loft = cases()
        .into_iter()
        .find(|c| c.name == "loft")
        .unwrap()
        .initial();
    assert_eq!(loft.parts()[0].constraints().count(), 2);
    let built = loft.rebuild().unwrap();
    let states = &built.parts()[0].single_body().unwrap().sketches;
    assert_eq!(states.len(), 2);
    assert_eq!(states[1].plane.origin().z, 7.);
}

#[test]
fn shape_operations_cannot_be_print_orientations_or_rigid_components() {
    let mut resize = cases()
        .into_iter()
        .find(|c| c.name == "resize")
        .unwrap()
        .part;
    let step = &resize.single_body().unwrap().then[0];
    assert!(matches!(
        step.work.shape_op(),
        Some(PlannedShapeOp::Resize { .. })
    ));
    let Work::Move(op) = step.work.clone() else {
        unreachable!()
    };
    resize.print = Some(op.clone());
    assert!(matches!(
        model(resize.clone(), Formula::number(1.)),
        Err(ModelError::InvalidShape { .. })
    ));
    resize.print = None;
    resize.single_body_mut().unwrap().then[0].work =
        Work::Move(PlannedTransform::Compose(vec![op]));
    assert!(matches!(
        model(resize, Formula::number(1.)),
        Err(ModelError::InvalidShape { .. })
    ));
}

#[test]
fn excessive_walls_and_negative_scales_fail() {
    for case in cases() {
        let model = case.initial();
        match case.name {
            "hollow" | "shell" => assert!(matches!(
                model
                    .with_parameter(&key("size"), Formula::mm(30.))
                    .unwrap()
                    .rebuild(),
                Err(RebuildError::Operation { .. })
            )),
            "resize" => assert!(matches!(
                model.with_parameter(&key("size"), Formula::number(-1.)),
                Err(ModelError::InvalidShape { .. })
            )),
            _ => {}
        }
    }
}
