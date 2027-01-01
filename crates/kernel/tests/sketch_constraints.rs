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
fn a_conflicting_angle_is_reported_in_degrees() {
    let mut sketch = Sketch::new();
    let a = sketch.pin(v2(0., 0.));
    let b = sketch.pin(v2(1., 0.));
    let angle = Angle {
        a,
        b,
        c: a,
        d: b,
        degrees: 30.,
    };
    sketch.require(angle);
    let error = sketch.solve().unwrap_err();
    let SketchError::Conflict { rule, off } = error else {
        panic!("{error}")
    };
    assert_eq!(rule, angle);
    assert!((off - 30.).abs() < 1e-8);
    assert!(error.to_string().ends_with(" degrees"));
}

#[test]
fn a_redundant_angle_leaves_the_horizontal_point_free_to_slide() {
    for y in [0., 0.1, 0.5, 1., 2., -1.] {
        for reverse in [false, true] {
            let mut base = Sketch::new();
            let [a, b, c, d] =
                [v2(0., 0.), v2(10., y), v2(0., 5.), v2(10., 5.)].map(|p| base.pin(p));
            for relation in [
                Parallel { a, b, c, d },
                Angle {
                    a,
                    b,
                    c,
                    d,
                    degrees: 0.,
                },
            ] {
                let mut sketch = base.clone();
                let mut rules = [
                    At {
                        pin: a,
                        place: v2(0., 0.),
                    },
                    At {
                        pin: c,
                        place: v2(0., 5.),
                    },
                    At {
                        pin: d,
                        place: v2(10., 5.),
                    },
                    Horizontal { a, b },
                    relation,
                ];
                if reverse {
                    rules.reverse();
                }
                for rule in rules {
                    sketch.require(rule);
                }
                let solved = sketch.solve().unwrap();
                assert!(solved.place(b).unwrap().y.abs() < 1e-9);
                assert_eq!(
                    solved.status(),
                    ConstraintStatus::UnderConstrainedRedundant {
                        dof: 1,
                        redundant: 1
                    },
                    "{relation:?} from y = {y}, reversed = {reverse}"
                );
                sketch.require(DistanceX { a, b, offset: 10. });
                assert_eq!(
                    sketch.solve().unwrap().status(),
                    ConstraintStatus::Redundant { redundant: 1 }
                );
            }
        }
    }
}

#[test]
fn a_rectangle_keeps_two_free_sizes_despite_a_redundant_right_angle() {
    for offset in [0., 0.1, 0.5, 1., -1.] {
        let mut sketch = Sketch::new();
        let [a, b, c, d] = [
            v2(0., 0.),
            v2(10., offset),
            v2(10. + offset, 6.),
            v2(-offset, 6. + offset),
        ]
        .map(|p| sketch.pin(p));
        for rule in [
            At {
                pin: a,
                place: v2(0., 0.),
            },
            Horizontal { a, b },
            Vertical { a: b, b: c },
            Horizontal { a: c, b: d },
            Vertical { a: d, b: a },
            Perpendicular { a, b, c: b, d: c },
        ] {
            sketch.require(rule);
        }
        let solved = sketch.solve().unwrap();
        assert_eq!(
            solved.status(),
            ConstraintStatus::UnderConstrainedRedundant {
                dof: 2,
                redundant: 1
            },
            "offset = {offset}"
        );
        assert!(solved.place(b).unwrap().x > 8.);
        assert!(solved.place(d).unwrap().y > 4.);
    }
}

#[test]
fn fixed_short_legs_do_not_hide_angle_constraints_on_long_legs() {
    for length in [1000., 900_000.] {
        for parallel in [true, false] {
            for reverse in [true, false] {
                let mut sketch = Sketch::new();
                let start = v2(0., 1.);
                let end = if parallel {
                    v2(length, 1.)
                } else {
                    v2(0., length + 1.)
                };
                let [a, b, c, d] = [v2(0., 0.), v2(0.0001, 0.), start, end].map(|p| sketch.pin(p));
                let angle = if parallel {
                    Parallel { a, b, c, d }
                } else {
                    Perpendicular { a, b, c, d }
                };
                let offset = if parallel {
                    DistanceX {
                        a: c,
                        b: d,
                        offset: length,
                    }
                } else {
                    DistanceY {
                        a: c,
                        b: d,
                        offset: length,
                    }
                };
                for locate_b in [
                    vec![At {
                        pin: b,
                        place: v2(0.0001, 0.),
                    }],
                    vec![
                        DistanceX {
                            a,
                            b,
                            offset: 0.0001,
                        },
                        DistanceY { a, b, offset: 0. },
                    ],
                    vec![
                        Distance {
                            a,
                            b,
                            length: 0.0001,
                        },
                        Horizontal { a, b },
                    ],
                ] {
                    let mut sketch = sketch.clone();
                    let mut rules = vec![
                        At {
                            pin: a,
                            place: v2(0., 0.),
                        },
                        At {
                            pin: c,
                            place: start,
                        },
                    ];
                    rules.extend(locate_b);
                    rules.extend([angle, offset]);
                    if reverse {
                        rules.reverse();
                    }
                    for rule in rules {
                        sketch.require(rule);
                    }
                    let solved = sketch.solve().unwrap();
                    assert_eq!(solved.place(d).unwrap(), end);
                    assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
                    sketch.require(angle);
                    assert_eq!(
                        sketch.solve().unwrap().status(),
                        ConstraintStatus::Redundant { redundant: 1 }
                    );
                }
            }
        }
    }
}

