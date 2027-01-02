//! Checks of assemblies in project files: round trips, edits after opening, and malformed text

#[path = "../../files/tests/checks_extra/mod.rs"]
mod fixture;
#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::{Formula, Key, ParametricModel, Status};
use feruscad_lang::parametric::{lower, part_key};
use feruscad_lang::source::Source;
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use fixture::{checks, edited, key, model};
use serde_json::{Value, json};

fn project(model: ParametricModel) -> Project {
    let file: FileName = "model.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, Vec::new())]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

/// Saves the model, opens it, and saves it once more, which has to give the same bytes
fn reopened(model: ParametricModel) -> ParametricModel {
    let project = project(model);
    let saved = save_project_bytes(&project).unwrap().bytes;
    let opened = open_project_bytes(&saved).unwrap();
    assert!(opened.report.is_clean());
    assert!(save_project_bytes(&opened.project).unwrap().bytes == saved);
    let (own, old) = (opened.project.model(), project.model());
    assert_eq!(own.parts(), old.parts());
    // a file holds no verdict that the opened model could rely on
    let is_unchecked = |(_, own): (_, &Status)| *own == Status::Unchecked;
    assert!(own.requirements().all(is_unchecked));
    let plans = |own: &ParametricModel| -> Vec<_> {
        own.requirements().map(|(own, _)| own.clone()).collect()
    };
    assert_eq!(plans(own), plans(old));
    own.clone()
}

fn verdicts(model: &ParametricModel) -> Vec<(Key, Status)> {
    let built = model.rebuild().unwrap();
    let all = built.model().requirements();
    all.map(|(own, status)| (own.name.clone(), status.clone()))
        .collect()
}

#[test]
fn every_check_survives_and_can_be_edited() {
    let own = model();
    let saved = reopened(own.clone());
    assert_eq!(verdicts(&saved), verdicts(&own));
    assert!(
        verdicts(&saved)
            .iter()
            .all(|(_, own)| *own == Status::Measured)
    );
    for (name, _, [(what, value), _]) in checks() {
        let broken = edited(&saved, what, value);
        let found = verdicts(&broken);
        assert_eq!(found, verdicts(&edited(&own, what, value)));
        let failed = |(own, status): &(Key, Status)| {
            *own == key(name) && matches!(status, Status::Failed { .. })
        };
        assert!(found.iter().any(failed), "{name} with {what} = {value}");
        // the edited model has a project of its own
        assert_eq!(verdicts(&reopened(broken)), found);
    }
}

/// An edit of a benchmark in mm, with the messages and the parts that a failed check names
type Edit = (&'static str, f64, &'static [&'static str]);

fn check_benchmark(name: &str, text: &str, edits: &[Edit]) {
    let source = Source::new(format!("{name}.fcad"), text);
    let own = lower(&source, part_key(name).unwrap()).unwrap();
    let own = own.into_complete().unwrap();
    let saved = reopened(own.clone()).rebuild().unwrap();
    let saved = saved.model();
    for (own, status) in saved.requirements() {
        assert_eq!(*status, Status::Measured, "{}", own.reason);
    }
    std::thread::scope(|scope| {
        for (what, value, reasons) in edits {
            let own = &own;
            scope.spawn(move || {
                let edit = |model: &ParametricModel| {
                    model
                        .with_parameter(&part_key(what).unwrap(), Formula::mm(*value))
                        .unwrap()
                };
                let next = edit(saved);
                let is_invalid = |(_, own): (_, &Status)| matches!(own, Status::Invalidated { .. });
                assert!(next.requirements().all(is_invalid));
                let found = verdicts(&next);
                assert_eq!(found, verdicts(&edit(own)), "{name} with {what} = {value}");
                let failed: Vec<_> = found
                    .iter()
                    .filter(|(_, own)| *own != Status::Measured)
                    .collect();
                assert_eq!(failed.is_empty(), reasons.is_empty(), "{failed:#?}");
                let told = format!("{failed:?}");
                for reason in *reasons {
                    assert!(told.contains(reason), "{reason} is not in {told}");
                }
            });
        }
    });
}

#[test]
fn wood_and_anchor_mounts_rebuild_after_opening() {
    let mount = |medium: &str, radius: &str| {
        format!(
            r#"//! A plate on a panel
let reach = 12mm
let bore = 6mm
let embed = 8mm
fn build() -> Result<Design> {{
    let s = screw(.SocketHeadCap, .M3, reach)?
    let plate = part("plate", box(width: 24mm, depth: 24mm, height: 4mm, center: (0mm, 0mm, 2mm))?
        .cut(cylinder(radius: 1.7mm, height: 6mm, at: (0mm, 0mm, -1mm))?)?)?
    let panel = reference("panel", box(width: 24mm, depth: 24mm, height: 20mm, center: (0mm, 0mm, -10mm))?
        .cut(cylinder(radius: {radius}, height: 13mm, at: (0mm, 0mm, -12mm))?)?)?
    let held = check_fastener(s, at: (0mm, 0mm, 4mm), into: -Z, under: plate, last: panel, medium: {medium})?
    design(parts: [plate, panel], requirements: [held])
}}"#
        )
    };
    check_benchmark(
        "wood",
        &mount(".Wood", "1.25mm"),
        &[("reach", 10., &[]), ("reach", 9., &["thread"])],
    );
    check_benchmark(
        "anchor",
        &mount(".Anchor(hole: bore, depth: embed)", "3mm"),
        &[
            ("embed", 7., &[]),
            ("embed", 9., &["anchor"]),
            ("bore", 5., &["anchor"]),
        ],
    );
}

#[test]
fn a_wood_thread_fit_survives_a_project_round_trip() {
    let source = Source::new(
        "wood.fcad",
        r#"//! A screw driven into wood
fn build() -> Result<Design> {
    let stock = box(width: 24mm, depth: 24mm, height: 10mm, center: (0mm, 0mm, -5mm))?
    let pilot = cylinder(radius: 1.25mm, height: 14mm, at: (0mm, 0mm, -12mm))?
    let panel = part("panel", stock.cut(pilot)?)?
    let s = screw(.SocketHeadCap, .M3, 12mm)?
    let bolt = reference("bolt", s.solid()?)?
    let drive = insert_step_threaded(bolt, s, 1mm, at: (0mm, 0mm, 0mm), into: -Z, under: panel, last: panel, medium: .Wood)?
    let order = assembly_order(base: [panel], steps: [drive])?
    design(parts: [panel, bolt], fits: [drive.thread_fit()?], requirements: [order])
}"#,
    );
    let model = lower(&source, key("wood"))
        .unwrap()
        .into_complete()
        .unwrap();
    let (_, text) = taken_apart(model.clone());
    let steps = "/check/motion/assembly/procedure/steps/0/insertion/driven/install/hold";
    assert!(
        text["requirements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row.pointer(steps) == Some(&json!("threaded_wood")))
    );
    let saved = reopened(model);
    for (name, status) in verdicts(&saved) {
        assert_eq!(status, Status::Measured, "{name:?}");
    }
}

#[test]
fn filter_wheel() {
    check_benchmark(
        "filter-wheel",
        include_str!("../../../models/benchmarks/filter-wheel.fcad"),
        &[("pocket", 3., &[]), ("index_x", 35.5, &["index_pin"])],
    );
}

#[test]
fn geared_drive_housing() {
    check_benchmark(
        "geared-drive-housing",
        include_str!("../../../models/benchmarks/geared-drive-housing.fcad"),
        &[("throw", 7., &[]), ("shaft_gap", 0.3, &["pinion"])],
    );
}

#[test]
fn gusseted_motor_bracket() {
    check_benchmark(
        "gusseted-motor-bracket",
        include_str!("../../../models/benchmarks/gusseted-motor-bracket.fcad"),
        &[("length", 72., &[]), ("stock", 5., &["bolt_0"])],
    );
}

/// The place of a check in the text of the model
fn at(model: &Value, name: &str) -> String {
    let all = model["requirements"].as_array().unwrap();
    let row = all.iter().position(|own| own["name"] == name).unwrap();
    format!("/requirements/{row}/check/motion/assembly")
}

/// The files of a project with the text of its model
fn taken_apart(model: ParametricModel) -> (zipped::Files, Value) {
    let bytes = save_project_bytes(&project(model)).unwrap().bytes;
    let files = zipped::unzipped(&bytes);
    let text = serde_json::from_slice(&files["model.json"]).unwrap();
    (files, text)
}

/// Why a project does not open with another text for its model. Empty if it opens
fn refusal(files: &zipped::Files, text: &Value) -> String {
    let mut files = files.clone();
    files.insert("model.json".into(), serde_json::to_vec(text).unwrap());
    zipped::relist(&mut files, "model.json");
    match open_project_bytes(&zipped::zipped(&files)) {
        Ok(_) => String::new(),
        Err(why) => format!("{why:?}"),
    }
}

/// Puts a value where one is, or a new field into an object
fn put(text: &mut Value, path: &str, value: Value) {
    let (parent, name) = path.rsplit_once('/').unwrap();
    let parent = text.pointer_mut(parent);
    let parent = parent.unwrap_or_else(|| panic!("no parent of {path}"));
    match parent {
        Value::Array(rows) => rows[name.parse::<usize>().unwrap()] = value,
        own => own[name] = value,
    }
}

#[test]
fn malformed_checks_do_not_open() {
    let (files, text) = taken_apart(model());
    let opens = |text: &Value| refusal(&files, text).is_empty();
    assert!(opens(&text));

    for (name, _, _) in checks() {
        let mut text = text.clone();
        let at = at(&text, name);
        let own = text.pointer_mut(&at).unwrap().as_object_mut().unwrap();
        let (_, own) = own.iter_mut().next().unwrap();
        // a list of comparisons has the fields in its rows
        let own = if own.is_array() { &mut own[0] } else { own };
        own.as_object_mut()
            .unwrap()
            .insert("extra".into(), json!(1));
        assert!(!opens(&text), "{name} with an unknown field");
    }

    let gone = json!("nowhere");
    let swaps = [
        ("seated", "/seats/between/0", gone.clone()),
        ("seated", "/seats/between/0", json!("base")),
        // both of these print
        ("seated", "/seats/between", json!(["lid", "plug"])),
        ("pressed", "/press/between", json!(["plug"])),
        ("stopped", "/play/moving", json!([])),
        ("stopped", "/play/obstacles/0", gone.clone()),
        ("stopped", "/play/limit", json!("sideways")),
        // a part that has to come free has no stop
        ("deep", "/play/limit", json!("free")),
        ("deep", "/play/deeper_than", json!("far")),
        ("glued", "/play/pressed/0/1", json!("roof")),
        ("swept", "/joined/pressed/0/0", json!("cover")),
        (
            "swept",
            "/joined/motion",
            json!({"assembly": {"seats": {"between": ["lid", "base"]}}}),
        ),
        ("screwed", "/fastener/kind", json!("wood")),
        ("screwed", "/fastener/size", json!("m7")),
        ("screwed", "/fastener/stack", json!([])),
        ("screwed", "/fastener/hold", json!("glue")),
        ("spaced", "/clearance_all/members", json!([])),
        ("spaced", "/clearance_all/members/0", gone.clone()),
        ("spaced", "/clearance_all/members/2", json!("lid")),
        ("spaced", "/clearance_all/touching/0/0", gone.clone()),
        // it is in the design, and not one of the members
        ("spaced", "/clearance_all/touching/0/0", json!("plug")),
        ("spaced", "/clearance_all/touching/0", json!(["lid", "lid"])),
        ("spaced", "/clearance_all/touching/0", json!(["lid"])),
        // the key is no part
        ("spaced", "/clearance_all/tools/0/name", json!("lid")),
        // angles are no lengths
        (
            "spaced",
            "/clearance_all/least",
            json!([{"parameter": "slack"}]),
        ),
        ("light", "/mass_at_most/part", gone),
        ("whole", "/solids", json!([])),
        ("toothed", "/mesh/measure", json!("noise")),
        ("toothed", "/mesh/limit", json!("about")),
        ("running", "/mesh_clearance/gears", json!([])),
        ("raised", "/nozzle/test/relief/face", json!("down")),
    ];
    for (name, path, value) in swaps {
        let mut text = text.clone();
        let path = at(&text, name) + path;
        let own = text
            .pointer_mut(&path)
            .unwrap_or_else(|| panic!("no {path}"));
        *own = value;
        assert!(!opens(&text), "{path}");
    }

    let mut files = files.clone();
    zipped::swap(
        &mut files,
        "model.json",
        "\"mesh_clearance\"",
        "\"mesh_distance\"",
    );
    zipped::relist(&mut files, "model.json");
    assert!(open_project_bytes(&zipped::zipped(&files)).is_err());
}

fn number(value: f64) -> Value {
    json!([{"value": {"amount": value}}])
}

fn length(value: f64) -> Value {
    json!([{"value": {"amount": value, "length": 1}}])
}

/// The body of a tool that measures, and the one that a grip is cut into
const BODIES: [(&str, &str); 2] = [
    ("whole", "/solids/0/right/difference/0/volume/tool"),
    ("grippy", "/nozzle/test/grip/blank"),
];

#[test]
fn solids_of_checks_have_whole_patterns() {
    let (files, text) = taken_apart(model());
    for (name, body) in BODIES {
        let with_count = |count: Value| {
            let mut text = text.clone();
            let step = [length(0.), length(0.), length(0.)];
            let layout = json!({"linear": {"count": count, "step": step, "centered": false}});
            let work = json!({"pattern": {"layout": layout, "op": "body"}});
            let step = json!({"name": "copies", "origin": "authored", "work": work});
            let then = at(&text, name) + body + "/then";
            put(&mut text, &then, json!([step]));
            refusal(&files, &text)
        };
        assert_eq!(with_count(number(1.)), "", "{name}");
        for count in [0., -1., 2.5, 1e9] {
            let told = with_count(number(count));
            assert!(!told.is_empty(), "{name} with {count} copies");
        }
        assert!(!with_count(length(2.)).is_empty(), "{name}");
    }
}

#[test]
fn solids_of_checks_are_not_imported() {
    let (files, text) = taken_apart(model());
    for (name, body) in BODIES {
        let mut text = text.clone();
        let work = format!("{}{body}/first/work", at(&text, name));
        let digest = feruscad_project::Digest::of(b"").to_string();
        put(
            &mut text,
            &work,
            json!({"imported": {"sha256": digest, "reader": "mesh"}}),
        );
        let told = refusal(&files, &text);
        assert!(told.contains("NoSolid"), "{name}: {told}");
    }
}

#[test]
fn gears_and_drawings_of_checks_have_no_place() {
    let (files, text) = taken_apart(model());
    let refused = |name: &str, path: &str, value: Value| {
        let mut text = text.clone();
        let path = at(&text, name) + path;
        put(&mut text, &path, value);
        refusal(&files, &text)
    };
    let drawing = "/nozzle/test/drawing/sketch/offset";
    let told = refused("drawn", drawing, length(1.));
    assert!(told.contains("unexpected sketch offset"), "{told}");

    let train = json!({
        "sun_teeth": number(12.), "planet_teeth": number(12.), "planets": number(3.),
        "sun_shift": number(0.), "planet_shift": number(0.), "gives_way": "ring_tips",
    });
    let raised = json!({"canonical": {"plane": "xy", "offset": length(1.)}});
    for (name, gears) in [
        ("toothed", "/mesh/gears"),
        ("running", "/mesh_clearance/gears"),
    ] {
        for row in 0..2 {
            for (field, value) in [
                ("on", json!("xz")),
                ("on", raised.clone()),
                (
                    "kind",
                    json!({"planetary": {"train": train, "member": "sun"}}),
                ),
            ] {
                let told = refused(name, &format!("{gears}/{row}/{field}"), value.clone());
                assert!(told.contains("two gears on the xy plane"), "{told}");
            }
            let flat = json!({"canonical": {"plane": "xy", "offset": null}});
            let told = refused(name, &format!("{gears}/{row}/on"), flat);
            assert_eq!(told, "", "{name}");
        }
    }
}

#[test]
fn measures_that_nest_too_deep_do_not_open() {
    let (files, text) = taken_apart(model());
    let with_depth = |depth: usize| {
        let mut text = text.clone();
        let base = json!({"part": "base"});
        let shift = json!({"translate": [length(0.), length(0.), length(0.)]});
        let deep = (0..depth).fold(base, |own, _| json!({"moved": [own, shift]}));
        let path = at(&text, "whole") + "/solids/1/left/difference/1/low/0";
        put(&mut text, &path, deep);
        refusal(&files, &text)
    };
    // the difference, the coordinate and the part are three of 24
    assert_eq!(with_depth(21), "");
    let told = with_depth(22);
    assert!(told.contains("nested too deep"), "{told}");
}
