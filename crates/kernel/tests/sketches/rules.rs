//! Points whose places follow from rules

use feruscad_kernel::{Sketch, SketchError, SketchRule, v2};

use crate::assert_near;

#[test]
fn rules_find_a_right_triangle() {
    let mut s = Sketch::new();
    let a = s.pin(v2(0.1, -0.1));
    let b = s.pin(v2(3.0, 0.4));
    let c = s.pin(v2(0.3, 2.0));
    s.require(SketchRule::At {
        pin: a,
        place: v2(0.0, 0.0),
    });
    s.require(SketchRule::Horizontal { a, b });
    s.require(SketchRule::Distance { a, b, length: 4.0 });
    s.require(SketchRule::Angle {
        a,
        b,
        c: a,
        d: c,
        degrees: 90.0,
    });
    assert_eq!(s.solve().unwrap().freedom(), 1);
    s.require(SketchRule::Distance {
        a: b,
        b: c,
        length: 5.0,
    });
    let done = s.solve().unwrap();
    assert_eq!(done.freedom(), 0);
    assert_near(done.place(b).unwrap().x, 4.0, 1e-8);
    assert!((done.place(c).unwrap() - v2(0.0, 3.0)).len() < 1e-8);
    // the side of 4 mm cannot be 1 mm long as well
    let short = SketchRule::Distance { a, b, length: 1.0 };
    s.require(short);
    let Err(SketchError::Conflict { off, .. }) = s.solve() else {
        panic!("two lengths for one side");
    };
    // least squares settle halfway between the two
    assert_near(off, 1.5, 0.4);
}

#[test]
fn rules_for_lines_lengths_and_verticals() {
    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    let b = s.pin(v2(6.0, 1.0));
    let middle = s.pin(v2(2.0, 2.0));
    let top = s.pin(v2(3.0, 3.0));
    for rule in [
        SketchRule::At {
            pin: a,
            place: v2(0.0, 0.0),
        },
        SketchRule::At {
            pin: b,
            place: v2(6.0, 0.0),
        },
        SketchRule::OnLine { pin: middle, a, b },
        SketchRule::EqualLength {
            a,
            b: middle,
            c: middle,
            d: b,
        },
        SketchRule::Vertical { a: middle, b: top },
        SketchRule::Distance {
            a: middle,
            b: top,
            length: 2.0,
        },
    ] {
        s.require(rule);
    }
    let done = s.solve().unwrap();
    assert!((done.place(middle).unwrap() - v2(3.0, 0.0)).len() < 1e-8);
    assert!((done.place(top).unwrap() - v2(3.0, 2.0)).len() < 1e-8);
    assert_eq!(done.freedom(), 0);
}

#[test]
fn a_point_of_another_sketch_is_refused() {
    let stranger = Sketch::new().pin(v2(0.0, 0.0));
    let mut s = Sketch::new();
    let own = s.pin(v2(5.0, 0.0));
    let unknown = SketchError::UnknownPin;
    assert_eq!(s.solve().unwrap().place(stranger), Err(unknown));
    let mut copy = s.clone();
    let place = v2(9.0, 0.0);
    s.require(SketchRule::At {
        pin: stranger,
        place,
    });
    assert_eq!(s.solve().unwrap_err(), unknown);
    copy.require(SketchRule::At { pin: own, place });
    assert!((copy.solve().unwrap().place(own).unwrap() - place).len() < 1e-8);
}

#[test]
fn numbers_that_are_none_are_refused() {
    let mut s = Sketch::new();
    let a = s.pin(v2(f64::NAN, 0.0));
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);
    let mut s = Sketch::new();
    assert_ne!(a, s.pin(v2(1.0, 0.0)));
    let a = s.pin(v2(2.0, 0.0));
    s.require(SketchRule::At {
        pin: a,
        place: v2(f64::INFINITY, 0.0),
    });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);
}

