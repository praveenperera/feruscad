//! Clearance boundaries for installed hardware and its mating features.

use feruscad::{
    Answer, BallBearing, Basis, Design, Detail, Direction, Drill, DriveTool, Exceptions, Fastener,
    FastenerInstall, FastenerKind, HardwareAsk, Length, Limits, Medium, MetricSize, NemaFrame,
    NemaMotor, Part, Point3, Printer, Solid, Subject, ThreadOptions, ThreadSize, Verdict, degrees,
    features, mm, thread_flank_clearance,
};
use feruscad_kernel::{Interference, v3};

const PASS: Verdict = Verdict::Holds(Basis::Sampled);
const FAIL: Verdict = Verdict::Fails(Basis::Sampled);

fn axis(z: f64) -> Point3 {
    Point3::new(mm(0.0), mm(0.0), mm(z))
}

fn plate(width: f64, bottom: f64, top: f64) -> Solid {
    Solid::block(
        mm(width),
        mm(width),
        mm(top - bottom),
        axis(bottom.midpoint(top)),
    )
    .unwrap()
}

fn through(top: f64, diameter: f64) -> Drill {
    Drill::through(axis(top), -Direction::Z, mm(diameter / 2.0))
}

fn housing(depth: f64) -> Solid {
    plate(36.0, 0.0, 8.0)
        .drill(through(8.0, 3.4).counterbored(mm(3.25), mm(depth)))
        .unwrap()
}

fn joint(lid: &Solid, seat: f64, width: f64, length: f64) -> (Vec<Part>, FastenerInstall) {
    let boss = plate(width, -12.0, 0.0).drill(through(0.0, 2.5)).unwrap();
    let parts = vec![
        Part::new("housing", lid).unwrap(),
        Part::new("boss", &boss).unwrap(),
    ];
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(length)).unwrap();
    let install = FastenerInstall::new(
        screw,
        axis(seat),
        -Direction::Z,
        &parts[0],
        &parts[1],
        Medium::Metal,
    )
    .unwrap();
    (parts, install)
}

#[track_caller]
fn finding(
    (parts, install): (Vec<Part>, FastenerInstall),
    ask: Option<HardwareAsk>,
    expected: Verdict,
) -> Answer {
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![install.into()]).unwrap();
    let report = match design.verify(&Exceptions::none()) {
        Ok(verified) => verified.report().clone(),
        Err(refused) => refused.report.clone(),
    };
    let subject = if ask.is_some() {
        Subject::Fastener
    } else {
        Subject::ToolAccess
    };
    let mut found = None;
    for answer in &report.answers {
        if answer.subject == subject
            && matches!(answer.detail, Some(Detail::Placed { ask: own, .. }) if own == ask)
        {
            assert_eq!(answer.verdict, expected, "{answer}");
            assert!(found.replace(answer.clone()).is_none(), "{report}");
        } else if matches!(answer.subject, Subject::Fastener | Subject::ToolAccess) {
            assert_eq!(answer.verdict, PASS, "{answer}");
        }
    }
    found.unwrap_or_else(|| panic!("missing {subject:?} {ask:?} in {report}"))
}

#[track_caller]
fn near(value: Length, expected: f64) {
    assert!(
        (value - mm(expected)).abs() < mm(1e-6),
        "{value} expected {expected} mm"
    );
}

#[track_caller]
fn minimum(answer: &Answer, measured: f64, required: f64) {
    assert_eq!(
        answer.limits,
        Some(Limits::AtLeast(mm(required).into())),
        "{answer}"
    );
    let actual: Length = answer.measured.unwrap().typed().unwrap();
    if matches!(
        answer.detail,
        Some(Detail::Placed {
            ask: Some(HardwareAsk::Wall),
            ..
        })
    ) {
        // Radial samples can miss the narrowest point between facets.
        assert!(
            (actual - mm(measured)).abs() < mm(0.001),
            "{actual} expected {measured} mm"
        );
    } else {
        near(actual, measured);
    }
}

