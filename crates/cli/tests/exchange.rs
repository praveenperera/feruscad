//! Command behavior, evidence and publication safety

#[path = "shared/folder.rs"]
mod folder;
#[path = "../../exchange/tests/shared/step.rs"]
mod step;

use feruscad_files::{FileUnit, read_stl};
use folder::{Folder, assert_has};
use serde_json::{Value, json};
use std::fs;

fn run(dir: &Folder, args: &[&str], expected: i32) -> Value {
    let mut command = args.to_vec();
    command.push("--json");
    let (code, text) = dir.told(&command);
    assert_eq!(code, expected, "{command:?}: {text}");
    assert_eq!(text.lines().count(), 1);
    serde_json::from_str(&text).unwrap()
}

#[test]
fn inspect_plan_and_write_a_single_placement() {
    let dir = Folder::new("exchange-options", &[("boxes.stp", &step::boxes(3))]);
    let formats = run(&dir, &["formats"], 0);
    assert_eq!(
        formats["formats"][0],
        json!({"source":"step","targets":["glb","stl","3mf","obj"]})
    );
    let inventory = run(&dir, &["inspect", "boxes.stp"], 0);
    assert_eq!(inventory["occurrences"]["known"], 3);
    assert_eq!(inventory["items"][0]["occurrences"][1], "body-1.2");
    let plan = run(
        &dir,
        &["convert", "boxes.stp", "--to", "glb", "--dry-run"],
        0,
    );
    assert_eq!(plan["status"], "planned");
    assert_eq!(plan["checks"]["output_readback"], "not_run");
    assert!(!dir.0.join("boxes.glb").exists());
    let made = run(
        &dir,
        &[
            "convert",
            "boxes.stp",
            "--to",
            "stl",
            "--select",
            "body-1.2",
            "--report",
            "made.json",
        ],
        0,
    );
    assert_eq!(made["status"], "written");
    assert_eq!(
        made["selection"]["excluded"],
        json!(["body-1.1", "body-1.3"])
    );
    assert_eq!(
        made,
        serde_json::from_slice::<Value>(&fs::read(dir.0.join("made.json")).unwrap()).unwrap()
    );
    let bytes = fs::read(dir.0.join("boxes.stl")).unwrap();
    assert_eq!(
        read_stl(&bytes, FileUnit::Millimeter)
            .unwrap()
            .bounds()
            .unwrap()
            .low
            .x,
        10.
    );
    let (code, help) = dir.told(&["convert", "--help"]);
    assert_eq!(code, 0);
    assert_has(&help, &["--select", "--report", "--dry-run"]);
}

#[test]
fn incomplete_assembly_requires_a_complete_explicit_subset() {
    let dir = Folder::new(
        "exchange-partial",
        &[("bad.step", &step::incomplete()), ("existing.stl", "old")],
    );
    let refusal = run(
        &dir,
        &["convert", "bad.step", "--to", "stl", "-o", "existing.stl"],
        1,
    );
    assert_eq!(refusal["status"], "refused");
    assert_eq!(refusal["code"], "incomplete_assembly");
    assert_eq!(refusal["definitions"], json!({"expected":2,"available":1}));
    assert_eq!(refusal["missing_occurrences"], 1);
    assert_eq!(refusal.get("artifact"), Some(&Value::Null));
    assert_eq!(fs::read(dir.0.join("existing.stl")).unwrap(), b"old");
    let report = run(
        &dir,
        &["convert", "bad.step", "--to", "stl", "--select", "body-2"],
        0,
    );
    assert_eq!(
        report["selection"]["excluded"],
        json!(["body-1.1", "body-1"])
    );
    assert_eq!(report["checks"]["output_readback"], "passed");
    let stl = fs::read(dir.0.join("bad.stl")).unwrap();
    assert!((read_stl(&stl, FileUnit::Millimeter).unwrap().volume() - 960.).abs() < 0.01);
}

