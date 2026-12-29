//! Fits, insertion orders and drill heads of the shared model, compared with the kernel

use std::sync::Arc;

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::{
    CardinalAxis, Check, Depth, FirstFeature, FirstWork, Formula, FormulaError, HistoryMode, Key,
    ModelError, ModelParts, Occurrence, OccurrenceFace, OutputError, OutputFormat, Parameters,
    ParametricModel, PlannedBody, PlannedDirection, PlannedDrillHead, PlannedFeature,
    PlannedInsertStep, PlannedLoop, PlannedMate, PlannedMateRule, PlannedOutput, PlannedPart,
    PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch, Purpose,
    RebuildError, Rebuilt, Status, StepOrigin, Support, Work,
};
use feruscad_files::{History, PrimitiveKind, Step};
use feruscad_kernel::trig::sin_cos_degrees;
use feruscad_kernel::{
    BoxPosition, Direction, DrillHead, DrillOptions, FaceName, FeatureErrorKind, Meeting,
    Placement, PlaneName, RoundOptions, Solid, Tolerance, V3, block, cone, cylinder, v2, v3,
};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(size: f64) -> Formula {
    Formula::mm(size)
}

fn centered(x: Formula, y: Formula, outline: impl FnOnce(Key) -> PlannedLoop) -> PlannedSketch {
    let center = key("m");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0.0, 0.0),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x,
            y,
        }],
        outline(center),
        Vec::new(),
    )
    .unwrap()
}

/// A box over a rectangle around a point, from `z` upwards
fn slab(name: &str, at: [f64; 2], size: [Formula; 3], z: Formula) -> PlannedBody {
    let [width, height, tall] = size;
    PlannedBody {
        name: key(name),
        first: FirstFeature {
            name: key(name),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(z),
                sketch: centered(mm(at[0]), mm(at[1]), |center| {
                    PlannedLoop::RoundedRectangle {
                        center,
                        width,
                        height,
                        radius: mm(0.0),
                    }
                }),
                height: tall,
                origin: StepOrigin::Authored,
            },
        },
        then: Vec::new(),
    }
}

fn alone(body: PlannedBody) -> PlannedPart {
    PlannedPart::from_body(body.name.clone(), body)
}

fn cube(name: &str, z: Formula) -> PlannedPart {
    alone(slab(name, [0.0, 0.0], [mm(10.0), mm(10.0), mm(10.0)], z))
}

fn needs(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: "The parts have to fit".into(),
        check,
    }
}

fn planned(
    parameters: &[(&str, f64)],
    parts: Vec<PlannedPart>,
    checks: Vec<(&str, Check)>,
) -> ModelParts {
    let parameters = parameters.iter().map(|&(name, size)| (key(name), mm(size)));
    ModelParts {
        parameters: Parameters::new(parameters.collect()).unwrap(),
        parts,
        requirements: checks.into_iter().map(|(n, own)| needs(n, own)).collect(),
        ..ModelParts::default()
    }
}

fn model(own: ModelParts) -> ParametricModel {
    ParametricModel::new(key("fits"), own).unwrap()
}

fn edited(model: &ParametricModel, name: &str, size: f64) -> Rebuilt {
    let changed = model.with_parameter(&key(name), mm(size)).unwrap();
    changed.rebuild().unwrap()
}

fn holds(built: &Rebuilt, name: &str) -> bool {
    match built.model().status(&key(name)).unwrap() {
        Status::Measured => true,
        Status::Failed { .. } => false,
        other => panic!("{name}: {other:?}"),
    }
}

fn reason(built: &Rebuilt, name: &str) -> String {
    match built.model().status(&key(name)).unwrap() {
        Status::Failed { reason, .. } => reason.clone(),
        other => panic!("{name}: {other:?}"),
    }
}

fn clearance(a: &str, b: &str, gap: Formula, within: Formula) -> Check {
    Check::Clearance {
        between: [key(a), key(b)],
        gap,
        within,
        pulled: None,
    }
}

fn pulled(a: &str, b: &str, gap: Formula, by: [Formula; 3]) -> Check {
    Check::Clearance {
        between: [key(a), key(b)],
        gap,
        within: mm(0.05),
        pulled: Some(by),
    }
}

fn rests(upper: &str, lower: &str, within: Formula) -> Check {
    Check::RestsOn {
        upper: key(upper),
        lower: key(lower),
        down: PlannedDirection::Cardinal(CardinalAxis::NegZ),
        within,
    }
}

fn goes_down(part: &str, distance: Formula) -> PlannedInsertStep {
    PlannedInsertStep {
        part: key(part),
        approach: PlannedDirection::Cardinal(CardinalAxis::NegZ),
        distance,
    }
}

fn order(base: &[&str], steps: Vec<PlannedInsertStep>) -> Check {
    Check::AssemblyOrder {
        base: base.iter().map(|name| key(name)).collect(),
        steps,
    }
}