fn interference(a: &Solid, b: &Solid, gap: f64) -> Interference {
    a.kernel().interference(b.kernel(), gap).unwrap()
}

#[test]
fn shallow_counterbore_puts_the_cap_in_the_sliding_cover() {
    let cover = plate(36.0, 8.2, 10.2);
    for (depth, verdict) in [(3.0, PASS), (2.5, FAIL)] {
        let assembly = joint(&housing(depth), 8.0 - depth, 16.0, 10.0);
        let cap = assembly.1.solid().unwrap();
        let head = finding(assembly, Some(HardwareAsk::Head), verdict);
        minimum(&head, depth, 3.0);
        let fit = interference(&cap, &cover, 0.0);
        if verdict == PASS {
            let Interference::Clear(gap) = fit else {
                panic!("{fit:?}")
            };
            near(mm(gap.distance), 0.2);
        } else {
            assert!(matches!(fit, Interference::Overlapping(_)), "{fit:?}");
            near(cap.common(&cover).unwrap().bounds().size().z, 0.3);
        }
    }
}

#[test]
fn extra_grip_costs_the_m3_boss_half_a_turn_of_engagement() {
    for (seat, engaged, verdict) in [(5.0, 3.0, PASS), (5.25, 2.75, FAIL)] {
        let lid = plate(24.0, 0.0, seat).drill(through(seat, 3.4)).unwrap();
        let thread = finding(
            joint(&lid, seat, 16.0, 8.0),
            Some(HardwareAsk::Thread),
            verdict,
        );
        minimum(&thread, engaged, 3.0);
    }
}

#[test]
fn m3_tap_drill_leaves_enough_stock_in_a_square_boss() {
    let lid = housing(3.0);
    for (width, stock, verdict) in [(5.7, 1.6, PASS), (5.3, 1.4, FAIL)] {
        let wall = finding(
            joint(&lid, 5.0, width, 10.0),
            Some(HardwareAsk::Wall),
            verdict,
        );
        minimum(&wall, stock, 1.6);
        assert!(wall.text.contains("around the thread in boss"), "{wall}");
    }
}

#[test]
fn flange_opening_must_clear_the_hex_key_corners() {
    let lid = housing(3.0);
    for (opening, verdict) in [(3.1, PASS), (2.7, FAIL)] {
        let (mut parts, install) = joint(&lid, 5.0, 16.0, 10.0);
        let key = install.fastener().tool_diameter(DriveTool::HexKey).unwrap();
        near(key, 5.0 / 3.0_f64.sqrt());
        let flange = plate(20.0, 20.0, 22.0)
            .drill(through(22.0, opening))
            .unwrap();
        parts.push(Part::new("flange", &flange).unwrap());
        let access = finding((parts, install), None, verdict);
        assert_eq!(access.id(), "tool-access:housing/0,0,5/-z");
        if verdict == FAIL {
            minimum(&access, 12.0, 40.0);
            near(access.place.unwrap().z, 20.0);
            assert!(access.text.contains("flange blocks the tool"), "{access}");
        }
    }
}

#[test]
fn neighboring_stepped_bores_set_the_minimum_housing_wall() {
    for (spacing, web, verdict) in [(8.8, 1.8, PASS), (8.4, 1.4, FAIL)] {
        let second = Drill::through((mm(spacing), mm(0.0), mm(8.0)), -Direction::Z, mm(2.1))
            .counterbored(mm(3.75), mm(2.0));
        let lid = housing(3.0).drill(second).unwrap();
        assert_eq!(lid.find_features(&features().holes()).unwrap().len(), 2);
        for (x, shaft, recess, depth) in [(0.0, 3.4, 6.5, 3.0), (spacing, 4.2, 7.5, 2.0)] {
            let hole = lid
                .find_feature(&features().holes().with_radius(mm(shaft / 2.0)))
                .unwrap();
            let bore = hole.bore().unwrap();
            near(bore.axis().through.x, x);
            near(bore.length(), 8.0);
            let [mouth, stem] = bore.steps()[..] else {
                panic!("{bore:?}")
            };
            for (step, diameter, length) in [(mouth, recess, depth), (stem, shaft, 8.0 - depth)] {
                near(step.from * 2.0, diameter);
                near(step.to * 2.0, diameter);
                near(step.length, length);
            }
        }
        let wall = finding(
            joint(&lid, 5.0, 16.0, 10.0),
            Some(HardwareAsk::Wall),
            verdict,
        );
        minimum(&wall, web, 1.6);
        assert!(
            wall.text.contains("around the counterbore in housing"),
            "{wall}"
        );
    }
}

