//! Cylinders and turned sketches whose axis turns with the sizes in a level plane

use super::*;
use feruscad_files::parametric::PlannedShape;

/// Three coordinates along x, y and z
type Place = [Formula; 3];

/// The facets of the two solids start at other angles
fn assert_same(label: &str, model: &ParametricModel, name: &str, values: &[f64]) {
    super::assert_near(label, model, (name, values), 4e-3);
}

fn away(from: &Place, to: &Place) -> Place {
    std::array::from_fn(|i| to[i].clone() - from[i].clone())
}

/// A cylinder between two places, over a height that may be another one than their distance
fn rod([from, to]: [Place; 2], height: Option<Formula>) -> Operand {
    let way = away(&from, &to);
    let [x, y, z] = way.clone();
    let long = (x.squared() + y.squared() + z.squared()).sqrt();
    Operand::Prism {
        on: PlannedPlane::Axial {
            origin: Box::new(from),
            normal: Box::new(PlannedDirection::Vector(way)),
        },
        sketch: circle(2.),
        height: height.unwrap_or(long),
    }
}

/// A place around the origin in one of the three planes between the axes, off it by a level
fn around(upright: usize, angle: Formula, level: Formula) -> Place {
    let [x, y] = [angle.clone().cos(), angle.sin()].map(|part| of("reach") * part);
    let mut place = [x, y, level];
    place.rotate_right((upright + 1) % 3);
    place
}

fn sizes() -> Vec<(&'static str, Formula)> {
    vec![
        ("reach", mm(20.)),
        ("phase", Formula::degrees(10.)),
        ("lift", mm(3.)),
        ("tall", mm(17.)),
        ("angle", Formula::degrees(0.)),
    ]
}

fn pinned(op: Boolean, tool: Operand, then: Vec<PlannedFeature>) -> ParametricModel {
    let mut steps = vec![step("pin", Work::Boolean { op, tool })];
    steps.extend(then);
    part(slab([mm(-15.), mm(-6.)], mm(-2.5)), steps, sizes())
}

/// Angles that take the axis through all quadrants and along both axes of its plane
const ROUND: [f64; 9] = [10., 0., 45., 90., 135., 180., 225., 270., -20.];

fn ends(upright: usize, level: &Formula) -> [Place; 2] {
    [0., 170.].map(|by| around(upright, of("phase") + Formula::degrees(by), level.clone()))
}

#[test]
fn an_off_center_cut_follows_a_reversing_cap() {
    let Operand::Prism { on, height, .. } = rod(
        [[mm(0.), mm(0.), mm(0.)], [mm(0.), mm(0.), of("reach")]],
        None,
    ) else {
        unreachable!()
    };
    let Operand::Prism {
        on: diagonal,
        height: length,
        ..
    } = rod(
        [
            [mm(0.), mm(0.), mm(0.)],
            [of("reach") * 3., of("reach"), of("reach") * 2.],
        ],
        None,
    )
    else {
        unreachable!()
    };
    for (plane, height) in [
        (on, height),
        (PlannedPlane::xy(), of("reach")),
        (diagonal, length),
    ] {
        let stock = FirstFeature {
            name: key("stock"),
            work: FirstWork::Pad {
                on: plane,
                sketch: circle(3.),
                height,
                origin: StepOrigin::Authored,
            },
        };
        let pocket = step(
            "seat",
            Work::Pocket {
                on: Support::Face(feruscad_kernel::FaceName::feature("stock").end()),
                sketch: super::signs::post_at([mm(0.), mm(1.5)], mm(1.)),
                depth: Depth::Blind(mm(2.)),
            },
        );
        let model = part(stock, vec![pocket], vec![("reach", mm(10.))]);
        let reverse = edited(&model, "reach", -10.);
        super::assert_same("forward", &model, "reach", &[-10.]);
        super::assert_same("reverse", &reverse, "reach", &[10.]);
    }
}

