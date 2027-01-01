//! Round tools on a circle, as a pattern of the file

use super::*;
use feruscad_files::parametric::{PatternLayout, PatternOp, PlannedPattern, PlannedShape};

fn assert_same(label: &str, model: &ParametricModel, name: &str, values: &[f64]) {
    super::assert_near(label, model, (name, values), 4e-3);
}

fn disc(sizes: Vec<(&str, Formula)>, then: Vec<PlannedFeature>) -> ParametricModel {
    limited_disc(sizes, then, vec![])
}

fn limited_disc(
    sizes: Vec<(&str, Formula)>,
    then: Vec<PlannedFeature>,
    limits: Vec<(Formula, Limit, Formula)>,
) -> ParametricModel {
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: circle(20.),
            height: of("thick"),
            origin: StepOrigin::Authored,
        },
    };
    limited((first, then), sizes, limits)
}

fn ball(x: Formula, up: Formula) -> Operand {
    Operand::Shape(PlannedShape::Sphere {
        center: [x, mm(0.), up],
        radius: of("ball") / 2.,
    })
}

fn post(from: Formula, height: Formula) -> Operand {
    Operand::Prism {
        on: PlannedPlane::xy_offset(from),
        sketch: circle(2.),
        height,
    }
}

fn ring(op: PatternOp, count: Formula, [start, by]: [Formula; 2]) -> PlannedFeature {
    let layout = PatternLayout::Ring {
        count,
        radius: of("reach"),
        start_angle: start,
        step_angle: by,
    };
    step("ring", Work::Pattern(PlannedPattern::new(layout, op)))
}

fn even(count: Formula) -> Formula {
    Formula::degrees(360.) / count
}

#[test]
fn balls_on_a_ring_follow_a_computed_count() {
    let many = || (mm(72.) / of("gap") + Formula::number(0.5)).floor();
    let sizes = vec![
        ("thick", mm(8.)),
        ("gap", mm(12.)),
        ("ball", mm(5.)),
        ("rise", mm(0.)),
        ("aside", mm(0.)),
        ("many", many()),
        ("reach", of("gap") * 1.2),
    ];
    let up = || of("thick") + of("rise");
    let first = Formula::degrees(20.);
    let steps = [first, even(of("many"))];
    let cut = ring(PatternOp::Cut(ball(of("aside"), up())), of("many"), steps);
    let limits = vec![(of("gap"), Limit::Greater, mm(0.))];
    let model = limited_disc(sizes, vec![cut], limits);
    assert_same("count", &model, "gap", &[12., 8., 10.]);
    assert_same("level", &model, "rise", &[1., -1.]);
    assert_same("thick", &model, "thick", &[3.]);
    assert_same("aside", &model, "aside", &[2., -2.]);
    assert_same("ball", &model, "ball", &[2.]);
}

#[test]
fn native_posts_cannot_discard_a_sketch_relation() {
    let sketch = || {
        let points = [("datum", -5.), ("center", 0.)];
        let mut rules = points
            .map(|(name, x)| PlannedRule::At {
                point: key(name),
                x: mm(x),
                y: mm(0.),
            })
            .to_vec();
        rules.push(PlannedRule::DistanceX {
            a: key("datum"),
            b: key("center"),
            offset: of("spacing"),
        });
        PlannedSketch::new(
            points
                .map(|(name, x)| PlannedPoint {
                    name: key(name),
                    near: v2(x, 0.),
                })
                .to_vec(),
            rules,
            PlannedLoop::Circle {
                center: key("center"),
                radius: mm(2.),
            },
            vec![],
        )
        .unwrap()
    };
    let tool = Operand::Prism {
        on: PlannedPlane::xy_offset(of("thick") - mm(3.)),
        sketch: sketch(),
        height: mm(3.),
    };
    let repeated = disc(
        vec![
            ("spacing", mm(5.)),
            ("thick", mm(8.)),
            ("reach", mm(12.)),
            ("many", Formula::number(5.)),
        ],
        vec![ring(
            PatternOp::Cut(tool),
            of("many"),
            [Formula::degrees(0.), even(of("many"))],
        )],
    );
    let tilted = part(
        FirstFeature {
            name: key("post"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(mm(2.)),
                sketch: sketch(),
                height: mm(10.),
                origin: StepOrigin::Authored,
            },
        },
        vec![spun(CardinalAxis::PosX, of("angle"))],
        vec![("spacing", mm(5.)), ("angle", Formula::degrees(30.))],
    );
    for (model, step) in [(repeated, "ring"), (tilted, "post")] {
        let rebuilt = model.rebuild().unwrap();
        let write = |mode| crate::write_fusion(&rebuilt, &key("part"), mode);
        let error = write(HistoryMode::Strict).unwrap_err();
        let crate::FusionExportError::StrictHistoryRefused { reasons, .. } = error else {
            panic!("{error:?}")
        };
        assert!(
            reasons.iter().any(|t| t.item == step
                && t.property == "sketch"
                && t.consequence.as_deref().is_some_and(
                    |why| why.contains("unsupported Fusion sketch constraint distance_x")
                )),
            "{reasons:?}"
        );
        let fixed = write(HistoryMode::AllowFixed).unwrap();
        let constraints = fixed
            .transfers
            .iter()
            .filter(|t| t.property == "constraint" && t.item.starts_with(&format!("{step}/")))
            .collect::<Vec<_>>();
        assert_eq!(constraints.len(), 3);
        assert!(
            constraints
                .iter()
                .all(|t| t.outcome == crate::Outcome::Invalidated)
        );
    }
}

