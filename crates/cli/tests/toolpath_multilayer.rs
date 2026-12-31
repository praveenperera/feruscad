//! Check the same plate before and after changing intermediate layers.

#[path = "shared/folder.rs"]
mod folder;

use std::fmt::Write as _;
use std::fs;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

const MODEL: &str = r#"//! A bored ring, sealed housing and sliding rail

fn build() -> Result<Design> {
    let outer = cylinder(radius: 3.2mm, height: 3mm, at: (0mm, 0mm, 0mm))?
    let bore = cylinder(radius: 2mm, height: 5mm, at: (0mm, 0mm, -1mm))?
    let stock = box(width: 6.4mm, depth: 6.4mm, height: 3mm, center: (9mm, 3mm, 1.5mm))?
    let cavity = box(width: 4mm, depth: 4mm, height: 0.6mm, center: (9mm, 3mm, 1.5mm))?
    let rail = box(width: 1.2mm, depth: 10.4mm, height: 3mm, center: (13.4mm, 3mm, 1.5mm))?
    design(parts: [part("ring", outer.cut(bore)?)?, part("housing", stock.cut(cavity)?)?, part("rail", rail)?])
}
"#;

const CHECKS: &str = r#"{
    "bores": [{"name":"axle","center_xy":[0,0],"nominal_diameter_mm":4,
               "min_clear_diameter_mm":3.5,"z_range":[0.2,3]}],
    "walls": [{"name":"rail","probe":{"segment":[[12.6,3],[14.2,3]]},
               "min_wall_lines":3,"z_range":[0.2,3]}],
    "clearances": [{"name":"housing to rail","object_a":"housing","object_b":"rail",
                    "min_gap_mm":0.2,"z_range":[0.2,3]}],
    "support":true
}"#;

#[derive(PartialEq)]
enum Fault {
    None,
    Bridge,
    Dropout,
    Fusion,
    Support,
}

fn gcode(fault: Fault) -> String {
    let mut code = String::from("M83\n; line_width = 0.4\n");
    for layer in 1..=15 {
        let z = f64::from(layer) / 5.0;
        writeln!(
            code,
            "; CHANGE_LAYER\n; Z_HEIGHT: {z}\n; LAYER_HEIGHT: 0.2\nG0 Z{z}"
        )
        .unwrap();
        code.push_str("; printing object ring\n; FEATURE: Outer wall\n");
        for r in [2.2, 2.6, 3.0] {
            writeln!(code, "G0 X{r} Y0\nG3 I-{r} J0 E1").unwrap();
        }
        if fault == Fault::Bridge && layer == 8 {
            code.push_str(";TYPE:Bridge\nG0 X-2.2 Y0\nG1 X2.2 E1\n");
        }
        code.push_str("; stop printing object ring\n");

        let fused = fault == Fault::Fusion && (8..=9).contains(&layer);
        code.push_str("; printing object housing\n; FEATURE: Outer wall\n");
        for (left, right, bottom, top) in [
            (6.0, 12.0, 0.0, 6.0),
            (6.4, 11.6, 0.4, 5.6),
            (6.8, 11.2, 0.8, 5.2),
        ] {
            writeln!(
                code,
                "G0 X{left} Y{bottom}\nG1 X{right} E1\nG1 Y{top} E1\nG1 X{left} E1\nG1 Y{bottom} E1"
            )
            .unwrap();
        }
        if fused {
            code.push_str("G0 X12.35 Y2\nG1 Y4 E1\n");
        }
        if !(7..=9).contains(&layer) {
            code.push_str(";TYPE:Solid infill\n");
            for row in 3..=12 {
                writeln!(code, "G0 X7.2 Y{:.1}\nG1 X10.8 E1", f64::from(row) * 0.4).unwrap();
            }
        } else if fault == Fault::Support && layer == 7 {
            code.push_str(";TYPE:Support\nG0 X8 Y3\nG1 X10 E1\n");
        }
        if layer == 1 {
            code.push_str(";TYPE:Support\nG0 X8 Y-1\nG1 X10 E1\n");
        }
        code.push_str("; stop printing object housing\n");

        code.push_str("; printing object rail\n; FEATURE: Outer wall\nG0 X13 Y-2\nG1 Y8 E1\n");
        if fault != Fault::Dropout || !(6..=8).contains(&layer) {
            code.push_str("G0 X13.8 Y-2\nG1 Y8 E1\n");
        }
        code.push_str("; FEATURE: Inner wall\nG0 X13.4 Y-2\nG1 Y8 E1\n");
        if fused {
            code.push_str("G0 X12.65 Y2\nG1 Y4 E1\n");
        }
        code.push_str("; stop printing object rail\n");
    }
    code
}

