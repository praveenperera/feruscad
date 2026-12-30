//! Writes compression springs as native coils and opens the files again, without Fusion
#![cfg(feature = "fusion")]

use feruscad_exchange::{
    Exchange,
    FusionEditability::{CheckedFixedSolid, EditableHistory},
    FusionExport, Inputs, Limits, Outcome, Policy, Selection, Target, Transfer, write_fusion,
};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, Check, FirstFeature, FirstWork, Formula, HistoryMode, Key, Limit,
    ModelError, ModelParts, Operand, Parameters, ParametricModel, PlannedFeature, PlannedLoop,
    PlannedMechanical, PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule,
    PlannedSketch, PlannedTransform, Purpose, Status, StepOrigin, Work,
};
use feruscad_files::{FileUnit, read_stl};
use feruscad_kernel::{Mesh, Solid, v2};

/// The height that the closed and ground ends add to the pitches, in thicknesses of the wire
const ENDS: f64 = 1.9;
/// The turns that these ends take from those with a pitch
const RAMPS: f64 = 0.5;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

/// The wire, the width between its middles, the turns and the pitch
type Sizes = [Formula; 4];

fn spring([wire, across, turns, pitch]: Sizes) -> FirstFeature {
    FirstFeature {
        name: key("coil"),
        work: FirstWork::Mechanical(PlannedMechanical::Spring {
            on: PlannedPlane::xy(),
            wire_diameter: wire,
            coil_diameter: across,
            turns,
            pitch,
        }),
    }
}

/// The pitch that gives a spring the height `length`
fn pitch() -> Formula {
    (of("length") - Formula::number(ENDS) * of("wire")) / (of("turns") - Formula::number(RAMPS))
}

/// A spring that is as tall as an input says
fn sized() -> Sizes {
    [of("wire"), of("coil"), of("turns"), pitch()]
}

fn model(
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    own: &[(&str, Formula)],
) -> ParametricModel {
    planned(first, then, own).unwrap()
}

fn planned(
    first: FirstFeature,
    then: Vec<PlannedFeature>,
    own: &[(&str, Formula)],
) -> Result<ParametricModel, ModelError> {
    let mut parameters = vec![
        (key("wire"), mm(1.)),
        (key("coil"), mm(9.)),
        (key("turns"), Formula::number(4.)),
        (key("stroke"), mm(4.)),
        (key("length"), mm(14.) + of("stroke")),
    ];
    for (name, value) in own {
        parameters.retain(|(other, _)| *other != key(name));
        parameters.push((key(name), value.clone()));
    }
    let parts = ModelParts {
        parameters: Parameters::new(parameters).unwrap(),
        parts: vec![PlannedPart::single(key("part"), first, then)],
        requirements: vec![PlannedRequirement {
            name: key("clearance"),
            purpose: Purpose::Functional,
            reason: "The turns must not touch".into(),
            check: Check::Formula {
                left: pitch(),
                limit: Limit::AtLeast,
                right: Formula::number(1.1) * of("wire"),
            },
        }],
        ..Default::default()
    };
    ParametricModel::new(key("design"), parts)
}

fn moved(name: &str, by: PlannedTransform) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Move(by),
        origin: StepOrigin::Authored,
    }
}

/// A round cut through the coil
fn cut() -> PlannedFeature {
    let sketch = PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(4.5, 0.),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(4.5),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(2.),
        },
        vec![],
    );
    let tool = Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: sketch.unwrap(),
        height: mm(9.),
    };
    PlannedFeature {
        name: key("cut"),
        work: Work::Boolean {
            op: Boolean::Cut,
            tool,
        },
        origin: StepOrigin::Authored,
    }
}

fn save(label: &str, export: &FusionExport) {
    if let Some(dir) = std::env::var_os("FUSION_SAMPLES") {
        let path = std::path::Path::new(&dir).join(format!("{label}.f3d"));
        std::fs::write(path, &export.bytes).unwrap();
    }
}

fn strict(model: &ParametricModel) -> FusionExport {
    let built = model.rebuild().unwrap();
    let out = write_fusion(&built, &key("part"), HistoryMode::Strict);
    out.unwrap_or_else(|why| panic!("{why:?}"))
}