#[test]
fn a_clearance_agrees_with_the_gap_that_the_kernel_measures() {
    let own = planned(
        &[("lift", 0.3), ("gap", 0.3), ("within", 0.05), ("up", 1.0)],
        vec![cube("low", mm(0.0)), cube("high", mm(10.0) + of("lift"))],
        vec![
            ("apart", clearance("low", "high", of("gap"), of("within"))),
            (
                "pulled",
                pulled("low", "high", mm(1.3), [mm(0.0), mm(0.0), of("up")]),
            ),
        ],
    );
    let model = model(own);
    let size = v3(10.0, 10.0, 10.0);
    let low = block(size, BoxPosition::Center(v3(0.0, 0.0, 5.0))).unwrap();
    for lift in [-10.0, -1.0, 0.0, 0.2, 0.25, 0.3, 0.35, 0.4, 5.0] {
        let built = edited(&model, "lift", lift);
        for (name, up, gap) in [("apart", 0.0, 0.3), ("pulled", 1.0, 1.3)] {
            let high = v3(0.0, 0.0, 15.0 + lift + up);
            let high = block(size, BoxPosition::Center(high)).unwrap();
            let wanted = match low.meeting(&high).unwrap() {
                Meeting::Apart { gap: own } => (own - gap).abs() <= 0.05 + 1e-7,
                Meeting::Overlaps { .. } | Meeting::Unclear => false,
            };
            assert_eq!(holds(&built, name), wanted, "{name} at {lift}");
        }
    }
    for (name, size, apart, pulled) in [
        ("gap", 0.4, false, true),
        ("within", 0.2, true, true),
        ("up", 2.0, true, false),
    ] {
        let built = edited(&model, name, size);
        assert_eq!(holds(&built, "apart"), apart, "{name}");
        assert_eq!(holds(&built, "pulled"), pulled, "{name}");
    }
    let far = edited(&model, "lift", 5.0);
    assert!(reason(&far, "apart").contains("low and high are 5 mm apart"));
    let sunk = edited(&model, "lift", -1.0);
    assert!(reason(&sunk, "apart").contains("low and high share 100 mm³"));
}

#[test]
fn a_gap_that_nobody_can_measure_is_not_called_contact() {
    let own = planned(
        &[("lift", 0.0000005)],
        vec![cube("low", mm(0.0)), cube("high", mm(10.0) + of("lift"))],
        vec![("apart", clearance("low", "high", mm(0.3), mm(0.05)))],
    );
    let model = model(own);
    let size = v3(10.0, 10.0, 10.0);
    let cube_at = |z| block(size, BoxPosition::Center(v3(0.0, 0.0, z))).unwrap();
    let met = cube_at(5.0).meeting(&cube_at(15.0000005)).unwrap();
    assert_eq!(met, Meeting::Unclear);
    for lift in [0.0000005, 0.0] {
        let why = reason(&edited(&model, "lift", lift), "apart");
        assert!(
            why.starts_with("the gap between low and high cannot be determined at (")
                && why.ends_with("expected a gap of 0.25 to 0.35 mm"),
            "{why}"
        );
        assert!(!why.contains("touch"), "{why}");
    }
}

#[test]
fn a_part_rests_only_where_something_holds_it() {
    let down = |axis, within| Check::RestsOn {
        upper: key("high"),
        lower: key("low"),
        down: axis,
        within,
    };
    let own = planned(
        &[("lift", 0.0), ("within", 0.05), ("lean", 0.0)],
        vec![cube("low", mm(0.0)), cube("high", mm(10.0) + of("lift"))],
        vec![
            ("rests", rests("high", "low", of("within"))),
            ("hangs", rests("low", "high", of("within"))),
            (
                "leans",
                down(
                    PlannedDirection::Vector([of("lean"), mm(0.0), mm(-1.0)]),
                    mm(0.05),
                ),
            ),
        ],
    );
    let model = model(own);
    for (lift, wanted) in [(0.0, true), (0.04, true), (0.2, false), (-0.5, false)] {
        let built = edited(&model, "lift", lift);
        assert_eq!(holds(&built, "rests"), wanted, "{lift}");
        assert_eq!(holds(&built, "leans"), wanted, "{lift}");
        assert!(!holds(&built, "hangs"), "{lift}");
    }
    assert!(holds(
        &model
            .with_parameter(&key("within"), mm(0.3))
            .unwrap()
            .with_parameter(&key("lift"), mm(0.2))
            .unwrap()
            .rebuild()
            .unwrap(),
        "rests"
    ));
    assert!(reason(&edited(&model, "lift", 0.2), "rests").contains("goes down by 0.2 mm"));
    assert!(
        reason(&edited(&model, "lift", -0.5), "rests")
            .contains("nothing proves that high and low do not overlap")
    );
    assert!(reason(&edited(&model, "lift", 0.0), "hangs").contains("nothing holds it"));
    // sideways it slides off
    assert!(!holds(&edited(&model, "lean", 1000.0), "leans"));
}

/// A box with a room, a block that fills it but for `play` on each side, and a lid on top
fn enclosure(checks: Vec<(&str, Check)>) -> ParametricModel {
    let mut base = slab("base", [0.0, 0.0], [mm(40.0), mm(40.0), mm(20.0)], mm(0.0));
    base.then.push(PlannedFeature {
        name: key("room"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("base").end()),
            sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::RoundedRectangle {
                center,
                width: mm(36.0),
                height: mm(36.0),
                radius: mm(0.0),
            }),
            depth: Depth::Blind(mm(18.0)),
        },
    });
    let wide = mm(36.0) - of("play") * 2.0;
    model(planned(
        &[("play", 0.3), ("travel", 15.0)],
        vec![
            alone(base),
            alone(slab(
                "inner",
                [0.0, 0.0],
                [wide.clone(), wide, mm(10.0)],
                mm(2.0),
            )),
            alone(slab(
                "lid",
                [0.0, 0.0],
                [mm(40.0), mm(40.0), mm(3.0)],
                mm(20.0),
            )),
            alone(slab(
                "roof",
                [0.0, 0.0],
                [mm(9.0), mm(9.0), mm(1.0)],
                mm(40.0),
            )),
        ],
        checks,
    ))
}