const COMMAND: [&str; 4] = ["check-toolpath", "plate.gcode", "--expect", "checks.json"];

fn report(folder: &Folder, code: &str, expected: i32) -> Value {
    fs::write(folder.0.join("plate.gcode"), code).unwrap();
    let (exit, text) = folder.told(&[&COMMAND[..], &["--json"]].concat());
    assert_eq!(exit, expected, "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
    let result: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(result["ok"], expected == 0);
    if exit != 2 {
        assert_eq!(result["passed"], expected == 0);
        assert_eq!(result["coverage"]["total_layers"], 15);
    }
    result
}

fn control(name: &str) -> Folder {
    let folder = Folder::new(name, &[("plate.fcad", MODEL), ("checks.json", CHECKS)]);
    let result = report(&folder, &gcode(Fault::None), 0);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["uncheckable"], json!([]));
    let coverage = &result["coverage"];
    for key in ["object_labels", "feature_comments", "layer_markers"] {
        assert_eq!(coverage[key], true, "{key}");
    }
    for key in [
        "fallback_widths",
        "inferred_heights",
        "unknown_features",
        "unlabeled_segments",
    ] {
        assert_eq!(coverage[key], 0, "{key}");
    }
    assert_eq!(coverage.get("uncertain_extrusion"), Some(&Value::Null));
    folder
}

fn findings(
    fault: Fault,
    kind: &str,
    feature: &str,
    layers: &[(usize, f64)],
    measured: f64,
    required: f64,
) -> Vec<Value> {
    let folder = control(kind);
    let result = report(&folder, &gcode(fault), 1);
    assert_eq!(result["uncheckable"], json!([]));
    let hits = result["findings"].as_array().unwrap();
    assert_eq!(hits.len(), layers.len(), "{result}");
    for (hit, &(layer, z)) in hits.iter().zip(layers) {
        assert_eq!(hit["kind"], kind);
        assert_eq!(hit["feature_name"], feature);
        assert_eq!(hit["layer_index"], layer);
        assert_eq!(hit["z_mm"], z);
        assert!(
            (hit["measured_mm"].as_f64().unwrap() - measured).abs() < 1e-8,
            "{hit}"
        );
        assert!(
            (hit["required_mm"].as_f64().unwrap() - required).abs() < 1e-8,
            "{hit}"
        );
    }
    hits.clone()
}

#[test]
fn intact_plate_passes_all_checks() {
    let folder = control("multilayer-intact");
    let (exit, text) = folder.told(&["check", "plate.fcad", "--json"]);
    assert_eq!(exit, 0, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["ok"], true);
    let (exit, text) = folder.told(&COMMAND);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["PASS  layers: 15", "findings: 0, uncheckable: 0"]);
}

#[test]
fn bridge_closes_only_the_middle_of_the_bore() {
    let hits = findings(Fault::Bridge, "closed_bore", "axle", &[(8, 1.6)], 0.0, 3.5);
    assert_eq!(hits[0]["location_xy"], json!([0, 0]));
}

#[test]
fn rail_loses_one_perimeter_for_three_layers() {
    let hits = findings(
        Fault::Dropout,
        "too_few_wall_lines",
        "rail",
        &[(6, 1.2), (7, 1.4), (8, 1.6)],
        0.8,
        1.2,
    );
    for hit in hits {
        assert_eq!(hit["measured_lines"], 2);
        assert_eq!(hit["required_lines"], 3);
        assert!((hit["location_xy"][0].as_f64().unwrap() - 13.4).abs() < 1e-8);
        assert_eq!(hit["location_xy"][1], 3);
    }
}