/// Why a spring is refused, by the source or by the writer
fn refused(sizes: Sizes) -> String {
    let own = match planned(spring(sizes), vec![], &[]) {
        Ok(own) => own,
        Err(why) => return why.to_string(),
    };
    let built = match own.rebuild() {
        Ok(built) => built,
        Err(why) => return why.to_string(),
    };
    match write_fusion(&built, &key("part"), HistoryMode::Strict) {
        Ok(_) => panic!("the spring was written"),
        Err(why) => format!("{why:?}"),
    }
}

fn source(model: &ParametricModel) -> Solid {
    let built = model.rebuild().unwrap();
    Solid::clone(&built.parts()[0].single_body().unwrap().solid)
}

/// What the independent reader finds in a file
struct Opened {
    /// The operation of each step
    steps: Vec<String>,
    /// The names of all sizes
    sizes: Vec<String>,
    /// Its bodies as facets
    solid: Mesh,
}

impl Opened {
    fn new(out: &FusionExport) -> Self {
        let input = Inputs::new("part.f3d", &out.bytes);
        let session = Exchange::open(input, Limits::default()).unwrap();
        let history = session.inspect().fusion_history.as_ref().unwrap();
        let steps = history.features.iter();
        let steps = steps.map(|own| format!("{:?}", own.operation)).collect();
        let sizes = history.parameters.iter();
        let sizes = sizes.filter_map(|own| own.name.clone()).collect();
        let whole = session.select(Selection::Whole).unwrap();
        let plan = session.plan(whole, Target::StlBinary, Policy::default());
        let mut mesh = vec![];
        plan.unwrap().execute(&mut mesh, |_| {}).unwrap();
        let solid = read_stl(&mesh, FileUnit::Millimeter).unwrap();
        Self {
            steps,
            sizes,
            solid,
        }
    }
}

/// Checks the file of a spring against the source, and gives its solid
fn assert_spring(label: &str, model: &ParametricModel, steps: usize) -> Opened {
    let out = strict(model);
    save(label, &out);
    assert_eq!(out.editability, EditableHistory, "{label}");
    assert!(out.native_validation.contains("0 native Fusion runs"));
    let opened = Opened::new(&out);
    let kinds = &opened.steps;
    assert_eq!(kinds.len(), steps, "{label}: {kinds:?}");
    assert!(kinds.iter().any(|own| own.contains("elical")), "{kinds:?}");
    let stated = out.transfers.iter().find(|own| own.reason == "dead_turns");
    let stated = stated.expect("the file says what it lacks");
    assert_eq!(stated.outcome, Outcome::Approximated);

    let (wanted, found) = (source(model), &opened.solid);
    let (a, b) = (wanted.bounds(), found.bounds().unwrap());
    assert!(
        a.low.distance_to(b.low) < 0.1 && a.high.distance_to(b.high) < 0.1,
        "{label}: {a:?} and {b:?}"
    );
    // the closed turns are missing, and nothing else
    let share = found.volume() / wanted.volume();
    assert!((0.6..1.0).contains(&share), "{label}: {share}");
    opened
}

#[test]
fn free_length_follows_a_motion_input() {
    let mut pitches = vec![];
    for stroke in [4., 9.] {
        let model = model(spring(sized()), vec![], &[("stroke", mm(stroke))]);
        let found = assert_spring(&format!("s1-stroke-{stroke}"), &model, 3);
        let height = found.solid.bounds().unwrap().size().z;
        assert!((height - 14. - stroke).abs() < 1e-5, "{height}");
        pitches.push((height - ENDS) / (4. - RAMPS));
        for name in ["wire", "coil", "turns", "stroke", "length"] {
            let own = &found.sizes;
            assert!(own.iter().any(|size| size == name), "{name}: {own:?}");
        }
    }
    assert!(pitches[1] > pitches[0] + 1., "{pitches:?}");
}

#[test]
fn a_spring_lies_down_and_moves() {
    let turn = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(90.),
    };
    let fixed = PlannedTransform::Translate([mm(3.), mm(20.), mm(5.)]);
    let along = PlannedTransform::Translate([mm(3.), of("stroke"), mm(5.)]);
    // a sketch, an extrusion, a coil and two motions. A way that a size drives puts the coil on a plane
    // with a sketch of its own
    for (label, by, y, steps) in [("s2-fixed", fixed, 20., 5), ("s2-driven", along, 4., 6)] {
        let then = vec![moved("lie", turn.clone()), moved("go", by)];
        let model = model(spring(sized()), then, &[]);
        let found = assert_spring(label, &model, steps);
        let bounds = found.solid.bounds().unwrap();
        assert!((bounds.size().y - 18.).abs() < 1e-5, "{label}: {bounds:?}");
        assert!((bounds.high.y - y).abs() < 1e-5, "{label}: {bounds:?}");
    }
}