#[test]
fn rules_and_solutions_beyond_reach_are_refused() {
    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    s.require(SketchRule::At {
        pin: a,
        place: v2(2e6, 0.0),
    });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);

    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    let b = s.pin(v2(10.0, 0.0));
    s.require(SketchRule::Distance { a, b, length: 2e6 });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);

    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    let b = s.pin(v2(10.0, 0.0));
    let c = s.pin(v2(0.0, 10.0));
    s.require(SketchRule::Angle {
        a,
        b,
        c: a,
        d: c,
        degrees: 2e6,
    });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);

    // guesses and rule values in reach, but the exact solved point lands at (1_200_000, 0)
    let mut s = Sketch::new();
    let a = s.pin(v2(600_000.0, 0.0));
    let b = s.pin(v2(900_000.0, 0.0));
    s.require(SketchRule::At {
        pin: a,
        place: v2(600_000.0, 0.0),
    });
    s.require(SketchRule::Horizontal { a, b });
    s.require(SketchRule::Distance {
        a,
        b,
        length: 600_000.0,
    });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);

    // two lines whose pins and guess lie in reach, but meet at (1_200_000, 0)
    let mut s = Sketch::new();
    let p0 = v2(0.0, 0.0);
    let p1 = v2(500_000.0, 0.0);
    let q0 = v2(0.0, 600_000.0);
    let q1 = v2(500_000.0, 350_000.0);
    let a = s.pin(p0);
    let b = s.pin(p1);
    let c = s.pin(q0);
    let d = s.pin(q1);
    let meet = s.pin(v2(900_000.0, 0.0));
    for (pin, place) in [(a, p0), (b, p1), (c, q0), (d, q1)] {
        s.require(SketchRule::At { pin, place });
    }
    s.require(SketchRule::OnLine { pin: meet, a, b });
    s.require(SketchRule::OnLine {
        pin: meet,
        a: c,
        b: d,
    });
    assert_eq!(s.solve().unwrap_err(), SketchError::OutOfReach);
}

#[test]
fn an_angle_on_a_collapsed_segment_is_refused() {
    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    let b = s.pin(v2(10.0, 0.0));
    let c = s.pin(v2(0.0, 0.0));
    let angle = SketchRule::Angle {
        a,
        b,
        c: a,
        d: c,
        degrees: 90.0,
    };
    s.require(SketchRule::Horizontal { a, b: c });
    s.require(SketchRule::Distance {
        a: b,
        b: c,
        length: 10.0,
    });
    s.require(angle);
    assert_eq!(
        s.solve().unwrap_err(),
        SketchError::Conflict {
            rule: angle,
            off: 180.0,
        }
    );

    // even with a and b pinned and 0 degrees asked, a zero-length leg has no direction
    let mut s = Sketch::new();
    let a = s.pin(v2(0.0, 0.0));
    let b = s.pin(v2(10.0, 0.0));
    let c = s.pin(v2(0.0, 0.0));
    let angle = SketchRule::Angle {
        a,
        b,
        c: a,
        d: c,
        degrees: 0.0,
    };
    s.require(SketchRule::At {
        pin: a,
        place: v2(0.0, 0.0),
    });
    s.require(SketchRule::At {
        pin: b,
        place: v2(10.0, 0.0),
    });
    s.require(SketchRule::Distance {
        a,
        b: c,
        length: 0.0,
    });
    s.require(angle);
    assert_eq!(
        s.solve().unwrap_err(),
        SketchError::Conflict {
            rule: angle,
            off: 180.0,
        }
    );
}

#[test]
fn a_saved_zero_distance_fixes_both_coordinates_at_coincidence() {
    let mut sketch = Sketch::new();
    let a = sketch.pin(v2(1.0, 2.0));
    let b = sketch.pin(v2(1.0, 2.0));
    sketch.require(SketchRule::Distance { a, b, length: 0.0 });
    assert_eq!(sketch.solve().unwrap().freedom(), 2);
    let place = v2(-4.0, 9.0);
    sketch.require(SketchRule::At { pin: a, place });
    let solved = sketch.solve().unwrap();
    assert_eq!(solved.freedom(), 0);
    assert_eq!(solved.place(b).unwrap(), place);
}

#[test]
fn symmetric_points_solve_from_collapsed_and_collinear_guesses() {
    for guess in [v2(2.0, 3.0), v2(6.0, 5.0)] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(2.0, 3.0));
        let b = sketch.pin(v2(4.0, 4.0));
        let center = sketch.pin(guess);
        sketch.require(SketchRule::At {
            pin: a,
            place: v2(2.0, 3.0),
        });
        sketch.require(SketchRule::At {
            pin: b,
            place: v2(4.0, 4.0),
        });
        sketch.require(SketchRule::EqualLength {
            a: center,
            b: a,
            c: center,
            d: b,
        });
        sketch.require(SketchRule::Angle {
            a: center,
            b: a,
            c: center,
            d: b,
            degrees: 180.0,
        });
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.freedom(), 0);
        assert_eq!(solved.place(center).unwrap(), v2(3.0, 3.5));
    }
}