#[test]
fn rods_turn_through_all_quadrants_in_each_plane() {
    for (upright, label) in ["x", "y", "z"].into_iter().enumerate() {
        for level in [mm(1.), of("lift") - mm(2.)] {
            let model = pinned(Boolean::Join, rod(ends(upright, &level), None), vec![]);
            assert_same(label, &model, "phase", &ROUND);
            assert_same(label, &model, "reach", &[14., 31.]);
            if !level.is_fixed() {
                assert_same(label, &model, "lift", &[2., 0.]);
            }
        }
    }
}

#[test]
fn rods_cut_and_follow_later_motions() {
    let tool = || rod(ends(2, &mm(0.)), None);
    for axis in [CardinalAxis::PosZ, CardinalAxis::NegZ] {
        let turned = vec![spun(axis, of("angle"))];
        let model = pinned(Boolean::Cut, tool(), turned);
        assert_same("cut", &model, "angle", &[0., 55., -120.]);
        assert_same("cut", &model, "phase", &[75., 200.]);
    }
    let shift = PlannedTransform::Translate([of("lift"), mm(4.), -of("lift")]);
    let turn = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(30.),
    };
    let moved = step(
        "moved",
        Work::Move(PlannedTransform::Compose(vec![turn, shift])),
    );
    let model = pinned(Boolean::Join, tool(), vec![moved]);
    assert_same("moved", &model, "phase", &[10., 100., 260.]);
    assert_same("moved", &model, "lift", &[-3.]);
}

#[test]
fn later_drills_pass_a_rod() {
    let drill = pocket(PlannedPlane::xy(), circle(1.), plain_drill());
    let on_x = [Formula::degrees(0.), Formula::degrees(180.)];
    let ends = on_x.map(|by| around(2, of("phase") + by, of("lift") - mm(3.)));
    let model = pinned(Boolean::Join, rod(ends, None), vec![drill]);
    assert_same("drill", &model, "phase", &[10., 100.]);
    assert_same("drill", &model, "lift", &[4., 2.]);
}

#[test]
fn a_height_of_its_own_ends_the_rod() {
    let [from, to] = ends(2, &mm(0.));
    let beyond = from.clone().map(|own| own * 1.5);
    for (to, height) in [(to, of("tall")), (beyond, -of("tall"))] {
        let tool = rod([from.clone(), to], Some(height));
        let model = pinned(Boolean::Join, tool, vec![]);
        assert_same("own height", &model, "phase", &ROUND[..5]);
        assert_same("own height", &model, "tall", &[25.]);
    }
}

#[test]
fn a_rod_is_a_body_of_its_own() {
    let Operand::Prism { on, sketch, height } = rod(ends(0, &of("lift")), None) else {
        unreachable!()
    };
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on,
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    };
    let model = part(first, vec![], sizes());
    assert_same("alone", &model, "phase", &ROUND);
    assert_same("alone", &model, "lift", &[0., -4.]);
}

#[test]
fn plain_places_go_to_any_side() {
    let place = |x: &str, y: &str, level: Formula| [of(x), of(y), level];
    for level in [mm(0.), of("lift")] {
        let tool = rod(
            [
                place("left", "front", level.clone()),
                place("right", "back", level),
            ],
            None,
        );
        let steps = vec![step(
            "pin",
            Work::Boolean {
                op: Boolean::Join,
                tool,
            },
        )];
        let sizes = vec![
            ("left", mm(-9.)),
            ("front", mm(-5.)),
            ("right", mm(9.)),
            ("back", mm(7.)),
            ("lift", mm(1.)),
        ];
        let model = part(slab([mm(-15.), mm(-6.)], mm(-2.5)), steps, sizes);
        assert_same("left", &model, "left", &[-9., 9., 14.]);
        assert_same("back", &model, "back", &[7., 0., -5., -16.]);
    }
}

