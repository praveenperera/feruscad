//! Exercise the shared IR through checked part writers and independent byte readers.

#[path = "shared/parametric.rs"]
mod common;
#[path = "shared/free_form.rs"]
mod free_form;
#[path = "shared/heads.rs"]
mod heads;
use common::*;
use feruscad_exchange::{
    Format, Outcome, ParametricEditability as Editability, ParametricExportError,
    ParametricTarget as Writer, export_parametric,
};
use feruscad_files::parametric::*;
use feruscad_kernel::FaceName;
use free_form::export_fixed;
use heads::keeps;

/// Whether a writer keeps the history of a part that the others refuse for a reason
fn is_native((writer, format): (Writer, Format), reason: &str) -> bool {
    let is_mechanical = matches!(reason, "mechanical" | "mechanical_operand");
    keeps(writer, reason) || format == Format::F3d && is_mechanical
}

fn check(built: &Rebuilt, reason: Option<&str>) {
    let expected = &built.parts()[0].single_body().unwrap().solid;
    let planned = built.model().parts()[0].single_body().unwrap();
    let later = planned.then.iter().map(|step| &step.name);
    let steps: Vec<_> = [&planned.first.name].into_iter().chain(later).collect();
    for &(writer, format) in WRITERS {
        let reason = reason.filter(|own| !is_native((writer, format), own));
        let strict = export_parametric(built, &key("part"), writer, HistoryMode::Strict);
        let file = if let Some(reason) =
            reason.or((writer == Writer::Step).then_some("step_fixed_brep"))
        {
            let Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) = strict else {
                panic!("{writer:?} did not refuse {reason}")
            };
            loss(&reasons, reason);
            let Some(file) = export_fixed(built, (writer, format)) else {
                continue;
            };
            loss(&file.transfers, reason);
            assert_eq!(file.editability, Editability::CheckedFixedSolid);
            file
        } else {
            let file = strict.unwrap();
            assert_eq!(file.editability, Editability::EditableHistory);
            for name in &steps {
                assert!(
                    file.transfers.iter().any(|t| t.item == name.as_str()
                        && t.property == "feature"
                        && t.outcome == Outcome::Translated),
                    "{writer:?}: {:?}",
                    file.transfers
                );
            }
            assert!(file.transfers.iter().any(|t| t.item == "thickness"
                && t.property == "parameter"
                && t.outcome == Outcome::Translated));
            file
        };
        readback(&file, format, expected);
    }
}

