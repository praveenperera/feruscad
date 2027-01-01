//! Sizes that go through 0, and steps on faces that share a height
//!
//! In native runs Fusion 2707.1.38 mirrored a distance that had been exactly 0 and kept the old shape
//! when an arc changed its side, without an error in both cases

use super::*;
use crate::{FusionExport, FusionExportError};
use feruscad_files::parametric::{PlannedProfile2d, PlannedSegment2d};
use feruscad_kernel::{FaceName, v3};

fn block() -> FirstFeature {
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: square(60.),
            height: mm(10.),
            origin: StepOrigin::Authored,
        },
    }
}

pub(super) fn post_at([x, y]: [Formula; 2], radius: Formula) -> PlannedSketch {
    let m = || key("m");
    let near = v2(0., 0.);
    PlannedSketch::new(
        vec![PlannedPoint { name: m(), near }],
        vec![PlannedRule::At { point: m(), x, y }],
        PlannedLoop::Circle {
            center: m(),
            radius,
        },
        vec![],
    )
    .unwrap()
}

fn bored(at: Formula) -> Vec<PlannedFeature> {
    let sketch = post_at([at, mm(7.)], mm(4.));
    vec![pocket(
        PlannedPlane::xy_offset(mm(10.)),
        sketch,
        Depth::Through,
    )]
}

fn strict(model: &ParametricModel) -> Result<FusionExport, FusionExportError> {
    let rebuilt = model.rebuild().unwrap();
    crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict)
}

fn refusal(model: &ParametricModel) -> String {
    match strict(model) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => format!("{reasons:?}"),
        other => panic!("expected a refusal and not {other:?}"),
    }
}

/// How many points the sketch with the hole has. A helping point carries both sides of 0
fn points_of_last_sketch(model: &ParametricModel) -> usize {
    let recipe = written(model);
    let sketches = recipe.steps().filter_map(|step| match step {
        Step::Sketch(id) => Some(*id),
        _ => None,
    });
    recipe.sketch_of(sketches.last().unwrap()).points().count()
}

#[test]
fn drill_heads_follow_both_caps_of_a_signed_pad() {
    let stock = FaceName::feature("stock");
    for face in [stock.start(), stock.end()] {
        for (label, head) in [
            (
                "shoulder",
                PlannedDrillHead::Counterbore {
                    radius: mm(4.),
                    depth: mm(2.),
                },
            ),
            (
                "cone",
                PlannedDrillHead::Countersink {
                    radius: mm(4.),
                    angle: Formula::degrees(90.),
                },
            ),
        ] {
            let hole = step(
                "seat",
                Work::Pocket {
                    on: Support::Face(face.clone()),
                    sketch: post_at([mm(0.), mm(7.)], mm(2.)),
                    depth: Depth::Drill { depth: None, head },
                },
            );
            let model = plate(mm(0.), &[("thick", 8.)], vec![hole]);
            let file = strict(&model).unwrap();
            if let Some(dir) = std::env::var_os("FUSION_SAMPLES")
                && face == stock.end()
            {
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{label}.f3d")),
                    file.bytes,
                )
                .unwrap();
            }
            assert_same(label, &model, "thick", &[-12., 9.]);
        }
    }
}

fn rectangle_with_span(to: &str, length: Formula) -> PlannedSketch {
    let names = ["a", "b", "c", "d"].map(key);
    let [a, b, c, d] = names.clone();
    let points = names
        .iter()
        .zip([(2., 4.), (8., 4.), (8., 9.), (2., 9.)])
        .map(|(name, (x, y))| PlannedPoint {
            name: name.clone(),
            near: v2(x, y),
        })
        .collect();
    PlannedSketch::new(
        points,
        vec![
            PlannedRule::At {
                point: a.clone(),
                x: mm(2.),
                y: mm(4.),
            },
            PlannedRule::Horizontal {
                a: a.clone(),
                b: b.clone(),
            },
            PlannedRule::Horizontal {
                a: d.clone(),
                b: c.clone(),
            },
            PlannedRule::Vertical {
                a: a.clone(),
                b: d.clone(),
            },
            PlannedRule::Vertical { a: b.clone(), b: c },
            PlannedRule::Distance {
                a: a.clone(),
                b: key(to),
                length,
            },
            PlannedRule::Distance {
                a,
                b: d,
                length: of("width"),
            },
        ],
        PlannedLoop::Polygon(names.to_vec()),
        vec![],
    )
    .unwrap()
}

