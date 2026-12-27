//! Flat, bulging and round ends of tapers seen from above, and what can hide behind them

use feruscad_kernel::{Affine, RoundOptions, cylinder};

use super::super::Outcome::{Failed, Passed, Warned};
use super::width::{at_least, part_width};
use super::*;

const TURNS: [f64; 4] = [0.0, 13.0, 90.0, 201.0];

/// The other sides of a taper whose end was at x = 0, so that the end points up
fn standing(flat: &Solid) -> Solid {
    flat.moved(Affine::turn_y(90.0).then(Affine::shift(v3(0.0, 0.0, 20.0))))
        .unwrap()
}

/// Checks a part that lies flat at each turn, and the same part with its end up
fn check(name: &str, flat: &Solid, limit: f64, expected: super::super::Outcome) {
    for turn in TURNS {
        let told = at_least(&flat.moved(Affine::turn_z(turn)).unwrap(), limit);
        assert_eq!(
            outcome(&told),
            Some(expected),
            "{name}, turn {turn}: {told}"
        );
    }
    let told = at_least(&standing(flat), limit);
    assert_eq!(outcome(&told), Some(expected), "{name}, upright: {told}");
}

/// Checks a tip on a wide body, which starts at x = 7.5, together with what is near it
///
/// A hole and a notch in the body leave the tip alone. Right behind its end they count, and so does a
/// block across the end up to x, which makes the tip a neck
fn check_tip(name: &str, tip: &Solid, x: f64, limit: f64) {
    let body = span((7.5, 13.5), (-3.0, 3.0), (0.0, 10.0));
    let part = joined(tip, &body);
    let hole = |x: f64, radius: f64| {
        let options = RoundOptions {
            at: v3(x, 0.0, -1.0),
            ..RoundOptions::default()
        };
        cylinder(radius, 12.0, options).unwrap()
    };
    let notch = |x: f64, deepest: f64| span((x, x + 0.1), (deepest, 5.0), (-1.0, 11.0));
    let far = without(&without(&part, &hole(10.5, 0.5)), &notch(10.5, 2.0));
    let block = span((-3.0, x), (-3.0, 3.0), (0.0, 10.0));
    for (near, part, expected) in [
        ("alone", &part, Passed),
        ("a hole and a notch in the body", &far, Passed),
        (
            "a hole behind the end",
            &without(&part, &hole(0.3, 0.03)),
            Failed,
        ),
        (
            "a notch behind the end",
            &without(&part, &notch(0.2, 0.0)),
            Failed,
        ),
        ("a block across the end", &joined(&part, &block), Failed),
    ] {
        check(&format!("{name}, {near}"), part, limit, expected);
    }
}

/// A taper that is so wide at its flat end at x = 0, and opens by so many mm for each mm
fn taper(end: f64, opens: f64, long: f64) -> [(f64, f64); 4] {
    let (near, far) = (0.5 * end, 0.5 * (end + opens * long));
    [(0.0, -near), (long, -far), (long, far), (0.0, near)]
}

/// How far the tangents of a round end at the origin are apart at x = 8, by half
fn tangent(radius: f64, opens: f64) -> f64 {
    radius * feruscad_trig::hypot(1.0, 0.5 * opens) + 4.0 * opens
}

#[test]
fn a_tip_with_a_bulging_end_passes_like_a_flat_one() {
    for bulge in [0.0, 1e-4, 1e-3, 0.004, 0.02, 0.1] {
        let outline = [
            (0.0, 0.1),
            (-bulge, 0.0),
            (0.0, -0.1),
            (8.0, -0.9),
            (8.0, 0.9),
        ];
        check_tip(&format!("bulge {bulge}"), &prism(&outline, 10.0), 0.01, 0.5);
    }
}

