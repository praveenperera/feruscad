//! Cantilever flex-arm screening from `.fcad` models through `feruscad check` (text + JSON) and export.

#[path = "shared/folder.rs"]
mod folder;

use std::fs;

use folder::{Folder, assert_has};
use serde_json::Value;

const FILLETED_WITH_STOP: &str = r#"//! A clip with a filleted cantilever arm and a travel stop

/// Free length of the cantilever arm
input arm_len: Length = 20mm in 10mm..=40mm

fn build() -> Result<Design> {
    let body = box(width: arm_len, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: arm_len,
        thickness: 1mm,
        deflection: 1.5mm,
        allowed_strain: 0.015,
        max_travel: 2.5mm,
        root_fillet: 0.5mm,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;

const OVER_TRAVEL_FAILS: &str = r#"//! A clip whose nominal engagement fits but unstopped relief gap over-deflects the arm

/// Maximum travel allowed by the relief gap
input relief: Length = 3.5mm in 1.5mm..=6mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: 20mm,
        thickness: 1mm,
        deflection: 1.5mm,
        allowed_strain: 0.012,
        max_travel: relief,
        root_fillet: 0.5mm,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;

const SHARP_AND_UNSTOPPED: &str = r#"//! A clip missing both root fillet and over-travel stop

/// Arm thickness
input thick: Length = 1mm in 0.8mm..=2mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: 20mm,
        thickness: thick,
        deflection: 1.5mm,
        allowed_strain: 0.015,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;

const KT_CONCENTRATION_FAILS: &str = r#"//! A clip where nominal strain fits 0.8% but small root fillet K_t pushes concentrated strain over limit

/// Root fillet radius
input fillet_r: Length = 0.1mm in 0.05mm..=1mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: 20mm,
        thickness: 1mm,
        deflection: 1.5mm,
        allowed_strain: 0.008,
        max_travel: 1.5mm,
        root_fillet: fillet_r,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;

const TWO_LABELED_ARMS: &str = r#"//! A clip carrying two distinct cantilever flex arms on one part

/// Free length of both arms
input arm_len: Length = 20mm in 15mm..=30mm

fn build() -> Result<Design> {
    let body = box(width: arm_len, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let left = cantilever_flex(
        clip,
        length: arm_len,
        thickness: 1mm,
        deflection: 1.5mm,
        allowed_strain: 0.015,
        max_travel: 2mm,
        root_fillet: 0.5mm,
        label: "left-arm",
    )?
    let right = cantilever_flex(
        clip,
        length: arm_len,
        thickness: 1mm,
        deflection: 1.2mm,
        allowed_strain: 0.015,
        max_travel: 1.8mm,
        root_fillet: 0.4mm,
        label: "right-arm",
    )?
    design(parts: [clip], requirements: [left, right])
}
"#;

const STUBBY_OR_OVERDEFLECTED: &str = r#"//! A clip testing beam aspect ratio and small-deflection bounds

/// Free length
input arm_len: Length = 5mm in 4mm..=25mm
/// Nominal tip travel
input travel: Length = 0.2mm in 0.1mm..=6mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: arm_len,
        thickness: 2mm,
        deflection: travel,
        allowed_strain: 0.05,
        max_travel: travel,
        root_fillet: 0.5mm,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;

fn check_flex(folder: &Folder, args: &[&str]) -> (i32, String, Value) {
    let cmd = [&["check"], args].concat();
    let (exit, text) = folder.told(&cmd);
    let (same, json_text) = folder.told(&[&cmd[..], &["--json"]].concat());
    assert_eq!(
        exit, same,
        "text vs json exit mismatch:\n{text}\n{json_text}"
    );
    let json: Value = serde_json::from_str(&json_text).expect("valid JSON");
    let answers = json["report"]["answers"].as_array().expect("answers array");
    let flex = answers
        .iter()
        .find(|a| a.get("cantilever_flex").is_some())
        .expect("cantilever_flex answer")
        .clone();
    (exit, text, flex)
}

#[test]
fn filleted_arm_with_stop_passes_screening_and_exports_structured_json() {
    let folder = Folder::new("flex-pass", &[("clip.fcad", FILLETED_WITH_STOP)]);
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "holds cantilever-flex:clip:",
            "K_t =",
            "Analytic screening only",
        ],
    );
    assert!(!text.contains("warns cantilever-flex"), "{text}");
    assert_eq!(answer["verdict"], "holds");
    assert_eq!(answer["is_warning"], false);
    assert_eq!(answer["evidence"], "bounded");
    let cf = &answer["cantilever_flex"];
    assert_eq!(cf["length_mm"], 20.0);
    assert_eq!(cf["thickness_mm"], 1.0);
    assert_eq!(cf["deflection_mm"], 1.5);
    assert_eq!(cf["max_travel_mm"], 2.5);
    assert_eq!(cf["root_fillet_mm"], 0.5);
    assert_eq!(cf["root_transition"], "filleted");
    assert_eq!(cf["fillet_ratio"], 0.5);
    assert!(cf["k_t"].as_f64().unwrap() > 1.25 && cf["k_t"].as_f64().unwrap() < 1.32);
    assert_eq!(cf["nominal_strain"], 0.005625);
    assert_eq!(cf["max_travel_strain"], 0.009375);
    assert!(cf["nominal_concentrated_strain"].as_f64().unwrap() > 0.007);
    assert!(cf["max_travel_concentrated_strain"].as_f64().unwrap() > 0.011);
    assert_eq!(cf["governing_strain"], cf["max_travel_concentrated_strain"]);
    assert_eq!(cf["failing_travel"], Value::Null);
    assert_eq!(cf["basis"], "analytic_screening");
    assert_eq!(cf["overtravel_unchecked"], false);
    assert_eq!(cf["requires_physical_test"], true);

    // Export writes matching structured cantilever_flex into report.json
    let (exp_exit, exp_text) = folder.told(&["export", "clip.fcad", "--viewer-only"]);
    assert_eq!(exp_exit, 0, "{exp_text}");
    let raw = fs::read_to_string(folder.0.join("out/clip/report.json")).expect("report.json");
    let exported: Value = serde_json::from_str(&raw).expect("exported JSON");
    let exp_cf = exported["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|a| a.get("cantilever_flex"))
        .expect("cantilever_flex in report.json");
    assert_eq!(exp_cf["k_t"], cf["k_t"]);
    assert_eq!(exp_cf["governing_strain"], cf["governing_strain"]);
    assert_eq!(exp_cf["max_travel_mm"], 2.5);

    // Parametric CAD export records cantilever_flex cleanly without panicking
    let (f3d_exit, f3d_text) = folder.told(&[
        "export",
        "clip.fcad",
        "--f3d",
        "clip.f3d",
        "--cad-history",
        "allow-fixed",
    ]);
    assert_eq!(f3d_exit, 0, "{f3d_text}");
    assert!(folder.0.join("clip.f3d").is_file());
}

#[test]
fn nominal_pass_but_excessive_max_travel_fails_check() {
    let folder = Folder::new("flex-overtravel", &[("clip.fcad", OVER_TRAVEL_FAILS)]);
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "fails cantilever-flex:clip:",
            "maximum over-travel 3.5mm concentrated root strain",
            "exceeds allowable 0.012",
        ],
    );
    assert_eq!(answer["verdict"], "fails");
    let cf = &answer["cantilever_flex"];
    assert_eq!(cf["failing_travel"], "max_travel");
    assert!(cf["nominal_concentrated_strain"].as_f64().unwrap() < 0.012);
    assert!(cf["max_travel_concentrated_strain"].as_f64().unwrap() > 0.012);

    // Reducing the relief gap stop to 2.2 mm brings concentrated strain below 0.012
    let (ok_exit, ok_text, ok_answer) = check_flex(&folder, &["clip.fcad", "relief=2.2mm"]);
    assert_eq!(ok_exit, 0, "{ok_text}");
    assert_eq!(ok_answer["verdict"], "holds");
    assert_eq!(ok_answer["cantilever_flex"]["failing_travel"], Value::Null);
}