#[test]
fn equal_collapsed_segments_leave_a_coincident_pair_free_to_move() {
    for (x, fixed) in [(1.0, 2.0), (32.0, 39.0), (1024.0, 1031.0)] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(x, 0.0));
        let b = sketch.pin(v2(x, 0.0));
        let place = v2(fixed, 0.0);
        let c = sketch.pin(place);
        let d = sketch.pin(place);
        for pin in [c, d] {
            sketch.require(SketchRule::At { pin, place });
        }
        sketch.require(SketchRule::Horizontal { a, b });
        sketch.require(SketchRule::Vertical { a, b });
        sketch.require(SketchRule::EqualLength { a, b, c, d });
        assert_eq!(sketch.solve().unwrap().freedom(), 2, "x = {x}");
    }
}

#[test]
fn the_third_angle_of_a_large_triangle_is_redundant() {
    for length in [30_000.0, 100_000.0, 900_000.0] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(0.0, 0.0));
        let b = sketch.pin(v2(0.8, 0.6) * length);
        let c = sketch.pin(v2(-0.6, 0.8) * length);
        for (corner, from, to, degrees) in [(a, b, c, 90.0), (b, c, a, 45.0), (c, a, b, 45.0)] {
            sketch.require(SketchRule::Angle {
                a: corner,
                b: from,
                c: corner,
                d: to,
                degrees,
            });
        }
        // translation, rotation and uniform scaling remain free
        assert_eq!(sketch.solve().unwrap().freedom(), 4, "length = {length}");
    }
}

#[test]
fn short_symmetric_legs_must_meet_the_angle_tolerance() {
    for length in [0.001, 0.005] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(0.0, 0.0));
        let b = sketch.pin(v2(length, 0.0));
        // the midpoint is within the distance tolerance but still misses the angle
        let center = sketch.pin(v2(length / 2.0, 3e-12));
        sketch.require(SketchRule::At {
            pin: a,
            place: v2(0.0, 0.0),
        });
        sketch.require(SketchRule::At {
            pin: b,
            place: v2(length, 0.0),
        });
        sketch.require(SketchRule::EqualLength {
            a: center,
            b: a,
            c: center,
            d: b,
        });
        sketch.require(SketchRule::Angle {
            a: center,
            b: a,
            c: center,
            d: b,
            degrees: 180.0,
        });
        let solved = sketch.solve().unwrap();
        assert_eq!(solved.place(center).unwrap(), v2(length / 2.0, 0.0));

        // a redundant rule sends the same sketch through the damped solver
        sketch.require(SketchRule::Horizontal { a, b });
        let solved = sketch.solve().unwrap();
        assert!((solved.place(center).unwrap() - v2(length / 2.0, 0.0)).len() < 1e-14);
    }
}

#[test]
fn a_collapsed_reference_line_cannot_contain_a_point() {
    for length in [0.0, 1e-6] {
        let mut sketch = Sketch::new();
        let a = sketch.pin(v2(0.0, 0.0));
        let b = sketch.pin(v2(length, 0.0));
        let pin = sketch.pin(v2(5.0, 0.0));
        let line = SketchRule::OnLine { pin, a, b };
        sketch.require(line);
        assert!(
            matches!(sketch.solve(), Err(SketchError::Conflict { rule, off })
            if rule == line && off > 0.0 && off.is_finite())
        );
    }
}

#[test]
fn an_angle_on_long_legs_removes_one_degree_of_freedom() {
    let mut sketch = Sketch::new();
    let a = sketch.pin(v2(-900_000.0, 0.0));
    let b = sketch.pin(v2(900_000.0, 0.0));
    let c = sketch.pin(v2(0.0, -900_000.0));
    let d = sketch.pin(v2(0.0, 900_000.0));
    let angle = SketchRule::Angle {
        a,
        b,
        c,
        d,
        degrees: 90.0,
    };
    sketch.require(angle);
    sketch.require(angle);
    assert_eq!(sketch.solve().unwrap().freedom(), 7);
}