#[test]
fn a_one_sided_cut_leaves_stock_behind_a_reversing_face_offset() {
    let cut = step(
        "seat",
        Work::Pocket {
            on: Support::face_with_offset(FaceName::feature("stock").end(), mm(-2.)),
            sketch: rectangle_with_span("b", mm(6.)),
            depth: Depth::Through,
        },
    );
    let model = plate(mm(0.), &[("thick", 8.), ("width", 5.)], vec![cut]);
    assert_same("offset", &model, "thick", &[-12., 9.]);
    let reversed = edited(&model, "thick", -12.);
    assert_same("width", &reversed, "width", &[7.]);
    for solid in after(&model, "thick", -12.) {
        assert!(solid.contains(v3(4., -6., -11.)));
        assert!(!solid.contains(v3(4., -6., -9.)));
        assert!(solid.contains(v3(4., 6., -9.)));
    }
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        std::fs::write(
            std::path::Path::new(&dir).join("recess.f3d"),
            strict(&model).unwrap().bytes,
        )
        .unwrap();
    }
}

/// A round bar from the origin along a diagonal, whose far end reverses with `reach`
fn diagonal_bar() -> FirstFeature {
    let normal = [of("reach") * 3., of("reach"), of("reach") * 2.];
    let [x, y, z] = normal.clone();
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::Axial {
                origin: Box::new([mm(0.), mm(0.), mm(0.)]),
                normal: Box::new(PlannedDirection::Vector(normal)),
            },
            sketch: circle(15.),
            height: (x.squared() + y.squared() + z.squared()).sqrt(),
            origin: StepOrigin::Authored,
        },
    }
}

fn on_far_end(sketch: PlannedSketch, depth: Depth) -> PlannedFeature {
    let on = Support::Face(FaceName::feature("stock").end());
    step("seat", Work::Pocket { on, sketch, depth })
}

/// Both directions as the start, each edited to the other one and back
fn assert_follows_the_far_end(label: &str, model: &ParametricModel) {
    assert_same(label, model, "reach", &[-10., 7., 10.]);
    let reversed = edited(model, "reach", -10.);
    assert_same(label, &reversed, "reach", &[10., -7., -10.]);
}

#[test]
fn drill_heads_follow_a_reversing_diagonal_cap() {
    for (label, head) in [
        (
            "shoulder",
            PlannedDrillHead::Counterbore {
                radius: mm(4.),
                depth: mm(2.),
            },
        ),
        (
            "cone",
            PlannedDrillHead::Countersink {
                radius: mm(4.),
                angle: Formula::degrees(90.),
            },
        ),
    ] {
        for deep in [None, Some(mm(6.))] {
            let depth = Depth::Drill {
                depth: deep,
                head: head.clone(),
            };
            let drill = on_far_end(post_at([mm(3.), mm(7.)], mm(2.)), depth);
            let sizes = vec![("reach", mm(10.))];
            assert_follows_the_far_end(label, &part(diagonal_bar(), vec![drill], sizes));
        }
    }
}

#[test]
fn a_polygon_placed_by_coordinates_follows_a_reversing_diagonal_cap() {
    // no turn and no mirror image of it looks the same
    let corners = [
        ("a", [mm(-3.), mm(2.)]),
        ("b", [of("width"), mm(1.)]),
        ("c", [mm(5.), mm(9.)]),
        ("d", [mm(-1.), mm(6.)]),
    ];
    let near = [(-3., 2.), (8., 1.), (5., 9.), (-1., 6.)];
    let points = corners.iter().zip(near).map(|((name, _), (x, y))| {
        let (name, near) = (key(name), v2(x, y));
        PlannedPoint { name, near }
    });
    let outline = PlannedLoop::Polygon(corners.iter().map(|(name, _)| key(name)).collect());
    let points: Vec<_> = points.collect();
    let rules = corners.map(|(name, [x, y])| PlannedRule::At {
        point: key(name),
        x,
        y,
    });
    let sketch = PlannedSketch::new(points, rules.into(), outline, vec![]).unwrap();
    for depth in [Depth::Blind(mm(4.)), Depth::Through] {
        let cut = on_far_end(sketch.clone(), depth);
        let sizes = vec![("reach", mm(10.)), ("width", mm(8.))];
        let model = part(diagonal_bar(), vec![cut], sizes);
        assert_follows_the_far_end("polygon", &model);
        assert_same("width", &model, "width", &[6., 10.]);
        assert_same("width", &edited(&model, "reach", -10.), "width", &[6., 10.]);
    }
}