#[test]
fn an_order_follows_the_parts_that_are_already_there() {
    let model = enclosure(vec![
        (
            "works",
            order(
                &["base"],
                vec![goes_down("inner", mm(40.0)), goes_down("lid", mm(40.0))],
            ),
        ),
        (
            "shut",
            order(
                &["base"],
                vec![goes_down("lid", mm(40.0)), goes_down("inner", mm(40.0))],
            ),
        ),
        (
            "under_roof",
            order(&["base", "roof"], vec![goes_down("lid", of("travel"))]),
        ),
        (
            "through_the_wall",
            order(
                &["base"],
                vec![PlannedInsertStep {
                    part: key("inner"),
                    approach: PlannedDirection::Vector([mm(1.0), mm(0.0), mm(0.0)]),
                    distance: mm(50.0),
                }],
            ),
        ),
    ]);
    let built = model.rebuild().unwrap();
    assert!(holds(&built, "works"));
    assert!(holds(&built, "under_roof"));
    // the bottom of the block at 2 mm has to pass the top of the lid at 23 mm
    let shut = reason(&built, "shut");
    assert!(
        shut.starts_with("step 2, inner: it meets lid 21 mm before its place"),
        "{shut}"
    );
    assert!(!holds(&built, "through_the_wall"));
    // from above the roof, the lid runs into it
    let long = edited(&model, "travel", 30.0);
    assert!(holds(&long, "works"));
    assert!(reason(&long, "under_roof").contains("meets roof 21 mm before"));
    // a block that is wider than the room does not go in
    let tight = edited(&model, "play", -0.5);
    assert!(reason(&tight, "works").starts_with("step 1, inner: it meets base"));
    for affected in ["play", "travel"] {
        let found = model.affected_by(&key(affected)).unwrap().requirements;
        let names: Vec<_> = found.iter().map(Key::as_str).collect();
        let wanted: &[&str] = match affected {
            "play" => &["shut", "through_the_wall", "works"],
            _ => &["under_roof"],
        };
        assert_eq!(names, wanted, "{affected}");
    }
}

fn there(name: &str, part: &str, is_held: bool) -> Occurrence {
    Occurrence {
        name: key(name),
        part: key(part),
        place: Placement::STILL,
        is_held,
    }
}

fn above(
    name: &str,
    [low, below]: [&str; 2],
    [high, part]: [&str; 2],
    gap: Formula,
) -> PlannedMate {
    let side = |own: &str, face| OccurrenceFace { of: key(own), face };
    PlannedMate {
        name: key(name),
        stays: side(low, FaceName::feature(below).end()),
        moves: side(high, FaceName::feature(part).start()),
        rule: PlannedMateRule::Distance(gap),
    }
}

#[test]
fn a_mate_that_moves_a_part_reaches_every_check_about_it() {
    let own = ModelParts {
        occurrences: vec![
            there("ground", "cube", true),
            there("middle", "cube", false),
            there("top", "cube", false),
            there("post", "post", true),
        ],
        mates: vec![
            above("first", ["ground", "cube"], ["middle", "cube"], of("lift")),
            above("second", ["middle", "cube"], ["top", "cube"], mm(0.5)),
        ],
        ..planned(
            &[("lift", 0.3)],
            vec![
                cube("cube", mm(0.0)),
                alone(slab(
                    "post",
                    [20.0, 0.0],
                    [mm(5.0), mm(5.0), mm(60.0)],
                    mm(0.0),
                )),
            ],
            vec![
                ("gap", clearance("ground", "middle", mm(0.3), mm(0.05))),
                ("next", clearance("middle", "top", mm(0.5), mm(0.05))),
                ("far", clearance("ground", "top", mm(10.8), mm(0.05))),
                ("rests", rests("middle", "ground", mm(0.35))),
                (
                    "goes_in",
                    order(&["ground"], vec![goes_down("top", mm(5.0))]),
                ),
                ("still", clearance("ground", "post", mm(12.5), mm(0.05))),
            ],
        )
    };
    let model = model(own);
    let built = model.rebuild().unwrap();
    let names = ["gap", "next", "far", "rests", "goes_in", "still"];
    assert!(names.iter().all(|name| holds(&built, name)));

    let affected = model.affected_by(&key("lift")).unwrap();
    assert!(affected.features.is_empty());
    let found: Vec<_> = affected.requirements.iter().map(Key::as_str).collect();
    assert_eq!(found, ["far", "gap", "goes_in", "next", "rests"]);

    let changed = built.model().with_parameter(&key("lift"), mm(2.0)).unwrap();
    for name in names {
        let status = changed.status(&key(name)).unwrap();
        assert!(
            matches!(status, Status::Invalidated { held_before: true, by_change, .. } if by_change == "lift = 2mm"),
            "{name}: {status:?}"
        );
    }
    let moved = changed.rebuild().unwrap();
    for (name, wanted) in names
        .into_iter()
        .zip([false, true, false, false, true, true])
    {
        assert_eq!(holds(&moved, name), wanted, "{name}");
    }
    let back = edited(moved.model(), "lift", 0.3);
    assert!(names.iter().all(|name| holds(&back, name)));
}

#[test]
fn all_bodies_of_a_part_count_as_one() {
    let sizes = || [mm(10.0), mm(10.0), mm(10.0)];
    let table = PlannedPart::new_bodies(
        key("table"),
        vec![
            slab("left", [0.0, 0.0], sizes(), mm(0.0)),
            slab(
                "right",
                [20.0, 0.0],
                [mm(10.0), mm(10.0), of("tall")],
                mm(0.0),
            ),
        ],
    )
    .unwrap();
    let plate = alone(slab(
        "plate",
        [10.0, 0.0],
        [mm(30.0), mm(10.0), mm(2.0)],
        mm(10.2),
    ));
    let model = model(planned(
        &[("tall", 10.0)],
        vec![table, plate],
        vec![
            ("gap", clearance("table", "plate", mm(0.2), mm(0.05))),
            ("rests", rests("plate", "table", mm(0.05))),
            (
                "goes_on",
                order(&["table"], vec![goes_down("plate", mm(20.0))]),
            ),
        ],
    ));
    let low = model.rebuild().unwrap();
    assert_eq!(
        [true, false, true],
        ["gap", "rests", "goes_on"].map(|n| holds(&low, n))
    );
    // only the second body grows
    let near = edited(&model, "tall", 10.19);
    assert_eq!(
        [false, true, true],
        ["gap", "rests", "goes_on"].map(|n| holds(&near, n))
    );
    let sunk = edited(&model, "tall", 11.0);
    assert_eq!(
        [false; 3],
        ["gap", "rests", "goes_on"].map(|n| holds(&sunk, n))
    );
}

