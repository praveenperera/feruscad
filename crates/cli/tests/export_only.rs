//! Exporting a subset of printed parts with `feruscad export --only`

#[path = "shared/folder.rs"]
mod folder;

use std::fs;
use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;

use folder::{Folder, assert_has};
use serde_json::Value;

const THREE_PARTS: &str = r#"//! Two large parts (2 plates) and one small clip

fn build() -> Result<Design> {
    let base = box(width: 200mm, depth: 200mm, height: 8mm, center: (0mm, 0mm, 4mm))?
    let lid = box(width: 200mm, depth: 200mm, height: 8mm, center: (0mm, 0mm, 20mm))?
    let clip = box(width: 20mm, depth: 20mm, height: 8mm, center: (0mm, 0mm, 40mm))?
    design(parts: [
        part("base", base)?,
        part("lid", lid)?,
        part("clip", clip)?,
    ])
}
"#;

const BIG_AND_SMALL: &str = r#"//! One part larger than the default 256mm bed and one small part

fn build() -> Result<Design> {
    let frame = box(width: 300mm, depth: 300mm, height: 8mm, center: (0mm, 0mm, 4mm))?
    let clip = box(width: 20mm, depth: 20mm, height: 8mm, center: (0mm, 0mm, 25mm))?
    design(parts: [
        part("frame", frame)?,
        part("clip", clip)?,
    ])
}
"#;

const OVERLAPPING_DESIGN: &str = r#"//! Base and clip overlap; pin is separate

fn build() -> Result<Design> {
    let base = box(width: 30mm, depth: 30mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let clip = box(width: 20mm, depth: 20mm, height: 10mm, center: (5mm, 0mm, 5mm))?
    let pin = box(width: 10mm, depth: 10mm, height: 10mm, center: (80mm, 0mm, 5mm))?
    design(parts: [
        part("base", base)?,
        part("clip", clip)?,
        part("pin", pin)?,
    ])
}
"#;

const WITH_REFERENCE: &str = r#"//! Printed parts alongside a reference part

fn build() -> Result<Design> {
    let base = box(width: 30mm, depth: 30mm, height: 8mm, center: (0mm, 0mm, 4mm))?
    let clip = box(width: 15mm, depth: 15mm, height: 8mm, center: (40mm, 0mm, 4mm))?
    let motor = box(width: 20mm, depth: 20mm, height: 20mm, center: (0mm, 40mm, 10mm))?
    design(parts: [
        part("base", base)?,
        part("clip", clip)?,
        reference("motor", motor)?,
    ])
}
"#;

const PINNED_PLATES: &str = r#"//! Two parts pinned to separate plates

fn build() -> Result<Design> {
    let first = box(width: 20mm, depth: 20mm, height: 8mm, center: (0mm, 0mm, 4mm))?
    let second = box(width: 20mm, depth: 20mm, height: 8mm, center: (40mm, 0mm, 4mm))?
    design(parts: [
        part("first", first, plate: 1)?,
        part("second", second, plate: 2)?,
    ])
}
"#;

const FAILED_ASSEMBLY_ORDER: &str = r#"//! Insertion of lid is blocked by base; clip is independent

fn build() -> Result<Design> {
    let base = part("base", box(width: 30mm, depth: 30mm, height: 10mm, center: (0mm, 0mm, 5mm))?)?
    let lid = part("lid", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 25mm))?)?
    let clip = part("clip", box(width: 15mm, depth: 15mm, height: 8mm, center: (60mm, 0mm, 4mm))?)?
    let order = assembly_order(base: [base], steps: [insert_step(lid, Z, 40mm)?])?
    design(
        parts: [base, lid, clip],
        requirements: [order],
    )
}
"#;

const VALID_ASSEMBLY_ORDER: &str = r#"//! Valid assembly order where lid inserts from above

fn build() -> Result<Design> {
    let base = part("base", box(width: 30mm, depth: 30mm, height: 10mm, center: (0mm, 0mm, 5mm))?)?
    let lid = part("lid", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 25mm))?)?
    let order = assembly_order(base: [base], steps: [insert_step(lid, -Z, 40mm)?])?
    design(
        parts: [base, lid],
        requirements: [order],
    )
}
"#;

const SPLIT_AND_CLIP: &str = r#"//! A split beam alongside a separate clip

fn build() -> Result<Design> {
    let bar = box(width: 60mm, depth: 12mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let clip = box(width: 15mm, depth: 15mm, height: 8mm, center: (0mm, 30mm, 4mm))?
    let beam = split("beam", bar, seams: bar.seams(along: X, pieces: 2, joint: .Flat)?)?
    design(parts: [beam, part("clip", clip)?])
}
"#;

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).expect("one JSON object")
}

