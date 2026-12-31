//! A shuttle passes a retracting gate, reaches the delivery stop and returns home.

use feruscad::motion_certificate::{Options, Outcome, verify};
use feruscad::{
    Answer, Assembly, AssemblyOrder, Basis, Design, Direction, Exceptions, FaultCode, InsertStep,
    Length, Limits, LoadDisplacement, Motion, Part, PartPlay, PlayEnvelope, PlayEvidence, Point3,
    Printer, Pushed, Reach, Solid, Subject, Verdict, mm,
};

struct Shuttle {
    gate_offset: f64,
    delivery_stop_x: f64,
    post_y: f64,
}

const NOMINAL: Shuttle = Shuttle {
    gate_offset: 0.0,
    delivery_stop_x: 27.75,
    post_y: 6.0,
};

fn block(name: &str, size: [f64; 3], center: [f64; 3]) -> Part {
    let [x, y, z] = size.map(mm);
    let [a, b, c] = center.map(mm);
    let solid = Solid::block(x, y, z, Point3::new(a, b, c)).unwrap();
    Part::new(name, &solid).unwrap()
}

impl Shuttle {
    fn assembly(self) -> Assembly {
        let parts = [
            block("bed", [40., 40., 2.], [12., 7., -4.]),
            block("carrier", [4.; 3], [0.; 3]),
            block("gate", [4.; 3], [12., self.gate_offset, 0.]),
            block("home", [2., 8., 4.], [-3.75, 0., 0.]),
            block("delivery", [2., 8., 4.], [self.delivery_stop_x, 0., 0.]),
            block("post", [2., 6., 6.], [19., self.post_y, 1.]),
        ];
        let mut assembly = Assembly::group("shuttle").unwrap();
        for part in parts {
            assembly = assembly.with(Assembly::of(&part).unwrap()).unwrap();
        }
        assembly
    }
}

fn cycle(assembly: &Assembly) -> [Motion<Length>; 2] {
    [(0., 24.), (24., 0.)].map(|(from, to)| {
        Motion::new(mm(from), mm(to))
            .unwrap()
            .with_assembly(
                assembly,
                &[
                    ("carrier", &[Pushed::along(Direction::X)]),
                    ("gate", &[Pushed::along(Direction::Y)]),
                ],
            )
            .unwrap()
    })
}

fn stops_and_assembly(assembly: &Assembly) -> Design {
    let parts = assembly.parts().unwrap();
    let [bed, carrier, gate, home, delivery, post] = parts.as_slice() else {
        panic!("expected all six shuttle parts");
    };
    let steps = [home, delivery, post, gate, carrier]
        .map(|part| InsertStep::new(part, -Direction::Z, mm(10.)).unwrap());
    let order = AssemblyOrder::new(&[bed], steps.to_vec())
        .unwrap()
        .with_removal(&[carrier, gate, post, delivery, home])
        .unwrap();
    let [out, back] = cycle(assembly);
    let play = |way, reach| PartPlay::along(carrier, way, reach).unwrap();
    let rules = vec![
        order.into(),
        out.play_at(mm(24.), play(Direction::X, Reach::AtMost(mm(1.))))
            .unwrap(),
        back.play_at(mm(24.), play(-Direction::X, Reach::AtLeast(mm(24.))))
            .unwrap(),
        back.play_at(mm(0.), play(-Direction::X, Reach::AtMost(mm(1.))))
            .unwrap(),
    ];
    Design::new(&Printer::unmeasured(), parts, vec![], rules).unwrap()
}

fn unpowered_drop(distance: f64) -> [PlayEnvelope; 1] {
    let down = LoadDisplacement::toward(-Direction::Z * mm(distance)).unwrap();
    [PlayEnvelope::new("carrier", down).unwrap()]
}

fn delivery_stop(answer: &Answer, verdict: Verdict, travel: f64) {
    assert_eq!(answer.id(), "play:carrier/at-24mm/+x/at-most");
    assert_eq!(answer.verdict, verdict, "{answer}");
    assert_eq!(answer.limits, Some(Limits::AtMost(mm(1.).into())));
    assert_eq!(answer.measured, Some(mm(travel).into()));
    assert!(answer.text.contains("meets delivery"), "{answer}");
}

