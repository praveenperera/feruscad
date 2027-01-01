//! Toolpath checks from the command line, with and without enough evidence

#[path = "shared/folder.rs"]
mod folder;

use std::fmt::Write as _;
use std::fs;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

const PLATE: &str = "M83
; CHANGE_LAYER
; Z_HEIGHT: 0.2
; LAYER_HEIGHT: 0.2
; printing object part_a
; FEATURE: Outer wall
G0 X2.2 Y0
G3 I-2.2 J0 E1
G0 X6 Y-1
G1 Y1 E1
; stop printing object part_a
; printing object part_b
G0 X7 Y-1
G1 Y1 E1
; stop printing object part_b
;TYPE:Support
G0 X9 Y-1
G1 Y1 E1
";

const CHECKS: &str = r#"{
    "bores": [{"name":"axle","center_xy":[0,0],"nominal_diameter_mm":4,
               "min_clear_diameter_mm":3.5,"z_range":[0.2,0.2]}],
    "walls": [{"name":"fin","probe":{"segment":[[5.7,0],[6.3,0]]},
               "min_wall_lines":1,"z_range":[0.2,0.2]}],
    "clearances": [{"name":"slide","object_a":"part_a","object_b":"part_b",
                    "min_gap_mm":0.2,"z_range":[0.2,0.2]}],
    "support":true
}"#;

const EXPECT: [&str; 2] = ["--expect", "checks.json"];

fn plate(name: &str, code: &str, checks: &str) -> Folder {
    Folder::new(name, &[("plate.gcode", code), ("checks.json", checks)])
}

fn answer(folder: &Folder, options: &[&str], expected: i32) -> Value {
    let (exit, text) =
        folder.told(&[&["check-toolpath", "plate.gcode", "--json"], options].concat());
    assert_eq!(exit, expected, "{text}");
    assert_eq!(text.lines().count(), 1, "{text}");
    let result: Value = serde_json::from_str(&text).expect("one JSON object");
    assert_eq!(result["ok"], expected == 0);
    if expected != 2 {
        assert_eq!(result["passed"], expected == 0);
        assert!(result["findings"].is_array());
        assert!(result["uncheckable"].is_array());
    }
    result
}

fn only_finding(
    result: &Value,
    kind: &str,
    name: &str,
    layer: usize,
    z: f64,
    measured: f64,
    required: f64,
) {
    assert_eq!(result["uncheckable"], json!([]));
    let findings = result["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{result}");
    let hit = &findings[0];
    assert_eq!(hit["kind"], kind);
    assert_eq!(hit["feature_name"], name);
    assert_eq!(hit["layer_index"], layer);
    assert_eq!(hit["z_mm"], z);
    assert!((hit["measured_mm"].as_f64().unwrap() - measured).abs() < 1e-8);
    assert_eq!(hit["required_mm"].as_f64(), Some(required));
}

#[test]
fn all_four_checks_pass_on_one_layer() {
    let folder = plate("toolpath-pass", PLATE, CHECKS);
    let result = answer(&folder, &EXPECT, 0);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["uncheckable"], json!([]));
    let coverage = &result["coverage"];
    assert_eq!(coverage["total_layers"], 1);
    assert!(coverage["total_segments"].as_u64().unwrap() > 20);
    assert_eq!(coverage["fallback_widths"], coverage["total_segments"]);
    assert_eq!(coverage["object_labels"], true);
    assert_eq!(coverage["feature_comments"], true);
    assert_eq!(coverage["layer_markers"], true);
    assert_eq!(coverage["uncertain_extrusion"], Value::Null);
    let (exit, text) = folder.told(&["check-toolpath", "plate.gcode", "--support"]);
    assert_eq!(exit, 0);
    assert_has(&text, &["PASS", "layers: 1", "segments:", "fallback width"]);
}

#[test]
fn the_guide_example_passes_on_an_orcaslicer_print() {
    let code = include_str!("../../files/tests/gcode/purge.gcode");
    let folder = Folder::new("toolpath-guide", &[("plate.gcode", code)]);
    let (exit, guide) = folder.told(&["guide", "toolpath-check.md#expectations"]);
    assert_eq!(exit, 0, "{guide}");
    let (_, example) = guide.split_once("```json").expect("a JSON example");
    let (checks, _) = example.split_once("```").unwrap();
    fs::write(folder.0.join("checks.json"), checks).unwrap();
    let result = answer(&folder, &EXPECT, 0);
    assert_eq!(result["coverage"]["custom_segments"], 2);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["uncheckable"], json!([]));
}

