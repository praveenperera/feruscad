//! Exercise the shared IR through checked part writers and independent byte readers.

use feruscad_exchange::{
    Exchange, Format, Inputs, Limits, Outcome, ParametricEditability as Editability,
    ParametricExport, ParametricExportError, ParametricTarget as Writer, Policy, Selection, Target,
    Transfer, export_parametric,
};
use feruscad_files::{parametric::*, read_step};
use feruscad_kernel::{FaceName, Solid, Tolerance, v2};

const WRITERS: &[(Writer, Format)] = &[
    #[cfg(feature = "fusion")]
    (Writer::Fusion, Format::F3d),
    (Writer::Step, Format::Step),
    #[cfg(feature = "solidworks")]
    (Writer::Solidworks, Format::Sldprt),
    #[cfg(feature = "inventor")]
    (Writer::Inventor, Format::Ipt),
];

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

fn xy(x: f64, y: f64) -> [Formula; 2] {
    [mm(x), mm(y)]
}

fn circle(x: f64, y: f64, radius: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(x, y),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(x),
            y: mm(y),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(radius),
        },
        vec![],
    )
    .unwrap()
}

fn pad(sketch: PlannedSketch) -> FirstWork {
    FirstWork::Pad {
        on: PlannedPlane::xy(),
        sketch,
        height: Formula::of(&key("thickness")),
        origin: StepOrigin::Authored,
    }
}

