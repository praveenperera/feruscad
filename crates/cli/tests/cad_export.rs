//! Export the same verified geometry to the four CAD applications

#[path = "shared/folder.rs"]
mod folder;

use std::f64::consts::PI;
use std::fs;
use std::io::{Cursor, Read as _};

use cfb::CompoundFile;
use feruscad_exchange::{Exchange, Inputs, Limits, Policy, Selection, Target};
use feruscad_files::{FileUnit, parasolid::read_parasolid, read_fcstd, read_stl};
use feruscad_kernel::{Mesh, Surface, Tolerance};
use flate2::read::ZlibDecoder;
use folder::{Folder, assert_has};
use serde_json::Value;
use zip::ZipArchive;

const PLATE: &str = include_str!("../../project/tests/fixtures/plate.fcad");
const ALL: &[&str] = &[
    "--fcstd",
    "plate.FCStd",
    "--ipt",
    "plate.IPT",
    "--sldprt",
    "plate.SLDPRT",
    "--f3d",
    "plate.F3D",
];

fn export(folder: &Folder, args: &[&str]) -> Value {
    let args = [&["export", "model.fcad", "--json"][..], args].concat();
    let (exit, text) = folder.told(&args);
    assert_eq!(exit, 0, "{text}");
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["ok"], true);
    report
}

fn reopen(folder: &Folder, path: &str) -> Mesh {
    reopen_bodies(folder, path, 1)
}

fn reopen_bodies(folder: &Folder, path: &str, expected_bodies: usize) -> Mesh {
    let bytes = fs::read(folder.0.join(path)).unwrap();
    if path.ends_with(".SLDPRT") {
        // unwrap the single-body partition as a neutral Parasolid transmission
        let mut file = CompoundFile::open_strict(Cursor::new(bytes)).unwrap();
        let mut stream = file.open_stream("Contents/Config-0-Partition").unwrap();
        let mut section = Vec::new();
        stream.read_to_end(&mut section).unwrap();
        let mut payload = Vec::new();
        ZlibDecoder::new(&section[28..])
            .read_to_end(&mut payload)
            .unwrap();
        let start = 6 + usize::from(u16::from_be_bytes(payload[4..6].try_into().unwrap()));
        let mut xb = b"PS\0\0\0\x33: TRANSMIT FILE created by modeller version 1300000".to_vec();
        xb.extend(&payload[start..start + 25]);
        let records = &payload[start + 25..];
        if records.starts_with(&[0, 101]) {
            xb.extend([0, 74, 0, 0, 0, 1, 0, 2, 0, 0, 0, 1, 0, 1]);
            xb.extend(&records[8..10]);
            xb.extend(&records[29..]);
        } else {
            xb.extend(records);
        }
        let part = read_parasolid(&xb).unwrap();
        assert_eq!(part.bodies.len(), expected_bodies);
        return part.bodies[0].solid.to_mesh();
    }
    let session = Exchange::open(Inputs::new(path, &bytes), Limits::default()).unwrap();
    assert_eq!(
        session.inspect().definitions.known,
        expected_bodies,
        "{path} {:?}",
        session.inspect()
    );
    let selected = session.select(Selection::Whole).unwrap();
    let mut stl = Vec::new();
    session
        .plan(selected, Target::StlBinary, Policy::Standard)
        .unwrap()
        .execute(&mut stl, |_| {})
        .unwrap();
    read_stl(&stl, FileUnit::Millimeter).unwrap()
}

