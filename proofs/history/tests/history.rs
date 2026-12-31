//! Ties to the complete implementation, including counterexamples to stronger rules

use feruscad_files::parametric::{
    CardinalAxis, Check, FirstFeature, FirstWork, Formula, FormulaError, IntentKind, ItemId, Key,
    Limit, Measurement, ModelError, ModelParts, Origin, Outcome, Parameters, ParametricModel,
    PatternLayout, PatternOp, PlannedAdvancedOp, PlannedDirection, PlannedEdgeFilter,
    PlannedFeature, PlannedInsertStep, PlannedLoop, PlannedPart, PlannedPattern, PlannedPlane,
    PlannedPoint, PlannedProfile2d, PlannedRequirement, PlannedRule, PlannedShape, PlannedShapeOp,
    PlannedSketch, Purpose, Status, StepOrigin, Transfer, Work,
};
use feruscad_kernel::{FaceName, v2};
use feruscad_units::{Dimension, Quantity};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}

#[test]
fn every_three_parameter_graph_agrees_with_path_search() {
    let names = ["a", "b", "c"].map(key);
    for mask in 0..512 {
        let mut reach = [[false; 3]; 3];
        let mut formulas = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let mut f = Formula::number(1.0);
            for (j, other) in names.iter().enumerate() {
                if mask & (1 << (3 * i + j)) != 0 {
                    reach[j][i] = true;
                    f = f + Formula::of(other);
                }
            }
            formulas.push((name.clone(), f));
        }
        for k in 0..3 {
            for i in 0..3 {
                for j in 0..3 {
                    reach[i][j] |= reach[i][k] && reach[k][j];
                }
            }
        }
        let p = Parameters::new(formulas);
        if (0..3).any(|i| reach[i][i]) {
            assert!(matches!(p, Err(FormulaError::Circle { .. })), "{mask}");
        } else {
            let p = p.unwrap();
            for (i, name) in names.iter().enumerate() {
                let found = p.driven_by(name);
                for (j, other) in names.iter().enumerate() {
                    assert_eq!(found.contains(other), i == j || reach[i][j], "{mask}");
                }
            }
        }
    }
}

fn disc(z: f64) -> FirstFeature {
    let radius = key("r");
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("p"),
            near: v2(0.0, 0.0),
        }],
        vec![PlannedRule::At {
            point: key("p"),
            x: Formula::mm(0.0),
            y: Formula::mm(0.0),
        }],
        PlannedLoop::Circle {
            center: key("p"),
            radius: Formula::of(&radius),
        },
        vec![],
    )
    .unwrap();
    FirstFeature {
        name: key("disc"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy_offset(Formula::mm(z)),
            sketch,
            height: Formula::mm(3.0),
            origin: StepOrigin::Inferred,
        },
    }
}

fn requirement(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check,
    }
}

fn design(left: Formula, right: Formula) -> ParametricModel {
    let parameters = Parameters::new(vec![(key("r"), Formula::mm(5.0))]).unwrap();
    disc_design(parameters, left, right)
}

fn disc_design(parameters: Parameters, left: Formula, right: Formula) -> ParametricModel {
    let first = disc(0.0);
    let parts = ModelParts {
        parameters,
        parts: vec![PlannedPart::single(key("part"), first, vec![])],
        requirements: vec![
            requirement(
                "mass",
                Check::Formula {
                    left,
                    limit: Limit::AtLeast,
                    right,
                },
            ),
            requirement("review", Check::Outside),
        ],
        ..ModelParts::default()
    };
    ParametricModel::new(key("test"), parts).unwrap()
}

fn sizes(selected: &str) -> Result<Parameters, FormulaError> {
    Parameters::new(vec![])?.with_choice(
        key("size"),
        vec!["large".into(), "small".into()],
        selected,
    )
}

#[test]
fn choices_require_a_known_selection_and_one_arm_per_label() {
    assert!(matches!(sizes("medium"), Err(FormulaError::Choice(name, _)) if name == key("size")));
    for labels in [
        vec!["large"],
        vec!["large", "large"],
        vec!["large", "medium"],
        vec!["large", "small", "medium"],
    ] {
        let arms = labels
            .into_iter()
            .map(|label| (label.into(), Formula::mm(5.)))
            .collect();
        assert!(matches!(
            sizes("large").unwrap().with_lookup(key("r"), key("size"), arms),
            Err(FormulaError::Choice(name, _)) if name == key("size")
        ));
    }
}

