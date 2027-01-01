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
        .filter(|own| own["property"] == "equations" && own["outcome"] == "fixed")
        .collect();
    assert_eq!(lost.len(), 1, "{file:#}");
    let text = lost[0]["consequence"].as_str().unwrap();
    let (_, names) = text.split_once("present values of ").unwrap();
    assert_eq!(names, size);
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
