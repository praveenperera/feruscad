//! Combining parts from several `.3mf` or verified `.fcad` designs onto one print plate

#[path = "shared/folder.rs"]
mod folder;

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{Cursor, Read as _, Write as _};
use std::path::Path;

use folder::{Folder, assert_has};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn run_json(folder: &Folder, args: &[&str]) -> (i32, Value) {
    let (exit, text) = folder.told(args);
    let parsed = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("expected one JSON object ({e}), got:\n{text}"));
    (exit, parsed)
}

fn object_settings_block(file: &Path, part: &str) -> String {
    let mut zip = ZipArchive::new(File::open(file).expect("open 3mf")).expect("read zip");
    let mut text = String::new();
    zip.by_name("Metadata/model_settings.config")
        .expect("model_settings.config")
        .read_to_string(&mut text)
        .expect("utf-8 config");
    let needle = format!("key=\"name\" value=\"{part}\"");
    text.split("<object id=")
        .find(|block| block.contains(&needle))
        .unwrap_or_else(|| panic!("no object {part:?} in:\n{text}"))
        .to_owned()
}

fn patch_3mf(
    source: &Path,
    dest: &Path,
    mutate: impl Fn(&str, String) -> String,
    extra_entries: &[(&str, &str)],
) {
    let data = fs::read(source).expect("read source 3mf");
    let mut reader = ZipArchive::new(Cursor::new(data)).expect("open source zip");
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for i in 0..reader.len() {
        let mut entry = reader.by_index(i).expect("zip entry");
        let name = entry.name().expect("utf-8 entry name").into_owned();
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).expect("read entry");
        let replaced = match String::from_utf8(buf) {
            Ok(text) => mutate(&name, text).into_bytes(),
            Err(err) => err.into_bytes(),
        };
        out.start_file(&name, options).expect("start entry");
        out.write_all(&replaced).expect("write entry");
    }
    for &(name, contents) in extra_entries {
        out.start_file(name, options).expect("start extra entry");
        out.write_all(contents.as_bytes()).expect("write extra");
    }
    let bytes = out.finish().expect("finish zip").into_inner();
    fs::write(dest, bytes).expect("write patched 3mf");
}

const BRACKET_FCAD: &str = r#"//! Two-part bracket design with distinct print settings

/// Clip width
input width: Length = 28mm in 20mm..=40mm

fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "White PLA", color: rgb(255, 255, 255))?
    let clip_shape = box(width, depth: 18mm, height: 8mm, center: (0mm, 0mm, 4mm))?
    let base_shape = box(width: 34mm, depth: 20mm, height: 6mm, center: (45mm, 0mm, 3mm))?
    let clip = part(
        "clip",
        clip_shape,
        filament: white,
        walls: 5,
        infill: 40,
        supports: .FromBed,
    )?
    let base = part(
        "base",
        base_shape,
        filament: white,
        walls: 2,
        infill: 15,
    )?
    design(
        parts: [clip, base],
        requirements: [independent_parts("separate bracket pieces")?],
    )
}
"#;

const SPACER_FCAD: &str = r#"//! Spacer design with brim and solid infill

fn build() -> Result<Design> {
    let cobalt = filament(slot: 2, name: "Cobalt PLA", color: rgb(30, 80, 180))?
    let body = cylinder(radius: 11mm, height: 6mm, at: (0mm, 0mm, 0mm))?
    let washer = part(
        "washer",
        body,
        filament: cobalt,
        walls: 3,
        infill: 100,
        supports: .Off,
        brim: .Width(4mm),
    )?
    design(parts: [washer])
}
"#;

const CAP_FCAD: &str = r#"//! Cap design with a printed part, an extra part, and a reference part

fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "White PLA", color: rgb(255, 255, 255))?
    let cap_solid = box(width: 24mm, depth: 24mm, height: 7mm, center: (0mm, 0mm, 3.5mm))?
    let extra_solid = box(width: 16mm, depth: 16mm, height: 5mm, center: (40mm, 0mm, 2.5mm))?
    let ref_solid = box(width: 10mm, depth: 10mm, height: 10mm, center: (-40mm, 0mm, 5mm))?
    let cap = part("cap", cap_solid, filament: white, walls: 4, infill: 25, brim: .Auto)?
    let extra = part("extra", extra_solid, filament: white)?
    let bolt = reference("bolt", ref_solid, color: rgb(136, 136, 136))?
    design(
        parts: [cap, extra, bolt],
        requirements: [independent_parts("separate cap parts")?],
    )
}
"#;

