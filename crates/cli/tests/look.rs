//! Pictures of a model without a browser: from a side, cut open, with its parts apart, and with some left out

#[path = "shared/folder.rs"]
mod folder;

use std::fs;

use folder::{Folder, assert_has};
use serde_json::{Value, json};

/// A box of 60 x 40 x 25 mm with a lid of 2 mm
const BOX: &str = include_str!("../../../models/starter.fcad");

fn parsed(text: &str) -> Value {
    assert_eq!(text.lines().count(), 1, "{text}");
    serde_json::from_str(text).expect("one JSON object")
}

/// The answer to a look, and the picture that it names
fn drawn(folder: &Folder, arguments: &[&str]) -> (Value, Vec<u8>) {
    let (exit, text) = folder.told(&[&["look", "box.fcad", "--json"], arguments].concat());
    assert_eq!(exit, 0, "{text}");
    let told = parsed(&text);
    let path = folder.0.join(told["picture"].as_str().expect("a path"));
    let png = fs::read(path).expect("a picture");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    // the header of the file has the same size as the answer
    let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().expect("four bytes"));
    assert_eq!(
        (&told["width"], &told["height"]),
        (&json!(size(16)), &json!(size(20)))
    );
    (told, png)
}

#[test]
fn a_look_without_options_is_a_sheet_beside_the_exports() {
    let folder = Folder::new("look", &[("box.fcad", BOX)]);
    let (told, _) = drawn(&folder, &[]);
    assert_eq!(told["picture"], "out/box-look.png");
    assert_eq!(
        (&told["view"], &told["cut"], &told["explode"]),
        (&json!("sheet"), &json!(null), &json!(0))
    );
    assert_eq!(
        told["parts"][0],
        json!({"name": "base", "low_mm": [-30, -20, 0], "high_mm": [30, 20, 25]})
    );
    for list in ["hidden", "notes", "problems", "log"] {
        assert_eq!(told[list], json!([]), "{list}");
    }
    let (exit, text) = folder.told(&["look", "box.fcad"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "shows lid: ",
            "wrote out/box-look.png, 1500 x ",
            "  feruscad check box.fcad\n",
        ],
    );
}

#[test]
fn every_view_is_another_picture_and_the_same_one_each_time() {
    let folder = Folder::new("look-views", &[("box.fcad", BOX)]);
    // a wall of its own on each side, so that no two views are alike
    let sizes = ["width=50mm", "depth=30mm"];
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    for view in ["front", "right", "top", "bottom", "iso", "sheet"] {
        let arguments = [&sizes[..], &["--view", view, "--out", "a.png"]].concat();
        let (told, png) = drawn(&folder, &arguments);
        assert_eq!(
            (&told["view"], &told["picture"]),
            (&json!(view), &json!("a.png"))
        );
        assert_eq!(png, drawn(&folder, &arguments).1, "{view}");
        for (other, own) in &all {
            assert!(*own != png, "{view} is as {other}");
        }
        all.push((view.into(), png));
    }
    for view in ["back", "left"] {
        drawn(&folder, &["--view", view, "--out", "a.png"]);
    }
}

