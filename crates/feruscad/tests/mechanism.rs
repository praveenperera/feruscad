//! Physical faults in a cycle and in assembly and service sequences

use feruscad::motion_certificate::{Options, Outcome, Unsupported};
use feruscad::{
    Answer, Assembly, AssemblyOrder, Basis, Design, Detail, Direction, DriveTool, Exceptions,
    Fastener, FastenerInstall, FastenerKind, FastenerRules, FaultCode, Follow, HoleOptions,
    InsertStep, Medium, MetricSize, Motion, Move, Part, PartFit, PartPlay, PlayLimit, PlayWay,
    Point3, Printer, Pushed, Reach, Requirement, RigidGroup, Solid, Subject, Verdict, degrees, mm,
};

fn point(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn block([x, y, z]: [f64; 3], at: Point3) -> Solid {
    Solid::block(mm(x), mm(y), mm(z), at).unwrap()
}

fn part(name: &str, size: [f64; 3], at: Point3) -> Part {
    Part::new(name, &block(size, at)).unwrap()
}

fn design(parts: &[Part], rules: Vec<Requirement>) -> Design {
    Design::new(&Printer::unmeasured(), parts.to_vec(), vec![], rules).unwrap()
}

fn answers(design: Design, subject: Subject) -> Vec<Answer> {
    let report = match design.verify(&Exceptions::none()) {
        Ok(v) => v.report().clone(),
        Err(e) => {
            // a positive control must pass the whole design without exceptions
            assert!(
                e.report.open().any(|a| a.subject == subject),
                "{}",
                e.report
            );
            e.report
        }
    };
    report
        .answers
        .into_iter()
        .filter(|a| a.subject == subject)
        .collect()
}

#[test]
fn an_interpolated_path_limits_both_index_and_play_evidence() {
    let slider = part("slider", [4., 4., 4.], Point3::ORIGIN);
    let stop = part("stop", [2., 10., 10.], point(14., 0., 0.));
    let motion = Motion::new(mm(0.), mm(10.))
        .unwrap()
        .with_path("slider", slider.bodies()[0].solid(), |x| {
            Move::shift(Direction::X * x)
        })
        .unwrap()
        .with_part(&stop, &[])
        .unwrap();
    let play = PartPlay::along(&slider, Direction::X, Reach::AtMost(mm(0.5))).unwrap();
    let rules = vec![
        motion
            .aligns_at(mm(5.), &slider, Point3::ORIGIN, point(5., 0., 0.), mm(0.1))
            .unwrap(),
        motion.play_at(mm(10.), play).unwrap(),
    ];
    let model = design(&[slider, stop], rules);
    let report = model.verify(&Exceptions::none()).unwrap_err().report;
    let index = report
        .answers
        .iter()
        .find(|a| a.subject == Subject::Motion)
        .unwrap();
    assert_eq!(index.verdict, Verdict::Holds(Basis::Sampled));
    let stop = report.open().find(|a| a.subject == Subject::Play).unwrap();
    assert_eq!(stop.verdict, Verdict::Fails(Basis::Sampled));
    assert_eq!(stop.measured, Some(mm(1.).into()));
}

#[test]
fn the_filter_must_reach_the_beam_at_each_quarter_turn() {
    let wheel = part("wheel", [20., 20., 2.], Point3::ORIGIN)
        .with_place(point(0., 0., 3.))
        .unwrap();
    let base = part("base", [32., 32., 2.], Point3::ORIGIN);
    let assembly = Assembly::group("indexer")
        .unwrap()
        .with(Assembly::of(&base).unwrap())
        .unwrap()
        .with(Assembly::of(&wheel).unwrap())
        .unwrap();
    let cycle = |ratio| {
        let spin = Follow::Turn {
            around: Direction::Z.into(),
            ratio,
        };
        let motion = Motion::new(degrees(0.), degrees(360.))
            .unwrap()
            .with_assembly(&assembly, &[("wheel", &[spin])])
            .unwrap();
        let mut rules = vec![motion.keeps_clear(mm(0.5)).unwrap()];
        for (angle, x, y) in [
            (0., 8., 0.),
            (90., 0., -8.),
            (180., -8., 0.),
            (270., 0., 8.),
            (360., 8., 0.),
        ] {
            rules.push(
                motion
                    .aligns_at(
                        degrees(angle),
                        &wheel,
                        point(x, y, 0.),
                        point(8., 0., 3.),
                        mm(0.1),
                    )
                    .unwrap(),
            );
        }
        design(&assembly.parts().unwrap(), rules)
    };
    let correct = cycle(1.);
    let report = correct.verify(&Exceptions::none()).unwrap();
    let found: Vec<_> = report
        .report()
        .answers
        .iter()
        .filter(|a| a.subject == Subject::Motion)
        .collect();
    assert_eq!(found.len(), 6);
    assert_eq!(
        found
            .iter()
            .filter(|a| a.verdict == Verdict::Holds(Basis::Bounded))
            .count(),
        1
    );
    assert_eq!(
        found
            .iter()
            .filter(|a| a.verdict == Verdict::Holds(Basis::Exhaustive)
                && a.measured == Some(mm(0.).into()))
            .count(),
        5
    );
    let certificates = report.design().certify_motion(Options::default());
    assert_eq!(certificates.len(), 6);
    assert_eq!(
        certificates[1].outcome,
        Outcome::Unsupported(Unsupported::Claim)
    );

    // a wrong gear ratio still returns to the initial index after a whole turn
    let wrong = answers(cycle(2.), Subject::Motion);
    let miss = wrong
        .iter()
        .find(|a| a.id() == "motion:wheel/at-180deg/index/-8,0,0")
        .unwrap();
    assert_eq!(miss.verdict, Verdict::Fails(Basis::Exhaustive));
    assert_eq!(miss.measured, Some(mm(16.).into()));
    assert_eq!(miss.place, Some(point(-8., 0., 3.)));
}

#[test]
fn removing_the_cross_pin_releases_one_side_of_the_unpowered_lock() {
    let slider = part("slider", [4., 4., 2.], Point3::ORIGIN);
    let floor = part("floor", [40., 12., 2.], point(0., 0., -2.5));
    let pin = part("pin", [2., 10., 2.], point(10., 0., 2.5));
    let lock = |parts: &[Part]| {
        let mut motion = Motion::new(mm(0.), mm(10.))
            .unwrap()
            .with_part(&slider, &[Pushed::along(Direction::X)])
            .unwrap();
        for other in &parts[1..] {
            motion = motion.with_part(other, &[]).unwrap();
        }
        let hold = PartPlay::along(&slider, Direction::Z, Reach::Locked(mm(0.6))).unwrap();
        let rule = motion.play_at(mm(10.), hold).unwrap();
        answers(design(parts, vec![rule]), Subject::Play)
    };
    let held = lock(&[slider.clone(), floor.clone(), pin]);
    assert_eq!(held.len(), 2);
    for answer in &held {
        assert_eq!(answer.verdict, Verdict::Holds(Basis::Bounded), "{answer}");
        assert_eq!(answer.measured, Some(mm(0.5).into()));
    }
    assert!(held.iter().any(|a| a.text.contains("meets pin")));
    let free = lock(&[slider.clone(), floor]);
    assert_eq!(free.len(), 2);
    assert!(
        free.iter()
            .any(|a| a.verdict == Verdict::Fails(Basis::Bounded) && a.text.contains("free"))
    );
    assert!(
        free.iter()
            .any(|a| a.verdict == Verdict::Holds(Basis::Bounded) && a.text.contains("floor"))
    );
}

#[test]
fn a_short_stop_blocks_the_remaining_stroke_and_overlap_is_not_a_lock() {
    let slider = part("slider", [4., 4., 4.], Point3::ORIGIN);
    let travel = |end, reach| {
        let stop = part("stop", [2., 10., 10.], point(end, 0., 0.));
        let motion = Motion::new(mm(10.), mm(0.))
            .unwrap()
            .with_part(&slider, &[Pushed::along(Direction::X)])
            .unwrap()
            .with_part(&stop, &[])
            .unwrap();
        let play = PartPlay::along(&slider, Direction::X, reach).unwrap();
        let rule = motion.play_at(mm(5.), play).unwrap();
        let mut found = answers(design(&[slider.clone(), stop], vec![rule]), Subject::Play);
        assert_eq!(found.len(), 1);
        found.pop().unwrap()
    };
    let required = Reach::AtLeast(mm(5.));
    let full = travel(14., required);
    assert_eq!(full.verdict, Verdict::Holds(Basis::Bounded));
    assert_eq!(full.measured, Some(mm(6.).into()));
    let short = travel(11., required);
    assert_eq!(short.verdict, Verdict::Fails(Basis::Bounded));
    assert_eq!(short.measured, Some(mm(3.).into()));
    assert!(short.text.contains("meets stop"));
    assert_eq!(travel(7., Reach::AtMost(mm(1.))).verdict, Verdict::NotClear);
}

fn down(part: &Part) -> InsertStep {
    InsertStep::new(part, -Direction::Z, mm(1.)).unwrap()
}

fn order(parts: &[Part], steps: Vec<InsertStep>, removal: &[&Part]) -> Answer {
    order_with(parts, steps, removal, vec![])
}

fn order_with(
    parts: &[Part],
    steps: Vec<InsertStep>,
    removal: &[&Part],
    fits: Vec<PartFit>,
) -> Answer {
    let order = AssemblyOrder::new(&[&parts[0]], steps)
        .unwrap()
        .with_removal(removal)
        .unwrap();
    let model = Design::new(
        &Printer::unmeasured(),
        parts.to_vec(),
        fits,
        vec![order.into()],
    )
    .unwrap();
    let mut found = answers(model, Subject::AssemblyOrder);
    assert_eq!(found.len(), 1);
    found.pop().unwrap()
}

#[test]
fn a_short_declared_path_cannot_hide_a_trapped_insert_or_removal() {
    let parts = [
        part("base", [20., 20., 2.], Point3::ORIGIN),
        part("insert", [4., 4., 4.], point(0., 0., 4.)),
        part("lid", [20., 20., 2.], point(0., 0., 15.)),
    ];
    let [_, insert, lid] = &parts;
    let valid = order(&parts, vec![down(insert), down(lid)], &[lid, insert]);
    assert_eq!(valid.verdict, Verdict::Holds(Basis::Bounded));
    assert!(!valid.is_warning && valid.text.contains("lid, insert"));
    let trapped = order(&parts, vec![down(insert), down(lid)], &[insert, lid]);
    assert_eq!(trapped.verdict, Verdict::Fails(Basis::Bounded));
    assert!(trapped.text.contains("removal step 1") && trapped.text.contains("past lid"));
    let blocked = order(&parts, vec![down(lid), down(insert)], &[lid, insert]);
    assert_eq!(blocked.verdict, Verdict::Fails(Basis::Bounded));
    assert!(blocked.text.contains("step 2") && blocked.text.contains("meets lid"));
}

fn fastener() -> (Part, Part, FastenerInstall) {
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(16.)).unwrap();
    let options = HoleOptions {
        grip: Some(mm(8.)),
        ..HoleOptions::default()
    };
    let seat = screw.seat_below(point(0., 0., 3.), -Direction::Z, &options);
    let hole = screw.hole(&options).unwrap().moved(seat).unwrap();
    let plate = block([30., 30., 24.], point(0., 0., -9.))
        .cut(&hole)
        .unwrap();
    let plate = Part::new("plate", &plate).unwrap();
    let install = FastenerInstall::new(screw, seat, -Direction::Z, &plate, &plate, Medium::Plastic)
        .unwrap()
        .with_rules(FastenerRules {
            tool: Some(DriveTool::Round(mm(12.))),
            ..FastenerRules::default()
        })
        .unwrap();
    let bolt = Part::reference("bolt", &install.solid().unwrap()).unwrap();
    (plate, bolt, install)
}