#[test]
fn combines_3mf_parts_preserves_settings_renders_outputs_and_roundtrips() {
    let folder = Folder::new(
        "plate-basic",
        &[("bracket.fcad", BRACKET_FCAD), ("spacer.fcad", SPACER_FCAD)],
    );
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);
    assert_eq!(folder.told(&["export", "spacer.fcad"]).0, 0);

    let (exit, report) = run_json(
        &folder,
        &[
            "plate",
            "out/bracket/bracket.3mf:clip",
            "out/spacer/spacer.3mf",
            "--out",
            "combined.3mf",
            "--viewer",
            "plate.html",
            "--picture",
            "plate.png",
            "--json",
        ],
    );
    assert_eq!(exit, 0, "{report}");
    assert_eq!(report["ok"], true);
    assert_eq!(report["plates"], 1);
    assert_eq!(report["out"], "combined.3mf");
    assert_eq!(report["viewer"], "plate.html");
    assert_eq!(report["picture"]["path"], "plate.png");
    assert!(report["picture"]["width"].as_u64().unwrap() > 0);
    assert!(report["picture"]["height"].as_u64().unwrap() > 0);

    let parts = report["parts"].as_array().expect("parts array");
    assert_eq!(parts.len(), 2);

    let clip = parts.iter().find(|p| p["name"] == "clip").expect("clip");
    assert_eq!(clip["source_part"], "clip");
    assert_eq!(clip["renamed"], false);
    assert_eq!(clip["wall_loops"], 5);
    assert_eq!(clip["infill_percent"], 40);
    assert_eq!(clip["supports"], "from-bed");
    assert_eq!(clip["brim"], Value::Null);
    assert_eq!(clip["filaments"][0]["slot"], 1);
    assert_eq!(clip["filaments"][0]["name"], "White PLA");

    let washer = parts
        .iter()
        .find(|p| p["name"] == "washer")
        .expect("washer");
    assert_eq!(washer["wall_loops"], 3);
    assert_eq!(washer["infill_percent"], 100);
    assert_eq!(washer["supports"], "off");
    assert_eq!(washer["brim"], "width");
    assert_eq!(washer["brim_mm"], 4.0);
    assert_eq!(washer["filaments"][0]["slot"], 2);
    assert_eq!(washer["filaments"][0]["name"], "Cobalt PLA");

    let combined = folder.0.join("combined.3mf");
    let clip_xml = object_settings_block(&combined, "clip");
    assert_has(
        &clip_xml,
        &[
            "key=\"wall_loops\" value=\"5\"",
            "key=\"sparse_infill_density\" value=\"40%\"",
            "key=\"enable_support\" value=\"1\"",
            "key=\"support_on_build_plate_only\" value=\"1\"",
            "key=\"extruder\" value=\"1\"",
        ],
    );
    let washer_xml = object_settings_block(&combined, "washer");
    assert_has(
        &washer_xml,
        &[
            "key=\"wall_loops\" value=\"3\"",
            "key=\"sparse_infill_density\" value=\"100%\"",
            "key=\"enable_support\" value=\"0\"",
            "key=\"brim_type\" value=\"outer_only\"",
            "key=\"brim_width\" value=\"4\"",
            "key=\"extruder\" value=\"2\"",
        ],
    );

    let html = fs::read_to_string(folder.0.join("plate.html")).expect("read viewer");
    assert_has(&html, &["<!DOCTYPE html>", "clip", "washer"]);

    let png = fs::read(folder.0.join("plate.png")).expect("read png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let (text_exit, text) = folder.told(&[
        "plate",
        "out/bracket/bracket.3mf:clip",
        "out/spacer/spacer.3mf",
        "--out",
        "combined-text.3mf",
    ]);
    assert_eq!(text_exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "clip",
            "5 wall loops",
            "40% infill",
            "supports from the bed",
            "washer",
            "3 wall loops",
            "100% infill",
            "supports off",
            "brim 4.0 mm wide",
            "ok: 2 parts on 1 plate",
        ],
    );

    let (rt_exit, rt_json) = run_json(
        &folder,
        &["plate", "combined.3mf", "--out", "roundtrip.3mf", "--json"],
    );
    assert_eq!(rt_exit, 0, "{rt_json}");
    let rt_parts = rt_json["parts"].as_array().expect("roundtrip parts");
    assert_eq!(rt_parts.len(), 2);
    let rt_clip = rt_parts.iter().find(|p| p["name"] == "clip").unwrap();
    assert_eq!(rt_clip["wall_loops"], 5);
    assert_eq!(rt_clip["infill_percent"], 40);
    assert_eq!(rt_clip["supports"], "from-bed");
    let rt_washer = rt_parts.iter().find(|p| p["name"] == "washer").unwrap();
    assert_eq!(rt_washer["wall_loops"], 3);
    assert_eq!(rt_washer["infill_percent"], 100);
    assert_eq!(rt_washer["brim"], "width");
    assert_eq!(rt_washer["brim_mm"], 4.0);
}