fn check_files(
    folder: &Folder,
    report: &Value,
    width: f64,
    depth: f64,
    inventor: &str,
    fusion: &str,
) {
    let output = &report["export"];
    assert_eq!(output["fcstd"]["file"], "plate.FCStd");
    assert!(output["history"].is_null());
    let cad = output["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for (entry, format, editability) in [
        (&cad[0], "ipt", inventor),
        (&cad[1], "sldprt", "editable_history"),
        (&cad[2], "f3d", fusion),
    ] {
        assert_eq!(entry["format"], format);
        assert_eq!(entry["path"], format!("plate.{}", format.to_uppercase()));
        assert_eq!(entry["part"], "plate");
        assert_eq!(entry["editability"], editability, "{entry}");
        assert_eq!(entry["native_verified"], false);
        assert!(!entry["transfers"].as_array().unwrap().is_empty());
    }
    let volume = width * 400. - 90. * (1. - PI / 4.) - PI * (9. * depth + 16.);
    // the pad needs recomputation in FreeCAD, so check the saved sketch directly
    let fcstd = fs::read(folder.0.join("plate.FCStd")).unwrap();
    let document = read_fcstd(&fcstd).unwrap();
    assert!(document.objects.iter().any(|o| o.kind == "PartDesign::Pad"));
    let mut zip = ZipArchive::new(Cursor::new(fcstd)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(
        xml.contains(&format!("EndX=\"{width}\"")),
        "{}",
        xml.lines()
            .filter(|l| l.contains("LineSegment"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    for path in ["plate.IPT", "plate.SLDPRT", "plate.F3D"] {
        let mesh = reopen(folder, path);
        let size = mesh.bounds().unwrap().size();
        assert!(
            (size.x - width).abs() < 1e-4
                && (size.y - 40.).abs() < 1e-4
                && (size.z - 10.).abs() < 1e-4,
            "{path} {size:?}"
        );
        // readers triangulate the two bores and the corner with different chord tolerances
        assert!(
            (mesh.volume() - volume).abs() < 3.,
            "{path} {} vs {volume}",
            mesh.volume()
        );
    }
}

#[test]
fn checked_history_and_strict_refusal_for_the_top_blind_hole() {
    let folder = Folder::new("cad-top", &[("model.fcad", PLATE), ("plate.IPT", "mine")]);
    let (exit, text) = folder.told(
        &[
            &["export", "model.fcad", "--cad-history", "strict"][..],
            ALL,
        ]
        .concat(),
    );
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "strict Inventor history refused",
            "plate",
            "zero dimension loses its parameter",
        ],
    );
    assert_eq!(fs::read(folder.0.join("plate.IPT")).unwrap(), b"mine");
    assert!(!folder.0.join("plate.FCStd").exists());
    // a later refusal must also leave an earlier writer's destination untouched
    fs::write(folder.0.join("plate.SLDPRT"), "old").unwrap();
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--cad-history",
        "strict",
        "--sldprt",
        "plate.SLDPRT",
        "--f3d",
        "plate.F3D",
        "--json",
    ]);
    assert_eq!(exit, 2, "{text}");
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_has(
        report["export"]["problem"]["message"].as_str().unwrap(),
        &["Fusion", "unsupported pocket support or direction"],
    );
    assert_eq!(fs::read(folder.0.join("plate.SLDPRT")).unwrap(), b"old");
    assert!(!folder.0.join("plate.F3D").exists());
    for (args, width) in [(&[][..], 60.), (&["width=72mm"][..], 72.)] {
        let report = export(
            &folder,
            &[ALL, &["--cad-history", "allow-fixed"], args].concat(),
        );
        check_files(&folder, &report, width, 10., "fixed_solid", "fixed_solid");
    }
}

#[test]
fn strict_history_keeps_a_plate_with_both_cuts_from_the_xy_plane() {
    // the Inventor writer needs a literal zero at the stock origin and sketches without offsets
    let plate = PLATE
        .replace(
            "rectangle(width, height: 40mm, at: (half, 20mm))",
            "rectangle(width: 60mm, height: 40mm, at: (30mm, 20mm))",
        )
        .replace(
            "rounded.drill(at: (half, 20mm, thick), way: -Z, radius: 3mm)?",
            "rounded.cut(circle(radius: 3mm, at: (half, 20mm))?.extrude(8mm)?)?",
        )
        .replace(
            "bored.drill(at: (12mm, 20mm, thick), way: -Z, radius: 2mm, depth: 4mm)?",
            "bored.cut(circle(radius: 2mm, at: (12mm, 20mm))?.extrude(4mm)?)?",
        );
    let folder = Folder::new("cad-bottom", &[("model.fcad", &plate)]);
    let report = export(&folder, &[ALL, &["--cad-history", "strict"]].concat());
    check_files(
        &folder,
        &report,
        60.,
        8.,
        "editable_history",
        "editable_history",
    );
}

#[test]
fn strict_history_uses_resolved_sizes() {
    let sizes = r#"{"sizes":{"width":"61mm"},"variants":{"wide":{"width":"7cm"}}}"#;
    let folder = Folder::new("cad-sizes", &[("model.fcad", PLATE), ("sizes.json", sizes)]);
    let variant = &["--file", "sizes.json", "--variant", "wide"][..];
    for (args, width) in [
        (variant.to_vec(), 70.),
        ([variant, &["width=72mm"]].concat(), 72.),
    ] {
        let report = export(
            &folder,
            &[
                &["--sldprt", "plate.SLDPRT", "--cad-history", "strict"][..],
                &args,
            ]
            .concat(),
        );
        assert_eq!(
            report["export"]["cad"][0]["editability"],
            "editable_history"
        );
        assert!((reopen(&folder, "plate.SLDPRT").bounds().unwrap().size().x - width).abs() < 1e-4);
    }
}

const PAIR: &str = r#"//! Two plates
fn build() -> Result<Design> {
    let base = rectangle(width: 20mm, height: 12mm)?.extrude(3mm)?
    let top = rectangle(width: 10mm, height: 8mm, at: (30mm, 0mm))?.extrude(2mm)?
    design(parts: [part("base", base)?, part("top", top)?])
}
"#;

