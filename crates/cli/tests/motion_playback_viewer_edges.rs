//! Continuous travel, keeper clearance and ordered assembly in a viewer preview.

#[path = "shared/folder.rs"]
mod folder;

use std::fs;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

const SLIDE: &str = r#"//! A carriage retained by a removable keeper

/// Start of travel
input start: Length = 0mm in 0mm..=40mm
/// End of travel
input finish: Length = 40mm in 0mm..=40mm
/// Height of the underside of the bridge
input underside: Length = 7mm in 4mm..=12mm
/// Displacement within the keeper clearance
input lift: Length = 0mm in 0mm..=2mm
/// Fit the keeper last
input keeper_last: Bool = true

fn build() -> Result<Design> {
    let bridge = part("bridge", box(width: 4mm, depth: 16mm, height: 4mm, center: (20mm, 0mm, underside + 2mm))?)?
    let keeper = reference("keeper", box(width: 6mm, depth: 12mm, height: 2mm, center: (0mm, 0mm, 9mm))?)?
    let sled = part("sled", box(width: 8mm, depth: 8mm, height: 4mm, center: (0mm, 0mm, 4mm + lift))?)?
    let run = motion(start, finish)?.with_part(sled, [pushed_slide(X)])?.with_part(bridge)?.with_part(keeper)?
    let seat = insert_step(sled, -Z, 30mm)?
    let retain = insert_step(keeper, -Z, 20mm)?
    let steps = if keeper_last { [seat, retain] } else { [retain, seat] }
    design(
        parts: [bridge, keeper, sled],
        requirements: [
            assembly_order(base: [bridge], steps)?,
            run.keeps_clear(0.2mm)?,
            part_play(sled, along: X, at_least: finish - start)?,
            part_play(sled, along: Z, at_most: 2mm)?,
        ],
    )
}
"#;

const MOTION: &str = "motion:bridge+keeper+sled";
const ORDER: &str = "assembly-order:bridge+sled+keeper";
const TRAVEL: &str = "play:sled/+x/at-least";
const PLAY: &str = "play:sled/+z/at-most";

fn mechanism(name: &str) -> Folder {
    Folder::new(name, &[("slide.fcad", SLIDE)])
}

#[track_caller]
fn check(folder: &Folder, inputs: &[&str], expected: i32) -> Value {
    let args = [&["check", "slide.fcad", "--json"][..], inputs].concat();
    let (exit, text) = folder.told(&args);
    assert_eq!(exit, expected, "{args:?}: {text}");
    serde_json::from_str(&text).expect("check JSON")
}

#[track_caller]
fn answer<'a>(result: &'a Value, id: &str, verdict: &str) -> &'a Value {
    let answers = result["report"]["answers"].as_array().expect("answers");
    let found = answers
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("no {id} in {answers:?}"));
    assert_eq!(found["verdict"], verdict, "{found}");
    found
}

fn measured_mm(answer: &Value) -> f64 {
    answer["measured"]
        .as_str()
        .unwrap()
        .strip_suffix("mm")
        .unwrap()
        .parse()
        .unwrap()
}

fn bridge_collision(result: &Value) {
    let hit = answer(result, MOTION, "fails");
    assert_eq!(hit["measured"], "0mm");
    let text = hit["text"].as_str().unwrap();
    let contact = text.strip_prefix("from 0mm to 40mm, ").expect(text);
    let (parts, pose) = contact
        .split_once(" meet when the drive is at ")
        .expect(text);
    assert!(
        matches!(parts, "bridge and sled" | "sled and bridge"),
        "{text}"
    );
    let (at, _) = pose.split_once("mm").expect(text);
    let at: f64 = at.parse().unwrap();
    // The bridge begins at x = 18 and the sled extends 4 mm ahead of its center.
    assert!((13.9..14.1).contains(&at), "{text}");
    let stop = answer(result, TRAVEL, "fails");
    assert_eq!(stop["limits"], "at least 40mm");
    assert_has(stop["text"].as_str().unwrap(), &["meets bridge"]);
    assert!((measured_mm(stop) - at).abs() < 0.1, "{stop}");
    answer(result, ORDER, "holds");
}