#[test]
fn every_size_of_a_check_drives_it_and_follows_a_new_name() {
    let vector = |[x, y, z]: [&str; 3]| PlannedDirection::Vector([of(x), of(y), of(z)]);
    let sizes = [
        "gap", "off", "px", "py", "pz", "dx", "dy", "dz", "drop", "ax", "ay", "az", "way",
    ];
    let checks = vec![
        (
            "clearance",
            Check::Clearance {
                between: [key("low"), key("high")],
                gap: of("gap"),
                within: of("off"),
                pulled: Some([of("px"), of("py"), of("pz")]),
            },
        ),
        (
            "rests",
            Check::RestsOn {
                upper: key("high"),
                lower: key("low"),
                down: vector(["dx", "dy", "dz"]),
                within: of("drop"),
            },
        ),
        (
            "order",
            Check::AssemblyOrder {
                base: vec![key("low")],
                steps: vec![PlannedInsertStep {
                    part: key("high"),
                    approach: vector(["ax", "ay", "az"]),
                    distance: of("way"),
                }],
            },
        ),
    ];
    let parts = vec![cube("low", mm(0.0)), cube("high", mm(10.0))];
    let model = model(planned(&sizes.map(|name| (name, 1.0)), parts, checks));
    let owner = |row: usize| {
        ["clearance", "rests", "order"][if row < 5 { 0 } else { usize::from(row > 8) + 1 }]
    };
    for (row, name) in sizes.into_iter().enumerate() {
        let found = model.affected_by(&key(name)).unwrap();
        assert!(found.features.is_empty());
        let found: Vec<_> = found.requirements.iter().map(Key::as_str).collect();
        assert_eq!(found, [owner(row)], "{name}");
        let renamed = model
            .with_parameter_renamed(&key(name), &key("other"))
            .unwrap();
        let known: Vec<_> = renamed
            .requirements()
            .filter(|(own, _)| own.check.parameters().contains(&key("other")))
            .map(|(own, _)| own.name.to_string())
            .collect();
        assert_eq!(known, [owner(row)], "{name}");
    }
    let graph = FeatureGraph::of_model(&model.rebuild().unwrap(), &[]).unwrap();
    let texts: Vec<_> = graph
        .requirements
        .iter()
        .map(|own| own.check.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "gap between low and high with high moved by (px, py, pz) == gap ± off",
            "high rests on low within drop towards (dx, dy, dz)",
            "goes together from low, then high over way towards (ax, ay, az)",
        ]
    );
}

#[test]
fn a_check_names_placed_parts_that_differ() {
    let refused = |check: Check| {
        let parts = ["low", "high", "side"].map(|name| cube(name, mm(0.0)));
        let own = planned(&[], parts.into(), vec![("fit", check)]);
        ParametricModel::new(key("fits"), own).unwrap_err()
    };
    let step = |name| goes_down(name, mm(1.0));
    for check in [
        clearance("low", "none", mm(1.0), mm(0.1)),
        clearance("none", "low", mm(1.0), mm(0.1)),
        rests("none", "low", mm(0.0)),
        rests("low", "none", mm(0.0)),
        order(&["none"], vec![step("high")]),
        order(&["low"], vec![step("none")]),
    ] {
        let why = refused(check);
        assert!(
            matches!(&why, ModelError::Missing { name, .. } if name == "part none"),
            "{why}"
        );
    }
    for check in [
        clearance("low", "low", mm(1.0), mm(0.1)),
        rests("low", "low", mm(0.0)),
        order(&["low", "low"], vec![step("high")]),
        order(&["low"], vec![step("low")]),
        order(&["high"], vec![step("low"), step("side"), step("low")]),
    ] {
        let why = refused(check);
        assert!(
            matches!(&why, ModelError::Repeated { name, .. } if *name == key("low")),
            "{why}"
        );
    }
    let empty = |check| match refused(check) {
        ModelError::EmptyOrder { what, .. } => what,
        why => panic!("{why}"),
    };
    assert_eq!(empty(order(&[], vec![step("high")])), "base");
    assert_eq!(empty(order(&["low"], vec![])), "steps");
    for size in [f64::NAN, f64::INFINITY] {
        for check in [
            clearance("low", "high", mm(size), mm(0.1)),
            clearance("low", "high", mm(1.0), mm(size)),
            rests("low", "high", mm(size)),
            order(&["low"], vec![goes_down("high", mm(size))]),
        ] {
            assert!(matches!(refused(check), ModelError::Formula { .. }));
        }
    }
    let angle = clearance("low", "high", Formula::degrees(1.0), mm(0.1));
    assert!(matches!(
        refused(angle),
        ModelError::Formula {
            why: FormulaError::Kind { .. },
            ..
        }
    ));
    // with occurrences, the name of a part says nothing about a place
    let own = ModelParts {
        occurrences: vec![there("one", "low", true), there("two", "low", true)],
        ..planned(
            &[],
            vec![cube("low", mm(0.0))],
            vec![("fit", clearance("one", "low", mm(1.0), mm(0.1)))],
        )
    };
    let why = ParametricModel::new(key("fits"), own).unwrap_err();
    assert!(
        matches!(&why, ModelError::Missing { name, .. } if name == "occurrence low"),
        "{why}"
    );
}