#[test]
fn sharp_root_and_missing_max_travel_emit_explicit_warnings() {
    let folder = Folder::new("flex-sharp", &[("clip.fcad", SHARP_AND_UNSTOPPED)]);
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "warns cantilever-flex:clip:",
            "sharp 90-degree root has unmodeled stress concentration",
            "manual over-travel is unstopped and unchecked",
            "with 1 warning",
        ],
    );
    assert_eq!(answer["verdict"], "holds");
    assert_eq!(answer["is_warning"], true);
    let cf = &answer["cantilever_flex"];
    assert_eq!(cf["root_transition"], "sharp");
    assert_eq!(cf["k_t"], Value::Null);
    assert_eq!(cf["root_fillet_mm"], Value::Null);
    assert_eq!(cf["nominal_concentrated_strain"], Value::Null);
    assert_eq!(cf["max_travel_mm"], Value::Null);
    assert_eq!(cf["overtravel_unchecked"], true);
}

#[test]
fn root_kt_concentration_fails_when_fillet_is_too_tight() {
    let folder = Folder::new("flex-kt", &[("clip.fcad", KT_CONCENTRATION_FAILS)]);
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "fails cantilever-flex:clip:",
            "nominal engagement 1.5mm concentrated root strain",
            "K_t =",
        ],
    );
    assert_eq!(answer["verdict"], "fails");
    assert_eq!(answer["cantilever_flex"]["failing_travel"], "nominal");
    assert!(
        answer["cantilever_flex"]["nominal_strain"]
            .as_f64()
            .unwrap()
            < 0.008
    );
    assert!(
        answer["cantilever_flex"]["nominal_concentrated_strain"]
            .as_f64()
            .unwrap()
            > 0.008
    );

    // Increasing root fillet to 0.5 mm reduces K_t enough to pass
    let (ok_exit, ok_text, ok_answer) = check_flex(&folder, &["clip.fcad", "fillet_r=0.5mm"]);
    assert_eq!(ok_exit, 0, "{ok_text}");
    assert_eq!(ok_answer["verdict"], "holds");
    assert_eq!(ok_answer["is_warning"], false);
}

