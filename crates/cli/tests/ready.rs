//! What has to pass before `feruscad ready` writes a file, and what it says when nobody looked

#[path = "shared/folder.rs"]
mod folder;

use std::process::Command;

use folder::{Folder, assert_has};
use serde_json::Value;

/// A plate with a name of its own, so that it is no starter
const PLATE: &str = r#"//! A plate

/// Along x
input width: Length = 40mm in 20mm..=60mm

fn build() -> Result<Design> {
    ensure(width < 55mm, "a plate of 55 mm does not fit its drawer")?
    let plate = box(width, depth: 20mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    design(parts: [part("plate", plate)?])
}
"#;

/// A post with a wide top, whose sides hang in the air
const TABLE: &str = r#"//! A table

fn build() -> Result<Design> {
    let post = box(width: 20mm, depth: 20mm, height: 25mm, center: (0mm, 0mm, 12.5mm))?
    let top = box(width: 80mm, depth: 30mm, height: 6mm, center: (0mm, 0mm, 27.5mm))?
    design(parts: [part("table", post.join(top)?)?])
}
"#;

/// Runs the command where no other program can be found
fn alone(folder: &Folder, arguments: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_feruscad"))
        .args(arguments)
        .current_dir(&folder.0)
        .env("PATH", "")
        .output()
        .expect("the command runs");
    assert!(output.stderr.is_empty(), "{output:?}");
    let text = String::from_utf8(output.stdout).expect("text");
    (output.status.code().expect("an exit code"), text)
}

fn alone_json(folder: &Folder, arguments: &[&str]) -> (i32, Value) {
    let (exit, text) = alone(folder, &[arguments, &["--json"]].concat());
    (exit, serde_json::from_str(&text).expect("one JSON object"))
}

#[test]
fn without_docker_nothing_is_ready_and_nothing_is_written() {
    let folder = Folder::new("ready-alone", &[("plate.fcad", PLATE)]);
    let (exit, text) = alone(&folder, &["ready", "plate.fcad", "--no-ends"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "ok   the files of the parts, as another program reads them\n",
            "FAIL slicing was not done: OrcaSlicer runs in Docker, which is not here.",
            "NOT READY: see each FAIL above, ",
        ],
    );
    assert!(!text.contains("wrote "), "{text}");
    assert!(!folder.0.join("out/plate/plate.3mf").exists());

    let (exit, answer) = alone_json(&folder, &["ready", "plate.fcad", "--no-ends"]);
    assert_eq!(exit, 2);
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["export"], Value::Null);
    let ready = &answer["ready"];
    assert_eq!(ready["verdict"], "not_ready");
    assert_eq!(ready["slicer"]["state"], "not_done");
    assert_eq!(ready["slicer"].get("speed_class"), Some(&Value::Null));
    assert_eq!(ready["slicer"]["plates"], Value::Array(Vec::new()));
}

#[test]
fn a_caller_who_leaves_the_slicer_out_gets_files_and_no_yes() {
    let folder = Folder::new("ready-unsliced", &[("plate.fcad", PLATE)]);
    let (exit, text) = alone(
        &folder,
        &["ready", "plate.fcad", "--no-slicer", "--builds", "0"],
    );
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "the model refuses it with width=60mm",
            "no model tests declared",
            "note OrcaSlicer was left out, so nobody knows whether it slices this\n",
            "NOT OPENED IN ORCASLICER, all else passed. To look at it, open out/plate/plate.3mf there, ",
        ],
    );
    assert!(!text.contains("READY"), "{text}");
    assert!(folder.0.join("out/plate/plate.3mf").is_file());
    let (exit, answer) = alone_json(&folder, &["ready", "plate.fcad", "--no-slicer"]);
    assert_eq!(exit, 0);
    assert_eq!(
        answer["ready"]["model_tests"],
        serde_json::json!({"counts":{"pass":0,"fail":0,"not_clear":0},"tests":[]})
    );
    assert_eq!(answer["ready"]["verdict"], "not_sliced");
    assert_eq!(answer["ready"]["slicer"]["state"], "left_out");
    assert!(answer["ends"].is_object());
}

#[test]
fn a_model_that_does_not_hold_is_told_before_any_slicer_is_looked_for() {
    let folder = Folder::new("ready-refused", &[("plate.fcad", PLATE)]);
    let (exit, text) = alone(&folder, &["ready", "plate.fcad", "width=58mm"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "does not fit its drawer",
            "NOT READY: refused by the model itself",
        ],
    );
    assert!(!text.contains("Docker"), "{text}");
    let (exit, answer) = alone_json(&folder, &["ready", "plate.fcad", "width=58mm"]);
    assert_eq!(exit, 1);
    assert_eq!(answer["ready"], Value::Null);
}

