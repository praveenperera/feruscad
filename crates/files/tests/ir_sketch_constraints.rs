//! A bracket with a construction circle tangent to its base and right edge.

use feruscad_files::parametric::*;
use feruscad_kernel::v2;

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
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
    let first = FirstFeature {
        name: key("pad"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: Formula::mm(2.),
            origin: StepOrigin::Authored,
        },
    };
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
    let first = &rebuilt.model().parts()[0].single_body().unwrap().first;
    let FirstWork::Pad { sketch, .. } = &first.work else {
        panic!("missing pad")
    };
    let status = state
        .solution(sketch, rebuilt.model().parameters())
        .unwrap()
        .status();
    assert_eq!(status.freedom(), state.freedom);
    assert_eq!(status.redundant(), 2);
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