#[test]
fn printed_iso_pair_needs_radial_allowance_on_both_threads() {
    let options = ThreadOptions::default();
    let nominal = ThreadSize {
        diameter: mm(10.0),
        pitch: mm(1.5),
        length: mm(6.0),
        clearance: mm(0.0),
    };
    let fitted = nominal.with_flank_gap(mm(0.16), &options).unwrap();
    near(
        thread_flank_clearance(mm(0.16), degrees(30.0)).unwrap(),
        0.32,
    );
    near(fitted.clearance, 0.32);
    let rod = Solid::threaded_rod(fitted, &options).unwrap();
    let fit = |size| {
        let cutter = Solid::thread_cutter(size, &options).unwrap();
        let nut = plate(18.0, 0.0, 6.0).cut(&cutter).unwrap();
        interference(&rod, &nut, 0.12)
    };
    let clear = fit(fitted);
    let Interference::Clear(full) = clear else {
        panic!("{clear:?}")
    };
    let tight = fit(nominal);
    let Interference::Tight(half) = tight else {
        panic!("{tight:?}")
    };
    // The faceted flanks can add a little clearance.
    assert!((0.157..0.19).contains(&full.distance), "{full:?}");
    assert!((0.077..0.11).contains(&half.distance), "{half:?}");
}

#[test]
fn bearing_retainer_must_clear_both_rings() {
    let bearing = BallBearing::numbered("6802").unwrap();
    assert_eq!(
        [bearing.bore(), bearing.outer(), bearing.width()],
        [15.0, 24.0, 5.0].map(mm)
    );
    let rings = bearing.solid().unwrap();
    let retainer = |z| {
        plate(30.0, z, z + 2.0)
            .drill(through(z + 2.0, 16.0))
            .unwrap()
    };
    let clear = interference(&rings, &retainer(5.1), 0.0);
    let Interference::Clear(gap) = clear else {
        panic!("{clear:?}")
    };
    near(mm(gap.distance), 0.1);

    let low = retainer(4.9);
    let clash = interference(&rings, &low, 0.0);
    assert!(matches!(clash, Interference::Overlapping(_)), "{clash:?}");
    let shared = rings.common(&low).unwrap();
    near(shared.bounds().size().z, 0.1);
    for (ring, radius) in [("inner", 8.3), ("outer", 11.4)] {
        assert!(shared.kernel().contains(v3(radius, 0.0, 4.95)), "{ring}");
    }
}

#[test]
fn nema17_pilot_needs_a_full_diameter_seat() {
    let motor = NemaMotor::new(NemaFrame::Nema17);
    assert_eq!(
        [
            motor.pilot_diameter(),
            motor.pilot_height(),
            motor.shaft_diameter()
        ],
        [22.0, 2.0, 5.0].map(mm)
    );
    let body = motor.solid().unwrap();
    let mount = |bore| plate(42.0, 0.0, 4.0).drill(through(4.0, bore)).unwrap();
    let seated = interference(&body, &mount(22.4), 0.0);
    let Interference::Touching(at) = seated else {
        panic!("{seated:?}")
    };
    near(mm(at.z), 0.0);

    let narrow = mount(21.6);
    let clash = interference(&body, &narrow, 0.0);
    assert!(matches!(clash, Interference::Overlapping(_)), "{clash:?}");
    near(body.common(&narrow).unwrap().bounds().size().z, 2.0);
}