#[test]
fn equations_of_a_rod_share_the_places_of_its_neighbors() {
    let angles = [0., 120., 240.].map(Formula::degrees);
    let at = |i: usize| around(2, of("phase") + angles[i % 3].clone(), mm(0.));
    let steps = (0..3).map(|i| {
        let tool = rod([at(i), at(i + 1)], None);
        let op = Boolean::Join;
        step(&format!("link_{i}"), Work::Boolean { op, tool })
    });
    let model = part(
        slab([mm(-15.), mm(-6.)], mm(-2.5)),
        steps.collect(),
        sizes(),
    );
    let recipe = written(&model);
    let ends = ["start_x", "start_y", "end_x", "end_y"];
    let shared = recipe.sizes().filter(|(_, own)| {
        ends.iter()
            .any(|end| own.name().ends_with(&format!("_{end}")))
    });
    assert_eq!(shared.count(), 6);
    let long = recipe.find("link_1_length").unwrap();
    assert_eq!(
        recipe.equation(long),
        "sqrt(((link_1_end_x - link_0_end_x) * (link_1_end_x - link_0_end_x) + \
         (link_1_end_y - link_0_end_y) * (link_1_end_y - link_0_end_y)) / (1 mm * 1 mm)) * 1 mm"
    );
    assert_same("triangle", &model, "phase", &[10., 85., 200.]);
}

#[test]
fn turned_sketches_follow_an_axis_that_turns() {
    let bead = |along: Formula, off: Formula| {
        let (cos, sin) = (of("phase").cos(), of("phase").sin());
        PlannedSketch::new(
            vec![PlannedPoint {
                name: key("m"),
                near: v2(0., 9.),
            }],
            vec![PlannedRule::At {
                point: key("m"),
                x: along.clone() * cos.clone() - off.clone() * sin.clone(),
                y: along * sin + off * cos,
            }],
            PlannedLoop::Circle {
                center: key("m"),
                radius: mm(3.),
            },
            vec![],
        )
        .unwrap()
    };
    let shape = PlannedShape::Revolve {
        on: PlannedPlane::xy(),
        sketch: bead(mm(4.), of("reach") / 2.),
        axis_origin: [0.; 2].map(mm),
        axis_dir: [of("phase").cos() * 3., of("phase").sin() * 3.],
        angle: Formula::degrees(360.),
    };
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Shape(shape),
    };
    let model = part(first, vec![spun(CardinalAxis::PosZ, of("angle"))], sizes());
    assert_same("bead", &model, "phase", &ROUND);
    assert_same("bead", &model, "reach", &[15.]);
    assert_same("bead", &model, "angle", &[0., 40., 100.]);
}

/// Why the file cannot hold a part
fn refusal(model: &ParametricModel) -> String {
    let file = crate::write_fusion(&model.rebuild().unwrap(), &key("part"), HistoryMode::Strict);
    format!("{:?}", file.unwrap_err())
}

#[test]
fn rods_without_a_level_plane_are_refused() {
    let [mut from, to] = ends(2, &mm(0.));
    from[2] = of("lift");
    let why = refusal(&pinned(Boolean::Join, rod([from, to], None), vec![]));
    assert!(why.contains("tilts with a parameter"), "{why}");

    let tilted = vec![spun(CardinalAxis::PosX, of("angle"))];
    let tool = rod(ends(2, &mm(0.)), None);
    let why = refusal(&pinned(Boolean::Join, tool, tilted));
    assert!(why.contains("tilts with a parameter"), "{why}");
}

#[test]
fn rods_without_a_length_are_refused() {
    let place = |x: &str| [of(x), of("reach") * of("phase").sin(), mm(0.)];
    let tool = rod([place("lift"), place("lift")], None);
    let model = pinned(Boolean::Join, tool, vec![]);
    assert!(model.rebuild().is_err());
}

#[test]
fn a_parallel_normal_still_needs_a_proven_orientation() {
    let make = |limits| {
        let first = FirstFeature {
            name: key("stock"),
            work: FirstWork::Pad {
                on: PlannedPlane::Axial {
                    origin: Box::new([mm(0.), mm(0.), mm(0.)]),
                    normal: Box::new(PlannedDirection::Vector([mm(0.), mm(0.), of("reach")])),
                },
                sketch: circle(2.),
                height: mm(8.),
                origin: StepOrigin::Authored,
            },
        };
        limited((first, vec![]), sizes(), limits)
    };
    let why = refusal(&make(vec![]));
    assert!(why.contains("one side of 0"), "{why}");
    let bounded = make(vec![(of("reach"), Limit::Greater, mm(0.))]);
    crate::write_fusion(
        &bounded.rebuild().unwrap(),
        &key("part"),
        HistoryMode::Strict,
    )
    .unwrap();
}
