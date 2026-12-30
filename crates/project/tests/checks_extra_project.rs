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

#[test]
fn malformed_checks_do_not_open() {
    let bytes = save_project_bytes(&project(model())).unwrap().bytes;
    let files = zipped::unzipped(&bytes);
    let text: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let opens = |text: &Value| {
        let mut files = files.clone();
        files.insert("model.json".into(), serde_json::to_vec(text).unwrap());
        zipped::relist(&mut files, "model.json");
        open_project_bytes(&zipped::zipped(&files)).is_ok()
    };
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
        ("pressed", "/press/between", json!(["plug"])),
        ("stopped", "/play/moving", json!([])),
        ("stopped", "/play/obstacles/0", gone.clone()),
        ("stopped", "/play/limit", json!("sideways")),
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
