//! Worm drives through capture, edits and the project codec.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

use feruscad::{
    Design, Formula, GearHand, Name, ParametricModel, Part, Point3, Printer, Solid, ToothPlane,
    Undercut, WormGears, WormOptions, degrees, mm,
};
use feruscad_files::parametric::solid_op::{self, PlannedWorm, WormMember};
use feruscad_files::parametric::{Key, PlannedUndercut, SolidOp};
use rayon::prelude::*;

/// Three left-handed threads, with no size or choice that [`WormOptions::new`] gives
fn unusual() -> WormOptions {
    WormOptions {
        starts: 3,
        measured: ToothPlane::Transverse,
        pressure_angle: degrees(22.),
        hand: GearHand::Left,
        root_clearance: 0.2,
        worm_bore: Some(mm(5.)),
        wheel_bore: Some(mm(8.)),
        undercut: Undercut::Allowed,
        throated: true,
        ..WormOptions::new(26, mm(1.5), mm(0.15), [mm(18.), mm(24.)], mm(8.))
    }
}

fn usual() -> WormOptions {
    WormOptions::new(24, mm(2.), mm(0.2), [mm(16.), mm(30.)], mm(10.))
}

fn capture(drive: &WormGears) -> ParametricModel {
    let parts = [("wheel", &drive.drive.first), ("worm", &drive.drive.second)];
    let parts = parts.map(|(name, solid)| Part::new(name, solid).unwrap());
    let design = Design::new(&Printer::unmeasured(), parts.into(), vec![], vec![]).unwrap();
    design.to_parametric().unwrap().into_complete().unwrap()
}

#[track_caller]
fn same(model: &ParametricModel, expected: &WormGears, name: &str) {
    let built = model.rebuild().unwrap();
    let [wheel, worm] = built.parts() else {
        panic!("expected a wheel and a worm")
    };
    let drive = &expected.drive;
    assert!(wheel.matches_solid(drive.first.kernel()), "{name}: wheel");
    assert!(worm.matches_solid(drive.second.kernel()), "{name}: worm");
}

fn spec(model: &ParametricModel, part: usize) -> (&PlannedWorm, WormMember) {
    let recipe = model.parts()[part].first_recipe().unwrap();
    let SolidOp::Worm { spec, member } = &recipe.first else {
        panic!("expected a worm drive: {recipe:?}")
    };
    assert!(recipe.then.is_empty());
    (spec, *member)
}

/// The one parameter with this label, which the wheel and the worm share
#[track_caller]
fn driver(model: &ParametricModel, label: &str) -> Key {
    let ending = format!("_{label}");
    let keys = model.parameters().formulas().iter().map(|(key, _)| key);
    let found: Vec<_> = keys.filter(|key| key.as_str().ends_with(&ending)).collect();
    let [key] = found[..] else {
        panic!("{label}: {found:?}")
    };
    key.clone()
}

#[test]
fn every_argument_of_a_worm_drive_is_recorded() {
    let model = reopen(&capture(&unusual().make().unwrap()));
    let (wheel, member) = spec(&model, 0);
    assert_eq!(member, WormMember::Wheel);
    let (worm, member) = spec(&model, 1);
    assert_eq!(member, WormMember::Worm);
    assert_eq!(wheel, worm);

    let value = |f: &Formula| model.parameters().value_of(f).unwrap().value;
    assert_eq!(value(&wheel.wheel_teeth.0), 26.);
    assert_eq!(value(&wheel.starts.0), 3.);
    assert_eq!(value(&wheel.module.0), 1.5);
    assert_eq!(value(&wheel.worm_diameter.0), 18.);
    assert_eq!(value(&wheel.worm_length.0), 24.);
    assert_eq!(value(&wheel.wheel_thickness.0), 8.);
    assert_eq!(value(&wheel.pressure_angle.0), 22.);
    assert_eq!(value(&wheel.clearance.0), 0.2);
    assert_eq!(value(&wheel.backlash.0), 0.15);
    assert_eq!(value(&wheel.worm_bore.as_ref().unwrap().0), 5.);
    assert_eq!(value(&wheel.wheel_bore.as_ref().unwrap().0), 8.);
    assert_eq!(wheel.measured, solid_op::ToothPlane::Transverse);
    assert_eq!(wheel.hand, solid_op::GearHand::Left);
    assert_eq!(wheel.undercut, PlannedUndercut::Allowed);
    assert!(wheel.throated);
}