#[test]
fn a_cut_goes_through_the_place_that_it_names() {
    let folder = Folder::new("look-cut", &[("box.fcad", BOX)]);
    let look = |cut: &str, view: &str| drawn(&folder, &["--view", view, "--cut", cut]);
    let (told, png) = look("z=12", "top");
    assert_eq!(told["cut"], json!({"axis": "z", "at_mm": 12}));
    // with its unit it is the same one, and at another place or without it another picture
    assert_eq!(png, look("z=12mm", "top").1);
    assert_eq!(png, look("Z=12MM", "top").1);
    assert_eq!(look("X=0", "iso").1, look("x=0", "iso").1);
    assert_ne!(png, look("z=1", "top").1);
    assert_ne!(png, drawn(&folder, &["--view", "top"]).1);
    assert_eq!(told["notes"], json!([]));

    let (told, _) = look("z=5", "front");
    let note = told["notes"][0].as_str().expect("a note");
    assert!(note.contains("looks along the cut"), "{note}");
    for (cut, view) in [("x=0", "iso"), ("y=-3.5mm", "front"), ("y=0", "sheet")] {
        look(cut, view);
    }

    let (exit, text) = folder.told(&["look", "box.fcad", "--cut", "z=100"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &[
            "error[bad_options]",
            "(-30mm, -20mm, 0mm) to (30mm, 20mm, 27mm)",
        ],
    );
    assert!(!folder.0.join("out/box-look.png").exists());
    for wrong in ["12", "z", "w=3", "z=", "z=12cm", "z=NaN", "z=1e99"] {
        let (exit, text) = folder.told(&["look", "box.fcad", "--json", "--cut", wrong]);
        assert_eq!(
            (exit, &parsed(&text)["problems"][0]["code"]),
            (2, &json!("bad_command")),
            "{wrong}"
        );
    }
}

#[test]
fn parts_move_apart_and_go_away() {
    let folder = Folder::new("look-parts", &[("box.fcad", BOX)]);
    let (whole, _) = drawn(&folder, &["--view", "front"]);
    let (apart, _) = drawn(&folder, &["--view", "front", "--explode", "0.5"]);
    let low =
        |own: &Value, part: usize| own["parts"][part]["low_mm"][2].as_f64().expect("a number");
    assert!(low(&apart, 0) < low(&whole, 0) && low(&apart, 1) > low(&whole, 1) + 5.0);
    assert_eq!(apart["explode"], 0.5);

    // what is left stays where it is with all parts there
    let (told, _) = drawn(
        &folder,
        &["--explode", "0.5", "--hide", "base", "--cut", "y=0"],
    );
    assert_eq!(told["hidden"], json!(["base"]));
    assert_eq!(told["parts"], json!([apart["parts"][1]]));

    let (exit, text) = folder.told(&["look", "box.fcad", "--hide", "lit", "--json"]);
    let told = parsed(&text);
    let problem = &told["problems"][0];
    assert_eq!((exit, &problem["code"]), (2, &json!("unknown_part")));
    assert_eq!(problem["hint"], "the parts are base, lid");
    let all = [
        "look", "box.fcad", "--hide", "base", "--hide", "lid", "--json",
    ];
    let (exit, text) = folder.told(&all);
    let told = parsed(&text);
    let problem = &told["problems"][0];
    assert_eq!((exit, &problem["code"]), (2, &json!("nothing_left")));
    assert_eq!(problem["hint"], "hide fewer parts");
    let (exit, _) = folder.told(&["look", "box.fcad", "--explode", "2", "--json"]);
    assert_eq!(exit, 2);
    assert!(!folder.0.join("out/box-look.png.tmp").exists());
}

#[test]
fn references_can_be_shown_or_hidden_like_printed_parts() {
    let model = r#"fn build() -> Result<Design> {
    let solid = box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let wall = reference("wall", solid, place: (20mm, 0mm, 0mm))?
    design(parts: [part("base", solid)?, wall])
}
"#;
    let folder = Folder::new("look-reference", &[("box.fcad", model)]);
    let (both, _) = drawn(&folder, &["--explode", "0.5"]);
    assert_eq!(both["parts"][1]["name"], "wall");
    assert_eq!(both["parts"][1]["role"], "reference");
    let (only, _) = drawn(&folder, &["--explode", "0.5", "--hide", "base"]);
    assert_eq!(only["parts"], json!([both["parts"][1]]));
    let (base, _) = drawn(&folder, &["--hide", "wall"]);
    assert_eq!(base["hidden"], json!(["wall"]));
    assert_eq!(base["parts"].as_array().unwrap().len(), 1);
    let (exit, text) = folder.told(&["look", "box.fcad", "--hide", "missing"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["the parts are base, wall"]);
}

#[test]
fn a_model_without_pieces_is_refused() {
    // The model builds a design, but the seam cannot split its only part.
    let model = r#"fn build() -> Result<Design> {
    let block = box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let outside = plane(at: (20mm, 0mm, 0mm), facing: X)?
    design(parts: [split("block", block, seams: [seam(outside, .Flat)?])?])
}
"#;
    let folder = Folder::new("look-no-pieces", &[("block.fcad", model)]);
    for hide in [&[][..], &["--hide", "block"][..]] {
        let (exit, text) = folder.told(&[&["look", "block.fcad", "--json"], hide].concat());
        let told = parsed(&text);
        let problem = &told["problems"][0];
        assert_eq!(problem["code"], "nothing_left", "{text}");
        assert_eq!((exit, &told["ok"]), (1, &json!(false)), "{text}");
        assert_has(
            problem["hint"].as_str().expect("a hint"),
            &["block", "seam"],
        );
    }
    assert!(!folder.0.join("out/block-look.png").exists());
}

