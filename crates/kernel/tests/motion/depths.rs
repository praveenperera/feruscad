use std::f64::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use feruscad_kernel::trig::{cos, hypot, sin};
use feruscad_kernel::{
    Affine, Budget, DepthError, Direction, Limit, PartMove, RingOptions, StopDepth, ThreadOptions,
    ThreadSize, Tolerance, TooShallow, play_of, sphere, stop_depth, thread_cutter, threaded_rod,
    torus,
};

use super::super::*;

const UP: PartMove = PartMove::Slide {
    along: Direction::Z,
    ratio: 1.0,
};

/// How deep the stop is that the part comes to
#[track_caller]
fn depth(part: &Solid, others: &[(&str, &Solid)], going: PartMove) -> StopDepth {
    let play = play_of(part, others, going).unwrap();
    assert!(play.stop.is_some(), "{play:?}");
    let found = stop_depth(&[part], others, going, play.travel).unwrap();
    found
        .deepest
        .unwrap_or_else(|| panic!("no depth at {play:?}"))
}

/// That a depth is never more than the true one, and as near to it as the search promises: 0.5 % or
/// 0.001 mm
#[track_caller]
fn assert_depth(found: f64, wanted: f64) {
    let least = (wanted / 1.005).min(wanted - 0.001);
    assert!(
        found <= wanted + 1e-9 && found >= least - 1e-9,
        "{found} instead of {wanted}"
    );
}

/// Whether anything stops a part on its way up once the other one went aside by so much, at any angle
fn is_held(part: &Solid, other: &Solid, aside: f64, angle: f64) -> bool {
    let other = shifted(other, v3(aside * cos(angle), aside * sin(angle), 0.0));
    // it may come back a little before the other one goes aside
    let part = shifted(part, v3(0.0, 0.0, -20.0));
    play_of(&part, &[("other", &other)], UP)
        .unwrap()
        .stop
        .is_some()
}

/// That a part stays held while the other one goes aside by less than the depth, whichever way, and
/// comes free at one of these angles once it went a little more
#[track_caller]
fn assert_true_depth(part: &Solid, other: &Solid, wanted: f64) {
    let found = depth(part, &[("other", other)], UP).depth;
    assert_depth(found, wanted);
    let angles = (0..16).map(|i| f64::from(i) * TAU / 16.0);
    for angle in angles.clone() {
        assert!(is_held(part, other, found - 0.03, angle), "at {angle}");
    }
    assert!(
        angles
            .into_iter()
            .any(|a| !is_held(part, other, wanted + 0.01, a))
    );
}

/// A plug with a bead to both sides, and two arms with a groove for it
fn plug(aside: f64) -> [Solid; 2] {
    let plug = span((-9.85, 9.85), (-5.0, 5.0), (50.0, 59.0))
        .union(&span((-10.45, 10.45), (-5.0, 5.0), (53.7, 54.3)))
        .unwrap();
    let arm = |side: f64| {
        let post = span((10.0, 12.4), (-6.0, 6.0), (0.0, 60.0))
            .cut(&span((9.0, 10.55), (-7.0, 7.0), (53.4, 54.6)))
            .unwrap();
        let turned = post.moved(Affine::turn_z(if side > 0.0 { 0.0 } else { 180.0 }));
        shifted(&turned.unwrap(), v3(side * aside, 0.0, 0.0))
    };
    let base = span((-13.0, 13.0), (-6.0, 6.0), (-3.0, 0.1));
    let arms = base.union(&arm(1.0)).unwrap().union(&arm(-1.0)).unwrap();
    [plug, arms]
}

#[test]
fn a_bead_is_as_deep_as_it_reaches_behind_the_arms_wherever_they_stand() {
    for (aside, wanted) in [(0.0, 0.45), (0.2, 0.25), (0.4, 0.05)] {
        let [plug, arms] = plug(aside);
        let found = depth(&plug, &[("arms", &arms)], UP);
        assert_eq!(found.part, "arms");
        assert_depth(found.depth, wanted);
    }
    let [plug, arms] = plug(0.5);
    let free = play_of(&plug, &[("arms", &arms)], UP).unwrap();
    assert_eq!(free.stop, None);
}

