//! Cones, balls and turned sketches, as bodies and as tools

use super::*;
use feruscad_files::parametric::{PlannedProfile2d, PlannedShape};

fn shape(own: PlannedShape) -> FirstFeature {
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Shape(own),
    }
}

fn cut(name: &str, op: Boolean, own: PlannedShape) -> PlannedFeature {
    step(
        name,
        Work::Boolean {
            op,
            tool: Operand::Shape(own),
        },
    )
}

fn toward(origin: [Formula; 3], way: [f64; 3]) -> PlannedPlane {
    PlannedPlane::facing(origin, PlannedDirection::Vector(way.map(mm)))
}

fn cone(on: PlannedPlane, [bottom_radius, top_radius, height]: [Formula; 3]) -> PlannedShape {
    PlannedShape::Cone {
        on,
        bottom_radius,
        top_radius,
        height,
    }
}

/// The facets of the two solids start at other angles
fn assert_same(label: &str, model: &ParametricModel, name: &str, values: &[f64]) {
    super::assert_near(label, model, (name, values), 4e-3);
}

/// A step from the axis to the outside with a groove, on a plane whose y goes along the axis
fn spool(away: Formula, wide: Formula, tall: Formula) -> PlannedSketch {
    let corners = [
        ("a", away.clone(), mm(0.)),
        ("b", away.clone() + wide.clone(), mm(0.)),
        ("c", away.clone() + mm(5.), tall.clone() / 2.),
        ("d", away.clone() + wide, tall.clone()),
        ("e", away, tall),
    ];
    let points = corners.iter().map(|(name, ..)| PlannedPoint {
        name: key(name),
        near: v2(0., 0.),
    });
    let rules = corners.iter().map(|(name, x, y)| PlannedRule::At {
        point: key(name),
        x: x.clone(),
        y: y.clone(),
    });
    let names = corners.iter().map(|own| key(own.0)).collect();
    PlannedSketch::new(
        points.collect(),
        rules.collect(),
        PlannedLoop::Polygon(names),
        vec![],
    )
    .unwrap()
}

fn revolved(on: PlannedPlane, sketch: PlannedSketch, from: Formula) -> PlannedShape {
    revolved_by(on, sketch, from, Formula::degrees(360.))
}

fn revolved_by(
    on: PlannedPlane,
    sketch: PlannedSketch,
    from: Formula,
    angle: Formula,
) -> PlannedShape {
    PlannedShape::Revolve {
        on,
        sketch,
        axis_origin: [from, mm(0.)],
        axis_dir: [0., 1.].map(Formula::number),
        angle,
    }
}

/// An upright plane with x along x and y along z
fn front(off: Formula) -> PlannedPlane {
    toward([mm(0.), off, mm(0.)], [0., -1., 0.])
}

#[test]
fn cones_follow_their_sizes_and_places() {
    let sizes = || {
        vec![
            ("low", mm(8.)),
            ("high", mm(5.)),
            ("tall", mm(12.)),
            ("drop", mm(0.)),
        ]
    };
    let radii = || [of("low"), of("high"), of("tall")];
    for (label, on) in [
        ("up", toward([mm(3.), of("drop"), of("drop")], [0., 0., 1.])),
        ("down", toward([of("drop"), mm(2.), mm(1.)], [0., 0., -1.])),
        ("side", toward([of("drop"), mm(2.), mm(1.)], [1., 0., 0.])),
        ("lean", toward([mm(0.), of("drop"), mm(1.)], [1., 0., 2.])),
    ] {
        let model = part(shape(cone(on, radii())), vec![], sizes());
        assert_same(label, &model, "drop", &[0., 6., -6.]);
        assert_same(label, &model, "low", &[3.]);
        assert_same(label, &model, "high", &[11.]);
        assert_same(label, &model, "tall", &[5.]);
    }
    for (label, radii) in [
        ("pointed", [of("low"), mm(0.), of("tall")]),
        ("standing on its tip", [mm(0.), of("low"), of("tall")]),
    ] {
        let model = part(
            shape(cone(PlannedPlane::xy(), radii)),
            vec![],
            sizes()[..].to_vec(),
        );
        assert_same(label, &model, "low", &[8., 4.]);
        assert_same(label, &model, "tall", &[20.]);
    }
}