#[test]
fn multiple_parts_need_one_explicit_selection() {
    let folder = Folder::new("cad-pair", &[("model.fcad", PAIR), ("old.F3D", "mine")]);
    for extra in [&[][..], &["--cad-part", "absent"][..]] {
        let (exit, text) =
            folder.told(&[&["export", "model.fcad", "--f3d", "old.F3D"][..], extra].concat());
        assert_eq!(exit, 2, "{text}");
        assert_has(&text, &["base", "top", "Available parts"]);
        assert_eq!(fs::read(folder.0.join("old.F3D")).unwrap(), b"mine");
    }
    let report = export(&folder, &["--f3d", "old.F3D", "--cad-part", "top"]);
    assert_eq!(report["export"]["cad"][0]["part"], "top");
    assert!((reopen(&folder, "old.F3D").volume() - 160.).abs() < 0.01);
}

#[test]
fn partial_capture_uses_only_the_verified_part_and_explains_the_loss() {
    let partial = PAIR
        .replace(
            "width: 20mm, height: 12mm",
            "width: 20mm, height: 12mm, at: (10mm, 6mm)",
        )
        .replace(
            "let top = rectangle(width: 10mm, height: 8mm, at: (30mm, 0mm))?.extrude(2mm)?",
            "let top = base.moved((30mm, 0mm, 0mm))?",
        );
    let folder = Folder::new(
        "cad-partial",
        &[("model.fcad", &partial), ("plate.IPT", "mine")],
    );
    let args = [
        &["export", "model.fcad", "--cad-part", "top"][..],
        &ALL[2..],
    ]
    .concat();
    let (exit, text) = folder.told(&[&args[..], &["--cad-history", "strict"]].concat());
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "strict CAD history refused",
            "capture_omission",
            "top",
            "base.moved(",
        ],
    );
    assert_eq!(fs::read(folder.0.join("plate.IPT")).unwrap(), b"mine");
    let report = export(
        &folder,
        &[&args[2..], &["--cad-history", "allow-fixed"]].concat(),
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for entry in cad {
        assert_eq!(entry["editability"], "fixed_solid");
        assert_eq!(entry["native_verified"], false);
        assert!(
            entry["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "capture_omission"
                    && t["consequence"].as_str().unwrap().contains("top")),
            "{entry}"
        );
        assert!((reopen(&folder, entry["path"].as_str().unwrap()).volume() - 720.).abs() < 0.01);
    }
    let (exit, text) = folder.told(&args);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "fixed_solid",
            "capture_omission",
            "0 native Inventor runs",
            "0 native SOLIDWORKS runs",
            "0 native Fusion runs",
            "internal Fusion encoder",
        ],
    );
    assert!(
        !text.contains("fusion_encoder_notice"),
        "raw encoder notices should be collapsed in text output: {text}"
    );
    let f3d_transfers = report["export"]["cad"][2]["transfers"].as_array().unwrap();
    assert!(
        f3d_transfers
            .iter()
            .any(|t| t["reason"] == "fusion_encoder_notice"),
        "JSON output should keep full encoder notices: {f3d_transfers:?}"
    );
    let report = export(
        &folder,
        &[
            &ALL[2..],
            &["--cad-part", "base", "--cad-history", "strict"],
        ]
        .concat(),
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for entry in cad {
        assert_eq!(entry["part"], "base");
        assert_eq!(entry["editability"], "editable_history", "{entry}");
    }
}

#[test]
fn invalid_options_and_colliding_destinations_leave_files_intact() {
    let folder = Folder::new("cad-args", &[("model.fcad", PAIR), ("old.ipt", "mine")]);
    for args in [
        &["--ipt", "wrong.f3d"][..],
        &["--sldprt", "wrong.ipt"],
        &["--f3d", "wrong.ipt"],
        &["--cad-part", "top"],
        &["--cad-history", "strict"],
        &["--cad-history", "allow-fixed"],
        &["--viewer-only", "--ipt", "old.ipt"],
        &["--viewer-only", "--f3d", "part.f3d"],
        &["--viewer-only", "--sldprt", "part.sldprt"],
        &["--ipt", "old.ipt", "--sldprt", "old.ipt"],
    ] {
        let (exit, text) = folder.told(&[&["export", "model.fcad", "--json"][..], args].concat());
        assert_eq!(exit, 2, "{args:?}: {text}");
        let report: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(report["problems"][0]["code"], "bad_command", "{text}");
    }
    #[cfg(unix)]
    {
        fs::hard_link(folder.0.join("old.ipt"), folder.0.join("alias.sldprt")).unwrap();
        let (exit, text) = folder.told(&[
            "export",
            "model.fcad",
            "--cad-part",
            "base",
            "--ipt",
            "old.ipt",
            "--sldprt",
            "alias.sldprt",
        ]);
        assert_eq!(exit, 2, "{text}");
        assert_has(&text, &["already writes old.ipt"]);
    }
    assert_eq!(fs::read(folder.0.join("old.ipt")).unwrap(), b"mine");
}