#[test]
fn limits_that_prove_nothing_fail_instead_of_passing() {
    let built = |check| {
        let parts = vec![cube("low", mm(0.0)), cube("high", mm(10.0))];
        let own = planned(&[], parts, vec![("fit", check)]);
        reason(&model(own).rebuild().unwrap(), "fit")
    };
    let gap = |gap, within| built(clearance("low", "high", mm(gap), mm(within)));
    assert!(gap(-0.1, 0.05).contains("parts that touch would pass"));
    assert!(gap(0.05, 0.05).contains("parts that touch would pass"));
    assert!(gap(0.3, 0.0).contains("more than 0 mm"));
    assert!(gap(0.3, -0.1).contains("more than 0 mm"));
    assert!(built(rests("high", "low", mm(-0.1))).contains("0 mm or more"));
    assert!(built(rests("high", "low", mm(2e6))).contains("at most 1 km"));
    let steps = |distance| built(order(&["low"], vec![goes_down("high", mm(distance))]));
    for distance in [0.0, -5.0, 2e6] {
        let why = steps(distance);
        assert!(why.contains("more than 0 mm"), "{distance}: {why}");
        assert!(why.contains("at most 1 km"), "{distance}: {why}");
    }
    let nowhere = PlannedDirection::Vector([mm(0.0), mm(0.0), mm(0.0)]);
    let lost = built(Check::RestsOn {
        upper: key("high"),
        lower: key("low"),
        down: nowhere,
        within: mm(0.05),
    });
    assert!(!lost.is_empty());
}

fn counterbore() -> PlannedDrillHead {
    PlannedDrillHead::Counterbore {
        radius: of("head"),
        depth: of("seat"),
    }
}

fn countersink() -> PlannedDrillHead {
    PlannedDrillHead::Countersink {
        radius: of("head"),
        angle: of("angle"),
    }
}

fn drilled(depth: Option<Formula>, head: PlannedDrillHead) -> ParametricModel {
    let stock = slab(
        "plate",
        [0.0, 0.0],
        [mm(30.0), mm(30.0), of("thick")],
        mm(0.0),
    );
    drilled_in(stock, depth, head)
}

fn drilled_in(
    mut plate: PlannedBody,
    depth: Option<Formula>,
    head: PlannedDrillHead,
) -> ParametricModel {
    plate.then.push(PlannedFeature {
        name: key("hole"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("plate").end()),
            sketch: centered(of("x"), mm(1.0), |center| PlannedLoop::Circle {
                center,
                radius: of("bore"),
            }),
            depth: Depth::Drill { depth, head },
        },
    });
    let sizes = [
        ("thick", 12.0),
        ("x", 2.0),
        ("bore", 3.0),
        ("deep", 9.0),
        ("head", 6.0),
        ("seat", 4.0),
    ];
    let mut own = planned(&sizes, vec![alone(plate)], Vec::new());
    let angle = (key("angle"), Formula::degrees(90.0));
    let formulas = own.parameters.formulas().iter().cloned();
    own.parameters = Parameters::new(formulas.chain([angle]).collect()).unwrap();
    own.outputs = vec![PlannedOutput {
        name: key("cad"),
        format: OutputFormat::FreeCad,
    }];
    model(own)
}

fn size_of(model: &ParametricModel, name: &str) -> f64 {
    model.parameters().value(&key(name)).unwrap().value
}

/// The same hole straight from the kernel
fn drilled_by_kernel(model: &ParametricModel, is_blind: bool, is_sink: bool) -> Solid {
    let size = |name| size_of(model, name);
    let built = model.rebuild().unwrap();
    let stock = built.parts()[0]
        .single_body()
        .unwrap()
        .stage_solid(0)
        .unwrap();
    assert!((stock.volume() - 900.0 * size("thick")).abs() < 1e-9);
    let radius = size("head");
    let options = DrillOptions {
        at: v3(size("x"), 1.0, size("thick")),
        axis: Direction::Z.reversed(),
        radius: size("bore"),
        depth: is_blind.then(|| size("deep")),
        head: if is_sink {
            DrillHead::Countersink {
                radius,
                degrees: size("angle"),
            }
        } else {
            DrillHead::Counterbore {
                radius,
                depth: size("seat"),
            }
        },
        tolerance: Tolerance::STANDARD,
    };
    let made = stock.drill(&options).unwrap();
    made.with_new_faces_named("hole", stock).unwrap()
}

