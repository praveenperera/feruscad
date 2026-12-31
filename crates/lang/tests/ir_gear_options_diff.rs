//! Gears and planetary trains, rebuilt from the shared model after an edit and compared with a
//! fresh evaluation of the same source.
use std::collections::BTreeSet;

use feruscad::{Point3, PointIn, Printer, mm};
use feruscad_files::parametric::{
    Check, FirstWork, Formula, Key, ParametricModel, PlannedGearKind, PlannedMechanical,
    PlannedUndercut, RebuildError,
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{lower, part_key},
    source::Source,
};

const INPUTS: &str = "/// Module
input size: Length = 2mm in 1mm..=4mm
/// Teeth
input count: Int = 24 in 6..=60
/// Play
input play: Length = 0.2mm in 0mm..=0.6mm
/// Pressure angle
input press: Angle = 25deg in 14.5deg..=30deg
/// Thickness
input h: Length = 6mm in 3mm..=20mm
";

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn source(body: &str) -> Source {
    Source::new(
        "gears.fcad",
        format!("//! Gears\n{INPUTS}fn build() -> Result<Design> {{\n{body}\n}}"),
    )
}

fn lowered(source: &Source) -> ParametricModel {
    lower(source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap_or_else(|partial| panic!("{:?}", partial.omissions()))
}

fn edited(model: &ParametricModel, edits: &[(&str, Formula)]) -> ParametricModel {
    edits.iter().fold(model.clone(), |model, (name, amount)| {
        model.with_parameter(&key(name), amount.clone()).unwrap()
    })
}

/// Compares the edited model with the source built at the same sizes
#[track_caller]
fn same_as_fresh(source: &Source, model: &ParametricModel, edits: &[(&str, Formula)]) {
    let model = edited(model, edits);
    let sizes: Vec<_> = edits
        .iter()
        .map(|(name, _)| {
            let amount = model.parameters().value(&key(name)).unwrap();
            ((*name).to_owned(), amount.to_string())
        })
        .collect();
    let mut run = capture::run(&Job {
        source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let result = run.take_result();
    let BuildOutcome::Design(design) = result else {
        panic!("{sizes:?} {result:?}")
    };
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(rebuilt.parts().len(), design.parts().len());
    for part in design.parts() {
        let name = key(part.name().as_str());
        let plan = rebuilt.part(&name).unwrap();
        let placed = rebuilt.placed().iter().find(|p| p.name == name).unwrap();
        for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
            let point = Point3::new(mm(x), mm(y), mm(z));
            let target = part
                .to_assembly_frame()
                .apply_point(PointIn::new(point))
                .point();
            assert!(
                placed.place.point(point.into()).distance_to(target.into()) < 1e-9,
                "{sizes:?} {name}"
            );
        }
        assert_eq!(plan.body_count(), part.bodies().len());
        for (body, fresh) in plan.bodies().zip(part.bodies()) {
            let (a, b) = (body.solid.as_ref(), fresh.solid().kernel());
            assert!(
                (a.volume() - b.volume()).abs() < 1e-9 * b.volume(),
                "{sizes:?} {name}: {} and {}",
                a.volume(),
                b.volume()
            );
            let (ab, bb) = (a.bounds(), b.bounds());
            assert!(
                ab.low.distance_to(bb.low) < 1e-9 && ab.high.distance_to(bb.high) < 1e-9,
                "{sizes:?} {name}: {ab:?} and {bb:?}"
            );
            assert!(body.matches_solid(b), "{sizes:?} {name}");
        }
    }
}

/// Edits every size on its own and then all of them together
fn follows_every_edit(body: &str) -> ParametricModel {
    let source = source(body);
    let model = lowered(&source);
    let edits = [
        ("size", Formula::mm(1.5)),
        ("count", Formula::number(30.)),
        ("play", Formula::mm(0.35)),
        ("press", Formula::degrees(22.)),
        ("h", Formula::mm(9.)),
    ];
    same_as_fresh(&source, &model, &[]);
    for edit in &edits {
        if model.parameters().value(&key(edit.0)).is_ok() {
            same_as_fresh(&source, &model, std::slice::from_ref(edit));
        }
    }
    same_as_fresh(&source, &model, &edits);
    model
}

fn first_gear<'a>(
    model: &'a ParametricModel,
    part: &str,
) -> &'a feruscad_files::parametric::PlannedGear {
    let part = model.parts().iter().find(|p| p.name == key(part)).unwrap();
    match &part.bodies().next().unwrap().first.work {
        FirstWork::Mechanical(PlannedMechanical::Gear(gear)) => gear,
        other => panic!("{other:?}"),
    }
}

