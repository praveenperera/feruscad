//! Synthetic assembly edit and replay.

use feruscad_files::parametric::*;
use feruscad_kernel::{Placement, v3};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn path(s: &str) -> OccurrencePath {
    s.parse().unwrap()
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn base() -> ParametricModel {
    let part = PlannedPart::single(
        key("blank"),
        FirstFeature {
            name: key("ball"),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [0.; 3].map(Formula::mm),
                radius: Formula::mm(2.),
            }),
        },
        vec![],
    );
    ParametricModel::new(
        key("machine"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("offset"), Formula::mm(4.)),
                (key("angle"), Formula::degrees(90.)),
                (key("gear_ratio"), Formula::number(2.)),
                (key("radius"), Formula::mm(5.)),
                (key("lead"), Formula::mm(3.)),
                (key("travel_max"), Formula::mm(8.)),
            ])
            .unwrap(),
            parts: vec![part],
            requirements: vec![PlannedRequirement {
                name: key("motion"),
                purpose: Purpose::Functional,
                reason: "Verify travel".into(),
                check: Check::Outside,
            }],
            ..ModelParts::default()
        },
    )
    .unwrap()
}
fn child(name: &str, target: OccurrenceTarget) -> NestedOccurrence {
    NestedOccurrence {
        name: key(name),
        target,
        place: PlannedPlacement::Static(Placement::STILL),
        is_held: true,
    }
}
fn branch(name: &str, target: &str) -> NestedOccurrence {
    child(name, OccurrenceTarget::Subassembly(key(target)))
}
fn part(name: &str) -> NestedOccurrence {
    child(name, OccurrenceTarget::Part(key("blank")))
}
fn def(name: &str, occurrences: Vec<NestedOccurrence>) -> Subassembly {
    Subassembly {
        name: key(name),
        occurrences,
        mates: vec![],
        couplings: vec![],
    }
}
fn coupling(name: &str, rule: CouplingRule) -> PlannedCoupling {
    PlannedCoupling {
        name: key(name),
        rule,
    }
}

#[test]
fn repeated_stages_compose_in_parent_coordinates() {
    let mut chassis = branch("chassis", "Frame");
    chassis.place = PlannedPlacement::Driven {
        translation: [Formula::mm(12.), Formula::mm(0.), Formula::mm(0.)],
        rotation: Some((CardinalAxis::PosZ, of("angle"))),
    };
    let mut pinion = part("pinion");
    pinion.place = PlannedPlacement::Driven {
        translation: [of("offset"), Formula::mm(0.), Formula::mm(0.)],
        rotation: None,
    };
    let mut stage = def("Stage", vec![pinion]);
    stage.couplings.push(coupling(
        "stop",
        CouplingRule::MotionLimit {
            occurrence: path("pinion"),
            kind: MotionLimitKind::Angular,
            min: Formula::degrees(-45.),
            max: of("angle"),
        },
    ));
    let model = base()
        .with_assembly(AssemblyPlan {
            occurrences: vec![chassis, branch("spare", "Stage")],
            subassemblies: vec![
                def("Frame", vec![branch("gearbox", "Box")]),
                def("Box", vec![branch("stage", "Stage")]),
                stage,
            ],
            couplings: vec![coupling(
                "drive",
                CouplingRule::GearRatio {
                    driver: path("chassis/gearbox/stage/pinion"),
                    driven: path("spare/pinion"),
                    ratio: of("gear_ratio"),
                    reversed: false,
                },
            )],
        })
        .unwrap();
    let built = model.rebuild().unwrap();
    let check = |built: &Rebuilt, y: f64| {
        let resolved = built.resolved_assembly().unwrap();
        assert_eq!(resolved.occurrences.len(), 2);
        let pinion = &resolved.occurrences[0];
        assert_eq!(pinion.path.to_string(), "chassis/gearbox/stage/pinion");
        assert_eq!(pinion.local.map().origin, v3(y, 0., 0.));
        let origin = pinion.world.map().origin;
        assert!((origin.x - 12.).abs() < 1e-9 && (origin.y - y).abs() < 1e-9);
        assert_eq!(resolved.occurrences[1].world.map().origin, v3(y, 0., 0.));
        assert_eq!(
            resolved.couplings[0].path,
            path("chassis/gearbox/stage/stop")
        );
        assert_eq!(resolved.couplings[1].path, path("spare/stop"));
        assert!(resolved.couplings[0].within_limit(90.));
        assert!(!resolved.couplings[0].within_limit(91.));
    };
    check(&built, 4.);
    let edited = model
        .with_parameter_renamed(&key("offset"), &key("shift"))
        .unwrap()
        .with_parameter(&key("shift"), Formula::mm(7.))
        .unwrap();
    check(&edited.rebuild().unwrap(), 7.);
    check(&edited.rebuild_from(&built).unwrap().0, 7.);
    let rotated = edited
        .with_parameter(&key("angle"), Formula::degrees(0.))
        .unwrap();
    let rebuilt = rotated.rebuild().unwrap();
    assert_eq!(
        rebuilt.resolved_occurrences().unwrap()[0]
            .world
            .map()
            .origin,
        v3(19., 0., 0.)
    );
    assert!(!rebuilt.evaluated_couplings().unwrap()[0].within_limit(1.));
}