#[test]
fn cones_follow_a_move_in_every_direction() {
    for (label, way) in [("up", 1.), ("down", -1.)] {
        let on = toward([of("away"), of("away") * 2., of("away")], [0., 0., way]);
        let model = part(
            shape(cone(on, [of("low"), mm(5.), of("tall")])),
            vec![],
            vec![("low", mm(8.)), ("tall", mm(12.)), ("away", mm(0.))],
        );
        assert_same(label, &model, "away", &[0., 6., -6.]);
        assert_same(label, &model, "low", &[3., 5.]);
        assert_same(label, &model, "tall", &[5.]);
    }
}

#[test]
fn balls_follow_their_sizes_and_places() {
    for (label, center) in [
        ("level", [of("away"), of("away") * 2., mm(4.)]),
        ("lifted", [mm(3.), mm(2.), of("away")]),
    ] {
        let ball = PlannedShape::Sphere {
            center,
            radius: of("round"),
        };
        let model = part(
            shape(ball),
            vec![],
            vec![("away", mm(0.)), ("round", mm(6.))],
        );
        assert_same(label, &model, "away", &[0., 5., -5.]);
        assert_same(label, &model, "round", &[9.]);
    }
}

#[test]
fn turned_sketches_follow_their_sizes_and_places() {
    let sizes = || {
        vec![
            ("away", mm(2.)),
            ("wide", mm(9.)),
            ("tall", mm(12.)),
            ("drop", mm(0.)),
        ]
    };
    for (label, on, from) in [
        ("ring", front(mm(0.)), mm(0.)),
        ("solid", front(mm(0.)), of("away")),
        ("moved", front(of("drop")), mm(0.)),
        ("flat", PlannedPlane::xy_offset(of("drop")), mm(-1.)),
    ] {
        let sketch = spool(of("away"), of("wide"), of("tall"));
        let model = part(shape(revolved(on, sketch, from)), vec![], sizes());
        assert_same(label, &model, "away", &[2., 4.]);
        assert_same(label, &model, "wide", &[7.]);
        assert_same(label, &model, "tall", &[20.]);
        if matches!(label, "moved" | "flat") {
            assert_same(label, &model, "drop", &[0., 5., -5.]);
        }
    }
}

#[test]
fn parts_of_a_turn_follow_their_angle() {
    for (label, from, spin) in [
        ("ring", mm(0.), None),
        ("solid", mm(2.), None),
        ("other side", mm(20.), None),
        ("turned", mm(0.), Some(spun(CardinalAxis::PosZ, of("way")))),
    ] {
        let sketch = spool(mm(2.), mm(9.), of("tall"));
        let own = revolved_by(front(mm(0.)), sketch, from, of("angle"));
        let model = part(
            shape(own),
            spin.into_iter().collect(),
            vec![
                ("tall", mm(12.)),
                ("angle", Formula::degrees(90.)),
                ("way", Formula::degrees(0.)),
            ],
        );
        assert_same(label, &model, "angle", &[90., 35., 179., 290.]);
        assert_same(label, &model, "tall", &[20.]);
        if label == "turned" {
            assert_same(label, &model, "way", &[0., 50., 200.]);
        }
    }
    let sketch = spool(mm(2.), mm(9.), of("tall"));
    let half = revolved_by(front(mm(0.)), sketch, mm(0.), Formula::degrees(180.));
    let model = part(shape(half), vec![], vec![("tall", mm(12.))]);
    assert_same("half", &model, "tall", &[12., 20.]);
}