#[test]
fn a_tip_with_a_round_end_passes_at_any_radius_and_number_of_facets() {
    for radius in [0.05, 0.15, 0.24] {
        for facets in [6, 12, 48] {
            for opens in [0.16, 0.25] {
                let lean = feruscad_trig::atan(0.5 * opens).to_degrees();
                let mut outline: Vec<(f64, f64)> = (0..=facets)
                    .map(|k| {
                        let part = f64::from(k) / f64::from(facets);
                        let angle = 90.0 + lean + (180.0 - 2.0 * lean) * part;
                        let (s, c) = feruscad_trig::sin_cos_degrees(angle);
                        (radius * c, radius * s)
                    })
                    .collect();
                let far = tangent(radius, opens);
                outline.extend([(8.0, -far), (8.0, far)]);
                let name = format!("radius {radius}, {facets} facets, opens {opens}");
                check_tip(&name, &prism(&outline, 10.0), 0.0, 0.5);
            }
        }
    }
}

#[test]
fn a_tip_that_ends_in_a_cylinder_passes() {
    let opens = 0.25;
    for radius in [0.05, 0.1, 0.15, 0.2, 0.24] {
        let (s, c) = feruscad_trig::sin_cos_degrees(feruscad_trig::atan(0.5 * opens).to_degrees());
        let far = tangent(radius, opens);
        let (x, y) = (-radius * s, radius * c);
        let sides = prism(&[(x, -y), (8.0, -far), (8.0, far), (x, y)], 10.0);
        let end = cylinder(radius, 10.0, RoundOptions::default()).unwrap();
        check_tip(&format!("radius {radius}"), &joined(&sides, &end), 0.0, 0.5);
    }
}

#[test]
fn a_flat_end_passes_at_any_width_below_the_limit() {
    for (limit, widths) in [
        (0.5, &[0.35, 0.37, 0.4, 0.45][..]),
        (1.0, &[0.37, 0.6, 0.8, 0.95]),
        (1.2, &[0.37, 0.8, 1.0]),
    ] {
        for &end in widths {
            let part = prism(&taper(end, 0.27, 12.0), 10.0);
            check_tip(&format!("{end} of {limit}"), &part, 0.01, limit);
        }
    }
    // one that opens too slowly fails however wide its end is
    for (end, opens, limit) in [(0.4, 0.1, 0.5), (0.4, 0.0, 0.5), (0.8, 0.1, 1.0)] {
        let part = prism(&taper(end, opens, 12.0), 10.0);
        check(&format!("{end} opens {opens}"), &part, limit, Failed);
    }
}

#[test]
fn a_tip_can_end_in_air_right_where_it_gets_wide() {
    // the far end is wider than the limit in all but the first. It counts only if a disc of the full
    // width fits in front of it
    for (opens, long, expected) in [
        (0.2, 1.4, Failed),
        (0.2, 1.6, Failed),
        (0.2, 1.9, Passed),
        (0.2, 3.0, Passed),
        (0.6, 0.7, Failed),
        (0.6, 0.9, Passed),
    ] {
        let part = prism(&taper(0.2, opens, long), 10.0);
        for k in 0..16 {
            let told = at_least(
                &part.moved(Affine::turn_z(22.5 * f64::from(k))).unwrap(),
                0.5,
            );
            assert_eq!(
                outcome(&told),
                Some(expected),
                "{long} long, turn {k}: {told}"
            );
        }
    }
}

#[test]
fn what_is_right_behind_a_flat_end_still_counts() {
    let tip = prism(&taper(0.4, 0.27, 12.0), 10.0);
    check("whole", &tip, 0.5, Passed);
    // slots into one side
    for (x, deep) in [(0.05, 0.1), (0.1, 0.2), (0.3, 0.1), (0.4, 0.3)] {
        let high = 0.2 + 0.135 * x;
        let slot = span((x, x + 0.1), (high - deep, 5.0), (-1.0, 11.0));
        let name = format!("slot of {deep} at {x}");
        check(&name, &without(&tip, &slot), 0.5, Failed);
    }
    for (x, y, radius) in [(0.15, 0.0, 0.05), (0.3, 0.1, 0.04), (0.6, -0.12, 0.05)] {
        let options = RoundOptions {
            at: v3(x, y, -1.0),
            ..RoundOptions::default()
        };
        let hole = cylinder(radius, 12.0, options).unwrap();
        check(
            &format!("hole at {x}, {y}"),
            &without(&tip, &hole),
            0.5,
            Failed,
        );
    }
    // a block across the end makes the tip a neck, also if it is as slim as a line
    for block in [(0.7, 6.0), (1.0, 0.45)] {
        let (long, wide) = block;
        let ahead = span((-long, 0.01), (-0.5 * wide, 0.5 * wide), (0.0, 10.0));
        check(&format!("{block:?}"), &joined(&tip, &ahead), 0.5, Failed);
    }
}