#[test]
fn incremental_rebuild_tracks_choice_inputs_and_current_outside_claims() {
    let parameters = sizes("large")
        .unwrap()
        .with_lookup(
            key("r"),
            key("size"),
            vec![
                ("small".into(), Formula::mm(2.)),
                ("large".into(), Formula::mm(5.)),
            ],
        )
        .unwrap();
    let model = disc_design(parameters, of("r"), Formula::mm(4.));
    assert!(matches!(
        model.with_choice(&key("size"), "medium"),
        Err(ModelError::Formula { why: FormulaError::Choice(name, _), .. }) if name == key("size")
    ));

    let review = key("review");
    let mass = key("mass");
    let part = key("part");
    let previous = model
        .with_claim(&review, "inspection", Ok(()))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(previous.model().status(&mass).unwrap(), &Status::Measured);
    let (same, report) = previous.model().rebuild_from(&previous).unwrap();
    assert_eq!(report.reused_parts, std::slice::from_ref(&part));
    assert_eq!(report.reused_requirements, std::slice::from_ref(&mass));
    assert!(matches!(
        same.model().status(&review),
        Ok(Status::Claimed { .. })
    ));

    let changed = previous.model().with_choice(&key("size"), "small").unwrap();
    let (next, report) = changed.rebuild_from(&previous).unwrap();
    assert_eq!(report.rebuilt_parts, std::slice::from_ref(&part));
    assert!(report.rechecked_requirements.contains(&mass));
    let volume = next.part(&part).unwrap().volume();
    assert!(volume < previous.part(&part).unwrap().volume());
    assert_eq!(
        volume,
        changed.rebuild().unwrap().part(&part).unwrap().volume()
    );
    assert!(matches!(
        next.model().status(&mass),
        Ok(Status::Failed { .. })
    ));
    assert!(matches!(
        next.model().status(&review),
        Ok(Status::Invalidated { .. })
    ));
}

#[test]
fn real_edits_discard_both_kinds_of_answer_and_keep_live_notes() {
    let r = key("r");
    let name = key("mass");
    let part = key("part");
    let model = design(Formula::of(&r), Formula::mm(1.0));
    let built = model.rebuild().unwrap();
    let current = built
        .model()
        .with_claim(&key("review"), "test", Ok(()))
        .unwrap();
    assert_eq!(current.status(&name).unwrap(), &Status::Measured);
    assert!(matches!(
        current.with_claim(&name, "test", Ok(())),
        Err(ModelError::Measured { .. })
    ));
    let changed = current.affected_by(&r).unwrap();
    assert!(
        changed
            .features
            .contains(&(part.clone(), part.clone(), key("disc")))
    );
    assert!(changed.requirements.contains(&name));
    let note = Transfer {
        what: IntentKind::Sketches,
        of: ItemId::Param(current.param_id(&r).unwrap()),
        origin: Origin::Imported,
        outcome: Outcome::Unsupported,
        why: "lost".into(),
    };
    let current = current.with_note(note.clone()).unwrap();
    let next = current
        .with_parameter(&r, Formula::mm(6.0))
        .unwrap()
        .with_parameter_renamed(&r, &key("width"))
        .unwrap();
    assert_eq!(next.requirements().len(), 2);
    assert!(next.requirements().all(|(_, v)| matches!(
        v,
        Status::Invalidated {
            held_before: true,
            ..
        }
    )));
    assert_eq!(
        next.parts()[0].single_body().unwrap().first.origin(),
        Origin::Inferred
    );
    assert!(next.transfers().contains(&note));
    assert_eq!(
        next.transfers()
            .iter()
            .filter(|t| t.outcome == Outcome::Invalidated)
            .count(),
        2
    );
    let extra = PlannedFeature {
        name: key("round"),
        work: Work::Round {
            edges: vec![],
            radius: Formula::mm(1.0),
        },
        origin: StepOrigin::Inferred,
    };
    let added = current.with_feature(&part, extra).unwrap();
    assert!(matches!(
        added.status(&name),
        Ok(Status::Invalidated { .. })
    ));
    let of = ItemId::Feature(added.feature_id(&part, &part, &key("round")).unwrap());
    let lost = Transfer { of, ..note };
    let noted = added.with_note(lost.clone()).unwrap();
    assert!(noted.transfers().contains(&lost));
    let removed = noted.without_feature(&part, &key("round")).unwrap();
    assert!(!removed.transfers().contains(&lost));
}

