//! Differential rebuilds of mechanical features against the kernel.
use feruscad_files::{StepSchema, parametric::*};
use feruscad_kernel as k;
use k::{Affine, Hand, Plane, PlaneName, Solid};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn var(s: &str) -> Formula {
    Formula::parameter(key(s))
}
fn mm(n: f64) -> Formula {
    Formula::mm(n)
}
fn num(n: f64) -> Formula {
    Formula::number(n)
}

fn model(m: PlannedMechanical) -> ParametricModel {
    let mut part = PlannedPart::single(
        key("part"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Mechanical(m),
        },
        vec![],
    );
    assert_eq!(part.print_settings, None);
    part.print_settings = Some(PlannedPrintSettings {
        supports: Some(PlannedSupports::FromBed),
        pieces: Some(var("copies")),
        brim: Some(var("brim")),
        first_layer_relief: Some(var("relief")),
    });
    let params = [
        ("pitch", mm(1.5)),
        ("length", mm(6.)),
        ("module", mm(1.)),
        ("teeth", num(12.)),
        ("turns", num(2.)),
        ("rise", mm(5.)),
        ("copies", num(2.)),
        ("brim", mm(3.)),
        ("relief", mm(0.2)),
    ];
    ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![part],
            parameters: Parameters::new(
                params.into_iter().map(|(name, f)| (key(name), f)).collect(),
            )
            .unwrap(),
            outputs: vec![
                PlannedOutput {
                    name: key("cad"),
                    format: OutputFormat::FreeCad,
                },
                PlannedOutput {
                    name: key("step"),
                    format: OutputFormat::Step(StepSchema::Ap214),
                },
            ],
            ..Default::default()
        },
    )
    .unwrap()
}

fn compare(plan: &ParametricModel, expected: Solid) {
    let built = plan.rebuild().unwrap();
    let actual = &built.parts()[0].single_body().unwrap().solid;
    assert!((actual.volume() - expected.volume()).abs() < 1e-6);
    assert!(actual.centroid().distance_to(expected.centroid()) < 1e-7);
    assert!(actual.bounds().low.distance_to(expected.bounds().low) < 1e-7);
    assert!(actual.bounds().high.distance_to(expected.bounds().high) < 1e-7);
    assert!(actual.to_mesh().volume() > 0.);
    assert!(!built.write(&key("step")).unwrap().bytes.is_empty());
    assert!(matches!(
        built.write_with_history(&key("cad"), HistoryMode::Strict),
        Err(OutputError::History(_))
    ));
}

fn invalid(plan: &ParametricModel, name: &str, f: Formula) {
    assert!(matches!(
        plan.with_parameter(&key(name), f),
        Err(ModelError::InvalidSize { .. })
    ));
}

#[test]
fn threaded_rod_and_cutter() {
    for cutter in [false, true] {
        let on = PlannedPlane::canonical_offset(PlaneName::Yz, mm(3.));
        let plan = model(if cutter {
            PlannedMechanical::ThreadCutter {
                on,
                diameter: mm(8.),
                pitch: var("pitch"),
                length: var("length"),
                clearance: mm(0.2),
                left_hand: true,
                profile: Default::default(),
            }
        } else {
            PlannedMechanical::ThreadedRod {
                on,
                diameter: mm(8.),
                pitch: var("pitch"),
                length: var("length"),
                clearance: mm(0.2),
                left_hand: false,
                profile: Default::default(),
            }
        });
        for (pitch, length) in [(1.5, 6.), (2., 9.)] {
            let edited = plan
                .with_parameter(&key("pitch"), mm(pitch))
                .unwrap()
                .with_parameter(&key("length"), mm(length))
                .unwrap();
            let size = k::ThreadSize {
                diameter: 8.,
                pitch,
                length,
                clearance: 0.2,
            };
            let direct = if cutter {
                k::thread_cutter(
                    size,
                    &k::ThreadOptions {
                        hand: Hand::Left,
                        ..Default::default()
                    },
                )
            } else {
                k::threaded_rod(size, &Default::default())
            }
            .unwrap();
            compare(
                &edited,
                direct
                    .moved(Affine::onto(Plane::named(PlaneName::Yz, 3.).unwrap()))
                    .unwrap(),
            );
        }
        invalid(&plan, "pitch", mm(0.));
        invalid(&plan, "length", mm(-1.));
    }
}

#[test]
fn thread_profile_drives_flats_depth_and_ends() {
    let plan = model(PlannedMechanical::ThreadCutter {
        on: PlannedPlane::xy(),
        diameter: mm(12.),
        pitch: mm(3.),
        length: var("length"),
        clearance: mm(0.2),
        left_hand: false,
        profile: PlannedThreadProfile {
            crest: var("relief") / var("rise"),
            root: num(0.3),
            depth: Some(var("module")),
            lead_in: false,
        },
    });
    for name in ["relief", "rise", "module"] {
        assert_eq!(plan.affected_by(&key(name)).unwrap().features.len(), 1);
    }
    let plan = plan
        .with_parameter_renamed(&key("module"), &key("ridge"))
        .unwrap();
    for (rise, ridge) in [(1., 1.), (0.5, 1.4)] {
        let edited = plan
            .with_parameter(&key("rise"), mm(rise))
            .unwrap()
            .with_parameter(&key("ridge"), mm(ridge))
            .unwrap();
        let direct = k::thread_cutter(
            k::ThreadSize {
                diameter: 12.,
                pitch: 3.,
                length: 6.,
                clearance: 0.2,
            },
            &k::ThreadOptions {
                crest: 0.2 / rise,
                root: 0.3,
                depth: Some(ridge),
                lead_in: false,
                ..Default::default()
            },
        )
        .unwrap();
        compare(&edited, direct);
    }
    invalid(&plan, "ridge", mm(0.));
    invalid(&plan, "rise", mm(0.1));
    let flats = plan
        .with_parameter(&key("rise"), mm(0.25))
        .unwrap()
        .rebuild();
    assert!(matches!(flats, Err(RebuildError::Mechanical { .. })));
}