#[test]
fn single_gears_with_play_and_pressure_angle() {
    let model = follows_every_edit(
        r#"
    let spur = gear(teeth: count, module: size, backlash: play, thickness: h, pressure_angle: press)?
    let bored = gear(teeth: count, module: size, backlash: 0.15mm, thickness: h, bore: 5mm, pressure_angle: press)?
    let ring = ring_gear(teeth: count + 30, module: size, backlash: play, thickness: h, rim: 4mm, pressure_angle: press)?
    design(parts: [
        part("spur", spur.solid())?,
        part("bored", bored.solid())?,
        part("ring", ring.solid())?,
    ])"#,
    );
    let gear = first_gear(&model, "spur");
    assert_eq!(gear.tooth.backlash, Formula::parameter(key("play")));
    assert_eq!(gear.tooth.pressure_angle, Formula::parameter(key("press")));
    assert_eq!(gear.tooth.undercut, PlannedUndercut::Refused);
    assert!(matches!(
        first_gear(&model, "ring").kind,
        PlannedGearKind::Internal { .. }
    ));
}

#[test]
fn every_other_option_of_single_gears() {
    follows_every_edit(
        r#"
    let helical = gear(teeth: count, module: size, backlash: play, thickness: h, lean: .Helical(15deg, .Right), shift: 0.1, pressure_angle: press, root_clearance: 0.3, tip_cut: 0.05)?
    let double = gear(teeth: count, module: size, backlash: play, thickness: h, lean: .Herringbone(press - 5deg, .Left), measured: .Transverse, pressure_angle: press)?
    let ring = ring_gear(teeth: count + 30, module: size, backlash: play, thickness: h, rim: 4mm, lean: .Helical(12deg, .Left), shift: 0.2, pressure_angle: press, root_clearance: 0.3)?
    design(parts: [
        part("helical", helical.solid())?,
        part("double", double.solid())?,
        part("ring", ring.solid())?,
    ])"#,
    );
}

#[test]
fn few_teeth_need_an_allowed_undercut() {
    let few = |undercut: &str| {
        source(&format!(
            r#"
    let few = gear(teeth: count, module: size, backlash: play, thickness: h{undercut})?
    design(parts: [part("few", few.solid())?])"#
        ))
    };
    let allowed = few(", undercut: .Allowed");
    let model = lowered(&allowed);
    assert_eq!(
        first_gear(&model, "few").tooth.undercut,
        PlannedUndercut::Allowed
    );
    for teeth in [9., 12., 40.] {
        same_as_fresh(&allowed, &model, &[("count", Formula::number(teeth))]);
    }
    let refused = lowered(&few(""));
    let nine = edited(&refused, &[("count", Formula::number(9.))]);
    assert!(
        matches!(nine.rebuild(), Err(RebuildError::Mechanical { why, .. }) if why.contains("9 teeth are so few"))
    );
}

#[test]
fn meshed_gears_run_at_the_edited_distance() {
    follows_every_edit(
        r#"
    let pinion = gear(teeth: 18, module: size, backlash: play, thickness: h, bore: 5mm, lean: .Helical(15deg, .Right), pressure_angle: press)?
    let wheel = pinion.mate(teeth: count, bore: 8mm)?
    let pair = pinion.mesh(wheel)?
    design(parts: [
        part("pinion", pinion.solid())?,
        part("wheel", wheel.solid().moved(pair.place)?)?,
    ])"#,
    );
}

