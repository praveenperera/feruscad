//! Width at the ends of tapers and between nearby levels

use super::super::Outcome::{Failed, Passed, Warned};
use super::width::{at_least, part_width};
use super::*;

fn upright(points: &[(f64, f64)]) -> Solid {
    prism(points, 20.0).moved(Affine::turn_x(90.0)).unwrap()
}

#[test]
fn a_taper_between_two_blocks_is_a_neck_in_every_direction() {
    let bridge = |sign: f64, half: f64, end: f64| {
        let points = [
            (0.0, -2.0),
            (3.0, -2.0),
            (3.0, -0.1),
            (6.0, -half),
            (6.0, -2.0),
            (end, -2.0),
            (end, 2.0),
            (6.0, 2.0),
            (6.0, half),
            (3.0, 0.1),
            (3.0, 2.0),
            (0.0, 2.0),
        ];
        prism(&points.map(|(x, y)| (sign * x, y)), 10.0)
    };
    let part = bridge(1.0, 0.4, 12.0);
    let check = |s: &Solid| {
        assert_is(&part_width(s), Subject::BodyWidth, Warned, 0.2);
        assert_is(&at_least(s, 0.5), Subject::BodyWidth, Failed, 0.2);
    };
    check(&bridge(-1.0, 0.6, 14.0));
    // removing the block at the narrow end leaves a genuine blunt tip
    let tip = prism(&[(3.0, -0.1), (6.0, -0.4), (6.0, 0.4), (3.0, 0.1)], 10.0);
    for k in 0..16 {
        let turn = Affine::turn_z(22.5 * f64::from(k));
        check(&part.moved(turn).unwrap());
        let free = tip.moved(turn).unwrap();
        for answer in [part_width(&free), at_least(&free, 0.5)] {
            assert_eq!(outcome(&answer), Some(Passed), "turn {k}: {answer}");
        }
    }
}

#[test]
fn a_blunt_stroke_must_reach_the_limit_before_the_plate() {
    let raised = |top: f64, foot: f64, z: f64| {
        upright(&[
            (-15.0, 0.0),
            (15.0, 0.0),
            (15.0, 4.0),
            (foot / 2.0, 4.0),
            (top / 2.0, z),
            (-top / 2.0, z),
            (-foot / 2.0, 4.0),
            (-15.0, 4.0),
        ])
    };
    let cases = [
        (0.2, 0.486, 5.0, 0.5),
        (0.3, 1.95, 6.0, 2.0),
        (0.2, 9.72, 10.0, 10.0),
    ];
    for (top, foot, z, limit) in cases {
        let s = raised(top, foot, z);
        let asked = at_least(&s, limit);
        assert_eq!(outcome(&asked), Some(Failed), "{asked}");
        if limit == 0.5 {
            assert_eq!(outcome(&part_width(&s)), Some(Warned));
        }
        let wide = at_least(&raised(top, limit, z), limit);
        assert_eq!(outcome(&wide), Some(Passed), "{wide}");
    }
}

#[test]
fn a_neck_above_a_lower_first_cut_is_measured() {
    let foot = post(20.0, 0.04);
    let neck = span((9.9, 10.1), (0.0, 20.0), (0.04, 0.09));
    let body = span((0.0, 20.0), (0.0, 20.0), (0.09, 10.0));
    let part = joined(&joined(&foot, &neck), &body);
    assert_is(&part_width(&part), Subject::BodyWidth, Warned, 0.2);
    for limit in [0.5, 1.0] {
        assert_is(&at_least(&part, limit), Subject::BodyWidth, Failed, 0.2);
    }
}

#[test]
fn only_the_lower_end_in_contact_with_the_bed_is_a_foot() {
    let beam = |z: f64| {
        let bar = upright(&[
            (-0.14, z),
            (0.14, z),
            (1.0, z + 1.075),
            (1.0, 5.0),
            (-1.0, 5.0),
            (-1.0, z + 1.075),
        ]);
        [(-20.0, -18.0), (-2.0, 0.0)]
            .into_iter()
            .fold(bar, |part, y| {
                joined(&part, &span((-1.0, 1.0), y, (0.0, 5.0)))
            })
    };
    let top = upright(&[(-0.31, 0.0), (0.31, 0.0), (0.24, 0.08), (-0.24, 0.08)]);
    for part in [beam(0.05), beam(0.09), beam(0.11), beam(2.0), top] {
        for answer in [part_width(&part), at_least(&part, 0.5)] {
            assert_eq!(outcome(&answer), Some(Passed), "{answer}");
        }
    }
    let foot = beam(0.0);
    assert_eq!(outcome(&part_width(&foot)), Some(Warned));
    assert_eq!(outcome(&at_least(&foot, 0.5)), Some(Failed));
}
