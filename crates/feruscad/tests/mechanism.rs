//! Physical faults in a cycle and in assembly and service sequences

use feruscad::motion_certificate::{Options, Outcome, Unsupported};
use feruscad::{
    Answer, Assembly, AssemblyOrder, Basis, Design, Direction, DriveTool, Exceptions, Fastener,
    FastenerInstall, FastenerKind, FastenerRules, FaultCode, Follow, InsertStep, Medium,
    MetricSize, Motion, Move, Part, PartPlay, Point3, Printer, Pushed, Reach, Requirement, Solid,
    Subject, Verdict, degrees, mm,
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
        .find(|a| a.id() == "motion:wheel/at-180deg/index")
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
    let order = AssemblyOrder::new(&[&parts[0]], steps)
        .unwrap()
        .with_removal(removal)
        .unwrap();
    let mut found = answers(design(parts, vec![order.into()]), Subject::AssemblyOrder);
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

fn fastener() -> (Part, Part, InsertStep) {
    let hole = Solid::cylinder(mm(1.8), mm(14.), point(0., 0., -13.)).unwrap();
    let plate = block([30., 30., 12.], point(0., 0., -6.))
        .cut(&hole)
        .unwrap();
    let plate = Part::new("plate", &plate).unwrap();
    let screw = Fastener::new(FastenerKind::SocketHeadCap, MetricSize::M3, mm(10.)).unwrap();
    let install = FastenerInstall::new(
        screw,
        Point3::ORIGIN,
        -Direction::Z,
        &plate,
        &plate,
        Medium::Metal,
    )
    .unwrap()
    .with_rules(FastenerRules {
        tool: Some(DriveTool::Round(mm(12.))),
        ..FastenerRules::default()
    })
    .unwrap();
    let bolt = Part::reference("bolt", &install.solid().unwrap()).unwrap();
    let step = InsertStep::driven(&bolt, install, mm(30.)).unwrap();
    (plate, bolt, step)
}

#[test]
fn the_cover_clears_the_screw_but_blocks_the_driver() {
    let (plate, bolt, step) = fastener();
    let cover = part("cover", [8., 10., 2.], point(8., 0., 14.));
    let parts = [plate, bolt, cover];
    let [_, bolt, cover] = &parts;
    let clear = order(&parts, vec![step.clone(), down(cover)], &[cover, bolt]);
    assert_eq!(clear.verdict, Verdict::Holds(Basis::Bounded), "{clear}");
    assert!(clear.text.contains("Tool approach clear for bolt"));
    for (steps, phase) in [
        (vec![down(cover), step.clone()], "step 2"),
        (vec![step, down(cover)], "removal step 1"),
    ] {
        let blocked = order(&parts, steps, &[bolt, cover]);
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
    let (plate, bolt, step) = fastener();
    let post = part("post", [4., 4., 10.], point(8., 8., 10.));
    let handle = block([15., 2., 2.], point(7.5, 0., 10.));
    let parts = [plate, bolt, post];
    let [_, bolt, post] = &parts;
    let test = |turn| {
        let driven = step.clone().with_handle(&handle, degrees(turn)).unwrap();
        order(&parts, vec![down(post), driven], &[bolt, post])
    };
    let good = test(-90.);
    assert_eq!(good.verdict, Verdict::Holds(Basis::Bounded), "{good}");
    let blocked = test(90.);
    assert_eq!(blocked.verdict, Verdict::Fails(Basis::Bounded), "{blocked}");
    assert!(blocked.text.contains("post blocks the handle swing"));
}

#[test]
fn incomplete_obstacle_sets_and_invalid_positions_cannot_pass() {
    let (plate, bolt, step) = fastener();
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
    let found = answers(design(&parts, vec![order.into()]), Subject::AssemblyOrder);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].verdict, Verdict::NotClear);
}
