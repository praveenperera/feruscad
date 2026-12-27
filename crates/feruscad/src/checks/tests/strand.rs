//! Thin strands that start at a blunt end, run on for long, or open like a blade

use feruscad_kernel::{
    Affine, Direction, Graded, Implicit, LatticeSurface, LatticeWall, RoundOptions, Sampling,
    cylinder,
};

use super::super::Outcome::{Failed, Passed, Warned};
use super::super::width::{Least, LeftOut, TrackLimits, narrowest_within};
use super::width::{at_least, part_width};
use super::*;

/// How long the plan view of a strand is, in mm
const LONG: f64 = 19.0;

/// A taper that is free at its thin end over a notch, so only a strand of 1 mm is left there
#[derive(Clone, Copy, Debug)]
struct Strand {
    /// How wide its blunt end is
    cap: f64,
    /// How wide it is at the other end
    base: f64,
    /// How tall the notch is
    notch: f64,
    turn: f64,
}

impl Strand {
    fn solid(self) -> Solid {
        let (cap, base) = (0.5 * self.cap, 0.5 * self.base);
        let body = prism(
            &[(0.0, -cap), (LONG, -base), (LONG, base), (0.0, cap)],
            18.0,
        );
        let room = span((1.0, 30.0), (-20.0, 20.0), (4.0, 4.0 + self.notch));
        without(&body, &room)
            .moved(Affine::turn_z(self.turn))
            .unwrap()
    }

    /// How wide it is where the notch ends it
    fn widest(self) -> f64 {
        self.cap + (self.base - self.cap) / LONG
    }
}

/// A blade in plan view, 30 mm long, that opens by so many mm for each mm from its end on
fn blade(end: f64, opens: f64, turn: f64) -> Solid {
    let far = 0.5 * (end + 30.0 * opens);
    let half = 0.5 * end;
    let outline = if end == 0.0 {
        vec![(0.0, 0.0), (30.0, -far), (30.0, far)]
    } else {
        vec![(0.0, -half), (30.0, -far), (30.0, far), (0.0, half)]
    };
    prism(&outline, 10.0).moved(Affine::turn_z(turn)).unwrap()
}

#[test]
fn a_wide_lobe_does_not_hide_its_thin_neck() {
    for cap in [0.0, 0.1, 0.2, 0.3] {
        for neck in [0.1, 0.2, 0.3, 0.4] {
            let mut outline = vec![
                (0.0, -cap / 2.0),
                (4.0, -1.0),
                (8.0, -neck / 2.0),
                (12.0, -5.0),
                (22.0, -5.0),
                (22.0, 5.0),
                (12.0, 5.0),
                (8.0, neck / 2.0),
                (4.0, 1.0),
            ];
            if cap > 0.0 {
                outline.push((0.0, cap / 2.0));
            }
            let leaf = prism(&outline, 10.0);
            for turn in [0.0, 13.0, 90.0, 201.0] {
                let part = leaf.moved(Affine::turn_z(turn)).unwrap();
                let check = |answer: Answer, expected| {
                    let case = format!("cap {cap}, neck {neck}, turn {turn}: {answer}");
                    assert_eq!(outcome(&answer), Some(expected), "{case}");
                    assert!((number(&answer).unwrap() - neck).abs() < 1e-4, "{case}");
                };
                check(part_width(&part), Warned);
                for least in [0.5, 1.2, 2.0] {
                    check(at_least(&part, least), Failed);
                }
            }
        }
    }
}

#[test]
fn a_strand_whose_start_lies_on_its_blunt_end_is_found() {
    let strand = Strand {
        cap: 0.2,
        base: 4.0,
        notch: 10.0,
        turn: 0.0,
    };
    let part = strand.solid();
    let told = at_least(&part, 0.5);
    assert_eq!(outcome(&told), Some(Failed), "{told}");
    let found = number(&told).unwrap();
    assert!((found - 0.2215).abs() < 2e-3, "{found}");
    assert_eq!(outcome(&part_width(&part)), Some(Warned));
}

