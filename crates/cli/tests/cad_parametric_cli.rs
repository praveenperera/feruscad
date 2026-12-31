//! Check history evidence against the files produced by a single export.

#[path = "shared/folder.rs"]
mod folder;

use std::fs;
use std::io::{Cursor, Read};

use feruscad_exchange::{Exchange, Inputs, Limits, Policy, Selection, Target};
use feruscad_files::read_step;
use feruscad_kernel::{Solid, Tolerance};
use folder::{Folder, assert_has};
use serde_json::Value;
use zip::ZipArchive;

const MODEL: &str = r#"//! Drilled plate
/// Plate width
input width: Length = 60mm in 40mm..=100mm
fn build() -> Result<Design> {
    let stock = rectangle(width, height: 30mm, at: (width / 2, 15mm))?.extrude(8mm)?
    let bored = stock.drill(at: (width / 2, 15mm, 8mm), way: -Z, radius: 2mm)?
    design(parts: [part("plate", bored)?])
}"#;

const CAD: &[&str] = &[
    "--fcstd",
    "part.FCStd",
    "--f3d",
    "part.f3d",
    "--ipt",
    "part.ipt",
    "--sldprt",
    "part.sldprt",
];

fn export(folder: &Folder, args: &[&str]) -> Value {
    let (code, text) = folder.told(&[&["export", "model.fcad", "--json"][..], args].concat());
    assert_eq!(code, 0, "{text}");
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(report["ok"], true);
    report
}

// Reopen the native geometry independently of the CLI's history report.
fn solid(folder: &Folder, path: &str) -> Solid {
    let mut bytes = fs::read(folder.0.join(path)).unwrap();
    if !path.ends_with(".step") {
        let session = Exchange::open(Inputs::new(path, &bytes), Limits::default()).unwrap();
        let selected = session.select(Selection::Whole).unwrap();
        let mut step = Vec::new();
        session
            .plan(selected, Target::Step, Policy::Standard)
            .unwrap()
            .execute(&mut step, |_| {})
            .unwrap();
        bytes = step;
    }
    let mut solids = read_step(&bytes, Tolerance::STANDARD)
        .unwrap()
        .solids()
        .unwrap();
    assert_eq!(solids.len(), 1, "{path}");
    solids.pop().unwrap()
}

