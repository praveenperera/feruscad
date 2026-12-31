//! Worms in project files, against drives that the kernel makes from the same numbers.
use feruscad_files::parametric::solid_op::{GearHand, ToothPlane};
use feruscad_files::parametric::terms::{Count, Number, Positive, Turn};
use feruscad_files::parametric::{
    Formula, Key, ModelParts, Parameters, ParametricModel, PlannedPart, PlannedWorm, SolidOp,
    WormMember,
};
use feruscad_kernel::{self as k, Solid};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use serde_json::{Value, json};

#[path = "project/zipped.rs"]
mod zipped;

const MEMBERS: [(&str, WormMember); 3] = [
    ("wheel", WormMember::Wheel),
    ("worm", WormMember::Worm),
    ("meshed", WormMember::MeshedWorm),
];

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

/// The sizes that a test edits
#[derive(Clone, Copy)]
struct Sizes {
    starts: usize,
    module: f64,
    pressure_angle: f64,
    clearance: f64,
    worm_bore: f64,
    wheel_bore: f64,
}

const FIRST: Sizes = Sizes {
    starts: 2,
    module: 1.5,
    pressure_angle: 17.5,
    clearance: 0.3,
    worm_bore: 5.,
    wheel_bore: 8.,
};

/// A left-handed worm with several threads, measured square to its teeth
fn drive() -> ParametricModel {
    let of = |name| Formula::of(&key(name));
    let mm = Formula::mm;
    let spec = PlannedWorm {
        starts: Count(of("starts")),
        measured: ToothPlane::Normal,
        pressure_angle: Turn(of("pressure_angle")),
        hand: GearHand::Left,
        clearance: Number(of("clearance")),
        worm_bore: Some(Positive(of("worm_bore"))),
        wheel_bore: Some(Positive(of("wheel_bore"))),
        ..PlannedWorm::new(
            Formula::number(36.),
            of("module"),
            mm(0.12),
            [mm(18.), mm(24.), mm(9.)],
        )
    };
    let part = |(name, member)| {
        let spec = Box::new(spec.clone());
        let first = SolidOp::Worm { spec, member };
        PlannedPart::from_steps(key(name), key("teeth"), first, vec![])
    };
    let sizes = [
        ("starts", Formula::number(FIRST.starts as f64)),
        ("module", mm(FIRST.module)),
        ("pressure_angle", Formula::degrees(FIRST.pressure_angle)),
        ("clearance", Formula::number(FIRST.clearance)),
        ("worm_bore", mm(FIRST.worm_bore)),
        ("wheel_bore", mm(FIRST.wheel_bore)),
    ];
    let parts = ModelParts {
        parameters: Parameters::new(sizes.map(|(name, size)| (key(name), size)).into()).unwrap(),
        parts: MEMBERS.map(part).into(),
        ..Default::default()
    };
    ParametricModel::new(key("drive"), parts).unwrap()
}

fn saved(model: ParametricModel) -> Vec<u8> {
    let file: FileName = "drive.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    });
    save_project_bytes(&project.unwrap()).unwrap().bytes
}

fn reopened(model: &ParametricModel) -> ParametricModel {
    let bytes = saved(model.clone());
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let own = opened.project.model();
    assert_eq!(own.parts(), model.parts());
    assert_eq!(own.parameters(), model.parameters());
    assert!(saved(own.clone()) == bytes);
    own.clone()
}

/// The wheel, the worm as it is made, and the worm where it turns the wheel
fn direct(sizes: Sizes) -> [Solid; 3] {
    let lengths = k::WormSizes {
        worm_diameter: 18.,
        worm_length: 24.,
        wheel_thickness: 9.,
    };
    let made = k::worm_drive(k::WormSpec {
        starts: sizes.starts,
        plane: k::ToothPlane::Normal,
        pressure_angle: sizes.pressure_angle,
        hand: k::GearHand::Left,
        clearance: sizes.clearance,
        // half of the backlash comes off each flank
        flank_thinning: 0.06,
        worm_bore: Some(sizes.worm_bore),
        wheel_bore: Some(sizes.wheel_bore),
        ..k::WormSpec::new(36, sizes.module, lengths)
    });
    let drive = made.unwrap().drive;
    let meshed = drive.second.clone().moved(drive.place.map()).unwrap();
    [drive.first, drive.second, meshed]
}

