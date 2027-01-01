//! Clearance at input boundaries, at rest and throughout a slide.

use std::{fs, process::Command};

use feruscad::motion_certificate::{Certificate, verify};
use serde_json::{Value, json};

fn run(model: &str, command: &str, args: &[&str], exit: i32) -> Value {
    let dir = tempfile::tempdir().unwrap();
    run_in(dir.path(), model, command, args, exit)
}

fn run_in(dir: &std::path::Path, model: &str, command: &str, args: &[&str], exit: i32) -> Value {
    fs::write(dir.join("model.fcad"), model).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_feruscad"))
        .current_dir(dir)
        .args([command, "model.fcad", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.stderr.is_empty(), "{output:?}");
    let report: Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {output:?}"));
    assert_eq!(output.status.code(), Some(exit), "{report}");
    report
}

fn answer<'a>(result: &'a Value, id: &str) -> &'a Value {
    result["report"]["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("missing {id}"))
}

fn short_gap_inputs() -> Value {
    json!([{"name": "pitch", "value": "3"}, {"name": "reach", "value": "2"}])
}

const JAWS: &str = r#"
/// Fixed jaw position
input pitch: Int = 4 in 3..=4
/// Moving jaw extension
input reach: Int = 1 in 1..=2

fn build() -> Result<Design> {
    let jaw = box(width: 6mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let left = part("left", jaw, place: (reach * 1mm, 0mm, 0mm))?
    let right = part("right", jaw, place: (6mm + pitch * 1mm, 0mm, 0mm))?
    design(parts: [left, right], fits: [clearance(left, right, gap: 3mm, within: 1.1mm)?])
}
"#;

fn guarded_jaws() -> String {
    JAWS.replace(
        "fn build",
        r#"require pitch >= reach + 2, "reserve two steps between jaws"

fn build"#,
    )
}

#[test]
fn a_rule_preempts_the_clearance_failure_and_accepts_the_boundary() {
    let model = guarded_jaws();
    let nominal = run(&model, "check", &["pitch=3", "reach=1"], 0);
    assert_eq!(nominal["ok"], true);

    let rejected = run(&model, "check", &["pitch=3", "reach=2"], 1);
    assert_eq!(rejected["problems"][0]["code"], "broken_rule");
    assert_eq!(rejected["report"], Value::Null);
    assert_eq!(rejected["parts"], json!([]));
    let rule = &rejected["broken_rules"][0];
    assert_eq!(rule["text"], "pitch >= reach + 2");
    assert_eq!(rule["reason"], "reserve two steps between jaws");
    assert_eq!(rule["values"], short_gap_inputs());

    let fixed = run(&model, "check", &["pitch=4", "reach=2"], 0);
    assert_eq!(answer(&fixed, "clearance:left+right")["measured"], "2mm");
}

#[test]
fn all_sizes_finds_the_only_short_gap_and_accepts_a_wider_spacing() {
    let nominal = run(JAWS, "check", &[], 0);
    assert_eq!(nominal["ok"], true);
    let bad = run(JAWS, "check", &["--all-sizes"], 1);
    let ranges = &bad["ranges"];
    assert_eq!(ranges["proven"].as_array().unwrap().len(), 3);
    assert_eq!(ranges["failed"].as_array().unwrap().len(), 1);
    let witness = &ranges["failed"][0]["counterexamples"][0];
    assert_eq!(witness["inputs"], short_gap_inputs());
    assert_eq!(witness["problems"][0]["code"], "clearance:left+right");
    assert!(
        witness["problems"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("1mm (should be from 1.9mm to 4.1mm)")
    );

    let wider = JAWS.replace("6mm + pitch", "7mm + pitch");
    let good = run(&wider, "check", &["--all-sizes"], 0);
    assert_eq!(good["ranges"]["all_proven"], true);
    assert_eq!(good["ranges"]["builds"], 4);
    assert_eq!(good["ranges"]["failed"], json!([]));
}

#[test]
fn excluded_corner_does_not_mask_a_feasible_clearance_failure() {
    let model = guarded_jaws();
    let good = run(&model, "check", &["--ends"], 0);
    let together = &good["ends"]["together"];
    assert_eq!(together["pairs_ruled_out"], 1);
    assert_eq!(together["builds"], 0);
    let skipped = &together["sets"][0];
    assert_eq!(skipped["result"], "ruled_out");
    assert_eq!(skipped["sizes"], short_gap_inputs());
    let alone = good["ends"]["alone"].as_array().unwrap();
    assert_eq!(alone.len(), 2);
    assert!(alone.iter().all(|case| case["result"] == "holds"));

    let stricter = model.replace("within: 1.1mm", "within: 0.6mm");
    let bad = run(&stricter, "check", &["--ends"], 1);
    let failed = &bad["ends"]["alone"][0];
    assert_eq!(failed["sizes"], json!([{"name": "pitch", "value": "3"}]));
    assert_eq!(failed["result"], "fails");
    assert_eq!(answer(failed, "clearance:left+right")["verdict"], "fails");

    let all = run(&model, "check", &["--all-sizes"], 1);
    assert_eq!(all["ranges"]["proven"].as_array().unwrap().len(), 3);
    let failed = all["ranges"]["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0]["counterexamples"][0]["inputs"],
        short_gap_inputs()
    );
    assert_eq!(
        failed[0]["counterexamples"][0]["problems"][0]["code"],
        "broken_rule"
    );
}

#[test]
fn a_quarter_millimeter_shift_breaks_only_the_tight_setting() {
    let assertions = r#"
test "tight setting" {
    given pitch = 3
    holds
    gap between "left" and "right" at least 2mm
}

test "open setting" {
    holds
    gap between "left" and "right" at least 2.5mm
}
"#;
    let model = JAWS.replace("within: 1.1mm", "within: 1.5mm") + assertions;
    let good = run(&model, "test", &[], 0);
    assert_eq!(
        good["counts"],
        json!({"pass": 2, "fail": 0, "not_clear": 0})
    );

    let shifted = model.replace("6mm + pitch", "5.75mm + pitch");
    let bad = run(&shifted, "test", &[], 1);
    assert_eq!(bad["counts"], json!({"pass": 1, "fail": 1, "not_clear": 0}));
    let tight = &bad["tests"][0];
    assert_eq!(tight["name"], "tight setting");
    assert_eq!(tight["status"], "fail");
    assert_eq!(tight["findings"].as_array().unwrap().len(), 1);
    assert_eq!(tight["findings"][0]["code"], "measurement");
    assert_eq!(
        tight["findings"][0]["message"],
        "measured 1.75mm, expected at least 2mm"
    );
    assert_eq!(bad["tests"][1]["name"], "open setting");
    assert_eq!(bad["tests"][1]["status"], "pass");
}

const SLIDE: &str = r#"
/// Distance between centers at rest
input offset: Length = 18mm in 16mm..=20mm

fn build() -> Result<Design> {
    let block = box(width: 6mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let cart = part("cart", block)?
    let stop = part("stop", block, place: (offset, 0mm, 0mm))?
    let travel = slide_clearance(moving: cart, still: stop, along: X, from: 0mm, to: 8mm, gap: 3mm)?
    design(parts: [cart, stop], fits: [clearance(cart, stop, gap: 12mm, within: 3mm)?], requirements: [travel])
}
"#;

fn millimeters(value: &str) -> f64 {
    value.strip_suffix("mm").unwrap().trim().parse().unwrap()
}

#[test]
fn a_proven_rest_gap_does_not_prove_the_whole_continuous_range() {
    let stricter = SLIDE.replace(
        "    let travel",
        r#"    require cart.box_gap(stop)? >= 10mm, "room for travel"
    let travel"#,
    );
    let model = stricter.replace("gap: 3mm", "gap: 1mm");
    let report = run(&model, "check", &["--all-sizes"], 0);
    let ranges = &report["ranges"];
    assert_eq!(ranges["all_proven"], false);
    assert_eq!(ranges["proven"], json!([]));
    let sampled = ranges["sampled"].as_array().unwrap();
    assert!(!sampled.is_empty());
    for region in sampled {
        assert_eq!(region["evidence"], "sampled");
        assert!(region["samples"].as_u64().unwrap() > 0);
        let guard = &region["guards"][0];
        assert_eq!(guard["condition"], "cart.box_gap(stop)? >= 10mm");
        assert_eq!(guard["verdict"], "proven");
        assert_eq!(guard["evidence"], "proof");
    }

    let bad = run(&stricter, "check", &["--all-sizes"], 1);
    let witness = &bad["ranges"]["failed"][0]["counterexamples"][0];
    assert_eq!(witness["problems"][0]["code"], "motion:cart+stop");
    let input = &witness["inputs"][0];
    assert_eq!(input["name"], "offset");
    let offset = millimeters(input["value"].as_str().unwrap());
    assert!((16.0..=20.0).contains(&offset), "{witness}");
    // At full travel the gap is the offset minus the block width and stroke.
    assert!(offset - 6.0 - 8.0 < 3.0, "{witness}");
}

#[test]
fn a_short_gap_refutes_clearance_but_preserves_non_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let good = run_in(
        dir.path(),
        JAWS,
        "check",
        &["--certificate", "good.json"],
        0,
    );
    assert_eq!(good["certificate"]["certified"], 2);
    assert_eq!(answer(&good, "clearance:left+right")["evidence"], "bounded");
    assert_eq!(answer(&good, "body-width:left")["evidence"], "sampled");
    let bad = run_in(
        dir.path(),
        JAWS,
        "check",
        &["pitch=3", "reach=2", "--certificate", "bad.json"],
        1,
    );
    assert_eq!(answer(&bad, "clearance:left+right")["measured"], "1mm");
    let proof = &bad["certificate"];
    assert_eq!(proof["certified"], 1);
    assert_eq!(proof["refuted"], 1);
    assert_eq!(proof["unsupported"], 0);
    for (file, outcome) in [("good.json", "certified"), ("bad.json", "refuted")] {
        let cert: Value =
            serde_json::from_slice(&fs::read(dir.path().join(file)).unwrap()).unwrap();
        let claims = &cert["claims"];
        assert_eq!(claims[0]["claim"], "no_overlap");
        assert_eq!(claims[0]["outcome"], "certified");
        assert_eq!(claims[1]["claim"], "clearance");
        assert_eq!(claims[1]["min_gap_mm"], 1.9);
        assert_eq!(claims[1]["outcome"], outcome);
        if outcome == "refuted" {
            assert_eq!(claims[1]["witness"]["kind"], "near");
        }
    }
}

#[test]
fn the_stop_can_clear_the_parked_cart_but_not_its_whole_stroke() {
    let check = |offset: &str, exit| {
        run(
            SLIDE,
            "check",
            &[offset, "--certificate", "rest.json", "--certify-motion"],
            exit,
        )
    };
    let good = check("offset=18mm", 0);
    assert_eq!(good["certificate"]["certified"], 2);
    assert_eq!(answer(&good, "motion:cart+stop")["measured"], "4mm");
    let motion = &good["motion_certificates"][0];
    assert_eq!(motion["status"], "certified");
    assert_eq!(motion["gap_mm"], 3);
    let proof = &motion["certificate"];
    assert_eq!(proof["claim"]["range"], json!([0, 8]));
    let certificate: Certificate = serde_json::from_value(proof.clone()).unwrap();
    assert_eq!(certificate.pairs.len(), 1);
    assert!(verify(&certificate));
    let mut tampered = certificate.clone();
    tampered.pairs[0].spans.clear();
    assert!(
        !verify(&tampered),
        "replay accepted a stroke without proof spans"
    );
    assert_eq!(
        good["report"]["procedure_coverage"]["motion_certificates_verified"],
        1
    );

    let bad = check("offset=16mm", 1);
    assert_eq!(bad["certificate"]["certified"], 2);
    assert_eq!(answer(&bad, "clearance:cart+stop")["measured"], "10mm");
    let travel = answer(&bad, "motion:cart+stop");
    assert_eq!(travel["verdict"], "fails");
    assert_eq!(travel["limits"], "at least 3mm");
    let motion = &bad["motion_certificates"][0];
    assert_eq!(motion["status"], "not_clear");
    let reason = motion["reason"].as_str().unwrap();
    let (_, gap) = reason.split_once("the measured gap is ").unwrap();
    // The cart stops 2 mm from the stop at full stroke.
    assert!((2.0 - 1e-6..3.0).contains(&millimeters(gap)), "{reason}");
    assert!(motion.get("certificate").is_none());
    assert_eq!(
        bad["report"]["procedure_coverage"]["motion_certificates_verified"],
        0
    );
}
