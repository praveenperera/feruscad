//! A bracket with a construction circle tangent to its base and right edge.

use feruscad_files::parametric::*;
use feruscad_kernel::v2;

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}

fn pad(sketch: PlannedSketch) -> FirstFeature {
    FirstFeature {
        name: key("pad"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: Formula::mm(2.),
            origin: StepOrigin::Authored,
        },
    }
}

fn bracket() -> ParametricModel {
    use PlannedRule::*;
    let points = [
        ("a", 0., 0.),
        ("b", 14., 0.),
        ("c", 14., 8.),
        ("d", 0., 8.),
        ("base", 7., 0.),
        ("top", 7., 8.),
        ("cam", 12., 2.),
        ("rim", 14., 2.),
    ]
    .map(|(name, x, y)| PlannedPoint {
        name: key(name),
        near: v2(x, y),
    });
    let rules = vec![
        At {
            point: key("a"),
            x: Formula::mm(0.),
            y: Formula::mm(0.),
        },
        Horizontal {
            a: key("a"),
            b: key("b"),
        },
        DistanceX {
            a: key("a"),
            b: key("cam"),
            offset: of("width"),
        },
        DistanceY {
            a: key("d"),
            b: key("a"),
            offset: of("offset"),
        },
        Perpendicular {
            a: key("a"),
            b: key("b"),
            c: key("a"),
            d: key("d"),
        },
        Parallel {
            a: key("a"),
            b: key("b"),
            c: key("c"),
            d: key("d"),
        },
        Vertical {
            a: key("b"),
            b: key("c"),
        },
        TangentLineCircle {
            a: key("a"),
            b: key("b"),
            center: key("cam"),
            radius: of("radius"),
        },
        PointOnCircle {
            point: key("rim"),
            center: key("cam"),
            radius: of("radius"),
        },
        Horizontal {
            a: key("cam"),
            b: key("rim"),
        },
        Vertical {
            a: key("rim"),
            b: key("b"),
        },
        Midpoint {
            point: key("base"),
            a: key("a"),
            b: key("b"),
        },
        Midpoint {
            point: key("top"),
            a: key("d"),
            b: key("c"),
        },
        Symmetric {
            a: key("a"),
            b: key("b"),
            axis_a: key("base"),
            axis_b: key("top"),
        },
    ];
    let outline = PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec());
    let sketch = PlannedSketch::new(points.to_vec(), rules, outline, vec![]).unwrap();
    let first = pad(sketch);
    let parameters = Parameters::new(
        [("width", 12.), ("offset", -8.), ("radius", 2.)]
            .map(|(k, v)| (key(k), Formula::mm(v)))
            .to_vec(),
    )
    .unwrap();
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts: vec![PlannedPart::single(key("bracket"), first, vec![])],
            requirements: vec![PlannedRequirement {
                name: key("fits"),
                purpose: Purpose::Functional,
                reason: String::new(),
                check: Check::Measured {
                    part: key("bracket"),
                    measurement: Measurement::SizeX,
                    limit: Limit::AtMost,
                    size: Formula::mm(15.),
                },
            }],
            ..Default::default()
        },
    )
    .unwrap()
}

fn check(rebuilt: &Rebuilt, width: f64, depth: f64, radius: f64) {
    let body = rebuilt.parts()[0].single_body().unwrap();
    let state = &body.sketches[0];
    assert_eq!(state.freedom, 0);
    assert_eq!(state.status(), ConstraintStatus::Redundant { redundant: 2 });
    let place = |name: &str| {
        state
            .places
            .iter()
            .find(|(k, _)| k == &key(name))
            .unwrap()
            .1
    };
    assert!(place("cam").distance_to(v2(width, radius)) < 1e-8);
    assert!(place("c").distance_to(v2(width + radius, depth)) < 1e-8);
    assert!((body.solid.volume() - 2. * (width + radius) * depth).abs() < 1e-6);
}