#[test]
fn an_end_that_fails_keeps_all_files_back() {
    let broken = PLATE.replace("ensure(width < 55mm", "let _hole = box(width: 55mm - width, depth: 1mm, height: 1mm, center: (0mm, 0mm, 0mm))?\n    ensure(width < 99mm");
    let folder = Folder::new("ready-ends", &[("plate.fcad", &broken)]);
    let (exit, text) = alone(&folder, &["ready", "plate.fcad", "--no-slicer"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["width=60mm", "NOT READY: refused: "]);
    assert!(!folder.0.join("out/plate/plate.3mf").exists());
}

#[test]
fn a_fault_of_the_model_counts_more_than_a_slicer_that_is_not_there() {
    let broken = PLATE.replace("ensure(width < 55mm", "let _hole = box(width: 55mm - width, depth: 1mm, height: 1mm, center: (0mm, 0mm, 0mm))?\n    ensure(width < 99mm");
    let folder = Folder::new("ready-both", &[("plate.fcad", &broken)]);
    let (exit, text) = alone(&folder, &["ready", "plate.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["FAIL slicing was not done: ", "NOT READY: refused: "],
    );
}

#[test]
fn a_folder_that_does_not_take_the_files_is_no_fault_of_the_model() {
    let folder = Folder::new("ready-taken", &[("plate.fcad", PLATE), ("taken", "")]);
    for command in [
        &["export", "plate.fcad", "--out", "taken"][..],
        &["ready", "plate.fcad", "--out", "taken", "--no-slicer"],
    ] {
        let (exit, text) = alone(&folder, command);
        assert_eq!(exit, 2, "{text}");
        assert_has(&text, &["taken", "error["]);
    }
}

#[test]
fn ends_that_were_left_out_are_told() {
    let folder = Folder::new("ready-no-ends", &[("plate.fcad", PLATE)]);
    let (exit, text) = alone(
        &folder,
        &["ready", "plate.fcad", "--no-ends", "--no-slicer"],
    );
    assert_eq!(exit, 0, "{text}");
    let note = "note the ends of the ranges were left out. Before others change the sizes: feruscad check plate.fcad --ends\n";
    assert_has(&text, &[note]);
}

#[test]
fn a_variant_that_fails_at_its_ends_is_named_beside_one_that_fails_to_build() {
    let model = r#"//! A plate with modes

/// Along x
input width: Length = 40mm in 20mm..=60mm
/// Which kind
input mode: Text = "good" in 3..=4

fn build() -> Result<Design> {
    let _check = if mode == "bad" {
        box(width: 30mm - width, depth: 1mm, height: 1mm, center: (0mm, 0mm, 0mm))?
    } else if mode == "end" {
        box(width: 55mm - width, depth: 1mm, height: 1mm, center: (0mm, 0mm, 0mm))?
    } else {
        box(width: 1mm, depth: 1mm, height: 1mm, center: (0mm, 0mm, 0mm))?
    }
    let plate = box(width, depth: 20mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    design(parts: [part("plate", plate)?])
}
"#;
    let variants = r#"{"variants": {"good": {"mode": "good"}, "end": {"mode": "end"}, "bad": {"mode": "bad"}}}"#;
    let folder = Folder::new(
        "ready-variants",
        &[("plate.fcad", model), ("v.json", variants)],
    );
    let (exit, text) = alone(
        &folder,
        &["ready", "plate.fcad", "--file", "v.json", "--no-slicer"],
    );
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "held back: the files of all variants go out together, and end, bad is not ready",
            "NOT READY: refused: 1 of 4 ends failed",
            "refused: 0 of 3 variants are ready. Look at end, bad\n",
        ],
    );
    assert!(!folder.0.join("out").exists());
}

#[test]
fn warnings_at_the_ends_are_counted_on_the_last_line_of_ready() {
    let model = r#"//! A base with a rib

/// Across the rib
input rib: Length = 2mm in 0.2mm..=4mm

fn build() -> Result<Design> {
    let base = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let top = box(width: 16mm, depth: rib, height: 5mm, center: (0mm, 0mm, 11.5mm))?
    design(parts: [part("part", base.join(top)?)?])
}
"#;
    let variants = r#"{"variants": {"thick": {"rib": "2mm"}, "thin": {"rib": "0.3mm"}}}"#;
    let folder = Folder::new(
        "ready-end-warnings",
        &[("rib.fcad", model), ("v.json", variants)],
    );
    let (exit, text) = alone(&folder, &["ready", "rib.fcad", "--no-slicer"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "warns body-width:part at 1 of 3 sizes, first with rib=0.2mm",
            "NOT OPENED IN ORCASLICER, all else passed. To look at it, open out/rib/rib.3mf there, no warning with the sizes as given, 1 at the ends of ranges, ",
        ],
    );

    let (exit, text) = alone(
        &folder,
        &["ready", "rib.fcad", "--file", "v.json", "--no-slicer"],
    );
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "open out/rib/thick/rib.3mf there, no warning with the sizes as given, 1 at the ends of ranges, ",
            "open out/rib/thin/rib.3mf there, with 1 warning, ",
            "\nok: all 2 variants, with 1 warning, and 1 more at the ends of ranges\n",
        ],
    );
}