/// The solid that the steps of a history describe
fn replayed(history: &History) -> Solid {
    match history.step() {
        Step::Prism(own) => {
            let sheet = own.drawing.as_ref().clone().on(own.plane);
            sheet.extrude(own.height, Tolerance::STANDARD).unwrap()
        }
        Step::Primitive(own) => {
            let made = match own.kind {
                PrimitiveKind::Cylinder { radius, height } => {
                    cylinder(radius, height, RoundOptions::default())
                }
                PrimitiveKind::Cone {
                    bottom,
                    top,
                    height,
                } => cone(bottom, top, height, RoundOptions::default()),
                other => panic!("{other:?}"),
            };
            made.unwrap().moved(own.place.map()).unwrap()
        }
        Step::Cut { base, tools, .. } => tools.iter().fold(replayed(base), |made, tool| {
            made.cut(&replayed(tool)).unwrap()
        }),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_headed_drill_rebuilds_as_the_kernel_drills() {
    let edits = [
        ("thick", 16.0),
        ("x", -4.0),
        ("bore", 2.0),
        ("bore", 4.5),
        ("deep", 7.0),
        ("head", 5.0),
        ("head", 8.0),
        ("seat", 1.5),
        ("seat", 8.5),
        ("angle", 60.0),
        ("angle", 120.0),
    ];
    for is_blind in [false, true] {
        for is_sink in [false, true] {
            let head = if is_sink {
                countersink()
            } else {
                counterbore()
            };
            let first = drilled(is_blind.then(|| of("deep")), head);
            let changed = edits.map(|(name, size)| {
                let size = if name == "angle" {
                    Formula::degrees(size)
                } else {
                    mm(size)
                };
                first.with_parameter(&key(name), size).unwrap()
            });
            for model in std::iter::once(&first).chain(&changed) {
                let built = model.rebuild().unwrap();
                let body = built.parts()[0].single_body().unwrap();
                let wanted = drilled_by_kernel(model, is_blind, is_sink);
                let own = &body.solid;
                assert_eq!(own.volume(), wanted.volume());
                assert_eq!(own.bounds(), wanted.bounds());
                assert_eq!(own.triangle_count(), wanted.triangle_count());
                assert_eq!(own.face_names(), wanted.face_names());
                assert_eq!(**own, wanted);
                // facets of the tools can lie a little apart, so this is not exact
                let steps = replayed(&body.history);
                assert!(
                    (steps.volume() - wanted.volume()).abs() < 1.0,
                    "{} and {}",
                    steps.volume(),
                    wanted.volume()
                );
            }
            let driven: Vec<_> = ["bore", "head", "deep", "seat", "angle"]
                .into_iter()
                .filter(|name| {
                    let found = first.affected_by(&key(name)).unwrap().features;
                    found.contains(&(key("plate"), key("plate"), key("hole")))
                })
                .collect();
            let mut wanted = vec!["bore", "head"];
            wanted.extend(is_blind.then_some("deep"));
            wanted.push(if is_sink { "angle" } else { "seat" });
            assert_eq!(driven, wanted);
            let renamed = first
                .with_parameter_renamed(&key("head"), &key("wide"))
                .unwrap();
            assert!(renamed.rebuild().is_ok());
        }
    }
}

#[test]
fn a_drill_head_that_cannot_be_cut_is_refused() {
    let why = |model: &ParametricModel, name: &str, size: Formula| {
        let changed = model.with_parameter(&key(name), size).unwrap();
        changed.rebuild().unwrap_err()
    };
    let is_kind = |why: RebuildError, wanted: FeatureErrorKind| {
        assert!(
            matches!(&why, RebuildError::Drill { why, .. } if why.kind == wanted),
            "{why}"
        );
    };
    let bore = drilled(Some(of("deep")), counterbore());
    let sink = drilled(Some(of("deep")), countersink());
    for size in [0.0, -1.0] {
        for (model, name, label) in [
            (&bore, "head", "head radius"),
            (&bore, "seat", "head depth"),
            (&sink, "head", "head radius"),
        ] {
            let why = why(model, name, mm(size));
            assert!(
                matches!(&why, RebuildError::NoSize { size, .. } if *size == label),
                "{why}"
            );
        }
    }
    for model in [&bore, &sink] {
        for size in [2.0, 3.0] {
            is_kind(why(model, "head", mm(size)), FeatureErrorKind::BadSize);
        }
    }
    // the step would lie below the floor of the hole
    is_kind(why(&bore, "seat", mm(9.5)), FeatureErrorKind::BadSize);
    for degrees in [-90.0, 0.0, 180.0, 200.0] {
        let why = why(&sink, "angle", Formula::degrees(degrees));
        is_kind(why, FeatureErrorKind::BadAngle);
    }
    for size in [mm(f64::NAN), Formula::degrees(1.0)] {
        assert!(bore.with_parameter(&key("seat"), size).is_err());
    }
}

/// A round boss on a plate, or the plate alone, with a drill from a support of its own
fn headed(
    on: Support,
    depth: Option<Formula>,
    head: PlannedDrillHead,
    extra: Vec<PlannedFeature>,
) -> ParametricModel {
    let mut plate = slab(
        "plate",
        [0.0, 0.0],
        [mm(30.0), mm(30.0), of("thick")],
        mm(0.0),
    );
    plate.then = extra;
    plate.then.push(PlannedFeature {
        name: key("hole"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on,
            sketch: centered(of("x"), mm(0.0), |center| PlannedLoop::Circle {
                center,
                radius: mm(3.0),
            }),
            depth: Depth::Drill { depth, head },
        },
    });
    let sizes = [("thick", 12.0), ("wide", 8.0), ("x", 0.0)];
    model(planned(&sizes, vec![alone(plate)], Vec::new()))
}

fn heads() -> [PlannedDrillHead; 2] {
    [
        PlannedDrillHead::Counterbore {
            radius: mm(6.0),
            depth: mm(4.0),
        },
        PlannedDrillHead::Countersink {
            radius: mm(6.0),
            angle: Formula::degrees(90.0),
        },
    ]
}

fn rebuilt_with(
    model: &ParametricModel,
    name: &str,
    size: f64,
) -> Result<Arc<Solid>, RebuildError> {
    let changed = model.with_parameter(&key(name), mm(size)).unwrap();
    let built = changed.rebuild()?;
    Ok(Arc::clone(&built.parts()[0].single_body().unwrap().solid))
}

#[test]
fn stock_that_leaves_the_mouth_never_loses_the_drill_head() {
    let datum = || Support::Plane(PlannedPlane::xy_offset(mm(12.0)));
    let top = || Support::Face(FaceName::feature("plate").end());
    for depth in [None, Some(mm(11.0))] {
        for head in heads() {
            let fixed = headed(datum(), depth.clone(), head.clone(), Vec::new());
            let nominal = rebuilt_with(&fixed, "thick", 12.0).unwrap();
            assert!(!nominal.contains(v3(5.0, 0.0, 11.9)));
            // at 9 mm a part of the head would be left, and below 8 mm only the shaft
            for thick in [11.9, 9.0, 8.0, 6.0, 2.0] {
                let why = rebuilt_with(&fixed, "thick", thick).unwrap_err();
                assert!(
                    matches!(&why, RebuildError::LostHead { of } if of == "hole of plate"),
                    "{thick}: {why}"
                );
            }
            for thick in [12.5, 16.0] {
                let why = rebuilt_with(&fixed, "thick", thick).unwrap_err();
                assert!(
                    matches!(&why, RebuildError::Drill { why, .. } if why.kind == FeatureErrorKind::Buried),
                    "{thick}: {why}"
                );
            }
            let hosted = headed(top(), depth.clone(), head, Vec::new());
            for thick in [12.0, 13.0, 16.0] {
                let made = rebuilt_with(&hosted, "thick", thick).unwrap();
                assert!(!made.contains(v3(5.0, 0.0, thick - 0.1)), "{thick}");
                assert!(made.contains(v3(5.0, 0.0, thick - 4.5)), "{thick}");
                assert!(!made.contains(v3(2.0, 0.0, thick - 10.0)), "{thick}");
            }
        }
    }
}

#[test]
fn a_head_over_the_edge_of_its_stock_still_cuts_what_is_there() {
    for head in heads() {
        let model = headed(
            Support::Face(FaceName::feature("plate").end()),
            Some(mm(8.0)),
            head,
            Vec::new(),
        );
        // the plate ends at 15 mm: the axis is on it, then beside it
        for x in [13.0, 16.0] {
            let made = rebuilt_with(&model, "x", x).unwrap();
            assert!(!made.contains(v3(x - 5.0, 0.0, 11.9)), "{x}");
            assert!(made.contains(v3(x - 5.0, 0.0, 7.5)), "{x}");
        }
        let why = rebuilt_with(&model, "x", 40.0).unwrap_err();
        assert!(
            matches!(&why, RebuildError::Drill { why, .. } if why.kind == FeatureErrorKind::Missed),
            "{why}"
        );
    }
}

/// A round boss on the plate, whose radius is a parameter
fn boss(height: f64) -> PlannedFeature {
    PlannedFeature {
        name: key("boss"),
        origin: StepOrigin::Authored,
        work: Work::Pad {
            on: Support::Face(FaceName::feature("plate").end()),
            sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                center,
                radius: of("wide"),
            }),
            height: mm(height),
        },
    }
}