#[test]
fn the_cover_clears_the_screw_but_blocks_the_driver() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install.clone(), mm(30.)).unwrap();
    let cover = part("cover", [8., 10., 2.], point(8., 0., 14.));
    let parts = [plate, bolt, cover];
    let [plate, bolt, cover] = &parts;
    let order = AssemblyOrder::new(&[plate], vec![step.clone(), down(cover)])
        .unwrap()
        .with_removal(&[cover, bolt])
        .unwrap();
    let seated = install.without(&[bolt, cover]).unwrap();
    assert!(
        matches!(InsertStep::threaded(bolt, seated.clone(), mm(30.)), Err(e) if e.code == FaultCode::BadOptions)
    );
    let model = Design::new(
        &Printer::unmeasured(),
        parts.to_vec(),
        vec![fit.clone()],
        vec![seated.into(), order.into()],
    )
    .unwrap();
    let verified = model
        .verify(&Exceptions::none())
        .unwrap_or_else(|e| panic!("{}", e.report));
    let answers = &verified.report().answers;
    let thread = answers
        .iter()
        .find(|a| a.id().ends_with("/thread"))
        .unwrap();
    assert_eq!(thread.verdict, Verdict::Holds(Basis::Sampled));
    assert_eq!(thread.measured, Some(mm(8.).into()));
    let clear = answers
        .iter()
        .find(|a| a.subject == Subject::AssemblyOrder)
        .unwrap();
    assert_eq!(clear.verdict, Verdict::Holds(Basis::Bounded), "{clear}");
    assert!(clear.text.contains("Tool approach clear for bolt"));
    for (steps, phase) in [
        (vec![down(cover), step.clone()], "step 2"),
        (vec![step, down(cover)], "removal step 1"),
    ] {
        let blocked = order_with(&parts, steps, &[bolt, cover], vec![fit.clone()]);
        assert_eq!(blocked.verdict, Verdict::Fails(Basis::Bounded), "{blocked}");
        assert!(
            blocked.text.contains(phase) && blocked.text.contains("cover blocks the tool approach"),
            "{blocked}"
        );
        assert!(blocked.place.is_some());
    }
}