#[test]
fn history_writer_failure_falls_back_to_checked_fixed_in_allow_fixed_mode() {
    let overlap = r#"//! Plate with overlapping holes
fn build() -> Result<Design> {
    let s = rectangle(width: 60mm, height: 30mm, at: (30mm, 15mm))?.extrude(5mm)?
    let r = s
        .drill(at: (12mm, 15mm, 5mm), way: -Z, radius: 3mm)?
        .drill(at: (16mm, 15mm, 5mm), way: -Z, radius: 3mm)?
    design(parts: [part("plate", r)?])
}
"#;
    let folder = Folder::new(
        "cad-overlap",
        &[("model.fcad", overlap), ("overlap.ipt", "mine")],
    );
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--ipt",
        "overlap.ipt",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 2, "{text}");
    assert_eq!(fs::read(folder.0.join("overlap.ipt")).unwrap(), b"mine");

    let report = export(
        &folder,
        &["--ipt", "overlap.ipt", "--cad-history", "allow-fixed"],
    );
    let entry = &report["export"]["cad"][0];
    assert_eq!(entry["part"], "plate");
    assert_eq!(entry["editability"], "fixed_solid");
    assert_eq!(entry["native_verified"], false);
    assert!(
        entry["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "history_writer_failed"),
        "{entry}"
    );
    let mesh = reopen(&folder, "overlap.ipt");
    let bounds = mesh.bounds().unwrap();
    assert!((bounds.high.x - bounds.low.x - 60.).abs() < 0.01);
    assert!((bounds.high.y - bounds.low.y - 30.).abs() < 0.01);
    assert!((bounds.high.z - bounds.low.z - 5.).abs() < 0.01);
}

#[test]
fn hyphenated_part_names_keep_editable_history_and_report_original_name() {
    let single = r#"//! Single hyphenated part
fn build() -> Result<Design> {
    let s = rectangle(width: 20mm, height: 12mm, at: (10mm, 6mm))?.extrude(3mm)?
    design(parts: [part("left-door", s)?])
}
"#;
    let folder = Folder::new("cad-hyphen-single", &[("model.fcad", single)]);
    let report = export(
        &folder,
        &[
            "--ipt",
            "door.IPT",
            "--sldprt",
            "door.SLDPRT",
            "--f3d",
            "door.F3D",
            "--cad-history",
            "strict",
        ],
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for entry in cad {
        assert_eq!(entry["part"], "left-door");
        assert_eq!(entry["editability"], "editable_history", "{entry}");
        let transfers = entry["transfers"].as_array().unwrap();
        let renamed = transfers
            .iter()
            .find(|t| t["property"] == "name" && t["reason"] == "part_name_translated")
            .unwrap_or_else(|| panic!("missing part_name_translated transfer: {entry}"));
        assert_eq!(renamed["outcome"], "translated");
        assert_has(renamed["consequence"].as_str().unwrap(), &["left_door"]);
        assert!((reopen(&folder, entry["path"].as_str().unwrap()).volume() - 720.).abs() < 0.01);
    }

    let pair = r#"//! Pair with hyphenated sibling
fn build() -> Result<Design> {
    let base = rectangle(width: 20mm, height: 12mm)?.extrude(3mm)?
    let lid = rectangle(width: 10mm, height: 8mm, at: (30mm, 0mm))?.extrude(2mm)?
    design(parts: [part("base", base)?, part("top-lid", lid)?])
}
"#;
    let folder = Folder::new("cad-hyphen-pair", &[("model.fcad", pair)]);
    for (part_name, volume) in [("base", 720.), ("top-lid", 160.)] {
        let report = export(
            &folder,
            &[
                "--cad-part",
                part_name,
                "--ipt",
                "part.IPT",
                "--f3d",
                "part.F3D",
                "--cad-history",
                "strict",
            ],
        );
        let cad = report["export"]["cad"].as_array().unwrap();
        assert_eq!(cad.len(), 2);
        for entry in cad {
            assert_eq!(entry["part"], part_name);
            assert_eq!(entry["editability"], "editable_history", "{entry}");
            assert!(
                (reopen(&folder, entry["path"].as_str().unwrap()).volume() - volume).abs() < 0.01
            );
        }
    }
}

#[test]
fn multi_body_flush_inlay_reports_merged_bodies_and_refuses_strict() {
    let inlay = r#"//! Flush inlay in a second color
fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "white", color: rgb(250, 250, 250))?
    let blue = filament(slot: 2, name: "blue", color: rgb(20, 40, 200))?
    let full = rectangle(width: 40mm, height: 20mm)?.extrude(3mm)?
    let mark = box(width: 10mm, depth: 5mm, height: 1mm, center: (0mm, 0mm, 2.5mm))?
    let plate = full.cut(mark)?
    design(parts: [part_of_bodies("sign", [body("plate", plate)?, body("mark", mark, blue)?], filament: white)?])
}
"#;
    let folder = Folder::new("cad-inlay", &[("model.fcad", inlay), ("sign.IPT", "mine")]);
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--ipt",
        "sign.IPT",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "strict CAD history refused",
            "bodies_merged",
            "plate",
            "mark",
            "white",
            "blue",
        ],
    );
    assert_eq!(fs::read(folder.0.join("sign.IPT")).unwrap(), b"mine");

    let report = export(
        &folder,
        &[
            "--ipt",
            "sign.IPT",
            "--sldprt",
            "sign.SLDPRT",
            "--f3d",
            "sign.F3D",
            "--cad-history",
            "allow-fixed",
        ],
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for entry in cad {
        assert_eq!(entry["part"], "sign");
        assert_eq!(entry["editability"], "fixed_solid");
        let transfers = entry["transfers"].as_array().unwrap();
        assert!(
            !transfers
                .iter()
                .any(|t| t["property"] == "solid" && t["outcome"] == "preserved"),
            "{entry}"
        );
        let merged = transfers
            .iter()
            .find(|t| t["property"] == "bodies" && t["reason"] == "bodies_merged")
            .unwrap_or_else(|| panic!("missing bodies_merged transfer: {entry}"));
        assert_eq!(merged["outcome"], "unsupported");
        let detail = merged["consequence"].as_str().unwrap();
        assert_has(detail, &["plate", "mark", "white", "blue"]);
        assert!((reopen(&folder, entry["path"].as_str().unwrap()).volume() - 2400.).abs() < 0.01);
    }
}