#[test]
fn a_track_in_the_bore_reduces_its_clear_diameter() {
    let code = PLATE.replace("G0 X6", "G0 X-1 Y1.5\nG1 X1 E1\nG0 X6");
    let folder = plate("toolpath-bore", &code, CHECKS);
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "shrunk_bore", "axle", 1, 0.2, 2.58, 3.5);
    assert_eq!(result["findings"][0]["location_xy"], json!([0, 0]));
}

#[test]
fn wall_lines_use_the_default_then_the_file_then_the_flag() {
    let checks = CHECKS.replace("\"min_wall_lines\":1", "\"min_wall_lines\":2");
    let folder = plate("toolpath-wall", PLATE, &checks);
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "too_few_wall_lines", "fin", 1, 0.2, 0.42, 0.84);
    assert_eq!(result["findings"][0]["measured_lines"], 1);
    assert_eq!(result["findings"][0]["required_lines"], 2);
    assert_eq!(result["findings"][0]["location_xy"], json!([6, 0]));
    let (exit, text) = folder.told(&["check-toolpath", "plate.gcode", "--expect", "checks.json"]);
    assert_eq!(exit, 1);
    assert_has(
        &text,
        &[
            "FAIL",
            "too_few_wall_lines for fin",
            "layer 1",
            "Z 0.2 mm",
            "XY [6, 0]",
            "measured 0.42 mm, required 0.84 mm",
            "1 of 2 wall lines",
        ],
    );
    let checks = checks.replace("\"support\":true", "\"fallback_width_mm\":0.5");
    fs::write(folder.0.join("checks.json"), checks).unwrap();
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "too_few_wall_lines", "fin", 1, 0.2, 0.5, 1.0);
    let result = answer(
        &folder,
        &["--expect", "checks.json", "--fallback-width", "0.3"],
        1,
    );
    only_finding(&result, "too_few_wall_lines", "fin", 1, 0.2, 0.3, 0.6);
}

#[test]
fn the_signed_gap_distinguishes_a_narrow_gap_from_fused_parts() {
    let folder = plate("toolpath-gap", &PLATE.replace("X7", "X6.5"), CHECKS);
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "narrow_gap", "slide", 1, 0.2, 0.08, 0.2);
    fs::write(folder.0.join("plate.gcode"), PLATE.replace("X7", "X6.35")).unwrap();
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "fused", "slide", 1, 0.2, -0.07, 0.2);
}

#[test]
fn missing_object_labels_do_not_hide_measured_failures() {
    let code = PLATE.replace("printing object part_b", "printing object other");
    let checks = CHECKS
        .replace("\"min_wall_lines\":1", "\"min_wall_lines\":2")
        .replace("\"center_xy\":[0,0]", "\"center_xy\":[30,0]");
    let folder = plate("toolpath-mixed", &code, &checks);
    let result = answer(&folder, &EXPECT, 1);
    assert_eq!(result["findings"][0]["kind"], "missing_bore_wall");
    assert_eq!(result["findings"][1]["kind"], "too_few_wall_lines");
    let reason = &result["uncheckable"][0];
    assert_eq!(reason["kind"], "object_labels");
    assert_eq!(reason["feature_name"], "slide");
    assert_eq!(reason["layer_index"], 1);
    let (exit, text) = folder.told(&["check-toolpath", "plate.gcode", "--expect", "checks.json"]);
    assert_eq!(exit, 1);
    assert_has(
        &text,
        &[
            "findings: 2, uncheckable: 1",
            "missing_bore_wall for axle",
            "too_few_wall_lines for fin",
            "uncheckable object_labels: slide, layer 1: one of the two objects has no plastic here",
        ],
    );
    fs::write(
        folder.0.join("plate.gcode"),
        PLATE.replace("printing object", "object"),
    )
    .unwrap();
    let result = answer(&folder, &EXPECT, 1);
    let message = result["uncheckable"][0]["message"].as_str().unwrap();
    assert_has(message, &["the file names no objects", "`Label objects`"]);
}