#[test]
fn a_rack_follows_the_pressure_angle() {
    follows_every_edit(
        r#"
    let pinion = gear(teeth: count, module: size, backlash: play, thickness: h, pressure_angle: press, root_clearance: 0.3)?
    let drive = gear_drive(pinion, teeth: 10, rim: 4mm)?
    design(parts: [
        part("pinion", drive.first())?,
        part("rack", drive.second().moved(drive.place())?)?,
    ])"#,
    );
}

fn train(options: &str) -> String {
    format!(
        r#"
    let train = planetary_gears(sun_teeth: count, planet_teeth: 18, planets: 3, module: size, backlash: play, thickness: h, rim: 4mm{options})?
    let places = train.planet_places()
    let planet = train.planet().solid()
    design(parts: [
        part("sun", train.sun().solid())?,
        part("first", planet.moved(places[0])?)?,
        part("second", planet.moved(places[1])?)?,
        part("third", planet.moved(places[2])?)?,
        part("ring", train.ring().solid().moved(train.ring_place())?)?,
    ])"#
    )
}

#[test]
fn every_member_of_a_planetary_train() {
    let model = follows_every_edit(&train(", pressure_angle: press"));
    for (part, rim) in [("sun", None), ("first", None), ("ring", Some(4.))] {
        let gear = first_gear(&model, part);
        assert_eq!(gear.tooth.backlash, Formula::parameter(key("play")));
        let PlannedGearKind::Planetary { member, .. } = &gear.kind else {
            panic!("{gear:?}")
        };
        use feruscad_files::parametric::PlannedTrainMember::{Planet, Ring, Sun};
        match (part, member, rim) {
            ("sun", Sun { bore: None }, None) | ("first", Planet { bore: None }, None) => {}
            ("ring", Ring { rim }, Some(wide)) => assert_eq!(*rim, Formula::mm(wide)),
            other => panic!("{other:?}"),
        }
    }
}

fn placed_train(module: &str) -> Source {
    source(&format!(
        r#"
    let train = planetary_gears(sun_teeth: 24, planet_teeth: 18, planets: 3, module: {module}, backlash: play, thickness: h, rim: h / 2 + 1mm, pressure_angle: 25deg)?
    let places = train.planet_places()
    let planet = train.planet().solid()
    design(parts: [
        part("sun", train.sun().solid())?,
        part("first", planet, place: places[0])?,
        part("second", planet, place: places[1])?,
        part("third", planet, place: places[2])?,
        part("ring", train.ring().solid(), place: train.ring_place())?,
    ])"#
    ))
}

#[test]
fn an_assembled_train_keeps_its_places() {
    let fixed = placed_train("1.5mm");
    let model = lowered(&fixed);
    same_as_fresh(&fixed, &model, &[]);
    let edits = [("play", Formula::mm(0.3)), ("h", Formula::mm(10.))];
    same_as_fresh(&fixed, &model, &edits);

    // driven part placements now follow the module edit directly
    let driven = placed_train("size");
    let model = lowered(&driven);
    same_as_fresh(&driven, &model, &[]);
    same_as_fresh(&driven, &model, &[("size", Formula::mm(3.))]);
    same_as_fresh(
        &driven,
        &model,
        &[
            ("size", Formula::mm(2.5)),
            ("play", Formula::mm(0.3)),
            ("h", Formula::mm(10.)),
        ],
    );
}

#[test]
fn bores_and_leaning_teeth_of_a_train() {
    for options in [
        ", sun_bore: 8mm, planet_bore: h",
        ", lean: .Herringbone(press - 10deg, .Right), pressure_angle: press",
        ", lean: .Helical(12deg, .Left), measured: .Transverse, sun_bore: 8mm, tip_cut: 0.05, gives_way: .InnerFeet, undercut: .Allowed",
    ] {
        follows_every_edit(&train(options));
    }
}