#[test]
fn material_in_front_of_an_end_leaves_the_tip_as_wide_as_it_is() {
    // an arm of the same body leads around the tip and ends just past its end
    let tip = prism(&taper(0.4, 0.27, 12.0), 10.0);
    let back = span((11.0, 14.0), (-1.0, 8.0), (0.0, 10.0));
    let arm = span((-3.0, 14.0), (6.0, 8.0), (0.0, 10.0));
    for wide in [0.1, 2.0] {
        let ahead = span((-3.0, -0.05), (-wide, 8.0), (0.0, 10.0));
        let part = joined(&joined(&joined(&tip, &back), &arm), &ahead);
        for turn in TURNS {
            let told = at_least(&part.moved(Affine::turn_z(turn)).unwrap(), 0.5);
            assert_eq!(outcome(&told), Some(Passed), "{wide}, turn {turn}: {told}");
        }
    }
}

/// A wall of 3 mm, 40 mm long, that narrows over 45 degrees to a foot, or to a sharp edge at 0
fn on_foot(foot: f64) -> Solid {
    let half = 0.5 * foot;
    let mut outline = vec![(-half, 0.0)];
    if foot > 0.0 {
        outline.push((half, 0.0));
    }
    outline.extend([
        (1.5, 1.5 - half),
        (1.5, 10.0),
        (-1.5, 10.0),
        (-1.5, 1.5 - half),
    ]);
    prism(&outline, 40.0).moved(Affine::turn_x(90.0)).unwrap()
}

#[test]
fn a_thin_foot_that_leans_a_little_still_stands_on_the_bed() {
    let leaning = |part: &Solid, turn: Affine, gap: f64| {
        let part = part.moved(turn).unwrap();
        let low = part.bounds().low.z;
        part.moved(Affine::shift(v3(0.0, 0.0, gap - low))).unwrap()
    };
    let turns = |angle| [Affine::turn_y(angle), Affine::turn_x(angle)];
    for angle in [0.0, 0.001, 0.01] {
        for turn in turns(angle) {
            let part = leaning(&on_foot(0.2), turn, 0.0);
            let told = at_least(&part, 0.5);
            assert_eq!(outcome(&told), Some(Failed), "leans {angle}: {told}");
            assert!((number(&told).unwrap() - 0.4).abs() < 0.02, "{told}");
            assert_eq!(outcome(&part_width(&part)), Some(Warned));
        }
    }
    // a sharp edge on the bed is a tip
    for angle in [0.0, 0.01, 0.1, 1.0] {
        for turn in turns(angle) {
            let told = at_least(&leaning(&on_foot(0.0), turn, 0.0), 0.5);
            assert_eq!(outcome(&told), Some(Passed), "leans {angle}: {told}");
        }
    }
    // and so is a thin one just above it, on a beam that a post next to it holds up
    let post = joined(
        &span((-2.0, 2.0), (-48.0, -44.0), (0.0, 8.0)),
        &span((-1.5, 1.5), (-47.0, -37.0), (4.5, 7.5)),
    );
    for angle in [0.0, 0.01, 0.1] {
        for turn in turns(angle) {
            for gap in [0.03, 0.09] {
                let part = joined(&leaning(&on_foot(0.2), turn, gap), &post);
                let told = at_least(&part, 0.5);
                assert_eq!(
                    outcome(&told),
                    Some(Passed),
                    "{gap} above the bed, leans {angle}: {told}"
                );
            }
        }
    }
}
