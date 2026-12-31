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
        assert_eq!(resolved.couplings[0].within_limit(90.), Some(true));
        assert_eq!(resolved.couplings[0].within_limit(91.), Some(false));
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
    assert_eq!(
        rebuilt.evaluated_couplings().unwrap()[0].within_limit(1.),
        Some(false)
    );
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
    assert_eq!(rules[0].within_limit(0.), None);
    assert_eq!(
        [-1., 8., 9.].map(|v| rules[4].within_limit(v)),
        [Some(true), Some(true), Some(false)]
    );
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
    assert_eq!(rules[4].within_limit(12.), Some(true));
}

#[test]
fn expansion_counts_instances_and_repeated_rules() {
    for (levels, limits) in [(16, 0), (7, 1000)] {
        let mut leaf = def("D0", vec![part("pin")]);
        leaf.couplings = (0..limits)
            .map(|i| {
                coupling(
                    &format!("limit{i}"),
                    CouplingRule::MotionLimit {
                        occurrence: path("pin"),
                        kind: MotionLimitKind::Linear,
                        min: Formula::mm(0.),
                        max: Formula::mm(1.),
                    },
                )
            })
            .collect();
        let mut defs = vec![leaf];
        for i in 1..=levels {
            let prev = format!("D{}", i - 1);
            defs.push(def(
                &format!("D{i}"),
                vec![branch("l", &prev), branch("r", &prev)],
            ));
        }
        let result = base().with_assembly(AssemblyPlan {
            subassemblies: defs,
            occurrences: vec![branch("root", &format!("D{levels}"))],
            couplings: vec![],
        });
        assert!(matches!(
            result,
            Err(ModelError::Assembly(SubassemblyError::TooManyInstances))
        ));
    }
}

#[test]
fn long_cycle_precedes_depth_error() {
    let n = MAX_SUBASSEMBLY_DEPTH + 1;
    let result = base().with_assembly(AssemblyPlan {
        subassemblies: (0..n)
            .map(|i| {
                def(
                    &format!("D{i}"),
                    vec![branch("next", &format!("D{}", (i + 1) % n))],
                )
            })
            .collect(),
        ..Default::default()
    });
    assert!(
        matches!(result, Err(ModelError::Assembly(SubassemblyError::Cycle(keys))) if keys.len() == n+1)
    );
}

#[test]
fn exports_and_graph_report_assembly_loss() {
    use feruscad_files::{StepSchema, graph::FeatureGraph};
    let model = ParametricModel::new(
        key("machine"),
        ModelParts {
            parts: vec![padded_blank()],
            parameters: base().parameters().clone(),
            ..Default::default()
        },
    )
    .unwrap()
    .with_assembly(AssemblyPlan {
        occurrences: vec![part("pin")],
        couplings: vec![coupling(
            "stop",
            CouplingRule::MotionLimit {
                occurrence: path("pin"),
                kind: MotionLimitKind::Linear,
                min: Formula::mm(0.),
                max: of("travel_max"),
            },
        )],
        ..Default::default()
    })
    .unwrap();
    let losses = ["nested_assembly_omitted", "couplings_omitted"];
    for format in [OutputFormat::Step(StepSchema::Ap242), OutputFormat::FreeCad] {
        let name = key("export");
        let built = model
            .with_output(PlannedOutput {
                name: name.clone(),
                format,
            })
            .unwrap()
            .rebuild()
            .unwrap();
        let Err(OutputError::History(why)) = built.write_with_history(&name, HistoryMode::Strict)
        else {
            panic!("expected strict export refusal");
        };
        if format == OutputFormat::FreeCad {
            assert_eq!(why, "nested_assembly_omitted");
        }
        let output = built
            .write_with_history(&name, HistoryMode::AllowFixed)
            .unwrap();
        let graph = FeatureGraph::of_model(&built, &[]).unwrap();
        for why in losses {
            assert!(
                output
                    .transfers
                    .iter()
                    .any(|t| t.outcome == Outcome::Unsupported && t.why == why)
            );
            assert!(
                graph
                    .transfers
                    .iter()
                    .any(|t| t.outcome == "unsupported" && t.why == why)
            );
        }
    }
}

fn requirement(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        check,
        purpose: Purpose::Functional,
        reason: "Check placement".into(),
    }
}

fn clearance() -> Check {
    Check::Clearance {
        between: [key("blank"), key("other")],
        gap: Formula::mm(1.),
        within: Formula::mm(0.1),
        pulled: None,
    }
}