#[test]
fn a_flat_face_is_as_deep_as_it_is_wide_however_thin_the_other_part_is() {
    let down = PartMove::Slide {
        along: Direction::Z,
        ratio: -1.0,
    };
    let crate_ = span((0.0, 30.0), (0.0, 30.0), (0.0, 20.0));
    let table = span((-50.0, 80.0), (-50.0, 80.0), (-10.0, 0.0));
    assert_near(depth(&crate_, &[("table", &table)], down).depth, 10.0, 0.0);
    // a rail of 0.8 mm under the middle of a block of 12 mm has to leave all of one half
    let block = span((-6.0, 6.0), (-20.0, 20.0), (0.0, 20.0));
    let rail = span((-0.4, 0.4), (-30.0, 30.0), (30.0, 40.0));
    assert_true_depth(&block, &rail, 6.4);
}

#[test]
fn a_slanted_or_round_contact_is_as_deep_as_the_two_overlap() {
    let shelf = span((-20.0, 0.0), (-15.0, 15.0), (30.0, 33.0));
    // the tip of a bar on its edge reaches 0.45 mm under the shelf
    let half = 2.0 * 2f64.sqrt();
    let bar = centered(4.0, 20.0, 4.0)
        .moved(Affine::turn_y(45.0))
        .unwrap();
    assert_true_depth(&shifted(&bar, v3(half - 0.45, 0.0, 0.0)), &shelf, 0.45);
    let peg = pin(3.0, 10.0, v3(2.3, 0.0, 0.0));
    assert_true_depth(&peg, &shelf, 0.7);
    let options = RingOptions {
        at: v3(4.0, 0.0, 0.0),
        ..RingOptions::default()
    };
    let round = sphere(5.0, options).unwrap();
    let found = depth(&round, &[("shelf", &shelf)], UP).depth;
    assert!((0.95..=1.0).contains(&found), "{found}");
    for angle in (0..16).map(|i| f64::from(i) * TAU / 16.0) {
        assert!(is_held(&round, &shelf, found - 0.03, angle), "at {angle}");
    }
    assert!(!is_held(&round, &shelf, 1.01, TAU / 2.0));
}

#[test]
fn the_deepest_of_several_contacts_counts_and_names_its_part() {
    let block = span((0.0, 20.0), (0.0, 20.0), (0.0, 5.0));
    let shallow = span((19.7, 30.0), (0.0, 20.0), (6.0, 8.0));
    let deep = span((-10.0, 3.0), (-5.0, 25.0), (6.03, 8.0));
    let later = span((-10.0, 8.0), (-5.0, 25.0), (7.0, 8.0));
    let found = depth(&block, &[("shallow", &shallow), ("later", &later)], UP);
    assert_eq!(found.part, "shallow");
    assert_depth(found.depth, 0.3);
    let found = depth(&block, &[("shallow", &shallow), ("deep", &deep)], UP);
    assert_eq!(found.part, "deep");
    assert_depth(found.depth, 3.0);
}

#[test]
fn a_thread_is_as_deep_as_its_flanks_overlap() {
    for (diameter, pitch) in [(3.0, 0.5), (8.0, 1.25)] {
        let size = ThreadSize {
            diameter,
            pitch,
            length: 6.0,
            clearance: 0.1,
        };
        let options = ThreadOptions::default();
        let cutter = thread_cutter(size, &options).unwrap();
        let nut = span((-9.0, 9.0), (-9.0, 9.0), (0.0, 6.0))
            .cut(&cutter)
            .unwrap();
        let screw = threaded_rod(size, &options).unwrap();
        let reach = |s: &Solid, far: f64, pick: fn(f64, f64) -> f64| {
            let own = s.points().iter().map(|p| hypot(p.x, p.y));
            own.filter(|r| *r < diameter).fold(far, pick)
        };
        let wanted = reach(&screw, 0.0, f64::max) - reach(&nut, f64::INFINITY, f64::min);
        let found = depth(&screw, &[("nut", &nut)], UP).depth;
        assert!(wanted > 0.15, "{wanted}");
        assert!(
            found <= wanted + 1e-6 && found > 0.97 * wanted,
            "{found} instead of {wanted}"
        );
    }
}

