//! What the command says about a loft whose corners keep only the present values of some sizes

#[path = "shared/folder.rs"]
mod folder;

use std::fs;
use std::io::{Cursor, Read};

use folder::{Folder, assert_has};
use serde_json::Value;
use zip::ZipArchive;

/// The corners of each wheel follow `small` or `big` through an inverse angle, which no model keeps.
/// Their levels follow `lead`, and the plate follows `width`
const MODEL: &str = r#"//! A wheel beside a plate
/// The larger wheel
input large: Bool = false
/// Height of the wheel
input lead: Length = 12mm in 6mm..=24mm
/// Width of the plate
input width: Length = 30mm in 20mm..=40mm
fn tooth(reach: Length, foot: Length, half: Angle, turn: Angle) -> List<Point2> {
    [polar(foot, angle: turn - half), polar(reach, angle: turn), polar(foot, angle: turn + half)]
}
fn wheel(reach: Length, lead: Length) -> Result<Solid> {
    let foot = reach * 0.8
    let sections = for level in 0..=2 {
        let corners = for n in 0..8 {
            tooth(reach: reach, foot: foot, half: acos(foot / reach) / 3, turn: 45deg * n + 5deg * level)
        }
        section(polygon(corners: corners.flat())?, on: GROUND.moved(Z * (lead / 2 * level))?)
    }
    loft(sections)
}
fn build() -> Result<Design> {
    let small = 20mm
    let big = 24mm
    let wheel = if large { wheel(reach: big, lead: lead)? } else { wheel(reach: small, lead: lead)? }
    let plate = rectangle(width, height: 20mm, at: (60mm, 0mm))?.extrude(5mm)?
    design(parts: [part("wheel", wheel)?, part("plate", plate)?])
}"#;

/// What to set, and the size that the wheel loses then
const SIZES: [(&[&str], &str); 2] = [(&[], "`small`"), (&["--set", "large=true"], "`big`")];
const WHOLE: &[&str] = &[];
const WHEEL: &[&str] = &["--cad-part", "wheel"];
const SOME_LOST: &str = "editable_history_with_lost_sizes";

fn export(folder: &Folder, args: &[&str]) -> Value {
    let (code, text) = folder.told(&[&["export", "model.fcad", "--json"][..], args].concat());
    assert_eq!(code, 0, "{args:?}: {text}");
    serde_json::from_str::<Value>(&text).unwrap()["export"].take()
}

fn assert_names_only(file: &Value, size: &str) {
    let lost: Vec<_> = (file["transfers"].as_array().unwrap().iter())
        .filter_map(|own| {
            own["consequence"]
                .as_str()?
                .split_once("present values of ")
        })
        .collect();
    let [(_, names)] = lost[..] else {
        panic!("{file:#}")
    };
    assert_eq!(names, size);
}

/// A design of parts from the helpers of [`MODEL`]
fn design(build: &str) -> String {
    let (helpers, _) = MODEL.split_once("fn build()").unwrap();
    let helpers = helpers.replace("/// The larger wheel\ninput large: Bool = false\n", "");
    format!("{helpers}fn build() -> Result<Design> {{{build}}}")
}

fn assert_refused(folder: &Folder, args: &[&str]) {
    let strict = &["export", "model.fcad", "--cad-history", "strict"];
    let (code, text) = folder.told(&[strict, args].concat());
    assert_eq!(code, 1, "{args:?}: {text}");
    let why = "only keep the present values of `reach`";
    assert_has(&text, &["cad_history_refused", why]);
}