fn read_3mf_model(path: &Path) -> String {
    let file = fs::File::open(path).expect("a 3MF file");
    let mut zip = zip::ZipArchive::new(file).expect("valid zip");
    let mut model = String::new();
    zip.by_name("3D/3dmodel.model")
        .expect("3D/3dmodel.model")
        .read_to_string(&mut model)
        .expect("model XML");
    model
}

#[test]
fn single_part_export_packs_one_plate_and_reports_omitted_parts() {
    let folder = Folder::new("only-one", &[("widget.fcad", THREE_PARTS)]);

    let (exit, full_json) = folder.told(&["export", "widget.fcad", "--out", "full", "--json"]);
    assert_eq!(exit, 0, "{full_json}");
    let full = json_of(&full_json);
    assert!(folder.0.join("full/plate-2.3mf").is_file());
    assert_eq!(full["export"]["omitted_parts"], serde_json::json!([]));
    assert_eq!(
        full["export"]["exported_parts"],
        serde_json::json!(["base", "lid", "clip"])
    );

    let (exit, text) = folder.told(&["export", "widget.fcad", "--only", "clip", "--out", "sub"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "part clip:",
            "omitted parts: base, lid\n",
            "holds bed:clip",
            "holds plates: the parts take 1 plate",
            "only clip selected for export; left out: base, lid",
            "exported parts: clip (omitted: base, lid)\n",
        ],
    );
    assert!(!text.contains("part base:"), "{text}");
    assert!(!text.contains("part lid:"), "{text}");
    assert!(!text.contains("bed:base"), "{text}");
    assert!(!text.contains("bed:lid"), "{text}");

    let sub = folder.0.join("sub");
    assert!(sub.join("widget.3mf").is_file());
    assert!(sub.join("plate-1.3mf").is_file());
    assert!(!sub.join("plate-2.3mf").exists());
    assert!(sub.join("parts/clip.stl").is_file());
    assert!(!sub.join("parts/base.stl").exists());
    assert!(!sub.join("parts/lid.stl").exists());
    assert!(sub.join("assembled/clip.stl").is_file());
    assert!(!sub.join("assembled/base.stl").exists());
    assert!(!sub.join("assembled/lid.stl").exists());
    assert!(sub.join("pictures/plate-1.png").is_file());
    assert!(!sub.join("pictures/plate-2.png").exists());
    assert!(sub.join("pictures/parts/clip.png").is_file());
    assert!(!sub.join("pictures/parts/base.png").exists());

    for file in ["widget.3mf", "plate-1.3mf", "assembly.3mf"] {
        let xml = read_3mf_model(&sub.join(file));
        assert!(xml.contains("name=\"clip\""), "{file} missing clip");
        assert!(!xml.contains("name=\"base\""), "{file} should omit base");
        assert!(!xml.contains("name=\"lid\""), "{file} should omit lid");
    }

    let manifest = json_of(&fs::read_to_string(sub.join("parts.json")).unwrap());
    assert_eq!(manifest["part_counts"]["printed"], 1);
    assert_eq!(manifest["plates"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["plates"][0]["parts"], serde_json::json!(["clip"]));

    let written_report = json_of(&fs::read_to_string(sub.join("report.json")).unwrap());
    assert_eq!(
        written_report["omitted_parts"],
        serde_json::json!(["base", "lid"])
    );
    assert_eq!(written_report["part_counts"]["printed"], 1);
    assert_eq!(written_report["parts"].as_array().unwrap().len(), 1);
    assert_eq!(written_report["parts"][0]["id"], "clip");
    assert_eq!(written_report["parts"][0]["plate"], 1);

    let (exit, json_text) = folder.told(&[
        "export",
        "widget.fcad",
        "--only",
        "clip",
        "--out",
        "sub-json",
        "--json",
    ]);
    assert_eq!(exit, 0, "{json_text}");
    let out = json_of(&json_text);
    assert_eq!(out["ok"], true);
    assert_eq!(out["parts"].as_array().unwrap().len(), 1);
    assert_eq!(out["parts"][0]["name"], "clip");
    assert_eq!(out["pieces"].as_array().unwrap().len(), 1);
    assert_eq!(out["pieces"][0]["name"], "clip");
    assert_eq!(out["pieces"][0]["plate"], 1);
    assert_eq!(out["export"]["exported_parts"], serde_json::json!(["clip"]));
    assert_eq!(
        out["export"]["omitted_parts"],
        serde_json::json!(["base", "lid"])
    );
    let answers = out["report"]["answers"].as_array().unwrap();
    assert!(answers.iter().any(|a| a["id"] == "bed:clip"));
    assert!(!answers.iter().any(|a| a["id"] == "bed:base"));
    assert!(!answers.iter().any(|a| a["id"] == "bed:lid"));

    let (exit, check_json) = folder.told(&["check", "widget.fcad", "--out", "sub", "--json"]);
    assert_eq!(exit, 0, "{check_json}");
    let checked = json_of(&check_json);
    assert_eq!(checked["files_there"]["state"], "some_parts");
    assert_eq!(
        checked["files_there"]["omitted_parts"],
        serde_json::json!(["base", "lid"])
    );
    let (exit, text) = folder.told(&["check", "widget.fcad", "--out", "sub"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "The files in sub are of this design, and have only some of its parts\n",
            "left out: base, lid. ",
        ],
    );
    let page = fs::read_to_string(sub.join("viewer.html")).unwrap();
    assert_has(&page, &["<title>widget, 1 of 3 printed parts</title>"]);

    // somebody who changes the design makes them stale like any others
    let taller = THREE_PARTS.replace(
        "height: 8mm, center: (0mm, 0mm, 40mm)",
        "height: 9mm, center: (0mm, 0mm, 40mm)",
    );
    fs::write(folder.0.join("widget.fcad"), taller).unwrap();
    let (_, check_json) = folder.told(&["check", "widget.fcad", "--out", "sub", "--json"]);
    assert_eq!(json_of(&check_json)["files_there"]["state"], "stale");
}

#[test]
fn repeated_and_duplicate_only_flags_select_subset_cleanly() {
    let folder = Folder::new("only-multi", &[("widget.fcad", THREE_PARTS)]);

    let (exit, json_text) = folder.told(&[
        "export",
        "widget.fcad",
        "--only",
        "clip",
        "--only",
        "lid",
        "--out",
        "two",
        "--json",
    ]);
    assert_eq!(exit, 0, "{json_text}");
    let out = json_of(&json_text);
    assert_eq!(out["ok"], true);
    assert_eq!(
        out["export"]["exported_parts"],
        serde_json::json!(["lid", "clip"])
    );
    assert_eq!(out["export"]["omitted_parts"], serde_json::json!(["base"]));
    assert!(folder.0.join("two/parts/lid.stl").is_file());
    assert!(folder.0.join("two/parts/clip.stl").is_file());
    assert!(!folder.0.join("two/parts/base.stl").exists());

    let (exit, dup_text) = folder.told(&[
        "export",
        "widget.fcad",
        "--only",
        "clip",
        "--only",
        "clip",
        "--out",
        "dup",
        "--json",
    ]);
    assert_eq!(exit, 0, "{dup_text}");
    let dup = json_of(&dup_text);
    assert_eq!(dup["ok"], true);
    assert_eq!(dup["export"]["exported_parts"], serde_json::json!(["clip"]));
    assert_eq!(
        dup["export"]["omitted_parts"],
        serde_json::json!(["base", "lid"])
    );
}

#[test]
fn bed_checks_apply_to_chosen_parts_only() {
    let folder = Folder::new("only-bed", &[("big.fcad", BIG_AND_SMALL)]);

    let (exit, full) = folder.told(&["export", "big.fcad", "--out", "full"]);
    assert_eq!(exit, 1, "{full}");
    assert_has(&full, &["fails bed:frame"]);

    let (exit, small_json) = folder.told(&[
        "export",
        "big.fcad",
        "--only",
        "clip",
        "--out",
        "clip-only",
        "--json",
    ]);
    assert_eq!(exit, 0, "{small_json}");
    let out = json_of(&small_json);
    assert_eq!(out["ok"], true);
    assert_eq!(out["export"]["exported_parts"], serde_json::json!(["clip"]));
    assert_eq!(out["export"]["omitted_parts"], serde_json::json!(["frame"]));
    assert!(folder.0.join("clip-only/parts/clip.stl").is_file());

    let (exit, big_fail) = folder.told(&["export", "big.fcad", "--only", "frame", "--out", "bad"]);
    assert_eq!(exit, 1, "{big_fail}");
    assert_has(&big_fail, &["fails bed:frame"]);
    assert!(!folder.0.join("bad/parts/frame.stl").exists());
}

#[test]
fn an_exception_about_a_part_that_is_left_out_does_not_stop_the_others() {
    let folder = Folder::new("only-except", &[("big.fcad", BIG_AND_SMALL)]);
    let all = ["export", "big.fcad", "--out", "out", "--except"];
    let clip = [&all[..], &["bed:frame", "--only", "clip"]].concat();
    let (exit, text) = folder.told(&clip);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &["the exception \"bed:frame\" is about parts that are left out, so nothing needs it here"],
    );
    assert!(folder.0.join("out/parts/clip.stl").is_file());

    // a name that the whole design does not have is still wrong, and the answer is about the chosen parts
    let wrong = [&all[..], &["bed:frme", "--only", "clip"]].concat();
    let (exit, text) = folder.told(&wrong);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[unknown_exception]: no requirement of this design is named bed:frme",
            "omitted parts: frame",
        ],
    );
    assert!(!text.contains("part frame"), "{text}");
    let (exit, json) = folder.told(&[&wrong[..], &["--json"]].concat());
    assert_eq!(exit, 1, "{json}");
    let parts = json_of(&json)["parts"].clone();
    assert_eq!(parts.as_array().unwrap().len(), 1, "{parts}");
    assert_eq!(parts[0]["name"], "clip");
}