#[test]
fn a_reversing_diagonal_cap_refuses_a_dimensioned_rectangle() {
    let seat = on_far_end(rectangle_with_span("b", mm(6.)), Depth::Blind(mm(2.)));
    let sizes = vec![("reach", mm(10.)), ("width", mm(5.))];
    let why = refusal(&part(diagonal_bar(), vec![seat], sizes));
    assert!(
        why.contains("a rotated reversible face cannot use a distance dimension between a and b"),
        "{why}"
    );
}

/// A round hole beside a fixed point, by a distance that the source only keeps from going below 0
fn beside_a_point(distance: Formula) -> PlannedSketch {
    let point = |name: &str, x: f64| PlannedPoint {
        name: key(name),
        near: v2(x, 4.),
    };
    PlannedSketch::new(
        vec![point("o", 2.), point("m", 8.)],
        vec![
            PlannedRule::At {
                point: key("o"),
                x: mm(2.),
                y: mm(4.),
            },
            PlannedRule::Horizontal {
                a: key("o"),
                b: key("m"),
            },
            PlannedRule::Distance {
                a: key("o"),
                b: key("m"),
                length: distance,
            },
        ],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(3.),
        },
        vec![],
    )
    .unwrap()
}

#[test]
fn a_rotated_sketch_requires_a_distance_with_a_declared_side() {
    let model = |turn: Option<Formula>, limits| {
        let hole = beside_a_point(of("far") - of("near"));
        let mut steps = vec![on_far_end(hole, Depth::Blind(mm(2.)))];
        steps.extend(turn.map(|angle| spun(CardinalAxis::PosZ, angle)));
        let sizes = vec![
            ("far", mm(8.)),
            ("near", mm(2.)),
            ("angle", Formula::degrees(20.)),
        ];
        limited((block(), steps), sizes, limits)
    };
    let why = refusal(&model(Some(of("angle")), vec![]));
    assert!(
        why.contains(
            "a rotated sketch can use a distance dimension between o and m only if the source keeps it above 0"
        ),
        "{why}"
    );
    let declared = vec![(of("far") - of("near"), Limit::GreaterOrEqual, mm(1.))];
    let model_with_limit = model(Some(of("angle")), declared);
    assert_same("declared", &model_with_limit, "angle", &[0., 20., 110.]);
    assert_same("declared", &model_with_limit, "far", &[3., 12.]);
    assert_same("still", &model(None, vec![]), "far", &[8., 2., 5.]);
}

#[test]
fn a_reversing_face_requires_an_axis_for_a_distance() {
    let seat = step(
        "seat",
        Work::Pocket {
            on: Support::Face(FaceName::feature("stock").end()),
            sketch: rectangle_with_span("c", mm(feruscad_trig::hypot(6., 5.))),
            depth: Depth::Blind(mm(2.)),
        },
    );
    let model = plate(mm(0.), &[("thick", 10.), ("width", 5.)], vec![seat]);
    let why = refusal(&model);
    assert!(why.contains("the distance between a and c on a reversible face needs a horizontal or vertical constraint"), "{why}");
}

#[test]
fn a_hole_goes_through_zero_and_back() {
    for (label, at, a) in [
        ("difference", of("a") - of("b"), 15.),
        ("negated", -(of("a") - of("b")), 15.),
        ("negated from below", -(of("a") - of("b")), 5.),
    ] {
        let sizes = vec![("a", mm(a)), ("b", mm(10.))];
        let model = part(block(), bored(at), sizes);
        assert_eq!(points_of_last_sketch(&model), 2, "{label}");
        assert_same(label, &model, "a", &[15., 10., 5., 10., 15.]);
    }
}

#[test]
fn only_a_declared_side_becomes_a_plain_dimension() {
    let bounded = |limit, right| {
        limited(
            (block(), bored(of("a") - of("b"))),
            vec![("a", mm(15.)), ("b", mm(10.))],
            vec![(of("a") - of("b"), limit, right)],
        )
    };
    let proven = bounded(Limit::GreaterOrEqual, mm(1.));
    assert_eq!(points_of_last_sketch(&proven), 1);
    assert_same("proven", &proven, "a", &[11., 25.]);
    // 0 itself is allowed, where the dimension loses its side
    let touching = bounded(Limit::GreaterOrEqual, mm(0.));
    assert_eq!(points_of_last_sketch(&touching), 2);
    // a large value now proves nothing
    let far = part(block(), bored(of("far")), vec![("far", mm(20.))]);
    assert_eq!(points_of_last_sketch(&far), 2);
}