#[test]
fn mixes_3mf_and_verified_fcad_inputs_and_rejects_reference_selector() {
    let folder = Folder::new(
        "plate-mixed",
        &[("bracket.fcad", BRACKET_FCAD), ("cap.fcad", CAP_FCAD)],
    );
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);

    let (exit, report) = run_json(
        &folder,
        &[
            "plate",
            "out/bracket/bracket.3mf:clip",
            "cap.fcad:cap",
            "--out",
            "mixed.3mf",
            "--json",
        ],
    );
    assert_eq!(exit, 0, "{report}");
    let parts = report["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    let cap = parts.iter().find(|p| p["name"] == "cap").expect("cap");
    assert_eq!(cap["wall_loops"], 4);
    assert_eq!(cap["infill_percent"], 25);
    assert_eq!(cap["brim"], "auto");

    let (ref_exit, ref_report) = run_json(
        &folder,
        &["plate", "cap.fcad:bolt", "--out", "nope.3mf", "--json"],
    );
    assert_eq!(ref_exit, 2, "{ref_report}");
    assert_eq!(ref_report["ok"], false);
    assert_eq!(ref_report["problems"][0]["code"], "unknown_part");
    assert_has(
        ref_report["problems"][0]["message"].as_str().unwrap(),
        &["reference part"],
    );
    assert!(!folder.0.join("nope.3mf").exists());
}