fn plate() -> FirstWork {
    use PlannedRule::*;
    let points = [
        ("a", 0., 0.),
        ("b", 40., 0.),
        ("c", 40., 24.),
        ("d", 0., 24.),
    ];
    pad(PlannedSketch::new(
        points
            .map(|(n, x, y)| PlannedPoint {
                name: key(n),
                near: v2(x, y),
            })
            .to_vec(),
        vec![
            At {
                point: key("a"),
                x: mm(0.),
                y: mm(0.),
            },
            Horizontal {
                a: key("a"),
                b: key("b"),
            },
            Vertical {
                a: key("b"),
                b: key("c"),
            },
            Horizontal {
                a: key("d"),
                b: key("c"),
            },
            Vertical {
                a: key("a"),
                b: key("d"),
            },
            Distance {
                a: key("a"),
                b: key("b"),
                length: mm(40.),
            },
            Distance {
                a: key("a"),
                b: key("d"),
                length: mm(24.),
            },
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap())
}

fn drill(head: PlannedDrillHead) -> Work {
    Work::Pocket {
        on: Support::Face(FaceName::feature("stock").end()),
        sketch: circle(8., 12., 2.),
        depth: Depth::Drill { depth: None, head },
    }
}

fn parts(first: FirstWork, later: Option<Work>) -> ModelParts {
    ModelParts {
        parameters: Parameters::new(vec![(key("thickness"), mm(6.))]).unwrap(),
        parts: vec![PlannedPart::single(
            key("part"),
            FirstFeature {
                name: key("stock"),
                work: first,
            },
            later
                .into_iter()
                .map(|work| PlannedFeature {
                    name: key("tool"),
                    work,
                    origin: StepOrigin::Authored,
                })
                .collect(),
        )],
        ..Default::default()
    }
}

fn model(parts: ModelParts) -> ParametricModel {
    ParametricModel::new(key("design"), parts).unwrap()
}

// Reopen the complete bytes using format detection. Use the normal STEP conversion
// for native documents to inspect their decoded bodies in millimetres.
fn readback(file: &ParametricExport, format: Format, expected: &Solid) {
    let name = format!("part.{}", format.extension());
    let session = Exchange::open(Inputs::new(&name, &file.bytes), Limits::default())
        .unwrap_or_else(|e| panic!("{format:?}: {e}"));
    let inventory = session.inspect();
    assert_eq!(inventory.format, format);
    if file.editability == Editability::EditableHistory {
        match format {
            #[cfg(feature = "fusion")]
            Format::F3d => {
                let history = inventory.fusion_history.as_ref().unwrap();
                assert!(history.features.len() >= 2);
                assert!(
                    history
                        .parameters
                        .iter()
                        .any(|p| p.name.as_deref() == Some("thickness"))
                );
            }
            #[cfg(feature = "inventor")]
            Format::Ipt => {
                let history = &inventory.inventor_history[0];
                assert!(history.features.len() >= 2);
                assert!(history.parameters.iter().any(|p| p.name == "thickness"));
            }
            #[cfg(feature = "solidworks")]
            Format::Sldprt => {
                let history = &inventory.solidworks_history[0];
                assert!(history.features.len() >= 2);
                assert!(history.equations.iter().any(|eq| eq.contains("thickness")));
            }
            _ => panic!("unexpected editable format {format:?}"),
        }
    }
    let mut step = Vec::new();
    let bytes = if format == Format::Step {
        &file.bytes
    } else {
        let selected = session.select(Selection::Whole).unwrap();
        session
            .plan(selected, Target::Step, Policy::Standard)
            .unwrap()
            .execute(&mut step, |_| {})
            .unwrap();
        &step
    };
    let solids = read_step(bytes, Tolerance::STANDARD)
        .unwrap()
        .solids()
        .unwrap();
    assert_eq!(solids.len(), 1);
    let actual = &solids[0];
    let (a, b) = (actual.bounds(), expected.bounds());
    // Two independent chord subdivisions of the same analytic boundary.
    assert!(
        a.low.distance_to(b.low) < 0.04 && a.high.distance_to(b.high) < 0.04,
        "{format:?}: {a:?} vs {b:?}"
    );
    assert!(
        (actual.volume() - expected.volume()).abs() < expected.volume() * 0.005,
        "{format:?}: {} vs {}",
        actual.volume(),
        expected.volume()
    );
}

fn loss(transfers: &[Transfer], reason: &str) {
    assert!(
        transfers.iter().any(|t| t.reason == reason
            && t.outcome == Outcome::Unsupported
            && t.consequence.is_some()),
        "missing {reason}: {transfers:?}"
    );
}

fn check(built: &Rebuilt, reason: Option<&str>) {
    let expected = &built.parts()[0].single_body().unwrap().solid;
    for &(writer, format) in WRITERS {
        let strict = export_parametric(built, &key("part"), writer, HistoryMode::Strict);
        let file = if let Some(reason) =
            reason.or((writer == Writer::Step).then_some("step_fixed_brep"))
        {
            let Err(ParametricExportError::StrictHistoryRefused { reasons, .. }) = strict else {
                panic!("{writer:?} did not refuse {reason}")
            };
            loss(&reasons, reason);
            let file = export_parametric(built, &key("part"), writer, HistoryMode::AllowFixed)
                .unwrap_or_else(|e| panic!("{writer:?} {reason}: {e}"));
            loss(&file.transfers, reason);
            assert_eq!(file.editability, Editability::CheckedFixedSolid);
            file
        } else {
            let file = strict.unwrap();
            assert_eq!(file.editability, Editability::EditableHistory);
            for name in ["stock", "tool"] {
                assert!(
                    file.transfers.iter().any(|t| t.item == name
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
    for profile in [
        PlannedProfile2d::Slot {
            from: xy(-4., 0.),
            to: xy(4., 0.),
            width: mm(4.),
        },
        polygon.clone(),
        PlannedProfile2d::Offset {
            base: Box::new(polygon),
            distance: mm(1.),
            join: PlannedCornerJoin::Miter,
        },
    ] {
        let sketch = PlannedSketch::new(
            vec![],
            vec![],
            PlannedLoop::Profile2d(Box::new(profile)),
            vec![],
        )
        .unwrap();
        fixed(pad(sketch), None, "computed_profile_2d");
    }
}

fn cone() -> PlannedShape {
    PlannedShape::Cone {
        on: PlannedPlane::xy(),
        bottom_radius: mm(4.),
        top_radius: mm(2.),
        height: mm(6.),
    }
}

#[test]
fn cone_and_boolean_shape_tool() {
    fixed(FirstWork::Shape(cone()), None, "shape");
    fixed(
        pad(circle(0., 0., 10.)),
        Some(Work::Boolean {
            op: Boolean::Cut,
            tool: Operand::Shape(cone()),
        }),
        "shape_operand",
    );
}

#[test]
fn sphere() {
    fixed(
        FirstWork::Shape(PlannedShape::Sphere {
            center: [mm(1.), mm(2.), mm(3.)],
            radius: mm(4.),
        }),
        None,
        "shape",
    );
}

#[test]
fn revolve() {
    fixed(
        FirstWork::Shape(PlannedShape::Revolve {
            on: PlannedPlane::xy(),
            sketch: circle(0., 0., 1.),
            axis_origin: xy(-4., 0.),
            axis_dir: [Formula::number(0.), Formula::number(1.)],
            angle: Formula::degrees(90.),
        }),
        None,
        "shape",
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
        FirstWork::Mechanical(PlannedMechanical::ExternalGear {
            on: PlannedPlane::xy(),
            module: mm(1.),
            teeth: Formula::number(12.),
            thickness: mm(3.),
            pressure_angle: Formula::degrees(20.),
            clearance: Formula::number(0.3),
        }),
        None,
        "mechanical",
    );
}

#[test]
fn thread() {
    fixed(
        FirstWork::Mechanical(PlannedMechanical::ThreadedRod {
            on: PlannedPlane::xy(),
            diameter: mm(8.),
            pitch: mm(1.5),
            length: mm(3.),
            clearance: mm(0.),
            left_hand: false,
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