#[test]
fn the_width_of_the_coil_can_be_a_formula() {
    let across = of("outer") - of("wire");
    let [wire, _, turns, pitch] = sized();
    let model = model(
        spring([wire, across, turns, pitch]),
        vec![],
        &[("outer", mm(12.))],
    );
    let found = assert_spring("s3", &model, 3);
    let size = found.solid.bounds().unwrap().size();
    assert!(
        (size.x - 12.).abs() < 0.1 && (size.y - 12.).abs() < 0.1,
        "{size:?}"
    );
}

#[test]
fn a_spring_near_coil_bind_keeps_its_requirement_out_of_the_file() {
    // 4 turns with 1.05 mm of pitch for a wire of 1 mm, less than the requirement asks for
    let tall = ENDS + (4. - RAMPS) * 1.05;
    let model = model(spring(sized()), vec![], &[("length", mm(tall))]);
    let built = model.rebuild().unwrap();
    let status = built.model().status(&key("clearance"));
    assert!(matches!(status, Ok(Status::Failed { .. })), "{status:?}");
    let found = assert_spring("s4", &model, 3);
    assert!((found.solid.bounds().unwrap().size().z - tall).abs() < 1e-5);
    let out = strict(&model);
    let evidence = out.transfers.iter().find(|own| own.item == "clearance");
    assert_eq!(evidence.unwrap().outcome, Outcome::Invalidated);
}

#[test]
fn sizes_without_a_spring_are_refused() {
    let [wire, coil, turns, pitch] = sized();
    let number = Formula::number;
    let cases = [
        (
            "are 0.6 mm apart",
            [wire.clone(), coil.clone(), turns.clone(), mm(0.6)],
        ),
        ("turns", [wire.clone(), coil.clone(), number(0.), mm(3.)]),
        (
            "coil_diameter",
            [wire, mm(0.), turns.clone(), pitch.clone()],
        ),
        ("wire_diameter", [mm(-1.), coil, turns, mm(3.)]),
    ];
    for (words, sizes) in cases {
        let why = refused(sizes);
        assert!(why.contains(words), "{words}: {why}");
    }
}

#[test]
fn other_steps_after_a_spring_are_refused() {
    let model = model(spring(sized()), vec![cut()], &[]);
    let built = model.rebuild().unwrap();
    let why = write_fusion(&built, &key("part"), HistoryMode::Strict).unwrap_err();
    let why = format!("{why:?}");
    assert!(why.contains("only motions can follow a spring"), "{why}");
}

/// A way across the axis that follows a size, which a coil cannot do
fn aside() -> PlannedFeature {
    moved(
        "aside",
        PlannedTransform::Translate([of("stroke"), mm(0.), mm(0.)]),
    )
}

#[test]
fn a_fixed_spring_keeps_its_smooth_wire() {
    let model = model(spring(sized()), vec![aside()], &[]);
    let built = model.rebuild().unwrap();
    let why = write_fusion(&built, &key("part"), HistoryMode::Strict).unwrap_err();
    let why = format!("{why:?}");
    assert!(why.contains("sideways"), "{why}");

    let out = write_fusion(&built, &key("part"), HistoryMode::AllowFixed).unwrap();
    save("o6-fixed", &out);
    assert_eq!(out.editability, CheckedFixedSolid);
    // the writer compared the surfaces of the file with those of the source
    let is_exact = |own: &Transfer| own.reason == "exact_fixed_body" || own.property == "solid";
    assert!(out.transfers.iter().any(is_exact), "{:?}", out.transfers);
    let (wanted, found) = (source(&model), Opened::new(&out).solid);
    assert!((found.volume() / wanted.volume() - 1.).abs() < 0.005);
    let (a, b) = (wanted.bounds(), found.bounds().unwrap());
    assert!(a.low.distance_to(b.low) < 0.04 && a.high.distance_to(b.high) < 0.04);
}