#[test]
fn a_plane_goes_through_the_ground() {
    let tool = |away: Formula| {
        let work = Work::Boolean {
            op: Boolean::Join,
            tool: Operand::Prism {
                on: PlannedPlane::xy_offset(away),
                sketch: square(20.),
                height: mm(30.),
            },
        };
        vec![step("tower", work)]
    };
    let sizes = || vec![("a", mm(5.)), ("b", mm(0.))];
    let model = part(block(), tool(of("a") - of("b")), sizes());
    assert_same("plane", &model, "a", &[5., 0., -5.]);
    let model = part(block(), tool(-(of("a") - of("b"))), sizes());
    assert_same("negated plane", &model, "a", &[5., 0., -5.]);
}

/// A bore at the end of a line of 12 mm that turns by an angle around a fixed point
fn polar() -> PlannedSketch {
    let point = |name: &str, x: f64, y: f64| PlannedPoint {
        name: key(name),
        near: v2(x, y),
    };
    let at = |name: &str, x: f64, y: f64| PlannedRule::At {
        point: key(name),
        x: mm(x),
        y: mm(y),
    };
    PlannedSketch::new(
        vec![point("o", 1., 2.), point("x", 11., 2.), point("m", 12., 5.)],
        vec![
            at("o", 1., 2.),
            at("x", 11., 2.),
            PlannedRule::Distance {
                a: key("o"),
                b: key("m"),
                length: mm(12.),
            },
            PlannedRule::Angle {
                a: key("o"),
                b: key("x"),
                c: key("o"),
                d: key("m"),
                angle: of("theta"),
            },
        ],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(3.),
        },
        vec![],
    )
    .unwrap()
}

#[test]
fn an_angle_needs_a_declared_side() {
    let bored = || {
        vec![pocket(
            PlannedPlane::xy_offset(mm(10.)),
            polar(),
            Depth::Through,
        )]
    };
    let theta = |degrees| vec![("theta", Formula::degrees(degrees))];
    let why = refusal(&part(block(), bored(), theta(20.)));
    assert!(why.contains("theta") || why.contains("angle"), "{why}");

    for (now, low, high) in [(20., 1., 179.), (-20., -179., -1.)] {
        let model = limited(
            (block(), bored()),
            theta(now),
            vec![
                (of("theta"), Limit::GreaterOrEqual, Formula::degrees(low)),
                (of("theta"), Limit::LessOrEqual, Formula::degrees(high)),
            ],
        );
        assert_same("angle", &model, "theta", &[low, 0.5 * (low + high), high]);
    }
}

/// A plate of 20 mm by 10 mm whose upper side bends by some mm
fn arched(limits: Vec<(Formula, Limit, Formula)>) -> ParametricModel {
    let line = |x: f64, y: f64| PlannedSegment2d::LineTo { x: mm(x), y: mm(y) };
    let outline = PlannedLoop::Profile2d(Box::new(PlannedProfile2d::Path {
        start: [mm(0.), mm(0.)],
        segments: vec![
            line(20., 0.),
            line(20., 10.),
            PlannedSegment2d::ArcTo {
                through: [mm(10.), mm(10.) + of("a") - of("b")],
                x: mm(0.),
                y: mm(10.),
            },
            line(0., 0.),
        ],
        closed: true,
    }));
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: PlannedSketch::new(vec![], vec![], outline, vec![]).unwrap(),
            height: mm(4.),
            origin: StepOrigin::Authored,
        },
    };
    limited((first, vec![]), vec![("a", mm(5.)), ("b", mm(2.))], limits)
}

#[test]
fn an_arc_needs_a_declared_side() {
    let why = refusal(&arched(vec![]));
    assert!(
        why.contains("on one side of its chord"),
        "the bend can go through 0: {why}"
    );
    let bend = of("a") - of("b");
    let kept = arched(vec![(bend, Limit::GreaterOrEqual, mm(1.))]);
    assert_near("arc", &kept, ("a", &[3., 5., 7.]), 4e-3);
}