#[test]
fn support_inside_a_sealed_box_fails_alone_or_with_a_wall_check() {
    let mut code = String::from("M83\n; line_width = 0.45\n");
    for z in ["0.2", "0.4", "0.6"] {
        writeln!(code, ";CHANGE_LAYER\n; Z_HEIGHT: {z}\n; FEATURE: Outer wall\nG0 X0 Y0\nG1 X4 E1\nG1 Y4 E1\nG1 X0 E1\nG1 Y0 E1").unwrap();
        if z == "0.4" {
            code.push_str(";TYPE:Support\nG0 X1 Y2\nG1 X3 E1\n");
        } else {
            code.push_str(";TYPE:Solid infill\n");
            for i in 0..=10 {
                writeln!(code, "G0 X0 Y{:.1}\nG1 X4 E1", f64::from(i) * 0.4).unwrap();
            }
        }
    }
    let checks = r#"{"support":false,"walls":[{"name":"side","probe":{"point":[0,2]},
                       "min_wall_lines":1,"z_range":[0.2,0.6]}]}"#;
    let folder = plate("toolpath-box", &code, checks);
    let result = answer(&folder, &EXPECT, 0);
    assert_eq!(result["coverage"]["total_layers"], 3);
    for args in [
        &["--support"][..],
        &["--expect", "checks.json", "--support"],
    ] {
        let result = answer(&folder, args, 1);
        only_finding(&result, "trapped_support", "support", 2, 0.4, 0., 0.2);
    }
    fs::write(folder.0.join("checks.json"), r#"{"support":true}"#).unwrap();
    let result = answer(&folder, &EXPECT, 1);
    only_finding(&result, "trapped_support", "support", 2, 0.4, 0., 0.2);
}

#[test]
fn unclassified_plastic_and_uncertain_extrusion_are_no_pass() {
    let folder = plate("toolpath-unknown", "G1 X10 Z.2 E1", "{}");
    let result = answer(&folder, &["--support"], 1);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["coverage"]["unknown_features"], 1);
    assert_eq!(result["coverage"]["feature_comments"], false);
    let reason = &result["uncheckable"][0];
    assert_eq!(reason["kind"], "feature_labels");
    assert_eq!(reason["feature_name"], "support");
    assert_eq!(reason["layer_index"], 1);
    let (exit, text) = folder.told(&["check-toolpath", "plate.gcode", "--support"]);
    assert_eq!(exit, 1);
    assert_has(
        &text,
        &[
            "FAIL",
            "missing TYPE or FEATURE comments",
            "uncheckable feature_labels",
            "support, layer 1",
        ],
    );
    let uncertain = "; gcode_flavor = marlin\nG90\nM82\n;TYPE:Outer wall\nG0 X2.2 Y0 Z0.2\nG3 I-2.2 J0 E1\nG91\nG0 X-4.4\nG1 X4.4 E0.1\n";
    fs::write(folder.0.join("plate.gcode"), uncertain).unwrap();
    let result = answer(&folder, &["--support"], 1);
    assert_eq!(result["findings"], json!([]));
    assert_eq!(result["coverage"]["uncertain_extrusion"], 9);
    assert_eq!(result["uncheckable"][0]["kind"], "extrusion_mode");
    assert_eq!(result["uncheckable"][0]["line"], 9);
}

fn error(folder: &Folder, options: &[&str], code: &str, message: &str) {
    let result = answer(folder, options, 2);
    let problem = &result["problems"][0];
    assert_eq!(problem["code"], code, "{result}");
    assert_eq!(problem["severity"], "error");
    assert_has(problem["message"].as_str().unwrap(), &[message]);
    assert!(!problem["hint"].as_str().unwrap().is_empty());
}