#[test]
fn disambiguates_part_name_collisions_deterministically() {
    let folder = Folder::new(
        "plate-collisions",
        &[("alpha.fcad", BRACKET_FCAD), ("beta.fcad", BRACKET_FCAD)],
    );
    assert_eq!(folder.told(&["export", "alpha.fcad"]).0, 0);
    assert_eq!(folder.told(&["export", "beta.fcad"]).0, 0);

    let (exit, report) = run_json(
        &folder,
        &[
            "plate",
            "out/alpha/alpha.3mf:clip",
            "out/beta/beta.3mf:clip",
            "--out",
            "stems.3mf",
            "--json",
        ],
    );
    assert_eq!(exit, 0, "{report}");
    let names: Vec<&str> = report["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["alpha-clip", "beta-clip"]);
    assert_eq!(report["parts"][0]["renamed"], true);
    assert_eq!(report["parts"][0]["source_part"], "clip");

    let (same_exit, same_report) = run_json(
        &folder,
        &[
            "plate",
            "out/alpha/alpha.3mf:clip",
            "out/alpha/alpha.3mf:clip",
            "--out",
            "dupes.3mf",
            "--json",
        ],
    );
    assert_eq!(same_exit, 0, "{same_report}");
    let names: Vec<&str> = same_report["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["clip-1", "clip-2"]);
}

#[test]
fn enforces_bed_size_margin_blocked_corner_and_single_plate_limit() {
    let small_printer = r#"{
        "format": "kit-printer",
        "version": 1,
        "name": "Compact Bed",
        "bed_mm": { "width": 100, "depth": 100, "height": 100 },
        "bed_exclude_areas_mm": [
            { "min_x": 0, "max_x": 35, "min_y": 0, "max_y": 35 }
        ]
    }"#;
    let wide_block = r#"//! Wide tile
fn build() -> Result<Design> {
    let tile = box(width: 75mm, depth: 75mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    design(parts: [part("tile", tile)?])
}
"#;
    let small_block = r#"//! Small tile
fn build() -> Result<Design> {
    let cube = box(width: 30mm, depth: 30mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    design(parts: [part("cube", cube)?])
}
"#;

    let folder = Folder::new(
        "plate-bed",
        &[
            ("small-printer.json", small_printer),
            ("wide.fcad", wide_block),
            ("small.fcad", small_block),
        ],
    );
    assert_eq!(folder.told(&["export", "wide.fcad"]).0, 0);
    assert_eq!(folder.told(&["export", "small.fcad"]).0, 0);

    let (ok_exit, ok_json) = run_json(
        &folder,
        &[
            "plate",
            "out/small/small.3mf",
            "out/small/small.3mf",
            "--printer",
            "small-printer.json",
            "--out",
            "fits.3mf",
            "--json",
        ],
    );
    assert_eq!(ok_exit, 0, "{ok_json}");
    for part in ok_json["parts"].as_array().unwrap() {
        let x = part["spot_mm"][0].as_f64().unwrap();
        let y = part["spot_mm"][1].as_f64().unwrap();
        let clears_blocked_corner = !(x - 15.0 < -15.0 - 1e-3 && y - 15.0 < -15.0 - 1e-3);
        assert!(
            clears_blocked_corner,
            "part intruded into blocked corner: {part}"
        );
    }

    let (overflow_exit, overflow_json) = run_json(
        &folder,
        &[
            "plate",
            "out/wide/wide.3mf",
            "out/wide/wide.3mf",
            "--printer",
            "small-printer.json",
            "--out",
            "overflow.3mf",
            "--json",
        ],
    );
    assert_eq!(overflow_exit, 1, "{overflow_json}");
    assert_eq!(overflow_json["ok"], false);
    assert_eq!(overflow_json["problems"][0]["code"], "plate_layout_refused");
    assert!(!folder.0.join("overflow.3mf").exists());

    let (margin_exit, margin_json) = run_json(
        &folder,
        &[
            "plate",
            "out/wide/wide.3mf",
            "--printer",
            "small-printer.json",
            "--bed-margin",
            "20",
            "--out",
            "margin-fail.3mf",
            "--json",
        ],
    );
    assert_eq!(margin_exit, 1, "{margin_json}");
    assert_eq!(margin_json["problems"][0]["code"], "plate_layout_refused");
    assert!(!folder.0.join("margin-fail.3mf").exists());
}

const CONFIG: &str = "Metadata/model_settings.config";
const MODEL: &str = "3D/3dmodel.model";

/// Writes a 3MF file again with another text in one of its files, which has to be there
fn changed(folder: &Folder, source: &str, dest: &str, file: &str, from: &str, to: &str) {
    let has_changed = Cell::new(false);
    let change = |name: &str, text: String| {
        if name != file {
            return text;
        }
        has_changed.set(text.contains(from));
        text.replacen(from, to, 1)
    };
    patch_3mf(&folder.0.join(source), &folder.0.join(dest), change, &[]);
    assert!(has_changed.get(), "no {from:?} in {file} of {source}");
}

/// The problem with inputs that give no plate, after looking that there is no file
fn refused(folder: &Folder, inputs: &[&str]) -> Value {
    let args = [&["plate"], inputs, &["--out", "refused.3mf", "--json"]].concat();
    let (exit, json) = run_json(folder, &args);
    assert_eq!(exit, 1, "{json}");
    assert!(!folder.0.join("refused.3mf").exists());
    let problem = json["problems"][0].clone();
    assert_eq!(problem["code"], "unsupported_plate_settings");
    problem
}

fn combined(folder: &Folder, inputs: &[&str], out: &str) -> Value {
    let (exit, json) = run_json(
        folder,
        &[&["plate"], inputs, &["--out", out, "--json"]].concat(),
    );
    assert_eq!(exit, 0, "{json}");
    json
}

fn message(problem: &Value) -> &str {
    problem["message"].as_str().expect("a message")
}

const PINNED_FCAD: &str = r#"//! Fixed plate placement in .fcad
fn build() -> Result<Design> {
    let block = box(width: 20mm, depth: 20mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    design(parts: [part("pinned", block, plate: 1, spot: (10mm, 10mm))?])
}
"#;

const RED_FCAD: &str = r#"//! Same slot 1 with a conflicting filament color
fn build() -> Result<Design> {
    let red = filament(slot: 1, name: "Crimson PLA", color: rgb(220, 38, 38))?
    let block = box(width: 20mm, depth: 20mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    design(parts: [part("red-block", block, filament: red)?])
}
"#;

#[test]
fn refuses_what_a_plate_cannot_carry_with_its_name() {
    let folder = Folder::new(
        "plate-refusals",
        &[("bracket.fcad", BRACKET_FCAD), ("pinned.fcad", PINNED_FCAD)],
    );
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);
    let bracket = "out/bracket/bracket.3mf";
    let clip = "<metadata key=\"name\" value=\"clip\"/>";
    let body = format!("<part id=\"2\" subtype=\"normal_part\">\n   {clip}");
    let zone = "<part id=\"99\" subtype=\"modifier_part\"><metadata key=\"name\" value=\"dense-zone\"/></part>";
    let plate = "<metadata key=\"plater_id\" value=\"1\"/>";
    let from_bed = "<metadata key=\"support_on_build_plate_only\" value=\"1\"/>";
    let cases: [(&str, &str, String, [&str; 2]); 10] = [
        (
            CONFIG,
            from_bed,
            String::new(),
            ["support_on_build_plate_only=nothing", "enable_support=1"],
        ),
        (
            CONFIG,
            clip,
            format!("{clip}<metadata key=\"fuzzy_skin\" value=\"contour\"/>"),
            ["fuzzy_skin", "contour"],
        ),
        (
            CONFIG,
            clip,
            format!("{clip}<metadata key=\"brim_type\" value=\"painted\"/>"),
            ["brim_type", "painted"],
        ),
        (
            CONFIG,
            &body,
            format!("{body}<metadata key=\"wall_loops\" value=\"8\"/>"),
            ["wall_loops", "of part"],
        ),
        (
            CONFIG,
            clip,
            format!("{clip}{zone}"),
            ["dense-zone", "modifier_part"],
        ),
        (
            CONFIG,
            plate,
            format!("{plate}<metadata key=\"curr_bed_type\" value=\"Textured PEI Plate\"/>"),
            ["curr_bed_type", "Textured"],
        ),
        (
            MODEL,
            "<triangle ",
            "<triangle paint_seam=\"4\" ".into(),
            ["paint_seam", "<triangle>"],
        ),
        (
            MODEL,
            "<triangle ",
            "<triangle paint_fuzzy_skin=\"4\" ".into(),
            ["paint_fuzzy_skin", "<triangle>"],
        ),
        (
            MODEL,
            "<item ",
            "<item printable=\"0\" ".into(),
            ["printable=\"0\"", "<item>"],
        ),
        (
            MODEL,
            "<resources>",
            "<metadata name=\"NozzleType\">0.6</metadata><resources>".into(),
            ["NozzleType", "the metadata"],
        ),
    ];
    for (file, from, to, told) in cases {
        changed(&folder, bracket, "changed.3mf", file, from, &to);
        let problem = refused(&folder, &["changed.3mf:clip"]);
        assert_has(message(&problem), &["changed.3mf"]);
        assert_has(message(&problem), &told);
    }

    // what is about another part does not matter
    changed(
        &folder,
        bracket,
        "changed.3mf",
        CONFIG,
        clip,
        &format!("{clip}<metadata key=\"fuzzy_skin\" value=\"contour\"/>"),
    );
    let problem = refused(&folder, &["changed.3mf"]);
    assert_eq!(problem["part"], "clip");
    assert_has(problem["hint"].as_str().unwrap(), &["FILE:PART"]);
    let made = combined(&folder, &["changed.3mf:base"], "base.3mf");
    assert_eq!(made["parts"][0]["name"], "base");

    let project = "Metadata/project_settings.config";
    patch_3mf(
        &folder.0.join(bracket),
        &folder.0.join("project.3mf"),
        |_, text| text,
        &[(project, "{\"layer_height\":\"0.16\"}")],
    );
    let problem = refused(&folder, &["project.3mf:clip"]);
    assert_has(message(&problem), &[project]);
    assert_eq!(problem["part"], Value::Null);

    let problem = refused(&folder, &["pinned.fcad"]);
    assert_has(message(&problem), &["pinned", "fixed bed spot"]);
}

#[test]
fn a_slot_holds_one_filament_and_keeps_its_name_and_color() {
    let silk = RED_FCAD
        .replace("slot: 1", "slot: 3")
        .replace("Crimson PLA", "Cobalt silk")
        .replace("rgb(220, 38, 38)", "rgb(30, 80, 180)");
    let folder = Folder::new(
        "plate-slots",
        &[
            ("bracket.fcad", BRACKET_FCAD),
            ("red.fcad", RED_FCAD),
            ("silk.fcad", &silk),
            ("spacer.fcad", SPACER_FCAD),
        ],
    );
    for file in ["bracket.fcad", "silk.fcad", "spacer.fcad"] {
        assert_eq!(folder.told(&["export", file]).0, 0);
    }

    // a model and a file disagree about slot 1
    let problem = refused(&folder, &["out/bracket/bracket.3mf:clip", "red.fcad"]);
    let text = message(&problem);
    assert_has(
        text,
        &[
            "red.fcad",
            "slot 1",
            "#DC2626",
            "#FFFFFF",
            "out/bracket/bracket.3mf",
        ],
    );
    assert_eq!(text.matches("red-block").count(), 1, "{text}");
    assert!(!text.contains("refused"), "{text}");

    // two slots with one color, and a file that does not say what is in slot 2
    changed(
        &folder,
        "out/spacer/spacer.3mf",
        "bare.3mf",
        MODEL,
        " pid=\"",
        " partnumber=\"",
    );
    let bare = folder.0.join("bare.3mf");
    patch_3mf(
        &bare.clone(),
        &bare,
        |_, text| {
            let parts: Vec<&str> = text.split(" pindex=\"").collect();
            let ends = parts[1..].iter().map(|own| own.split_once('"').unwrap().1);
            [parts[0]].into_iter().chain(ends).collect()
        },
        &[],
    );
    let alone = combined(&folder, &["bare.3mf"], "alone.3mf");
    let unknown = json!([{"slot": 2, "is_chosen": true, "name": null, "color": null}]);
    assert_eq!(alone["parts"][0]["filaments"], unknown);
    let cobalt = json!([{"slot": 2, "is_chosen": true, "name": "Cobalt PLA", "color": "#1E50B4"}]);
    let silk = json!([{"slot": 3, "is_chosen": true, "name": "Cobalt silk", "color": "#1E50B4"}]);
    let inputs = ["bare.3mf", "out/silk/silk.3mf", "out/spacer/spacer.3mf"];
    combined(&folder, &inputs, "slots.3mf");
    // a color without a name leaves the name to the others, also in a file that plate wrote
    let spacer = "out/spacer/spacer.3mf";
    let name = "<base name=\"Cobalt PLA\"";
    changed(
        &folder,
        spacer,
        "nameless.3mf",
        MODEL,
        name,
        "<base name=\"\"",
    );
    let nameless = json!([{"slot": 2, "is_chosen": true, "name": null, "color": "#1E50B4"}]);
    let made = combined(&folder, &["nameless.3mf"], "nameless-plate.3mf");
    assert_eq!(made["parts"][0]["filaments"], nameless);
    let made = combined(&folder, &["nameless-plate.3mf", spacer], "named.3mf");
    for part in made["parts"].as_array().unwrap() {
        assert_eq!(part["filaments"], cobalt, "{part}");
    }
    // the file itself has them too
    let again = combined(&folder, &["slots.3mf"], "again.3mf");
    for part in again["parts"].as_array().unwrap() {
        let is_silk = part["name"] == "red-block";
        let own = if is_silk { &silk } else { &cobalt };
        assert_eq!(&part["filaments"], own, "{part}");
    }
}

const PAINTED_FCAD: &str = r#"//! A tile with a red top

fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "White PLA", color: rgb(255, 255, 255))?
    let red = filament(slot: 2, name: "Red PLA", color: rgb(200, 20, 20))?
    let plate = box(width: 40mm, depth: 20mm, height: 3mm, center: (0mm, 0mm, 0mm))?
    let shape = plate.painted().with_color(rgb(255, 255, 255))?
    let shape = shape.with_face_color(faces().facing(Z), rgb(200, 20, 20))?
    let tile = part_of_bodies("tile", [painted_body("tile", shape, [red, white])?])?
    let bolt = box(width: 5mm, depth: 5mm, height: 5mm, center: (0mm, 0mm, 50mm))?
    let bolt = reference("bolt", bolt, color: rgb(90, 90, 90))?
    design(
        parts: [tile, bolt],
        requirements: [independent_parts("the bolt is beside the tile")?],
    )
}
"#;

#[test]
fn colors_without_a_slot_are_refused_and_painted_faces_keep_theirs() {
    let folder = Folder::new(
        "plate-colors",
        &[("bracket.fcad", BRACKET_FCAD), ("tile.fcad", PAINTED_FCAD)],
    );
    for file in ["bracket.fcad", "tile.fcad"] {
        assert_eq!(folder.told(&["export", file]).0, 0);
    }
    let config = |name: &str, text: String| {
        if name != CONFIG {
            return text;
        }
        let lines = text.lines().filter(|line| !line.contains("\"extruder\""));
        lines.collect::<Vec<_>>().join("\n")
    };
    let (bracket, bare) = ("out/bracket/bracket.3mf", "bare.3mf");
    patch_3mf(&folder.0.join(bracket), &folder.0.join(bare), config, &[]);
    let problem = refused(&folder, &["bare.3mf:clip"]);
    assert_has(
        message(&problem),
        &[
            "bare.3mf",
            "clip",
            "White PLA",
            "#FFFFFF",
            "no filament slot",
            "filament(slot: 2",
        ],
    );

    let filaments = json!([
        {"slot": 1, "is_chosen": true, "name": "White PLA", "color": "#FFFFFF"},
        {"slot": 2, "is_chosen": true, "name": "Red PLA", "color": "#C81414"},
    ]);
    combined(&folder, &["out/tile/tile.3mf"], "tile.3mf");
    let again = combined(&folder, &["tile.3mf"], "again.3mf");
    assert_eq!(again["parts"][0]["filaments"], filaments);
    // both slots in one color stay two slots
    changed(
        &folder,
        "tile.3mf",
        "twins.3mf",
        MODEL,
        "#C81414",
        "#FFFFFF",
    );
    combined(&folder, &["twins.3mf"], "twins-again.3mf");
    let twins = combined(&folder, &["twins-again.3mf"], "twins-last.3mf");
    let mut same = filaments;
    same[1]["color"] = "#FFFFFF".into();
    assert_eq!(twins["parts"][0]["filaments"], same);

    // the other files of an export have no slots for painted faces and references
    for file in ["plate-1.3mf", "assembly.3mf"] {
        let problem = refused(&folder, &[&format!("out/tile/{file}")]);
        assert_has(message(&problem), &[file, "named after the design"]);
    }
}

#[test]
fn what_a_model_warns_about_is_told() {
    let rib = r#"//! A base with a thin rib

fn build() -> Result<Design> {
    let holes = for i in 0..=1 { circle(radius: i * 2mm) }
    dbg(holes[1]?.area())
    let base = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let top = box(width: 16mm, depth: 0.2mm, height: 5mm, center: (0mm, 0mm, 11.5mm))?
    design(parts: [part("base", base.join(top)?)?])
}
"#;
    let folder = Folder::new("plate-warnings", &[("rib.fcad", rib)]);
    let (exit, text) = folder.told(&["plate", "rib.fcad", "--out", "rib.3mf"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "dbg rib.fcad:5: ",
            "warning[unanswered_failure]: this step failed, and nothing answered it",
            "warning: rib.fcad: ",
            "wide at the narrowest place",
            "filament 1 (not chosen",
            "ok: 1 part on 1 plate, with 2 warnings, in ",
        ],
    );
    let json = combined(&folder, &["rib.fcad"], "again.3mf");
    let model = &json["models"][0];
    assert_eq!(model["file"], "rib.fcad");
    assert_eq!(model["problems"][0]["code"], "unanswered_failure");
    assert_eq!(model["log"][0]["line"], 5);
    let warnings = json["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_has(
        warnings[0].as_str().unwrap(),
        &["rib.fcad: ", "wide at the narrowest place"],
    );
    assert_eq!(json["parts"][0]["filaments"][0]["is_chosen"], false);
}

#[test]
fn a_file_in_inches_keeps_its_size() {
    let small = BRACKET_FCAD
        .replace("28mm in 20mm..=40mm", "5mm in 4mm..=6mm")
        .replace(
            "depth: 18mm, height: 8mm, center: (0mm, 0mm, 4mm)",
            "depth: 4mm, height: 1mm, center: (0mm, 0mm, 0.5mm)",
        );
    let folder = Folder::new("plate-inches", &[("small.fcad", &small)]);
    assert_eq!(folder.told(&["export", "small.fcad"]).0, 0);
    let (mm, inch) = ("unit=\"millimeter\"", "unit=\"inch\"");
    changed(&folder, "out/small/small.3mf", "inch.3mf", MODEL, mm, inch);
    let json = combined(&folder, &["inch.3mf:clip"], "plate.3mf");
    let size = json["parts"][0]["size_mm"].as_array().unwrap();
    let mut size: Vec<f64> = size.iter().map(|x| x.as_f64().unwrap()).collect();
    size.sort_by(f64::total_cmp);
    for (found, wanted) in size.iter().zip([25.4, 101.6, 127.0]) {
        assert!((found - wanted).abs() < 1e-3, "{size:?}");
    }
}

#[test]
fn rejects_unknown_part_unsafe_archive_and_overwriting_input() {
    let folder = Folder::new("plate-errors", &[("bracket.fcad", BRACKET_FCAD)]);
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);

    let (exit, json) = run_json(
        &folder,
        &[
            "plate",
            "out/bracket/bracket.3mf:nonexistent",
            "--out",
            "missing.3mf",
            "--json",
        ],
    );
    assert_eq!(exit, 2, "{json}");
    assert_eq!(json["problems"][0]["code"], "unknown_part");
    assert_eq!(
        json["problems"][0]["available"],
        serde_json::json!(["clip", "base"])
    );

    let (overwrite_exit, overwrite_json) = run_json(
        &folder,
        &[
            "plate",
            "out/bracket/bracket.3mf:clip",
            "--out",
            "out/bracket/bracket.3mf",
            "--json",
        ],
    );
    assert_eq!(overwrite_exit, 2, "{overwrite_json}");
    assert_eq!(overwrite_json["ok"], false);

    let unsafe_zip = folder.0.join("unsafe.3mf");
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    out.start_file("../escape.txt", options).unwrap();
    out.write_all(b"nope").unwrap();
    fs::write(&unsafe_zip, out.finish().unwrap().into_inner()).unwrap();

    let (zip_exit, zip_json) = run_json(
        &folder,
        &["plate", "unsafe.3mf", "--out", "escaped.3mf", "--json"],
    );
    assert_eq!(zip_exit, 2, "{zip_json}");
    assert_eq!(zip_json["ok"], false);

    let duplicate_3mf = folder.0.join("duplicate-names.3mf");
    patch_3mf(
        &folder.0.join("out/bracket/bracket.3mf"),
        &duplicate_3mf,
        |name, text| {
            if name == "3D/3dmodel.model" {
                text.replace("name=\"base\"", "name=\"clip\"")
            } else if name == "Metadata/model_settings.config" {
                text.replace(
                    "<metadata key=\"name\" value=\"base\"/>",
                    "<metadata key=\"name\" value=\"clip\"/>",
                )
            } else {
                text
            }
        },
        &[],
    );
    let (dup_exit, dup_json) = run_json(
        &folder,
        &[
            "plate",
            "duplicate-names.3mf:clip",
            "--out",
            "dup.3mf",
            "--json",
        ],
    );
    assert_eq!(dup_exit, 2, "{dup_json}");
    assert_eq!(dup_json["problems"][0]["code"], "name_taken");
    assert!(!folder.0.join("dup.3mf").exists());

    let bad_fcad = r#"//! Overlapping parts fail verification
fn build() -> Result<Design> {
    let a = box(width: 20mm, depth: 20mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let b = box(width: 20mm, depth: 20mm, height: 6mm, center: (5mm, 0mm, 3mm))?
    design(parts: [part("one", a)?, part("two", b)?])
}
"#;
    fs::write(folder.0.join("invalid.fcad"), bad_fcad).unwrap();
    let (bad_exit, bad_json) = run_json(
        &folder,
        &["plate", "invalid.fcad", "--out", "invalid.3mf", "--json"],
    );
    assert_eq!(bad_exit, 1, "{bad_json}");
    assert_eq!(bad_json["problems"][0]["code"], "not_verified");
    assert!(!folder.0.join("invalid.3mf").exists());
}

#[test]
fn every_name_that_the_answer_lists_works_as_a_selector() {
    let folder = Folder::new("plate-names", &[("bracket.fcad", BRACKET_FCAD)]);
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);
    for [one, two] in [["Clip: big", "clip.3mf"], ["M3/M4 clip", "b.fcad:c"]] {
        let rename = |name: &str, text: String| match name {
            MODEL => text
                .replace("name=\"clip\"", &format!("name=\"{one}\""))
                .replace("name=\"base\"", &format!("name=\"{two}\"")),
            _ => text,
        };
        let source = folder.0.join("out/bracket/bracket.3mf");
        patch_3mf(&source, &folder.0.join("named.3mf"), rename, &[]);
        let asked = ["plate", "named.3mf:other", "--out", "no.3mf", "--json"];
        let (exit, json) = run_json(&folder, &asked);
        assert_eq!(exit, 2, "{json}");
        let listed = json["problems"][0]["available"].as_array().unwrap().clone();
        assert_eq!(listed, [one, two]);
        for name in listed {
            let name = name.as_str().unwrap();
            let made = combined(&folder, &[&format!("named.3mf:{name}")], "one.3mf");
            assert_eq!(made["parts"].as_array().unwrap().len(), 1);
            assert_eq!(made["parts"][0]["source_part"], name);
        }
    }
}

#[test]
fn a_slot_that_orcaslicer_ignores_is_told() {
    let folder = Folder::new("plate-idle-slot", &[("bracket.fcad", BRACKET_FCAD)]);
    assert_eq!(folder.told(&["export", "bracket.fcad"]).0, 0);
    let name = "<metadata key=\"name\" value=\"clip\"/>";
    let (part, slot) = (
        "<part id=\"2\" subtype=\"normal_part\">\n   ",
        "<metadata key=\"extruder\" value=\"2\"/>",
    );
    changed(
        &folder,
        "out/bracket/bracket.3mf",
        "idle.3mf",
        CONFIG,
        &format!("{part}{name}"),
        &format!("{part}{name}{slot}"),
    );
    let made = combined(&folder, &["idle.3mf:clip"], "plate.3mf");
    assert_eq!(made["parts"][0]["filaments"][0]["slot"], 1);
    let warnings = made["warnings"].as_array().unwrap();
    assert_eq!(
        warnings[0],
        "idle.3mf: filament slot 2 of the only body of part \"clip\" does not count, as OrcaSlicer takes the one of the object"
    );
    assert_eq!(warnings.len(), 1);
}