#[test]
fn full_design_checks_remain_honest_when_filtering_with_only() {
    let folder = Folder::new(
        "only-honest",
        &[
            ("overlap.fcad", OVERLAPPING_DESIGN),
            ("order.fcad", FAILED_ASSEMBLY_ORDER),
        ],
    );

    let (exit, text) = folder.told(&["export", "overlap.fcad", "--only", "pin", "--out", "out1"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["fails overlap:base+clip"]);
    assert!(!folder.0.join("out1/parts/pin.stl").exists());

    let (exit, text) = folder.told(&["export", "order.fcad", "--only", "clip", "--out", "out2"]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["fails assembly-order:base+lid"]);
    assert!(!folder.0.join("out2/parts/clip.stl").exists());
}

#[test]
fn unknown_or_reference_part_in_only_exits_two_and_lists_valid_parts() {
    let folder = Folder::new("only-unknown", &[("drive.fcad", WITH_REFERENCE)]);

    for (bad, extra_expect) in [
        ("nope", "no printed part has this name"),
        ("motor", "reference part and is not printed"),
    ] {
        let (exit, text) = folder.told(&["export", "drive.fcad", "--only", bad, "--out", "out"]);
        assert_eq!(exit, 2, "{bad}: {text}");
        assert_has(
            &text,
            &[
                "error[unknown_part]",
                extra_expect,
                "take one of: base, clip",
            ],
        );
        assert!(!folder.0.join("out/parts.json").exists());

        let (exit, json_text) = folder.told(&[
            "export",
            "drive.fcad",
            "--only",
            bad,
            "--out",
            "out",
            "--json",
        ]);
        assert_eq!(exit, 2, "{bad}: {json_text}");
        let out = json_of(&json_text);
        assert_eq!(out["ok"], false);
        assert_eq!(out["problems"][0]["code"], "unknown_part");
        assert!(
            out["problems"][0]["hint"]
                .as_str()
                .unwrap()
                .contains("base, clip")
        );
    }
}

#[test]
fn pinned_plate_two_part_reprints_on_plate_one_alone() {
    let folder = Folder::new("only-plate2", &[("pinned.fcad", PINNED_PLATES)]);

    let (exit, json_text) = folder.told(&[
        "export",
        "pinned.fcad",
        "--only",
        "second",
        "--out",
        "sub",
        "--json",
    ]);
    assert_eq!(exit, 0, "{json_text}");
    let out = json_of(&json_text);
    assert_eq!(out["ok"], true);
    assert_eq!(out["pieces"][0]["name"], "second");
    assert_eq!(out["pieces"][0]["plate"], 1);
    assert!(folder.0.join("sub/plate-1.3mf").is_file());
    assert!(!folder.0.join("sub/plate-2.3mf").exists());
}

#[test]
fn reprint_in_existing_folder_preserves_full_export_order_and_anew_cleans_leftovers() {
    let folder = Folder::new("only-folder", &[("widget.fcad", THREE_PARTS)]);

    let (exit, text) = folder.told(&["export", "widget.fcad", "--out", "out"]);
    assert_eq!(exit, 0, "{text}");
    assert!(folder.0.join("out/parts/base.stl").is_file());

    let (exit, text) = folder.told(&["export", "widget.fcad", "--only", "clip", "--out", "out"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "exported parts: clip (omitted: base, lid)",
            "note: widget.3mf: the parts have other numbers than in an export of all parts",
            "base.stl: it is of an earlier export, and this one has only the chosen parts. It can be older than this design\n",
        ],
    );

    let (exit, text) = folder.told(&["export", "widget.fcad", "--out", "out"]);
    assert_eq!(exit, 0, "{text}");

    let (exit, text) = folder.told(&[
        "export",
        "widget.fcad",
        "--only",
        "clip",
        "--anew",
        "--out",
        "out",
    ]);
    assert_eq!(exit, 0, "{text}");
    assert!(folder.0.join("out/parts/clip.stl").is_file());
    assert!(!folder.0.join("out/parts/base.stl").exists());
    assert!(!folder.0.join("out/parts/lid.stl").exists());

    // a partial export, also as the first one of a folder, never stands in the way of the whole design
    for out in ["out", "fresh"] {
        let only = ["export", "widget.fcad", "--only", "clip", "--out", out];
        let (exit, text) = folder.told(&only);
        assert_eq!(exit, 0, "{text}");
        let (exit, text) = folder.told(&["export", "widget.fcad", "--out", out]);
        assert_eq!(exit, 0, "{text}");
        assert!(folder.0.join(out).join("parts/base.stl").is_file());
        let (_, check) = folder.told(&["check", "widget.fcad", "--out", out, "--json"]);
        assert_eq!(json_of(&check)["files_there"]["state"], "of_this_design");
    }
}

#[test]
fn the_change_summary_compares_only_what_both_exports_have() {
    let folder = Folder::new("only-delta", &[("widget.fcad", THREE_PARTS)]);
    let export = |more: &[&str]| {
        let all = ["export", "widget.fcad", "--out", "out", "--json"];
        let (exit, text) = folder.told(&[&all[..], more].concat());
        assert_eq!(exit, 0, "{text}");
        json_of(&text)["export"]["delta"].clone()
    };
    let size = |clip: &str, lid: &str| {
        let text = THREE_PARTS
            .replace("width: 20mm", &format!("width: {clip}"))
            .replace(
                "center: (0mm, 0mm, 20mm)",
                &format!("center: (0mm, 0mm, {lid})"),
            );
        fs::write(folder.0.join("widget.fcad"), text).unwrap();
    };
    export(&[]);

    // both the clip and the lid change, and the partial export can only tell of the clip
    size("25mm", "21mm");
    let less = export(&["--only", "clip"]);
    let one = serde_json::json!({"before": 1, "after": 1});
    assert_eq!(less["parts"], one);
    assert_eq!(
        less["volume_mm3"],
        serde_json::json!({"before": 3200, "after": 4000})
    );
    assert_eq!(less["removed"], serde_json::json!([]));
    assert_eq!(less["not_compared"], serde_json::json!(["base", "lid"]));
    assert_eq!(less["resized"][0]["name"], "clip");
    let text = less["text"].as_str().unwrap();
    assert_has(
        text,
        &[
            "changes since the last export (not compared, as an export left them out: base, lid):\n  parts: 1, as before\n",
            "clip: 20 x 20 x 8 -> 25 x 20 x 8mm",
        ],
    );
    assert!(!text.contains("removed"), "{text}");

    size("30mm", "21mm");
    let more = export(&[]);
    assert_eq!(more["parts"], one);
    assert_eq!(more["added"], serde_json::json!([]));
    assert_eq!(more["not_compared"], serde_json::json!(["base", "lid"]));
    assert_eq!(more["resized"].as_array().unwrap().len(), 1);

    // without a part in both, nobody can tell
    export(&["--only", "base"]);
    size("35mm", "21mm");
    let apart = export(&["--only", "clip"]);
    assert_eq!(apart["parts"], serde_json::json!({"before": 0, "after": 0}));
    assert_has(
        apart["text"].as_str().unwrap(),
        &[
            "nobody can tell what changed since the last export",
            "no part is in both",
        ],
    );
}

#[test]
fn a_chosen_part_that_cannot_be_made_is_no_unknown_name() {
    let turned = SPLIT_AND_CLIP.replace(
        "joint: .Flat)?)?",
        "joint: .Flat)?, prints: [turn(90deg, around: X), turn(90deg, around: X), turn(90deg, around: X)])?",
    );
    assert_ne!(turned, SPLIT_AND_CLIP);
    let folder = Folder::new("only-failed", &[("split.fcad", &turned)]);
    let export = |only: &str| folder.told(&["export", "split.fcad", "--only", only, "--json"]);
    let failure = |text: &str| {
        let out = json_of(text);
        let answers = out["report"]["answers"].as_array().unwrap().clone();
        let mut failed = answers.iter().filter(|own| own["id"] == "pieces:beam");
        failed.next().unwrap_or_else(|| panic!("{text}"))["text"].clone()
    };
    let (exit, whole) = export("clip");
    assert_eq!(exit, 1, "{whole}");
    for only in ["beam", "beam-1", "beam-pin-2"] {
        let (exit, text) = export(only);
        assert_eq!(exit, 1, "{only}: {text}");
        assert_eq!(failure(&text), failure(&whole));
        assert!(!text.contains("unknown_part"), "{text}");
        let out = json_of(&text);
        assert_eq!(out["parts"][0]["name"], "beam");
        assert_eq!(out["solid"]["volume_mm3"], 7200);
    }
    let (_, text) = folder.told(&["export", "split.fcad", "--only", "beam"]);
    assert_has(&text, &["only beam selected for export; left out: clip"]);
    for only in ["nope", "beam-0", "beam-x", "clip-1"] {
        let (exit, text) = export(only);
        assert_eq!(exit, 2, "{only}: {text}");
        assert_has(&text, &["unknown_part", "take one of: beam, clip"]);
    }
}

#[test]
fn with_a_drawing_only_picks_the_drawn_part_and_the_slicer_files_have_all() {
    let folder = Folder::new("only-drawn", &[("widget.fcad", THREE_PARTS)]);
    let drawn = [
        "export",
        "widget.fcad",
        "--out",
        "out",
        "--dxf",
        "a.dxf",
        "--only",
        "clip",
    ];
    let (exit, text) = folder.told(&[&drawn[..], &["--json"]].concat());
    assert_eq!(exit, 0, "{text}");
    let out = json_of(&text);
    assert_eq!(out["export"]["dxf"]["layers"], serde_json::json!(["clip"]));
    assert_eq!(out["export"]["omitted_parts"], serde_json::json!([]));
    assert_eq!(out["parts"].as_array().unwrap().len(), 3);
    assert!(folder.0.join("out/plate-2.3mf").is_file());
    let xml = read_3mf_model(&folder.0.join("out/widget.3mf"));
    assert!(xml.contains("name=\"base\"") && xml.contains("name=\"clip\""));

    let more = [
        "--step",
        "a.step",
        "--glb",
        "a.glb",
        "--history",
        "a.json",
        "--certificate",
        "b.json",
        "--layout",
        "repack",
    ];
    let (exit, text) = folder.told(&[&drawn[..], &more].concat());
    assert_eq!(exit, 0, "{text}");
    for file in ["a.step", "a.glb", "a.json", "b.json"] {
        assert!(folder.0.join(file).is_file(), "{file}");
    }
}

#[test]
fn conflicting_options_with_only_fail_clearly() {
    let folder = Folder::new("only-conflicts", &[("widget.fcad", THREE_PARTS)]);

    for args in [
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--cad-part",
            "clip",
            "--fcstd",
            "a.FCStd",
        ][..],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--step",
            "a.step",
        ],
        &["export", "widget.fcad", "--only", "clip", "--glb", "a.glb"],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--fcstd",
            "a.FCStd",
        ],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--history",
            "a.json",
        ],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--certificate",
            "a.json",
        ],
        &["export", "widget.fcad", "--only", "clip", "--viewer-only"],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--layout",
            "repack",
        ],
        &[
            "export",
            "widget.fcad",
            "--only",
            "clip",
            "--layout",
            "preserve",
        ],
    ] {
        let output = folder.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    }

    let (exit, json_text) = folder.told(&[
        "export",
        "widget.fcad",
        "--only",
        "clip",
        "--layout",
        "repack",
        "--json",
    ]);
    assert_eq!(exit, 2, "{json_text}");
    let out = json_of(&json_text);
    assert_eq!(out["ok"], false);
    assert_eq!(out["problems"][0]["code"], "bad_command");
}

