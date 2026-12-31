//! Printer profiles, printable plates and assembly previews through the CLI.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::process::Command;

use feruscad_check::{Limits, read_file, read_project};
use serde_json::{Value, json};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

fn project(model: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("model.fcad"), model).unwrap();
    dir
}

fn profile(dir: &TempDir, mut settings: Value) {
    settings["format"] = json!("kit-printer");
    settings["version"] = json!(1);
    fs::write(dir.path().join("printer.json"), settings.to_string()).unwrap();
}

fn export(dir: &TempDir, out: &str, args: &[&str], exit: i32) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_feruscad"))
        .current_dir(dir.path())
        .args(["export", "model.fcad", "--json", "--out", out])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(exit), "{result:?}");
    let cli: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(cli["ok"], exit == 0, "{cli}");
    assert_eq!(cli["printer"]["chosen"], "beside_model");
    assert!(!cli["report"]["answers"].as_array().unwrap().is_empty());
    let folder = dir.path().join(out);
    if exit == 0 {
        assert!(folder.join("report.json").is_file());
        assert!(folder.join("viewer.html").is_file());
        assert_eq!(
            folder.join("plate-1.3mf").is_file(),
            !args.contains(&"--viewer-only")
        );
    } else if exit == 1 {
        assert!(!folder.join("report.json").exists());
        assert!(!folder.join("plate-1.3mf").exists());
    }
    cli
}

fn entry<'a>(list: &'a Value, key: &str, name: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|v| v[key] == name)
        .unwrap_or_else(|| panic!("missing {key}={name} in {list}"))
}