fn entry(folder: &Folder, file: &str, name: &str) -> String {
    let bytes = fs::read(folder.0.join(file)).unwrap();
    let mut text = String::new();
    ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn strict_mode_refuses_lost_sizes_in_every_format() {
    let folder = Folder::new("cad-lost-strict", &[("model.fcad", MODEL)]);
    for (part, flag, file) in [
        (WHOLE, "--fcstd", "no.FCStd"),
        (WHEEL, "--fcstd", "no.FCStd"),
        (WHOLE, "--f3d", "no.f3d"),
        (WHEEL, "--f3d", "no.f3d"),
        (WHEEL, "--ipt", "no.ipt"),
        (WHEEL, "--sldprt", "no.sldprt"),
    ] {
        for (sizes, lost) in SIZES {
            let strict = &["export", "model.fcad", "--cad-history", "strict"];
            let args = [strict, part, sizes, &[flag, file]].concat();
            let (code, text) = folder.told(&args);
            assert_eq!(code, 1, "{args:?}: {text}");
            let why = format!("only keep the present values of {lost}");
            assert_has(&text, &["cad_history_refused", &why]);
            assert!(!folder.0.join(file).exists(), "{args:?}");
        }
    }
}

#[test]
fn a_part_beside_lost_sizes_stays_strict() {
    let folder = Folder::new("cad-lost-beside", &[("model.fcad", MODEL)]);
    let part = &["--cad-history", "strict", "--cad-part", "plate"];
    let files = &["--fcstd", "plate.FCStd", "--f3d", "plate.f3d"];
    let out = export(&folder, &[&part[..], files].concat());
    for file in [&out["fcstd_history"], &out["cad"][0]] {
        assert_eq!(file["editability"], "editable_history", "{file:#}");
    }
}

#[test]
fn files_name_lost_sizes_and_keep_the_others_editable() {
    let folder = Folder::new("cad-lost-sizes", &[("model.fcad", MODEL)]);
    for part in [WHOLE, WHEEL] {
        for (sizes, lost) in SIZES {
            let files = &["--fcstd", "out.FCStd", "--f3d", "out.f3d"];
            let out = export(&folder, &[part, sizes, files].concat());
            for file in [&out["fcstd_history"], &out["cad"][0]] {
                assert_eq!(file["editability"], SOME_LOST, "{file:#}");
                assert_names_only(file, lost);
            }
            let document = entry(&folder, "out.FCStd", "Document.xml");
            assert_has(&document, &["Parameters.p_lead"]);
            assert_eq!(document.contains("Parameters.p_width"), part.is_empty());
        }
    }
    let out = export(&folder, &[WHEEL, &["--ipt", "out.ipt"]].concat());
    assert_eq!(out["cad"][0]["editability"], "checked_fixed_solid");
    assert_names_only(&out["cad"][0], "`small`");
}

#[test]
fn a_second_part_from_one_helper_loses_the_same_sizes() {
    let model = design(
        r#"
    let reach = 20mm
    let a = wheel(reach: reach, lead: lead)?
    let b = wheel(reach: reach, lead: lead)?.moved(X * width * 2)?
    design(parts: [part("a", a)?, part("b", b)?])
"#,
    );
    let folder = Folder::new("cad-lost-twice", &[("model.fcad", &model)]);
    for part in ["a", "b"] {
        assert_refused(&folder, &["--cad-part", part, "--f3d", "no.f3d"]);
        let out = export(&folder, &["--cad-part", part, "--f3d", "out.f3d"]);
        assert_eq!(out["cad"][0]["editability"], SOME_LOST, "{part}");
        assert_names_only(&out["cad"][0], "`reach`");
    }
}

#[test]
fn a_loft_inside_the_design_leaves_other_parts_strict() {
    let model = design(
        r#"
    let plate = rectangle(width, height: 20mm, at: (60mm, 0mm))?.extrude(5mm)?
    let reach = 20mm
    design(parts: [part("wheel", wheel(reach: reach, lead: lead)?)?, part("plate", plate)?])
"#,
    );
    let folder = Folder::new("cad-lost-inside", &[("model.fcad", &model)]);
    assert_refused(&folder, &["--cad-part", "wheel", "--f3d", "no.f3d"]);
    let strict = &["--cad-history", "strict", "--cad-part", "plate"];
    let files = &["--fcstd", "plate.FCStd", "--f3d", "plate.f3d"];
    let out = export(&folder, &[&strict[..], files].concat());
    for file in [&out["fcstd_history"], &out["cad"][0]] {
        assert_eq!(file["editability"], "editable_history", "{file:#}");
    }
}

#[test]
fn another_loss_does_not_hide_lost_sizes() {
    let model = design(
        r#"
    let plate = rectangle(width, height: 20mm, at: (60mm, 0mm))?.extrude(5mm)?
    let reach = 20mm
    let unused = acos(lead / 30mm)
    let wheel = wheel(reach: reach, lead: lead)?
    design(parts: [part("wheel", wheel)?, part("plate", plate)?])
"#,
    );
    let folder = Folder::new("cad-lost-hidden", &[("model.fcad", &model)]);
    assert_refused(&folder, &["--f3d", "no.f3d"]);
    let out = export(&folder, &["--f3d", "out.f3d"]);
    let file = &out["cad"][0];
    assert_eq!(file["editability"], SOME_LOST, "{file:#}");
    assert_names_only(file, "`reach`");
}

#[test]
fn a_worm_with_a_loft_names_the_lost_sizes() {
    let model = design(
        r#"
    let worm = worm_gears(
        wheel_teeth: 20,
        module: 2mm,
        backlash: 0.2mm,
        worm_diameter: 16mm,
        worm_length: width,
        wheel_thickness: 8mm,
    )?.drive().second()
    let reach = 20mm
    design(parts: [part("wheel", worm.join(wheel(reach: reach, lead: lead)?)?)?])
"#,
    );
    let folder = Folder::new("cad-lost-worm", &[("model.fcad", &model)]);
    assert_refused(&folder, &["--f3d", "no.f3d"]);
    let out = export(&folder, &["--f3d", "out.f3d"]);
    let file = &out["cad"][0];
    assert_eq!(file["editability"], SOME_LOST, "{file:#}");
    assert_names_only(file, "`reach`");
}