#[test]
fn destination_and_argument_errors_preserve_existing_files() {
    let input = step::boxes(1);
    let dir = Folder::new(
        "exchange-files",
        &[("input.step", &input), ("old.glb", "old")],
    );
    let problem = |args: &[&str]| {
        let result = run(&dir, args, 2);
        assert_eq!(result["ok"], false);
    };
    problem(&["convert", "input.step", "--to", "glb", "-o", "input.step"]);
    problem(&[
        "convert",
        "input.step",
        "--to",
        "glb",
        "-o",
        "old.glb",
        "--report",
        "missing/out.json",
    ]);
    problem(&[
        "convert",
        "input.step",
        "--to",
        "glb",
        "-o",
        "old.glb",
        "--report",
        "old.glb",
    ]);
    problem(&[
        "convert",
        "input.step",
        "--to",
        "glb",
        "--report",
        "input.step",
    ]);
    problem(&["convert", "input.step", "--to", "glb", "--svg-look", "cut"]);
    problem(&["convert", "input.step", "--to", "unknown"]);
    problem(&["inspect", "absent.step"]);
    #[cfg(unix)]
    {
        fs::hard_link(dir.0.join("input.step"), dir.0.join("copy")).unwrap();
        std::os::unix::fs::symlink("input.step", dir.0.join("link")).unwrap();
        for alias in ["copy", "link"] {
            problem(&["convert", "input.step", "--to", "glb", "-o", alias]);
        }
    }
    assert_eq!(fs::read_to_string(dir.0.join("input.step")).unwrap(), input);
    assert_eq!(fs::read(dir.0.join("old.glb")).unwrap(), b"old");
    assert!(!fs::read_dir(&dir.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|ext| ext == "tmp")
    }));
}

#[test]
fn unitless_drawing_requires_physical_scale_and_reports_unsupported_presentation() {
    let svg = r#"<svg><g id="etch" clip-path="url(#a)"><line x2="1" stroke="red"/><text>sign</text></g></svg>"#;
    let dir = Folder::new("exchange-units", &[("paths.svg", svg)]);
    assert_eq!(
        run(&dir, &["convert", "paths.svg", "--to", "dxf"], 1)["code"],
        "unit_required"
    );
    assert_eq!(
        run(
            &dir,
            &["convert", "paths.svg", "--to", "glb", "--unit", "in"],
            1
        )["code"],
        "solid_required"
    );
    let report = run(
        &dir,
        &["convert", "paths.svg", "--to", "dxf", "--unit", "in"],
        0,
    );
    assert_eq!(report["source"]["millimeters_per_unit"], 25.4);
    let transfers = report["transfers"].as_array().unwrap();
    for item in ["text", "clip-path"] {
        assert!(
            transfers
                .iter()
                .any(|t| t["item"] == item && t["outcome"] == "unsupported")
        );
    }
    assert!(transfers.iter().any(|t| t["reason"] == "svg_presentation"));
}

#[test]
fn mesh_commands_show_pairs_units_selection_and_protect_the_input() {
    let dir = Folder::new("mesh-commands", &[("boxes.step", &step::boxes(2))]);
    let (code, text) = dir.told(&["formats"]);
    assert_eq!(code, 0);
    assert_eq!(text.lines().count(), 22);
    assert_has(
        &text,
        &[
            "step -> 3mf",
            "3mf -> glb",
            "obj -> stl",
            "glb -> obj",
            "3mf -> 3mf",
        ],
    );
    for format in ["3mf", "glb", "obj", "stl"] {
        let source = format!("boxes.{format}");
        let result = run(&dir, &["convert", "boxes.step", "--to", format], 0);
        assert_eq!(result["target"]["format"], format);
        let mut inspect = vec!["inspect", source.as_str()];
        if matches!(format, "obj" | "stl") {
            let refusal = run(&dir, &["convert", &source, "--to", "3mf"], 1);
            assert_eq!(refusal["code"], "unspecified_units");
            assert_eq!(refusal["remedy"], "Specify --unit um|mm|cm|m|in|ft");
            inspect.extend(["--unit", "mm"]);
        }
        let inventory = run(&dir, &inspect, 0);
        assert_eq!(inventory["format"], format);
        let (code, text) = dir.told(&inspect);
        assert_eq!(code, 0);
        assert_has(&text, &[format, "mesh-1", "Occurrences"]);
    }
    let original = fs::read(dir.0.join("boxes.3mf")).unwrap();
    assert_eq!(
        run(&dir, &["convert", "boxes.3mf", "--to", "3mf"], 2)["ok"],
        false
    );
    assert_eq!(fs::read(dir.0.join("boxes.3mf")).unwrap(), original);
    let plan = run(
        &dir,
        &[
            "convert",
            "boxes.glb",
            "--to",
            "obj",
            "--select",
            "mesh-1.2",
            "-o",
            "copy.obj",
            "--dry-run",
            "--report",
            "plan.json",
        ],
        0,
    );
    assert_eq!(plan["selection"]["occurrences"], 1);
    assert_eq!(plan["status"], "planned");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(dir.0.join("plan.json")).unwrap()).unwrap(),
        plan
    );
    assert!(!dir.0.join("copy.obj").exists());
}