fn answer<'a>(cli: &'a Value, id: &str, verdict: &str) -> &'a Value {
    let found = entry(&cli["report"]["answers"], "id", id);
    assert_eq!(found["verdict"], verdict, "{found}");
    assert_eq!(found["excepted"], false);
    found
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn sliding_clearance_tracks_each_filament_bias() {
    let dir = project(
        r#"//! A slide beside a stop

/// Material in both parts
input stock: Text = "PLA" in 3..=4

fn build() -> Result<Design> {
    let spool = filament(slot: 1, name: stock, color: rgb(90, 90, 90))?
    let block = box(width: 12mm, depth: 12mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let fixed = part("fixed", block, filament: spool)?
    let slide = part("slide", block.moved(X * 12.16mm)?, filament: spool)?
    design(parts: [fixed, slide], fits: [clearance(fixed, slide, .Sliding)?])
}"#,
    );
    profile(
        &dir,
        json!({"material_clearance_bias_mm": {
            "pla": -0.04, "petg": 0.05, "abs": 0.1, "asa": 0.12
        }}),
    );
    for (material, gap, exit) in [
        ("PLA", 0.16, 0),
        ("PETG", 0.25, 1),
        ("ABS", 0.3, 1),
        ("ASA", 0.32, 1),
    ] {
        let cli = export(&dir, material, &[&format!("stock={material}")], exit);
        let fit = answer(
            &cli,
            "clearance:fixed+slide",
            if exit == 0 { "holds" } else { "fails" },
        );
        assert_eq!(fit["designed"]["per_side_mm"], gap, "{fit}");
        assert_eq!(fit["measured"], "0.16mm");
        if exit == 1 {
            assert!(
                fit["text"]
                    .as_str()
                    .unwrap()
                    .contains("more than usual for the filament"),
                "{fit}"
            );
        }
    }
}

fn contrast(model: &str, relaxed: Value, strict: Value, id: &str) -> (Value, Value) {
    let dir = project(model);
    profile(&dir, relaxed);
    let pass = export(&dir, "pass", &[], 0);
    assert_eq!(answer(&pass, id, "holds")["is_warning"], false);
    profile(&dir, strict);
    let refused = export(&dir, "refused", &[], 1);
    assert_eq!(refused["report"]["counts"]["open"], 1);
    (pass, refused)
}

#[test]
fn a_wider_nozzle_raises_the_required_fin_width() {
    let model = r#"//! A thin fin on a base

/// Required wall width
input minimum: Length = 0.8mm in 0.5mm..=1.2mm

fn build() -> Result<Design> {
    let base = box(width: 24mm, depth: 18mm, height: 3mm, center: (0mm, 0mm, 1.5mm))?
    let fin = box(width: 0.8mm, depth: 18mm, height: 9mm, center: (0mm, 0mm, 6mm))?
    let shape = base.join(fin)?
    let fin = part("fin", shape, least_width: minimum)?
    let sample = part("sample", shape.moved(X * 30mm)?)?
    design(parts: [fin, sample])
}"#;
    let dir = project(model);
    profile(&dir, json!({"nozzle_mm": 0.4}));
    let pass = export(&dir, "narrow", &[], 0);
    assert_eq!(
        answer(&pass, "body-width:sample", "holds")["is_warning"],
        false
    );
    profile(&dir, json!({"nozzle_mm": 0.8}));
    let wide = export(&dir, "wide", &[], 0);
    let sample = answer(&wide, "body-width:sample", "holds");
    assert_eq!(sample["is_warning"], true);
    assert_eq!(
        answer(&wide, "body-width:fin", "holds")["is_warning"],
        false
    );

    let refused = export(&dir, "strict", &["minimum=1mm"], 1);
    let wall = answer(&refused, "body-width:fin", "fails");
    assert_eq!(sample["limits"], wall["limits"]);
    assert_eq!(sample["measured"], wall["measured"]);
    assert_eq!(wall["measured"], "0.8mm", "{wall}");
    assert_eq!(wall["limits"], "at least 1mm");
    assert!(wall["place"].is_string());
}

#[test]
fn a_lower_overhang_limit_rejects_the_ramp() {
    let model = r#"//! A ramp with one sloping face
fn build() -> Result<Design> {
    let side = polygon([(0mm, 0mm), (24mm, 0mm), (36mm, 12mm), (0mm, 12mm)])?
    let ramp = side.extrude(20mm, on: FRONT)?
    design(parts: [part("ramp", ramp, most_overhang: 1mm2)?])
}"#;
    let (pass, refused) = contrast(
        model,
        json!({"max_overhang_deg": 50}),
        json!({"max_overhang_deg": 35}),
        "overhang:ramp",
    );
    assert_eq!(answer(&pass, "overhang:ramp", "holds")["measured"], "0mm2");
    let slope = answer(&refused, "overhang:ramp", "fails");
    assert_eq!(slope["measured"], "339.4113mm2", "{slope}");
    assert_eq!(slope["limits"], "at most 1mm2");
    assert!(
        slope["text"]
            .as_str()
            .unwrap()
            .contains("55 degrees of level")
    );
}

#[test]
fn an_unsupported_bridge_warns_only_beyond_the_profile_span() {
    let dir = project(
        r#"//! An 18 mm bridge
fn build() -> Result<Design> {
    let post = box(width: 8mm, depth: 12mm, height: 10mm, center: (-13mm, 0mm, 5mm))?
    let roof = box(width: 34mm, depth: 12mm, height: 3mm, center: (0mm, 0mm, 10.5mm))?
    let arch = roof.join(post)?.join(post.moved(X * 26mm)?)?
    design(parts: [part("arch", arch)?])
}"#,
    );
    for (span, out, warning) in [(25, "long", false), (12, "short", true)] {
        profile(&dir, json!({"max_bridge_mm": span}));
        let cli = export(&dir, out, &[], 0);
        let bridge = answer(&cli, "overhang:arch", "holds");
        assert_eq!(bridge["is_warning"], warning, "{bridge}");
        assert_eq!(bridge["measured"], "216mm2", "{bridge}");
        if warning {
            assert_eq!(bridge["limits"], "at most 1mm2");
            assert!(
                bridge["text"]
                    .as_str()
                    .unwrap()
                    .contains("9 mm from the walls"),
                "{bridge}"
            );
        } else {
            assert!(
                bridge["text"]
                    .as_str()
                    .unwrap()
                    .contains("prints without supports")
            );
        }
    }
}

const BED_MM: f64 = 256.0;

fn bed(margin: Value) -> Value {
    json!({
        "bed_mm": {"width": BED_MM, "depth": BED_MM},
        "bed_margin_mm": margin
    })
}

#[test]
fn a_fixed_spot_can_touch_but_not_cross_the_left_margin() {
    let model = r#"//! A tile 8 mm from the left edge
fn build() -> Result<Design> {
    let tile = box(width: 20mm, depth: 16mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    design(parts: [part("tile", tile, plate: 1, spot: (-110mm, 0mm))?])
}"#;
    let (_, refused) = contrast(
        model,
        bed(json!({"left": 8, "right": 15})),
        bed(json!({"left": 15, "right": 8})),
        "bed:tile",
    );
    let bed = answer(&refused, "bed:tile", "fails");
    assert_eq!(bed["measured"], "7mm", "{bed}");
    assert!(
        bed["text"]
            .as_str()
            .unwrap()
            .contains("margin of 15 mm along the left edge")
    );
}

const PANELS: &str = r#"//! A pair of panels
fn build() -> Result<Design> {
    let panel = box(width: 112mm, depth: 180mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    let rear = part("rear", panel, walls: 3, infill: 15)?
    let front = part("front", panel.moved(Z * 12mm)?, walls: 7, infill: 42)?
    design(parts: [rear, front])
}"#;

/// Simulate saving an object setting in OrcaSlicer without changing the model.
fn add_front_brim(file: &Path) {
    const CONFIG: &str = "Metadata/model_settings.config";
    let mut archive = ZipArchive::new(Cursor::new(fs::read(file).unwrap())).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        if entry.name().unwrap() != CONFIG {
            out.raw_copy_file(entry).unwrap();
            continue;
        }
        let mut xml = String::new();
        entry.read_to_string(&mut xml).unwrap();
        // Object metadata is indented two spaces, body metadata three.
        let front = "\n  <metadata key=\"name\" value=\"front\"/>\n";
        assert_eq!(xml.matches(front).count(), 1);
        let brim = "  <metadata key=\"brim_type\" value=\"outer_only\"/>\n";
        let xml = xml.replace(front, &format!("{front}{brim}"));
        out.start_file(CONFIG, SimpleFileOptions::default())
            .unwrap();
        out.write_all(xml.as_bytes()).unwrap();
    }
    fs::write(file, out.finish().unwrap().into_inner()).unwrap();
}

fn panels(out: &Path, plates: [u64; 2], margin: f64, front_brim: Option<&str>) {
    let build = read_project(&out.join("model.3mf"), &Limits::USUAL).unwrap();
    assert_eq!(build.items.len(), 2);
    let order = read(&out.join("part-order.json"));
    let parts = order["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    let report = read(&out.join("report.json"));
    for (i, (id, walls, infill)) in [("rear", 3, 15), ("front", 7, 42)].into_iter().enumerate() {
        let plate = plates[i];
        assert_eq!(parts[i]["id"], id);
        assert_eq!(parts[i]["plate"], plate);
        let part = entry(&report["parts"], "id", id);
        assert_eq!(part["wall_loops"], walls);
        assert_eq!(part["infill_percent"], infill);
        let file = out.join(format!("plate-{plate}.3mf"));
        let project = read_project(&file, &Limits::USUAL).unwrap();
        assert_eq!(
            project.items.len(),
            plates.iter().filter(|&&p| p == plate).count()
        );
        let item = project.items.iter().find(|item| item.name == id).unwrap();
        let brim = if id == "front" { front_brim } else { None };
        for panel in [&build.items[i], item] {
            assert_eq!(panel.name, id);
            assert_eq!(panel.settings["wall_loops"], walls.to_string());
            assert_eq!(
                panel.settings["sparse_infill_density"],
                format!("{infill}%")
            );
            assert_eq!(
                panel.settings.get("brim_type").map(String::as_str),
                brim,
                "{id}"
            );
        }
        let b = item.bodies[0].mesh.bounds();
        assert!(b.low.x >= margin && b.low.y >= margin, "{b:?}");
        assert!(
            b.high.x <= BED_MM - margin && b.high.y <= BED_MM - margin,
            "{b:?}"
        );
    }
    assert_eq!(out.join("plate-2.3mf").exists(), plates[1] == 2);
    assert!(!out.join("plate-3.3mf").exists());
}

#[test]
fn repacking_and_regenerating_keep_panel_settings_and_remove_retired_plates() {
    let dir = project(PANELS);
    let out = dir.path().join("plates");
    profile(&dir, bed(json!(5)));
    export(&dir, "plates", &[], 0);
    panels(&out, [1, 1], 5.0, None);

    profile(&dir, bed(json!(15)));
    let refused = export(&dir, "plates", &[], 2);
    assert_eq!(refused["export"]["problem"]["code"], "order_changed");
    panels(&out, [1, 1], 5.0, None);

    add_front_brim(&out.join("model.3mf"));
    let split = export(&dir, "plates", &["--layout", "repack"], 0);
    let moved = entry(&split["export"]["moved"], "part", "front");
    assert_eq!(moved["slot"], 2);
    assert_eq!(moved["from"]["plate"], 1);
    assert_eq!(moved["to"]["plate"], 2);
    panels(&out, [1, 2], 15.0, Some("outer_only"));
    assert!(out.join("pictures/plate-2.png").is_file());

    profile(&dir, bed(json!(5)));
    let joined = export(&dir, "plates", &["--layout", "regenerate"], 0);
    assert_eq!(joined["export"]["layout"], "regenerate");
    panels(&out, [1, 1], 5.0, None);
    assert!(!out.join("pictures/plate-2.png").exists());
}

fn scene(out: &Path) -> Value {
    let html = fs::read_to_string(out.join("viewer.html")).unwrap();
    let data = html.split_once("var DATA = ").unwrap().1;
    serde_json::from_str(data.split_once(";\n").unwrap().0).unwrap()
}

fn meshes(path: &Path) -> Vec<String> {
    let mut names: Vec<_> = read_file(path, &Limits::USUAL)
        .unwrap()
        .into_iter()
        .map(|mesh| mesh.name)
        .collect();
    names.sort();
    names
}

#[test]
fn oversized_hardware_stays_in_the_assembly_beside_twelve_printed_parts() {
    let printed: Vec<_> = (1..=12).map(|i| format!("pad-{i:02}")).collect();
    let pads = printed
        .iter()
        .enumerate()
        .map(|(i, id)| format!(r#"part("{id}", pad, place: ({}mm, 0mm, 0mm))?"#, i * 14))
        .collect::<Vec<_>>()
        .join(", ");
    let dir = project(&format!(
        r#"//! Twelve pads between two long rails
fn build() -> Result<Design> {{
    let rail = box(width: 320mm, depth: 6mm, height: 4mm, center: (80mm, 0mm, 2mm))?
    let top = reference("rail-a", rail, place: (0mm, 20mm, 0mm))?
    let bottom = reference("rail-b", rail, place: (0mm, -20mm, 0mm))?
    let pad = box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    design(parts: [top, {pads}, bottom])
}}"#
    ));
    profile(&dir, json!({"bed_margin_mm": 10}));
    let cli = export(&dir, "kit", &[], 0);
    let out = dir.path().join("kit");
    assert_eq!(cli["export"]["notes"], json!([]));
    assert!(
        fs::read(out.join("pictures/overview.png"))
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
    let list = read(&out.join("parts.json"));
    assert_eq!(list["part_counts"], json!({"printed": 12, "reference": 2}));
    assert_eq!(list["plates"].as_array().unwrap().len(), 1);
    assert_eq!(list["plates"][0]["parts"], json!(printed));
    assert_eq!(meshes(&out.join("plate-1.3mf")), printed);
    assert_eq!(meshes(&out.join("model.3mf")), printed);
    assert!(!out.join("plate-2.3mf").exists());

    let viewer = scene(&out);
    assert_eq!(viewer["parts"].as_array().unwrap().len(), 14);
    let mut assembly = printed.clone();
    for id in ["rail-a", "rail-b"] {
        assembly.push(id.to_owned());
        let part = entry(&list["parts"], "id", id);
        assert_eq!(part["role"], "reference");
        assert_eq!(part["mesh"], format!("assembled/{id}.stl"));
        assert!(out.join(format!("assembled/{id}.stl")).is_file());
        assert!(!out.join(format!("parts/{id}.stl")).exists());
        assert_eq!(entry(&viewer["parts"], "name", id)["role"], "reference");
    }
    assert_eq!(meshes(&out.join("assembly.3mf")), assembly);
    for check in ["bed", "body-width", "overhang", "foot"] {
        let prefix = format!("{check}:");
        let mut checked: Vec<_> = cli["report"]["answers"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["id"].as_str().unwrap().strip_prefix(&prefix))
            .collect();
        checked.sort();
        assert_eq!(checked, printed, "{check}");
    }
}

#[test]
fn identical_viewer_only_exports_keep_the_same_report_and_scene() {
    let dir = project(PANELS);
    profile(&dir, json!({"bed_margin_mm": 15}));
    let out = dir.path().join("preview");
    let preview = || {
        let cli = export(&dir, "preview", &["--viewer-only"], 0);
        answer(&cli, "bed:front", "holds");
        let mut files: Vec<_> = fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, [".print-files.json", "report.json", "viewer.html"]);
        let manifest = read(&out.join(".print-files.json"));
        let tracked = manifest["files"].as_array().unwrap();
        assert_eq!(tracked.len(), 2);
        for path in ["report.json", "viewer.html"] {
            let record = entry(&manifest["files"], "path", path);
            assert_eq!(record["sha256"].as_array().unwrap().len(), 1);
            assert_eq!(record["sha256"][0].as_str().unwrap().len(), 64);
        }
        let report = read(&out.join("report.json"));
        assert_eq!(report["is_preview"], true);
        assert_eq!(report["files"], json!([]));
        assert_eq!(report["digest"].as_str().unwrap().len(), 64);
        assert_eq!(report["digest"], cli["report"]["digest"]);
        assert_eq!(report["parts"][1]["wall_loops"], 7);
        let viewer = scene(&out);
        assert_eq!(viewer["parts"][0]["name"], "rear");
        assert_eq!(viewer["parts"][1]["name"], "front");
        (manifest, report, viewer)
    };
    let first = preview();
    assert_eq!(preview(), first);
}