#[test]
fn posts_on_a_ring_follow_their_count_and_levels() {
    let sizes = || {
        vec![
            ("thick", mm(8.)),
            ("reach", mm(12.)),
            ("rise", mm(0.)),
            ("deep", mm(3.)),
            ("many", Formula::number(5.)),
            ("start", Formula::degrees(0.)),
        ]
    };
    let turn = || [of("start"), even(of("many"))];
    let cut = PatternOp::Cut(post(of("thick") - of("deep"), of("deep")));
    let model = disc(sizes(), vec![ring(cut, of("many"), turn())]);
    assert_same("holes", &model, "many", &[5., 1., 2., 7.]);
    assert_same("holes", &model, "deep", &[1., 8.]);
    assert_same("holes", &model, "start", &[-30., 40.]);
    let join = PatternOp::Join(post(of("thick") + of("rise") - mm(2.), of("deep") + mm(4.)));
    let model = disc(sizes(), vec![ring(join, of("many"), turn())]);
    assert_same("posts", &model, "many", &[5., 3.]);
    assert_same("posts", &model, "rise", &[-1., 1.]);
    assert_same("posts", &model, "reach", &[16.]);
}

#[test]
fn balls_join_over_part_of_a_turn_to_either_side() {
    for (label, by) in [("ahead", 40.), ("back", -40.)] {
        let sizes = vec![
            ("thick", mm(8.)),
            ("reach", mm(12.)),
            ("ball", mm(6.)),
            ("away", mm(0.)),
            ("many", Formula::number(4.)),
            ("by", Formula::degrees(by)),
        ];
        let op = PatternOp::Join(ball(mm(0.), of("thick")));
        let start = Formula::degrees(15.);
        let shift = [of("away"), mm(1.), of("away")];
        let moved = step("moved", Work::Move(PlannedTransform::Translate(shift)));
        let steps = vec![ring(op, of("many"), [start, of("by")]), moved];
        let limits = vec![
            (of("by"), Limit::LessOrEqual, Formula::degrees(50.)),
            (of("by"), Limit::GreaterOrEqual, Formula::degrees(-50.)),
            (of("many"), Limit::LessOrEqual, Formula::number(7.)),
        ];
        let model = limited_disc(sizes, steps, limits);
        assert_same(label, &model, "by", &[by, by / 2.]);
        assert_same(label, &model, "many", &[1., 7.]);
        assert_same(label, &model, "away", &[3., -3.]);
    }
}

#[test]
fn only_round_tools_repeat_on_a_ring() {
    let block = Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: square(4.),
        height: of("thick"),
    };
    let steps = [mm(0.) / mm(1.) * Formula::degrees(1.), even(of("many"))];
    let model = disc(
        vec![
            ("thick", mm(8.)),
            ("reach", mm(12.)),
            ("many", Formula::number(4.)),
        ],
        vec![ring(PatternOp::Cut(block), of("many"), steps)],
    );
    let file = crate::write_fusion(&model.rebuild().unwrap(), &key("part"), HistoryMode::Strict);
    let why = format!("{:?}", file.unwrap_err());
    assert!(why.contains("copies on a ring do not turn"), "{why}");
}

#[test]
fn copies_change_sides_with_a_radius_below_zero() {
    for reach in [12., -12.] {
        let sizes = || {
            vec![
                ("thick", mm(6.)),
                ("ball", mm(5.)),
                ("reach", mm(reach)),
                ("from", Formula::degrees(25.)),
            ]
        };
        let edits = &[12., 7., -7., -12.];
        let angles = || [of("from"), Formula::degrees(80.)];
        let tools = [
            ("posts", PatternOp::Join(post(mm(2.), of("thick")))),
            ("balls", PatternOp::Cut(ball(mm(1.), of("thick")))),
        ];
        for (label, op) in tools {
            let model = disc(sizes(), vec![ring(op, Formula::number(3.), angles())]);
            assert_same(label, &model, "reach", edits);
            assert_same(label, &model, "from", &[-40., 100.]);
        }
    }
}
