//! Edit, rebuild and reopen parts with driven turns, computed outlines and round shapes

use super::*;
use feruscad_files::parametric::{
    Check, Limit, PlannedRequirement, PlannedSegment2d, PlannedShape, Purpose,
};
use feruscad_kernel::trig;

/// The area or volume of a shape with given sizes
type Measure<'a, T> = &'a dyn Fn(T) -> f64;

fn degrees(value: f64) -> Formula {
    Formula::degrees(value)
}

fn sized(name: &str, sketch: PlannedSketch) -> FirstFeature {
    first(name, PlannedPlane::xy(), sketch, of("thick"))
}

fn shape(own: PlannedShape) -> FirstFeature {
    FirstFeature {
        name: key("stock"),
        work: FirstWork::Shape(own),
    }
}

fn outline(own: PlannedProfile2d) -> PlannedSketch {
    let own = PlannedLoop::Profile2d(Box::new(own));
    PlannedSketch::new(vec![], vec![], own, vec![]).unwrap()
}

fn matches(label: &str, part: &Reopened, volume: f64) {
    close(part.saved.volume(), volume, volume * 2e-3, label);
}

#[test]
fn a_plate_turns_with_its_angle() {
    let source = model(
        &[("thick", mm(6.)), ("angle", degrees(0.))],
        plate(),
        vec![
            later("turned", Work::Move(turn(CardinalAxis::PosZ, of("angle")))),
            drill(
                "bore",
                Support::Face(face("stock").end()),
                circle(mm(5.), mm(5.), mm(2.)),
                None,
                PlannedDrillHead::Plain,
            ),
        ],
    );
    let changes = [
        ("angle", degrees(30.)),
        ("angle", degrees(-60.)),
        ("angle", degrees(0.)),
        ("thick", mm(9.)),
    ];
    edits("turned", source, &changes, |label, model, part| {
        let (sin, cos) = trig::sin_cos(value(model, "angle").to_radians());
        let corners = [[0., 0.], [60., 0.], [60., 40.], [0., 40.]];
        let far = corners.map(|[x, y]| x * cos - y * sin);
        let bounds = part.saved.bounds();
        close(
            bounds.low.x,
            far.into_iter().fold(0., f64::min),
            0.01,
            label,
        );
        close(
            bounds.high.x,
            far.into_iter().fold(0., f64::max),
            0.01,
            label,
        );
        assert!(part.has_equation("angle"), "{label}");
    });
}

#[test]
fn a_plate_tilts_with_its_angle() {
    let source = model(
        &[("thick", mm(6.)), ("tilt", degrees(0.))],
        plate(),
        vec![later(
            "tilted",
            Work::Move(turn(CardinalAxis::PosX, of("tilt"))),
        )],
    );
    let changes = [
        ("tilt", degrees(25.)),
        ("tilt", degrees(-40.)),
        ("thick", mm(9.)),
    ];
    edits("tilted", source, &changes, |label, model, part| {
        let (sin, cos) = trig::sin_cos(value(model, "tilt").to_radians());
        let thick = value(model, "thick");
        let bounds = part.saved.bounds();
        close(
            bounds.high.z,
            (40. * sin).max(0.) + thick * cos,
            0.01,
            label,
        );
        close(bounds.low.z, (40. * sin).min(0.), 0.01, label);
        matches(label, part, 2400. * thick);
    });
}

#[test]
fn an_offset_of_zero_goes_to_both_sides() {
    let ground = PlannedPlane::xy_offset(of("drop"));
    let sketch = rectangle([of("drop"), mm(0.)], [mm(20.), mm(10.)], [0., 0., 20., 10.]);
    let source = model(
        &[("thick", mm(6.)), ("drop", mm(0.))],
        first("stock", ground, sketch, of("thick")),
        vec![later(
            "moved",
            Work::Move(translate(mm(0.), of("drop"), of("drop"))),
        )],
    );
    let changes = [("drop", mm(4.)), ("drop", mm(-7.)), ("drop", mm(0.))];
    edits("drop", source, &changes, |label, model, part| {
        let (drop, low) = (value(model, "drop"), part.saved.bounds().low);
        close(low.x, drop, 1e-6, label);
        close(low.y, drop, 1e-6, label);
        close(low.z, 2. * drop, 1e-6, label);
    });
}