fn edited(plan: ParametricModel, reason: Option<&str>) {
    let initial = plan.rebuild().unwrap();
    let changed = plan
        .with_parameter(&key("thickness"), mm(9.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert!((changed.parts()[0].volume() - initial.parts()[0].volume()).abs() > 1.);
    assert_eq!(changed.parts()[0].bounds().high.z, 9.);
    check(&initial, reason);
    check(&changed, reason);
}

fn fixed(first: FirstWork, later: Option<Work>, reason: &str) {
    check(&model(parts(first, later)).rebuild().unwrap(), Some(reason));
}

#[test]
fn editable_drill_tracks_the_plate_thickness() {
    edited(
        model(parts(plate(), Some(drill(PlannedDrillHead::Plain)))),
        None,
    );
}

#[test]
fn native_edge_finishes_remain_editable() {
    let stock = FaceName::feature("stock");
    let corner = || vec![EdgeName([stock.side(1, 4), stock.side(2, 4)])];
    for finish in [
        Work::Round {
            edges: corner(),
            radius: mm(2.),
        },
        Work::Chamfer {
            edges: corner(),
            size: mm(2.),
        },
    ] {
        check(
            &model(parts(plate(), Some(finish))).rebuild().unwrap(),
            None,
        );
    }
}

#[test]
fn drill_heads_keep_the_shoulder_and_cone() {
    for (head, reason) in [
        (
            PlannedDrillHead::Counterbore {
                radius: mm(4.),
                depth: mm(2.),
            },
            "counterbore",
        ),
        (
            PlannedDrillHead::Countersink {
                radius: mm(4.),
                angle: Formula::degrees(90.),
            },
            "countersink",
        ),
    ] {
        fixed(plate(), Some(drill(head)), reason);
    }
}

#[test]
fn repeated_tool_is_rebuilt_after_an_edit() {
    let pattern = PlannedPattern::new(
        PatternLayout::Linear {
            count: Formula::number(3.),
            step: [mm(12.), mm(0.), mm(0.)],
            centered: false,
        },
        PatternOp::Cut(Operand::Prism {
            on: PlannedPlane::xy_offset(mm(-1.)),
            sketch: circle(8., 12., 2.),
            height: mm(12.),
        }),
    );
    edited(
        model(parts(plate(), Some(Work::Pattern(pattern)))),
        Some("pattern"),
    );
}

#[test]
fn computed_profiles_keep_their_boundaries() {
    let polygon = PlannedProfile2d::RegularPolygon {
        center: xy(2., 1.),
        radius: mm(5.),
        sides: Formula::number(6.),
        rotation: Formula::degrees(15.),
    };
    for (profile, reason) in [
        (
            PlannedProfile2d::Slot {
                from: xy(-4., 0.),
                to: xy(4., 0.),
                width: mm(4.),
            },
            "slot",
        ),
        (polygon.clone(), "regular_polygon"),
        (
            PlannedProfile2d::Offset {
                base: Box::new(polygon),
                distance: mm(1.),
                join: PlannedCornerJoin::Miter,
            },
            "profile_offset",
        ),
    ] {
        let sketch = PlannedSketch::new(
            vec![],
            vec![],
            PlannedLoop::Profile2d(Box::new(profile)),
            vec![],
        )
        .unwrap();
        fixed(pad(sketch), None, reason);
    }
}

fn cone() -> PlannedShape {
    PlannedShape::Cone {
        on: PlannedPlane::xy(),
        bottom_radius: mm(4.),
        top_radius: mm(2.),
        height: Formula::of(&key("thickness")),
    }
}

#[test]
fn cone_and_boolean_shape_tool() {
    fixed(FirstWork::Shape(cone()), None, "cone");
    fixed(
        pad(circle(0., 0., 10.)),
        Some(Work::Boolean {
            op: Boolean::Cut,
            tool: Operand::Shape(cone()),
        }),
        "cone",
    );
}

#[test]
fn sphere() {
    fixed(
        FirstWork::Shape(PlannedShape::Sphere {
            center: [mm(1.), mm(2.), mm(3.)],
            radius: Formula::of(&key("thickness")),
        }),
        None,
        "sphere",
    );
}

#[test]
fn revolve() {
    fixed(
        FirstWork::Shape(PlannedShape::Revolve {
            on: PlannedPlane::xy(),
            sketch: circle(0., 0., 1.),
            axis_origin: [Formula::of(&key("thickness")), mm(0.)],
            axis_dir: [Formula::number(0.), Formula::number(1.)],
            angle: Formula::degrees(90.),
        }),
        None,
        "revolve",
    );
}

#[test]
fn shell_retains_the_open_face() {
    fixed(
        plate(),
        Some(Work::Move(PlannedTransform::ShapeOp(Box::new(
            PlannedShapeOp::Shell {
                thickness: mm(1.),
                open_faces: vec![FaceName::feature("stock").end()],
            },
        )))),
        "shape_operation",
    );
}

#[test]
fn gear() {
    fixed(
        FirstWork::Mechanical(PlannedMechanical::Gear(Box::new(PlannedGear {
            on: PlannedPlane::xy(),
            thickness: Formula::of(&key("thickness")),
            tooth: PlannedTooth::new(mm(1.)),
            kind: PlannedGearKind::External {
                teeth: Formula::number(24.),
                shift: Formula::number(0.),
            },
        }))),
        None,
        "mechanical",
    );
}

#[test]
fn a_gear_reports_every_option_it_fixes() {
    let on = PlannedPlane::xy;
    let tooth = PlannedTooth {
        pressure_angle: Formula::degrees(25.),
        backlash: mm(0.15),
        clearance: Formula::number(0.3),
        tip_cut: Formula::number(0.05),
        lean: PlannedLean::Helical {
            by: Formula::degrees(10.),
            hand: feruscad_kernel::GearHand::Right,
        },
        undercut: PlannedUndercut::Allowed,
        ..PlannedTooth::new(mm(1.))
    };
    let kinds = [
        PlannedGearKind::External {
            teeth: Formula::number(14.),
            shift: Formula::number(0.1),
        },
        PlannedGearKind::Planetary {
            train: PlannedTrain {
                sun_teeth: Formula::number(24.),
                planet_teeth: Formula::number(18.),
                planets: Formula::number(3.),
                sun_shift: Formula::number(0.),
                planet_shift: Formula::number(0.1),
                gives_way: feruscad_kernel::GivesWay::RingTips,
            },
            member: PlannedTrainMember::Planet,
        },
    ];
    for kind in kinds {
        let gear = FirstWork::Mechanical(PlannedMechanical::Gear(Box::new(PlannedGear {
            on: on(),
            thickness: mm(3.),
            tooth: tooth.clone(),
            kind,
        })));
        let built = model(parts(gear, None)).rebuild().unwrap();
        for &(writer, _) in WRITERS {
            let Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) =
                export_parametric(&built, &key("part"), writer, HistoryMode::Strict)
            else {
                panic!("{writer:?} did not refuse a gear")
            };
            for option in [
                "pressure_angle",
                "backlash",
                "root_clearance",
                "tip_cut",
                "tooth_lean",
                "undercut",
                "profile_shift",
            ] {
                loss(&reasons, option);
            }
        }
    }
}

#[test]
fn thread() {
    fixed(
        FirstWork::Mechanical(PlannedMechanical::ThreadedRod {
            on: PlannedPlane::xy(),
            diameter: mm(8.),
            pitch: mm(1.5),
            length: Formula::of(&key("thickness")),
            clearance: mm(0.),
            left_hand: false,
            profile: Default::default(),
        }),
        None,
        "mechanical",
    );
}

#[test]
fn mechanical_cutter_is_not_an_ordinary_hole() {
    let cutter = PlannedMechanical::ThreadCutter {
        on: PlannedPlane::xy_offset(mm(-1.)),
        diameter: mm(8.),
        pitch: mm(2.),
        length: mm(8.),
        clearance: mm(0.1),
        left_hand: false,
        profile: PlannedThreadProfile {
            crest: Formula::number(0.2),
            root: Formula::number(0.2),
            depth: Some(mm(1.)),
            lead_in: false,
        },
    };
    fixed(
        pad(circle(0., 0., 10.)),
        Some(Work::Boolean {
            op: Boolean::Cut,
            tool: Operand::Mechanical(cutter),
        }),
        "mechanical_operand",
    );
}

#[test]
fn print_settings_and_assembly_verdicts_do_not_follow_local_geometry() {
    let mut input = parts(plate(), Some(drill(PlannedDrillHead::Plain)));
    input.parts[0].print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::FromBed),
        pieces: Some(Formula::number(2.)),
        brim: Some(mm(2.)),
        first_layer_relief: Some(mm(0.1)),
        walls: Some(Formula::number(6.)),
        infill: Some(Formula::number(40.)),
    });
    let mut upper = plate();
    if let FirstWork::Pad { on, .. } = &mut upper {
        *on = PlannedPlane::xy_offset(mm(6.));
    }
    input.parts.push(PlannedPart::single(
        key("lid"),
        FirstFeature {
            name: key("cover"),
            work: upper,
        },
        vec![],
    ));
    let down = || PlannedDirection::Cardinal(CardinalAxis::NegZ);
    input.requirements = [
        (
            "gap",
            Check::Clearance {
                between: [key("part"), key("lid")],
                gap: mm(1.),
                within: mm(0.05),
                pulled: Some([mm(0.), mm(0.), mm(1.)]),
            },
        ),
        (
            "seat",
            Check::RestsOn {
                upper: key("lid"),
                lower: key("part"),
                down: down(),
                within: mm(0.),
            },
        ),
        (
            "order",
            Check::AssemblyOrder {
                base: vec![key("part")],
                steps: vec![PlannedInsertStep {
                    part: key("lid"),
                    approach: down(),
                    distance: mm(10.),
                }],
            },
        ),
    ]
    .into_iter()
    .map(|(name, check)| PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: "Fit the lid".into(),
        check,
    })
    .collect();
    let built = model(input).rebuild().unwrap();
    for &(writer, _) in WRITERS {
        let file =
            export_parametric(&built, &key("part"), writer, HistoryMode::AllowFixed).unwrap();
        loss(&file.transfers, "print_settings");
        for (name, detail) in [
            ("gap", "clearance"),
            ("seat", "rests on"),
            ("order", "assembly order"),
        ] {
            assert!(file.transfers.iter().any(|t| t.item == name
                && t.outcome == Outcome::Invalidated
                && t.consequence.as_ref().unwrap().contains(detail)));
        }
    }
}