fn volumes_like_the_kernel(model: &ParametricModel, sizes: Sizes) -> [f64; 3] {
    let built = model.rebuild().unwrap();
    let wanted = direct(sizes);
    std::array::from_fn(|i| {
        let (part, wanted) = (&built.parts()[i], &wanted[i]);
        assert_eq!(part.name, key(MEMBERS[i].0));
        let own = &part.single_body().unwrap().solid;
        let off = (own.volume() - wanted.volume()).abs();
        assert!(off < 1e-7, "{}: {off} mm³", part.name);
        let (a, b) = (own.bounds(), wanted.bounds());
        assert!(a.low.distance_to(b.low) < 1e-8, "{}", part.name);
        assert!(a.high.distance_to(b.high) < 1e-8, "{}", part.name);
        own.volume()
    })
}

#[test]
fn a_reopened_worm_follows_each_size() {
    let model = reopened(&drive());
    let first = volumes_like_the_kernel(&model, FIRST);
    let [number, mm] = [Formula::number, Formula::mm];
    // the bore of one member leaves the other alone
    for (name, size, sizes, changed) in [
        (
            "starts",
            number(3.),
            Sizes { starts: 3, ..FIRST },
            [true; 3],
        ),
        (
            "module",
            mm(1.25),
            Sizes {
                module: 1.25,
                ..FIRST
            },
            [true; 3],
        ),
        (
            "pressure_angle",
            Formula::degrees(25.),
            Sizes {
                pressure_angle: 25.,
                ..FIRST
            },
            [true; 3],
        ),
        (
            "clearance",
            number(0.15),
            Sizes {
                clearance: 0.15,
                ..FIRST
            },
            [true; 3],
        ),
        (
            "worm_bore",
            mm(6.),
            Sizes {
                worm_bore: 6.,
                ..FIRST
            },
            [false, true, true],
        ),
        (
            "wheel_bore",
            mm(10.),
            Sizes {
                wheel_bore: 10.,
                ..FIRST
            },
            [true, false, false],
        ),
    ] {
        let edited = reopened(&model.with_parameter(&key(name), size).unwrap());
        let now = volumes_like_the_kernel(&edited, sizes);
        let is_changed = std::array::from_fn(|i| (now[i] - first[i]).abs() > 1e-3);
        assert_eq!(is_changed, changed, "{name}");
    }
}

#[test]
fn malformed_worms_fail_during_load() {
    let bytes = saved(drive());
    let number = |amount: f64| json!([{"value": {"amount": amount}}]);
    for (field, wrong, why) in [
        ("measured", json!("sideways"), "unknown variant `sideways`"),
        ("hand", json!("both"), "unknown variant `both`"),
        ("starts", number(1.5), "must be an integer in 1..=100"),
        ("starts", number(0.), "must be an integer in 1..=100"),
        ("module", number(1.5), "expected Length, found Number"),
        (
            "clearance",
            number(-0.1),
            "the root clearance is not below 0",
        ),
        ("pressure_angle", Value::Null, "expected a sequence"),
        (
            "worm_bore",
            json!([]),
            "a formula has a sign without what it goes with",
        ),
        ("lead", number(1.), "unknown field `lead`"),
    ] {
        let mut files = zipped::unzipped(&bytes);
        let mut json: Value = serde_json::from_slice(&files["model.json"]).unwrap();
        let spec = "/parts/1/recipes/0/steps/first/worm/spec";
        json.pointer_mut(spec).unwrap()[field] = wrong.clone();
        files.insert("model.json".into(), serde_json::to_vec(&json).unwrap());
        zipped::relist(&mut files, "model.json");
        let opened = open_project_bytes(&zipped::zipped(&files));
        let told = opened.expect_err(field).to_string();
        assert!(told.contains(why), "{field} as {wrong}: {told}");
    }
    // an angle that the parameter may have, and the worm may not
    let mut files = zipped::unzipped(&bytes);
    zipped::swap(
        &mut files,
        "model.json",
        "\"amount\": 17.5",
        "\"amount\": 90.0",
    );
    zipped::relist(&mut files, "model.json");
    let told = open_project_bytes(&zipped::zipped(&files)).unwrap_err();
    let told = told.to_string();
    assert!(told.contains("pressure angle"), "{told}");
}