#[test]
fn a_rounded_plate_keeps_its_window() {
    let rounded = |sizes: [Formula; 3]| {
        let [width, height, radius] = sizes;
        PlannedLoop::RoundedRectangle {
            center: key("m"),
            width,
            height,
            radius,
        }
    };
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(5.),
            y: mm(3.),
        }],
        rounded([of("wide"), mm(30.), of("corner")]),
        vec![rounded([of("wide") / 2., mm(12.), of("corner") / 2.])],
    )
    .unwrap();
    let source = model(
        &[("thick", mm(6.)), ("wide", mm(50.)), ("corner", mm(4.))],
        sized("stock", sketch),
        vec![],
    );
    let changes = [("corner", mm(7.)), ("wide", mm(36.)), ("thick", mm(3.))];
    edits("rounded", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let area = |w: f64, h: f64, r: f64| w * h - (4. - PI) * r * r;
        let (wide, corner) = (size("wide"), size("corner"));
        let wanted = area(wide, 30., corner) - area(wide / 2., 12., corner / 2.);
        matches(label, part, wanted * size("thick"));
    });
}

#[test]
fn computed_outlines_follow_their_sizes() {
    let half = || of("size") / 2.;
    let sizes = [("thick", mm(6.)), ("size", mm(12.))];
    let slot = PlannedProfile2d::Slot {
        from: [mm(0.), mm(0.)],
        to: [mm(20.), mm(0.)],
        width: of("size"),
    };
    let hexagon = PlannedProfile2d::RegularPolygon {
        center: [mm(1.), mm(2.)],
        radius: of("size"),
        sides: Formula::number(6.),
        rotation: degrees(10.),
    };
    let path = PlannedProfile2d::Path {
        start: [mm(0.), mm(0.)],
        segments: vec![
            PlannedSegment2d::LineTo {
                x: mm(20.),
                y: mm(0.),
            },
            PlannedSegment2d::ArcTo {
                through: [mm(20.) + half(), half()],
                x: mm(20.),
                y: of("size"),
            },
            PlannedSegment2d::LineTo {
                x: mm(0.),
                y: of("size"),
            },
        ],
        closed: true,
    };
    let root = 3_f64.sqrt();
    let cases: [(&str, _, Measure<f64>); 3] = [
        ("slot", slot, &|size| 20. * size + PI * size * size / 4.),
        ("hexagon", hexagon, &|size| 1.5 * root * size * size),
        ("path", path, &|size| 20. * size + PI * size * size / 8.),
    ];
    for (label, own, area) in cases {
        let source = model(&sizes, sized("stock", outline(own)), vec![]);
        let changes = [("size", mm(7.)), ("thick", mm(4.))];
        edits(label, source, &changes, |label, model, part| {
            matches(
                label,
                part,
                area(value(model, "size")) * value(model, "thick"),
            );
        });
    }
}

fn cone(on: PlannedPlane) -> PlannedShape {
    PlannedShape::Cone {
        on,
        bottom_radius: of("wide"),
        top_radius: mm(4.),
        height: of("tall"),
    }
}

fn ring(angle: Formula) -> PlannedShape {
    PlannedShape::Revolve {
        on: PlannedPlane::facing(
            [0.; 3].map(mm),
            PlannedDirection::Cardinal(CardinalAxis::NegY),
        ),
        sketch: rectangle(
            [of("wide"), mm(0.)],
            [mm(4.), of("tall")],
            [8., 0., 4., 12.],
        ),
        axis_origin: [0.; 2].map(mm),
        axis_dir: [0., 1.].map(Formula::number),
        angle,
    }
}