#[test]
fn a_whole_number_never_becomes_a_native_constant() {
    let mut input = parts(plate(), Some(drill(PlannedDrillHead::Plain)));
    input.parameters = Parameters::new(vec![
        (key("span"), mm(6.5)),
        (
            key("thickness"),
            (Formula::of(&key("span")) / mm(1.)).floor() * mm(1.),
        ),
    ])
    .unwrap();
    let built = model(input).rebuild().unwrap();
    assert_eq!(built.parts()[0].bounds().high.z, 6.);
    for &(writer, format) in WRITERS {
        let strict = export_parametric(&built, &key("part"), writer, HistoryMode::Strict);
        if format == Format::F3d {
            let file = strict.unwrap();
            assert_eq!(file.editability, Editability::EditableHistory);
            readback(
                &file,
                format,
                &built.parts()[0].single_body().unwrap().solid,
            );
            continue;
        }
        let Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) = strict else {
            panic!("{writer:?} wrote a whole number that nothing drives")
        };
        if writer == Writer::Step {
            loss(&reasons, "step_fixed_brep");
        } else {
            assert!(
                reasons.iter().any(|t| t
                    .consequence
                    .as_deref()
                    .is_some_and(|why| why.contains("floor"))),
                "{writer:?}: {reasons:?}"
            );
        }
        if let Some(file) = export_fixed(&built, (writer, format)) {
            assert_ne!(file.editability, Editability::EditableHistory);
        }
    }
}