#[test]
fn keeper_limits_lift_but_leaves_the_whole_stroke_clear() {
    let folder = mechanism("keeper-travel");
    let result = check(&folder, &["--certify-motion"], 0);
    let report = &result["report"];
    assert_eq!(report["counts"]["warnings"], 0);
    let coverage = &report["procedure_coverage"];
    assert_eq!(coverage["base_parts"], json!(["bridge"]));
    assert_eq!(coverage["ordered_parts"], json!(["sled", "keeper"]));
    assert_eq!(coverage["unlisted_parts"], json!([]));
    assert_eq!(coverage["short_stroke_steps"], json!([]));
    assert_eq!(coverage["motion_certificates_verified"], 1);
    let certificate = &result["motion_certificates"][0];
    assert_eq!(certificate["status"], "certified");
    let range = &certificate["certificate"]["claim"]["range"];
    assert_eq!(range[0].as_f64(), Some(0.0));
    assert_eq!(range[1].as_f64(), Some(40.0));
    let order = answer(&result, ORDER, "holds");
    assert_has(order["text"].as_str().unwrap(), &["2 steps"]);
    let run = answer(&result, MOTION, "holds");
    assert_eq!(run["limits"], "at least 0.2mm");
    assert!((0.99..1.01).contains(&measured_mm(run)));
    answer(&result, TRAVEL, "holds");
    let play = answer(&result, PLAY, "holds");
    assert_eq!(play["limits"], "at most 2mm");
    assert_eq!(play["measured"], "2mm");
    assert_has(play["text"].as_str().unwrap(), &["meets keeper"]);
}

#[test]
fn a_low_bridge_blocks_only_the_middle_of_the_stroke() {
    let folder = mechanism("low-bridge");
    for end in ["finish=5mm", "start=35mm"] {
        let result = check(&folder, &["underside=5mm", end], 0);
        answer(&result, MOTION, "holds");
    }
    bridge_collision(&check(&folder, &["underside=5mm"], 1));
    let clear = check(&folder, &["underside=9mm"], 0);
    answer(&clear, MOTION, "holds");
}

#[test]
fn fitting_the_keeper_first_blocks_the_second_insertion_only() {
    let folder = mechanism("keeper-first");
    let valid = check(&folder, &[], 0);
    answer(&valid, ORDER, "holds");
    let reversed = check(&folder, &["keeper_last=false"], 1);
    answer(&reversed, MOTION, "holds");
    assert_eq!(
        answer(&reversed, PLAY, "holds"),
        answer(&valid, PLAY, "holds")
    );
    let hit = answer(&reversed, "assembly-order:bridge+keeper+sled", "fails");
    assert_has(
        hit["text"].as_str().unwrap(),
        &[
            "step 2 does not work",
            "sled goes toward -z",
            "meets keeper",
        ],
    );
    assert!((7.9..8.1).contains(&measured_mm(hit)), "{hit}");
}

#[test]
fn lift_within_the_measured_play_can_jam_a_free_slide() {
    let folder = mechanism("lifted-slide");
    let nominal = check(&folder, &[], 0);
    let gap = measured_mm(answer(&nominal, MOTION, "holds"));
    let play = measured_mm(answer(&nominal, PLAY, "holds"));
    assert!(0.0 < gap && gap < play);
    let lift = (gap + play) / 2.0;
    let raised = check(&folder, &[&format!("lift={lift}mm")], 1);
    let remaining = measured_mm(answer(&raised, PLAY, "holds"));
    assert!((remaining + lift - play).abs() < 0.01);
    bridge_collision(&raised);
}

fn preview(folder: &Folder, out: &str, inputs: &[&str]) -> String {
    let args = [
        &["export", "slide.fcad", "--viewer-only", "--out", out][..],
        inputs,
    ]
    .concat();
    let (exit, text) = folder.told(&args);
    assert_eq!(exit, 0, "{text}");
    fs::read_to_string(folder.0.join(out).join("viewer.html")).unwrap()
}

fn payload<'a>(page: &'a str, marker: &str) -> &'a str {
    let (_, rest) = page.split_once(marker).expect(marker);
    rest.split_once(";\n").unwrap().0
}

fn scene(page: &str) -> Value {
    serde_json::from_str(payload(page, "var DATA = ")).unwrap()
}