fn boss(name: &str, x: f64, height: &str) -> PlannedFeature {
    let work = Work::Pad {
        on: Support::Face(FaceName::feature("stock").end()),
        sketch: post_at([mm(x), mm(0.)], mm(8.)),
        height: of(height).positive_length(),
    };
    step(name, work)
}

#[test]
fn a_step_follows_its_own_boss_and_not_one_of_the_same_height() {
    let cup = |name: &str, x: f64| {
        let work = Work::Pocket {
            on: Support::Face(FaceName::feature(name).end()),
            sketch: post_at([mm(x), mm(0.)], mm(4.)),
            depth: Depth::Blind(mm(3.)),
        };
        step(&format!("cup_{name}"), work)
    };
    for order in [["left", "right"], ["right", "left"]] {
        let place = |name: &str| if name == "left" { -15. } else { 15. };
        let size = |name: &str| if name == "left" { "h1" } else { "h2" };
        let mut steps: Vec<_> = order
            .iter()
            .map(|name| boss(name, place(name), size(name)))
            .collect();
        steps.extend(order.iter().map(|name| cup(name, place(name))));
        let model = part(block(), steps, vec![("h1", mm(10.)), ("h2", mm(10.))]);
        for (size, moved, still) in [("h1", -15., 15.), ("h2", 15., -15.)] {
            assert_near("bosses", &model, (size, &[10., 15., 6.]), 4e-3);
            let [_, file] = after(&model, size, 15.);
            // the floors of the cups are at 10 + 15 - 3 and 10 + 10 - 3
            assert!(file.contains(v3(moved, 0., 21.9)), "{size}");
            assert!(!file.contains(v3(moved, 0., 22.1)), "{size}");
            assert!(file.contains(v3(still, 0., 16.9)), "{size}");
            assert!(!file.contains(v3(still, 0., 17.1)), "{size}");
        }
    }
}

#[test]
fn a_divisor_needs_a_range_without_zero() {
    let model = |limits| {
        let at = of("a") * (mm(10.) / (of("a") - of("b")));
        let sizes = vec![("a", mm(12.)), ("b", mm(2.))];
        limited((block(), bored(at)), sizes, limits)
    };
    let why = refusal(&model(vec![]));
    assert!(why.contains("divides by"), "{why}");
    let apart = (of("a") - of("b"), Limit::GreaterOrEqual, mm(5.));
    assert_same("divisor", &model(vec![apart]), "a", &[7., 12., 20.]);
}

#[test]
fn a_root_needs_a_range_without_negative_values() {
    let model = |limits| {
        let at = (of("a") * of("a") - mm(6.) * mm(6.)).sqrt();
        limited((block(), bored(at)), vec![("a", mm(10.))], limits)
    };
    let why = refusal(&model(vec![]));
    assert!(why.contains("root"), "{why}");
    let wide = (of("a"), Limit::GreaterOrEqual, mm(6.));
    assert_same("root", &model(vec![wide]), "a", &[6., 10., 14.]);
}

#[test]
fn limits_that_fusion_cannot_enforce_are_reported() {
    let (first, then) = (block(), bored(mm(3.) * of("count")));
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![(key("count"), Formula::number(3.))])
                .unwrap()
                .with_integer(&key("count"), 1..=5)
                .unwrap(),
            parts: vec![PlannedPart::single(key("part"), first, then)],
            ..Default::default()
        },
    )
    .unwrap();
    let file = strict(&model).unwrap();
    let mut limits = file.transfers.iter();
    let limit = limits
        .find(|own| own.reason == "integer_limits")
        .expect("the limits are reported");
    assert_eq!(limit.item, "count");
    assert_eq!(limit.outcome, crate::Outcome::Unsupported);
    let why = limit.consequence.as_deref().unwrap();
    assert!(why.contains('1') && why.contains('5'), "{why}");
    assert_eq!(points_of_last_sketch(&model), 1);
    assert_same("count", &model, "count", &[1., 5.]);
}

#[test]
fn a_tiny_positive_coordinate_keeps_its_equation() {
    let model = limited(
        (slab([of("offset"), mm(2.)], mm(0.)), vec![]),
        vec![("offset", mm(1e-12))],
        vec![(of("offset"), Limit::Greater, mm(0.))],
    );
    let file =
        crate::write_fusion(&model.rebuild().unwrap(), &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(file.editability, crate::FusionEditability::EditableHistory);
    assert_same("coordinate", &model, "offset", &[2., 7.]);
}