#[test]
fn limits_of_rounding_protection() {
    let plain = Formula::number;
    let rest = plain(0.3) - plain(0.1) - plain(0.2);
    let p = Parameters::default();
    assert!(p.value_of(&(plain(1.0) / plain(0.0))).is_err());
    assert!(p.value_of(&(plain(1.0) / rest.clone())).unwrap().value < -1e15);
    let holds = |a, b| {
        let built = design(a, b).rebuild().unwrap();
        built.model().status(&key("mass")).unwrap() == &Status::Measured
    };
    assert!(!holds(plain(1.0) / rest.clone(), plain(1.0)));
    assert!(holds(plain(1.0) / (-rest), plain(1.0)));
    let mass = |t| Formula::fixed(Quantity::new(t, Dimension::MASS));
    assert!(!holds(mass(0.0), mass(0.5e-6)));
    assert!(holds(mass(1e6) - mass(1e6), mass(0.5e-6)));
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

#[test]
fn independent_parts_needs_a_reason_and_rebuilds_after_an_edit() {
    let name = key("spares");
    let mut parts = ModelParts {
        parameters: Parameters::new(vec![(key("r"), Formula::mm(5.))]).unwrap(),
        parts: vec![
            PlannedPart::single(key("first"), disc(0.), vec![]),
            PlannedPart::single(key("second"), disc(4.), vec![]),
        ],
        requirements: vec![requirement("spares", Check::IndependentParts)],
        ..Default::default()
    };
    assert!(matches!(
        ParametricModel::new(key("discs"), parts.clone()),
        Err(ModelError::EmptyIndependentReason { by }) if by == name
    ));
    parts.requirements[0].reason = "two spare discs".into();
    let mut conflicting = parts.clone();
    conflicting.requirements.push(requirement(
        "order",
        Check::AssemblyOrder {
            base: vec![key("first")],
            steps: vec![PlannedInsertStep {
                part: key("second"),
                approach: PlannedDirection::Cardinal(CardinalAxis::NegZ),
                distance: Formula::mm(5.),
            }],
        },
    ));
    for _ in 0..2 {
        assert!(matches!(
            ParametricModel::new(key("discs"), conflicting.clone()),
            Err(ModelError::ConflictingAssembly { .. })
        ));
        conflicting.requirements.reverse();
    }
    let built = ParametricModel::new(key("discs"), parts)
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(built.model().status(&name).unwrap(), &Status::Declared);
    assert!(matches!(
        built.model().with_claim(&name, "tester", Ok(())),
        Err(ModelError::Declaration { name: rejected }) if rejected == name
    ));
    let edited = built
        .model()
        .with_parameter(&key("r"), Formula::mm(6.))
        .unwrap();
    assert_eq!(edited.status(&name).unwrap(), &Status::Declared);
    let (rebuilt, report) = edited.rebuild_from(&built).unwrap();
    assert!(report.reused_requirements.is_empty());
    assert!(report.rechecked_requirements.is_empty());
    let (req, status) = rebuilt.model().requirements().next().unwrap();
    assert_eq!(req.check, Check::IndependentParts);
    assert_eq!(req.reason, "two spare discs");
    assert_eq!(status, &Status::Declared);
    assert_eq!(status.answered_by(), None);
}

#[test]
fn every_check_loses_its_answer_even_if_its_inputs_are_unchanged() {
    let mm = Formula::mm;
    let volume = |v| Formula::fixed(Quantity::new(v, Dimension::VOLUME));
    let measured = |measurement, limit, size| Check::Measured {
        part: key("base"),
        measurement,
        limit,
        size,
    };
    let down = PlannedDirection::Cardinal(CardinalAxis::NegZ);
    let face = FaceName::feature("disc");
    let parts = ModelParts {
        parameters: Parameters::new(vec![(key("r"), mm(5.)), (key("travel"), mm(0.15))]).unwrap(),
        parts: vec![
            PlannedPart::single(key("base"), disc(0.), vec![]),
            PlannedPart::single(key("lid"), disc(3.1), vec![]),
        ],
        requirements: vec![
            requirement(
                "radius",
                Check::Formula {
                    left: of("r"),
                    limit: Limit::AtLeast,
                    right: mm(4.),
                },
            ),
            requirement(
                "constant",
                Check::Formula {
                    left: mm(1.),
                    limit: Limit::Equal,
                    right: mm(1.),
                },
            ),
            requirement(
                "width",
                measured(Measurement::SizeX, Limit::AtMost, mm(11.)),
            ),
            requirement(
                "depth",
                measured(Measurement::SizeY, Limit::AtMost, mm(11.)),
            ),
            requirement(
                "height",
                measured(Measurement::SizeZ, Limit::AtMost, mm(3.)),
            ),
            requirement(
                "maximum",
                measured(Measurement::Volume, Limit::AtMost, volume(300.)),
            ),
            requirement(
                "minimum",
                measured(Measurement::Volume, Limit::AtLeast, volume(200.)),
            ),
            requirement(
                "diameter",
                Check::Diameter {
                    part: key("base"),
                    face: face.side(0, 1),
                    limit: Limit::AtLeast,
                    size: mm(9.),
                },
            ),
            requirement(
                "thickness",
                Check::Distance {
                    part: key("base"),
                    between: [face.start(), face.end()],
                    limit: Limit::AtLeast,
                    size: mm(2.),
                },
            ),
            requirement(
                "gap",
                Check::Clearance {
                    between: [key("base"), key("lid")],
                    gap: mm(0.25),
                    within: mm(0.01),
                    pulled: Some([mm(0.), mm(0.), of("travel")]),
                },
            ),
            requirement(
                "support",
                Check::RestsOn {
                    upper: key("lid"),
                    lower: key("base"),
                    down: down.clone(),
                    within: of("travel"),
                },
            ),
            requirement(
                "order",
                Check::AssemblyOrder {
                    base: vec![key("base")],
                    steps: vec![PlannedInsertStep {
                        part: key("lid"),
                        approach: down,
                        distance: of("travel"),
                    }],
                },
            ),
            requirement("review", Check::Outside),
        ],
        ..Default::default()
    };
    let built = ParametricModel::new(key("stack"), parts)
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(
        built.model().status(&key("review")).unwrap(),
        &Status::Unchecked
    );
    let current = built
        .model()
        .with_claim(&key("review"), "tester", Ok(()))
        .unwrap();
    let renamed = current
        .with_parameter_renamed(&key("travel"), &key("stroke"))
        .unwrap();
    let travel = renamed.affected_by(&key("stroke")).unwrap();
    assert!(travel.features.is_empty());
    assert_eq!(
        travel.requirements,
        [key("gap"), key("support"), key("order")].into()
    );
    let affected = current.affected_by(&key("r")).unwrap();
    let edited = current.with_parameter(&key("r"), mm(6.)).unwrap();
    for (req, status) in current.requirements() {
        let name = &req.name;
        assert_eq!(
            affected.requirements.contains(name),
            !matches!(name.as_str(), "constant" | "review"),
            "{name}"
        );
        let next = edited.status(name).unwrap();
        assert!(
            matches!(
                next,
                Status::Invalidated {
                    held_before: true,
                    ..
                }
            ),
            "{name}: {next:?}"
        );
        if req.check == Check::Outside {
            assert!(matches!(status, Status::Claimed { .. }));
            let again = edited.with_claim(name, "tester", Ok(())).unwrap();
            assert!(again.status(name).unwrap().is_open());
        } else {
            assert_eq!(status, &Status::Measured, "{name}");
            for model in [&current, &edited] {
                for answer in [Ok(()), Err("no".to_owned())] {
                    assert!(
                        matches!(model.with_claim(name, "tester", answer), Err(ModelError::Measured {name: rejected}) if &rejected == name)
                    );
                }
            }
        }
    }
    let rebuilt = edited.rebuild().unwrap();
    for name in ["width", "depth", "maximum"] {
        assert!(matches!(
            rebuilt.model().status(&key(name)).unwrap(),
            Status::Failed { .. }
        ));
    }
}

fn feature(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

#[test]
fn integer_equations_drive_patterns_and_survive_renaming() {
    let number = Formula::number;
    let mm = Formula::mm;
    let parameters = Parameters::new(vec![
        (key("count"), of("extra") + number(1.)),
        (key("extra"), number(1.)),
        (key("radius"), mm(3.)),
    ])
    .unwrap()
    .with_integer(&key("count"), 1..=4)
    .unwrap();
    let sketch = PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Ellipse {
            center: [mm(0.), mm(0.)],
            radius_x: of("radius"),
            radius_y: mm(2.),
        })),
        vec![],
    )
    .unwrap();
    let first = FirstFeature {
        name: key("oval"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: mm(2.),
            origin: StepOrigin::Authored,
        },
    };
    let layout = PatternLayout::Linear {
        count: of("count"),
        step: [10., 0., 0.].map(mm),
        centered: false,
    };
    let pattern = feature(
        "array",
        Work::Pattern(PlannedPattern::new(layout, PatternOp::Body)),
    );
    let parts = ModelParts {
        parameters,
        parts: vec![PlannedPart::single(key("row"), first, vec![pattern])],
        requirements: vec![requirement(
            "fits",
            Check::Measured {
                part: key("row"),
                measurement: Measurement::SizeX,
                limit: Limit::AtMost,
                size: mm(20.),
            },
        )],
        ..Default::default()
    };
    let model = ParametricModel::new(key("test"), parts).unwrap();
    let step = |name| (key("row"), key("row"), key(name));
    let changed = model.affected_by(&key("extra")).unwrap();
    assert_eq!(changed.parameters, [key("extra"), key("count")].into());
    assert_eq!(changed.features, [step("array")].into());
    assert_eq!(changed.requirements, [key("fits")].into());
    let renamed = model
        .with_parameter_renamed(&key("radius"), &key("width"))
        .unwrap()
        .with_parameter_renamed(&key("count"), &key("copies"))
        .unwrap();
    assert_eq!(
        renamed.affected_by(&key("width")).unwrap().features,
        [step("oval"), step("array")].into()
    );
    assert_eq!(
        renamed.affected_by(&key("extra")).unwrap().features,
        changed.features
    );
    assert_eq!(
        renamed.parameters().integer_bounds(&key("copies")),
        Some(&(1..=4))
    );
    assert_eq!(renamed.parameters().integer_bounds(&key("count")), None);
    for invalid in [-1., 0.5, 4.] {
        assert!(matches!(
            renamed.with_parameter(&key("extra"), number(invalid)),
            Err(ModelError::Formula {
                why: FormulaError::Integer { min: 1, max: 4, .. },
                ..
            })
        ));
    }
    for count in [1, 2, 4] {
        let edited = renamed
            .with_parameter(&key("extra"), number(f64::from(count - 1)))
            .unwrap();
        edited.check_pattern_counts().unwrap();
        let built = edited.rebuild().unwrap();
        assert_eq!(
            built.model().status(&key("fits")).unwrap() == &Status::Measured,
            count <= 2
        );
        assert!(
            (built.parts()[0].bounds().size().x - (6. + 10. * f64::from(count - 1))).abs() < 1e-6
        );
    }
}