#[test]
fn round_shapes_follow_their_sizes() {
    let sizes = [
        ("wide", mm(8.)),
        ("tall", mm(12.)),
        ("angle", degrees(120.)),
    ];
    let ball = PlannedShape::Sphere {
        center: [mm(3.), of("tall"), mm(1.)],
        radius: of("wide"),
    };
    let band = |wide: f64| trig::pow(wide + 4., 2.) - wide * wide;
    let cases: [(&str, _, Measure<[f64; 3]>); 4] = [
        ("cone", cone(PlannedPlane::xy()), &|[wide, tall, _]| {
            cone_volume(wide, 4., tall)
        }),
        ("ball", ball, &|[wide, ..]| {
            4. / 3. * PI * trig::pow(wide, 3.)
        }),
        ("ring", ring(degrees(360.)), &|[wide, tall, _]| {
            PI * band(wide) * tall
        }),
        ("part of a ring", ring(of("angle")), &|[
            wide,
            tall,
            angle,
        ]| {
            PI * band(wide) * tall * angle / 360.
        }),
    ];
    for (label, own, volume) in cases {
        let used = if label == "part of a ring" { 3 } else { 2 };
        let source = model(&sizes[..used], shape(own), vec![]);
        let changes = [("wide", mm(6.)), ("tall", mm(9.)), ("angle", degrees(250.))];
        edits(label, source, &changes[..used], |label, model, part| {
            let angle = if used == 3 { value(model, "angle") } else { 0. };
            let own = [value(model, "wide"), value(model, "tall"), angle];
            matches(label, part, volume(own));
        });
    }
}

#[test]
fn round_tools_cut_and_join_a_plate() {
    let ball = PlannedShape::Sphere {
        center: [mm(44.), mm(20.), of("thick")],
        radius: of("wide"),
    };
    let on = PlannedPlane::xy_offset(of("thick") - of("tall"));
    let source = model(
        &[("thick", mm(20.)), ("wide", mm(8.)), ("tall", mm(12.))],
        plate(),
        vec![
            later("shifted", Work::Move(translate(mm(-15.), mm(-20.), mm(0.)))),
            combine("seat", Boolean::Cut, Operand::Shape(cone(on))),
            later("back", Work::Move(translate(mm(15.), mm(20.), mm(0.)))),
            combine("knob", Boolean::Join, Operand::Shape(ball)),
        ],
    );
    let changes = [("wide", mm(6.)), ("tall", mm(9.)), ("thick", mm(15.))];
    edits("tools", source, &changes, |label, model, part| {
        let size = |name| value(model, name);
        let (wide, thick) = (size("wide"), size("thick"));
        let knob = 2. / 3. * PI * trig::pow(wide, 3.);
        let wanted = 2400. * thick - cone_volume(wide, 4., size("tall")) + knob;
        matches(label, part, wanted);
    });
}

#[test]
fn sizes_use_the_least_the_most_and_a_root() {
    let (left, right) = (|| of("left"), || of("right"));
    let source = model(
        &[
            ("left", mm(3.)),
            ("right", mm(4.)),
            ("least", left().min(right())),
            ("most", left().max(right())),
            ("root", (left() * left() + right() * right()).sqrt()),
        ],
        first(
            "stock",
            PlannedPlane::xy(),
            rectangle(
                [mm(0.), mm(0.)],
                [of("least"), of("most")],
                [0., 0., 3., 4.],
            ),
            of("root"),
        ),
        vec![],
    );
    let changes = [("left", mm(8.)), ("right", mm(6.)), ("left", mm(6.))];
    edits("functions", source, &changes, |label, model, part| {
        let (left, right) = (value(model, "left"), value(model, "right"));
        let high = part.saved.bounds().high;
        close(high.x, left.min(right), 1e-6, label);
        close(high.y, left.max(right), 1e-6, label);
        close(high.z, trig::hypot(left, right), 1e-6, label);
    });
}

