//! Constraint diagnostics and geometric solutions on synthetic sketches

use feruscad_kernel::{ConstraintStatus, Sketch, SketchError, SketchRule::*, v2};

#[test]
fn scalar_rank_distinguishes_motion_and_redundancy() {
    let mut sketch = Sketch::new();
    let a = sketch.pin(v2(1., 1.));
    let b = sketch.pin(v2(3., 2.));
    let fix = At {
        pin: a,
        place: v2(0., 0.),
    };
    sketch.require(fix);
    sketch.require(DistanceX { a, b, offset: -4. });
    assert_eq!(
        sketch.solve().unwrap().status(),
        ConstraintStatus::UnderConstrained { dof: 1 }
    );
    let mut repeated = sketch.clone();
    repeated.require(fix);
    let solved = repeated.solve().unwrap();
    assert_eq!(
        solved.status(),
        ConstraintStatus::UnderConstrainedRedundant {
            dof: 1,
            redundant: 2
        }
    );
    assert_eq!(solved.freedom(), 1);
    sketch.require(DistanceY { a, b, offset: -2. });
    let solved = sketch.solve().unwrap();
    assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
    assert_eq!(solved.freedom(), 0);
    assert_eq!(solved.place(b).unwrap(), v2(-4., -2.));
    sketch.require(fix);
    assert_eq!(
        sketch.solve().unwrap().status(),
        ConstraintStatus::Redundant { redundant: 2 }
    );
    sketch.require(DistanceX { a, b, offset: -4. });
    let wrong = DistanceX { a, b, offset: 2. };
    sketch.require(wrong);
    let error = sketch.solve().unwrap_err();
    let SketchError::Conflict { rule, off } = error else {
        panic!("{error}")
    };
    assert_eq!(rule, wrong);
    assert!((off - 4.).abs() < 1e-6);
    assert!(error.to_string().ends_with(" mm"));
}

#[test]
fn reflected_bracket_and_centerline() {
    let mut sketch = Sketch::new();
    let [a, b, c, d, m, r] = [
        v2(0., 0.),
        v2(6., 0.),
        v2(6.1, 3.9),
        v2(0.2, 4.1),
        v2(3.2, 0.1),
        v2(-9., 12.),
    ]
    .map(|p| sketch.pin(p));
    for rule in [
        At {
            pin: a,
            place: v2(0., 0.),
        },
        At {
            pin: b,
            place: v2(6., 0.),
        },
        Perpendicular { a, b, c: b, d: c },
        DistanceY {
            a: b,
            b: c,
            offset: 4.,
        },
        Parallel { a, b, c, d },
        Vertical { a, b: d },
        Midpoint { pin: m, a, b },
        Symmetric {
            a: c,
            b: r,
            axis_a: a,
            axis_b: b,
        },
    ] {
        sketch.require(rule);
    }
    let solved = sketch.solve().unwrap();
    assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
    for (pin, expected) in [
        (c, v2(6., 4.)),
        (d, v2(0., 4.)),
        (m, v2(3., 0.)),
        (r, v2(6., -4.)),
    ] {
        assert!(solved.place(pin).unwrap().distance_to(expected) < 1e-8);
    }
}

#[test]
fn tangent_on_either_side_and_point_on_rim() {
    for side in [-1., 1.] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(0., 0.));
        let b = sketch.pin(v2(5., 0.));
        let center = sketch.pin(v2(-6., 9. * side));
        let pin = sketch.pin(v2(8., 9. * side));
        for rule in [
            At {
                pin: a,
                place: v2(0., 0.),
            },
            At {
                pin: b,
                place: v2(5., 0.),
            },
            DistanceX {
                a,
                b: center,
                offset: 2.,
            },
            TangentLineCircle {
                a,
                b,
                center,
                radius: 2.,
            },
            Horizontal { a: center, b: pin },
            PointOnCircle {
                pin,
                center,
                radius: 2.,
            },
        ] {
            sketch.require(rule);
        }
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
        assert!(solved.place(center).unwrap().distance_to(v2(2., 2. * side)) < 1e-8);
        assert!(solved.place(pin).unwrap().distance_to(v2(4., 2. * side)) < 1e-8);
    }
}