#[test]
fn shuttle_clears_both_strokes_and_is_captured_at_each_end() {
    let assembly = NOMINAL.assembly();
    for (motion, range) in cycle(&assembly).into_iter().zip([[0., 24.], [24., 0.]]) {
        motion.check(mm(0.5)).unwrap();
        assert!(motion.collisions().unwrap().is_empty());
        let closest = motion.closest().unwrap().unwrap();
        assert!((closest.gap - mm(0.75)).abs() < mm(0.011));
        let Outcome::Holds(proof) = motion.certify_clearance(mm(0.5), Options::default()) else {
            panic!("no clearance proof for {range:?}");
        };
        assert!(verify(&proof));
        assert_eq!(proof.claim.range, range);
        assert_eq!(proof.claim.gap, 0.5);
        assert_eq!(proof.claim.parts.len(), 6);
    }

    let verified = stops_and_assembly(&assembly)
        .verify(&Exceptions::none())
        .unwrap();
    let answers = &verified.report().answers;
    let order = answers
        .iter()
        .find(|a| a.subject == Subject::AssemblyOrder)
        .unwrap();
    assert_eq!(order.verdict, Verdict::Holds(Basis::Bounded));
    assert!(order.text.contains("carrier, gate, post, delivery, home"));
    let find = |id: &str| answers.iter().find(|a| a.id() == id).unwrap();
    delivery_stop(
        find("play:carrier/at-24mm/+x/at-most"),
        Verdict::Holds(Basis::Bounded),
        0.75,
    );
    for (id, travel) in [
        ("play:carrier/at-24mm/-x/at-least", 24.75),
        ("play:carrier/at-0mm/-x/at-most", 0.75),
    ] {
        let answer = find(id);
        assert_eq!(answer.verdict, Verdict::Holds(Basis::Bounded));
        assert_eq!(answer.measured, Some(mm(travel).into()));
        assert!(answer.text.contains("meets home"), "{answer}");
    }

    let rest = assembly
        .check_clearance_with_play(mm(0.25), &[], &unpowered_drop(0.25))
        .unwrap();
    let PlayEvidence::Proven {
        proven_min_gap,
        max_displacement_margin,
        ..
    } = rest
    else {
        panic!("{rest}");
    };
    assert_eq!(max_displacement_margin, mm(0.25));
    assert!(proven_min_gap >= mm(0.5 - 1e-9));
}

#[test]
fn a_gate_ten_mm_late_hits_the_carrier_only_mid_stroke() {
    let assembly = Shuttle {
        gate_offset: -10.,
        ..NOMINAL
    }
    .assembly();
    for (motion, first_contact) in cycle(&assembly).into_iter().zip([8., 14.]) {
        let fault = motion.check(mm(0.5)).unwrap_err();
        assert_eq!(fault.code, FaultCode::Collides);
        assert_eq!(fault.subject, "carrier, gate");
        let hits = motion.collisions().unwrap();
        let [hit] = hits.as_slice() else {
            panic!("{hits:?}")
        };
        assert_eq!(
            (hit.first.as_str(), hit.second.as_str()),
            ("carrier", "gate")
        );
        assert!((hit.at - mm(first_contact)).abs() < mm(0.001), "{hit:?}");
        assert_eq!(hit.gap, mm(0.));
    }
}

#[test]
fn a_recessed_delivery_stop_allows_excess_overtravel() {
    let assembly = Shuttle {
        delivery_stop_x: 30.,
        ..NOMINAL
    }
    .assembly();
    let report = stops_and_assembly(&assembly)
        .verify(&Exceptions::none())
        .unwrap_err()
        .report;
    let failures: Vec<_> = report.open().collect();
    assert_eq!(failures.len(), 1, "{report}");
    delivery_stop(failures[0], Verdict::Fails(Basis::Bounded), 3.);
}

#[test]
fn an_inboard_post_intrudes_into_the_running_clearance() {
    let assembly = Shuttle {
        post_y: 5.25,
        ..NOMINAL
    }
    .assembly();
    for motion in cycle(&assembly) {
        let fault = motion.check(mm(0.5)).unwrap_err();
        assert_eq!(fault.code, FaultCode::TooClose);
        assert_eq!(fault.subject, "carrier, post");
        assert_eq!(fault.required, Some(mm(0.5).into()));
        assert_eq!(fault.measured, Some(mm(0.25).into()));
        let closest = motion.closest().unwrap().unwrap();
        assert!((mm(16.)..=mm(22.)).contains(&closest.at), "{closest:?}");
    }
}

#[test]
fn loss_of_lift_at_home_drops_the_carrier_into_the_bed() {
    let assembly = NOMINAL.assembly();
    let play = unpowered_drop(1.5);
    let fault = assembly
        .check_clearance_with_play(mm(0.25), &[], &play)
        .unwrap_err();
    assert_eq!(fault.code, FaultCode::Collides);
    assert_eq!(fault.subject, "bed, carrier");
    let evidence = assembly.play_evidence(mm(0.25), &[], &play).unwrap();
    let PlayEvidence::Collides {
        off_center_pose,
        shared,
        ..
    } = evidence
    else {
        panic!("{evidence}");
    };
    let [drop] = off_center_pose.parts.as_slice() else {
        panic!("{off_center_pose}")
    };
    assert_eq!(drop.part, "carrier");
    assert_eq!(drop.shift.z, mm(-1.5));
    assert!((shared.unwrap().in_mm3() - 8.).abs() < 1e-9);
}