#[test]
fn split_part_name_or_piece_name_and_valid_assembly_order_viewer_work() {
    let folder = Folder::new(
        "only-split-order",
        &[
            ("split.fcad", SPLIT_AND_CLIP),
            ("order.fcad", VALID_ASSEMBLY_ORDER),
        ],
    );

    let (exit, parent_json) = folder.told(&[
        "export",
        "split.fcad",
        "--only",
        "beam",
        "--out",
        "all-beam",
        "--json",
    ]);
    assert_eq!(exit, 0, "{parent_json}");
    let parent = json_of(&parent_json);
    assert_eq!(
        parent["export"]["exported_parts"],
        serde_json::json!(["beam-1", "beam-2"])
    );
    assert_eq!(
        parent["export"]["omitted_parts"],
        serde_json::json!(["clip"])
    );

    let (exit, piece_json) = folder.told(&[
        "export",
        "split.fcad",
        "--only",
        "beam-1",
        "--out",
        "one-piece",
        "--json",
    ]);
    assert_eq!(exit, 0, "{piece_json}");
    let piece = json_of(&piece_json);
    assert_eq!(
        piece["export"]["exported_parts"],
        serde_json::json!(["beam-1"])
    );
    assert_eq!(
        piece["export"]["omitted_parts"],
        serde_json::json!(["beam-2", "clip"])
    );

    let (exit, order_json) = folder.told(&[
        "export",
        "order.fcad",
        "--only",
        "base",
        "--out",
        "base-only",
        "--json",
    ]);
    assert_eq!(exit, 0, "{order_json}");
    let order = json_of(&order_json);
    assert_eq!(order["ok"], true);
    assert_eq!(order["export"]["notes"], serde_json::json!([]));
    assert!(folder.0.join("base-only/viewer.html").is_file());
}

