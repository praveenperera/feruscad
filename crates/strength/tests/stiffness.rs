//! How measurements bound movement, buckling and the force needed to open a clip

mod common;

use std::sync::Arc;

use common::{CROSSED, boxed, face, full, loaded, measured, plastic, stiff_plastic, told};
use feruscad_kernel::{Direction, v3};
use feruscad_strength::{
    Answer, Ask, Beyond, Endured, Gap, Known, Lasts, LineWay, Lines, Load, Measurement, Need,
    Outcome, Place, Print, Profile, Property, Pulled, Question, Safety, Service, Specimen,
    Supports, Temperature, Values, Verdict,
};
use feruscad_units::{Force, Length, Positive, Pressure, Time};

fn force(newtons: f64, toward: Direction, on: Place) -> Ask {
    Ask::Carries(vec![Load {
        force: Positive::new(Force::newtons(newtons)).unwrap(),
        toward,
        on: vec![on],
    }])
}

fn held(at: Place) -> Supports {
    Supports {
        held: vec![at],
        against: vec![],
    }
}

fn with_bars(p: &Profile, extra: impl IntoIterator<Item = Measurement>) -> Arc<Profile> {
    let mut bars = p.measurements().to_vec();
    bars.extend(extra);
    Arc::new(Profile::new("test", p.kind().clone(), bars).unwrap())
}

fn stiffness(way: Pulled, mpa: f64) -> Measurement {
    let bars = vec![Positive::new(Pressure::mpa(mpa)).unwrap(); 5];
    measured(Property::Stiffness(way, Values::Each(bars)))
}

#[test]
fn a_standing_post_bends_across_its_layers() {
    let movement = |p| {
        let part = boxed(v3(0.0, 0.0, 0.0), v3(8.0, 8.0, 40.0));
        loaded(
            part,
            vec![face(4.0, 4.0, 0.0)],
            face(4.0, 4.0, 40.0),
            Direction::X,
            20.0,
            p,
        )
        .moving_at_most(Positive::new(Length::mm(0.6)).unwrap())
        .answer()
    };
    let p = stiff_plastic(30.0, 30.0, 4000.0);
    let plain = movement(&p);
    assert_eq!(plain.verdict(), Verdict::Holds, "{}", told(&plain));
    let soft = movement(&with_bars(&p, [stiffness(Pulled::AcrossLayers, 1000.0)]));
    assert_eq!(
        soft.verdict(),
        Verdict::NotClear,
        "{} vs {}",
        told(&plain),
        told(&soft)
    );
    assert!(soft.moves().unwrap()[1].in_mm() > 1.25);
    assert!((soft.stiffness().unwrap().least() - 1000.0 / 1.5).abs() < 1e-9);
}

fn column(p: &Arc<Profile>, newtons: f64, lasts: Lasts) -> Answer {
    let part = boxed(v3(0.0, 0.0, 0.0), v3(3.0, 3.0, 60.0));
    Question::new(
        &Arc::new(part),
        force(newtons, Direction::Z.reversed(), face(1.5, 1.5, 60.0)),
        held(face(1.5, 1.5, 0.0)),
        Service::new(lasts, Temperature::ROOM),
        full(),
        p,
    )
    .unwrap()
    .with_safety(Safety::new(1.0).unwrap())
    .answer()
}

#[test]
fn a_standing_column_buckles_across_its_layers() {
    let p = stiff_plastic(30.0, 30.0, 6000.0);
    let soft = with_bars(&p, [stiffness(Pulled::AcrossLayers, 1200.0)]);
    let a = column(&soft, 5.18, Lasts::Moment);
    assert_eq!(a.verdict(), Verdict::NotSupported, "{}", told(&a));
    assert!(matches!(a.gaps(), [Gap::Model(Beyond::Buckling { times })] if *times < 1.0));
}

#[test]
fn a_creep_strength_test_does_not_rule_out_buckling() {
    let hours = |h| Positive::new(Time::minutes(60.0 * h)).unwrap();
    let held = Endured {
        stress: Positive::new(Pressure::mpa(20.0)).unwrap(),
        time: hours(9000.0),
        outcome: Outcome::Held,
    };
    let bars = [CROSSED, Pulled::AcrossLayers].map(|way| measured(Property::Endured(way, held)));
    let p = with_bars(&stiff_plastic(30.0, 30.0, 6000.0), bars);
    let lasts = Lasts::For(hours(8760.0));
    let euler = feruscad_trig::pow(std::f64::consts::PI, 2.0) * 4000.0 * 6.75 / (4.0 * 60.0 * 60.0);
    let a = column(&p, 0.30 * euler, lasts);
    assert_eq!(a.verdict(), Verdict::NotSupported, "{}", told(&a));
    assert!(
        matches!(a.gaps(), [Gap::Evidence { need: Need::StiffnessAfter(time), .. }] if *time == lasts)
    );
    assert!(a.takes().is_none());
}