#[test]
fn graph_and_scope_failures_are_typed() {
    for bad in ["", "/x", "a//b", "a/"] {
        assert!(bad.parse::<OccurrencePath>().is_err())
    }
    assert!(OccurrencePath::new(vec![]).is_err());
    let graph = |defs| {
        base().with_assembly(AssemblyPlan {
            subassemblies: defs,
            ..Default::default()
        })
    };
    let cycle = graph(vec![
        def("A", vec![branch("b", "B")]),
        def("B", vec![branch("a", "A")]),
    ]);
    assert!(
        matches!(cycle, Err(ModelError::Assembly(SubassemblyError::Cycle(nodes)))
        if nodes == vec![key("A"), key("B"), key("A")])
    );
    assert!(matches!(
        graph(vec![def("A", vec![branch("b", "B")])]),
        Err(ModelError::Assembly(SubassemblyError::Unknown(_)))
    ));
    assert!(matches!(
        graph(vec![def(
            "A",
            vec![child("bad", OccurrenceTarget::Part(key("missing")))]
        )]),
        Err(ModelError::Assembly(SubassemblyError::Unknown(_)))
    ));
    assert!(graph(vec![def("A", vec![]), def("A", vec![])]).is_err());
    assert!(graph(vec![def("blank", vec![])]).is_err());
    let deep = (0..=MAX_SUBASSEMBLY_DEPTH)
        .rev()
        .map(|i| {
            let children = if i == MAX_SUBASSEMBLY_DEPTH {
                vec![part("end")]
            } else {
                vec![branch("next", &format!("D{}", i + 1))]
            };
            def(&format!("D{i}"), children)
        })
        .collect();
    assert!(matches!(
        graph(deep),
        Err(ModelError::Assembly(SubassemblyError::Depth))
    ));
    for members in [
        vec![path("a")],
        vec![path("a"), path("a")],
        vec![path("a"), path("a/b")],
    ] {
        let mut stage = def("Stage", vec![part("a")]);
        stage
            .couplings
            .push(coupling("fixed", CouplingRule::RigidGroup { members }));
        assert!(graph(vec![stage]).is_err());
    }
}

#[test]
fn all_couplings_follow_edits_and_renames() {
    let model = base()
        .with_assembly(AssemblyPlan {
            occurrences: vec![part("a"), part("b")],
            subassemblies: vec![],
            couplings: vec![
                coupling(
                    "gears",
                    CouplingRule::GearRatio {
                        driver: path("a"),
                        driven: path("b"),
                        ratio: of("gear_ratio"),
                        reversed: true,
                    },
                ),
                coupling(
                    "rack",
                    CouplingRule::RackAndPinion {
                        pinion: path("a"),
                        rack: path("b"),
                        pitch_radius: of("radius"),
                        reversed: false,
                    },
                ),
                coupling(
                    "thread",
                    CouplingRule::Screw {
                        shaft: path("a"),
                        nut: path("b"),
                        lead: of("lead"),
                        left_handed: true,
                    },
                ),
                coupling(
                    "pair",
                    CouplingRule::RigidGroup {
                        members: vec![path("a"), path("b")],
                    },
                ),
                coupling(
                    "stop",
                    CouplingRule::MotionLimit {
                        occurrence: path("a"),
                        kind: MotionLimitKind::Linear,
                        min: Formula::mm(-1.),
                        max: of("travel_max"),
                    },
                ),
            ],
        })
        .unwrap()
        .with_claim(&key("motion"), "bench", Ok(()))
        .unwrap();
    let eval = |m: &ParametricModel| m.rebuild().unwrap().evaluated_couplings().unwrap().to_vec();
    let rules = eval(&model);
    assert_eq!(rules[0].driven_displacement(45.).unwrap(), -90.);
    assert!((rules[1].driven_displacement(180.).unwrap() - 5. * std::f64::consts::PI).abs() < 1e-9);
    assert_eq!(rules[2].driven_displacement(720.).unwrap(), -6.);
    assert!(rules[3].driven_displacement(1.).is_err());
    assert!(rules[4].within_limit(-1.) && rules[4].within_limit(8.) && !rules[4].within_limit(9.));
    for (name, value) in [
        ("gear_ratio", Formula::number(0.)),
        ("gear_ratio", Formula::number(-1.)),
        ("gear_ratio", Formula::number(f64::INFINITY)),
        ("radius", Formula::mm(-1.)),
        ("lead", Formula::mm(0.)),
        ("travel_max", Formula::mm(-2.)),
    ] {
        assert!(model.with_parameter(&key(name), value).is_err());
        assert!(
            model
                .affected_by(&key(name))
                .unwrap()
                .requirements
                .contains(&key("motion"))
        );
    }
    let changed = model
        .with_parameter(&key("gear_ratio"), Formula::number(4.))
        .unwrap();
    assert!(matches!(
        changed.status(&key("motion")).unwrap(),
        Status::Invalidated { .. }
    ));
    let prior = model.rebuild().unwrap();
    let (incremental, _) = changed.rebuild_from(&prior).unwrap();
    assert_eq!(
        incremental.evaluated_couplings().unwrap()[0]
            .driven_displacement(45.)
            .unwrap(),
        -180.
    );
    let edited = model
        .with_parameter_renamed(&key("gear_ratio"), &key("ratio"))
        .unwrap()
        .with_edits(&[
            Edit::Parameter(key("ratio"), Formula::number(3.)),
            Edit::Parameter(key("lead"), Formula::mm(4.)),
            Edit::Parameter(key("travel_max"), Formula::mm(12.)),
        ])
        .unwrap();
    assert!(matches!(
        edited.status(&key("motion")).unwrap(),
        Status::Invalidated { .. }
    ));
    let rules = eval(&edited);
    assert_eq!(rules[0].driven_displacement(45.).unwrap(), -135.);
    assert_eq!(rules[2].driven_displacement(720.).unwrap(), -8.);
    assert!(rules[4].within_limit(12.));
}