#[test]
fn round_tools_follow_a_turn_of_their_body() {
    let at = |x: f64, z: f64| [mm(x), mm(4.), mm(z)];
    let ball = PlannedShape::Sphere {
        center: at(8., 5.),
        radius: of("round"),
    };
    for (label, op, tool) in [
        (
            "sink",
            Boolean::Cut,
            cone(
                toward(at(20., 5.), [0., 0., -1.]),
                [of("round"), mm(1.), mm(9.)],
            ),
        ),
        (
            "nose",
            Boolean::Join,
            cone(
                toward(at(25., 2.2), [1., 0., 0.]),
                [of("round"), mm(1.), mm(12.)],
            ),
        ),
        ("ball", Boolean::Join, ball.clone()),
        ("socket", Boolean::Cut, ball.clone()),
        ("core", Boolean::Common, ball),
        (
            "groove",
            Boolean::Cut,
            revolved(
                PlannedPlane::xy_offset(mm(5.)),
                spool(mm(11.), of("round"), mm(8.)),
                mm(7.),
            ),
        ),
        (
            "around the turn",
            Boolean::Cut,
            revolved(front(mm(0.)), spool(mm(5.), of("round"), mm(3.)), mm(0.)),
        ),
    ] {
        let model = part(
            slab([mm(1.), mm(3.)], mm(0.)),
            vec![cut("tool", op, tool), spun(CardinalAxis::PosZ, of("angle"))],
            vec![("round", mm(3.)), ("angle", Formula::degrees(0.))],
        );
        assert_same(label, &model, "angle", &[0., 40., -90.]);
        assert_same(label, &model, "round", &[4.]);
    }
}

#[test]
fn round_bodies_follow_a_tilt() {
    let tilt = || spun(CardinalAxis::PosX, of("angle"));
    let post = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy_offset(mm(2.)),
            sketch: circle(5.),
            height: of("tall"),
            origin: StepOrigin::Authored,
        },
    };
    let radii = [mm(5.), mm(2.), of("tall")];
    for (label, first) in [
        ("post", post),
        ("cone", shape(cone(PlannedPlane::xy_offset(mm(2.)), radii))),
    ] {
        let model = part(
            first,
            vec![tilt()],
            vec![("tall", mm(12.)), ("angle", Formula::degrees(0.))],
        );
        assert_same(label, &model, "angle", &[0., 30., 90., -60.]);
        assert_same(label, &model, "tall", &[20.]);
    }
}

#[test]
fn plates_follow_a_tilt() {
    for (label, axis) in [
        ("x", CardinalAxis::PosX),
        ("y", CardinalAxis::NegY),
        ("z", CardinalAxis::PosZ),
    ] {
        let hole = pocket(
            PlannedPlane::xy_offset(mm(7.)),
            circle(4.),
            Depth::Blind(mm(3.)),
        );
        let first = slab([of("away") - mm(9.), mm(-6.)], mm(2.));
        let model = part(
            first,
            vec![hole, spun(axis, of("angle"))],
            vec![("away", mm(0.)), ("angle", Formula::degrees(0.))],
        );
        super::assert_same(label, &model, "angle", &[0., 30., 90., -60., 200.]);
        super::assert_same(label, &model, "away", &[3., -3.]);
    }
}

#[test]
fn later_steps_find_the_ends_of_round_bodies() {
    let radii = [mm(9.), mm(7.), of("tall")];
    let drill = pocket(PlannedPlane::xy_offset(mm(50.)), circle(4.), Depth::Through);
    let model = part(
        shape(cone(PlannedPlane::xy_offset(mm(1.)), radii.clone())),
        vec![drill],
        vec![("tall", mm(12.))],
    );
    assert_same("drill", &model, "tall", &[12., 30.]);
    let dish = step(
        "dish",
        Work::Pocket {
            on: Support::Face(feruscad_kernel::FaceName::feature("stock").end()),
            sketch: circle(4.),
            depth: Depth::Blind(mm(3.)),
        },
    );
    let model = part(
        shape(cone(PlannedPlane::xy(), radii)),
        vec![dish],
        vec![("tall", mm(12.))],
    );
    assert_same("dish", &model, "tall", &[12., 30.]);
}

/// Both ends of a pin at a level
type Ends<'a> = &'a dyn Fn(Formula) -> [[Formula; 3]; 2];

/// A cylinder from one place to another one
fn between(from: [Formula; 3], to: [Formula; 3]) -> (PlannedPlane, Formula) {
    let way: [_; 3] = std::array::from_fn(|i| to[i].clone() - from[i].clone());
    let [x, y, z] = way.clone();
    let far = (x.squared() + y.squared() + z.squared()).sqrt();
    let on = PlannedPlane::Axial {
        origin: Box::new(from),
        normal: Box::new(PlannedDirection::Vector(way)),
    };
    (on, far)
}