#[test]
fn floor_gives_whole_numbers_of_plain_numbers_only() {
    let p = Parameters::new(vec![(key("span"), mm(0.3)), (key("step"), mm(0.1))]).unwrap();
    let ratio = || var("span") / var("step");
    let value = |f: Formula| p.value_of(&f).unwrap().value;
    assert_eq!(value(ratio().floor()), 2.);
    assert_eq!(value(ratio().ceil()), 3.);
    assert_eq!(value((-ratio()).floor()), -3.);
    assert_eq!(value((-ratio()).ceil()), -2.);
    assert_eq!(p.integer(&ratio().floor(), 1..=8), Ok(2));
    assert!(matches!(
        p.value_of(&var("span").floor()),
        Err(FormulaError::Math { .. })
    ));
}

fn gear(internal: bool) -> ParametricModel {
    let on = PlannedPlane::xy();
    let pressure_angle = Formula::degrees(22.);
    model(if internal {
        PlannedMechanical::InternalGear {
            on,
            module: var("module"),
            teeth: var("teeth"),
            thickness: mm(3.),
            rim: mm(4.),
            pressure_angle,
            clearance: num(0.3),
        }
    } else {
        PlannedMechanical::ExternalGear {
            on,
            module: var("module"),
            teeth: var("teeth"),
            thickness: mm(3.),
            pressure_angle,
            clearance: num(0.3),
        }
    })
}

#[test]
fn spur_and_ring_gears() {
    for internal in [false, true] {
        let plan = gear(internal);
        assert_eq!(plan.affected_by(&key("teeth")).unwrap().features.len(), 1);
        let renamed = plan
            .with_parameter_renamed(&key("teeth"), &key("count"))
            .unwrap();
        for teeth in [12, 18] {
            let mut spec = k::GearSpec::new(teeth, 1.);
            spec.pressure_angle = 22.;
            spec.clearance = 0.3;
            let direct = if internal {
                k::internal_gear(
                    spec,
                    3.,
                    k::InternalGearOptions {
                        wall: Some(4.),
                        ..Default::default()
                    },
                )
            } else {
                k::external_gear(spec, 3., Default::default())
            }
            .unwrap();
            compare(
                &renamed
                    .with_parameter(&key("count"), num(teeth as f64))
                    .unwrap(),
                direct.solid,
            );
        }
        invalid(&plan, "teeth", num(12.5));
        invalid(&plan, "teeth", num(3.));
        invalid(&plan, "module", mm(0.));
        assert!(matches!(
            plan.with_parameter(&key("teeth"), mm(12.)),
            Err(ModelError::Formula { .. })
        ));
    }
}

#[test]
fn spring_with_fractional_turns() {
    let plan = model(PlannedMechanical::Spring {
        on: PlannedPlane::xy(),
        wire_diameter: mm(2.),
        coil_diameter: mm(20.),
        turns: var("turns"),
        pitch: var("rise"),
    });
    for (turns, pitch) in [(2., 5.), (3.5, 6.)] {
        let edited = plan
            .with_parameter(&key("turns"), num(turns))
            .unwrap()
            .with_parameter(&key("rise"), mm(pitch))
            .unwrap();
        let spring = k::compression_spring(&k::CompressionSpec {
            wire: k::SpringWire::Round(2.),
            coil: 20.,
            shape: k::SpringShape::Even,
            turns,
            rise: k::SpringRise::Pitch(pitch),
            ends: k::SpringEnds::ClosedGround,
            hand: Hand::Right,
            tolerance: Default::default(),
        })
        .unwrap();
        compare(&edited, spring.solid().unwrap());
    }
    invalid(&plan, "rise", mm(0.));
    invalid(&plan, "turns", num(-1.));
    assert!(matches!(
        plan.with_parameter(&key("rise"), mm(1.)).unwrap().rebuild(),
        Err(RebuildError::Mechanical { .. })
    ));
}

#[test]
fn print_edits_preserve_geometry() {
    let plan = gear(false);
    invalid(&plan, "copies", num(0.));
    invalid(&plan, "copies", num(1.5));
    invalid(&plan, "brim", mm(-0.1));
    invalid(&plan, "relief", mm(-0.1));
    let edited = plan
        .with_parameter_renamed(&key("copies"), &key("pieces"))
        .unwrap()
        .with_parameter(&key("pieces"), num(3.))
        .unwrap()
        .with_parameter(&key("brim"), mm(0.))
        .unwrap()
        .with_parameter(&key("relief"), mm(0.))
        .unwrap();
    assert!(edited.parts()[0].parameters().contains(&key("pieces")));
    let built = edited.rebuild().unwrap();
    let step = built.write(&key("step")).unwrap();
    assert!(!step.bytes.is_empty());
    assert!(step.transfers.iter().any(|loss| loss.outcome == Outcome::Unsupported && loss.why.contains("print settings")));
    assert!(!built.write(&key("cad")).unwrap().bytes.is_empty());
    compare(
        &edited,
        (*plan.rebuild().unwrap().parts()[0]
            .single_body()
            .unwrap()
            .solid)
            .clone(),
    );
}
