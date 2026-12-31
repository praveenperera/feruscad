//! Command behavior, evidence and publication safety

#[path = "shared/folder.rs"]
mod folder;
#[path = "../../exchange/tests/shared/step.rs"]
mod step;

use feruscad_files::{FileUnit, read_stl};
use feruscad_kernel::{ORIGIN, V3, v3};
use folder::{Folder, assert_has};
use serde_json::{Value, json};
use std::fs;

fn run(dir: &Folder, args: &[&str], expected: i32) -> Value {
    let mut command = args.to_vec();
    command.push("--json");
    let (code, text) = dir.told(&command);
    assert_eq!(code, expected, "{command:?}: {text}");
    assert_eq!(text.lines().count(), 1);
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["ok"], expected == 0, "{command:?}: {value}");
    value
}

fn without_ok(value: &Value) -> Value {
    let mut map = value.as_object().unwrap().clone();
    assert_eq!(map.remove("ok"), Some(Value::Bool(true)));
    Value::Object(map)
}

#[test]
fn inspect_plan_and_write_a_single_placement() {
    let dir = Folder::new("exchange-options", &[("boxes.stp", &step::boxes(3))]);
    let formats = run(&dir, &["formats"], 0);
    assert_eq!(
        formats["formats"][0],
        json!({"source":"step","targets":["glb","stl","3mf","obj","step","xt","xb","iges","fcstd","ipt"]})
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
        without_ok(&made),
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
    assert_eq!(text.lines().count(), 124);
    assert_has(
        &text,
        &[
            "step -> 3mf",
            "step -> ipt",
            "f3d -> step",
            "f3z -> ipt",
            "sldprt -> step",
            "sldasm -> ipt",
            "3mf -> glb",
            "obj -> stl",
            "glb -> obj",
            "3mf -> 3mf",
            "step -> xt",
            "f3d -> fcstd",
            "xb -> iges",
            "iges -> step",
            "fcstd -> glb",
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
        without_ok(&plan)
    );
    assert!(!dir.0.join("copy.obj").exists());
}

/// Writes two placed boxes as `boxes.` with the extension of each exact format
fn solid_files(name: &str) -> Folder {
    let dir = Folder::new(name, &[("boxes.stp", &step::boxes(2))]);
    for (to, extension, name) in SOLIDS {
        let file = format!("boxes.{extension}");
        // the default path has the usual extension of the format
        let made = run(&dir, &["convert", "boxes.stp", "--to", to], 0);
        assert_eq!(made["target"]["format"], name);
        assert_eq!(made["checks"]["output_readback"], "passed");
        let bytes = fs::read(dir.0.join(&file)).unwrap();
        assert_eq!(made["artifact"]["bytes"], bytes.len());
    }
    dir
}

/// A value of `--to`, the extension that it writes and the name of the format in a report
const SOLIDS: [(&str, &str, &str); 4] = [
    ("x_t", "x_t", "xt"),
    ("xb", "x_b", "xb"),
    ("igs", "iges", "iges"),
    ("fcstd", "fcstd", "fcstd"),
];

fn reasons(report: &Value) -> Vec<&str> {
    let transfers = report["transfers"].as_array().unwrap();
    transfers
        .iter()
        .map(|t| t["reason"].as_str().unwrap())
        .collect()
}

#[test]
fn solid_files_go_both_ways_with_their_losses() {
    let dir = solid_files("solid-files");
    for (to, extension, name) in SOLIDS {
        let file = format!("boxes.{extension}");
        let inventory = run(&dir, &["inspect", &file], 0);
        assert_eq!(inventory["format"], name);
        assert_eq!(inventory["unit"], "mm");
        assert_eq!(inventory["occurrences"]["known"], 2);
        assert_eq!(inventory["items"][0]["name"], "block");
        assert_eq!(
            inventory["targets"],
            json!([
                "glb", "stl", "3mf", "obj", "step", "xt", "xb", "iges", "fcstd"
            ])
        );

        let plan = ["convert", &file, "--to", "step", "--dry-run"];
        let plan = run(&dir, &plan, 0);
        assert_eq!(plan["status"], "planned");
        assert_eq!(plan["checks"]["output_readback"], "not_run");
        assert!(!dir.0.join("boxes.step").exists());

        // shared copies have an ID for each placement, and independent ones a body each
        let second = if matches!(name, "xt" | "xb") {
            "body-1.2"
        } else {
            "body-2"
        };
        let out = format!("{name}.stl");
        let report = format!("{name}.json");
        let arguments = ["convert", &file, "--select", second, "-o", &out];
        let made = run(&dir, &[&arguments[..], &["--report", &report]].concat(), 0);
        assert_eq!(made["selection"]["occurrences"], 1);
        let saved = fs::read(dir.0.join(report)).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            without_ok(&made)
        );
        let stl = fs::read(dir.0.join(out)).unwrap();
        let mesh = read_stl(&stl, FileUnit::Millimeter).unwrap();
        assert!((mesh.volume() - 6.).abs() < 1e-5);
        assert!((mesh.bounds().unwrap().low.x - 10.).abs() < 1e-5);

        let same = run(&dir, &["convert", &file, "--to", to], 2);
        assert_eq!(same["ok"], false);
    }
    let losses = |arguments: &[&str]| run(&dir, arguments, 0);
    let made = losses(&["convert", "boxes.iges", "-o", "copy.X_T"]);
    assert!(reasons(&made).contains(&"parasolid_unverified"));
    assert_eq!(made["target"]["licensed_parasolid_runs"], 0);
    let made = losses(&["convert", "boxes.x_b", "-o", "copy.FCStd"]);
    assert!(reasons(&made).contains(&"fcstd_fixed_brep"));
    assert_eq!(made["target"]["editable_history"], false);
    let made = losses(&["convert", "boxes.fcstd", "-o", "copy.igs"]);
    assert!(reasons(&made).contains(&"fcstd_history_omitted"));
    assert!(reasons(&made).contains(&"fixed_brep"));
    let (code, text) = dir.told(&["convert", "boxes.x_t", "-o", "text.fcstd"]);
    assert_eq!(code, 0);
    assert_has(&text, &["FreeCAD gets no sketches", "fcstd_fixed_brep"]);
}

#[test]
fn an_incomplete_solid_file_requires_an_explicit_subset() {
    let dir = solid_files("solid-half");
    // the first two digits of the status hide one of the two solids
    let iges = fs::read_to_string(dir.0.join("boxes.iges")).unwrap();
    let mut is_hidden = false;
    let lines = iges.lines().map(|line| {
        if line.starts_with("     186") && line.as_bytes()[72] == b'D' && !is_hidden {
            is_hidden = true;
            return format!("{}01{}\n", &line[..64], &line[66..]);
        }
        format!("{line}\n")
    });
    fs::write(dir.0.join("half.igs"), lines.collect::<String>()).unwrap();
    fs::write(dir.0.join("old.step"), "old").unwrap();
    let whole = ["convert", "half.igs", "-o", "old.step"];
    let refusal = run(&dir, &whole, 1);
    assert_eq!(refusal["code"], "incomplete_assembly");
    assert_eq!(refusal["definitions"], json!({"expected":2,"available":1}));
    let (code, text) = dir.told(&whole);
    assert_eq!(code, 1);
    assert_has(&text, &["Conversion refused", "unavailable_body"]);
    assert_eq!(fs::read(dir.0.join("old.step")).unwrap(), b"old");
    let made = run(&dir, &[&whole[..], &["--select", "body-1"]].concat(), 0);
    assert_eq!(made["selection"]["occurrences"], 1);
    assert!(reasons(&made).contains(&"unavailable_body"));

    // a mesh never becomes an exact solid, and a damaged file gives nothing at all
    run(&dir, &["convert", "boxes.stp", "--to", "glb"], 0);
    for (to, extension, _) in SOLIDS {
        let refusal = run(&dir, &["convert", "boxes.glb", "--to", to, "-o", "none"], 1);
        assert_eq!(refusal["code"], "unsupported_pair");
        let mut bytes = fs::read(dir.0.join(format!("boxes.{extension}"))).unwrap();
        bytes.truncate(bytes.len() / 2);
        let file = format!("cut.{extension}");
        fs::write(dir.0.join(&file), bytes).unwrap();
        let refusal = run(&dir, &["convert", &file, "-o", "none.glb"], 1);
        assert_eq!(refusal["code"], "invalid_input");
        assert!(!dir.0.join("none.glb").exists());
    }
    assert!(!dir.0.join("none").exists());
    let unknown = run(&dir, &["convert", "boxes.x_t", "-o", "copy.unknown"], 2);
    assert_eq!(unknown["ok"], false);
}

#[path = "shared/fusion.rs"]
mod fusion;

fn fixed_part(dir: &Folder, file: &str, report: &Value) {
    assert_eq!(report["status"], "written");
    assert_eq!(report["selection"]["occurrences"], 1);
    assert_eq!(report["checks"]["output_readback"], "passed");
    assert_eq!(report["target"]["geometry"], "fixed_imported_brep");
    assert_eq!(report["target"]["editable_timeline"], false);
    assert_eq!(report["target"]["native_inventor_runs"], 0);
    let bytes = fs::read(dir.0.join(file)).unwrap();
    assert!(bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"));
    assert_eq!(
        bytes.len(),
        report["artifact"]["bytes"].as_u64().unwrap() as usize
    );
}

#[test]
fn fusion_document_exports_solids_and_meshes_with_losses() {
    let dir = Folder::new("fusion-document", &[]);
    let bytes = fusion::cube();
    fs::write(dir.0.join("cube.f3d"), &bytes).unwrap();
    fs::write(dir.0.join("renamed.3mf"), &bytes).unwrap();
    let inv = run(&dir, &["inspect", "renamed.3mf"], 0);
    assert_eq!(inv["format"], "f3d");
    assert_eq!(inv["occurrences"]["known"], 1);
    assert_eq!(inv["unit"], "mm");
    assert!(
        inv["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "fusion_appearance_omitted")
    );
    let (status, message) =
        dir.told(&["convert", "cube.f3d", "--to", "step", "--select", "absent"]);
    assert_eq!(status, 1);
    assert_has(
        &message,
        &[
            "Fusion timeline omitted",
            "Fusion display colors and materials omitted",
        ],
    );
    let (code, text) = dir.told(&[
        "convert",
        "cube.f3d",
        "--to",
        "ipt",
        "--report",
        "part.json",
    ]);
    assert_eq!(code, 0, "{text}");
    assert_has(
        &text,
        &[
            "Fixed imported B-Rep solid",
            "No editable feature timeline",
            "0 native Autodesk Inventor runs",
        ],
    );
    let report: Value =
        serde_json::from_slice(&fs::read(dir.0.join("part.json")).unwrap()).unwrap();
    fixed_part(&dir, "cube.ipt", &report);
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "ipt_name_omitted")
    );
    for property in [
        "timeline",
        "sketches",
        "constraints",
        "parameters",
        "joints",
    ] {
        assert!(text.contains(&format!("Fusion {property} omitted")));
        assert!(
            report["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["property"] == property && t["outcome"] == "unsupported")
        );
    }
    for target in ["step", "glb", "stl", "3mf", "obj", "iges", "fcstd"] {
        let r = run(&dir, &["convert", "cube.f3d", "--to", target], 0);
        assert_eq!(r["checks"]["output_readback"], "passed");
        assert_eq!(r["target"]["format"], target);
        assert!(
            fs::metadata(dir.0.join(format!("cube.{target}")))
                .unwrap()
                .len()
                > 100
        );
    }
    let r = run(
        &dir,
        &["convert", "cube.step", "--to", "ipt", "-o", "via-step.ipt"],
        0,
    );
    fixed_part(&dir, "via-step.ipt", &r);
}

#[test]
fn select_one_world_placement_for_each_part_file() {
    let dir = Folder::new("fusion-placements", &[("copies.step", &step::boxes(2))]);
    let cube = fusion::cube();
    fs::write(
        dir.0.join("placed.f3z"),
        fusion::assembly(&cube, Some(&cube)),
    )
    .unwrap();
    for file in ["placed.f3z", "copies.step"] {
        let inv = run(&dir, &["inspect", file], 0);
        assert_eq!(inv["occurrences"]["known"], 2);
        let (code, text) = dir.told(&["convert", file, "--to", "ipt", "-o", "absent.ipt"]);
        assert_eq!(code, 1, "{text}");
        assert_has(&text, &["feruscad inspect", "--select <id>"]);
        assert!(!dir.0.join("absent.ipt").exists());
        let ids: Vec<_> = inv["items"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|item| item["occurrences"].as_array().unwrap())
            .map(|id| id.as_str().unwrap())
            .collect();
        let r = run(
            &dir,
            &["convert", file, "--to", "ipt", "--select", ids[0], ids[1]],
            1,
        );
        assert_eq!(r["code"], "one_solid_required");
        let r = run(
            &dir,
            &[
                "convert",
                file,
                "--to",
                "ipt",
                "--select",
                ids[1],
                "--out",
                "second.ipt",
            ],
            0,
        );
        fixed_part(&dir, "second.ipt", &r);
        assert!(
            r["selection"]["excluded"]
                .as_array()
                .unwrap()
                .contains(&json!(ids[0]))
        );
    }
    // verify the rotated and shifted Fusion occurrence lands at the exact world bounds in mm
    let r = run(
        &dir,
        &[
            "convert",
            "placed.f3z",
            "--to",
            "stl",
            "--select",
            "body-2.1",
            "--out",
            "placed.stl",
        ],
        0,
    );
    assert_eq!(r["status"], "written");
    let placed = read_stl(
        &fs::read(dir.0.join("placed.stl")).unwrap(),
        FileUnit::Millimeter,
    )
    .unwrap()
    .bounds()
    .unwrap();
    for (got, want) in [
        (placed.low.x, 190.),
        (placed.high.x, 200.),
        (placed.low.y, 20.),
        (placed.high.y, 30.),
        (placed.low.z, 30.),
        (placed.high.z, 40.),
    ] {
        assert!((got - want).abs() < 1e-3, "bounds={placed:?}");
    }
}

#[test]
fn unusable_fusion_archives_leave_the_destination_alone() {
    let dir = Folder::new("fusion-refusal", &[("existing.ipt", "old")]);
    for (file, bytes, reason) in [
        ("empty.f3d", fusion::pack(vec![]), "ZIP directory"),
        ("damaged.f3d", b"PK\x03\x04".to_vec(), "ZIP directory"),
        (
            "missing.f3z",
            fusion::assembly(&fusion::cube(), None),
            "block.f3d",
        ),
    ] {
        fs::write(dir.0.join(file), bytes).unwrap();
        let r = run(
            &dir,
            &["convert", file, "--to", "ipt", "-o", "existing.ipt"],
            1,
        );
        assert!(r["message"].as_str().unwrap().contains(reason), "{r}");
        assert_eq!(r["source"]["format"], file.rsplit_once('.').unwrap().1);
        assert_eq!(r["target"]["native_inventor_runs"], 0);
        assert!(
            r["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "fixed_imported_brep" && t["outcome"] == "missing")
        );
        assert_eq!(fs::read(dir.0.join("existing.ipt")).unwrap(), b"old");
    }
}

#[test]
fn fusion_archive_limits_and_omitted_meshes_are_explicit() {
    let dir = Folder::new("fusion-limits", &[]);
    fs::write(
        dir.0.join("ordinary.zip"),
        fusion::pack(vec![("attachment.f3d", fusion::cube())]),
    )
    .unwrap();
    let report = run(&dir, &["inspect", "ordinary.zip"], 1);
    assert_eq!(report["code"], "invalid_input");
    assert_ne!(report["source"]["format"], "f3z");
    for (name, members) in [
        ("large.f3d", vec![("large.smbh", vec![0; (128 << 20) + 1])]),
        (
            "total.f3d",
            ["1.smb", "2.smb", "3.smb", "4.smb", "5.smb"]
                .map(|name| (name, vec![0; 26 << 20]))
                .to_vec(),
        ),
    ] {
        fs::write(dir.0.join(name), fusion::pack(members)).unwrap();
        let report = run(&dir, &["inspect", name], 1);
        assert_eq!(report["code"], "limit_exceeded", "{report}");
    }
    fs::write(
        dir.0.join("mesh.f3d"),
        fusion::pack(vec![("body.paramesh", vec![1])]),
    )
    .unwrap();
    let report = run(&dir, &["inspect", "mesh.f3d"], 1);
    assert!(
        report["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "fusion_mesh_omitted")
    );
    assert!(report["message"].as_str().unwrap().contains(".paramesh"));
}

#[path = "../../exchange/tests/shared/inventor.rs"]
mod inventor;

#[test]
fn inventor_files_use_only_regular_siblings_and_protect_members() {
    use inventor::{IDENTITY, assembly};
    let dir = Folder::new("exchange-inventor", &[("box.step", &step::boxes(1))]);
    let (code, text) = dir.told(&["formats"]);
    assert_eq!(code, 0);
    assert_has(&text, &["ipt -> step", "iam -> glb", "iam -> ipt"]);
    run(&dir, &["convert", "box.step", "-o", "box.ipt"], 0);
    let inv = run(&dir, &["inspect", "box.ipt"], 0);
    assert_eq!(inv["format"], "ipt");
    assert_eq!(inv["definitions"]["known"], 1);
    let part = run(&dir, &["convert", "box.ipt", "-o", "box.glb"], 0);
    assert_eq!(part["checks"]["output_readback"], "passed");
    let frame = assembly(&[(
        r"C:\old\BOX.IPT",
        "bracket",
        [[1., 0., 0., 3.], IDENTITY[1], IDENTITY[2]],
    )]);
    fs::write(dir.0.join("frame.iam"), frame).unwrap();
    let parent = assembly(&[("/archive/frame.iam", "base", IDENTITY)]);
    fs::write(dir.0.join("root.IAM"), parent).unwrap();
    let inv = run(&dir, &["inspect", "root.IAM"], 0);
    assert_eq!(inv["format"], "iam");
    for (file, alias, format) in [("box.ipt", "part", "ipt"), ("root.IAM", "noext", "iam")] {
        fs::copy(dir.0.join(file), dir.0.join(alias)).unwrap();
        let detected = run(&dir, &["inspect", alias], 0);
        assert_eq!(detected["format"], format);
        assert_eq!(detected["occurrences"]["known"], 1);
    }
    let id = inv["items"][0]["occurrences"][0].as_str().unwrap();
    assert!(id.contains("base[1]/bracket[1]"));
    let made = run(
        &dir,
        &["convert", "root.IAM", "--select", id, "-o", "placed.stl"],
        0,
    );
    assert_eq!(made["status"], "written");
    let mesh = read_stl(
        &fs::read(dir.0.join("placed.stl")).unwrap(),
        FileUnit::Millimeter,
    )
    .unwrap();
    assert_eq!(mesh.bounds().unwrap().low.x, 30.);
    assert_eq!(
        run(&dir, &["convert", "root.IAM", "-o", "box.ipt"], 2)["ok"],
        false
    );
    fs::rename(dir.0.join("box.ipt"), dir.0.join("hidden.ipt")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("hidden.ipt", dir.0.join("box.ipt")).unwrap();
    let refused = run(&dir, &["convert", "root.IAM", "-o", "absent.step"], 1);
    assert_eq!(refused["code"], "missing_members");
    assert_eq!(refused["members"], serde_json::json!(["box.ipt"]));
    #[cfg(unix)]
    assert_eq!(
        refused["skipped"],
        serde_json::json!(["box.ipt (symbolic link)"])
    );
    assert!(!dir.0.join("absent.step").exists());
}

#[test]
fn inventor_reports_missing_files_and_skipped_siblings_together() {
    use inventor::{IDENTITY, assembly};
    let root = assembly(&[
        ("z.ipt", "pin", IDENTITY),
        ("A.ipt", "link", IDENTITY),
        ("z.ipt", "other", IDENTITY),
        ("frame.iam", "frame", IDENTITY),
    ]);
    let dir = Folder::new("inventor-skips", &[]);
    fs::write(dir.0.join("stack.iam"), root).unwrap();
    fs::create_dir(dir.0.join("frame.iam")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("stack.iam", dir.0.join("a.ipt")).unwrap();
    let refused = run(&dir, &["inspect", "stack.iam"], 1);
    assert_eq!(refused["code"], "missing_members");
    assert_eq!(
        refused["members"],
        serde_json::json!(["a.ipt", "frame.iam", "z.ipt"])
    );
    let skipped: Vec<&str> = refused["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(skipped.contains(&"frame.iam (not a regular file)"));
    #[cfg(unix)]
    assert!(skipped.contains(&"a.ipt (symbolic link)"));
}

#[path = "shared/solidworks.rs"]
mod solidworks;

fn check_plate(dir: &Folder, file: &str, low: V3, high: V3) {
    // reopen the written geometry in millimeters, including the IPT placement
    let stl = if file.ends_with(".stl") {
        file
    } else {
        run(dir, &["convert", file, "-o", "check.stl"], 0);
        "check.stl"
    };
    let mesh = read_stl(&fs::read(dir.0.join(stl)).unwrap(), FileUnit::Millimeter).unwrap();
    let bounds = mesh.bounds().unwrap();
    assert!(
        (mesh.volume() - 3200.).abs() < 0.01,
        "{file}: {}",
        mesh.volume()
    );
    assert!(
        bounds.low.distance_to(low) < 1e-4 && bounds.high.distance_to(high) < 1e-4,
        "{file}: {bounds:?}"
    );
}

#[test]
fn solidworks_part_has_read_only_history_and_keeps_its_size() {
    let model = r#"/// Thickness of the plate
input thick: Length = 10mm in 6mm..=20mm
fn build() -> Result<Design> {
    let plate = rectangle(width: 20mm, height: 16mm, at: (10mm, 8mm))?.extrude(thick)?
    design(parts: [part("plate", plate)?])
}"#;
    let dir = Folder::new("solidworks-part", &[("plate.fcad", model)]);
    let (code, text) = dir.told(&["formats"]);
    assert_eq!(code, 0);
    for source in ["sldprt", "sldasm"] {
        for target in ["step", "glb", "stl", "ipt"] {
            let pair = format!("{source} -> {target}");
            assert!(text.lines().any(|line| line == pair), "{pair}");
        }
    }
    let exported = run(
        &dir,
        &["export", "plate.fcad", "--sldprt", "plate.SLDPRT"],
        0,
    );
    assert_eq!(exported["ok"], true);
    fs::copy(dir.0.join("plate.SLDPRT"), dir.0.join("part")).unwrap();
    for file in ["plate.SLDPRT", "part"] {
        let inv = run(&dir, &["inspect", file], 0);
        assert_eq!(inv["format"], "sldprt");
        assert_eq!(inv["unit"], "mm");
        assert_eq!(inv["millimeters_per_unit"], 1000.);
        assert_eq!(inv["occurrences"]["known"], 1);
        let history = &inv["solidworks_history"][0];
        assert_eq!(history["configuration"], "Default");
        assert!(
            history["features"]
                .as_array()
                .unwrap()
                .iter()
                .any(|feature| {
                    feature["kind"] == "Boss-Extrude" && feature["dimensions"][0]["value"] == "10mm"
                })
        );
        assert!(
            history["equations"]
                .as_array()
                .unwrap()
                .contains(&json!(r#""thick" = 10mm"#))
        );
        assert!(inv["transfers"].as_array().unwrap().iter().any(|t| {
            t["reason"] == "solidworks_read_only_history" && t["outcome"] == "unsupported"
        }));
    }
    let (code, text) = dir.told(&["inspect", "plate.SLDPRT"]);
    assert_eq!(code, 0);
    assert_has(
        &text,
        &[
            "sldprt, units mm",
            "solidworks_read_only_history",
            "0 native SOLIDWORKS runs",
        ],
    );
    for target in ["step", "glb", "stl", "ipt"] {
        let source = if target == "glb" {
            "part"
        } else {
            "plate.SLDPRT"
        };
        let file = format!("plate.{target}");
        let made = run(&dir, &["convert", source, "-o", &file], 0);
        assert_eq!(made["source"]["format"], "sldprt");
        assert_eq!(made["target"]["format"], target);
        assert_eq!(made["checks"]["output_readback"], "passed");
        assert!(reasons(&made).contains(&"solidworks_read_only_history"));
        if target == "ipt" {
            fixed_part(&dir, &file, &made);
        }
        check_plate(&dir, &file, ORIGIN, v3(20., 16., 10.));
    }
    let (code, text) = dir.told(&["convert", "part", "--select", "absent", "-o", "absent.step"]);
    assert_eq!(code, 1);
    assert_has(
        &text,
        &[
            "Conversion refused",
            "solidworks_read_only_history",
            "0 native SOLIDWORKS runs",
        ],
    );
    assert!(!dir.0.join("absent.step").exists());
}

fn solidworks_frame(name: &str) -> Folder {
    use solidworks::{STILL, assembly};

    let dir = Folder::new(name, &[]);
    let plate = solidworks::plate();
    fs::write(dir.0.join("plate.SldPrt"), &plate).unwrap();
    fs::write(dir.0.join("base.sldprt"), &plate).unwrap();
    let sub = assembly(&[(
        r"C:\archive\PLATE.SLDPRT",
        "1 0 0 0 0 1 0 0 0 0 1 0 0.01 0 0 1",
    )]);
    fs::write(dir.0.join("Sub.SLDASM"), sub).unwrap();
    let frame = assembly(&[
        (
            "old/sub.sldasm",
            "0 1 0 0 -1 0 0 0 0 0 1 0 0.05 0.02 0.03 1",
        ),
        ("BASE.SLDPRT", STILL),
    ]);
    fs::write(dir.0.join("frame.SLDASM"), frame).unwrap();
    dir
}

#[test]
fn solidworks_assembly_composes_placements_before_selection() {
    let dir = solidworks_frame("solidworks-frame");
    fs::copy(dir.0.join("frame.SLDASM"), dir.0.join("unnamed")).unwrap();
    fs::copy(dir.0.join("frame.SLDASM"), dir.0.join("frame.iam")).unwrap();
    let (code, text) = dir.told(&["inspect", "frame.SLDASM"]);
    assert_eq!(code, 0, "{text}");
    assert_has(
        &text,
        &[
            "sldasm, units mm",
            "Occurrences: 2 available",
            "solidworks_assembly_features_unchecked",
        ],
    );
    for alias in ["unnamed", "frame.iam"] {
        let inv = run(&dir, &["inspect", alias], 0);
        assert_eq!(inv["format"], "sldasm");
        assert_eq!(inv["definitions"]["known"], 2);
        assert_eq!(inv["occurrences"]["known"], 2);
    }
    let inv = run(&dir, &["inspect", "unnamed"], 0);
    let id = inv["items"][0]["occurrences"][0].as_str().unwrap();
    assert_eq!(id, "body1@1/1/1");
    let (code, text) = dir.told(&["convert", "unnamed", "-o", "both.step"]);
    assert_eq!(code, 0, "{text}");
    assert_has(
        &text,
        &[
            "Wrote both.step",
            "solidworks_saved_placements",
            "0 native SOLIDWORKS runs",
        ],
    );
    assert_eq!(
        run(&dir, &["inspect", "both.step"], 0)["occurrences"]["known"],
        2
    );

    let refused = run(&dir, &["convert", "frame.SLDASM", "--to", "ipt"], 1);
    assert_eq!(refused["code"], "one_solid_required");
    assert!(reasons(&refused).contains(&"solidworks_saved_placements"));
    assert!(!dir.0.join("frame.ipt").exists());
    let (code, text) = dir.told(&[
        "convert",
        "unnamed",
        "--select",
        "absent",
        "-o",
        "absent.stl",
    ]);
    assert_eq!(code, 1);
    assert_has(
        &text,
        &[
            "solidworks_saved_placements",
            "solidworks_assembly_features_unchecked",
        ],
    );
    let made = run(
        &dir,
        &["convert", "frame.SLDASM", "--select", id, "--to", "ipt"],
        0,
    );
    fixed_part(&dir, "frame.ipt", &made);
    assert_eq!(made["selection"]["excluded"], json!(["body2@2/1", "body2"]));
    // the 10 mm local X shift becomes a Y shift after the parent's quarter turn
    check_plate(&dir, "frame.ipt", v3(34., 30., 30.), v3(50., 50., 40.));
}

#[test]
fn solidworks_members_cannot_be_replaced_by_an_output_or_report() {
    let dir = solidworks_frame("solidworks-protect");
    for file in ["plate.SldPrt", "Sub.SLDASM", "base.sldprt"] {
        let original = fs::read(dir.0.join(file)).unwrap();
        for option in ["-o", "--report"] {
            let failed = run(
                &dir,
                &["convert", "frame.SLDASM", "--to", "step", option, file],
                2,
            );
            let problem = &failed["problems"][0];
            assert_eq!(problem["code"], "file_error");
            assert_has(
                problem["message"].as_str().unwrap(),
                &["the export reads", file],
            );
            assert_eq!(fs::read(dir.0.join(file)).unwrap(), original);
            assert!(!dir.0.join("frame.step").exists());
        }
    }
}

#[test]
fn solidworks_conversion_names_missing_and_skipped_members() {
    use solidworks::{STILL, assembly};

    let dir = Folder::new("solidworks-skips", &[]);
    let root = assembly(&[("sub.sldasm", STILL)]);
    let sub = assembly(&[
        ("archive/missing.sldprt", STILL),
        ("LINK.SLDPRT", STILL),
        ("folder.sldasm", STILL),
        ("large.sldprt", STILL),
        ("pipe.sldprt", STILL),
    ]);
    fs::create_dir(dir.0.join("archive")).unwrap();
    fs::write(dir.0.join("archive/missing.sldprt"), solidworks::plate()).unwrap();
    fs::create_dir(dir.0.join("folder.sldasm")).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("archive/missing.sldprt", dir.0.join("link.sldprt")).unwrap();
        assert!(
            std::process::Command::new("mkfifo")
                .arg(dir.0.join("pipe.sldprt"))
                .status()
                .unwrap()
                .success()
        );
    }
    // the sparse file fits only if the subassembly is left out of the byte count
    fs::File::create(dir.0.join("large.sldprt"))
        .unwrap()
        .set_len((feruscad_exchange::Limits::default().input_bytes - root.len()) as u64)
        .unwrap();
    fs::write(dir.0.join("root.sldasm"), root).unwrap();
    fs::write(dir.0.join("sub.sldasm"), sub).unwrap();
    let refused = run(&dir, &["convert", "root.sldasm", "-o", "absent.step"], 1);
    assert_eq!(refused["code"], "missing_members");
    assert_eq!(refused["source"]["format"], "sldasm");
    assert!(reasons(&refused).contains(&"solidworks_incomplete"));
    assert_eq!(
        refused["members"],
        serde_json::json!([
            "folder.sldasm",
            "large.sldprt",
            "link.sldprt",
            "missing.sldprt",
            "pipe.sldprt"
        ])
    );
    let skipped: Vec<&str> = refused["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(skipped.contains(&"folder.sldasm (not a regular file)"));
    assert!(skipped.contains(&"large.sldprt (exceeds the assembly input size limit)"));
    #[cfg(unix)]
    {
        assert!(skipped.contains(&"link.sldprt (symbolic link)"));
        assert!(skipped.contains(&"pipe.sldprt (named pipe)"));
    }
    assert!(!dir.0.join("absent.step").exists());
    let (code, text) = dir.told(&["inspect", "root.sldasm"]);
    assert_eq!(code, 1);
    assert_has(
        &text,
        &[
            "missing supplied members folder.sldasm, large.sldprt, link.sldprt, missing.sldprt, pipe.sldprt",
            "folder.sldasm (not a regular file)",
            "large.sldprt (exceeds the assembly input size limit)",
            "solidworks_incomplete",
            "0 native SOLIDWORKS runs",
        ],
    );
}

#[test]
fn solidworks_output_extensions_point_to_part_export() {
    let dir = Folder::new("solidworks-output", &[("box.step", &step::boxes(1))]);
    for file in ["out.sldprt", "out.sldasm"] {
        let (code, text) = dir.told(&["convert", "box.step", "-o", file]);
        assert_eq!(code, 2);
        assert_has(&text, &["bad_command", "feruscad export --sldprt"]);
        assert!(!dir.0.join(file).exists());
    }
}

#[test]
fn solidworks_unreadable_component_lists_keep_file_names_and_report() {
    use solidworks::{STILL, assembly, assembly_with_attrs};

    let dir = Folder::new("solidworks-tree-refusal", &[]);
    let flex = assembly_with_attrs(&[("plate.sldprt", STILL, r#" swFlexible="YES""#)]);
    fs::write(dir.0.join("flex.sldasm"), flex).unwrap();
    let refused = run(&dir, &["inspect", "flex.sldasm"], 1);
    assert_eq!(refused["code"], "invalid_input");
    assert_eq!(refused["source"]["format"], "sldasm");
    assert_has(
        refused["message"].as_str().unwrap(),
        &["flex.sldasm", "flexible component 1"],
    );
    assert!(!refused["transfers"].as_array().unwrap().is_empty());
    let (code, text) = dir.told(&["inspect", "flex.sldasm"]);
    assert_eq!(code, 1);
    assert_has(
        &text,
        &[
            "flex.sldasm",
            "flexible component 1",
            "0 native SOLIDWORKS runs",
        ],
    );

    let virt = assembly_with_attrs(&[("plate.sldprt", STILL, r#" swIsVirtualComponent="YES""#)]);
    let top = assembly(&[("virt.sldasm", STILL)]);
    fs::write(dir.0.join("virt.sldasm"), virt).unwrap();
    fs::write(dir.0.join("top.sldasm"), top).unwrap();
    let refused = run(&dir, &["convert", "top.sldasm", "-o", "absent.step"], 1);
    assert_eq!(refused["code"], "invalid_input");
    assert_eq!(refused["source"]["format"], "sldasm");
    assert_has(
        refused["message"].as_str().unwrap(),
        &["virt.sldasm", "virtual component 1"],
    );
    assert!(!refused["transfers"].as_array().unwrap().is_empty());
    assert!(!dir.0.join("absent.step").exists());

    let lfs_top = assembly(&[("old.sldasm", STILL)]);
    fs::write(dir.0.join("lfs.sldasm"), lfs_top).unwrap();
    fs::write(
        dir.0.join("old.sldasm"),
        "version https://git-lfs.github.com/spec/v1\noid sha256:0000\nsize 100\n",
    )
    .unwrap();
    let refused = run(&dir, &["inspect", "lfs.sldasm"], 1);
    assert_eq!(refused["code"], "invalid_input");
    assert_eq!(refused["source"]["name"], "lfs.sldasm");
    assert_eq!(refused["source"]["format"], "sldasm");
    assert_has(
        refused["message"].as_str().unwrap(),
        &["invalid supplied member old.sldasm"],
    );
    assert!(reasons(&refused).contains(&"solidworks_incomplete"));
    assert!(reasons(&refused).contains(&"solidworks_saved_placements"));
}

fn compressed_solidworks_assembly(size: usize) -> Vec<u8> {
    use cfb::{CompoundFile, Version};
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::{Cursor, Write};

    let mut xml = concat!(
        r#"<swSolidWorks><swHeader><swFile id="root" swDocType="ASSEMBLY" swPath="root.sldasm"/></swHeader>"#,
        r#"<swModelList><swModel id="base" swFileRef="root"></swModel></swModelList>"#,
        r#"<swConfigurationList><swConfiguration swName="Default" swModelRef="base" swMostRecentConfiguration="YES"/></swConfigurationList></swSolidWorks>"#,
    )
    .as_bytes()
    .to_vec();
    xml.extend(b"<!--");
    xml.resize(size - 3, b'x');
    xml.extend(b"-->");
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&xml).unwrap();
    let compressed = encoder.finish().unwrap();

    let mut file = CompoundFile::create_with_version(Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("swXmlContents").unwrap();
    file.create_stream("swXmlContents/COMPINSTANCETREE__ZLB")
        .unwrap()
        .write_all(&compressed)
        .unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

#[test]
fn solidworks_lookup_stops_at_the_shared_limit_and_keeps_the_refusal_report() {
    use solidworks::{STILL, assembly};

    let dir = Folder::new("solidworks-lookup-limit", &[("bad.sldprt", "pointer")]);
    // lookup takes names from the end, but import visits the first link first.
    // looking inside a.sldasm after the limit would supply bad.sldprt and mask the limit
    let first = assembly(&[("bad.sldprt", STILL)]);
    fs::write(dir.0.join("a.sldasm"), first).unwrap();
    let large = compressed_solidworks_assembly(16 << 20);
    let mut links = vec![("a.sldasm", STILL)];
    for name in [
        "b.sldasm", "c.sldasm", "d.sldasm", "e.sldasm", "f.sldasm", "g.sldasm", "h.sldasm",
        "i.sldasm",
    ] {
        fs::write(dir.0.join(name), &large).unwrap();
        links.push((name, STILL));
    }
    fs::write(dir.0.join("top.sldasm"), assembly(&links)).unwrap();

    let refused = run(&dir, &["convert", "top.sldasm", "-o", "absent.step"], 1);
    assert_eq!(refused["code"], "limit_exceeded");
    assert_eq!(refused["source"]["name"], "top.sldasm");
    assert_eq!(refused["source"]["format"], "sldasm");
    assert!(reasons(&refused).contains(&"solidworks_saved_placements"));
    assert!(reasons(&refused).contains(&"solidworks_incomplete"));
    assert!(!dir.0.join("absent.step").exists());
}

#[test]
fn step_repair_refusal_lists_repairs_and_hints_allow_repairs() {
    let mut flipped_one = false;
    let flipped: String = step::boxes(1)
        .lines()
        .map(|line| {
            if !flipped_one && line.contains("FACE_OUTER_BOUND(") && line.ends_with(",.T.);") {
                flipped_one = true;
                format!("{}\n", line.replacen(",.T.);", ",.F.);", 1))
            } else {
                format!("{line}\n")
            }
        })
        .collect();
    assert!(flipped_one, "expected FACE_OUTER_BOUND in box STEP");
    let dir = Folder::new("step-repairs", &[("repaired.step", &flipped)]);

    let (code, text) = dir.told(&["convert", "repaired.step", "--to", "stl"]);
    assert_eq!(code, 1, "{text}");
    assert_has(
        &text,
        &[
            "Conversion refused",
            "edges_sewn",
            "outlines_reoriented",
            "fixed",
            "Pass --allow-repairs to accept listed STEP repairs",
        ],
    );
    assert!(
        !text.contains("Fixed"),
        "transfer outcome should use lowercase display: {text}"
    );
    assert!(!dir.0.join("repaired.stl").exists());

    let refusal = run(&dir, &["convert", "repaired.step", "--to", "stl"], 1);
    assert_eq!(refusal["code"], "repair_required");
    assert!(reasons(&refusal).contains(&"edges_sewn"));
    assert!(reasons(&refusal).contains(&"outlines_reoriented"));

    let (code, text) = dir.told(&["convert", "repaired.step", "--to", "stl", "--allow-repairs"]);
    assert_eq!(code, 0, "{text}");
    assert_has(&text, &["Wrote repaired.stl", "fixed", "edges_sewn"]);
    assert!(!text.contains("Fixed"), "{text}");
    assert!(dir.0.join("repaired.stl").exists());
}

#[test]
fn exchange_text_uses_lowercase_outcomes_remedies_history_and_clean_lines() {
    let svg = r#"<svg><g id="etch"><line x2="1" stroke="red"/></g></svg>"#;
    let dir = Folder::new(
        "exchange-ux",
        &[("paths.svg", svg), ("box.step", &step::boxes(1))],
    );
    fs::write(dir.0.join("cube.f3d"), fusion::cube()).unwrap();

    // inspect trims trailing spaces and prints remedies & lowercase outcomes
    let (code, text) = dir.told(&["inspect", "paths.svg"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.lines().all(|line| line == line.trim_end()),
        "inspect text must not have trailing whitespace:\n{text:?}"
    );
    assert_has(
        &text,
        &[
            "missing",
            "hint: Specify the unit of one drawing coordinate",
        ],
    );

    // Fusion inspect prints lowercase transfer outcomes and read-only history summary
    let (code, text) = dir.told(&["inspect", "cube.f3d"]);
    assert_eq!(code, 0, "{text}");
    assert!(
        text.lines().all(|line| line == line.trim_end()),
        "inspect text must not have trailing whitespace:\n{text:?}"
    );
    assert_has(&text, &["unsupported", "Fusion history (read-only):"]);
    assert!(!text.contains("Unsupported"), "{text}");

    // convert text uses lowercase outcomes and prints transfer remedies
    let (code, text) = dir.told(&["convert", "cube.f3d", "--to", "step"]);
    assert_eq!(code, 0, "{text}");
    assert_has(&text, &["Wrote cube.step", "unsupported"]);
    assert!(!text.contains("Unsupported"), "{text}");

    // read-only output extensions point to feruscad export
    let (code, text) = dir.told(&["convert", "box.step", "-o", "out.f3d"]);
    assert_eq!(code, 2, "{text}");
    assert_has(&text, &["bad_command", "feruscad export --f3d"]);
    let (code, text) = dir.told(&["convert", "box.step", "-o", "out.iam"]);
    assert_eq!(code, 2, "{text}");
    assert_has(&text, &["bad_command", "--to ipt", "feruscad export --ipt"]);
}