#[test]
fn through_pocket_keeps_cutting_after_stock_bounds_swap() {
    let [a, b, c, d] = ["a", "b", "c", "d"].map(key);
    let top = mm(10.) + of("offset");
    let stock_sketch = PlannedSketch::new(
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
    let pocket_sketch = fixed_rectangle(5., -15., 10., 10.);
    let source = model(
        &[("offset", mm(0.))],
        first("stock", PlannedPlane::xy(), stock_sketch, mm(20.)),
        vec![
            later("tipped", Work::Move(turn(CardinalAxis::PosX, degrees(90.)))),
            later(
                "slot",
                Work::Pocket {
                    on: Support::Plane(PlannedPlane::xy_offset(mm(30.))),
                    sketch: pocket_sketch,
                    depth: Depth::Through,
                },
            ),
        ],
    );
    let changes = [("offset", mm(-20.)), ("offset", mm(5.))];
    edits("swapped_bounds", source, &changes, |label, model, part| {
        let top = 10. + value(model, "offset");
        let bounds = part.saved.bounds();
        close(bounds.low.z, top.min(0.), 1e-4, label);
        close(bounds.high.z, top.max(0.), 1e-4, label);
        matches(label, part, (20. * 20. - 10. * 10.) * top.abs());
    });
}

#[test]
fn shared_parameter_dag_exports_quickly() {
    let mut names = vec!["dim_0".to_owned(), "dim_1".to_owned()];
    let mut params = vec![(key("dim_0"), mm(1.)), (key("dim_1"), mm(1.))];
    for i in 2..50 {
        let name = format!("dim_{i}");
        let expr = (of(&names[i - 1]) + of(&names[i - 2])) / 2.;
        params.push((key(&name), expr));
        names.push(name);
    }
    let sketch = rectangle(
        [of("dim_49"), mm(0.)],
        [mm(10.), mm(10.)],
        [1., 0., 10., 10.],
    );
    let source = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(params.into_iter().collect()).unwrap(),
            parts: vec![PlannedPart::single(
                key("part"),
                first("stock", PlannedPlane::xy(), sketch, mm(5.)),
                vec![],
            )],
            ..Default::default()
        },
    )
    .unwrap();
    let part = reopen("shared_dag", &source);
    close(part.saved.bounds().low.x, 1., 1e-6, "shared_dag");
    matches("shared_dag", &part, 500.);
}

#[test]
fn partial_revolve_around_a_diagonal_axis() {
    let diagonal = |angle: Formula| PlannedShape::Revolve {
        on: PlannedPlane::xy(),
        sketch: circle(mm(4.), mm(0.), mm(1.)),
        axis_origin: [0.; 2].map(mm),
        axis_dir: [1., 1.].map(Formula::number),
        angle,
    };
    let torus_volume = |angle: f64| {
        let major = 4. / 2_f64.sqrt();
        2. * PI * major * PI * (angle / 360.)
    };
    let fixed = model(&[], shape(diagonal(degrees(90.))), vec![]);
    let part = reopen("diagonal_fixed", &fixed);
    matches("diagonal_fixed", &part, torus_volume(90.));

    let driven = model(
        &[("angle", degrees(90.))],
        shape(diagonal(of("angle"))),
        vec![],
    );
    let changes = [("angle", degrees(150.)), ("angle", degrees(60.))];
    edits("diagonal_driven", driven, &changes, |label, model, part| {
        matches(label, part, torus_volume(value(model, "angle")));
    });
}

#[test]
fn a_path_arc_needs_a_bound_for_its_bend() {
    let make = |slide: Formula| {
        let path = PlannedProfile2d::Path {
            start: [mm(0.), mm(0.)],
            segments: vec![
                PlannedSegment2d::LineTo {
                    x: slide,
                    y: mm(0.),
                },
                PlannedSegment2d::ArcTo {
                    through: [mm(24.), mm(5.)],
                    x: mm(20.),
                    y: mm(10.),
                },
                PlannedSegment2d::LineTo {
                    x: mm(0.),
                    y: mm(10.),
                },
            ],
            closed: true,
        };
        first("stock", PlannedPlane::xy(), outline(path), mm(5.))
    };

    let fixed = model(&[], make(mm(20.)), vec![]);
    let fixed_part = reopen("fixed_arc_path", &fixed);
    assert_eq!(fixed_part.inferred("arc_bend_side"), 0);

    let moved = model(&[("slide", mm(0.))], make(mm(20.) + of("slide")), vec![]);
    assert_refused(&moved, "stock", "on one side of its chord");

    // the middle of the arc lies on its chord once the line is 8 mm longer
    let check = Check::Formula {
        left: of("slide"),
        limit: Limit::Less,
        right: mm(8.),
    };
    let kept = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: moved.parameters().clone(),
            parts: moved.parts().to_vec(),
            requirements: vec![PlannedRequirement {
                name: key("bend"),
                purpose: Purpose::Functional,
                reason: "the arc bends outwards".into(),
                check,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let kept_part = reopen("moved_arc_path", &kept);
    assert_eq!(kept_part.inferred("arc_bend_side"), 1);
}