#[test]
fn free_strands_warn_for_any_end_taper_notch_and_turn() {
    for cap in [0.12, 0.2, 0.32] {
        for base in [0.8, 2.0, 4.0] {
            for notch in [0.5, 1.0, 10.0] {
                for turn in [0.0, 13.0, 45.0, 201.0] {
                    let strand = Strand {
                        cap,
                        base,
                        notch,
                        turn,
                    };
                    let told = at_least(&strand.solid(), 0.5);
                    assert_eq!(outcome(&told), Some(Failed), "{strand:?}: {told}");
                    let found = number(&told).unwrap();
                    assert!(
                        found > 0.98 * cap && found < strand.widest() + 1e-3,
                        "{strand:?}: {found}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_strand_as_wide_as_the_limit_passes() {
    let strand = Strand {
        cap: 0.6,
        base: 4.0,
        notch: 10.0,
        turn: 13.0,
    };
    assert_eq!(outcome(&at_least(&strand.solid(), 0.5)), Some(Passed));
}

#[test]
fn nothing_passes_when_no_disc_can_be_settled() {
    let part = Strand {
        cap: 0.2,
        base: 4.0,
        notch: 10.0,
        turn: 0.0,
    }
    .solid();
    let least = Least {
        above: 0.5,
        on_bed: 0.5,
    };
    let limits = TrackLimits {
        max_settles: 0,
        ..TrackLimits::default()
    };
    let looked = narrowest_within(&part, least, limits).unwrap();
    assert!(looked.narrow.is_none());
    assert_eq!(looked.left_out, Some(LeftOut::Tracking));
}

#[test]
fn lattice_strands_that_vanish_at_a_corner_of_the_mesh_are_followed_to_their_end() {
    // no disc settles at the very height of such a corner, wherever rounding puts the last step
    let lattice = Implicit::lattice(
        LatticeSurface::Gyroid,
        &Graded::constant(8.0).unwrap(),
        &LatticeWall::mm(1.0).unwrap(),
    )
    .unwrap();
    let panel = cube(20.0, 10.0, 15.0, v3(0.0, 0.0, 7.5))
        .infilled(&lattice, 1.2, Sampling::cell(0.4).unwrap())
        .unwrap();
    let told = part_width(&panel);
    assert_eq!(outcome(&told), Some(Passed), "{told}");
}

#[test]
fn a_tall_wall_just_above_the_line_width_warns() {
    // 0.52 mm is enough above the first layer, whose lines need 0.55 mm
    let wall = span((0.0, 0.52), (0.0, 60.0), (0.0, 255.0));
    let told = part_width(&wall);
    assert_eq!(outcome(&told), Some(Warned), "{told}");
    assert_eq!(number(&told), Some(0.52));
    let asked = at_least(&wall, 1.0);
    assert_eq!(outcome(&asked), Some(Failed), "{asked}");
    assert_eq!(number(&asked), Some(0.52));
    assert_eq!(outcome(&at_least(&wall, 0.5)), Some(Passed));
}

#[test]
fn a_long_blade_has_to_open_by_fifteen_degrees() {
    for turn in [0.0, 30.0] {
        for end in [0.0, 0.2] {
            // it is as wide as the limit 2 to 4 mm from its end
            let slow = blade(end, 0.15, turn);
            assert_eq!(outcome(&at_least(&slow, 0.5)), Some(Passed));
            // and here only after 5 mm or more
            for asked in [1.0, 3.0] {
                let told = at_least(&slow, asked);
                assert_eq!(outcome(&told), Some(Failed), "{end} {asked}: {told}");
            }
            let fast = blade(end, 0.28, turn);
            for asked in [0.5, 1.0, 3.0] {
                let told = at_least(&fast, asked);
                assert_eq!(outcome(&told), Some(Passed), "{end} {asked}: {told}");
            }
        }
    }
}

/// Six bores through a leaning block, some of which cross. Their round walls have many facets
fn bored_and_leaning() -> Solid {
    let block = span((0.0, 40.0), (0.0, 30.0), (0.0, 20.0));
    let bores = [
        (2.5, Direction::Y, v3(8.0, 0.0, 7.0)),
        (2.5, Direction::Y, v3(14.0, 0.0, 7.0)),
        (3.0, Direction::X, v3(0.0, 15.0, 14.0)),
        (4.0, Direction::Z, v3(28.0, 15.0, 0.0)),
        (1.5, Direction::Z, v3(34.0, 6.0, 0.0)),
        (1.5, Direction::Z, v3(34.0, 24.0, 0.0)),
    ];
    let bored = bores.into_iter().fold(block, |part, (radius, axis, at)| {
        let options = RoundOptions {
            at,
            axis,
            centered: true,
            ..RoundOptions::default()
        };
        without(&part, &cylinder(radius, 100.0, options).unwrap())
    });
    bored
        .moved(Affine::turn_x(25.0).then(Affine::turn_y(15.0)))
        .unwrap()
}

#[test]
fn a_part_with_many_cuts_takes_little_work() {
    let part = bored_and_leaning();
    let least = Least {
        above: 0.5,
        on_bed: 0.5,
    };
    let within = |max_tracks, max_settles| {
        let limits = TrackLimits {
            max_tracks,
            max_settles,
            ..TrackLimits::default()
        };
        narrowest_within(&part, least, limits).unwrap()
    };
    // it takes about 200 tracks and 7500 discs
    let (tracks, discs) = (300, 12_000);
    let looked = within(tracks, discs);
    assert!(looked.narrow.is_none());
    assert_eq!(looked.left_out, None);
    // so the limits are not far above that
    for looked in [within(tracks / 3, discs), within(tracks, discs / 3)] {
        assert_eq!(looked.left_out, Some(LeftOut::Tracking));
    }
}

#[test]
fn the_sensor_housing_stays_within_its_work_limits() -> crate::Result<()> {
    use crate::{Loop, Solid, edges, faces};

    // the broad, shallow dome and its seven slots supply thousands of starts
    let dome = |less: f64| -> crate::Result<Solid> {
        let block = Loop::rounded_rectangle(
            mm(90.0 - 2.0 * less),
            mm(60.0 - 2.0 * less),
            mm(12.0 - less),
        )?
        .extrude(mm(50.0))?;
        let ball = Solid::sphere(mm(150.0 - less), (mm(0.0), mm(0.0), mm(-110.0)))?;
        let body = block.common(&ball)?;
        body.fillet(
            &body.find_edges(&edges().beside(faces().sphere()))?,
            mm(6.0 - less),
        )
    };
    let outside = dome(0.0)?;
    let mut shell = vec![outside.cut(&dome(2.0)?)?];
    let mut screws = Vec::new();
    let mut windows = Vec::new();
    for sign in [-1.0, 1.0] {
        let x = mm(32.0 * sign);
        for y in [mm(-18.0), mm(18.0)] {
            shell.push(Solid::cylinder(mm(3.5), mm(34.0), (x, y, mm(6.0)))?.common(&outside)?);
            screws.push(Solid::cylinder(mm(1.25), mm(11.0), (x, y, mm(5.0)))?);
        }
        windows.push(Solid::block(
            mm(8.6),
            mm(62.0),
            mm(4.2),
            (mm(20.0 * sign), mm(0.0), mm(15.9)),
        )?);
    }
    let slot = Loop::rounded_rectangle(mm(2.5), mm(30.0), mm(1.25))?.extrude(mm(20.0))?;
    let slots = (-3..=3)
        .map(|i| slot.moved((mm(f64::from(i) * 5.0), mm(0.0), mm(25.0))))
        .collect::<crate::Result<Vec<_>>>()?;
    let housing = Solid::join_all(&shell)?
        .cut_all(&screws)?
        .cut_all(&slots)?
        .cut_all(&windows)?;
    let limits = TrackLimits {
        max_tracks: 4_000,
        max_settles: 125_000,
        ..TrackLimits::default()
    };
    let check = |limits| {
        narrowest_within(housing.kernel(), Least::of(&Printer::unmeasured()), limits).unwrap()
    };
    let looked = check(limits);
    assert!(looked.narrow.is_none());
    assert_eq!(looked.left_out, None);
    let unfinished = check(TrackLimits {
        max_settles: 1_000,
        ..limits
    });
    assert_eq!(unfinished.left_out, Some(LeftOut::Tracking));
    Ok(())
}

#[test]
fn a_sharp_tip_must_keep_opening_after_a_fast_start() {
    let tapered = |half: f64| {
        prism(
            &[
                (0.0, 0.0),
                (0.1, -0.1),
                (4.1, -half),
                (4.3, -2.0),
                (20.0, -2.0),
                (20.0, 2.0),
                (4.3, 2.0),
                (4.1, half),
                (0.1, 0.1),
            ],
            10.0,
        )
    };
    let slow = tapered(0.3);
    let upright = slow
        .moved(Affine::turn_y(90.0).then(Affine::shift(v3(0.0, 0.0, 20.0))))
        .unwrap();
    for part in [slow, upright] {
        let told = at_least(&part, 0.5);
        assert_eq!(outcome(&told), Some(Failed), "{told}");
        assert!((number(&told).unwrap() - 0.21).abs() < 0.01, "{told}");
    }
    assert_eq!(outcome(&at_least(&tapered(0.5), 0.5)), Some(Passed));
}

#[test]
fn a_dense_gyroid_stops_close_to_its_deadline() {
    use feruscad_kernel::{Budget, Limit};
    use std::time::{Duration, Instant};

    let lattice = Implicit::lattice(
        LatticeSurface::Gyroid,
        &Graded::constant(8.0).unwrap(),
        &LatticeWall::mm(1.0).unwrap(),
    )
    .unwrap();
    let panel = cube(40.0, 30.0, 20.0, v3(0.0, 0.0, 10.0))
        .infilled(&lattice, 1.2, Sampling::cell(0.4).unwrap())
        .unwrap();
    let least = Least {
        above: 0.9,
        on_bed: 0.9,
    };
    let time = Duration::from_secs(3);
    let budget = Budget {
        time: Some(time),
        ..Budget::default()
    };
    let start = Instant::now();
    let result = budget.run(|| narrowest_within(&panel, least, TrackLimits::default()));
    let overrun = start.elapsed().saturating_sub(time);
    assert!(matches!(result, Err(Limit::Time)));
    assert!(overrun < Duration::from_millis(300), "over by {overrun:?}");
}