#[test]
fn a_free_axis_endpoint_can_separate_from_its_reflection_origin() {
    for delta in [v2(0., 1.), v2(3., 4.)] {
        for reverse in [false, true] {
            let mut sketch = Sketch::new();
            let origin = v2(0., 0.);
            let [a, b, c, d] = [delta, origin - delta, origin, origin].map(|p| sketch.pin(p));
            for (pin, place) in [(a, delta), (b, origin - delta), (c, origin)] {
                sketch.require(At { pin, place });
            }
            let (axis_a, axis_b) = if reverse { (d, c) } else { (c, d) };
            sketch.require(Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            });
            let solved = sketch.solve().unwrap();
            let axis = solved.place(d).unwrap() - solved.place(c).unwrap();
            assert!(axis.len() >= 2e-5);
            assert!(axis.dot(delta).abs() / axis.len() < 1e-9);
            assert_eq!(solved.freedom(), 1);
            sketch.require(At {
                pin: d,
                place: origin,
            });
            assert!(matches!(sketch.solve(), Err(SketchError::Conflict { .. })));
        }
    }
}

#[test]
fn reflection_axis_starts_at_the_moved_anchor_in_either_order() {
    for reverse in [false, true] {
        let mut sketch = Sketch::new();
        let left = v2(-1., 0.);
        let right = v2(3., 0.);
        let saved = v2(0., 0.);
        let anchor = v2(1., 0.);
        let [a, b, c, d] = [left, right, saved, saved].map(|p| sketch.pin(p));
        let (axis_a, axis_b) = if reverse { (d, c) } else { (c, d) };
        let mut rules = [
            At {
                pin: a,
                place: left,
            },
            At {
                pin: b,
                place: right,
            },
            At {
                pin: c,
                place: anchor,
            },
            Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            },
        ];
        if reverse {
            rules.reverse();
        }
        for rule in rules {
            sketch.require(rule);
        }
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.place(c).unwrap(), anchor);
        let free = solved.place(d).unwrap();
        assert!((free.x - 1.).abs() < 1e-9 && free.y.abs() >= 2e-5);
        assert_eq!(
            solved.status(),
            ConstraintStatus::UnderConstrainedRedundant {
                dof: 1,
                redundant: 1
            }
        );
    }
}

#[test]
fn short_guesses_grow_into_constrained_lines() {
    for length in [10., 50., 200.] {
        for guess in [0.01, 0.1] {
            for parallel in [true, false] {
                let mut sketch = Sketch::new();
                let origin = v2(0., 0.);
                let end = v2(length, 0.);
                let [a, b, c, d] = [origin, v2(guess, guess), origin, end].map(|p| sketch.pin(p));
                for (pin, place) in [(a, origin), (c, origin), (d, end)] {
                    sketch.require(At { pin, place });
                }
                sketch.require(Distance { a, b, length });
                sketch.require(if parallel {
                    Parallel { a, b, c, d }
                } else {
                    Perpendicular { a, b, c, d }
                });
                let solved = sketch.solve().unwrap();
                assert_eq!(solved.status(), ConstraintStatus::FullyConstrained);
                let [a, b, c, d] = [a, b, c, d].map(|pin| solved.place(pin).unwrap());
                let (u, v) = (b - a, d - c);
                assert!((u.len() - length).abs() < 1e-9);
                assert!((v.len() - length).abs() < 1e-9);
                let error = if parallel { u.cross(v) } else { u.dot(v) };
                assert!(error.abs() / length < 1e-9);
            }
        }
    }
}

#[test]
fn collapsed_guesses_cannot_hide_conflicting_directions() {
    for parallel in [true, false] {
        let mut sketch = Sketch::new();
        let origin = v2(0., 0.);
        let [a, b, c, d] = std::array::from_fn(|_| sketch.pin(origin));
        let end = if parallel {
            v2(200., 0.001)
        } else {
            v2(0.001, 200.)
        };
        for (pin, place) in [(a, origin), (b, end), (c, origin), (d, v2(200., 0.))] {
            sketch.require(At { pin, place });
        }
        let direction = if parallel {
            Parallel { a, b, c, d }
        } else {
            Perpendicular { a, b, c, d }
        };
        sketch.require(direction);
        assert!(matches!(
            sketch.solve(),
            Err(SketchError::Conflict { rule, off }) if rule == direction && (off - 0.001).abs() < 1e-6
        ));
    }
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