#[test]
fn preview_maps_the_keeper_and_sled_to_their_scene_indices() {
    let folder = mechanism("keeper-scene");
    let page = preview(&folder, "view", &[]);
    let out = folder.0.join("view");
    let mut files: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name != ".print-files.json")
        .collect();
    files.sort();
    assert_eq!(files, ["report.json", "viewer.html"]);
    let report: Value =
        serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["is_preview"], true);
    assert_eq!(report["files"], json!([]));

    let data = scene(&page);
    let parts = data["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0]["name"], "bridge");
    assert_eq!(parts[1]["name"], "sled");
    let keeper = &parts[2];
    assert_eq!(keeper["name"], "keeper");
    assert_eq!(keeper["role"], "reference");
    assert_eq!(keeper.get("plate"), Some(&Value::Null));
    assert!(keeper["chunks"][0]["vc"].as_u64().unwrap() > 0);
    assert!(
        keeper["explode"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_f64().unwrap() != 0.0)
    );
    assert_eq!(
        data["tracks"],
        json!([
            {"kind":"assembly", "name":"Assembly order", "steps":[
                {"name":"sled", "parts":[1], "toward":[0.0,0.0,-1.0], "distance":30.0},
                {"name":"keeper", "parts":[2], "toward":[0.0,0.0,-1.0], "distance":20.0}
            ]},
            {"kind":"motion", "name":"sled", "from":0.0, "to":40.0, "unit":"mm",
             "movers":[{"parts":[1], "moves":[{"slide":{"along":[1.0,0.0,0.0], "ratio":1.0}}]}]}
        ])
    );
    assert_has(
        &page,
        &[
            "id=\"btnPlay\"",
            "id=\"trackSelect\"",
            "id=\"explodeRange\"",
            "id=\"btnHardware\"",
            "step.toward",
            "step.distance",
            "up: \"z\"",
            "up=y",
            "\"Ghost\"",
            "X-ray: see through",
        ],
    );
}

#[test]
fn repeated_previews_preserve_scene_and_mesh_bytes() {
    let folder = mechanism("repeat-keeper");
    let first = preview(&folder, "first", &[]);
    let second = preview(&folder, "second", &[]);
    for marker in ["var DATA = ", "var BIN_B64 = "] {
        let original = payload(&first, marker);
        assert!(original.len() > 2);
        assert_eq!(original, payload(&second, marker));
    }
    let short = scene(&preview(&folder, "short", &["finish=25mm"]));
    let full = scene(&first);
    assert_eq!(full["tracks"][1]["to"], 40.0);
    assert_eq!(short["tracks"][1]["to"], 25.0);
    assert_eq!(short["tracks"][0], full["tracks"][0]);
    assert_eq!(short["parts"], full["parts"]);
}

#[test]
fn omitting_the_order_leaves_only_the_motion_track_and_a_note() {
    let model = SLIDE
        .replace("assembly_order(base: [bridge], steps)?,", "")
        .replace("let steps =", "let _steps =");
    let folder = Folder::new("no-keeper-order", &[("slide.fcad", &model)]);
    let result = check(&folder, &[], 0);
    let report = &result["report"];
    assert_eq!(report["procedure_coverage"]["has_assembly_order"], false);
    assert!(report["notes"].as_array().unwrap().iter().any(|note| {
        let text = note["text"].as_str().unwrap();
        text.contains("assembly_order") && text.contains("insert_step(")
    }));
    let data = scene(&preview(&folder, "view", &[]));
    assert_eq!(data["tracks"].as_array().unwrap().len(), 1);
    assert_eq!(data["tracks"][0]["kind"], "motion");
    assert_eq!(data["tracks"][0]["movers"][0]["parts"], json!([1]));
}

#[test]
fn an_empty_order_or_stationary_drive_refuses_the_preview() {
    let model = SLIDE.replace("[retain, seat]", "[]");
    let folder = Folder::new("invalid-keeper", &[("slide.fcad", &model)]);
    check(&folder, &[], 0);
    for (input, reason) in [
        (
            "keeper_last=false",
            ["error[bad_count]", "assembly order", "it has no steps"],
        ),
        (
            "finish=0mm",
            [
                "error[out_of_range]",
                "motion",
                "the drive needs a way to go",
            ],
        ),
    ] {
        let (exit, text) = folder.told(&[
            "export",
            "slide.fcad",
            "--viewer-only",
            "--out",
            "view",
            input,
        ]);
        assert_eq!(exit, 1, "{text}");
        assert_has(&text, &reason);
        assert!(!folder.0.join("view/viewer.html").exists());
    }
}