fn is_lost(made: Result<Arc<Solid>, RebuildError>) -> bool {
    match made {
        Ok(_) => false,
        Err(RebuildError::LostHead { of }) => of == "hole of plate",
        Err(why) => panic!("{why}"),
    }
}

#[test]
fn a_boss_has_to_be_wider_than_the_drill_head() {
    // above the plate, the head ends in the plate under a boss of 2 mm, and in the air under 6 mm
    for height in [2.0, 6.0] {
        for depth in [None, Some(mm(11.0))] {
            for head in heads() {
                let datum = Support::Plane(PlannedPlane::xy_offset(mm(12.0 + height)));
                let face = Support::Face(FaceName::feature("boss").end());
                for on in [datum, face] {
                    let model = headed(on, depth.clone(), head.clone(), vec![boss(height)]);
                    for wide in [8.0, 6.5] {
                        let made = rebuilt_with(&model, "wide", wide).unwrap();
                        assert!(!made.contains(v3(5.8, 0.0, 11.9 + height)), "{wide}");
                        assert!(made.contains(v3(6.2, 0.0, 11.9 + height)), "{wide}");
                    }
                    // the hole takes a boss of 2 mm away, and the head one of 5 mm. Either way, no
                    // head of 6 mm is left at the mouth
                    for wide in [2.0, 3.0, 5.0] {
                        let made = rebuilt_with(&model, "wide", wide);
                        assert!(is_lost(made), "{height} {wide}");
                    }
                }
            }
        }
    }
}

#[test]
fn stock_a_hair_below_the_mouth_already_shortens_the_head() {
    for depth in [None, Some(mm(11.0))] {
        for head in heads() {
            let on = Support::Plane(PlannedPlane::xy_offset(mm(12.0)));
            let model = headed(on, depth.clone(), head, Vec::new());
            for thick in [11.999, 11.99, 11.985, 11.98] {
                assert!(is_lost(rebuilt_with(&model, "thick", thick)), "{thick}");
            }
            assert!(rebuilt_with(&model, "thick", 12.0).is_ok());
        }
    }
}

#[test]
fn a_side_wall_does_not_mask_a_shortened_head_on_a_flat_top() {
    let disc = PlannedBody {
        name: key("plate"),
        first: FirstFeature {
            name: key("plate"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                    center,
                    radius: mm(10.0),
                }),
                height: of("thick"),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![PlannedFeature {
            name: key("hole"),
            origin: StepOrigin::Authored,
            work: Work::Pocket {
                on: Support::Plane(PlannedPlane::xy_offset(mm(12.0))),
                sketch: centered(mm(5.0), mm(0.0), |center| PlannedLoop::Circle {
                    center,
                    radius: mm(3.0),
                }),
                depth: Depth::Drill {
                    depth: None,
                    head: counterbore(),
                },
            },
        }],
    };
    let params = [("thick", 12.0), ("head", 6.0), ("seat", 4.0)];
    let rim = model(planned(&params, vec![alone(disc)], Vec::new()));
    assert!(rebuilt_with(&rim, "thick", 12.0).is_ok());
    assert!(is_lost(rebuilt_with(&rim, "thick", 11.995)));

    let shallow = PlannedDrillHead::Counterbore {
        radius: mm(6.0),
        depth: mm(0.005),
    };
    let shaved = headed(
        Support::Face(FaceName::feature("boss").end()),
        None,
        shallow,
        vec![boss(2.0)],
    );
    assert!(is_lost(rebuilt_with(&shaved, "wide", 5.0)));
}

