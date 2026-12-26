//! How measurements bound movement, buckling and the force needed to open a clip

mod common;

use std::sync::Arc;

use common::{CROSSED, boxed, face, full, loaded, measured, plastic, stiff_plastic, told};
use feruscad_kernel::{Direction, v3};
use feruscad_strength::{
    Answer, Ask, Beyond, Endured, Gap, Known, Lasts, Load, Measurement, Need, Outcome, Place,
    Print, Profile, Property, Pulled, Question, Safety, Service, Specimen, Supports, Temperature,
    Values, Verdict,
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
    let part = Arc::new(boxed(v3(0.0, 0.0, 0.0), v3(40.0, 8.0, 3.0)));
    let open = |p| {
        let ask = Ask::Opens {
            by: Positive::new(Length::mm(1.4)).unwrap(),
            toward: Direction::Z,
            at: face(40.0, 4.0, 1.5),
            against: None,
        };
        Question::new(
            &part,
            ask,
            held(face(0.0, 4.0, 1.5)),
            Service::new(Lasts::Moment, Temperature::ROOM),
            full(),
            p,
        )
        .unwrap()
        .with_safety(Safety::new(1.0).unwrap())
        .answer()
    };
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
fn thin_lids_exhaust_the_subdivision_budget() {
    let part = boxed(v3(0.0, 0.0, 0.0), v3(40.0, 20.0, 20.0));
    let p = plastic(30.0, 30.0);
    let print = Print {
        filled: 0.2,
        lids: Positive::new(Length::mm(0.2)).unwrap(),
        ..full()
    };
    let a = Question::new(
        &Arc::new(part),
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