#[test]
fn a_turn_is_held_as_deep_as_the_faces_cover_each_other_beside_the_way() {
    let turn = PartMove::Turn {
        around: Z_AXIS,
        ratio: 1.0,
    };
    // the faces meet flat, 1 mm from the top of the arm and 2 mm from the sides of the post
    let arm = span((2.0, 20.0), (-2.0, 0.0), (1.0, 3.0));
    let post = span((-2.0, 0.0), (10.0, 14.0), (0.0, 5.0));
    let found = depth(&arm, &[("post", &post)], turn).depth;
    assert_depth(found, 3.0);
    let arm = span((2.0, 20.0), (-1.0, 1.0), (1.0, 3.0));
    // they meet at the outer edge of the post, and only what is within 0.05 mm of that counts
    let post = span((-1.0, 1.0), (10.0, 14.0), (0.0, 5.0));
    let found = depth(&arm, &[("post", &post)], turn).depth;
    assert!((1.2..=1.4).contains(&found), "{found}");
    // the tip of the arm is hypot(20, 1) away from the axis. The near side of the post points back at it
    // too where it comes closest to the axis, 0.5 mm further in
    let near = 401f64.sqrt() - 0.5;
    let post = span((-1.0, 1.0), (near, 24.0), (0.0, 5.0));
    let found = depth(&arm, &[("post", &post)], turn).depth;
    assert_depth(found, 0.5);
}

#[test]
fn a_shaft_with_a_flat_is_held_as_deep_as_the_flats_cover_each_other_near_the_stop() {
    let turn = PartMove::Turn {
        around: Z_AXIS,
        ratio: 1.0,
    };
    let spindle = |gap: f64, heights: (f64, f64)| {
        let (low, high) = heights;
        let rod = pin(4.0 + gap, high - low, v3(0.0, 0.0, low));
        let past = span((2.8 + gap, 9.0), (-9.0, 9.0), (low - 1.0, high + 1.0));
        rod.cut(&past).unwrap()
    };
    let disc = pin(30.0, 6.0, v3(0.0, 0.0, 4.6));
    let wheel = disc.cut(&spindle(0.2, (-1.0, 11.6))).unwrap();
    let shaft = spindle(0.0, (0.0, 11.0));
    // the flats spread apart from the edge of the shaft on, and are 0.05 mm apart 0.29 mm further in.
    // The one of the shaft ends 0.29 mm from there, and the one of the hole, at 4.2 mm, 0.49 mm
    let found = depth(&wheel, &[("shaft", &shaft)], turn).depth;
    assert!((0.74..=0.8).contains(&found), "{found}");
}

/// A ring with a round profile of 4.9 mm in a groove of the same shape with thin walls. Under the middle
/// of the profile, its face ends 2.45 mm away, and that of the groove with the top of its walls 2.6 mm
fn gasket(tolerance: Tolerance) -> [Solid; 2] {
    let options = RingOptions {
        tolerance,
        ..RingOptions::default()
    };
    let ring = torus(30.0, 2.45, options).unwrap();
    let wall = pin(32.6, 10.0, v3(0.0, 0.0, -10.0));
    let inside = pin(27.4, 12.0, v3(0.0, 0.0, -11.0));
    let base = wall.cut(&inside).unwrap().cut(&ring).unwrap();
    [base, ring]
}

#[test]
fn a_fine_mesh_ends_within_the_work_and_still_gives_a_good_depth() {
    let down = PartMove::Slide {
        along: Direction::Z,
        ratio: -1.0,
    };
    for chord in [0.01, 0.002] {
        let [base, ring] = gasket(Tolerance::new(chord, 8.0).unwrap());
        let found = stop_depth(&[&ring], &[("base", &base)], down, 0.0).unwrap();
        let found = found.deepest.expect("a depth").depth;
        // the facets of the hole inside reach into it by up to the chord, which widens the wall
        assert!(found <= 5.05 + chord && found > 4.9, "{found} at {chord}");
    }
}

