//! Worms and their wheels, rebuilt from the shared model after an edit and compared with a fresh run
//! of the same source.
use feruscad::Printer;
use feruscad_files::parametric::{
    Formula, Key, ParametricModel, PlannedUndercut, PlannedWorm, SolidOp, WormMember,
    solid_op::{GearHand, ToothPlane},
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, lower, part_key},
    source::Source,
};

const INPUTS: &str = "/// Module
input size: Length = 2mm in 1mm..=3mm
/// Teeth of the wheel
input teeth: Int = 24 in 18..=40
/// Threads of the worm
input starts: Int = 2 in 1..=4
/// Play
input play: Length = 0.2mm in 0mm..=0.4mm
/// Pressure angle
input press: Angle = 25deg in 14.5deg..=30deg
/// Room below the teeth
input room: Number = 0.3 in 0.1..=0.4
/// Shaft
input shaft: Length = 5mm in 3mm..=8mm
";

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

/// The wheel, the worm as it is made, and the worm where it turns the wheel
fn source(options: &str) -> Source {
    Source::new(
        "worm.fcad",
        format!(
            "//! Worm drive\n{INPUTS}fn build() -> Result<Design> {{
    let pair = worm_gears(wheel_teeth: teeth, module: size, backlash: play, worm_diameter: 10 * size, worm_length: 32mm, wheel_thickness: 10mm{options})?.drive()
    design(parts: [
        part(\"wheel\", pair.first())?,
        part(\"worm\", pair.second())?,
        part(\"meshed\", pair.second().moved(pair.place())?)?,
    ])
}}"
        ),
    )
}

fn same_as_fresh(source: &Source, model: &ParametricModel, edits: &[(&str, Formula)]) {
    let model = edits.iter().fold(model.clone(), |model, (name, amount)| {
        model.with_parameter(&key(name), amount.clone()).unwrap()
    });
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
    let BuildOutcome::Design(design) = run.take_result() else {
        panic!("{sizes:?}")
    };
    let rebuilt = model.rebuild().unwrap();
    assert_eq!((rebuilt.parts().len(), design.parts().len()), (3, 3));
    for part in design.parts() {
        let own = rebuilt.part(&key(part.name().as_str())).unwrap();
        let bodies = part.bodies();
        let fresh = bodies[0].solid().kernel();
        assert!(fresh.volume() > 100.);
        let own = own.single_body().unwrap();
        assert!(own.matches_solid(fresh), "{sizes:?} {}", part.name());
    }
}

/// Follows each edit alone and all of them together, and returns the sizes behind the three solids
fn follows(options: &str, edits: &[(&str, Formula)]) -> PlannedWorm {
    let source = source(options);
    let model = match lower(&source, key("model")).unwrap() {
        Capture::Complete(model) => model,
        Capture::Partial(own) => panic!("{:#?}", own.omissions()),
    };
    same_as_fresh(&source, &model, &[]);
    for edit in edits {
        same_as_fresh(&source, &model, std::slice::from_ref(edit));
    }
    same_as_fresh(&source, &model, edits);
    let own: Vec<_> = model
        .parts()
        .iter()
        .map(|part| match &part.first_recipe().unwrap().first {
            SolidOp::Worm { spec, member } => (&**spec, *member),
            other => panic!("{other:?}"),
        })
        .collect();
    let [(spec, wheel), (second, worm), (third, meshed)] = own[..] else {
        unreachable!()
    };
    assert_eq!(
        [wheel, worm, meshed],
        [WormMember::Wheel, WormMember::Worm, WormMember::MeshedWorm]
    );
    assert_eq!([second, third], [spec, spec]);
    spec.clone()
}

fn input(name: &str) -> Formula {
    Formula::parameter(key(name))
}

#[test]
fn a_plain_worm_has_the_usual_options() {
    let spec = follows(
        "",
        &[("size", Formula::mm(1.5)), ("teeth", Formula::number(30.))],
    );
    let usual = PlannedWorm::new(
        input("teeth"),
        input("size"),
        input("play"),
        [
            spec.worm_diameter.0.clone(),
            Formula::mm(32.),
            Formula::mm(10.),
        ],
    );
    assert_eq!(spec, usual);
}

#[test]
fn a_left_handed_worm_with_several_threads() {
    let spec = follows(
        ", starts, hand: .Left",
        &[("starts", Formula::number(3.)), ("play", Formula::mm(0.3))],
    );
    assert_eq!(spec.starts.0, input("starts"));
    assert_eq!(spec.hand, GearHand::Left);
}

#[test]
fn a_worm_and_a_wheel_with_holes_for_their_shafts() {
    let spec = follows(
        ", worm_bore: shaft, wheel_bore: shaft + 1mm",
        &[("shaft", Formula::mm(7.))],
    );
    assert_eq!(spec.worm_bore.unwrap().0, input("shaft"));
    assert_eq!(spec.wheel_bore.unwrap().0, input("shaft") + Formula::mm(1.));
}

#[test]
fn a_worm_with_its_own_angle_clearance_and_plane() {
    let spec = follows(
        ", pressure_angle: press, root_clearance: room, measured: .Transverse, undercut: .Allowed",
        &[
            ("press", Formula::degrees(18.)),
            ("room", Formula::number(0.2)),
        ],
    );
    assert_eq!(spec.pressure_angle.0, input("press"));
    assert_eq!(spec.clearance.0, input("room"));
    assert_eq!(spec.measured, ToothPlane::Transverse);
    assert_eq!(spec.undercut, PlannedUndercut::Allowed);
}

#[test]
fn a_wheel_that_wraps_around_its_worm() {
    let spec = follows(", throated: true", &[("size", Formula::mm(2.5))]);
    assert!(spec.throated);
}