#[test]
fn a_model_that_a_check_refuses_shows_and_one_with_errors_says_what_check_says() {
    let touching = "fn build() -> Result<Design> {
    let one = box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let two = one.moved((5mm, 0mm, 0mm))?
    design(parts: [part(\"one\", one)?, part(\"two\", two)?])
}
";
    let broken = "fn build() -> Result<Design> { nothing }\n";
    let sizes = r#"{"variants": {"small": {"width": "30mm"}, "large": {"width": "90mm"}}}"#;
    let folder = Folder::new(
        "look-refused",
        &[
            ("two.fcad", touching),
            ("broken.fcad", broken),
            ("box.fcad", BOX),
            ("sizes.json", sizes),
        ],
    );
    assert_eq!(folder.told(&["check", "two.fcad"]).0, 1);
    let (exit, text) = folder.told(&["look", "two.fcad"]);
    assert_eq!(exit, 0, "{text}");
    // the heading of the picture says it too
    assert_has(&text, &["\nnote: ", "wrote out/two-look.png"]);

    let (exit, text) = folder.told(&["look", "broken.fcad", "--json"]);
    let (told, check) = (
        parsed(&text),
        folder.told(&["check", "broken.fcad", "--json"]),
    );
    assert_eq!((exit, &told["ok"]), (1, &json!(false)));
    assert_eq!(told["problems"], parsed(&check.1)["problems"]);

    // a picture is of one build
    let (exit, text) = folder.told(&["look", "box.fcad", "--file", "sizes.json"]);
    assert_eq!(exit, 2);
    assert_has(
        &text,
        &[
            "a picture is for one build",
            "--variant with one of small, large",
        ],
    );
    let (told, _) = drawn(&folder, &["--file", "sizes.json", "--variant", "large"]);
    assert_eq!(told["picture"], "out/box-large-look.png");
    assert_eq!(told["parts"][0]["high_mm"][0], 45);

    fs::remove_file(folder.0.join("sizes.json")).unwrap();
    let args = [
        "look",
        "box.fcad",
        "--file",
        "sizes.json",
        "--variant",
        "large",
    ];
    let (exit, _) = folder.told(&args);
    assert_ne!(exit, 0);
    assert!(!folder.0.join("out/box-large-look.png").exists());
}

#[test]
fn a_failed_build_removes_the_previous_picture_at_the_named_path() {
    let folder = Folder::new("look-stale", &[("box.fcad", BOX)]);
    drawn(&folder, &["--out", "view.png"]);
    let broken = "fn build() -> Result<Design> { nothing }\n";
    fs::write(folder.0.join("box.fcad"), broken).unwrap();
    let (exit, text) = folder.told(&["look", "box.fcad", "--out", "view.png"]);
    assert_eq!(exit, 1, "{text}");
    assert!(!folder.0.join("view.png").exists());
}

#[test]
fn a_refusal_preserves_non_png_files_and_directories() {
    let folder = Folder::new("look-preserve", &[("box.fcad", BOX)]);
    let path = folder.0.join("view.png");
    let args = ["look", "box.fcad", "--hide", "missing", "--out", "view.png"];
    let fail = || folder.told(&args);
    for bytes in [b"plain text".as_slice(), b"\x89PNG", b"\x89PNG\r\n\x1a!"] {
        fs::write(&path, bytes).unwrap();
        assert_eq!(fail().0, 2);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert_eq!(fail().0, 2);
    assert!(path.is_dir());
}

#[cfg(unix)]
#[test]
fn a_failed_write_or_build_preserves_a_read_only_picture() {
    use std::os::unix::fs::PermissionsExt as _;

    let broken = "fn build() -> Result<Design> { nothing }\n";
    let folder = Folder::new(
        "look-read-only",
        &[("box.fcad", BOX), ("broken.fcad", broken)],
    );
    let path = folder.0.join("view.png");
    let (_, png) = drawn(&folder, &["--view", "front", "--out", "view.png"]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();

    let (exit, text) = folder.told(&["look", "box.fcad", "--out", "view.png"]);
    assert_eq!(exit, 2, "{text}");
    assert_has(
        &text,
        &["error[unwritable_file]: view.png cannot be written"],
    );
    assert_eq!(fs::read(&path).unwrap(), png);

    let (exit, text) = folder.told(&["look", "broken.fcad", "--out", "view.png"]);
    assert_eq!(exit, 1, "{text}");
    assert_eq!(fs::read(&path).unwrap(), png);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_refusal_leaves_a_symlink_to_a_picture_alone() {
    let folder = Folder::new("look-symlink", &[("box.fcad", BOX)]);
    let target = folder.0.join("original.png");
    let link = folder.0.join("view.png");
    fs::write(&target, b"\x89PNG\r\n\x1a\n").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let (exit, _) = folder.told(&["look", "missing.fcad", "--out", "view.png"]);
    assert_ne!(exit, 0);
    assert!(link.is_symlink());
    assert!(target.is_file());
}

#[test]
fn a_picture_replaces_only_a_picture() {
    let folder = Folder::new("look-out", &[("box.fcad", BOX)]);
    let (exit, text) = folder.told(&["look", "box.fcad", "--out", "box.fcad", "--json"]);
    let told = parsed(&text);
    assert_eq!(
        (exit, &told["problems"][0]["code"]),
        (2, &json!("bad_command"))
    );
    assert_eq!(
        fs::read_to_string(folder.0.join("box.fcad")).expect("the model"),
        BOX
    );
    let (exit, text) = folder.told(&["look", "box.fcad", "--out", "nowhere/a.png"]);
    assert_eq!(exit, 2);
    assert_has(
        &text,
        &[
            "error[unwritable_file]: nowhere/a.png cannot be written",
            "--out",
        ],
    );
}