#[test]
fn a_coordinate_defined_center_replaces_an_unused_saved_guess() {
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("center"),
            near: v2(1_000_001., 0.),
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
    let model = ParametricModel::new(
        key("disc"),
        ModelParts {
            parts: vec![PlannedPart::single(key("plate"), pad(sketch), vec![])],
            ..Default::default()
        },
    )
    .unwrap();
    let rebuilt = model.rebuild().unwrap();
    let body = rebuilt.parts()[0].single_body().unwrap();
    assert_eq!(body.sketches[0].places[0].1, v2(0., 0.));
    assert_eq!(
        body.sketches[0].status(),
        ConstraintStatus::FullyConstrained
    );
    assert!((body.solid.bounds().high.x - 2.).abs() < 1e-6);
}

#[test]
fn moving_a_coordinate_line_preserves_the_authored_tangent_side() {
    for side in [-1., 1.] {
        let points =
            [("a", 0., 0.), ("b", 10., 0.), ("center", 5., 3. * side)].map(|(name, x, y)| {
                PlannedPoint {
                    name: key(name),
                    near: v2(x, y),
                }
            });
        let end = |name, x| PlannedRule::Coordinates {
            point: key(name),
            x: Formula::mm(x),
            y: of("base"),
        };
        let sketch = PlannedSketch::new(
            points.to_vec(),
            vec![
                end("a", 0.),
                end("b", 10.),
                PlannedRule::DistanceX {
                    a: key("a"),
                    b: key("center"),
                    offset: Formula::mm(5.),
                },
                PlannedRule::TangentLineCircle {
                    a: key("a"),
                    b: key("b"),
                    center: key("center"),
                    radius: Formula::mm(2.),
                },
            ],
            PlannedLoop::Circle {
                center: key("center"),
                radius: Formula::mm(2.),
            },
            vec![],
        )
        .unwrap();
        let model = ParametricModel::new(
            key("design"),
            ModelParts {
                parameters: Parameters::new(vec![(key("base"), Formula::mm(0.))]).unwrap(),
                parts: vec![PlannedPart::single(key("disc"), pad(sketch), vec![])],
                ..Default::default()
            },
        )
        .unwrap();
        let prior = model.rebuild().unwrap();
        let edited = model
            .with_parameter(&key("base"), Formula::mm(side * 10.))
            .unwrap();
        let (next, _) = edited.rebuild_from(&prior).unwrap();
        let full = edited.rebuild().unwrap();
        for (built, height) in [(&prior, 2.), (&next, 12.), (&full, 12.)] {
            let body = built.parts()[0].single_body().unwrap();
            let state = &body.sketches[0];
            assert_eq!(state.status(), ConstraintStatus::FullyConstrained);
            assert!(state.places[2].1.distance_to(v2(5., side * height)) < 1e-8);
            assert!((body.solid.bounds().high.y - (side * height + 2.)).abs() < 1e-6);
        }
    }
}

#[test]
fn edit_each_driver_and_remeasure() {
    let prior = bracket().rebuild().unwrap();
    check(&prior, 12., 8., 2.);
    assert_eq!(
        prior.model().status(&key("fits")).unwrap(),
        &Status::Measured
    );
    for (name, value, width, depth, radius) in [
        ("width", 15., 15., 8., 2.),
        ("offset", -10., 12., 10., 2.),
        ("radius", 4., 12., 8., 4.),
    ] {
        let edited = prior
            .model()
            .with_parameter(&key(name), Formula::mm(value))
            .unwrap();
        assert!(matches!(
            edited.status(&key("fits")),
            Ok(Status::Invalidated {
                held_before: true,
                ..
            })
        ));
        let (next, report) = edited.rebuild_from(&prior).unwrap();
        assert_eq!(report.rebuilt_parts, [key("bracket")]);
        assert_eq!(report.rechecked_requirements, [key("fits")]);
        check(&next, width, depth, radius);
        assert_eq!(
            next.parts()[0].single_body().unwrap().sketches,
            edited.rebuild().unwrap().parts()[0]
                .single_body()
                .unwrap()
                .sketches
        );
        assert_eq!(
            matches!(next.model().status(&key("fits")), Ok(Status::Failed { .. })),
            width + radius > 15.
        );
    }
}