#[test]
fn multiple_labeled_arms_get_distinct_answer_ids() {
    let folder = Folder::new("flex-labels", &[("clip.fcad", TWO_LABELED_ARMS)]);
    let (exit, text) = folder.told(&["check", "clip.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "holds cantilever-flex:clip/left-arm:",
            "holds cantilever-flex:clip/right-arm:",
        ],
    );
}

#[test]
fn stubby_and_overdeflected_arms_fail_check() {
    let folder = Folder::new("flex-bounds", &[("clip.fcad", STUBBY_OR_OVERDEFLECTED)]);
    // Stubby: L = 5mm < 3 * 2mm = 6mm
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["fails cantilever-flex:clip:", "less than 3 thicknesses"],
    );
    assert_eq!(answer["cantilever_flex"]["basis"], "beam_too_stubby");

    // Over-deflected: L = 20mm, travel = 5mm -> y/L = 0.25 > 0.20 (strain 0.0375 * K_t = 0.054 > 0.05 or 0.0375 with larger fillet)
    let (exit2, text2, answer2) =
        check_flex(&folder, &["clip.fcad", "arm_len=25mm", "travel=5.5mm"]);
    assert_eq!(exit2, 1, "{text2}");
    assert_has(&text2, &["fails cantilever-flex:clip:", "20%"]);
    assert_eq!(
        answer2["cantilever_flex"]["basis"],
        "outside_small_deflection_limit"
    );
}

#[test]
fn small_fillet_warns_and_invalid_max_travel_refuses() {
    let small_fillet = r#"//! Small root fillet below r/t = 0.05

/// Root fillet radius
input fillet_r: Length = 0.02mm in 0.01mm..=1mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: 20mm,
        thickness: 1mm,
        deflection: 1.0mm,
        allowed_strain: 0.02,
        max_travel: 1.0mm,
        root_fillet: fillet_r,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;
    let folder = Folder::new("flex-small-fillet", &[("clip.fcad", small_fillet)]);
    let (exit, text, answer) = check_flex(&folder, &["clip.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "warns cantilever-flex:clip:",
            "below 0.05",
            "with 1 warning",
        ],
    );
    assert_eq!(answer["is_warning"], true);
    assert_eq!(answer["cantilever_flex"]["root_transition"], "small_fillet");
    assert!(answer["cantilever_flex"]["k_t"].as_f64().unwrap() > 2.5);

    let bad_travel = r#"//! Invalid max_travel shorter than deflection

/// Travel stop
input stop: Length = 1mm in 0.5mm..=3mm

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let clip = part("clip", body)?
    let flex = cantilever_flex(
        clip,
        length: 20mm,
        thickness: 1mm,
        deflection: 1.5mm,
        allowed_strain: 0.02,
        max_travel: stop,
        root_fillet: 0.5mm,
    )?
    design(parts: [clip], requirements: [flex])
}
"#;
    let bad_folder = Folder::new("flex-bad-travel", &[("clip.fcad", bad_travel)]);
    let (bad_exit, bad_text) = bad_folder.told(&["check", "clip.fcad"]);
    assert_eq!(bad_exit, 1, "{bad_text}");
    assert_has(
        &bad_text,
        &["max_travel must be at least the nominal deflection"],
    );
}