#[test]
fn shifted_trains_scale_with_the_module() {
    let source = source(
        r#"
    let train = planetary_gears(sun_teeth: 12, planet_teeth: 15, planets: 3, module: size, backlash: play, thickness: h, rim: 4mm, sun_shift: 0.3, planet_shift: 0.1, pressure_angle: 25deg)?
    let places = train.planet_places()
    design(parts: [
        part("sun", train.sun().solid())?,
        part("planet", train.planet().solid().moved(places[1])?)?,
        part("ring", train.ring().solid().moved(train.ring_place())?)?,
    ])"#,
    );
    let model = lowered(&source);
    same_as_fresh(&source, &model, &[]);
    same_as_fresh(&source, &model, &[("size", Formula::mm(3.))]);
    same_as_fresh(
        &source,
        &model,
        &[("play", Formula::mm(0.4)), ("h", Formula::mm(8.))],
    );
}

#[test]
fn a_whole_train_as_one_solid() {
    follows_every_edit(
        r#"
    let train = planetary_gears(sun_teeth: count, planet_teeth: 18, planets: 3, module: size, backlash: play, thickness: h, rim: 4mm, pressure_angle: press)?
    design(parts: [part("train", train.solid()?)?])"#,
    );
}

#[test]
fn a_train_answers_its_reduction_and_distance() {
    follows_every_edit(
        r#"
    let train = planetary_gears(sun_teeth: count, planet_teeth: 18, planets: 3, module: size, backlash: play, thickness: h, rim: 4mm, pressure_angle: press)?
    let post = cylinder(radius: 2mm, height: h, at: (train.center_distance(), 0mm, 0mm))?
    let bar = box(width: 5mm * train.reduction(), depth: 5mm, height: h, center: (0mm, 0mm, 0mm))?
    design(parts: [part("post", post)?, part("bar", bar)?])"#,
    );
}

#[test]
fn an_edit_puts_only_the_checks_of_its_parts_in_doubt() {
    let source = source(
        r#"
    let train = planetary_gears(sun_teeth: count, planet_teeth: 18, planets: 3, module: 2mm, backlash: play, thickness: 6mm, rim: 4mm, pressure_angle: press)?
    let sun = part("sun", train.sun().solid())?
    let ring = part("ring", train.ring().solid().moved(train.ring_place())?)?
    let plate = part("plate", box(width: 10mm, depth: 10mm, height: h, center: (0mm, 0mm, 40mm))?)?
    let lid = part("lid", box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 80mm))?)?
    design(parts: [sun, ring, plate, lid], fits: [
        clearance(sun, ring, gap: 1mm)?,
        clearance(plate, lid, gap: 1mm)?,
    ])"#,
    );
    let model = lowered(&source);
    let fits: Vec<_> = model
        .requirements()
        .filter(|(own, _)| !matches!(own.check, Check::Formula { .. }))
        .map(|(own, _)| own.name.clone())
        .collect();
    let [gears, blocks] = fits.as_slice() else {
        panic!("two clearances: {fits:?}")
    };
    let touched = |name: &str| {
        let touched = model.affected_by(&key(name)).unwrap();
        let parts: BTreeSet<_> = touched.features.into_iter().map(|own| own.0).collect();
        let checks: Vec<_> = touched
            .requirements
            .into_iter()
            .filter(|own| fits.contains(own))
            .collect();
        (parts, checks)
    };
    for name in ["count", "play", "press"] {
        let parts = [key("sun"), key("ring")].into();
        assert_eq!(touched(name), (parts, vec![gears.clone()]), "{name}");
    }
    let parts = [key("plate")].into();
    assert_eq!(touched("h"), (parts, vec![blocks.clone()]));
}