#[test]
fn empty_or_invalid_checks_are_bad_commands() {
    let folder = plate("toolpath-input", PLATE, "{}");
    error(&folder, &[], "bad_command", "no toolpath checks");
    error(&folder, &EXPECT, "bad_command", "no toolpath checks");
    for (input, message) in [
        (
            r#"{"support":false,"bores":[]}"#.to_owned(),
            "no toolpath checks",
        ),
        (r#"{"support":true,"gap":0.2}"#.to_owned(), "unknown field"),
        ("[[],[],[],true]".to_owned(), "named fields"),
        (
            r#"{"bores":[["axle",[0,0],4,3.5,[0.2,0.2]]]}"#.to_owned(),
            "named fields",
        ),
        (
            CHECKS.replace("\"axle\"", "\"axle\",\"extra\":1"),
            "unknown field",
        ),
        (CHECKS.replace("[0.2,0.2]", "[0.4,0.2]"), "ordered finite Z"),
        (CHECKS.replace("3.5", "4.5"), "diameters"),
        (CHECKS.replace("[6.3,0]", "[5.7,0]"), "wall probe"),
        (CHECKS.replace("part_b", "part_a"), "distinct objects"),
        (
            r#"{"support":true,"fallback_width_mm":0}"#.to_owned(),
            "line width",
        ),
        ("{".to_owned(), "checks.json"),
    ] {
        fs::write(folder.0.join("checks.json"), input).unwrap();
        error(&folder, &EXPECT, "bad_command", message);
    }
    for width in ["0", "-1", "100.1", "NaN", "inf"] {
        error(
            &folder,
            &["--support", "--fallback-width", width],
            "bad_command",
            "line width",
        );
    }
}

#[test]
fn missing_oversized_and_malformed_files_fail_before_checks() {
    let folder = Folder::new("toolpath-files", &[]);
    error(&folder, &["--support"], "missing_file", "plate.gcode");
    error(&folder, &EXPECT, "missing_file", "checks.json");
    let path = folder.0.join("plate.gcode");
    fs::File::create(&path)
        .unwrap()
        .set_len((64 << 20) + 1)
        .unwrap();
    error(&folder, &["--support"], "missing_file", "larger than 64 MB");
    fs::write(&path, [0xff]).unwrap();
    error(&folder, &["--support"], "bad_file", "utf-8");
    fs::write(&path, "G1 X10 Z.2 E1\nG5 X1 E1\n").unwrap();
    error(
        &folder,
        &["--support"],
        "bad_file",
        "line 2: unsupported motion",
    );
}

#[test]
fn invalid_entries_name_their_slot_and_text_output_rounds_and_escapes_names() {
    let folder = plate(
        "toolpath-polish",
        PLATE,
        r#"{"walls":[{"name":"","probe":{"point":[0,0]},"min_wall_lines":0,"z_range":[0.2,0.2]}]}"#,
    );
    error(&folder, &EXPECT, "bad_command", "walls[0]");

    let control_name = r#"{"walls":[{"name":"w\n\u001b[2JPASS","probe":{"point":[50,50]},"min_wall_lines":1,"z_range":[0.2,0.2]}]}"#;
    fs::write(folder.0.join("checks.json"), control_name).unwrap();
    let (exit, out) = folder.told(&["check-toolpath", "plate.gcode", "--expect", "checks.json"]);
    assert_eq!(exit, 1);
    assert!(!out.contains('\x1b'), "raw escape leaked: {out:?}");
    assert_has(&out, &["missing_wall for \"w\\n\\u{1b}[2JPASS\""]);
    let json = answer(&folder, &EXPECT, 1);
    assert_eq!(json["findings"][0]["kind"], "missing_wall");
    assert_eq!(json["findings"][0]["feature_name"], "w\n\x1b[2JPASS");

    let extra = r#"{
        "bores": [
            {"name": "blocked", "center_xy": [2.2, 0], "nominal_diameter_mm": 4, "min_clear_diameter_mm": 3.5, "z_range": [0.2, 0.2]},
            {"name": "high", "center_xy": [0, 0], "nominal_diameter_mm": 4, "min_clear_diameter_mm": 3.5, "z_range": [0.2, 1.0]},
            {"name": "above", "center_xy": [0, 0], "nominal_diameter_mm": 4, "min_clear_diameter_mm": 3.5, "z_range": [2.0, 2.4]}
        ]
    }"#;
    fs::write(folder.0.join("checks.json"), extra).unwrap();
    let json = answer(&folder, &EXPECT, 1);
    let finding_kinds: Vec<&str> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert!(finding_kinds.contains(&"closed_bore"), "{json}");
    assert!(finding_kinds.contains(&"unprinted_height"), "{json}");
    let uncheckable_kinds: Vec<&str> = json["uncheckable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["kind"].as_str().unwrap())
        .collect();
    assert!(uncheckable_kinds.contains(&"no_layers"), "{json}");
}