#[test]
fn only_the_middle_of_the_handle_swing_hits_the_post() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let post = part("post", [4., 4., 10.], point(8., 8., 10.));
    let handle = block([15., 2., 2.], point(7.5, 0., 10.));
    let parts = [plate, bolt, post];
    let [_, bolt, post] = &parts;
    let test = |turn| {
        let driven = step.clone().with_handle(&handle, degrees(turn)).unwrap();
        order_with(
            &parts,
            vec![down(post), driven],
            &[bolt, post],
            vec![fit.clone()],
        )
    };
    let good = test(-90.);
    assert_eq!(good.verdict, Verdict::Holds(Basis::Bounded), "{good}");
    let blocked = test(90.);
    assert_eq!(blocked.verdict, Verdict::Fails(Basis::Bounded), "{blocked}");
    assert!(blocked.text.contains("post blocks the handle swing"));
}

#[test]
fn incomplete_obstacle_sets_and_invalid_positions_cannot_pass() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let lid = part("lid", [20., 20., 2.], point(0., 0., 15.));
    let order = AssemblyOrder::new(&[&plate], vec![step]).unwrap();
    assert!(order.clone().with_removal(&[]).is_err());
    assert!(order.clone().with_removal(&[&bolt, &bolt]).is_err());
    let motion = Motion::new(mm(0.), mm(5.))
        .unwrap()
        .with_part(&bolt, &[Pushed::along(Direction::Z)])
        .unwrap()
        .with_part(&plate, &[])
        .unwrap();
    let play = PartPlay::along(&bolt, Direction::Z, Reach::Free).unwrap();
    assert_eq!(
        motion.play_at(mm(6.), play.clone()).unwrap_err().code,
        FaultCode::OutOfRange
    );
    let rule = motion.play_at(mm(1.), play).unwrap();
    let parts = [plate, bolt, lid];
    assert!(
        matches!(Design::new(&Printer::unmeasured(), parts.to_vec(), vec![], vec![rule]), Err(e) if e.code == FaultCode::UnknownPart)
    );
    let model = Design::new(
        &Printer::unmeasured(),
        parts.to_vec(),
        vec![fit],
        vec![order.into()],
    )
    .unwrap();
    let found = answers(model, Subject::AssemblyOrder);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].verdict, Verdict::NotClear);
}