#[test]
fn a_size_that_fails_between_good_ends_is_on_the_last_line_of_ready() {
    let model = r#"//! A post with a ledge that comes loose at some lengths

/// How far the ledge sticks out
input reach: Length = 1mm in 1mm..=6mm
/// Height of the post
input tall: Length = 20mm in 20mm..=24mm

fn build() -> Result<Design> {
    let post = box(width: 20mm, depth: 20mm, height: tall, center: (0mm, 0mm, tall / 2))?
    if reach < 1.5mm { return design(parts: [part("post", post)?]) }
    let gap = if reach > 2mm && reach < 5mm { 3mm } else { 0mm }
    let ledge = box(width: 10mm, depth: reach, height: 4mm, center: (0mm, -9mm - gap - reach / 2, 15mm))?
    design(parts: [part("post", post.join(ledge)?)?])
}
"#;
    let variants = r#"{"variants": {"low": {"tall": "20mm"}, "high": {"tall": "24mm"}}}"#;
    let folder = Folder::new(
        "ready-inside",
        &[("loose.fcad", model), ("v.json", variants)],
    );
    let told = |more: &[&str]| {
        alone(
            &folder,
            &[&["ready", "loose.fcad", "--no-slicer"], more].concat(),
        )
    };
    let (exit, text) = told(&[]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "open out/loose/loose.3mf there, but it fails inside the ranges with reach=3.5mm, no warning with the sizes as given, 1 at the ends of ranges, ",
        ],
    );
    let (exit, text) = told(&["--file", "v.json"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "\nok: all 2 variants, but low, high fail inside their ranges, no warning with the sizes as given, 2 at the ends of ranges\n",
        ],
    );
}