/// A block with a pin between two places that may follow `start` and `end`
fn pinned(
    [from, to]: [[Formula; 3]; 2],
    op: Boolean,
    then: Vec<PlannedFeature>,
) -> ParametricModel {
    let (on, height) = between(from, to);
    let tool = Operand::Prism {
        on,
        sketch: circle(3.),
        height,
    };
    let mut steps = vec![step("pin", Work::Boolean { op, tool })];
    steps.extend(then);
    let sizes = vec![
        ("start", mm(-2.)),
        ("end", mm(9.)),
        ("level", mm(4.)),
        ("angle", Formula::degrees(0.)),
    ];
    let model = part(slab([mm(0.), mm(0.)], mm(0.)), steps, sizes);
    // the pin looks the other way when its ends change places
    above_zero(&model, [of("end") - of("start")])
}

#[test]
fn cylinders_between_places_follow_their_ends() {
    let ends = || [of("start"), of("end")];
    let along_y = |level: Formula| ends().map(|own| [mm(20.), own, level.clone()]);
    let against_x = |level: Formula| {
        let [start, end] = ends();
        [end, start].map(|own| [own, mm(5.), level.clone()])
    };
    let slanted = |level: Formula| ends().map(|own| [own.clone(), own * 2., level.clone()]);
    let ways: [(&str, Ends); 3] = [
        ("along y", &along_y),
        ("against x", &against_x),
        ("slanted", &slanted),
    ];
    for (label, way) in ways {
        for op in [Boolean::Cut, Boolean::Join] {
            let raised = pinned(way(of("level")), op, vec![]);
            assert_same(label, &raised, "level", &[4., 3.5]);
            assert_same(label, &raised, "end", &[14.]);

            let turned = vec![spun(CardinalAxis::PosZ, of("angle"))];
            let turned = pinned(way(mm(4.)), op, turned);
            assert_same(label, &turned, "angle", &[0., 40., -75.]);
            assert_same(label, &turned, "end", &[14.]);
            assert_same(label, &turned, "start", &[-4., 1.]);
        }
    }
}

#[test]
fn round_bodies_that_no_sketch_holds_are_refused() {
    let refused = |own: PlannedShape| {
        let turn = spun(CardinalAxis::PosZ, of("angle"));
        let sizes = vec![("away", mm(3.)), ("angle", Formula::degrees(0.))];
        let model = part(shape(own), vec![turn], sizes);
        let rebuilt = model.rebuild().unwrap();
        let why = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap_err();
        let crate::FusionExportError::StrictHistoryRefused { reasons, .. } = why else {
            panic!("{why:?}")
        };
        let details = reasons.iter().filter_map(|own| own.consequence.as_deref());
        details.collect::<Vec<_>>().join("\n")
    };
    let now_full = refused(revolved_by(
        front(mm(0.)),
        spool(mm(2.), mm(9.), mm(12.)),
        mm(0.),
        of("angle") + Formula::degrees(360.),
    ));
    assert!(now_full.contains("a full one now"), "{now_full}");
    let now_half = refused(revolved_by(
        front(mm(0.)),
        spool(mm(2.), mm(9.), mm(12.)),
        mm(0.),
        of("angle") + Formula::degrees(180.),
    ));
    assert!(now_half.contains("a half one now"), "{now_half}");
    let tilting = refused(cone(
        toward([mm(0.), mm(0.), of("away")], [1., 0., 1.]),
        [5., 3., 9.].map(mm),
    ));
    assert!(tilting.contains("keeps its direction"), "{tilting}");
}