#[test]
fn a_press_fit_holds_only_at_its_modeled_relative_pose() {
    let hub = part("hub", [10., 10., 10.], Point3::ORIGIN);
    let pin = part("pin", [10., 10., 10.], point(9.95, 0., 0.));
    let fit = PartFit::press_by(&hub, &pin, mm(0.05)).unwrap();
    let motion = Motion::new(mm(0.), mm(40.))
        .unwrap()
        .with_part(&pin, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_part(&hub, &[])
        .unwrap()
        .with_touching("pin", "hub", mm(0.1))
        .unwrap();
    let lock = PartPlay::along(&pin, Direction::Z, Reach::Locked(mm(0.1))).unwrap();
    let release = PartPlay::along(&pin, Direction::Z, Reach::Free).unwrap();
    let rules = vec![
        motion.play_at(mm(0.), lock.clone()).unwrap(),
        motion.play_at(mm(40.), lock).unwrap(),
        motion.play_at(mm(40.), release).unwrap(),
    ];
    let scene = Design::new(&Printer::unmeasured(), vec![hub, pin], vec![fit], rules).unwrap();
    let found = answers(scene, Subject::Play);
    assert_eq!(found.len(), 5);
    let mut counts = [0; 3];
    for answer in found {
        let Some(Detail::DrivenPlay {
            at,
            limit,
            way: PlayWay::Along(axis),
            without,
        }) = &answer.detail
        else {
            panic!("missing driven play detail in {answer}");
        };
        assert!(without.is_empty());
        assert!(*axis == Direction::Z || *axis == -Direction::Z);
        if *at == mm(0.).into() {
            assert_eq!(answer.verdict, Verdict::Holds(Basis::Proof), "{answer}");
            assert_eq!(answer.measured, Some(mm(0.).into()));
            counts[0] += 1;
        } else {
            assert_eq!(*at, mm(40.).into());
            assert!(answer.text.contains("free"), "{answer}");
            if *limit == PlayLimit::Free {
                assert_eq!(answer.verdict, Verdict::Holds(Basis::Bounded));
                counts[1] += 1;
            } else {
                assert_eq!(*limit, PlayLimit::AtMost);
                assert_eq!(answer.verdict, Verdict::Fails(Basis::Bounded));
                counts[2] += 1;
            }
        }
    }
    assert_eq!(counts, [2, 1, 2]);
}

#[test]
fn distinct_marks_share_a_station_and_the_tolerance_includes_its_boundary() {
    let slide = part("slide", [10., 10., 10.], Point3::ORIGIN);
    let rail = part("rail", [60., 10., 2.], point(0., 0., -8.));
    let motion = Motion::new(mm(0.), mm(30.))
        .unwrap()
        .with_part(&slide, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_part(&rail, &[])
        .unwrap();
    let index = |at, mark, target, limit| {
        motion
            .aligns_at(
                mm(at),
                &slide,
                point(mark, 0., 0.),
                point(target, 0., 0.),
                mm(limit),
            )
            .unwrap()
    };
    let parts = [slide.clone(), rail.clone()];
    let first = index(20., 0., 20.1, 0.1);
    let second = index(20., 1., 21., 0.1);
    let both = answers(design(&parts, vec![first.clone(), second]), Subject::Motion);
    assert_eq!(both.len(), 2);
    assert_ne!(both[0].id(), both[1].id());
    for (mark, error) in [(0., 0.1), (1., 0.)] {
        let expected = Detail::Alignment {
            at: mm(20.).into(),
            mark: point(mark, 0., 0.),
        };
        let answer = both
            .iter()
            .find(|a| a.detail.as_ref() == Some(&expected))
            .unwrap();
        assert_eq!(answer.verdict, Verdict::Holds(Basis::Exhaustive));
        assert_eq!(answer.measured, Some(mm(error).into()));
    }
    let outside = index(20., 0., 20.101, 0.1);
    let bad = answers(design(&parts, vec![outside.clone()]), Subject::Motion);
    assert_eq!(bad[0].verdict, Verdict::Fails(Basis::Exhaustive));
    let twice = Design::new(
        &Printer::unmeasured(),
        parts.to_vec(),
        vec![],
        vec![first.clone(), outside],
    );
    assert!(matches!(twice, Err(e) if e.code == FaultCode::AskedTwice));
    let digest = |rule| design(&parts, vec![rule]).digest();
    let base = digest(first);
    for changed in [
        index(21., 0., 20.1, 0.1),
        index(20., 1., 20.1, 0.1),
        index(20., 0., 20.2, 0.1),
        index(20., 0., 20.1, 0.2),
        motion
            .aligns_at(
                mm(20.),
                &rail,
                point(0., 0., 0.),
                point(20.1, 0., 0.),
                mm(0.1),
            )
            .unwrap(),
    ] {
        assert_ne!(base, digest(changed));
    }
    let play = |at, axis, limit| {
        digest(
            motion
                .play_at(
                    mm(at),
                    PartPlay::along(&slide, axis, Reach::AtMost(mm(limit))).unwrap(),
                )
                .unwrap(),
        )
    };
    let base = play(20., Direction::X, 1.);
    assert_ne!(base, play(21., Direction::X, 1.));
    assert_ne!(base, play(20., Direction::Y, 1.));
    assert_ne!(base, play(20., Direction::X, 2.));
    let limit = Reach::AtMost(mm(1.));
    let travel = PartPlay::along(&slide, Direction::X, limit).unwrap();
    for changed in [
        travel.without(&[&rail]).unwrap(),
        PartPlay::along(&rail, Direction::X, limit).unwrap(),
        PartPlay::along(&slide, Direction::X, Reach::AtLeast(mm(1.))).unwrap(),
    ] {
        assert_ne!(base, digest(motion.play_at(mm(20.), changed).unwrap()));
    }
}

#[test]
fn the_near_lid_blocks_removal_first() {
    let parts = [
        part("base", [20., 20., 2.], Point3::ORIGIN),
        part("insert", [4., 4., 4.], point(0., 0., 4.)),
        part("near", [20., 20., 2.], point(0., 0., 15.)),
        part("far", [20., 20., 2.], point(0., 0., 35.)),
    ];
    let [_, insert, near, far] = &parts;
    let found = order(
        &parts,
        vec![down(insert), down(near), down(far)],
        &[insert, far, near],
    );
    assert_eq!(found.verdict, Verdict::Fails(Basis::Bounded), "{found}");
    assert!(found.text.contains("past near"), "{found}");
    assert_eq!(found.measured, Some(mm(8.).into()));
    assert!((found.place.unwrap().z.in_mm() - 14.).abs() < 0.001);
}

#[test]
fn the_thread_fit_does_not_allow_a_screw_through_a_cover() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let cover = part("cover", [10., 10., 2.], point(0., 0., 12.));
    let parts = [plate, bolt, cover];
    let [_, bolt, cover] = &parts;
    let blocked = order_with(&parts, vec![down(cover), step], &[bolt, cover], vec![fit]);
    assert_eq!(blocked.verdict, Verdict::Fails(Basis::Bounded), "{blocked}");
    assert!(
        blocked.text.contains("bolt goes toward -z and meets cover"),
        "{blocked}"
    );
    assert_eq!(blocked.measured, Some(mm(29.).into()));
}

fn under_roof(center: Point3) -> Answer {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let handle = block([15., 2., 2.], point(7.5, 0., 10.));
    let step = step.with_handle(&handle, degrees(90.)).unwrap();
    let roof = part("roof", [4., 4., 2.], center);
    let parts = [plate, bolt, roof];
    let [_, bolt, roof] = &parts;
    order_with(&parts, vec![down(roof), step], &[bolt, roof], vec![fit])
}

#[test]
fn the_roof_blocks_the_handle_before_the_turn() {
    let hit = under_roof(point(11., 0., 18.));
    assert_eq!(hit.verdict, Verdict::Fails(Basis::Bounded), "{hit}");
    assert!(
        hit.text.contains("roof blocks the handle approach"),
        "{hit}"
    );
    assert!((hit.place.unwrap().z.in_mm() - 17.).abs() < 0.001);
}

#[test]
fn the_roof_blocks_handle_withdrawal_after_the_turn() {
    let hit = under_roof(point(0., 11., 18.));
    assert_eq!(hit.verdict, Verdict::Fails(Basis::Bounded), "{hit}");
    assert!(
        hit.text.contains("roof blocks the handle withdrawal"),
        "{hit}"
    );
    assert!((hit.place.unwrap().z.in_mm() - 17.).abs() < 0.001);
}

#[test]
fn the_handle_must_clear_the_screw_head_itself() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let handle = block([1., 1., 2.], point(2., 0., 3.5));
    let driven = step.with_handle(&handle, degrees(90.)).unwrap();
    let parts = [plate, bolt];
    let hit = order_with(&parts, vec![driven], &[&parts[1]], vec![fit]);
    assert_eq!(hit.verdict, Verdict::Fails(Basis::Bounded), "{hit}");
    assert!(
        hit.text.contains("bolt blocks the handle approach"),
        "{hit}"
    );
}