#[test]
fn a_number_of_walls_that_nobody_prints_is_refused() {
    let folder = Folder::new("ready-walls", &[("plate.fcad", PLATE)]);
    for walls in [
        &["--walls", "0"][..],
        &["--walls", "51"],
        &["--walls", "x"],
        &["--walls", "3", "--no-slicer"],
    ] {
        let output = folder.run(&[&["ready", "plate.fcad"], walls].concat());
        assert_eq!(output.status.code(), Some(2), "{walls:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
    }
}

fn cutter_printer(with_rear: bool) -> String {
    let cutter = serde_json::json!({"min_x": 0, "max_x": 18, "min_y": 0, "max_y": 28});
    let mut areas = vec![cutter];
    if with_rear {
        areas.push(serde_json::json!({"min_x": 200, "max_x": 256, "min_y": 200, "max_y": 256}));
    }
    serde_json::json!({
        "format": "kit-printer", "version": 1,
        "bed_mm": {"width": 256, "depth": 256, "height": 256},
        "bed_exclude_areas_mm": areas,
    })
    .to_string()
}

fn ready_by_cutter(
    name: &str,
    [width, depth, height]: [f64; 3],
    options: &str,
    with_rear: bool,
) -> (i32, String) {
    let model = format!(
        r#"//! Block beside the cutter
fn build() -> Result<Design> {{
    let block = box(width: {width}mm, depth: {depth}mm, height: {height}mm, center: (0mm, 0mm, {}mm))?
    design(parts: [part("block", block{options})?])
}}
"#,
        height / 2.
    );
    let folder = Folder::new(
        name,
        &[
            ("block.fcad", &model),
            ("printer.json", &cutter_printer(with_rear)),
        ],
    );
    let (exit, text) = folder.told(&["ready", "block.fcad", "--no-ends"]);
    assert_eq!(
        folder.0.join("out/block/block.3mf").exists(),
        exit == 0,
        "{text}"
    );
    (exit, text)
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn orca_slicer_accepts_a_block_without_a_brim_a_tenth_of_a_mm_from_the_cutter() {
    let (exit, text) = ready_by_cutter(
        "ready-close",
        [20., 20., 8.],
        ", plate: 1, spot: (-99.9mm, -113mm)",
        false,
    );
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["READY: open out/block/block.3mf"]);
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn orca_slicer_accepts_a_wide_plate_automatically_placed_beside_the_cutter() {
    let (exit, text) = ready_by_cutter("ready-wide", [237.6, 250., 2.], "", false);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["READY: open out/block/block.3mf"]);
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn orca_slicer_rejects_a_block_touching_the_cutter_even_without_a_brim() {
    let (exit, text) = ready_by_cutter(
        "ready-flush",
        [20., 20., 8.],
        ", plate: 1, spot: (-100mm, -113mm)",
        false,
    );
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["Object conflicts were detected", "NOT READY"]);
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn ready_detects_brim_plastic_when_the_block_clears_the_cutter_by_a_tenth_of_a_mm() {
    let (exit, text) = ready_by_cutter(
        "ready-close-brim",
        [20., 20., 8.],
        ", brim: .Width(5mm), plate: 1, spot: (-99.9mm, -113mm)",
        false,
    );
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "plate 1 slices Brim plastic into blocked bed area 0 to 18 mm",
            "NOT READY",
        ],
    );
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn orca_slicer_clips_a_brim_at_one_exclusion_and_ready_checks_the_second() {
    for (with_rear, spot, expected) in [(false, "-98mm, -113mm", 0), (true, "60mm, 82mm", 1)] {
        let options = format!(", brim: .Width(5mm), plate: 1, spot: ({spot})");
        let (exit, text) = ready_by_cutter("ready-brim", [20., 20., 8.], &options, with_rear);
        assert_eq!(exit, expected, "{text}");
        if expected == 0 {
            assert_has(&text, &["READY: open out/block/block.3mf"]);
        } else {
            assert_has(
                &text,
                &["plate 1 slices", "into blocked bed area 200", "NOT READY"],
            );
        }
    }
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn a_fast_preset_shortens_the_estimate_for_the_same_plate() {
    let model = r#"//! A wide plate with long straight lines
fn build() -> Result<Design> {
    let plate = box(width: 100mm, depth: 60mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    design(parts: [part("plate", plate)?])
}
"#;
    let folder = Folder::new("ready-speeds", &[("plate.fcad", model)]);
    let slice = |class: &str| {
        let (exit, text) = folder.told(&["ready", "plate.fcad", "--no-ends", "--json"]);
        assert_eq!(exit, 0, "{text}");
        let answer: Value = serde_json::from_str(&text).unwrap();
        let slicer = &answer["ready"]["slicer"];
        assert_eq!(slicer["speed_class"], class);
        let plate = &slicer["plates"][0];
        assert_eq!(plate["layers"].as_f64(), Some(20.0));
        plate["seconds"].as_f64().unwrap()
    };
    let standard = slice("standard");
    let (exit, text) = folder.told(&["init", "--printer", "bambu-p1s", "--printer-only"]);
    assert_eq!(exit, 0, "{text}");
    let fast = slice("fast");
    assert!(fast > 0.0 && fast * 1.3 < standard, "{fast} vs {standard}");
}

#[test]
#[ignore = "needs Docker, and downloads OrcaSlicer the first time"]
fn orca_slicer_judges_the_files_that_are_written() {
    let settled = TABLE.replace(
        "part(\"table\", post.join(top)?)",
        "part(\"table\", post.join(top)?, supports: .Everywhere)",
    );
    let off = settled.replace(".Everywhere", ".Off");
    let folder = Folder::new(
        "ready-orca",
        &[
            ("plate.fcad", PLATE),
            ("table.fcad", TABLE),
            ("settled.fcad", &settled),
            ("off.fcad", &off),
        ],
    );
    let (exit, text) = folder.told(&["ready", "plate.fcad", "--walls", "3"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "ok   OrcaSlicer opens and slices it, with every part whole and in its place\n",
            " g of PLA in 20 layers, ",
            "at approximate standard baseline speeds",
            "with 3 walls and 15% infill\n",
            "READY: open out/plate/plate.3mf in OrcaSlicer, ",
        ],
    );
    let (_, answer) = {
        let (exit, text) = folder.told(&["ready", "plate.fcad", "--no-ends", "--json"]);
        let answer: Value = serde_json::from_str(&text).expect("one JSON object");
        (exit, answer)
    };
    let slicer = &answer["ready"]["slicer"];
    assert_eq!(slicer["state"], "done");
    let grams = slicer["plates"][0]["grams"].as_f64().expect("a number");
    // 3.2 cm3 weigh 4 g when they are full
    assert!((1.0..4.5).contains(&grams), "{grams}");

    let (exit, text) = folder.told(&["ready", "table.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["FAIL table would print in the air", "supports: .Everywhere"],
    );
    assert!(!folder.0.join("out/table/table.3mf").exists());
    // without a limit for what hangs over, this only repeats what the slicer does anyway
    let (exit, text) = folder.told(&["ready", "off.fcad"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["FAIL table would print in the air"]);
    let (exit, text) = folder.told(&["ready", "settled.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["of supports\n", "READY: "]);

    // nobody made a part of the starter yet
    let (_, _) = folder.told(&["new", "clip"]);
    let (exit, text) = folder.told(&["ready", "clip.fcad", "--no-ends"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(&text, &["ALL CHECKS PASSED for a trial"]);
}

#[test]
fn declared_tests_decide_whether_ready_writes_any_files() {
    for (case, wanted, status) in [
        ("holds; part count is 1", 0, "pass"),
        ("holds; part count is 2", 1, "fail"),
        ("given width = 60mm; holds", 1, "fail"),
    ] {
        let model = format!("{PLATE}\ntest \"plate count\" {{ {case} }}\n");
        let folder = Folder::new("ready-cases", &[("plate.fcad", &model)]);
        let args = ["ready", "plate.fcad", "--no-slicer"];
        let (exit, text) = alone(&folder, &args);
        assert_eq!(exit, wanted, "{text}");
        assert_has(&text, &[&format!("{status} plate count")]);
        assert_eq!(folder.0.join("out").exists(), wanted == 0);
        let (exit, answer) = alone_json(&folder, &args);
        assert_eq!(exit, wanted, "{answer}");
        let tests = &answer["ready"]["model_tests"];
        assert_eq!(tests["counts"][status], 1);
        assert_eq!(tests["tests"][0]["status"], status);
        assert_eq!(tests["tests"][0]["name"], "plate count");
        if wanted == 0 {
            assert_eq!(answer["ready"]["verdict"], "not_sliced");
            assert!(folder.0.join("out/plate/plate.3mf").is_file());
        } else {
            assert_has(&text, &["FAIL model tests", "NOT READY"]);
            assert_eq!(answer["ready"]["verdict"], "not_ready");
            assert!(tests["tests"][0]["findings"][0]["message"].is_string());
            assert_eq!(answer["export"], Value::Null);
            assert!(!folder.0.join("out").exists());
        }
    }
}

#[test]
fn an_unreadable_test_input_blocks_every_variant() {
    let model = format!(
        r#"/// Font for a label
input font: Font = "letters.ttf"
{}
test "missing font" {{ given font = "absent.ttf"; refuses }}
"#,
        PLATE.trim_start_matches("//! A plate")
    );
    let variants = r#"{"variants":{"small":{"width":"25mm"},"large":{"width":"45mm"}}}"#;
    let folder = Folder::new("ready-test-input", &[("sizes.json", variants)]);
    std::fs::create_dir(folder.0.join("parts")).unwrap();
    std::fs::write(folder.0.join("parts/plate.fcad"), model).unwrap();
    std::fs::write(
        folder.0.join("parts/letters.ttf"),
        include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf"),
    )
    .unwrap();
    let args = [
        "ready",
        "parts/plate.fcad",
        "--file",
        "sizes.json",
        "--no-slicer",
        "--no-ends",
    ];
    let (exit, result) = alone_json(&folder, &args);
    assert_eq!(exit, 1, "{result}");
    let variants = result["variants"].as_array().unwrap();
    assert_eq!(variants.len(), 2);
    for variant in variants {
        let tests = &variant["ready"]["model_tests"];
        assert_eq!(tests["counts"]["not_clear"], 1, "{variant}");
        assert_eq!(tests["tests"][0]["findings"][0]["code"], "missing_file");
        assert_eq!(variant["ready"]["verdict"], "not_ready");
    }
    assert!(!folder.0.join("out").exists());
}