#[test]
fn disconnected_pieces_refuse_ipt_and_sldprt_with_actionable_hint_and_allow_f3d() {
    let pair = r#"//! Two loose blocks in one part
fn build() -> Result<Design> {
    let a = box(width: 10mm, depth: 10mm, height: 3mm, center: (-10mm, 0mm, 1.5mm))?
    let b = box(width: 10mm, depth: 10mm, height: 3mm, center: (10mm, 0mm, 1.5mm))?
    design(parts: [part("pair", a.join(b)?, pieces: 2)?])
}
"#;
    let folder = Folder::new("cad-loose", &[("model.fcad", pair), ("pair.IPT", "mine")]);
    for (flag, file) in [("--ipt", "pair.IPT"), ("--sldprt", "pair.SLDPRT")] {
        let (exit, text) = folder.told(&["export", "model.fcad", flag, file]);
        assert_eq!(exit, 2, "{text}");
        assert_has(&text, &["needs one connected solid", "found 2", flag]);
        assert!(!text.contains("--select"), "{text}");
    }
    assert_eq!(fs::read(folder.0.join("pair.IPT")).unwrap(), b"mine");
    assert!(!folder.0.join("pair.SLDPRT").exists());

    let report = export(&folder, &["--f3d", "pair.F3D"]);
    let entry = &report["export"]["cad"][0];
    assert_eq!(entry["part"], "pair");
    assert_eq!(entry["editability"], "fixed_solid");
    assert!((reopen_bodies(&folder, "pair.F3D", 2).volume() - 600.).abs() < 0.01);
}