#[test]
fn nested_only_checks_cannot_use_definition_poses() {
    for check in [
        clearance(),
        Check::RestsOn {
            upper: key("blank"),
            lower: key("other"),
            down: PlannedDirection::Cardinal(CardinalAxis::NegZ),
            within: Formula::mm(0.1),
        },
    ] {
        let blank = base().parts()[0].clone();
        let mut other = blank.clone();
        other.name = key("other");
        let model = ParametricModel::new(
            key("pair"),
            ModelParts {
                parts: vec![blank, other],
                requirements: vec![requirement("fit", check)],
                ..Default::default()
            },
        )
        .unwrap();
        let before = model.rebuild().unwrap();
        let nested = model
            .with_assembly(AssemblyPlan {
                occurrences: vec![part("a"), child("b", OccurrenceTarget::Part(key("other")))],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            nested.rebuild().unwrap_err(),
            RebuildError::NestedCheck(key("fit"))
        );
        assert_eq!(
            nested.rebuild_from(&before).unwrap_err(),
            RebuildError::NestedCheck(key("fit"))
        );
    }
}

fn padded_blank() -> PlannedPart {
    use feruscad_kernel::v2;
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("center"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("center"),
            x: Formula::mm(0.),
            y: Formula::mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("center"),
            radius: Formula::mm(2.),
        },
        vec![],
    )
    .unwrap();
    PlannedPart::single(
        key("blank"),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: of("offset"),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}

#[test]
fn local_mates_are_solved_before_reusing_verdicts() {
    use feruscad_kernel::FaceName;
    let mut blank = padded_blank();
    blank.place = Some(PlannedTransform::Translate([
        of("radius"),
        Formula::mm(0.),
        Formula::mm(0.),
    ]));
    let flat = |name: &str| Occurrence {
        name: key(name),
        part: key("blank"),
        place: Placement::STILL,
        is_held: true,
    };
    let model = ParametricModel::new(
        key("pair"),
        ModelParts {
            parts: vec![blank],
            parameters: base().parameters().clone(),
            occurrences: vec![flat("blank"), flat("other")],
            requirements: vec![
                requirement("fit", clearance()),
                requirement("motion", Check::Outside),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    let before = model.rebuild().unwrap();
    let mut stage = def(
        "Stage",
        vec![
            part("base"),
            child("top", OccurrenceTarget::MovingPart(key("blank"))),
        ],
    );
    let face = FaceName::feature("pad");
    stage.mates.push(PlannedMate {
        name: key("lift"),
        stays: OccurrenceFace {
            of: key("base"),
            face: face.end(),
        },
        moves: OccurrenceFace {
            of: key("top"),
            face: face.start(),
        },
        rule: PlannedMateRule::Distance(of("lead")),
    });
    let nested = model
        .with_assembly(AssemblyPlan {
            subassemblies: vec![stage],
            occurrences: vec![branch("unit", "Stage")],
            ..Default::default()
        })
        .unwrap();
    for name in ["offset", "radius", "lead"] {
        let affected = nested.affected_by(&key(name)).unwrap();
        assert!(affected.requirements.contains(&key("motion")));
        if name == "lead" {
            assert!(!affected.requirements.contains(&key("fit")));
        }
    }
    let (built, report) = nested.rebuild_from(&before).unwrap();
    assert!(report.solved_mates);
    assert_eq!(
        built.resolved_assembly().unwrap(),
        nested.rebuild().unwrap().resolved_assembly().unwrap()
    );
    let mut plan = nested.assembly().clone();
    plan.subassemblies[0].couplings.push(coupling(
        "lock",
        CouplingRule::RigidGroup {
            members: vec![path("base"), path("top")],
        },
    ));
    let broken = nested.with_assembly(plan).unwrap();
    let error = broken.rebuild().unwrap_err();
    assert!(matches!(
        error,
        RebuildError::Assembly(SubassemblyError::Coupling(CouplingError::NotRigid(_)))
    ));
    assert_eq!(broken.rebuild_from(&built).unwrap_err(), error);
}

#[test]
fn repeated_mates_consume_the_same_budget_as_occurrences() {
    use feruscad_kernel::FaceName;
    let mut defs = vec![def("D0", vec![part("base"), part("top")])];
    for i in 1..=14 {
        let prev = format!("D{}", i - 1);
        defs.push(def(
            &format!("D{i}"),
            vec![branch("l", &prev), branch("r", &prev)],
        ));
    }
    let model = ParametricModel::new(
        key("machine"),
        ModelParts {
            parts: vec![padded_blank()],
            parameters: base().parameters().clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let mut plan = AssemblyPlan {
        subassemblies: defs,
        occurrences: vec![branch("root", "D14")],
        couplings: vec![coupling(
            "stop",
            CouplingRule::MotionLimit {
                occurrence: path("root"),
                kind: MotionLimitKind::Linear,
                min: Formula::mm(0.),
                max: Formula::mm(1.),
            },
        )],
    };
    assert_eq!((1 << 15) - 1 + 2 * (1 << 14) + 1, MAX_EXPANDED_ITEMS);
    model.with_assembly(plan.clone()).unwrap();
    plan.subassemblies[0].mates.push(PlannedMate {
        name: key("seat"),
        stays: OccurrenceFace {
            of: key("base"),
            face: FaceName::feature("pad").end(),
        },
        moves: OccurrenceFace {
            of: key("top"),
            face: FaceName::feature("pad").start(),
        },
        rule: PlannedMateRule::Coincident,
    });
    assert!(matches!(
        model.with_assembly(plan),
        Err(ModelError::Assembly(SubassemblyError::TooManyInstances))
    ));
}