#[test]
fn a_ledge_on_the_thread_owner_stops_the_head_but_clears_the_hex_key() {
    let (plate, bolt, install) = fastener();
    let install = install.with_rules(FastenerRules::default()).unwrap();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let seat = plate.bodies()[0].solid().clone();
    let upright = block([2., 4., 6.], point(9., 0., 5.));
    let test = |edge| {
        let ledge = block([10. - edge, 4., 2.], point((10. + edge) * 0.5, 0., 8.));
        let casting = seat.join(&upright).unwrap().join(&ledge).unwrap();
        let parts = [Part::new("plate", &casting).unwrap(), bolt.clone()];
        order_with(&parts, vec![step.clone()], &[&parts[1]], vec![fit.clone()])
    };
    let clear = test(3.);
    assert_eq!(clear.verdict, Verdict::Holds(Basis::Bounded), "{clear}");
    // the head radius is 2.75 mm. The ledge overlaps it by the same 0.25 mm as the thread
    let hit = test(2.5);
    assert_eq!(hit.verdict, Verdict::Fails(Basis::Bounded), "{hit}");
    assert!(
        hit.text.contains("bolt goes toward -z and meets plate"),
        "{hit}"
    );
    assert_eq!(hit.measured, Some(mm(9.).into()));
}

#[test]
fn a_pressed_pair_can_follow_the_drive_on_an_interpolated_path() {
    let hub = part("hub", [10., 10., 10.], Point3::ORIGIN);
    let pin = part("pin", [10., 10., 10.], point(9.95, 0., 0.));
    let fit = PartFit::press_by(&hub, &pin, mm(0.05)).unwrap();
    let m = Motion::new(mm(0.), mm(10.))
        .unwrap()
        .with_part(&hub, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_path("pin", pin.bodies()[0].solid(), |x| {
            Move::shift(Direction::X * (x * 1.0001))
        })
        .unwrap();
    let lock = PartPlay::along(&pin, Direction::Z, Reach::Locked(mm(0.1))).unwrap();
    let rules = vec![
        m.keeps_clear(mm(0.)).unwrap(),
        m.play_at(mm(10.), lock).unwrap(),
    ];
    let model = Design::new(&Printer::unmeasured(), vec![hub, pin], vec![fit], rules).unwrap();
    let verified = model
        .verify(&Exceptions::none())
        .unwrap_or_else(|e| panic!("{}", e.report));
    let found = &verified.report().answers;
    assert!(
        found
            .iter()
            .any(|a| a.subject == Subject::Motion && a.verdict == Verdict::Holds(Basis::Sampled))
    );
    let stops: Vec<_> = found
        .iter()
        .filter(|a| a.subject == Subject::Play)
        .collect();
    assert_eq!(stops.len(), 2);
    for stop in stops {
        assert_eq!(stop.verdict, Verdict::Holds(Basis::Sampled));
        assert_eq!(stop.measured, Some(mm(0.).into()));
    }
}

#[test]
fn fractional_alignment_limits_include_the_boundary() {
    let slide = part("slide", [10., 10., 10.], Point3::ORIGIN);
    let rail = part("rail", [60., 10., 2.], point(0., 0., -8.));
    let motion = Motion::new(mm(0.), mm(30.))
        .unwrap()
        .with_part(&slide, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_part(&rail, &[])
        .unwrap();
    let rules = [
        mm(2. / 3.),
        mm(25.4 / 128.),
        mm(0.1234566),
        mm(0.3) - mm(0.2),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, limit)| {
        let mark = point(0., i as f64, 0.);
        motion
            .aligns_at(mm(0.), &slide, mark, mark + Direction::X * limit, limit)
            .unwrap()
    })
    .collect();
    let found = answers(design(&[slide, rail], rules), Subject::Motion);
    assert_eq!(found.len(), 4);
    for answer in found {
        assert_eq!(
            answer.verdict,
            Verdict::Holds(Basis::Exhaustive),
            "{answer}"
        );
    }
}

#[test]
fn tool_access_reports_the_nearest_obstruction_in_either_part_order() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    for z in [14., 54.] {
        let near = part("near", [4., 4., 2.], point(6., 0., z));
        let far = part("far", [4., 4., 2.], point(6., 0., z + 15.));
        for base in [[&plate, &far, &near], [&plate, &near, &far]] {
            let order = AssemblyOrder::new(&base, vec![step.clone()]).unwrap();
            let scene = Design::new(
                &Printer::unmeasured(),
                vec![plate.clone(), bolt.clone(), near.clone(), far.clone()],
                vec![fit.clone()],
                vec![order.into()],
            )
            .unwrap();
            let found = answers(scene, Subject::AssemblyOrder);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].verdict, Verdict::Fails(Basis::Bounded));
            assert!(
                found[0].text.contains("near blocks the tool approach"),
                "{}",
                found[0]
            );
            assert!(found[0].place.unwrap().z.in_mm() <= z + 1.001);
        }
    }
}