#[test]
fn threaded_curved_part_refuses_ipt_without_silent_facets() {
    let rod = r#"//! Short threaded rod whose helical faces need facets in STEP
fn build() -> Result<Design> {
    let r = threaded_rod(diameter: 10mm, pitch: 2mm, length: 6mm, clearance: 0.4mm)?
    design(parts: [part("rod", r)?])
}
"#;
    let folder = Folder::new("cad-thread", &[("model.fcad", rod), ("rod.IPT", "mine")]);
    let (exit, text) = folder.told(&["export", "model.fcad", "--ipt", "rod.IPT"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["rod", "without facets", "omit --ipt"]);
    assert_eq!(fs::read(folder.0.join("rod.IPT")).unwrap(), b"mine");
}

#[test]
fn separate_multi_body_part_keeps_exact_f3d_and_reports_only_metadata_loss() {
    let pair = r#"//! Two separate bodies in one part
fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "white", color: rgb(250, 250, 250))?
    let blue = filament(slot: 2, name: "blue", color: rgb(20, 40, 200))?
    let a = box(width: 10mm, depth: 10mm, height: 3mm, center: (-10mm, 0mm, 1.5mm))?
    let b = box(width: 10mm, depth: 10mm, height: 3mm, center: (10mm, 0mm, 1.5mm))?
    design(parts: [part_of_bodies("pair", [body("left", a)?, body("right", b, blue)?], filament: white, pieces: 2)?])
}
"#;
    let folder = Folder::new("cad-separate-bodies", &[("model.fcad", pair)]);
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--f3d",
        "pair.F3D",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "strict CAD history refused",
            "body_metadata_omitted",
            "use --step or --fcstd",
        ],
    );

    let report = export(&folder, &["--f3d", "pair.F3D"]);
    let entry = &report["export"]["cad"][0];
    assert_eq!(entry["part"], "pair");
    assert_eq!(entry["editability"], "fixed_solid");
    let transfers = entry["transfers"].as_array().unwrap();
    assert!(
        !transfers.iter().any(|t| t["reason"] == "bodies_merged"),
        "separate bodies must not be reported as merged: {entry}"
    );
    assert!(
        transfers
            .iter()
            .any(|t| t["property"] == "solid" && t["outcome"] == "preserved"),
        "exact unmerged geometry should remain preserved: {entry}"
    );
    let meta = transfers
        .iter()
        .find(|t| t["property"] == "bodies" && t["reason"] == "body_metadata_omitted")
        .unwrap_or_else(|| panic!("missing body_metadata_omitted transfer: {entry}"));
    assert_eq!(meta["outcome"], "unsupported");
    assert_has(
        meta["consequence"].as_str().unwrap(),
        &["left", "right", "white", "blue"],
    );
    assert!((reopen_bodies(&folder, "pair.F3D", 2).volume() - 600.).abs() < 0.01);
}

#[test]
fn filament_print_turn_and_requirements_keep_editable_history() {
    let model = r#"//! Plate with non-shape metadata that must not drop editable history
/// Plate thickness
input thick: Length = 3mm in 2mm..=8mm
fn build() -> Result<Design> {
    let blue = filament(slot: 1, name: "blue", color: rgb(20, 40, 200))?
    let s = rectangle(width: 24mm, height: 12mm, at: (12mm, 6mm))?.extrude(thick)?
    let p = part("plate", s, filament: blue, print: turn(180deg, around: X))?
    design(parts: [p], requirements: [mass_at_most(p, 50g, density: 1.24g/cm3)?])
}
"#;
    let folder = Folder::new("cad-nonshape", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[
            "--ipt",
            "plate.IPT",
            "--sldprt",
            "plate.SLDPRT",
            "--f3d",
            "plate.F3D",
            "--cad-history",
            "strict",
        ],
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for entry in cad {
        assert_eq!(entry["part"], "plate");
        assert_eq!(entry["editability"], "editable_history", "{entry}");
        let transfers = entry["transfers"].as_array().unwrap();
        assert!(
            transfers
                .iter()
                .any(|t| t["property"] == "places" && t["reason"] == "capture_omission"),
            "{entry}"
        );
        assert!(
            transfers
                .iter()
                .any(|t| t["property"] == "requirements" && t["reason"] == "capture_omission"),
            "{entry}"
        );
        assert!((reopen(&folder, entry["path"].as_str().unwrap()).volume() - 864.).abs() < 0.01);
    }
}

const STRICT_PIN: &[&str] = &["--cad-part", "pin", "--cad-history", "strict"];

fn strict_refusal(folder: &Folder, flag: &str, file: &str, why: &str) -> String {
    let path = folder.0.join(file);
    fs::write(&path, "previous").unwrap();
    let (exit, text) = folder.told(&[&["export", "model.fcad", flag, file], STRICT_PIN].concat());
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &[why]);
    assert_eq!(fs::read(path).unwrap(), b"previous");
    text
}

fn check_pin(folder: &Folder, sizes: &[&str]) {
    let report = export(
        folder,
        &[STRICT_PIN, &["--ipt", "pin.IPT", "--f3d", "pin.F3D"], sizes].concat(),
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 2);
    for (entry, path) in cad.iter().zip(["pin.IPT", "pin.F3D"]) {
        assert_eq!(entry["part"], "pin");
        assert_eq!(entry["path"], path);
        assert_eq!(entry["editability"], "editable_history", "{entry}");
        assert_eq!(entry["native_verified"], false);
        let bytes = fs::read(folder.0.join(path)).unwrap();
        let session = Exchange::open(Inputs::new(path, &bytes), Limits::default()).unwrap();
        let plan = session
            .plan(
                session.select(Selection::Whole).unwrap(),
                Target::Step,
                Policy::Standard,
            )
            .unwrap();
        let mut step = vec![];
        plan.execute(&mut step, |_| {}).unwrap();
        let model = feruscad_files::read_step(&step, Tolerance::new(0.001, 3.).unwrap()).unwrap();
        let solids = model.solids().unwrap();
        assert_eq!(solids.len(), 1);
        let solid = &solids[0];
        assert!(
            solid.topology().unwrap().faces().iter().any(|face| {
                matches!(face.surface(), Surface::Cylinder { axis, radius, hollow: false }
                if axis.through.x.abs() < 1e-6
                    && (axis.through.y + 60.).abs() < 1e-6
                    && (radius - 2.5).abs() < 1e-6
                    && (face.bounds().size().z - 16.).abs() < 1e-6)
            }),
            "{path}"
        );
        assert!(solid.bounds().low.z.abs() < 1e-6);
        // STEP readback measures the triangulated cylinder at a three-degree chord angle
        assert!(
            (solid.volume() - 100. * PI).abs() < 0.2,
            "{path}: {}",
            solid.volume()
        );
    }
}