fn freecad_xml(folder: &Folder) -> String {
    let mut xml = String::new();
    ZipArchive::new(Cursor::new(fs::read(folder.0.join("part.FCStd")).unwrap()))
        .unwrap()
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

#[test]
fn editable_exports_share_the_resolved_dimensions_and_history() {
    let folder = Folder::new("parametric-width", &[("model.fcad", MODEL)]);
    for (mode, width, schema) in [("strict", 90, "ap242"), ("allow-fixed", 60, "ap214")] {
        let report = export(
            &folder,
            &[
                CAD,
                &[
                    "--set",
                    &format!("width={width}mm"),
                    "--cad-history",
                    mode,
                    "--step",
                    "part.step",
                    "--step-schema",
                    schema,
                ],
            ]
            .concat(),
        );
        let out = &report["export"];
        assert_eq!(
            report["parts"][0]["bodies"][0]["high_mm"][0].as_f64(),
            Some(f64::from(width))
        );
        assert_eq!(out["step"]["schema"], schema.to_uppercase());
        assert_eq!(out["step"]["bodies"], 1);
        let native = out["cad"].as_array().unwrap();
        assert_eq!(native.len(), 3);
        for file in native.iter().chain([&out["fcstd_history"]]) {
            assert_eq!(file["editability"], "editable_history", "{file}");
            assert_eq!(file["native_verified"], false);
            assert!(
                file["transfers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["item"] == "width"
                        && matches!(t["outcome"].as_str(), Some("translated" | "preserved"))),
                "{file}"
            );
        }
        let xml = freecad_xml(&folder);
        assert_has(&xml, &["Parameters.p_width", &format!("EndX=\"{width}\"")]);
        for path in ["part.f3d", "part.ipt", "part.sldprt", "part.step"] {
            let body = solid(&folder, path);
            assert!(
                (body.bounds().size().x - f64::from(width)).abs() < 1e-4,
                "{path}"
            );
            assert!(
                !body.contains(feruscad_kernel::v3(f64::from(width) / 2., 15., 4.)),
                "{path}"
            );
        }
    }
}

#[test]
fn count_and_length_overrides_drive_every_cad_width() {
    let model = r#"//! Plate with adjustable bays
/// Base width
input width: Length = 60mm in 40mm..=100mm
/// Number of bays
input bays: Int = 2 in 1..=4
fn build() -> Result<Design> {
    let span = width + 5mm * bays
    let stock = rectangle(width: span, height: 30mm, at: (span / 2, 15mm))?.extrude(8mm)?
    design(parts: [part("plate", stock)?])
}"#;
    let folder = Folder::new("parametric-count", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[
            CAD,
            &[
                "--set",
                "bays=4",
                "--set",
                "width=70mm",
                "--cad-history",
                "strict",
            ],
        ]
        .concat(),
    );
    assert_eq!(
        report["parts"][0]["bodies"][0]["high_mm"][0].as_f64(),
        Some(90.)
    );
    let out = &report["export"];
    for file in out["cad"]
        .as_array()
        .unwrap()
        .iter()
        .chain([&out["fcstd_history"]])
    {
        assert_eq!(file["editability"], "editable_history", "{file}");
    }
    let xml = freecad_xml(&folder);
    assert_has(&xml, &[".p_bays", "Parameters.p_span", "EndX=\"90\""]);
    for path in ["part.f3d", "part.ipt", "part.sldprt"] {
        assert!(
            (solid(&folder, path).bounds().size().x - 90.).abs() < 1e-4,
            "{path}"
        );
    }
}

#[test]
fn choice_override_drives_cad_and_missing_switch_reports_override() {
    let choice_model = MODEL
        .replace(
            "fn build()",
            "/// Fit class\ninput fit: Fit = .Sliding\nfn build()",
        )
        .replace(
            "    let stock = rectangle(width, height: 30mm, at: (width / 2, 15mm))?.extrude(8mm)?",
            "    let extra = match fit {\n        .Press => 0mm,\n        .Snug => 5mm,\n        .Sliding => 10mm,\n        .Loose => 20mm,\n    }\n    let span = width + extra\n    let stock = rectangle(width: span, height: 30mm, at: (span / 2, 15mm))?.extrude(8mm)?",
        )
        .replace("at: (width / 2, 15mm, 8mm)", "at: (span / 2, 15mm, 8mm)");
    let choice_folder = Folder::new("choice-override", &[("model.fcad", &choice_model)]);
    let choice_args = [&["--cad-history", "strict", "--set", "fit=Loose"][..], CAD].concat();
    let choice_report = export(&choice_folder, &choice_args);
    assert_eq!(
        choice_report["parts"][0]["bodies"][0]["high_mm"][0].as_f64(),
        Some(80.)
    );
    let out = &choice_report["export"];
    for file in out["cad"]
        .as_array()
        .unwrap()
        .iter()
        .chain([&out["fcstd_history"]])
    {
        assert_eq!(file["editability"], "editable_history", "{file}");
    }
    for path in ["part.f3d", "part.ipt", "part.sldprt"] {
        assert!(
            (solid(&choice_folder, path).bounds().size().x - 80.).abs() < 1e-4,
            "{path}"
        );
    }

    let model = MODEL
        .replace(
            "fn build()",
            "/// Optional note\ninput note: Text = \"plain\" in 1..=20\nfn build()",
        )
        .replace("    let stock", "    let _setting = note\n    let stock");
    let folder = Folder::new("note", &[("model.fcad", &model)]);
    let args = ["--set", "note=engraved", "--fcstd", "part.FCStd"];
    let (code, text) = folder.told(
        &[
            &["export", "model.fcad", "--json", "--cad-history", "strict"][..],
            &args,
        ]
        .concat(),
    );
    assert_eq!(code, 1, "{text}");
    let reason = "no CAD parameter for note";
    assert_has(&text, &["cad_history_refused", reason]);
    assert!(!folder.0.join("part.FCStd").exists());
    let report = export(&folder, &args);
    assert_has(
        &report["export"]["fcstd_history"]["transfers"].to_string(),
        &[reason],
    );
}

#[test]
fn counterbore_stays_editable_in_fusion_and_is_a_named_loss_elsewhere() {
    let model = MODEL.replace(
        "radius: 2mm",
        "radius: 2mm, head: .Counterbore(radius: 4mm, depth: 2mm)",
    );
    let folder = Folder::new("parametric-head", &[("model.fcad", &model)]);
    for pair in CAD.as_chunks::<2>().0 {
        let (code, text) = folder.told(
            &[
                &["export", "model.fcad", "--cad-history", "strict", "--json"][..],
                pair,
            ]
            .concat(),
        );
        let report: Value = serde_json::from_str(&text).unwrap();
        if pair[0] == "--f3d" {
            assert_eq!(code, 0, "{text}");
            let file = &report["export"]["cad"][0];
            assert_eq!(file["editability"], "editable_history", "{file}");
            continue;
        }
        assert_eq!(code, 1, "{text}");
        let problem = &report["export"]["problem"];
        assert_eq!(problem["code"], "cad_history_refused");
        let why = if pair[0] == "--fcstd" {
            "drill head"
        } else {
            "counterbore"
        };
        assert_has(problem["message"].as_str().unwrap(), &["step_1", why]);
        assert_has(
            problem["hint"].as_str().unwrap(),
            &["--cad-history allow-fixed"],
        );
        assert!(!folder.0.join(pair[1]).exists());
    }
    let args = [CAD, &["--cad-history", "allow-fixed"]].concat();
    let report = export(&folder, &args);
    let out = &report["export"];
    assert_eq!(out["fcstd_history"]["editability"], "numeric_features");
    assert!(
        out["fcstd_history"]["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["consequence"]
                .as_str()
                .is_some_and(|s| s.contains("drill head")))
    );
    let files = out["cad"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for file in files {
        let is_lost = file["format"] != "f3d";
        let editability = if is_lost {
            "checked_fixed_solid"
        } else {
            "editable_history"
        };
        assert_eq!(file["editability"], editability, "{file}");
        let transfers = file["transfers"].as_array().unwrap();
        let loss = transfers.iter().any(|t| {
            t["reason"] == "counterbore"
                && t["outcome"] == "unsupported"
                && t["property"] == "history"
                && t["item"] == "step_1"
        });
        assert_eq!(loss, is_lost, "{file}");
        let body = solid(&folder, file["path"].as_str().unwrap());
        assert!(body.contains(feruscad_kernel::v3(33., 15., 5.)));
        assert!(!body.contains(feruscad_kernel::v3(33., 15., 7.)));
    }
    let (code, text) = folder.told(&[&["export", "model.fcad"][..], &args].concat());
    assert_eq!(code, 0, "{text}");
    assert_has(
        &text,
        &[
            "checked_fixed_solid",
            "history unsupported: counterbore",
            "drill head",
        ],
    );
}

#[test]
fn part_selection_scopes_native_files_but_step_keeps_the_assembly() {
    let model = MODEL.replace(
        r#"design(parts: [part("plate", bored)?])"#,
        r#"let tab = rectangle(width: 12mm, height: 8mm, at: (85mm, 4mm))?.extrude(3mm)?
    design(parts: [part("plate", bored)?, part("tab", tab)?])"#,
    );
    let folder = Folder::new("parametric-part", &[("model.fcad", &model)]);
    for (args, why) in [
        (&[][..], "select one part with --cad-part"),
        (&["--cad-part", "unknown"][..], "no part named \"unknown\""),
    ] {
        let (code, text) = folder.told(&[&["export", "model.fcad"][..], CAD, args].concat());
        assert_eq!(code, 2, "{text}");
        assert_has(&text, &[why, "Available parts: plate, tab"]);
    }
    let report = export(
        &folder,
        &[CAD, &["--cad-part", "tab", "--step", "both.step"]].concat(),
    );
    let out = &report["export"];
    assert_eq!(out["step"]["bodies"], 2);
    assert_eq!(out["fcstd"]["bodies"].as_array().unwrap().len(), 1);
    let files = out["cad"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for file in files {
        assert_eq!(file["part"], "tab");
        assert!((solid(&folder, file["path"].as_str().unwrap()).volume() - 288.).abs() < 1e-4);
    }
}

#[test]
fn fixed_stock_keeps_the_later_hole_editable() {
    let model = MODEL.replace(
        "rectangle(width, height: 30mm, at: (width / 2, 15mm))?",
        "rectangle(width: width - 2mm, height: 28mm, at: (width / 2, 15mm))?.offset(1mm, join: .Miter)?",
    );
    let folder = Folder::new("parametric-stock", &[("model.fcad", &model)]);
    let args = [
        "--cad-history",
        "allow-fixed",
        "--f3d",
        "part.f3d",
        "--sldprt",
        "part.sldprt",
    ];
    let report = export(&folder, &args);
    let files = report["export"]["cad"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for file in files {
        assert_eq!(file["editability"], "checked_intermediate_solid", "{file}");
        let transfers = file["transfers"].as_array().unwrap();
        assert!(
            transfers
                .iter()
                .any(|t| t["reason"] == "fixed_base_dimensions" && t["outcome"] == "invalidated")
        );
        assert!(
            transfers
                .iter()
                .any(|t| t["property"] == "feature" && t["outcome"] == "translated")
        );
        let body = solid(&folder, file["path"].as_str().unwrap());
        assert!(!body.contains(feruscad_kernel::v3(30., 15., 4.)));
    }
}

const KIT: &str = r#"//! Printed bracket kit
/// Plate width
input width: Length = 60mm in 40mm..=100mm
/// Use the thick plate
input heavy: Bool = false
/// Show the kit with its cover
input assembled: Bool = false
fn build() -> Result<Design> {
    let height = if heavy { 9mm } else { 5mm }
    let stock = rectangle(width, height: 30mm, at: (width / 2, 15mm))?.extrude(height)?
    let plate = part("plate", stock)?
    let cover = part("cover", rectangle(width, height: 20mm, at: (width / 2, 50mm))?.extrude(2mm)?)?
    if assembled { design(parts: [plate, cover]) } else { design(parts: [plate]) }
}"#;

#[test]
fn a_switch_drives_sizes_in_a_strict_fusion_part() {
    let folder = Folder::new("switch-kit", &[("model.fcad", KIT)]);
    for (heavy, width, height) in [("false", 60., 5.), ("true", 90., 9.)] {
        let heavy = format!("heavy={heavy}");
        let width_set = format!("width={width}mm");
        let report = export(
            &folder,
            &[
                "--cad-history",
                "strict",
                "--set",
                &heavy,
                "--set",
                &width_set,
                "--f3d",
                "part.f3d",
            ],
        );
        let file = &report["export"]["cad"][0];
        assert_eq!(file["editability"], "editable_history", "{file}");
        let bounds = solid(&folder, "part.f3d").bounds();
        assert!((bounds.size().x - width).abs() < 1e-4, "{bounds:?}");
        assert!((bounds.size().y - 30.).abs() < 1e-4, "{bounds:?}");
        assert!((bounds.size().z - height).abs() < 1e-4, "{bounds:?}");
    }
}

#[test]
fn strict_history_starts_from_the_part_list_of_a_switch() {
    let folder = Folder::new("switch-list", &[("model.fcad", KIT)]);
    let report = export(
        &folder,
        &[
            "--cad-history",
            "strict",
            "--set",
            "assembled=true",
            "--set",
            "heavy=true",
            "--set",
            "width=80mm",
            "--fcstd",
            "part.FCStd",
        ],
    );
    let document = &report["export"]["fcstd_history"];
    assert_eq!(document["editability"], "editable_history", "{document}");
    let fixed: Vec<_> = document["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["outcome"] == "fixed")
        .map(|t| t["consequence"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(fixed.len(), 1, "{document}");
    assert_has(fixed[0], &["only assembled = true is captured"]);
    let xml = freecad_xml(&folder);
    assert_has(&xml, &["plate", "cover"]);
}

const TALL: &str = r#"//! Plate with two heights
/// Plate width
input width: Length = 60mm in 40mm..=100mm
/// Use the tall plate
input tall: Bool = false
fn build() -> Result<Design> {
    let outline = rectangle(width, height: 30mm, at: (width / 2, 15mm))?
    BUILD
}"#;

#[test]
fn a_switch_between_solids_keeps_editable_history_of_its_selection() {
    for (name, build) in [
        (
            "tall-solid",
            "design(parts: [part(\"plate\", if tall { outline.extrude(9mm)? } else { outline.extrude(5mm)? })?])",
        ),
        (
            "tall-part",
            "let low = part(\"plate\", outline.extrude(5mm)?)?\n    let high = part(\"plate\", outline.extrude(9mm)?)?\n    design(parts: [if tall { high } else { low }])",
        ),
    ] {
        let model = TALL.replace("BUILD", build);
        let folder = Folder::new(name, &[("model.fcad", &model)]);
        let strict = [
            "--cad-history",
            "strict",
            "--cad-part",
            "plate",
            "--set",
            "width=90mm",
            "--fcstd",
            "part.FCStd",
            "--f3d",
            "part.f3d",
        ];
        let report = export(&folder, &strict);
        let document = &report["export"]["fcstd_history"];
        assert_eq!(document["editability"], "editable_history", "{document}");
        let transfers = document["transfers"].as_array().unwrap();
        let fixed: Vec<_> = transfers
            .iter()
            .filter(|t| t["outcome"] == "fixed")
            .map(|t| t["property"].as_str().unwrap())
            .collect();
        assert_eq!(fixed, ["choices"], "{document}");
        assert_eq!(
            report["export"]["cad"][0]["editability"],
            "editable_history"
        );
        let size = solid(&folder, "part.f3d").bounds().size();
        assert!((size.x - 90.).abs() < 1e-4 && (size.z - 5.).abs() < 1e-4);

        let tall = ["--set", "tall=true", "--ipt", "part.ipt"];
        let report = export(&folder, &[&strict[..], &tall].concat());
        let document = &report["export"]["fcstd_history"];
        assert_eq!(document["editability"], "editable_history", "{document}");
        let transfers = document["transfers"].as_array().unwrap();
        let fixed: Vec<_> = transfers
            .iter()
            .filter(|t| t["outcome"] == "fixed" && t["property"] == "choices")
            .map(|t| t["consequence"].as_str().unwrap())
            .collect();
        assert_eq!(fixed.len(), 1, "{document}");
        assert_has(fixed[0], &["only tall = true is captured"]);
        for file in ["part.f3d", "part.ipt"] {
            let size = solid(&folder, file).bounds().size();
            assert!((size.x - 90.).abs() < 1e-4 && (size.z - 9.).abs() < 1e-4);
        }
    }
}

#[test]
fn inputs_set_together_are_solved_together() {
    const SHIM: &str = r#"//! Shim
FIRST
SECOND
fn build() -> Result<Design> {
    let height = if thin { 2 * thickness } else { 5mm }
    design(parts: [part("shim", rectangle(width: 60mm, height: 30mm, at: (30mm, 15mm))?.extrude(height)?)?])
}"#;
    let thin = "/// Use the thin shim\ninput thin: Bool = false";
    // the thin shim has no height until both inputs are set
    let thickness = "/// Half of the height\ninput thickness: Length = 0mm in 0mm..=4mm";
    for (name, first, second) in [
        ("switch-first", thin, thickness),
        ("size-first", thickness, thin),
    ] {
        let model = SHIM.replace("FIRST", first).replace("SECOND", second);
        let folder = Folder::new(name, &[("model.fcad", &model)]);
        let strict = [
            "--cad-history",
            "strict",
            "--set",
            "thin=true",
            "--set",
            "thickness=2mm",
            "--fcstd",
            "part.FCStd",
            "--f3d",
            "part.f3d",
        ];
        let report = export(&folder, &strict);
        assert_eq!(
            report["export"]["fcstd_history"]["editability"],
            "editable_history"
        );
        assert_eq!(
            report["export"]["cad"][0]["editability"],
            "editable_history"
        );
        let size = solid(&folder, "part.f3d").bounds().size();
        assert!((size.z - 4.).abs() < 1e-4, "{size:?}");
    }
}