#[test]
fn renamed_drivers_and_invalid_dimensions() {
    let mut model = bracket();
    for (from, to) in [("width", "span"), ("radius", "reach"), ("offset", "drop")] {
        model = model.with_parameter_renamed(&key(from), &key(to)).unwrap();
    }
    let edited = model
        .with_parameter(&key("reach"), Formula::mm(3.))
        .unwrap();
    check(&edited.rebuild().unwrap(), 12., 8., 3.);
    assert!(
        edited
            .with_parameter(&key("span"), Formula::degrees(3.))
            .is_err()
    );
    for bad in [0., -1.] {
        assert!(matches!(
            edited.with_parameter(&key("reach"), Formula::mm(bad)),
            Err(ModelError::InvalidSize { .. })
        ));
    }
}

#[test]
fn rotated_lines_and_displaced_construction_points_rebuild_together() {
    use PlannedRule::*;
    let points = [
        ("a", 0., 0.),
        ("b", 10., 0.),
        ("up", 10., 0.),
        ("left", 0., 10.),
        ("mirror", 8., 15.),
        ("center", -7., 12.),
        ("free", 3., 5.),
    ]
    .map(|(name, x, y)| PlannedPoint {
        name: key(name),
        near: v2(x, y),
    });
    let fix = |name, x| At {
        point: key(name),
        x: Formula::mm(x),
        y: Formula::mm(0.),
    };
    let length = |name| Distance {
        a: key("a"),
        b: key(name),
        length: Formula::mm(10.),
    };
    let rules = vec![
        fix("a", 0.),
        fix("b", 10.),
        length("up"),
        length("left"),
        Perpendicular {
            a: key("a"),
            b: key("up"),
            c: key("a"),
            d: key("b"),
        },
        Parallel {
            a: key("a"),
            b: key("left"),
            c: key("a"),
            d: key("b"),
        },
        Symmetric {
            a: key("up"),
            b: key("mirror"),
            axis_a: key("a"),
            axis_b: key("b"),
        },
        DistanceX {
            a: key("a"),
            b: key("center"),
            offset: Formula::mm(4.),
        },
        TangentLineCircle {
            a: key("a"),
            b: key("b"),
            center: key("center"),
            radius: Formula::mm(2.),
        },
        Horizontal {
            a: key("a"),
            b: key("b"),
        },
    ];
    let outline = PlannedLoop::Polygon(["a", "b", "up"].map(key).to_vec());
    let sketch = PlannedSketch::new(points.to_vec(), rules, outline, vec![]).unwrap();
    let model = ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![PlannedPart::single(key("triangle"), pad(sketch), vec![])],
            ..Default::default()
        },
    )
    .unwrap();
    let rebuilt = model.rebuild().unwrap();
    let body = rebuilt.parts()[0].single_body().unwrap();
    let state = &body.sketches[0];
    assert_eq!(
        state.status(),
        ConstraintStatus::UnderConstrainedRedundant {
            dof: 2,
            redundant: 1
        }
    );
    assert_eq!(state.freedom, 2);
    for (name, expected) in [
        ("up", v2(0., 10.)),
        ("left", v2(-10., 0.)),
        ("mirror", v2(0., -10.)),
        ("center", v2(4., 2.)),
    ] {
        let (_, place) = state.places.iter().find(|(k, _)| k == &key(name)).unwrap();
        assert!(place.distance_to(expected) < 1e-8, "{name} at {place:?}");
    }
    assert!((body.solid.volume() - 10. * 10.).abs() < 1e-6);
}