fn check_boss_refusal(folder: &Folder) {
    let text = strict_refusal(folder, "--sldprt", "pin.SLDPRT", "offset boss");
    assert!(
        !text.contains("offset pad") && !text.contains("capture_omission"),
        "{text}"
    );
}

#[test]
fn constant_ground_primitives_match_extrusions() {
    for shape in [
        "box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm, 10mm, 3mm))?",
        "rectangle(width: 30mm, height: 20mm, at: (15mm, 10mm))?.extrude(6mm)?",
    ] {
        let model = format!(
            "//! Block\nfn build() -> Result<Design> {{\n    design(parts: [part(\"pin\", {shape})?])\n}}"
        );
        let folder = Folder::new("cad-block", &[("model.fcad", &model)]);
        let report = export(&folder, &[&ALL[2..], STRICT_PIN].concat());
        let cad = report["export"]["cad"].as_array().unwrap();
        assert_eq!(cad.len(), 3);
        for entry in cad {
            assert_eq!(entry["editability"], "editable_history", "{entry}");
            let mesh = reopen(&folder, entry["path"].as_str().unwrap());
            assert!((mesh.volume() - 3600.).abs() < 1e-4);
        }
    }
    for shape in [
        "cylinder(radius: 2.5mm, height: 16mm, at: (0mm, -60mm, 0mm))?",
        "circle(radius: 2.5mm, at: (0mm, -60mm))?.extrude(16mm)?",
    ] {
        let model = format!(
            "//! Pin\nfn build() -> Result<Design> {{\n    design(parts: [part(\"pin\", {shape})?])\n}}"
        );
        let folder = Folder::new("cad-cylinder", &[("model.fcad", &model)]);
        check_pin(&folder, &[]);
        check_boss_refusal(&folder);
    }
}

#[test]
fn marble_track_pin_is_independent_of_track_height() {
    let track = include_str!("../../../models/ladder/marble-track.fcad");
    let folder = Folder::new("cad-track", &[("model.fcad", track)]);
    check_pin(&folder, &[]);
    check_pin(&folder, &["high=65mm"]);
    check_boss_refusal(&folder);
}

#[test]
fn live_ground_offset_reaches_all_three_writers() {
    let model = r#"//! Adjustable block
/// Base height
input z0: Length = 0mm in 0mm..=5mm
fn build() -> Result<Design> {
    let stock = box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm, 10mm, 3mm + z0))?
    design(parts: [part("pin", stock)?])
}"#;
    let folder = Folder::new("cad-live", &[("model.fcad", model)]);
    for (flag, file, why) in [
        ("--ipt", "pin.IPT", "offset sketch plane"),
        ("--sldprt", "pin.SLDPRT", "offset pad"),
        ("--f3d", "pin.F3D", "offset base"),
    ] {
        strict_refusal(&folder, flag, file, why);
    }
}

#[test]
fn overriding_a_sibling_input_cannot_replace_a_local_of_the_same_name() {
    let model = r#"//! Two heights
/// Height of the stock
input height: Int = 3 in 1..=6
fn build() -> Result<Design> {
    let other = rectangle(width: 12mm, height: 10mm, at: (24mm, 0mm))?.extrude(height * 1mm)?
    let height = 5mm
    let pin = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(height)?
    design(parts: [part("other", other)?, part("pin", pin)?])
}"#;
    let folder = Folder::new("cad-shadow", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[STRICT_PIN, &["height=4", "--ipt", "pin.IPT"]].concat(),
    );
    assert_eq!(
        report["export"]["cad"][0]["editability"],
        "editable_history"
    );
    assert_eq!(reopen(&folder, "pin.IPT").bounds().unwrap().size().z, 5.);
}