/// Opens a project, gives each of these parts a setting, and saves it as a slicer does
fn tune(project: &Path, parts: &[(&str, &str)]) {
    let mut old = zip::ZipArchive::new(fs::File::open(project).unwrap()).unwrap();
    let mut new = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..old.len() {
        let mut file = old.by_index(i).unwrap();
        let name = file.name().unwrap().into_owned();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        if name == CONFIG {
            for (part, setting) in parts {
                let line = format!("\n  <metadata key=\"name\" value=\"{part}\"/>\n");
                assert_eq!(text.matches(&line).count(), 1, "{part} in {text}");
                let more = format!("{line}  {setting}\n");
                text = text.replace(&line, &more);
            }
        }
        new.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        new.write_all(text.as_bytes()).unwrap();
    }
    fs::write(project, new.finish().unwrap().into_inner()).unwrap();
}

const CONFIG: &str = "Metadata/model_settings.config";

const SEVEN_LOOPS: &str = "<metadata key=\"wall_loops\" value=\"7\"/>";
const FOUR_LOOPS: &str = "<metadata key=\"wall_loops\" value=\"4\"/>";
const DENSE: &str = "<metadata key=\"sparse_infill_density\" value=\"40%\"/>";

/// What the project asks of the slicer for one part
fn object_settings(project: &Path, part: &str) -> String {
    let mut zip = zip::ZipArchive::new(fs::File::open(project).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(CONFIG)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    let name = format!("<metadata key=\"name\" value=\"{part}\"/>");
    let mut objects = text.split("</object>").filter(|own| own.contains(&name));
    objects.next().expect("the part is there").to_owned()
}

fn kept_settings(folder: &Path, part: &str) -> Value {
    let order = json_of(&fs::read_to_string(folder.join("part-order.json")).unwrap());
    let mut parts = order["parts"].as_array().unwrap().iter();
    let own = parts.find(|own| own["id"] == part).expect("a known part");
    own["settings"].clone()
}

const HINT: &str = "export all parts with the layout repack first";

#[test]
fn a_repack_keeps_the_settings_of_a_part_that_only_a_partial_export_had() {
    let folder = Folder::new("only-hook", &[("widget.fcad", THREE_PARTS)]);
    let export = |more: &[&str]| {
        let all = ["export", "widget.fcad", "--out", "out"];
        folder.told(&[&all[..], more].concat())
    };
    let out = folder.0.join("out");
    let project = out.join("widget.3mf");
    let (exit, text) = export(&[]);
    assert_eq!(exit, 0, "{text}");

    // the design gets a hook, and only the hook is printed
    let more = THREE_PARTS
        .replace(
            "    design(parts: [",
            "    let hook = box(width: 20mm, depth: 20mm, height: 8mm, center: (60mm, 0mm, 40mm))?\n    design(parts: [",
        )
        .replace(
            "part(\"clip\", clip)?,",
            "part(\"clip\", clip)?,\n        part(\"hook\", hook)?,",
        );
    fs::write(folder.0.join("widget.fcad"), more).unwrap();
    let (exit, text) = export(&["--only", "hook"]);
    assert_eq!(exit, 0, "{text}");
    tune(&project, &[("hook", SEVEN_LOOPS)]);
    for wanted in [&["--only", "hook"][..], &["--only", "clip"]] {
        let (exit, text) = export(wanted);
        assert_eq!(exit, 2, "{text}");
        assert_has(&text, &["not_ours", HINT]);
    }

    let (exit, text) = export(&["--layout", "repack"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            ". The new one has the settings of hook, except where the design has its own. The settings of the whole project",
        ],
    );
    assert!(!text.contains("is no part of the design"), "{text}");
    assert!(object_settings(&project, "hook").contains(SEVEN_LOOPS));
    assert!(!object_settings(&project, "clip").contains("wall_loops"));
    assert_eq!(
        kept_settings(&out, "hook"),
        serde_json::json!({"wall_loops": "7"})
    );

    // the way is free again, and the hook still has them
    let (exit, text) = export(&["--only", "hook"]);
    assert_eq!(exit, 0, "{text}");
    assert!(object_settings(&project, "hook").contains(SEVEN_LOOPS));

    // without the hook, its settings wait in the order, and nobody says that they are in the project
    tune(&project, &[("hook", DENSE)]);
    fs::write(folder.0.join("widget.fcad"), THREE_PARTS).unwrap();
    let (exit, text) = export(&["--layout", "repack"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[". part-order.json keeps those of hook, which the new files do not have. "],
    );
    assert!(!text.contains("The new one has the settings"), "{text}");
    assert_eq!(
        kept_settings(&out, "hook"),
        serde_json::json!({"wall_loops": "7", "sparse_infill_density": "40%"})
    );
}

#[test]
fn a_repack_keeps_the_settings_in_a_folder_that_only_had_partial_exports() {
    let folder = Folder::new("only-partial", &[("widget.fcad", THREE_PARTS)]);
    let export = |more: &[&str]| {
        let all = ["export", "widget.fcad", "--out", "out"];
        folder.told(&[&all[..], more].concat())
    };
    let out = folder.0.join("out");
    let project = out.join("widget.3mf");
    let (exit, text) = export(&["--only", "clip", "--only", "lid"]);
    assert_eq!(exit, 0, "{text}");
    tune(&project, &[("clip", SEVEN_LOOPS), ("lid", FOUR_LOOPS)]);

    let (exit, text) = export(&["--only", "clip"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["not_ours", HINT]);
    let (exit, text) = export(&[]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &["not_ours", "export with the layout repack to keep"],
    );
    let (exit, text) = export(&["--anew"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["not_ours"]);
    assert!(!text.contains("layout repack"), "{text}");

    // the lid goes away before the repack, so its settings have no place
    let is_lid = |line: &&str| line.contains("let lid = ") || line.contains("part(\"lid\"");
    let less: Vec<&str> = THREE_PARTS.lines().filter(|line| !is_lid(line)).collect();
    fs::write(folder.0.join("widget.fcad"), less.join("\n")).unwrap();
    let (exit, text) = export(&["--layout", "repack"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "the object \"lid\" is no part of the design, so it was left out",
            ". The new one has the settings of clip, except where the design has its own. Not all settings of lid came along. ",
        ],
    );
    assert!(object_settings(&project, "clip").contains(SEVEN_LOOPS));
    assert!(!object_settings(&project, "base").contains("wall_loops"));
    assert_eq!(
        kept_settings(&out, "clip"),
        serde_json::json!({"wall_loops": "7"})
    );
    assert_eq!(kept_settings(&out, "base"), Value::Null);
}

#[test]
fn naming_every_printed_part_is_a_full_export() {
    let is_base = |line: &&str| line.contains("let base = ") || line.contains("part(\"base\"");
    let model: Vec<&str> = WITH_REFERENCE
        .lines()
        .filter(|line| !is_base(line))
        .collect();
    let model = model.join("\n");
    let folder = Folder::new("only-all", &[("motor.fcad", &model)]);
    let only = [
        "export",
        "motor.fcad",
        "--only",
        "clip",
        "--out",
        "out",
        "--json",
    ];
    let (exit, text) = folder.told(&only);
    assert_eq!(exit, 0, "{text}");
    assert_eq!(
        json_of(&text)["export"]["omitted_parts"],
        serde_json::json!([])
    );
    let out = folder.0.join("out");
    assert!(out.join("assembled/motor.stl").is_file());
    assert!(!out.join("parts/motor.stl").exists());
    let order = json_of(&fs::read_to_string(out.join("part-order.json")).unwrap());
    assert_eq!(order["parts"][0]["id"], "clip");
    let (_, check) = folder.told(&["check", "motor.fcad", "--out", "out", "--json"]);
    assert_eq!(json_of(&check)["files_there"]["state"], "of_this_design");
}