#[test]
fn two_service_sequences_have_separate_answers_and_digests() {
    let parts = [
        part("base", [20., 20., 2.], Point3::ORIGIN),
        part("insert", [4., 4., 4.], point(0., 0., 4.)),
        part("lid", [20., 20., 2.], point(0., 0., 15.)),
    ];
    let [base, insert, lid] = &parts;
    let assembly = AssemblyOrder::new(&[base], vec![down(insert), down(lid)]).unwrap();
    let good = assembly.clone().with_removal(&[lid, insert]).unwrap();
    let trapped = assembly.with_removal(&[insert, lid]).unwrap();
    let digest = |order: &AssemblyOrder| design(&parts, vec![order.clone().into()]).digest();
    assert_ne!(digest(&good), digest(&trapped));
    let found = answers(
        design(&parts, vec![good.into(), trapped.into()]),
        Subject::AssemblyOrder,
    );
    assert_eq!(found.len(), 2);
    let answer = |suffix| {
        found
            .iter()
            .find(|a| a.id().ends_with(suffix))
            .unwrap()
            .verdict
    };
    assert_eq!(answer("/remove:lid+insert"), Verdict::Holds(Basis::Bounded));
    assert_eq!(answer("/remove:insert+lid"), Verdict::Fails(Basis::Bounded));
}