#[test]
fn an_edit_of_any_size_gives_the_drive_that_the_options_make() {
    type Set = fn(&mut WormOptions);
    let edits: [(&str, Formula, Set); 11] = [
        ("wheel_teeth", Formula::number(29.), |own| {
            own.wheel_teeth = 29
        }),
        ("starts", Formula::number(2.), |own| own.starts = 2),
        ("module", Formula::mm(1.25), |own| own.module = mm(1.25)),
        ("worm_diameter", Formula::mm(20.), |own| {
            own.worm_diameter = mm(20.)
        }),
        ("worm_length", Formula::mm(28.), |own| {
            own.worm_length = mm(28.)
        }),
        ("wheel_thickness", Formula::mm(6.), |own| {
            own.wheel_thickness = mm(6.)
        }),
        ("pressure_angle", Formula::degrees(18.), |own| {
            own.pressure_angle = degrees(18.)
        }),
        ("clearance", Formula::number(0.3), |own| {
            own.root_clearance = 0.3
        }),
        ("backlash", Formula::mm(0.25), |own| own.backlash = mm(0.25)),
        ("worm_bore", Formula::mm(6.), |own| {
            own.worm_bore = Some(mm(6.))
        }),
        ("wheel_bore", Formula::mm(10.), |own| {
            own.wheel_bore = Some(mm(10.))
        }),
    ];
    let before = unusual().make().unwrap();
    let model = reopen(&capture(&before));
    same(&model, &before, "as made");
    let [wheel, worm] = [&before.drive.first, &before.drive.second].map(|own| own.volume());
    edits.par_iter().for_each(|(label, formula, set)| {
        let mut options = unusual();
        set(&mut options);
        let fresh = options.make().unwrap();
        let change = (fresh.drive.first.volume() - wheel).in_mm3().abs()
            + (fresh.drive.second.volume() - worm).in_mm3().abs();
        assert!(change > 0.1, "{label}: the edit did nothing");
        let edited = model.with_parameter(&driver(&model, label), formula.clone());
        same(&edited.unwrap(), &fresh, label);
    });

    let mut all = unusual();
    let edited = edits[..4]
        .iter()
        .fold(model, |model, (label, formula, set)| {
            set(&mut all);
            let key = driver(&model, label);
            model.with_parameter(&key, formula.clone()).unwrap()
        });
    same(&reopen(&edited), &all.make().unwrap(), "four at once");
}

#[test]
fn a_plain_drive_keeps_its_defaults_and_refuses_impossible_sizes() {
    let made = usual().make().unwrap();
    let model = reopen(&capture(&made));
    same(&model, &made, "plain");
    let (plain, _) = spec(&model, 0);
    assert_eq!((&plain.worm_bore, &plain.wheel_bore), (&None, &None));
    assert_eq!(plain.measured, solid_op::ToothPlane::Normal);
    assert_eq!(plain.hand, solid_op::GearHand::Right);
    assert_eq!(plain.undercut, PlannedUndercut::Refused);
    assert!(!plain.throated);
    for (label, formula) in [
        ("wheel_teeth", Formula::number(24.5)),
        ("starts", Formula::number(0.)),
        ("pressure_angle", Formula::degrees(95.)),
        ("module", Formula::degrees(2.)),
        ("backlash", Formula::mm(-0.1)),
    ] {
        let key = driver(&model, label);
        assert!(model.with_parameter(&key, formula).is_err(), "{label}");
    }
}

/// The place is the one that the drive had, so the edits leave the centers where they are
#[test]
fn a_notched_wheel_and_a_worm_in_its_place_replay() {
    let notched = |bore: f64| {
        let options = WormOptions {
            wheel_bore: Some(mm(bore)),
            ..unusual()
        };
        let notch = Solid::block(
            mm(6.),
            mm(6.),
            mm(40.),
            Point3::new(mm(18.), mm(0.), mm(0.)),
        );
        let wheel = options.make().unwrap().drive.first;
        wheel.cut(&notch.unwrap()).unwrap()
    };
    let placed = |bore: f64| {
        let options = WormOptions {
            worm_bore: Some(mm(bore)),
            ..unusual()
        };
        let drive = options.make().unwrap().drive;
        drive.second.moved(drive.place).unwrap()
    };
    for (label, value, before, after) in [
        ("wheel_bore", 10., notched(8.), notched(10.)),
        ("worm_bore", 6.5, placed(5.), placed(6.5)),
    ] {
        let captured = before.to_parametric(&Name::new("piece").unwrap());
        let model = reopen(&captured.unwrap().into_complete().unwrap());
        let built = model.rebuild().unwrap();
        assert!(built.parts()[0].matches_solid(before.kernel()), "{label}");
        let key = driver(&model, label);
        let edited = model.with_parameter(&key, Formula::mm(value)).unwrap();
        let built = edited.rebuild().unwrap();
        assert!(built.parts()[0].matches_solid(after.kernel()), "{label}");
        assert!(
            (after.volume() - before.volume()).in_mm3().abs() > 1.,
            "{label}"
        );
    }
}