#[test]
fn round_bodies_follow_a_level_that_sizes_drive() {
    for (label, own) in [
        (
            "carried",
            revolved(front(mm(6.)), spool(of("away"), mm(9.), mm(12.)), mm(2.)),
        ),
        (
            "raised",
            cone(
                toward([mm(0.), mm(0.), of("away")], [0., 1., 0.]),
                [5., 5., 9.].map(mm),
            ),
        ),
        (
            "pointed",
            cone(
                toward([of("away"), of("away"), mm(0.)], [0., 0., 1.]),
                [5., 0., 4.].map(mm),
            ),
        ),
        (
            "ball",
            PlannedShape::Sphere {
                center: [of("away"), of("away") * 2., -of("away")],
                radius: mm(4.),
            },
        ),
    ] {
        let turn = spun(CardinalAxis::PosZ, of("angle"));
        let sizes = vec![("away", mm(3.)), ("angle", Formula::degrees(0.))];
        let model = part(shape(own), vec![turn], sizes);
        assert_same(label, &model, "angle", &[0., 35., -70.]);
        if label == "carried" {
            assert_same(label, &model, "away", &[3., 4.]);
        } else {
            assert_same(label, &model, "away", &[3., 0., -5.]);
        }
    }
}

#[test]
fn curved_outlines_turn_around_an_axis() {
    let profile = |own| PlannedLoop::Profile2d(Box::new(own));
    let bead = |x: f64| {
        let sketch = |outline| {
            PlannedSketch::new(
                vec![PlannedPoint {
                    name: key("m"),
                    near: v2(x, 1.),
                }],
                vec![PlannedRule::At {
                    point: key("m"),
                    x: mm(x),
                    y: mm(1.),
                }],
                outline,
                vec![],
            )
            .unwrap()
        };
        [
            (
                "circle",
                sketch(PlannedLoop::Circle {
                    center: key("m"),
                    radius: of("round"),
                }),
            ),
            (
                "rounded",
                sketch(PlannedLoop::RoundedRectangle {
                    center: key("m"),
                    width: mm(10.),
                    height: mm(9.),
                    radius: of("round"),
                }),
            ),
            (
                "slot",
                sketch(profile(PlannedProfile2d::Slot {
                    from: [mm(x), mm(1.)],
                    to: [mm(x), mm(8.)],
                    width: of("round") * 2.,
                })),
            ),
        ]
    };
    for (label, sketch) in bead(12.) {
        let model = part(
            shape(revolved(front(mm(0.)), sketch, mm(0.))),
            vec![],
            vec![("round", mm(3.))],
        );
        assert_same(label, &model, "round", &[3., 2.]);
    }
}

#[test]
fn through_pocket_keeps_cutting_when_exported_stock_bounds_swap() {
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let top = mm(10.) + of("offset");
    let stock = PlannedSketch::new(
        vec![
            PlannedPoint {
                name: a.clone(),
                near: v2(0., 0.),
            },
            PlannedPoint {
                name: b.clone(),
                near: v2(20., 0.),
            },
            PlannedPoint {
                name: c.clone(),
                near: v2(20., 10.),
            },
            PlannedPoint {
                name: d.clone(),
                near: v2(0., 10.),
            },
        ],
        vec![
            PlannedRule::At {
                point: a.clone(),
                x: mm(0.),
                y: mm(0.),
            },
            PlannedRule::At {
                point: b.clone(),
                x: mm(20.),
                y: mm(0.),
            },
            PlannedRule::At {
                point: c.clone(),
                x: mm(20.),
                y: top.clone(),
            },
            PlannedRule::At {
                point: d.clone(),
                x: mm(0.),
                y: top,
            },
        ],
        PlannedLoop::UnorientedPolygon(vec![a, b, c, d]),
        vec![],
    )
    .unwrap();
    let pocket_sketch = PlannedSketch::new(
        vec![
            PlannedPoint {
                name: key("p"),
                near: v2(5., -15.),
            },
            PlannedPoint {
                name: key("q"),
                near: v2(15., -15.),
            },
            PlannedPoint {
                name: key("r"),
                near: v2(15., -5.),
            },
            PlannedPoint {
                name: key("s"),
                near: v2(5., -5.),
            },
        ],
        vec![
            PlannedRule::At {
                point: key("p"),
                x: mm(5.),
                y: mm(-15.),
            },
            PlannedRule::At {
                point: key("q"),
                x: mm(15.),
                y: mm(-15.),
            },
            PlannedRule::At {
                point: key("r"),
                x: mm(15.),
                y: mm(-5.),
            },
            PlannedRule::At {
                point: key("s"),
                x: mm(5.),
                y: mm(-5.),
            },
        ],
        PlannedLoop::Polygon(vec![key("p"), key("q"), key("r"), key("s")]),
        vec![],
    )
    .unwrap();
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: stock,
            height: mm(20.),
            origin: StepOrigin::Authored,
        },
    };
    let steps = vec![
        step(
            "tipped",
            Work::Move(PlannedTransform::RotateAxis {
                axis: CardinalAxis::PosX,
                angle: Formula::degrees(90.),
            }),
        ),
        step(
            "slot",
            Work::Pocket {
                on: Support::Plane(PlannedPlane::xy_offset(mm(30.))),
                sketch: pocket_sketch,
                depth: Depth::Through,
            },
        ),
    ];
    let model = part(first, steps, vec![("offset", mm(0.))]);
    assert_same("swapped_bounds", &model, "offset", &[0., -20., 5.]);
}