#[test]
fn opposing_beads_fuse_housing_and_rail_for_two_layers() {
    let hits = findings(
        Fault::Fusion,
        "fused",
        "housing to rail",
        &[(8, 1.6), (9, 1.8)],
        -0.1,
        0.2,
    );
    for hit in hits {
        assert_eq!(hit["location_xy"][0], 12.5);
    }
}

#[test]
fn support_on_the_cavity_floor_has_no_escape() {
    let hits = findings(
        Fault::Support,
        "trapped_support",
        "support",
        &[(7, 1.4)],
        0.0,
        0.2,
    );
    let xy = &hits[0]["location_xy"];
    assert!((7.8..=10.2).contains(&xy[0].as_f64().unwrap()));
    assert!((2.8..=3.2).contains(&xy[1].as_f64().unwrap()));
}

#[test]
fn missing_width_and_height_are_reported_on_a_pass() {
    let folder = control("multilayer-fallback");
    let code = gcode(Fault::None)
        .replace("; line_width = 0.4\n", "")
        .replace("; LAYER_HEIGHT: 0.2\n", "");
    let result = report(&folder, &code, 0);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["uncheckable"], json!([]));
    let coverage = &result["coverage"];
    let count = coverage["total_segments"].as_u64().unwrap();
    assert!(count > 0);
    assert_eq!(coverage["fallback_widths"], count);
    assert_eq!(coverage["inferred_heights"], count);
    let (exit, text) = folder.told(&COMMAND);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            &format!("segments with fallback width: {count}"),
            &format!("segments with inferred height: {count}"),
        ],
    );
}

#[test]
fn missing_rail_label_makes_only_layer_eight_inconclusive() {
    let folder = control("multilayer-label");
    let code = gcode(Fault::None);
    let (before, after) = code.split_once("G0 Z1.6\n").unwrap();
    let after = after.replacen("; printing object rail\n", "", 1);
    let result = report(&folder, &format!("{before}G0 Z1.6\n{after}"), 1);
    assert_eq!(result["coverage"]["unlabeled_segments"], 3);
    assert_eq!(result["findings"], json!([]));
    let reasons = result["uncheckable"].as_array().unwrap();
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0]["kind"], "object_labels");
    assert_eq!(reasons[0]["feature_name"], "housing to rail");
    assert_eq!(reasons[0]["layer_index"], 8);
}

#[test]
fn ambiguous_extrusion_on_layer_eight_prevents_a_pass() {
    let folder = control("multilayer-uncertain");
    let uncertain = gcode(Fault::Bridge).replace("G1 X2.2 E1\n", "G90\nG1 X2.2 E1\nM83\n");
    let line = uncertain.lines().position(|s| s == "G1 X2.2 E1").unwrap() + 1;
    let result = report(&folder, &uncertain, 1);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["coverage"]["uncertain_extrusion"], line);
    let reasons = result["uncheckable"].as_array().unwrap();
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0]["kind"], "extrusion_mode");
    assert_eq!(reasons[0]["line"], line);
    let (exit, text) = folder.told(&COMMAND);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "FAIL  layers: 15",
            &format!("uncheckable extrusion_mode: line {line}: uncertain extrusion"),
        ],
    );
}

#[test]
fn unsupported_motion_is_an_input_error() {
    let folder = control("multilayer-invalid");
    let invalid = gcode(Fault::None).replace("G0 Z1.6", "G5 Z1.6");
    let line = invalid.lines().position(|s| s == "G5 Z1.6").unwrap() + 1;
    let result = report(&folder, &invalid, 2);
    let problem = &result["problems"][0];
    assert_eq!(problem["code"], "bad_file");
    assert_eq!(problem["severity"], "error");
    assert_has(
        problem["message"].as_str().unwrap(),
        &[&format!("line {line}: unsupported motion")],
    );
}