#[test]
fn a_head_fits_a_round_shaft_from_every_side() {
    for degrees in [0.0, 1.0, 2.5, 3.75, 4.0, 45.0] {
        let (sin, cos) = sin_cos_degrees(degrees);
        for head in heads() {
            let shaft = PlannedBody {
                name: key("plate"),
                first: FirstFeature {
                    name: key("plate"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Yz),
                        sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                            center,
                            radius: of("wide"),
                        }),
                        height: mm(40.0),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![PlannedFeature {
                    name: key("hole"),
                    origin: StepOrigin::Authored,
                    work: Work::Pocket {
                        on: Support::Plane(PlannedPlane::facing(
                            [mm(20.0), mm(10.0 * sin), mm(10.0 * cos)],
                            PlannedDirection::Vector([mm(0.0), mm(sin), mm(cos)]),
                        )),
                        sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                            center,
                            radius: mm(3.0),
                        }),
                        depth: Depth::Drill { depth: None, head },
                    },
                }],
            };
            let model = model(planned(&[("wide", 10.0)], vec![alone(shaft)], Vec::new()));
            let made = rebuilt_with(&model, "wide", 10.0);
            let made = made.unwrap_or_else(|why| panic!("{degrees}: {why}"));
            assert!(!made.contains(v3(25.0, 9.9 * sin, 9.9 * cos)), "{degrees}");
            for wide in [9.975, 9.0] {
                assert!(
                    is_lost(rebuilt_with(&model, "wide", wide)),
                    "{degrees} {wide}"
                );
            }
        }
    }
}

#[test]
fn a_head_can_widen_a_hole_that_is_there_already() {
    let pilot = || PlannedFeature {
        name: key("pilot"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("plate").end()),
            sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                center,
                radius: of("wide"),
            }),
            depth: Depth::Blind(mm(10.0)),
        },
    };
    for head in heads() {
        let on = Support::Plane(PlannedPlane::xy_offset(mm(12.0)));
        let model = headed(on, None, head, vec![pilot()]);
        for wide in [2.0, 4.0] {
            let made = rebuilt_with(&model, "wide", wide).unwrap();
            assert!(!made.contains(v3(5.0, 0.0, 11.9)), "{wide}");
            assert!(!made.contains(v3(2.5, 0.0, 1.0)), "{wide}");
        }
        // the head fits into the old hole, and only the shaft reaches its floor
        let why = rebuilt_with(&model, "wide", 8.0).unwrap_err();
        assert!(matches!(&why, RebuildError::LostHead { .. }), "{why}");
    }
}

#[test]
fn writers_never_get_a_plain_pocket_for_a_headed_drill() {
    // the strict writer maps the sketch of a round plate, but not one of a rounded rectangle
    let disc = || PlannedBody {
        name: key("plate"),
        first: FirstFeature {
            name: key("plate"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: centered(mm(0.0), mm(0.0), |center| PlannedLoop::Circle {
                    center,
                    radius: mm(20.0),
                }),
                height: of("thick"),
                origin: StepOrigin::Authored,
            },
        },
        then: Vec::new(),
    };
    let plan = |model: &ParametricModel| {
        let built = model.rebuild().unwrap();
        let (plan, _) = built.extrusions(&key("plate")).unwrap();
        let Work::Pocket { depth, .. } = &plan.then[0].work else {
            panic!("no pocket")
        };
        depth.clone()
    };
    for depth in [None, Some(of("deep"))] {
        let plain = drilled_in(disc(), depth.clone(), PlannedDrillHead::Plain);
        let simple = depth.clone().map_or(Depth::Through, Depth::Blind);
        assert_eq!(plan(&plain), simple);
        let written = plain
            .rebuild()
            .unwrap()
            .write_with_history(&key("cad"), HistoryMode::Strict);
        assert!(written.is_ok(), "{written:?}");
        for head in [counterbore(), countersink()] {
            let model = drilled_in(disc(), depth.clone(), head.clone());
            assert_eq!(
                plan(&model),
                Depth::Drill {
                    depth: depth.clone(),
                    head
                }
            );
            let built = model.rebuild().unwrap();
            let strict = built.write_with_history(&key("cad"), HistoryMode::Strict);
            assert!(
                matches!(&strict, Err(OutputError::History(why)) if why.contains("drill head")),
                "{strict:?}"
            );
            assert!(built.write(&key("cad")).is_ok());
        }
    }
}

#[test]
fn an_imported_part_fits_by_the_name_of_its_occurrence() {
    let size = v3(4.0, 4.0, 4.0);
    let solid = |at: V3| Arc::new(block(size, BoxPosition::Center(at)).unwrap());
    let part = |name, at| {
        let work = FirstWork::Imported(solid(at));
        let first = FirstFeature {
            name: key("body"),
            work,
        };
        PlannedPart::single(key(name), first, Vec::new())
    };
    let own = planned(
        &[("gap", 1.0)],
        vec![part("a", v3(0.0, 0.0, 0.0)), part("b", v3(5.0, 0.0, 0.0))],
        vec![("fit", clearance("a", "b", of("gap"), mm(0.05)))],
    );
    let model = model(own);
    assert!(holds(&model.rebuild().unwrap(), "fit"));
    assert!(!holds(&edited(&model, "gap", 2.0), "fit"));
}