#[test]
fn stiffer_hollow_bars_raise_the_stress_in_an_open_clip() {
    let open = |p: &Arc<Profile>| opened(p, Lines::Crossed, 1.4, Lasts::Moment).answer();
    let p = plastic(20.0, 20.0);
    let plain = open(&p);
    assert_eq!(plain.verdict(), Verdict::Holds);
    let mut hollow = stiffness(CROSSED, 4000.0);
    let Known::Is(Specimen::Printed(settings)) = &mut hollow.specimen else {
        unreachable!()
    };
    settings.filled_percent = Known::Is(40);
    let a = open(&with_bars(&p, [hollow]));
    assert_eq!(a.verdict(), Verdict::NotClear, "{}", told(&a));
    assert!(
        a.weakest().unwrap().stress.high() > plain.weakest().unwrap().stress.high(),
        "{} vs {}",
        told(&plain),
        told(&a)
    );
    assert!(a.stiffness().unwrap().most().unwrap() >= 6000.0);
}

#[test]
fn thin_lids_exhaust_the_initial_grid_budget() {
    let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(40.0, 20.0, 20.0)));
    let p = plastic(30.0, 30.0);
    // the first grid needs more than 20,000 corners, the second cannot even index one row
    for lids in [0.1, 1e-12] {
        let print = Print {
            filled: 0.2,
            lids: Positive::new(Length::mm(lids)).unwrap(),
            ..full()
        };
        let a = Question::new(
            &part,
            force(20.0, Direction::Z, face(40.0, 10.0, 10.0)),
            held(face(0.0, 10.0, 10.0)),
            Service::new(Lasts::Moment, Temperature::ROOM),
            print,
            &p,
        )
        .unwrap()
        .with_safety(Safety::new(1.0).unwrap())
        .answer();
        assert_eq!(a.verdict(), Verdict::NotClear, "{}", told(&a));
        assert!(a.weakest().is_none() && a.takes().is_none());
        assert_eq!(a.gaps(), &[Gap::WorkLimit]);
    }
}

#[test]
fn upright_bars_can_widen_but_cannot_establish_the_stiffness_range() {
    let service = Service::new(Lasts::Moment, Temperature::ROOM);
    let base = plastic(20.0, 20.0);
    let upright = stiffness(Pulled::AcrossLayers, 4000.0);
    let only = Profile::new("test", base.kind().clone(), vec![upright.clone()]).unwrap();
    let lines = full().lines;
    assert!(matches!(
        only.stiffness(lines, &service),
        Err(Gap::Evidence {
            need: Need::Stiffness,
            ..
        })
    ));
    let both = with_bars(&base, [upright.clone()]);
    let bounds = both.stiffness(lines, &service).unwrap();
    assert!(bounds.most().is_some_and(|most| most >= 6000.0));
    assert!(bounds.evidence().contains(&upright));
    let unknown = measured(Property::Stiffness(
        Pulled::AcrossLayers,
        Values::Unnamed(Positive::new(Pressure::mpa(5000.0)).unwrap()),
    ));
    let unbounded = with_bars(&base, [unknown.clone()])
        .stiffness(lines, &service)
        .unwrap();
    assert_eq!(unbounded.most(), None);
    assert!(unbounded.evidence().contains(&unknown));
}

#[test]
fn compression_increases_sideways_movement() {
    let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(3.0, 3.0, 60.0)));
    let p = stiff_plastic(30.0, 30.0, 6000.0);
    let load = |newtons, toward| Load {
        force: Positive::new(Force::newtons(newtons)).unwrap(),
        toward,
        on: vec![face(1.5, 1.5, 60.0)],
    };
    // tip deflection of a fixed beam-column under a side force and axial compression
    for (safety, axial, limit, beam) in [(2.0, 2.7, 0.86, 0.935), (1.0, 5.3, 0.92, 1.117)] {
        let ask = Ask::Carries(vec![
            load(axial, Direction::Z.reversed()),
            load(0.3, Direction::X),
        ]);
        let a = Question::new(
            &part,
            ask,
            held(face(1.5, 1.5, 0.0)),
            Service::new(Lasts::Moment, Temperature::ROOM),
            full(),
            &p,
        )
        .unwrap()
        .with_safety(Safety::new(safety).unwrap())
        .moving_at_most(Positive::new(Length::mm(limit)).unwrap())
        .answer();
        assert_eq!(a.verdict(), Verdict::NotClear, "{}", told(&a));
        assert!(a.moves().unwrap()[1].in_mm() >= beam, "{}", told(&a));
    }
}