#[test]
fn tool_geometry_and_turn_change_the_order_digest() {
    let (plate, bolt, install) = fastener();
    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let digest = |step| {
        let order = AssemblyOrder::new(&[&plate], vec![step]).unwrap();
        Design::new(
            &Printer::unmeasured(),
            vec![plate.clone(), bolt.clone()],
            vec![fit.clone()],
            vec![order.into()],
        )
        .unwrap()
        .digest()
    };
    let handle = |width, turn| {
        let shape = block([width, 2., 2.], point(7.5, 0., 10.));
        digest(step.clone().with_handle(&shape, degrees(turn)).unwrap())
    };
    assert_ne!(
        digest(InsertStep::new(&bolt, -Direction::Z, mm(30.)).unwrap()),
        digest(step.clone())
    );
    assert_ne!(digest(step.clone()), handle(15., 90.));
    assert_ne!(handle(15., 90.), handle(16., 90.));
    assert_ne!(handle(15., 90.), handle(15., -90.));
}

#[test]
fn a_driven_step_refuses_the_wrong_screw_or_an_absent_stack() {
    let (plate, bolt, install) = fastener();
    let step = InsertStep::driven(&bolt, install, mm(30.)).unwrap();
    let wrong = part("bolt", [2., 2., 2.], point(0., 0., 6.));
    let wrong_parts = [plate, wrong];
    let refused = order(&wrong_parts, vec![step.clone()], &[&wrong_parts[1]]);
    assert_eq!(refused.verdict, Verdict::NotClear);
    assert!(refused.text.contains("screw differs"), "{refused}");
    let missing = [part("base", [2., 2., 2.], point(20., 0., 0.)), bolt];
    let refused = order(&missing, vec![step], &[&missing[1]]);
    assert_eq!(refused.verdict, Verdict::NotClear);
    assert!(
        refused.text.contains("plate") && refused.text.contains("absent"),
        "{refused}"
    );
}

#[test]
fn play_cannot_split_a_rigid_group_or_a_joined_pair() {
    let a = part("a", [4., 4., 4.], Point3::ORIGIN);
    let b = part("b", [4., 4., 4.], point(5., 0., 0.));
    let group = RigidGroup::of("pair", [&a, &b], []).unwrap();
    let m = Motion::new(mm(0.), mm(5.))
        .unwrap()
        .with_part(&a, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_part(&b, &[Pushed::along(Direction::X)])
        .unwrap();
    let play = PartPlay::along(&a, Direction::Z, Reach::Free).unwrap();
    let asked = m.play_at(mm(3.), play.clone()).unwrap();
    let scene = design(&[a, b], vec![asked]);
    assert_eq!(
        scene.with_rigid_group(&group).unwrap_err().code,
        FaultCode::Torn
    );
    let joined = m.with_joined("a", "b").unwrap();
    assert_eq!(
        joined.play_at(mm(3.), play).unwrap_err().code,
        FaultCode::Torn
    );
}

#[test]
fn a_driven_mark_beyond_reach_has_no_alignment_evidence() {
    let slide = part("slide", [10., 10., 10.], Point3::ORIGIN);
    let rail = part("rail", [60., 10., 2.], point(0., 0., -8.));
    let motion = Motion::new(mm(0.), mm(10.))
        .unwrap()
        .with_part(&slide, &[Pushed::along(Direction::X)])
        .unwrap()
        .with_part(&rail, &[])
        .unwrap();
    let mark = point(999_999., 0., 0.);
    let rule = motion
        .aligns_at(mm(5.), &slide, mark, mark, mm(10.))
        .unwrap();
    let found = answers(design(&[slide, rail], vec![rule]), Subject::Motion);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].verdict, Verdict::NotClear);
    assert!(found[0].text.contains("beyond reach"));
    assert!(found[0].measured.is_none());
}