#[test]
fn a_large_candidate_count_past_the_32_bit_product_limit_runs_to_the_end() {
    let down = PartMove::Slide {
        along: Direction::Z,
        ratio: -1.0,
    };
    let [base, ring] = gasket(Tolerance::new(0.01, 8.0).unwrap());
    let copies = (100_000usize / (ring.triangle_count() / 2).max(1)).max(1);
    let parts: Vec<&Solid> = std::iter::repeat_n(&ring, copies).collect();
    let found = stop_depth(&parts, &[("base", &base)], down, 0.0).unwrap();
    let found = found.deepest.expect("a depth").depth;
    assert!(found <= 5.06 && found > 4.9, "{found}");
}

#[test]
fn a_search_without_time_or_with_a_stop_says_so_and_leaves_the_budget_alone() {
    let block = span((0.0, 20.0), (0.0, 20.0), (0.0, 5.0));
    let shelf = span((17.0, 30.0), (0.0, 20.0), (5.0, 8.0));
    let depth_in = |budget: &Budget| {
        budget.run(|| {
            stop_depth(&[&block], &[("shelf", &shelf)], UP, 0.0).map(|own| own.deepest.unwrap())
        })
    };
    let found = depth_in(&Budget::default()).unwrap().unwrap();
    assert_depth(found.depth, 3.0);
    let short = Budget {
        time: Some(Duration::from_millis(900)),
        ..Budget::default()
    };
    assert_eq!(depth_in(&short), Ok(Err(DepthError::NoTime)));
    let stopped = Budget {
        stop: Some(Arc::new(AtomicBool::new(true))),
        ..Budget::default()
    };
    let told = std::cell::RefCell::new(None);
    let ended = stopped.run(|| {
        let found = stop_depth(&[&block], &[("shelf", &shelf)], UP, 0.0);
        *told.borrow_mut() = Some(found);
    });
    assert_eq!(ended, Err(Limit::Stopped));
    assert_eq!(told.into_inner(), Some(Err(DepthError::Stopped)));
}

#[test]
fn a_stop_is_deeper_than_a_length_only_if_the_search_shows_it() {
    let block = span((0.0, 20.0), (0.0, 20.0), (0.0, 5.0));
    let shelf = span((19.6, 30.0), (-5.0, 25.0), (5.0, 8.0));
    let found = stop_depth(&[&block], &[("shelf", &shelf)], UP, 0.0).unwrap();
    assert!(!found.is_cut_short);
    assert_depth(found.deepest.as_ref().unwrap().depth, 0.4);
    assert_eq!(found.prove_deeper_than(0.39), Ok(()));
    for length in [0.4, 0.5] {
        assert_eq!(found.prove_deeper_than(length), Err(TooShallow::Measured));
    }
    // parts that overlap from the start have no faces that meet
    let inside = span((10.0, 30.0), (-5.0, 25.0), (2.0, 8.0));
    let found = stop_depth(&[&block], &[("inside", &inside)], UP, 0.0).unwrap();
    assert_eq!(found.deepest, None);
    assert_eq!(found.prove_deeper_than(0.1), Err(TooShallow::NoFaces));
}

#[test]
fn ridges_that_cross_are_as_deep_as_the_slopes_on_both() {
    let roof = |turn: f64| {
        let bar = centered(4.0, 20.0, 4.0)
            .moved(Affine::turn_y(45.0))
            .unwrap();
        bar.moved(Affine::turn_z(turn)).unwrap()
    };
    let above = shifted(&roof(90.0), v3(0.0, 0.0, 8.0));
    let travel = play_of(&roof(0.0), &[("above", &above)], UP)
        .unwrap()
        .travel;
    let found = stop_depth(&[&roof(0.0)], &[("above", &above)], UP, travel).unwrap();
    // each slope goes on for half of a diagonal of 4 mm by 4 mm
    assert_depth(found.deepest.unwrap().depth, 32f64.sqrt());
}
