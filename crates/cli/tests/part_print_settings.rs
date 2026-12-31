//! The walls and the infill that a part asks for, from the model to the files for the slicer

#[path = "shared/folder.rs"]
mod folder;

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use folder::{Folder, assert_has};
use serde_json::Value;
use zip::ZipArchive;

/// A hook and a cover, with whatever the hook asks for
fn model(options: &str) -> String {
    format!(
        r#"//! A hook and its cover

/// Along x
input width: Length = 30mm in 20mm..=40mm

fn build() -> Result<Design> {{
    let arm = box(width, depth: 10mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let hook = part("hook", arm{options})?
    let cover = part("cover", arm.moved(Z * 20mm)?)?
    design(parts: [hook, cover])
}}
"#
    )
}

fn json(folder: &Folder, arguments: &[&str]) -> (i32, Value) {
    let (exit, text) = folder.told(arguments);
    (exit, serde_json::from_str(&text).expect("one JSON object"))
}

/// The settings of a part in a file for the slicer
fn settings(file: &Path, part: &str) -> String {
    let mut zip = ZipArchive::new(File::open(file).expect("the file")).expect("an archive");
    let mut text = String::new();
    let mut config = zip
        .by_name("Metadata/model_settings.config")
        .expect("the settings");
    config.read_to_string(&mut text).expect("text");
    let name = format!("key=\"name\" value=\"{part}\"");
    let own = text.split("<object id=").find(|own| own.contains(&name));
    own.expect("the part").to_owned()
}

#[test]
fn walls_and_infill_reach_the_files_the_text_and_the_json() {
    let files = [
        ("both.fcad", model(", walls: 6, infill: 40")),
        ("walls.fcad", model(", walls: 1")),
        ("plain.fcad", model("")),
    ];
    let files = files.each_ref().map(|(file, text)| (*file, text.as_str()));
    let folder = Folder::new("fill", &files);
    assert_eq!(folder.told(&["fmt", "--check", "both.fcad"]).0, 0);

    let (exit, text) = folder.told(&["check", "both.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &["part hook: prints with 6 wall loops and 40% infill\n"],
    );
    assert!(!text.contains("part cover: prints with"), "{text}");
    let (_, text) = folder.told(&["check", "walls.fcad"]);
    assert_has(&text, &["part hook: prints with 1 wall loop\n"]);
    let (_, text) = folder.told(&["check", "plain.fcad"]);
    assert!(!text.contains("prints with"), "{text}");

    let (_, told) = json(&folder, &["check", "both.fcad", "--json"]);
    let text = told.to_string();
    assert_has(&text, &["\"wall_loops\":6", "\"infill_percent\":40"]);
    let (_, told) = json(&folder, &["check", "plain.fcad", "--json"]);
    let text = told.to_string();
    assert!(
        !text.contains("wall_loops") && !text.contains("infill_percent"),
        "{text}"
    );

    let (exit, text) = folder.told(&["export", "both.fcad"]);
    assert_eq!(exit, 0, "{text}");
    let out = folder.0.join("out/both");
    for file in ["both.3mf", "plate-1.3mf"] {
        let own = settings(&out.join(file), "hook");
        assert_has(
            &own,
            &[
                "key=\"wall_loops\" value=\"6\"",
                "key=\"sparse_infill_density\" value=\"40%\"",
            ],
        );
        let own = settings(&out.join(file), "cover");
        assert!(!own.contains("wall_loops") && !own.contains("infill"));
    }
    let report = std::fs::read_to_string(out.join("report.json")).expect("a report");
    let report: Value = serde_json::from_str(&report).expect("JSON");
    assert_eq!(report["parts"][0]["wall_loops"], 6);
    assert_eq!(report["parts"][0]["infill_percent"], 40);
    assert_eq!(report["parts"][1].get("wall_loops"), None);
}

#[test]
fn numbers_that_no_slicer_takes_are_refused_with_the_part() {
    for (options, says) in [
        (", walls: 0", "a part has 1 to 100 wall loops, and not 0"),
        (
            ", walls: 101",
            "a part has 1 to 100 wall loops, and not 101",
        ),
        (", infill: 101", "infill is 0 to 100 percent, and not 101"),
        (", infill: 0.4", "Int"),
        (", walls: -1", "-1"),
    ] {
        let folder = Folder::new("fill-refused", &[("hook.fcad", &model(options))]);
        let (exit, text) = folder.told(&["check", "hook.fcad"]);
        assert_eq!(exit, 1, "{options}: {text}");
        assert_has(&text, &[says]);
    }
}
