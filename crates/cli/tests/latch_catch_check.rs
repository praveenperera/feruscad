//! CLI integration tests for `.fcad` `latch_catch` checks and export.

use std::fs;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn run_cli(dir: &TempDir, args: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_feruscad"))
        .args(args)
        .current_dir(dir.path())
        .output()
        .expect("feruscad binary runs");
    let text = String::from_utf8([output.stdout, output.stderr].concat()).expect("utf-8 output");
    (output.status.code().expect("exit code"), text)
}

fn write_model(dir: &TempDir, name: &str, body: &str) {
    let source = format!(
        "//! Generic clip latch check fixture\n\n\
         /// Clip body width\n\
         input width: Length = 24mm in 16mm..=40mm\n\n\
         fn build() -> Result<Design> {{\n\
             let clip = part(\"clip\", box(width, depth: 12mm, height: 8mm, center: (0mm, 0mm, 4mm))?)?\n\
             {body}\n\
         }}\n"
    );
    fs::write(dir.path().join(name), source).expect("write fixture");
}

fn find_answer<'a>(json: &'a Value, id: &str) -> &'a Value {
    json["report"]["answers"]
        .as_array()
        .expect("answers array")
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("missing answer {id} in {json}"))
}

#[test]
fn pass_overlap_and_self_wedging_contact_text_and_json() {
    let dir = TempDir::new().unwrap();
    write_model(
        &dir,
        "pass.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 1.2mm,
                play: 0.25mm,
                wear: 0.05mm,
                min_effective: 0.4mm,
                root: (0mm, 0mm),
                contact: (20mm, -2mm),
                contact_normal: X.turned(-15deg, around: Z)?,
                open_direction: Y,
            )?
            design(parts: [clip], requirements: [catch])"#,
    );

    let (exit, text) = run_cli(&dir, &["check", "pass.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert!(text.contains("holds latch-catch:clip:"), "{text}");
    assert!(text.contains("contact self-wedging (ccw"), "{text}");
    assert!(!text.contains("warns latch-catch:clip"), "{text}");

    let (exit, raw_json) = run_cli(&dir, &["check", "pass.fcad", "--json"]);
    assert_eq!(exit, 0, "{raw_json}");
    let json: Value = serde_json::from_str(&raw_json).expect("valid json");
    assert_eq!(json["ok"], true);
    let answer = find_answer(&json, "latch-catch:clip");
    assert_eq!(answer["verdict"], "holds");
    assert_eq!(answer["is_warning"], false);
    assert_eq!(answer["latch_catch"]["nominal_overlap_mm"], 1.2);
    assert_eq!(answer["latch_catch"]["play_mm"], 0.25);
    assert_eq!(answer["latch_catch"]["nozzle_radius_mm"], 0.2);
    assert_eq!(answer["latch_catch"]["nozzle_from_printer"], true);
    assert_eq!(answer["latch_catch"]["wear_mm"], 0.05);
    assert_eq!(answer["latch_catch"]["effective_overlap_mm"], 0.7);
    assert_eq!(answer["latch_catch"]["overlap_status"], "sufficient");
    assert_eq!(answer["latch_catch"]["contact"]["action"], "self-wedging");
    assert_eq!(answer["latch_catch"]["contact"]["opening_sense"], "ccw");
}

#[test]
fn warn_friction_dependent_thin_overlap_and_zero_nozzle() {
    let dir = TempDir::new().unwrap();
    write_model(
        &dir,
        "friction_warn.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 1.0mm,
                play: 0.2mm,
                root: (0mm, 0mm),
                contact: (20mm, -2mm),
                contact_normal: X,
                open_direction: Y,
                friction: 0.25,
            )?
            design(parts: [clip], requirements: [catch])"#,
    );

    let (exit, text) = run_cli(&dir, &["check", "friction_warn.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert!(text.contains("warns latch-catch:clip:"), "{text}");
    assert!(text.contains("friction-dependent"), "{text}");
    assert!(text.contains("requires mu >= 0.1"), "{text}");

    let (exit, raw_json) = run_cli(&dir, &["check", "friction_warn.fcad", "--json"]);
    assert_eq!(exit, 0, "{raw_json}");
    let json: Value = serde_json::from_str(&raw_json).expect("valid json");
    assert_eq!(json["ok"], true);
    let answer = find_answer(&json, "latch-catch:clip");
    assert_eq!(answer["verdict"], "holds");
    assert_eq!(answer["is_warning"], true);
    assert_eq!(
        answer["latch_catch"]["contact"]["action"],
        "friction-dependent"
    );
    assert_eq!(answer["latch_catch"]["contact"]["required_friction"], 0.1);
    assert_eq!(
        answer["latch_catch"]["contact"]["frictionless_opening_arm_mm"],
        2.0
    );

    write_model(
        &dir,
        "thin_zero.fcad",
        r#"let thin = latch_catch(
                clip,
                nominal_overlap: 0.65mm,
                play: 0.25mm,
                label: "thin-tooth",
            )?
            let sharp = latch_catch(
                clip,
                nominal_overlap: 0.8mm,
                play: 0.2mm,
                nozzle_radius: 0mm,
                label: "zero-nozzle",
            )?
            design(parts: [clip], requirements: [thin, sharp])"#,
    );
    let (exit, raw_json) = run_cli(&dir, &["check", "thin_zero.fcad", "--json"]);
    assert_eq!(exit, 0, "{raw_json}");
    let json: Value = serde_json::from_str(&raw_json).expect("valid json");
    let thin = find_answer(&json, "latch-catch:clip/thin-tooth");
    assert_eq!(thin["verdict"], "holds");
    assert_eq!(thin["is_warning"], true);
    assert_eq!(thin["latch_catch"]["overlap_status"], "thin");

    let sharp = find_answer(&json, "latch-catch:clip/zero-nozzle");
    assert_eq!(sharp["verdict"], "holds");
    assert_eq!(sharp["is_warning"], true);
    assert_eq!(sharp["latch_catch"]["nozzle_radius_mm"], 0.0);
    assert_eq!(sharp["latch_catch"]["nozzle_from_printer"], false);
}

#[test]
fn fail_eroded_overlap_and_curved_opening_moment() {
    let dir = TempDir::new().unwrap();
    write_model(
        &dir,
        "eroded.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 0.5mm,
                play: 0.25mm,
                wear: 0.1mm,
                min_effective: 0.3mm,
            )?
            design(parts: [clip], requirements: [catch])"#,
    );

    let (exit, text) = run_cli(&dir, &["check", "eroded.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert!(text.contains("fails latch-catch:clip:"), "{text}");
    assert!(text.contains("shortfall 0.35mm"), "{text}");

    let (exit, raw_json) = run_cli(&dir, &["check", "eroded.fcad", "--json"]);
    assert_eq!(exit, 1, "{raw_json}");
    let json: Value = serde_json::from_str(&raw_json).expect("valid json");
    assert_eq!(json["ok"], false);
    let answer = find_answer(&json, "latch-catch:clip");
    assert_eq!(answer["verdict"], "fails");
    assert_eq!(answer["latch_catch"]["overlap_status"], "insufficient");
    assert_eq!(answer["latch_catch"]["effective_overlap_mm"], -0.05);
    assert_eq!(answer["latch_catch"]["shortfall_mm"], 0.35);

    write_model(
        &dir,
        "curved_open.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 1.5mm,
                play: 0.2mm,
                root: (0mm, 0mm),
                contact: (15mm, -10mm),
                contact_normal: X,
                open_direction: Y,
            )?
            design(parts: [clip], requirements: [catch])"#,
    );

    let (exit, text) = run_cli(&dir, &["check", "curved_open.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert!(text.contains("fails latch-catch:clip:"), "{text}");
    assert!(text.contains("contact opens under load"), "{text}");
    assert!(text.contains("undercut by >"), "{text}");

    let (exit, raw_json) = run_cli(&dir, &["check", "curved_open.fcad", "--json"]);
    assert_eq!(exit, 1, "{raw_json}");
    let json: Value = serde_json::from_str(&raw_json).expect("valid json");
    assert_eq!(json["ok"], false);
    let answer = find_answer(&json, "latch-catch:clip");
    assert_eq!(answer["verdict"], "fails");
    assert_eq!(
        answer["latch_catch"]["contact"]["action"],
        "opens-under-load"
    );
    assert_eq!(answer["latch_catch"]["contact"]["net_opening_arm_mm"], 10.0);
    assert_eq!(
        answer["latch_catch"]["contact"]["required_root_shift_mm"],
        10.0
    );
    assert!(
        answer["latch_catch"]["contact"]["required_undercut_deg"]
            .as_f64()
            .unwrap()
            > 33.6
    );
}

#[test]
fn labeled_catches_partial_contact_and_f3d_export() {
    let dir = TempDir::new().unwrap();
    write_model(
        &dir,
        "partial.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 1.0mm,
                play: 0.2mm,
                contact: (20mm, -2mm),
            )?
            design(parts: [clip], requirements: [catch])"#,
    );
    let (exit, text) = run_cli(&dir, &["check", "partial.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert!(
        text.contains("must all be supplied together"),
        "expected partial-contact rejection, got:\n{text}"
    );

    write_model(
        &dir,
        "out_of_plane.fcad",
        r#"let catch = latch_catch(
                clip,
                nominal_overlap: 1.0mm,
                play: 0.2mm,
                root: (0mm, 0mm),
                contact: (20mm, -2mm),
                contact_normal: Z,
                open_direction: Y,
            )?
            design(parts: [clip], requirements: [catch])"#,
    );
    let (exit, text) = run_cli(&dir, &["check", "out_of_plane.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert!(text.contains("XY bend plane"), "{text}");

    write_model(
        &dir,
        "dual_export.fcad",
        r#"let left = latch_catch(
                clip,
                nominal_overlap: 1.2mm,
                play: 0.2mm,
                root: (0mm, 0mm),
                contact: (20mm, -2mm),
                contact_normal: X.turned(-15deg, around: Z)?,
                open_direction: Y,
                label: "left",
            )?
            let right = latch_catch(
                clip,
                nominal_overlap: 1.1mm,
                play: 0.2mm,
                root: (0mm, 0mm),
                contact: (20mm, 2mm),
                contact_normal: X.turned(15deg, around: Z)?,
                open_direction: -Y,
                label: "right",
            )?
            design(parts: [clip], requirements: [left, right])"#,
    );

    let (exit, text) = run_cli(
        &dir,
        &[
            "export",
            "dual_export.fcad",
            "--f3d",
            "clip.f3d",
            "--out",
            "out",
        ],
    );
    assert_eq!(exit, 0, "{text}");
    assert!(dir.path().join("clip.f3d").is_file());

    let report_text = fs::read_to_string(dir.path().join("out/report.json")).unwrap();
    let report: Value = serde_json::from_str(&report_text).unwrap();
    let answers = report["answers"].as_array().unwrap();
    let left = answers
        .iter()
        .find(|a| a["id"] == "latch-catch:clip/left")
        .expect("left catch in report.json");
    let right = answers
        .iter()
        .find(|a| a["id"] == "latch-catch:clip/right")
        .expect("right catch in report.json");
    assert_eq!(left["verdict"], "holds");
    assert_eq!(left["latch_catch"]["contact"]["action"], "self-wedging");
    assert_eq!(right["verdict"], "holds");
    assert_eq!(right["latch_catch"]["contact"]["opening_sense"], "cw");
    assert_eq!(right["latch_catch"]["contact"]["action"], "self-wedging");
}