fn opened(p: &Arc<Profile>, lines: Lines, by: f64, lasts: Lasts) -> Question {
    let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(40.0, 8.0, 3.0)));
    let ask = Ask::Opens {
        by: Positive::new(Length::mm(by)).unwrap(),
        toward: Direction::Z,
        at: face(40.0, 4.0, 1.5),
        against: None,
    };
    Question::new(
        &part,
        ask,
        held(face(0.0, 4.0, 1.5)),
        Service::new(lasts, Temperature::ROOM),
        Print { lines, ..full() },
        p,
    )
    .unwrap()
    .with_safety(Safety::new(1.0).unwrap())
}

#[test]
fn crossed_bars_cannot_bound_a_one_way_clip() {
    let p = with_bars(
        &stiff_plastic(30.0, 30.0, 3500.0),
        [stiffness(Pulled::AcrossLayers, 2500.0)],
    );
    let along = Pulled::InLayers(Known::Is(LineWay::Along));
    let open = |p: &Arc<Profile>| opened(p, Lines::OneWay, 0.8, Lasts::Moment).answer();
    let a = open(&p);
    let stiffer = open(&with_bars(&p, [stiffness(along.clone(), 10000.0)]));
    assert_eq!(a.stiffness().unwrap().most(), None);
    assert_eq!(a.verdict(), Verdict::NotSupported, "{}", told(&a));
    assert!(matches!(
        a.gaps(),
        [Gap::Evidence {
            need: Need::StiffestPossible,
            ..
        }]
    ));
    assert_eq!(stiffer.verdict(), Verdict::NotClear, "{}", told(&stiffer));
    let raised = open(&with_bars(&p, [stiffness(along, 3000.0)]));
    assert!(raised.stiffness().unwrap().most().unwrap() >= 5250.0);
}

fn for_an_hour() -> (Arc<Profile>, Lasts) {
    let time = Positive::new(Time::minutes(60.0)).unwrap();
    let held = Endured {
        stress: Positive::new(Pressure::mpa(20.0)).unwrap(),
        time,
        outcome: Outcome::Held,
    };
    let bars = [CROSSED, Pulled::AcrossLayers].map(|way| measured(Property::Endured(way, held)));
    (with_bars(&plastic(30.0, 30.0), bars), Lasts::For(time))
}

#[test]
fn a_fixed_opening_needs_no_later_stiffness() {
    let (p, lasts) = for_an_hour();
    let a = opened(&p, Lines::Crossed, 0.3, lasts)
        .moving_at_most(Positive::new(Length::mm(5.0)).unwrap())
        .answer();
    assert_eq!(a.verdict(), Verdict::Holds, "{}", told(&a));
    assert!(a.gaps().is_empty());
}

#[test]
fn a_sustained_force_needs_later_stiffness_even_on_a_block() {
    let (p, lasts) = for_an_hour();
    let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(8.0, 8.0, 8.0)));
    let a = Question::new(
        &part,
        force(20.0, Direction::X, face(8.0, 4.0, 4.0)),
        held(face(0.0, 4.0, 4.0)),
        Service::new(lasts, Temperature::ROOM),
        full(),
        &p,
    )
    .unwrap()
    .answer();
    assert_eq!(a.verdict(), Verdict::NotSupported, "{}", told(&a));
    assert!(
        matches!(a.gaps(), [Gap::Evidence { need: Need::StiffnessAfter(t), .. }] if *t == lasts)
    );
    assert!(a.takes().is_none());
}

#[test]
fn ordinary_hollow_parts_get_a_range() {
    let cases = [
        (150.0, 20.0, 20.0, 0.8, 1.0),
        (200.0, 20.0, 20.0, 0.8, 1.0),
        (80.0, 40.0, 30.0, 1.2, 20.0),
        (100.0, 60.0, 40.0, 1.2, 20.0),
    ];
    for (x, y, z, lids, load) in cases {
        let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(x, y, z)));
        let print = Print {
            filled: 0.2,
            lids: Positive::new(Length::mm(lids)).unwrap(),
            line_width: Positive::new(Length::mm(0.45)).unwrap(),
            ..full()
        };
        let a = Question::new(
            &part,
            force(load, Direction::Z, face(x, y / 2.0, z / 2.0)),
            held(face(0.0, y / 2.0, z / 2.0)),
            Service::new(Lasts::Moment, Temperature::ROOM),
            print,
            &plastic(30.0, 30.0),
        )
        .unwrap()
        .with_safety(Safety::new(1.0).unwrap())
        .answer();
        assert_eq!(a.verdict(), Verdict::Holds, "{x} mm {}", told(&a));
        assert!(
            a.moves().is_some() && a.weakest().is_some() && a.gaps().is_empty(),
            "{}",
            told(&a)
        );
    }
}