#[test]
fn invalid_radii_and_collapsed_directions_are_refused() {
    let mut base = Sketch::new();
    let a = base.pin(v2(0., 0.));
    let b = base.pin(v2(1., 0.));
    for radius in [0., -1., f64::NAN, f64::INFINITY] {
        for rule in [
            PointOnCircle {
                pin: a,
                center: b,
                radius,
            },
            TangentLineCircle {
                a,
                b,
                center: a,
                radius,
            },
        ] {
            let mut sketch = base.clone();
            sketch.require(rule);
            let error = sketch.solve().unwrap_err();
            if radius <= 0.0 {
                assert_eq!(error, SketchError::NonPositiveRadius);
                assert!(error.to_string().contains("positive"));
            } else {
                assert_eq!(error, SketchError::OutOfReach);
            }
        }
    }
    let mut collapsed = base.clone();
    let tangent = TangentLineCircle {
        a,
        b: a,
        center: b,
        radius: 3.,
    };
    collapsed.require(tangent);
    assert_eq!(
        collapsed.solve().unwrap_err(),
        SketchError::Conflict {
            rule: tangent,
            off: 3.
        }
    );
    for rule in [
        Parallel { a, b, c: a, d: a },
        Perpendicular {
            a,
            b: a,
            c: a,
            d: b,
        },
        Symmetric {
            a,
            b,
            axis_a: a,
            axis_b: a,
        },
    ] {
        let mut sketch = base.clone();
        sketch.require(rule);
        assert!(
            matches!(sketch.solve(), Err(SketchError::Conflict { rule: bad, off }) if bad == rule && off.is_finite() && off > 0.)
        );
    }
}

#[test]
fn checked_solution_reports_angle_in_degrees_without_moving_points() {
    let mut sketch = Sketch::new();
    let a = sketch.pin(v2(0., 0.));
    let b = sketch.pin(v2(1., 0.));
    let c = sketch.pin(v2(0., 1.));
    let angle = Angle {
        a,
        b,
        c: a,
        d: c,
        degrees: 60.,
    };
    sketch.require(angle);
    let error = sketch.checked_solution().unwrap_err();
    let SketchError::Conflict { rule, off } = error else {
        panic!("{error}")
    };
    assert_eq!(rule, angle);
    assert!((off - 30.).abs() < 1e-8);
    assert!(error.to_string().ends_with(" degrees"));
    assert_eq!(sketch.solve().unwrap().freedom(), 5);
}

#[test]
fn a_quarter_turn_from_the_target_rotates_without_collapsing() {
    for (parallel, guess, expected) in [
        (true, v2(0., 10.), v2(-10., 0.)),
        (false, v2(10., 0.), v2(0., 10.)),
        (false, v2(-10., 0.), v2(0., -10.)),
    ] {
        let mut sketch = Sketch::new();
        let origin = v2(0., 0.);
        let end = v2(10., 0.);
        let [a, b, c, d] = [origin, guess, origin, end].map(|p| sketch.pin(p));
        for (pin, place) in [(a, origin), (c, origin), (d, end)] {
            sketch.require(At { pin, place });
        }
        sketch.require(Distance { a, b, length: 10. });
        sketch.require(if parallel {
            Parallel { a, b, c, d }
        } else {
            Perpendicular { a, b, c, d }
        });
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
        assert!(solved.place(b).unwrap().distance_to(expected) < 1e-8);
    }
}

#[test]
fn tangent_keeps_the_initial_side_when_the_line_reverses() {
    for (height, expected) in [(8., -2.), (-8., 2.), (0., -2.)] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(0., 0.));
        let b = sketch.pin(v2(10., 0.));
        let center = sketch.pin(v2(5., height));
        for rule in [
            At {
                pin: a,
                place: v2(10., 0.),
            },
            At {
                pin: b,
                place: v2(0., 0.),
            },
            DistanceX {
                a,
                b: center,
                offset: -5.,
            },
            TangentLineCircle {
                a,
                b,
                center,
                radius: 2.,
            },
        ] {
            sketch.require(rule);
        }
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
        assert!(solved.place(center).unwrap().distance_to(v2(5., expected)) < 1e-8);
    }
}