#[test]
fn partial_diagonal_revolve_follows_profile_across_axis() {
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(4., 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(4.) + of("offset"),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(2.),
        },
        vec![],
    )
    .unwrap();
    let revolved = PlannedShape::Revolve {
        on: PlannedPlane::xy(),
        sketch,
        axis_origin: [0.; 2].map(mm),
        axis_dir: [1., 1.].map(Formula::number),
        angle: Formula::degrees(90.),
    };
    let model = part(shape(revolved), vec![], vec![("offset", mm(0.))]);
    assert_same("diagonal_cross", &model, "offset", &[0., -8., 2.]);
}

#[test]
fn partial_revolve_with_nonzero_axis_driver_crosses_axis() {
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(10., 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(10.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(1.),
        },
        vec![],
    )
    .unwrap();
    let revolved = PlannedShape::Revolve {
        on: PlannedPlane::xy(),
        sketch,
        axis_origin: [of("axis_x"), mm(0.)],
        axis_dir: [0., 1.].map(Formula::number),
        angle: Formula::degrees(90.),
    };
    let model = part(shape(revolved), vec![], vec![("axis_x", mm(5.))]);
    assert_same("nonzero_axis_cross", &model, "axis_x", &[5., 15., 2.]);
}

#[test]
fn partial_large_driven_revolve_stays_within_reach() {
    let sketch = PlannedSketch::new(
        vec![
            PlannedPoint {
                name: key("a"),
                near: v2(180_000., 0.),
            },
            PlannedPoint {
                name: key("b"),
                near: v2(190_000., 0.),
            },
            PlannedPoint {
                name: key("c"),
                near: v2(190_000., 10_000.),
            },
            PlannedPoint {
                name: key("d"),
                near: v2(180_000., 10_000.),
            },
        ],
        vec![
            PlannedRule::At {
                point: key("a"),
                x: of("inner"),
                y: mm(0.),
            },
            PlannedRule::At {
                point: key("b"),
                x: of("inner") + mm(10_000.),
                y: mm(0.),
            },
            PlannedRule::At {
                point: key("c"),
                x: of("inner") + mm(10_000.),
                y: mm(10_000.),
            },
            PlannedRule::At {
                point: key("d"),
                x: of("inner"),
                y: mm(10_000.),
            },
        ],
        PlannedLoop::Polygon(vec![key("a"), key("b"), key("c"), key("d")]),
        vec![],
    )
    .unwrap();
    let revolved = PlannedShape::Revolve {
        on: PlannedPlane::xy(),
        sketch,
        axis_origin: [0.; 2].map(mm),
        axis_dir: [0., 1.].map(Formula::number),
        angle: Formula::degrees(90.),
    };
    let model = part(shape(revolved), vec![], vec![("inner", mm(180_000.))]);
    for value in [180_000., 170_000.] {
        let [source, file] = after(&model, "inner", value);
        let (a, b) = (source.volume(), file.volume());
        assert!(
            (a - b).abs() < a * 1e-4,
            "large_driven_revolve, inner = {value}: volume {b} and not {a}"
        );
        let both = source.intersect(&file).unwrap().volume();
        assert!(
            (a - both).abs() < a * 1e-4,
            "large_driven_revolve, inner = {value}: only {both} of {a} is shared"
        );
    }
}