#[test]
fn omitted_drivers_and_unknown_design_changes_block_strict_history() {
    for (global, binding, why) in [
        (
            "let arc = 4mm * 90deg.radians()",
            "let h = arc / 2",
            "line 2: 4mm * 90deg.radians()",
        ),
        (
            "fn size_of_pin() -> Length { 5mm }",
            "let h = size_of_pin()",
            "size_of_pin()",
        ),
        (
            "/// Pin length\ninput count: Int = 3 in 1..=5",
            "let h = count * 2mm",
            "line 3: count",
        ),
        (
            "let _stock_height = 5mm",
            "let h = _stock_height",
            "line 2: 5mm",
        ),
        (
            "/// Select an alternate design\ninput alternate: Bool = false",
            "if alternate { return design(parts: [other]) }\n    let h = 4mm",
            "if alternate",
        ),
    ] {
        let model = format!(
            r#"//! Two parts
{global}
fn build() -> Result<Design> {{
    let other = part("stock", rectangle(width: 12mm, height: 10mm, at: (24mm, 0mm))?.extrude(2mm)?)?
    {binding}
    let height = h + 1mm
    let stock = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(height)?
    design(parts: [other, part("pin", stock)?])
}}"#
        );
        let folder = Folder::new("cad-reach", &[("model.fcad", &model)]);
        let text = strict_refusal(&folder, "--ipt", "pin.IPT", why);
        assert_has(
            &text,
            &[
                "strict CAD history refused for part pin",
                "capture_omission",
            ],
        );
    }
}

#[test]
fn non_returning_if_and_unrelated_split_preserve_strict_history() {
    for body in [
        r#"if tall > 8mm { return Err(fault("too tall")) }"#,
        r#"if tall > 8mm { ensure(tall < 8mm, "too tall")? }"#,
        "if tall > 8mm { dbg(tall) }",
    ] {
        let model = format!(
            r#"//! Guarded pin
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
fn build() -> Result<Design> {{
    let pin = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?
    {body}
    design(parts: [part("pin", pin)?])
}}"#
        );
        let folder = Folder::new("cad-guard-if", &[("model.fcad", &model)]);
        let report = export(
            &folder,
            &[STRICT_PIN, &["--ipt", "pin.IPT", "--f3d", "pin.F3D"]].concat(),
        );
        let cad = report["export"]["cad"].as_array().unwrap();
        assert_eq!(cad.len(), 2);
        for entry in cad {
            assert_eq!(entry["editability"], "editable_history", "{body}: {entry}");
        }
    }

    let split_model = r#"//! Split sibling
fn build() -> Result<Design> {
    let other = box(width: 20mm, depth: 10mm, height: 4mm, center: (30mm, 0mm, 2mm))?
    let cut = plane(at: (30mm, 0mm, 0mm), facing: direction((1mm, 0mm, 0mm))?)?
    let piece = split("other", other, seams: [seam(cut, .Flat)?])?
    let pin = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(5mm)?
    design(parts: [piece, part("pin", pin)?])
}"#;
    let folder = Folder::new("cad-split-sibling", &[("model.fcad", split_model)]);
    let report = export(
        &folder,
        &[STRICT_PIN, &["--ipt", "pin.IPT", "--f3d", "pin.F3D"]].concat(),
    );
    for entry in report["export"]["cad"].as_array().unwrap() {
        assert_eq!(entry["editability"], "editable_history", "{entry}");
    }

    let named_limit = r#"//! Named check limit
/// Pin height
input tall: Length = 5mm in 1mm..=9mm
fn build() -> Result<Design> {
    let limit = 8mm
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(tall)?)?
    ensure(tall < limit, "too tall")?
    design(parts: [pin], requirements: [pin.fits_in((10mm, 10mm, limit))?])
}"#;
    let folder = Folder::new("cad-named-limit", &[("model.fcad", named_limit)]);
    let report = export(&folder, &[&ALL[2..], STRICT_PIN].concat());
    for entry in report["export"]["cad"].as_array().unwrap() {
        assert_eq!(entry["editability"], "editable_history", "{entry}");
        assert!(
            !entry["transfers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["reason"] == "capture_omission"),
            "{entry}"
        );
    }

    let underscore_verify = r#"//! Named discard verify
fn build() -> Result<Design> {
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(5mm)?)?
    let other = part("other", rectangle(width: 8mm, height: 4mm, at: (20mm, 2mm))?.extrude(5mm)?)?
    let _checked = design(parts: [pin])?.verify()?
    design(parts: [pin, other])
}"#;
    let folder = Folder::new(
        "cad-underscore-verify",
        &[("model.fcad", underscore_verify)],
    );
    let report = export(&folder, &[STRICT_PIN, &["--ipt", "pin.IPT"]].concat());
    let entry = &report["export"]["cad"][0];
    assert_eq!(entry["editability"], "editable_history", "{entry}");
    assert!(
        entry["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["property"] == "requirements"
                && t["reason"] == "capture_omission"
                && t["consequence"].as_str().unwrap_or("").contains("verify")),
        "{entry}"
    );
}