#[test]
fn shape_operation_and_filter_inputs_stay_local_to_their_body() {
    use feruscad_files::parametric::PlannedBody;
    let mm = Formula::mm;
    let parameters = Parameters::new(vec![
        (key("radius"), mm(3.)),
        (key("factor"), Formula::number(2.)),
        (key("pick"), mm(1.)),
    ])
    .unwrap();
    let ball = PlannedBody {
        name: key("ball"),
        first: FirstFeature {
            name: key("stock"),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [20., 0., 0.].map(mm),
                radius: of("radius"),
            }),
        },
        then: vec![feature(
            "scale",
            Work::ShapeOp(PlannedShapeOp::Resize {
                scale: [of("factor"), Formula::number(1.), Formula::number(1.)],
                about: None,
            }),
        )],
    };
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("p"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("p"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center: key("p"),
            width: mm(10.),
            height: mm(10.),
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap();
    let block = PlannedBody {
        name: key("block"),
        first: FirstFeature {
            name: key("stock"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: mm(5.),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![feature(
            "round",
            Work::Advanced(PlannedAdvancedOp::RoundFiltered {
                filter: vec![PlannedEdgeFilter::At([mm(5.), mm(5.), of("pick")])],
                radius: mm(0.5),
            }),
        )],
    };
    let part = PlannedPart::of_bodies(key("part"), ball, vec![block]).unwrap();
    let model = ParametricModel::new(
        key("test"),
        ModelParts {
            parameters,
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap();
    let step = |body, name| (key("part"), key(body), key(name));
    let stock = |body| {
        model
            .feature_id(&key("part"), &key(body), &key("stock"))
            .unwrap()
    };
    assert_ne!(stock("ball"), stock("block"));
    for (input, expected) in [
        ("radius", vec![step("ball", "stock"), step("ball", "scale")]),
        ("factor", vec![step("ball", "scale")]),
        ("pick", vec![step("block", "round")]),
    ] {
        let renamed = model
            .with_parameter_renamed(&key(input), &key("driver"))
            .unwrap();
        assert_eq!(
            renamed.affected_by(&key("driver")).unwrap().features,
            expected.into_iter().collect(),
            "{input}"
        );
        assert_eq!(
            renamed.feature_id(&key("part"), &key("ball"), &key("stock")),
            Some(stock("ball"))
        );
    }
    model.rebuild().unwrap();
}

#[test]
fn counts_are_exact_while_length_and_angle_limits_allow_rounding() {
    let number = Formula::number;
    let mm = Formula::mm;
    let degrees = Formula::degrees;
    let p = Parameters::new(vec![(key("n"), number(3.)), (key("r"), of("n") * mm(2.))])
        .unwrap()
        .with_integer(&key("n"), 1..=5)
        .unwrap();
    assert!(matches!(
        p.integer(&number(3. + 1e-13), 1..=5),
        Err(FormulaError::Integer { .. })
    ));
    assert!(matches!(
        p.integer(&mm(3.), 1..=5),
        Err(FormulaError::Kind { .. })
    ));
    let span = (of("n") * mm(2.)).squared().sqrt().positive_length();
    let angle = degrees(90.) / of("n");
    assert_eq!(
        p.value_of(&span).unwrap(),
        Quantity::new(6., Dimension::LENGTH)
    );
    assert_eq!(
        p.value_of(&angle).unwrap(),
        Quantity::new(30., Dimension::ANGLE)
    );
    assert!((p.value_of(&angle.clone().sin()).unwrap().value - 0.5).abs() < 1e-12);
    assert!(p.value_of(&span.clone().min(angle.clone())).is_err());
    let limit =
        |name: &str, left, limit, right| requirement(name, Check::Formula { left, limit, right });
    let mut requirements = vec![
        limit("relative", of("n"), Limit::AtLeast, number(3. + 1e-12)),
        limit("short", of("n"), Limit::AtLeast, number(3. + 1e-9)),
        limit(
            "minimum",
            span.clone().min(mm(1e9)),
            Limit::AtLeast,
            mm(6.0005),
        ),
    ];
    for (name, value, target) in [
        ("length", span, mm as fn(f64) -> Formula),
        ("angle", angle, degrees),
    ] {
        let exact = p.value_of(&value).unwrap().value;
        let near = target(exact + 0.5e-6);
        requirements.extend([
            limit(name, value.clone(), Limit::AtLeast, near.clone()),
            limit(
                &format!("{name}_exact"),
                value.clone(),
                Limit::GreaterOrEqual,
                near,
            ),
            limit(
                &format!("{name}_far"),
                value,
                Limit::AtLeast,
                target(exact + 2e-6),
            ),
        ]);
    }
    let model = ParametricModel::new(
        key("test"),
        ModelParts {
            parameters: p,
            parts: vec![PlannedPart::single(key("part"), disc(0.), vec![])],
            requirements,
            ..Default::default()
        },
    )
    .unwrap();
    let built = model.rebuild().unwrap();
    for (req, status) in built.model().requirements() {
        let passes = matches!(
            req.name.as_str(),
            "relative" | "minimum" | "length" | "angle"
        );
        assert!(
            matches!(
                (passes, status),
                (true, Status::Measured) | (false, Status::Failed { .. })
            ),
            "{}: {status:?}",
            req.name
        );
    }
}