#[test]
fn play_at_allows_seated_round_shaft_and_grazing_guided_path_but_rejects_deep_overlap() {
    let bore = Solid::cylinder(mm(5.), mm(12.), Point3::ORIGIN).unwrap();
    let housing = Part::new(
        "housing",
        &Solid::cylinder(mm(10.), mm(12.), Point3::ORIGIN)
            .unwrap()
            .cut(&bore)
            .unwrap(),
    )
    .unwrap();
    let shaft = Part::reference(
        "shaft",
        &Solid::cylinder(mm(5.), mm(20.), Point3::ORIGIN).unwrap(),
    )
    .unwrap();
    let seat = PartFit::seats(&shaft, &housing).unwrap();
    let spin = Motion::new(degrees(0.), degrees(90.))
        .unwrap()
        .with_part(&housing, &[])
        .unwrap()
        .with_part(
            &shaft,
            &[Follow::Turn {
                around: Direction::Z.into(),
                ratio: 1.0,
            }],
        )
        .unwrap()
        .with_touching("shaft", "housing", mm(0.02))
        .unwrap();
    let slide = PartPlay::along(&shaft, Direction::Z, Reach::Free).unwrap();
    let seated = Design::new(
        &Printer::unmeasured(),
        vec![housing, shaft],
        vec![seat],
        vec![
            spin.keeps_clear(mm(0.)).unwrap(),
            spin.play_at(degrees(37.), slide).unwrap(),
        ],
    )
    .unwrap()
    .verify(&Exceptions::none())
    .unwrap_or_else(|e| panic!("{}", e.report));
    let axial = seated
        .report()
        .answers
        .iter()
        .find(|a| a.subject == Subject::Play)
        .unwrap();
    assert_eq!(axial.verdict, Verdict::Holds(Basis::Bounded), "{axial}");

    let slider = part("slider", [4., 4., 4.], point(0., 0., 2.));
    let floor = part("floor", [20., 10., 2.], point(0., 0., -1.));
    let guided = |dip: f64, allow: f64, reach: Reach<feruscad::Length>| {
        let m = Motion::new(mm(0.), mm(10.))
            .unwrap()
            .with_path("slider", slider.bodies()[0].solid(), move |x| {
                let drop = (x.in_mm() / 5.0).clamp(0.0, 1.0) * dip;
                Move::shift(Direction::X * x - Direction::Z * mm(drop))
            })
            .unwrap()
            .with_part(&floor, &[])
            .unwrap()
            .with_touching("slider", "floor", mm(allow))
            .unwrap();
        let play = PartPlay::along(&slider, Direction::Z, reach).unwrap();
        answers(
            design(
                &[slider.clone(), floor.clone()],
                vec![m.play_at(mm(5.), play).unwrap()],
            ),
            Subject::Play,
        )
    };
    let grazing = guided(0.001, 0.02, Reach::Free);
    assert_eq!(grazing.len(), 1);
    assert_eq!(
        grazing[0].verdict,
        Verdict::Holds(Basis::Sampled),
        "{}",
        grazing[0]
    );

    // an overlap at or past play_of's 0.02 mm stop depth must not pass as a zero-travel lock
    let sunk = guided(0.05, 0.05, Reach::Locked(mm(0.5)));
    assert!(!sunk.is_empty());
    assert!(
        sunk.iter().all(|a| a.verdict == Verdict::NotClear),
        "{sunk:?}"
    );
}

#[test]
fn driven_step_rejects_exclusions_and_records_tool_and_removal_assumptions() {
    let (plate, bolt, install) = fastener();
    let excluded = install.clone().without(&[&bolt]).unwrap();
    assert_eq!(
        InsertStep::driven(&bolt, excluded, mm(30.))
            .unwrap_err()
            .code,
        FaultCode::BadOptions
    );

    let (step, fit) = InsertStep::threaded(&bolt, install, mm(30.)).unwrap();
    let seq = AssemblyOrder::new(&[&plate], vec![step])
        .unwrap()
        .with_removal(&[&bolt])
        .unwrap();
    let verified = Design::new(
        &Printer::unmeasured(),
        vec![plate, bolt],
        vec![fit],
        vec![seq.into()],
    )
    .unwrap()
    .verify(&Exceptions::none())
    .unwrap_or_else(|e| panic!("{}", e.report));
    let answer = verified
        .report()
        .answers
        .iter()
        .find(|a| a.subject == Subject::AssemblyOrder)
        .unwrap();
    assert_eq!(answer.verdict, Verdict::Holds(Basis::Bounded), "{answer}");
    assert!(
        answer
            .assumptions
            .iter()
            .any(|a| a.contains("without hands, torque or helical follow")),
        "{:?}",
        answer.assumptions
    );
    assert!(
        answer
            .assumptions
            .iter()
            .any(|a| a.contains("leaves straight out along the reverse")),
        "{:?}",
        answer.assumptions
    );
}

#[test]
fn only_a_base_reference_is_a_fixed_obstacle() {
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(12.)).unwrap();
    let bolt = Part::reference("bolt", &screw.solid().unwrap()).unwrap();
    let base = part("base", [4., 4., 4.], point(20., 0., 0.));
    let block = part("block", [6., 6., 2.], point(0., 0., -16.));
    let inserted = AssemblyOrder::new(
        &[&base],
        vec![
            down(&bolt),
            InsertStep::new(&block, -Direction::Z, mm(40.)).unwrap(),
        ],
    )
    .unwrap();
    let fixed = AssemblyOrder::new(
        &[&base, &bolt],
        vec![InsertStep::new(&block, -Direction::Z, mm(40.)).unwrap()],
    )
    .unwrap();
    let parts = [base, bolt, block];
    for (order, expected, absent) in [
        (
            fixed,
            "fixed reference obstacle bolt",
            "Put block in before",
        ),
        (
            inserted,
            "Put block in before bolt",
            "fixed reference obstacle",
        ),
    ] {
        let answer = answers(design(&parts, vec![order.into()]), Subject::AssemblyOrder)
            .pop()
            .unwrap();
        assert!(
            answer.text.contains(expected) && !answer.text.contains(absent),
            "{answer}"
        );
    }
}
