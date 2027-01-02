//! Export the same verified geometry to the four CAD applications

#[path = "shared/folder.rs"]
mod folder;

use std::f64::consts::PI;
use std::fs;
use std::io::{Cursor, Read as _};

use cfb::CompoundFile;
use feruscad_exchange::{Exchange, Inputs, Limits, Policy, Selection, Target};
use feruscad_files::{FileUnit, parasolid::read_parasolid, read_fcstd, read_stl};
use feruscad_kernel::{Mesh, Surface, Tolerance, V3, v2, v3};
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
    thick: f64,
    bore: [f64; 2],
    blind: [f64; 2],
) {
    let depth = bore[1] - bore[0];
    let output = &report["export"];
    assert_eq!(output["fcstd"]["file"], "plate.FCStd");
    assert_eq!(output["fcstd_history"]["editability"], "editable_history");
    assert!(output["history"].is_null());
    let cad = output["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3);
    for (entry, format) in cad.iter().zip(["ipt", "sldprt", "f3d"]) {
        assert_eq!(entry["format"], format);
        assert_eq!(entry["path"], format!("plate.{}", format.to_uppercase()));
        assert_eq!(entry["part"], "plate");
        assert_eq!(entry["editability"], "editable_history", "{entry}");
        assert_eq!(entry["native_verified"], false);
        assert!(!entry["transfers"].as_array().unwrap().is_empty());
    }
    let volume = width * 40. * thick - 9. * thick * (1. - PI / 4.) - PI * (9. * depth + 16.);
    // the pad needs recomputation in FreeCAD, so check the saved sketch directly
    let fcstd = fs::read(folder.0.join("plate.FCStd")).unwrap();
    let document = read_fcstd(&fcstd).unwrap();
    assert!(document.objects.iter().any(|o| o.kind == "PartDesign::Pad"));
    let xml = xml(&fcstd, "Document.xml");
    assert_has(&xml, &["App::VarSet", "Parameters.p_thick"]);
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
                && (size.z - thick).abs() < 1e-4,
            "{path} {size:?}"
        );
        for (x, radius, [low, high]) in [(width / 2., 3., bore), (12., 2., blind)] {
            let levels = mesh
                .places()
                .flatten()
                .filter(|p| (v2(p.x - x, p.y - 20.).len() - radius).abs() < 1e-5)
                .map(|p| p.z);
            let (bottom, top) = levels.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), z| {
                (a.min(z), b.max(z))
            });
            assert!(
                (bottom - low).abs() < 1e-5 && (top - high).abs() < 1e-5,
                "{path} bore at {x} spans {bottom}..{top}"
            );
        }
        // readers triangulate the two bores and the corner with different chord tolerances
        assert!(
            (mesh.volume() - volume).abs() < 3.,
            "{path} {} vs {volume}",
            mesh.volume()
        );
    }
}

#[test]
fn strict_history_preserves_the_unmodified_plate() {
    let folder = Folder::new("cad-top", &[("model.fcad", PLATE)]);
    for (args, width, thick) in [
        (&[][..], 60., 10.),
        (&["width=72mm"][..], 72., 10.),
        (&["width=72mm", "thick=12mm"][..], 72., 12.),
        (&["width=60mm"][..], 60., 10.),
    ] {
        let report = export(&folder, &[ALL, &["--cad-history", "strict"], args].concat());
        check_files(
            &folder,
            &report,
            width,
            thick,
            [0., thick],
            [thick - 4., thick],
        );
    }
}

#[test]
fn strict_history_keeps_a_plate_with_both_cuts_from_the_xy_plane() {
    let plate = PLATE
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
    check_files(&folder, &report, 60., 10., [0., 8.], [0., 4.]);
}

const CHAIN: &str = r#"//! Balls on a string that runs straight, around a wheel and straight again

/// Radius of the wheel that the string runs around
input wheel: Length = 20mm in 12mm..=30mm
/// How far the string has moved along its path
input phase: Length = 3mm in -10mm..=60mm
/// Number of balls
input balls: Int = 8 in 2..=8

/// A place on the path, by the length of string before it
fn on_path(s: Length) -> Point3 {
    let run = 25mm
    let bend = 180deg.radians() * wheel
    let before = min(s, run)
    let around = max(0mm, min(s - run, bend))
    let after = max(0mm, s - run - bend)
    let turned = around / wheel * 1rad
    (before - run + wheel * sin(turned) - after, wheel * (1 - cos(turned)), 0mm)
}

fn seat(i: Int) -> Point3 {
    on_path(phase + 14mm * i)
}

fn rod(from: Point3, to: Point3) -> Result<Solid> {
    let long = from.distance_to(to)
    let way = (to - from) * (1 / (long / 1mm))
    cylinder_along(radius: 1.2mm, from: from + way * 3, to: to - way * 3)
}

fn build() -> Result<Design> {
    let string = for i in 1..8 with string = sphere(radius: 4mm, center: seat(0))? {
        let last = min(i, balls - 1)
        let rod = rod(from: seat(last - 1), to: seat(last))?
        string.join(rod)?.join(sphere(radius: 4mm, center: seat(last))?)?
    }
    design(parts: [part("string", string, least_contact: 0mm2)?])
}
"#;

#[test]
fn strict_fusion_history_asks_for_the_least_distance_between_moving_points() {
    let strict = ["--f3d", "chain.f3d", "--cad-history", "strict"];
    let with = |line: &str| CHAIN.replace("    let way =", &format!("    {line}\n    let way ="));
    let sometimes =
        r#"if balls > 5 { require from.distance_to(to) >= 1mm, "neighbors stay apart" }"#;
    let ignored = with("let _far = apart(from, to)")
        + r#"
fn apart(from: Point3, to: Point3) -> Result<Length> {
    require from.distance_to(to) >= 1mm, "neighbors stay apart"
    Ok(from.distance_to(to))
}
"#;
    for (name, source) in [
        ("cad-chain-free", CHAIN.to_owned()),
        ("cad-chain-sometimes", with(sometimes)),
        ("cad-chain-ignored", ignored),
    ] {
        let folder = Folder::new(name, &[("model.fcad", &source)]);
        let (exit, text) = folder.told(&[&["export", "model.fcad"][..], &strict].concat());
        assert_eq!(exit, 1, "{text}");
        assert_has(
            &text,
            &["For two points `from` and `to`, a limit on `from.distance_to(to)` says the same"],
        );
        // the coordinates of both balls would fill many lines
        assert!(!text.contains("such as"), "{text}");
        assert!(!folder.0.join("chain.f3d").exists());
    }

    // the line that the refusal asks for, beside the division
    let kept = with(r#"require from.distance_to(to) >= 1mm, "neighbors stay apart""#);
    let folder = Folder::new("cad-chain", &[("model.fcad", &kept)]);
    for sizes in [&[][..], &["phase=40mm", "wheel=15mm", "balls=6"]] {
        let report = export(&folder, &[&strict[..], sizes].concat());
        assert_eq!(
            report["export"]["cad"][0]["editability"],
            "editable_history"
        );
        reopen(&folder, "chain.f3d");
    }
}

/// Two lengths that a requirement keeps apart, and a part that `plate` describes
fn two_sides(plate: &str) -> String {
    format!(
        r#"//! A part whose sizes follow how far two lengths are apart
/// One side
input a: Length = 20mm in 5mm..=30mm
/// Other side
input b: Length = 8mm in 5mm..=30mm
/// Number of copies
input count: Int = 5 in 3..=6

fn build() -> Result<Design> {{
    require a - b >= 1mm, "the sides differ"
    {plate}
    design(parts: [part("plate", plate)?])
}}
"#
    )
}

/// The limits of the source that the equations of a file rely on, with the item that needs each
fn source_limits(report: &Value) -> Vec<(&str, &str)> {
    let all = report["export"]["cad"][0]["transfers"].as_array().unwrap();
    let limits = all
        .iter()
        .filter(|own| own["reason"] == "source_limits" && own["property"] == "equation");
    limits
        .map(|own| {
            let why = own["consequence"].as_str().unwrap();
            let words = why.strip_prefix("The equations rely on a limit of the source: ");
            (own["item"].as_str().unwrap(), words.unwrap())
        })
        .collect()
}

#[test]
fn the_fusion_report_names_every_limit_that_an_equation_relies_on() {
    let apart = "a_value - b stays away from 0";
    for (name, plate, wanted) in [
        (
            "named-divisor",
            "let long = (a, 0mm, 0mm).distance_to((0mm, b, 0mm))
    require long >= 1mm
    let plate = box(width: 100mm * (1mm / long), depth: 20mm, height: 5mm, center: (0mm, 0mm, 0mm))?",
            &[("base_p0_x", "long stays away from 0")][..],
        ),
        (
            "height",
            "let plate = cylinder(radius: 9mm, height: 12mm * (1mm / (a - b)), at: (0mm, 0mm, 0mm))?",
            &[("base_height", apart)],
        ),
        (
            "start",
            "let plate = cylinder(radius: 9mm, height: 4mm, at: (0mm, 0mm, 12mm * (1mm / (a - b))))?",
            &[("step-2", apart)],
        ),
        (
            "plane",
            "let wheel = cylinder(radius: 30mm, height: 8mm, at: (0mm, 0mm, 0mm))?
    let pockets = for i in 0..count {
        let spot = polar(20mm, angle: i * 360deg / count)
        sphere(radius: 2mm, center: (spot.x, spot.y, 96mm * (1mm / (a - b))))?
    }
    let plate = wheel.cut_all(pockets)?",
            &[
                ("step_1_first_x", "count stays away from 0"),
                ("step-3", apart),
            ],
        ),
        (
            "twist",
            "let plate = threaded_rod(diameter: 10mm, pitch: a / 10, length: 20mm, clearance: 0mm)?",
            &[
                ("base", "a thread leaves a core inside of its ridge"),
                ("step-6", "a_value / 10 stays away from 0"),
            ],
        ),
        (
            "input",
            "let plate = box(width: 30mm, depth: 20mm, height: 5mm * (10mm / b), center: (0mm, 0mm, 0mm))?",
            &[("base_height", "b stays away from 0")],
        ),
        (
            "root",
            "let plate = box(width: 30mm, depth: 20mm, height: (a * a - b * b).sqrt(), center: (0mm, 0mm, 0mm))?",
            &[(
                "base_height",
                "(a_value * a_value - b * b) / (1 mm * 1 mm) does not go below 0",
            )],
        ),
        (
            "nothing",
            "let plate = box(width: a + b / 2, depth: 20mm, height: 5mm, center: (0mm, 0mm, 0mm))?",
            &[],
        ),
    ] {
        let folder = Folder::new(
            &format!("cad-limit-{name}"),
            &[("model.fcad", &two_sides(plate))],
        );
        let report = export(&folder, &["--f3d", "a.f3d", "--cad-history", "strict"]);
        assert_eq!(source_limits(&report), wanted, "{name}");
    }

    let sides = "/// One side
input a: Length = 20mm in 5mm..=30mm
/// Other side
input b: Length = 8mm in 5mm..=30mm
fn build() -> Result<Design> {
    require a - b >= 1mm
";
    let mated = MATED
        .replace("fn build() -> Result<Design> {\n", sides)
        .replace("gap: gap * 2", "gap: gap * 2 + 12mm * (1mm / (a - b))");
    let folder = Folder::new("cad-limit-joint", &[("model.fcad", &mated)]);
    let report = export(&folder, &["--f3d", "a.f3d", "--cad-history", "strict"]);
    assert_eq!(source_limits(&report), [("block", apart)]);
}

const STRICT_FUSION: [&str; 4] = ["--f3d", "a.f3d", "--cad-history", "strict"];

/// Lines of a model with two lengths `a` and `b`, without any limit between them
fn two_free_sides(lines: &str) -> String {
    let own = two_sides(lines);
    let free = own.replace("    require a - b >= 1mm, \"the sides differ\"\n", "");
    assert_ne!(own, free);
    free
}

/// Why strict Fusion history refuses a model
fn fusion_refusal(name: &str, source: &str) -> String {
    let folder = Folder::new(name, &[("model.fcad", source)]);
    let (exit, text) = folder.told(&[&["export", "model.fcad"][..], &STRICT_FUSION].concat());
    assert_eq!(exit, 1, "{name}: {text}");
    assert!(!folder.0.join("a.f3d").exists(), "{name}");
    text
}

#[test]
fn a_limit_on_a_name_that_no_part_reads_counts_for_fusion() {
    let wide = "let plate = box(width: 100mm * (1mm / (a - b)), depth: 20mm, height: 5mm, center: (0mm, 0mm, 0mm))?";
    let apart = ("base_p0_x", "a_value - b stays away from 0");
    for (name, lines) in [
        ("gap", "let gap = a - b\n    require gap >= 1mm"),
        ("turned", "let gap = b - a\n    require -1mm >= gap"),
        ("limit-first", "let gap = a - b\n    require 1mm <= gap"),
        (
            "second-name",
            "let gap = a - b\n    let same = gap * 2\n    require same > 0mm",
        ),
        (
            "two-names",
            "let most = a * 2\n    let least = b * 2\n    require most > least",
        ),
    ] {
        let source = two_free_sides(&format!("{lines}\n    {wide}"));
        let folder = Folder::new(&format!("cad-name-{name}"), &[("model.fcad", &source)]);
        let report = export(&folder, &STRICT_FUSION);
        assert_eq!(source_limits(&report), [apart], "{name}");
        let plain = two_free_sides(&format!("require a - b >= 1mm\n    {wide}"));
        let same = Folder::new(&format!("cad-plain-{name}"), &[("model.fcad", &plain)]);
        export(&same, &STRICT_FUSION);
        let [own, plain] = [&folder, &same].map(|own| std::fs::read(own.0.join("a.f3d")).unwrap());
        assert!(own == plain, "{name}: the name changes the file");
    }

    // a limit through a size that the file does not have counts with the value of now
    let plain = two_free_sides(&format!("require a - b >= 1mm\n    {wide}"));
    let plain = Folder::new("cad-plain-least", &[("model.fcad", &plain)]);
    export(&plain, &STRICT_FUSION);
    let plain = std::fs::read(plain.0.join("a.f3d")).unwrap();
    let gap = "let gap = a - b\n    require gap >= least";
    let input = "/// Least gap\ninput least: Length = 1mm in 1mm..=5mm\n";
    let with_top = |top: &str, lines: &str| {
        let own = two_free_sides(&format!("{lines}\n    {wide}"));
        own.replace("fn build()", &format!("{top}fn build()"))
    };
    for (name, top, lines) in [
        ("constant", "", &*format!("let least = 1mm\n    {gap}")),
        ("top", "let least = 1mm\n", gap),
        ("input", input, gap),
        ("plain", input, "require a - b >= least"),
        ("turned", input, "require least <= a - b"),
        (
            "through",
            input,
            "let more = least * 2 - 1mm\n    require a - b >= more",
        ),
    ] {
        let source = with_top(top, lines);
        let folder = Folder::new(&format!("cad-least-{name}"), &[("model.fcad", &source)]);
        let report = export(&folder, &STRICT_FUSION);
        assert_eq!(source_limits(&report), [apart], "{name}");
        let own = std::fs::read(folder.0.join("a.f3d")).unwrap();
        assert!(own == plain, "{name}: the limit changes the file");
    }
    let zero = input.replace("1mm in 1mm", "0mm in 0mm");
    for (name, source) in [
        ("zero", with_top("let least = 0mm\n", gap)),
        ("zero-input", with_top(&zero, gap)),
        (
            "read",
            with_top(input, gap).replace("height: 5mm", "height: 4mm + least"),
        ),
        (
            "read-through",
            with_top(input, &format!("let high = least * 5\n    {gap}"))
                .replace("height: 5mm", "height: high"),
        ),
    ] {
        assert_has(
            &fusion_refusal(&format!("cad-least-{name}"), &source),
            &["divides by a_value - b, which nothing in the source keeps away from 0"],
        );
    }

    // the same goes for a part made of solid operations, whose worm has nothing of its wheel
    let solid = |top: &str, lines: &str, sizes: &str| {
        let plate = wide
            .trim_start_matches("let plate = ")
            .trim_end_matches('?');
        let own = with_top(top, lines);
        let own = own.replace(
            wide,
            &format!(
                "let gears = worm_gears(wheel_teeth: 20, module: 2mm, backlash: 0.2mm, worm_diameter: 16mm, {sizes})?
    let plate = gears.drive().second().join({plate}?)?"
            ),
        );
        assert!(own.contains("gears.drive()"));
        own
    };
    let still = "worm_length: 22mm, wheel_thickness: 8mm";
    let of_wheel = "worm_length: 22mm, wheel_thickness: 7mm + least";
    let of_worm = "worm_length: 21mm + least, wheel_thickness: 8mm";
    let plain = solid("", "require a - b >= 1mm", still);
    let plain_solid = Folder::new("cad-plain-solid", &[("model.fcad", &plain)]);
    let plain_report = export(&plain_solid, &STRICT_FUSION);
    let limits = source_limits(&plain_report);
    assert!(limits.contains(&("base_2_p0_x", "a_value - b stays away from 0")));
    let plain = std::fs::read(plain_solid.0.join("a.f3d")).unwrap();
    for (name, top, sizes) in [
        ("constant", "let least = 1mm\n", still),
        ("input", input, still),
        ("wheel", input, of_wheel),
    ] {
        let name = format!("cad-solid-{name}");
        let folder = Folder::new(&name, &[("model.fcad", &solid(top, gap, sizes))]);
        let report = export(&folder, &STRICT_FUSION);
        assert_eq!(source_limits(&report), limits, "{name}");
        let own = std::fs::read(folder.0.join("a.f3d")).unwrap();
        assert!(own == plain, "{name}: the limit changes the file");
    }
    for (name, source) in [
        ("zero", solid(&zero, gap, still)),
        ("read", solid(input, gap, of_worm)),
    ] {
        assert_has(
            &fusion_refusal(&format!("cad-solid-{name}"), &source),
            &["divides by a_value - b, which nothing in the source keeps away from 0"],
        );
    }

    // all parts of a file share its sizes, so a limit that one of them reads is a size for all
    let both = |height: &str| {
        let other = format!(
            "design(parts: [part(\"other\", box(width: a, depth: 9mm, height: {height}, center: (0mm, 60mm, 0mm))?)?, "
        );
        let own = with_top(input, gap).replace("design(parts: [", &other);
        assert!(own.contains("other"));
        own
    };
    let apart_parts = Folder::new("cad-least-parts", &[("model.fcad", &both("9mm"))]);
    let chosen = ["--cad-part", "plate"];
    let report = export(&apart_parts, &[&STRICT_FUSION[..], &chosen].concat());
    assert_eq!(source_limits(&report), [apart]);
    let report = export(&apart_parts, &STRICT_FUSION);
    let own = &report["export"]["cad"][0];
    assert_eq!(own["editability"], "editable_history");
    let mut all = own["transfers"].as_array().unwrap().iter();
    assert!(all.any(|own| own["item"] == "least" && own["reason"] == "only_a_limit"));
    assert_has(
        &fusion_refusal("cad-least-read-beside", &both("4mm + least")),
        &["divides by a_value - b, which nothing in the source keeps away from 0"],
    );

    // a limit that lets the value be 0 says no more through a name
    for (name, lines) in [
        ("zero", "let gap = a - b\n    require gap >= 0mm"),
        ("below-zero", "let gap = a - b\n    require gap > -1mm"),
        ("at-most", "let gap = a - b\n    require gap <= 20mm"),
        ("other", "let gap = a - b * 1.5\n    require gap >= 1mm"),
    ] {
        let source = two_free_sides(&format!("{lines}\n    {wide}"));
        assert_has(
            &fusion_refusal(&format!("cad-name-{name}"), &source),
            &["divides by a_value - b, which nothing in the source keeps away from 0"],
        );
    }

    let rod = r#"
fn rod(from: Point3, to: Point3) -> Result<Solid> {
    let long = from.distance_to(to)
    let way = (to - from) * (1 / (long / 1mm))
    cylinder_along(radius: 1mm, from: from + way * 3, to: to - way * 3)
}
"#;
    let rods = |limit: &str| {
        let lines = format!(
            "let from = (b, a, 0mm)
    let to = (a, b, 0mm)
    let apart = from.distance_to(to)
    {limit}
    let plate = rod(from: from, to: to)?"
        );
        let own = two_free_sides(&lines) + rod;
        own.replace("plate)?]", "plate, least_contact: 0mm2)?]")
    };
    let text = fusion_refusal("cad-name-rod-free", &rods("require apart >= 0mm"));
    assert_has(&text, &["a limit on `from.distance_to(to)` says the same"]);
    let one = rods("require apart >= 1mm, \"apart\"");
    let least = rods("let least = 1mm\n    require apart >= least, \"apart\"");
    let least = Folder::new("cad-name-rod-least", &[("model.fcad", &least)]);
    let two = one.replace(
        "design(parts: [",
        "design(parts: [part(\"other\", box(width: a, depth: 9mm, height: 9mm, center: (0mm, 60mm, 0mm))?)?, ",
    );
    assert_ne!(one, two);
    let own = Folder::new("cad-name-rod", &[("model.fcad", &one)]);
    for own in [own, least] {
        let report = export(&own, &STRICT_FUSION);
        assert_eq!(
            report["export"]["cad"][0]["editability"],
            "editable_history"
        );
    }
    let both = Folder::new("cad-name-rods", &[("model.fcad", &two)]);
    for chosen in [&[][..], &["--cad-part", "plate"]] {
        let report = export(&both, &[&STRICT_FUSION[..], chosen].concat());
        assert_eq!(
            report["export"]["cad"][0]["editability"], "editable_history",
            "{chosen:?}"
        );
    }
}

#[test]
fn the_limit_that_a_fusion_refusal_shows_works_when_it_is_copied() {
    let at = |x: &str| {
        format!("let plate = box(width: 30mm, depth: 20mm, height: 5mm, center: ({x}, 0mm, 0mm))?")
    };
    let long = (1..=4).map(|i| format!("(a - b * 0.{i}1) * (a + b * {i}.11)"));
    let long = long.collect::<Vec<_>>().join(" + ");
    let helper = r#"
fn far(a: Length, b: Length) -> Length {
    let wall = 2mm
    1mm * (1mm / (a - b - wall))
}
"#;
    for (name, lines, wanted, stricter) in [
        (
            "area",
            at("(a * a - b * b).sqrt()"),
            "require a * a - b * b >= 0mm2",
            Some(">= 1mm2"),
        ),
        (
            "number",
            format!("require b > 1mm\n    {}", at("10mm * (a / b - 1).sqrt()")),
            "require a / b - 1 >= 0",
            Some("> 0.5"),
        ),
        (
            "root-in-root",
            at("(((a * a + b * b).sqrt() - b * 2) * 1mm).sqrt()"),
            "require ((a * a + b * b).sqrt() - b * 2) * 1mm >= 0mm2",
            None,
        ),
        (
            "functions",
            at("10mm * (max(a, b * 2) / 1mm - (b - a).abs() / 2mm).sqrt()"),
            "require a.max(b * 2) / 1mm - (b - a).abs() / 2mm >= 0",
            None,
        ),
        (
            "length",
            at("40mm * (1mm / (a - b))"),
            "require a - b > 0mm",
            Some(">= 1mm"),
        ),
        (
            "below",
            at("40mm * (1mm / (b - a))"),
            "require b - a < 0mm",
            None,
        ),
        (
            "square",
            at("40mm * ((1mm * 1mm) / (a * a - b * b))"),
            "require a * a - b * b > 0mm2",
            None,
        ),
        (
            "ratio",
            at("40mm / ((a - b) / 1mm)"),
            "require (a - b) / 1mm > 0",
            None,
        ),
        (
            "long",
            at(&format!("({long}).sqrt()")),
            &format!("require {long} >= 0mm2"),
            None,
        ),
        (
            "factor",
            format!(
                "require a * a - b * b >= 0mm2\n    {}",
                at("40mm * (1 / (((a * a - b * b) / (1mm * 1mm)).sqrt() * 2 - b / 1mm))")
            ),
            "require ((a * a - b * b) / (1mm * 1mm)).sqrt() * 2 - b / 1mm > 0",
            None,
        ),
        (
            "second-of-a-name",
            format!(
                "let k = a * 3\n    let k = a - b + k * 0\n    {}",
                at("40mm * (1mm / k)")
            ),
            "require a - b + a * 3 * 0 > 0mm",
            None,
        ),
        (
            "first-of-a-name",
            format!(
                "let k = a - b\n    let far = 40mm * (1mm / k)\n    let k = a * 3\n    {}",
                at("far + k * 0")
            ),
            "require a - b > 0mm",
            None,
        ),
        (
            "name",
            format!("let gap = a - b\n    {}", at("40mm * (1mm / gap)")),
            "require gap > 0mm",
            Some(">= 1mm"),
        ),
        (
            "constant",
            format!(
                "let wall = 2mm\n    {}",
                at("40mm * (1mm / (a - b - wall))")
            ),
            "require a - b - wall > 0mm",
            None,
        ),
        (
            "hole",
            at("40mm * (1mm / (a - printer.hole(b)))"),
            "require a - (b + 0.2mm) > 0mm",
            None,
        ),
        (
            "no-points",
            at("40mm * (1 / ((a - b).hypot(a - 20mm) / 1mm))"),
            "require ((a - b) * (a - b) + (a - 20mm) * (a - 20mm)).sqrt() / 1mm > 0",
            Some("> 0.5"),
        ),
        (
            "points",
            format!(
                "let from = (b, a, 0mm)\n    let to = (a, b, 0mm)\n    let apart = from.distance_to(to)\n    {}",
                at("40mm * (1mm / apart)")
            ),
            "require apart > 0mm",
            Some(">= 1mm"),
        ),
        (
            "helper",
            at("far(a: a, b: b)"),
            "require a - b - 2mm > 0mm",
            None,
        ),
    ] {
        let with_helper = |lines: &str| {
            let own = two_free_sides(lines);
            if name == "helper" { own + helper } else { own }
        };
        let text = fusion_refusal(&format!("cad-advice-{name}"), &with_helper(&lines));
        let has_points = ["no-points", "points"].contains(&name);
        assert_eq!(
            text.contains(
                "For two points `from` and `to`, a limit on `from.distance_to(to)` says the same"
            ),
            has_points,
            "{name}: {text}"
        );
        let (_, shown) = text.split_once("such as `").expect(&text);
        let (shown, _) = shown.split_once('`').unwrap();
        assert_eq!(shown, wanted, "{name}: {text}");
        let (_, limit) = shown.split_once(" >").or(shown.split_once(" <")).unwrap();
        let limit = &shown[shown.len() - limit.len() - 1..];
        let stricter = stricter.map(|own| shown.replace(limit, own));
        for line in std::iter::once(shown.to_owned()).chain(stricter) {
            let lines = lines.replace("let plate =", &format!("{line}\n    let plate ="));
            let source = with_helper(&lines);
            let folder = Folder::new(&format!("cad-copied-{name}"), &[("model.fcad", &source)]);
            let report = export(&folder, &STRICT_FUSION);
            assert_eq!(
                report["export"]["cad"][0]["editability"], "editable_history",
                "{line}"
            );
        }
    }

    // a line that the source does not have words for would not work
    for (name, lines) in [
        ("inverse", at("40mm * ((0.01 / 1mm) / (1 / b - 1 / a))")),
        (
            "other-input",
            format!("let b = b + 1mm\n    {}", at("40mm * (1mm / (a - b))")),
        ),
        (
            "printer",
            at("40mm * (1mm / (a - b - printer.gap(.Sliding)))"),
        ),
    ] {
        let text = fusion_refusal(&format!("cad-no-words-{name}"), &two_free_sides(&lines));
        assert_has(&text, &["State a limit for it in the source"]);
        assert!(!text.contains("such as"), "{name}: {text}");
    }
}

#[test]
fn a_requirement_that_the_model_can_skip_proves_nothing_for_fusion() {
    let near = r#"
fn near(a: Length, b: Length) -> Result<Length> {
    require a - b >= 1mm, "the sides differ"
    Ok(a - b)
}
fn coil(a: Length, b: Length) -> Result<Length> {
    let own = compression_spring(wire: 1mm, coil: 16mm, turns: 5, rise: .Pitch(a - b))?
    Ok(own.solid_length())
}
"#;
    let width = "let plate = box(width: 40mm / ((a - b) / 1mm), depth: 20mm, height: 5mm, center: (0mm, 0mm, 0mm))?";
    let source = |line: &str| {
        let own = two_sides(width);
        let plain = own.replace("require a - b >= 1mm, \"the sides differ\"", line);
        assert_ne!(own, plain);
        plain + near
    };
    let strict = ["--f3d", "a.f3d", "--cad-history", "strict"];
    for (name, line) in [
        ("and", "let _own = a > 15mm && near(a, b)? > 1mm"),
        ("or", "let _own = a < 15mm || near(a, b)? > 1mm"),
        (
            "block",
            "let _own = a < 15mm || { let wide = near(a, b)?\n wide > 1mm }",
        ),
        (
            "round",
            "let _own = for _ in 0..2 if a > 15mm && near(a, b)? > 1mm { 1mm }",
        ),
        ("no-round", "let _own = for _ in 0..0 { near(a, b)? }"),
        ("message", "ensure(a > 1mm, \"not {near(a, b)? / 1mm}\")?"),
        ("other", "let _own = Some(a).or(near(a, b)?)"),
        ("spring-ignored", "let _own = coil(a, b)"),
        ("spring-and", "let _own = a > 15mm && coil(a, b)? > 1mm"),
        (
            "spring-branch",
            "let _own = if a > 15mm { coil(a, b)? } else { 2mm }",
        ),
    ] {
        let folder = Folder::new(
            &format!("cad-skip-{name}"),
            &[("model.fcad", &source(line))],
        );
        let (exit, text) = folder.told(&[&["export", "model.fcad"][..], &strict].concat());
        assert_eq!(exit, 1, "{line}: {text}");
        assert_has(
            &text,
            &["divides by (a_value - b) / 1 mm, which nothing in the source keeps away from 0"],
        );
        assert!(!folder.0.join("a.f3d").exists());
    }
    for (name, line) in [
        ("left", "let _own = near(a, b)? > 1mm && a > 15mm"),
        ("always", "let _own = near(a, b)?"),
        ("spring", "let _own = coil(a, b)?"),
    ] {
        let folder = Folder::new(
            &format!("cad-keep-{name}"),
            &[("model.fcad", &source(line))],
        );
        let report = export(&folder, &strict);
        assert_eq!(
            source_limits(&report),
            [("base_p0_x", "(a_value - b) / 1 mm stays away from 0")],
            "{line}"
        );
    }
}

#[test]
fn a_named_size_with_a_very_long_formula_keeps_its_history() {
    let terms = (1..=12)
        .map(|i| format!("sin({i} * 7deg + a / 1mm * 1deg) * (a - b * 0.{i})"))
        .collect::<Vec<_>>()
        .join(" + ");
    let plate = |name: &str, x: i32| {
        format!("box(width: {name}, depth: 20mm, height: 5mm, center: ({x}mm, 0mm, 2.5mm))?")
    };
    let long = format!("let wide = 30mm + ({terms}) * 0.01\n    let plate = ");
    let one = two_sides(&(long.clone() + &plate("wide", 0)));
    let two = two_sides(&(long + &plate("wide", 0))).replace(
        "    design(parts: [",
        &format!(
            "    let other = {}\n    design(parts: [part(\"other\", other)?, ",
            plate("wide", 60)
        ),
    );
    // what the formula gives for the sizes that the source states
    let sum = (1..=12).map(|i| {
        let share: f64 = format!("0.{i}").parse().unwrap();
        feruscad_trig::sin((f64::from(i) * 7. + 20.).to_radians()) * (20. - 8. * share)
    });
    let wide = 30. + sum.sum::<f64>() * 0.01;
    for (name, source, bodies) in [("one", one, 1), ("two", two, 2)] {
        let folder = Folder::new(&format!("cad-long-{name}"), &[("model.fcad", &source)]);
        let report = export(&folder, &["--f3d", "a.f3d", "--cad-history", "strict"]);
        let cad = &report["export"]["cad"][0];
        assert_eq!(cad["editability"], "editable_history", "{cad}");
        let volume = reopen_bodies(&folder, "a.f3d", bodies).volume();
        let wanted = wide * 20. * 5. * bodies as f64;
        assert!((volume - wanted).abs() < 0.01, "{volume} and not {wanted}");
    }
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
    for extra in [
        &["--ipt", "pair.ipt"][..],
        &["--sldprt", "pair.sldprt"],
        &["--cad-part", "absent"],
    ] {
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

/// A block with a gap over a plate and a lever that a pin of the plate turns, between a held plate
/// and a lid that stands on its own
const MATED: &str = r#"//! Block and lever on a plate
/// Plate thickness
input thick: Length = 6mm in 4mm..=10mm
/// Free space under the block
input gap: Length = 3mm in 1mm..=8mm
/// How far the lever is open
input swing: Angle = 30deg in 5deg..=80deg
fn build() -> Result<Design> {
    let floor = rectangle(width: 90mm, height: 30mm)?.extrude(thick)?.named("floor")?
        .cut(cylinder(radius: 4mm, height: thick + 2mm, at: (-30mm, 0mm, -1mm))?.named("well")?)?
        .cut(cylinder(radius: 3mm, height: thick + 2mm, at: (30mm, 0mm, -1mm))?.named("pivot")?)?
    let cube = rectangle(width: 24mm, height: 20mm)?.extrude(8mm)?.named("cube")?
        .cut(cylinder(radius: 4mm, height: 10mm, at: (0mm, 0mm, -1mm))?.named("bore")?)?
    let arm = rectangle(width: 40mm, height: 10mm)?.extrude(5mm)?.named("arm")?
        .cut(cylinder(radius: 3mm, height: 7mm, at: (-14mm, 0mm, -1mm))?.named("eye")?)?
    let cover = rectangle(width: 16mm, height: 14mm, at: (60mm, 0mm))?.extrude(2mm)?.named("cover")?
    let plate = part("plate", floor)?
    let block = part("block", cube)?
    let lever = part("lever", arm)?
    let lid = part("lid", cover)?
    let top = floor.named_face("floor".end())?.seat(of: plate)?
    let front = floor.named_face("floor".side(0, of: 4))?.seat(of: plate)?
    let over = floor.named_face("well".side(0, of: 1))?.seat(of: plate)?
        .concentric(cube.named_face("bore".side(0, of: 1))?.seat(of: block)?)?
    let floats = top.distance(cube.named_face("cube".start())?.seat(of: block)?, gap: gap * 2)?
    let square = front.angle(cube.named_face("cube".side(0, of: 4))?.seat(of: block)?, angle: 0deg)?
    let hinge = floor.named_face("pivot".side(0, of: 1))?.seat(of: plate)?
        .concentric(arm.named_face("eye".side(0, of: 1))?.seat(of: lever)?)?
    let rests = top.coincident(arm.named_face("arm".start())?.seat(of: lever)?)?
    let open = front.angle(arm.named_face("arm".side(0, of: 4))?.seat(of: lever)?, angle: swing)?
    let all = assembly("bench", parts: [plate, block, lever, lid])?
        .mated([over, floats, square, hinge, rests, open], held: [plate, lid])?
    design(parts: all.parts()?)
}
"#;

/// What the report of a Fusion file says of an occurrence: the reason and the detail
fn relationship<'a>(report: &'a Value, item: &str) -> (&'a str, &'a str) {
    let all = report["export"]["cad"][0]["transfers"].as_array().unwrap();
    let mut own = all
        .iter()
        .filter(|own| own["item"] == item && own["property"] == "relationship");
    let entry = own
        .next()
        .unwrap_or_else(|| panic!("no {item} in {report}"));
    assert!(own.next().is_none(), "{report}");
    let word = |name: &str| entry[name].as_str().unwrap();
    (word("reason"), word("consequence"))
}

#[test]
fn a_mated_design_becomes_one_fusion_assembly_without_a_selection() {
    let folder = Folder::new("cad-mated", &[("model.fcad", MATED)]);
    let mut angles = Vec::new();
    for (sets, thick, gap) in [
        (&[][..], 6., 3.),
        (&["--set", "gap=5mm", "--set", "swing=50deg"], 6., 5.),
    ] {
        let args = [&["--f3d", "bench.f3d", "--cad-history", "strict"][..], sets].concat();
        let report = export(&folder, &args);
        let cad = &report["export"]["cad"][0];
        assert_eq!(cad["editability"], "editable_history", "{cad}");
        let wanted = serde_json::json!({
            "functioning_joints": 2,
            "driven_placements": 0,
            "fixed_placements": 1,
            "grounded_bases": 1,
            "dropped_mates": 0,
        });
        assert_eq!(cad["relationships"], wanted, "{cad}");
        assert!(cad["part"].is_null(), "{cad}");
        assert_eq!(relationship(&report, "plate").0, "grounded_base");
        assert_eq!(relationship(&report, "lid").0, "fixed_placement");
        for (name, words) in [
            ("block", ["over, floats, square", "gap"]),
            ("lever", ["hinge, rests, open", "swing"]),
        ] {
            let (reason, detail) = relationship(&report, name);
            assert_eq!(reason, "functioning_native_joint");
            assert_has(detail, &["joint to plate"]);
            assert_has(detail, &words[1..]);
        }

        let bytes = fs::read(folder.0.join("bench.f3d")).unwrap();
        let session = Exchange::open(Inputs::new("bench.f3d", &bytes), Limits::default()).unwrap();
        let inspection = session.inspect();
        assert_eq!(inspection.definitions.known, 4);
        assert_eq!(inspection.fusion_history.as_ref().unwrap().joints.len(), 2);
        let mesh = reopen_bodies(&folder, "bench.f3d", 4);
        let high = mesh.bounds().unwrap().high.z;
        assert!((high - (thick + gap * 2. + 8.)).abs() < 1e-3, "{high}");
        angles.push(mesh.bounds().unwrap().size().y);
    }
    assert!(angles[1] > angles[0] + 1., "{angles:?}");
    let (exit, text) = folder.told(&["export", "model.fcad", "--f3d", "bench.f3d"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "held by 2 functioning joints, 0 driven placements, 1 fixed placements, 1 grounded bases, 0 dropped mates",
        ],
    );
}

#[test]
fn a_part_without_history_leaves_the_rest_of_a_fusion_assembly_editable() {
    let cover = "rectangle(width: 16mm, height: 14mm, at: (60mm, 0mm))?.extrude(2mm)?";
    assert!(MATED.contains(cover));
    let model = MATED
        .replace(
            cover,
            "rectangle(width: side, height: 14mm, at: (60mm, 0mm))?.extrude(2mm)?",
        )
        .replace(
            "    let cover =",
            "    let side = rectangle(width: 16mm, height: 4mm)?.bounds().width\n    let cover =",
        );
    let folder = Folder::new(
        "cad-lost-part",
        &[("model.fcad", &model), ("old.f3d", "mine")],
    );
    let args = ["export", "model.fcad", "--f3d", "old.f3d"];
    let (exit, text) = folder.told(&[&args[..], &["--cad-history", "strict"]].concat());
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["error[cad_history_refused]", "cover", ".bounds()"]);
    assert_eq!(fs::read(folder.0.join("old.f3d")).unwrap(), b"mine");

    let report = export(&folder, &["--f3d", "old.f3d"]);
    let cad = &report["export"]["cad"][0];
    let wanted = serde_json::json!({
        "functioning_joints": 2,
        "driven_placements": 0,
        "fixed_placements": 1,
        "grounded_bases": 1,
        "dropped_mates": 0,
    });
    assert_eq!(cad["relationships"], wanted, "{cad}");
    let (reason, detail) = relationship(&report, "lid");
    assert_eq!(reason, "fixed_placement");
    assert_has(detail, &["no captured steps"]);
    for (name, size) in [("block", "gap"), ("lever", "swing")] {
        let (reason, detail) = relationship(&report, name);
        assert_eq!(reason, "functioning_native_joint");
        assert_has(detail, &["joint to plate", size]);
    }
    let bytes = fs::read(folder.0.join("old.f3d")).unwrap();
    let session = Exchange::open(Inputs::new("old.f3d", &bytes), Limits::default()).unwrap();
    let history = session.inspect().fusion_history.as_ref().unwrap();
    assert_eq!(history.joints.len(), 2);
    for name in ["thick", "gap", "swing"] {
        let mut sizes = history.parameters.iter();
        assert!(sizes.any(|own| own.name.as_deref() == Some(name)), "{name}");
    }
    reopen_bodies(&folder, "old.f3d", 4);
}

#[test]
fn a_mated_part_in_two_pieces_loses_only_its_own_mates() {
    let mut model = MATED.to_owned();
    for (old, new) in [
        (
            r#".named("bore")?)?"#,
            r#".named("bore")?)?
        .join(box(width: 4mm, depth: 4mm, height: 8mm, center: (-20mm, 0mm, 4mm))?.named("chip")?)?"#,
        ),
        (
            r#"part("block", cube)"#,
            r#"part("block", cube, pieces: 2)"#,
        ),
    ] {
        assert!(model.contains(old), "{old}");
        model = model.replace(old, new);
    }
    let folder = Folder::new("cad-mated-pieces", &[("model.fcad", &model)]);
    let args = ["export", "model.fcad", "--f3d", "bench.f3d"];
    let (exit, text) = folder.told(&[&args[..], &["--cad-history", "strict"]].concat());
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["disconnected_pieces", "mate_not_written", "mate_1"],
    );

    let report = export(&folder, &["--f3d", "bench.f3d"]);
    let cad = &report["export"]["cad"][0];
    let wanted = serde_json::json!({
        "functioning_joints": 1,
        "driven_placements": 0,
        "fixed_placements": 3,
        "grounded_bases": 1,
        "dropped_mates": 3,
    });
    assert_eq!(cad["relationships"], wanted, "{cad}");
    assert_eq!(relationship(&report, "plate").0, "grounded_base");
    for name in ["block_1", "block_2", "lid"] {
        assert_eq!(relationship(&report, name).0, "fixed_placement");
    }
    let (reason, detail) = relationship(&report, "lever");
    assert_eq!(reason, "functioning_native_joint");
    assert_has(detail, &["joint to plate", "swing"]);
    let mut lost: Vec<_> = cad["transfers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|own| own["reason"] == "mate_not_written")
        .map(|own| own["item"].as_str().unwrap())
        .collect();
    lost.sort_unstable();
    assert_eq!(lost, ["mate_1", "mate_2", "mate_3"]);
    let mesh = reopen_bodies(&folder, "bench.f3d", 5);
    let high = mesh.bounds().unwrap().high.z;
    assert!((high - 20.).abs() < 1e-3, "{high}");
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
            "let top_box = rectangle(width: 20mm, height: 12mm)?.bounds()\n    let top = rectangle(width: top_box.width, height: top_box.height, at: (40mm, 6mm))?.extrude(3mm)?",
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
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "strict CAD history refused",
            "capture_omission",
            "top",
            ".bounds()",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(folder.0.join("plate.IPT")).unwrap(), b"mine");
    let (exit, json_text) =
        folder.told(&[&args[..], &["--cad-history", "strict", "--json"]].concat());
    assert_eq!(exit, 1, "{json_text}");
    let refused_json: Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(refused_json["ok"], false);
    assert_eq!(
        refused_json["export"]["problem"]["code"],
        "cad_history_refused"
    );
    assert_has(
        refused_json["export"]["problem"]["hint"].as_str().unwrap(),
        &["--cad-history allow-fixed"],
    );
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
            "wrote plate.IPT (ipt, part top): fixed_solid, 0 native Inventor runs",
            "wrote plate.SLDPRT (sldprt, part top): fixed_solid, 0 native SOLIDWORKS runs",
            "wrote plate.F3D (f3d, part top): fixed_solid, 0 native Fusion runs",
            "capture_omission",
            "unsupported",
            "internal Fusion encoder",
        ],
    );
    assert!(
        !text.contains("Unsupported") && !text.contains("Translated"),
        "CAD export transfer outcomes should be lowercase: {text}"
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
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &["error[cad_history_refused]", "--cad-history allow-fixed"],
    );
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
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "strict CAD history refused for part sign",
            "bodies_merged",
            "plate",
            "mark",
            "white",
            "blue",
            "--cad-history allow-fixed",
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
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "strict CAD history refused for part pair",
            "body_metadata_omitted",
            "export --step without --cad-history strict",
            "--fcstd with --cad-history allow-fixed",
            "Pass --cad-history allow-fixed",
        ],
    );
    for args in [
        &["--ipt", "pair.IPT"][..],
        &["--sldprt", "pair.SLDPRT"][..],
        &["--ipt", "pair.IPT", "--f3d", "pair.F3D"][..],
    ] {
        let cmd: Vec<_> = ["export", "model.fcad"]
            .into_iter()
            .chain(args.iter().copied())
            .chain(["--cad-history", "strict"])
            .collect();
        let (exit, text) = folder.told(&cmd);
        assert_eq!(exit, 1, "{text}");
        assert_has(
            &text,
            &[
                "error[cad_history_refused]",
                "strict CAD history refused for part pair",
                "body_metadata_omitted",
                "Export --step without --cad-history strict",
                "--fcstd or --f3d with --cad-history allow-fixed",
                "one connected solid",
            ],
        );
        assert!(
            !text.contains("Pass --cad-history allow-fixed"),
            "disconnected {args:?} strict refusal must not suggest bare allow-fixed: {text}"
        );
    }
    for working in [
        &["export", "model.fcad", "--step", "pair.step"][..],
        &[
            "export",
            "model.fcad",
            "--fcstd",
            "pair.FCStd",
            "--cad-history",
            "allow-fixed",
        ][..],
        &[
            "export",
            "model.fcad",
            "--f3d",
            "pair-fixed.F3D",
            "--cad-history",
            "allow-fixed",
        ][..],
    ] {
        let (exit, text) = folder.told(working);
        assert_eq!(exit, 0, "hinted command {working:?} should succeed: {text}");
    }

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
            "--fcstd",
            "plate.FCStd",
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
    assert_eq!(
        report["export"]["fcstd_history"]["editability"],
        "editable_history"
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
                .any(|t| t["property"] == "requirements" && t["reason"] == "capture_omission"),
            "{entry}"
        );
        assert!(
            !transfers.iter().any(|t| t["property"] == "places"),
            "print/filament options must not be reported as placement losses: {entry}"
        );
        assert!((reopen(&folder, entry["path"].as_str().unwrap()).volume() - 864.).abs() < 0.01);
    }
}

const STRICT_PIN: &[&str] = &["--cad-part", "pin", "--cad-history", "strict"];

fn strict_refusal(folder: &Folder, flag: &str, file: &str, why: &str) -> String {
    refuse_part(folder, "pin", flag, file, why)
}

fn refuse_part(folder: &Folder, part: &str, flag: &str, file: &str, why: &str) -> String {
    let path = folder.0.join(file);
    fs::write(&path, "previous").unwrap();
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        flag,
        file,
        "--cad-part",
        part,
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            why,
            "error[cad_history_refused]",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(path).unwrap(), b"previous");
    text
}

/// The volume and the lowest place of a part that Fusion can edit
fn editable_in_fusion(folder: &Folder, part: &str, sizes: &[&str]) -> (f64, V3) {
    let own = ["--cad-part", part, "--cad-history", "strict"];
    let report = export(folder, &[&own[..], &["--f3d", "own.F3D"], sizes].concat());
    let [entry] = report["export"]["cad"].as_array().unwrap().as_slice() else {
        panic!("{report}");
    };
    assert_eq!(entry["editability"], "editable_history", "{entry}");
    let mesh = reopen(folder, "own.F3D");
    (mesh.volume(), mesh.bounds().unwrap().low)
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
    let text = strict_refusal(folder, "--sldprt", "pin.SLDPRT", "circular stock");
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
        let report = export(&folder, &[ALL, STRICT_PIN].concat());
        assert_eq!(
            report["export"]["fcstd_history"]["editability"],
            "editable_history"
        );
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
        let (_, bytes) = editable_document(&folder, STRICT_PIN);
        let text = xml(&bytes, "Document.xml");
        assert_has(
            object(&text, "Sketch"),
            &["<Circle CenterX=\"0\" CenterY=\"-60\"", "Radius=\"2.5\""],
        );
        assert_has(object(&text, "Pad"), &["<Float value=\"16\"/>"]);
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
fn live_ground_offset_reaches_all_four_writers() {
    let model = r#"//! Adjustable block
/// Base height
input z0: Length = 0mm in 0mm..=5mm
fn build() -> Result<Design> {
    let stock = box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm, 10mm, 3mm + z0))?
    design(parts: [part("pin", stock)?])
}"#;
    let folder = Folder::new("cad-live", &[("model.fcad", model)]);
    for (size, height) in [("z0=0mm", 0.), ("z0=2mm", 2.)] {
        let (_, bytes) = editable_document(&folder, &[STRICT_PIN, &[size]].concat());
        let text = xml(&bytes, "Document.xml");
        assert_has(
            object(&text, "Sketch"),
            &[r#"path=".Placement.Base.z""#, "Parameters.p_z0"],
        );
        let saved = read_fcstd(&bytes).unwrap();
        let sketch = saved
            .objects
            .iter()
            .find(|o| o.kind == "Sketcher::SketchObject")
            .unwrap();
        assert_eq!(sketch.place.map().origin.z, height);
        let (volume, low) = editable_in_fusion(&folder, "pin", &[size]);
        assert!((volume - 3600.).abs() < 1e-4, "{size}: {volume}");
        assert!(
            low.distance_to(v3(0., 0., height)) < 1e-5,
            "{size}: {low:?}"
        );
    }
    for (flag, file, why) in [
        ("--ipt", "pin.IPT", "offset sketch plane"),
        ("--sldprt", "pin.SLDPRT", "offset pad"),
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
fn overriding_an_unrelated_non_key_sibling_input_keeps_strict_part_export() {
    let model = r#"//! Sibling non-key input
/// Gap on the sibling part only
input _gap: Length = 3mm in 1mm..=6mm
fn build() -> Result<Design> {
    let other = rectangle(width: 12mm, height: 10mm, at: (24mm, 0mm))?.extrude(_gap)?
    let pin = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(5mm)?
    design(parts: [part("other", other)?, part("pin", pin)?])
}"#;
    let folder = Folder::new("cad-nonkey-sibling", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[STRICT_PIN, &["_gap=4mm", "--ipt", "pin.IPT"]].concat(),
    );
    assert_eq!(
        report["export"]["cad"][0]["editability"],
        "editable_history"
    );
    assert_eq!(reopen(&folder, "pin.IPT").bounds().unwrap().size().z, 5.);
}

#[test]
fn requirement_only_input_override_keeps_single_part_editable_history() {
    let model = r#"//! Single part with requirement-only input
/// Envelope height limit
input limit: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let pin = part("pin", rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(5mm)?)?
    design(parts: [pin], requirements: [pin.fits_in((10mm, 10mm, limit))?])
}"#;
    let folder = Folder::new("cad-req-only-override", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[
            "--cad-history",
            "strict",
            "--set",
            "limit=25mm",
            "--fcstd",
            "pin.FCStd",
            "--ipt",
            "pin.IPT",
            "--sldprt",
            "pin.SLDPRT",
            "--f3d",
            "pin.f3d",
        ],
    );
    assert_eq!(
        report["export"]["fcstd_history"]["editability"],
        "editable_history"
    );
    for entry in report["export"]["cad"].as_array().unwrap() {
        assert_eq!(entry["editability"], "editable_history", "{entry}");
    }
    for file in ["pin.IPT", "pin.SLDPRT", "pin.f3d"] {
        assert_eq!(
            reopen(&folder, file).bounds().unwrap().size().z,
            5.,
            "{file}"
        );
    }
}

#[test]
fn omitted_drivers_and_unknown_design_changes_block_strict_history() {
    for (global, binding, why) in [
        (
            "",
            "let span = rectangle(width: 8mm, height: 4mm)?.bounds().width\n    let h = span / 2",
            ".bounds()",
        ),
        (
            "fn size_of_pin() -> Result<Length> { Ok(rectangle(width: 5mm, height: 4mm)?.bounds().width) }",
            "let h = size_of_pin()?",
            "size_of_pin()",
        ),
        (
            "/// Tag text\ninput tag: Text = \"PIN\" in 1..=8",
            "let h = if tag == \"PIN\" { 4mm } else { 5mm }",
            "tag",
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

fn xml(bytes: &[u8], file: &str) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name(file)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn object<'a>(document: &'a str, name: &str) -> &'a str {
    document
        .split_once(&format!("<Object name=\"{name}\""))
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0
}

fn editable_document(folder: &Folder, args: &[&str]) -> (Value, Vec<u8>) {
    let report = export(folder, &[&["--fcstd", "model.FCStd"][..], args].concat());
    let output = &report["export"];
    assert_eq!(
        output["fcstd_history"]["editability"], "editable_history",
        "{output}"
    );
    assert_eq!(output["fcstd_history"]["native_verified"], false);
    assert_eq!(output["fcstd"]["fixed_surfaces"], 0);
    let bytes = fs::read(folder.0.join("model.FCStd")).unwrap();
    (report, bytes)
}

#[test]
fn freecad_rebuilds_live_plate_dimensions_and_keeps_the_guard() {
    let folder = Folder::new("cad-plate-edits", &[("model.fcad", PLATE)]);
    let (_, default) = editable_document(&folder, &[]);
    for (width, thick) in [(60, 10), (72, 10), (72, 12)] {
        let (report, bytes) = editable_document(
            &folder,
            &[
                "--cad-history",
                "strict",
                &format!("width={width}mm"),
                &format!("thick={thick}mm"),
            ],
        );
        let output = &report["export"];
        if width == 60 {
            assert_eq!(bytes, default);
        }
        assert_eq!(output["cad"].as_array().unwrap().len(), 0);
        let body = &output["fcstd"]["bodies"][0];
        assert_eq!(body["part"], "plate");
        assert_eq!(body["features"], 4);
        assert_eq!(body["sketches"], 3);
        assert_eq!(body["inferred_constraints"], 0);
        assert_eq!(body["loose_sketches"], 0);
        let volume =
            f64::from(thick) * (f64::from(width) * 40. - 9. * (1. - PI / 4.) - 9. * PI) - 16. * PI;
        assert!(
            (body["volume_mm3"].as_f64().unwrap() - volume).abs() < 3.,
            "{body}"
        );

        let saved = read_fcstd(&bytes).unwrap();
        for (kind, count) in [
            ("App::VarSet", 1),
            ("Sketcher::SketchObject", 3),
            ("PartDesign::Pad", 1),
            ("PartDesign::Pocket", 2),
            ("PartDesign::Fillet", 1),
            ("PartDesign::Body", 1),
        ] {
            assert_eq!(
                saved.objects.iter().filter(|o| o.kind == kind).count(),
                count,
                "{kind}"
            );
        }
        let text = xml(&bytes, "Document.xml");
        let variables = object(&text, "Parameters");
        for (key, value) in [
            ("width", width),
            ("thick", thick),
            ("corner", 3),
            ("half", width / 2),
        ] {
            let property = variables
                .split_once(&format!("<Property name=\"p_{key}\""))
                .unwrap()
                .1
                .split_once("</Property>")
                .unwrap()
                .0;
            assert_has(property, &[&format!("<Float value=\"{value}\"/>")]);
        }
        assert_has(
            variables,
            &[
                r#"path=".p_half" expression="(.p_width / 2)""#,
                r#"path=".p_rounding" expression=".p_corner""#,
            ],
        );
        assert_has(
            object(&text, "Sketch"),
            &["Parameters.p_width", &format!("EndX=\"{width}\"")],
        );
        assert_has(
            object(&text, "Pad"),
            &[r#"path=".Length" expression="(Parameters.p_thick) * 1 mm""#],
        );
        assert_has(
            object(&text, "Fillet"),
            &[r#"path=".Radius" expression="(Parameters.p_rounding) * 1 mm""#],
        );
        for (sketch, x) in [("Sketch001", width / 2), ("Sketch002", 12)] {
            assert_has(
                object(&text, sketch),
                &[
                    &format!("<Circle CenterX=\"{x}\" CenterY=\"20\""),
                    &format!("Pz=\"{thick}\""),
                    "path=\".Placement.Base.z\"",
                    "Parameters.p_thick",
                ],
            );
        }
        assert_has(
            object(&text, "Sketch001"),
            &["path=\".Constraints[", "Parameters.p_half"],
        );
        assert_has(object(&text, "Pocket"), &["<Integer value=\"1\"/>"]);
        assert_has(
            object(&text, "Pocket001"),
            &["<Integer value=\"0\"/>", "<Float value=\"4\"/>"],
        );
    }
    let path = folder.0.join("model.FCStd");
    let before = fs::read(&path).unwrap();
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "corner=4mm",
        "--fcstd",
        "model.FCStd",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 1, "{text}");
    assert_has(&text, &["corner clearance"]);
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn freecad_exports_every_part_or_only_the_named_definition() {
    let pair = PAIR.replace("\"top\"", "\"top-lid\"");
    let folder = Folder::new("cad-freecad-pair", &[("model.fcad", &pair)]);
    let (report, bytes) = editable_document(&folder, &["--cad-history", "strict"]);
    assert_eq!(report["export"]["fcstd"]["parametric"], 2);
    let saved = read_fcstd(&bytes).unwrap();
    let bodies: Vec<_> = saved
        .objects
        .iter()
        .filter(|o| o.kind == "PartDesign::Body")
        .map(|o| o.label.as_str())
        .collect();
    assert_eq!(bodies, ["base", "top-lid"]);
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--fcstd",
        "model.FCStd",
        "--cad-part",
        "missing",
    ]);
    assert_eq!(exit, 2, "{text}");
    assert_has(&text, &["missing", "Available parts: base, top-lid"]);
    assert_eq!(fs::read(folder.0.join("model.FCStd")).unwrap(), bytes);
    let (report, bytes) = editable_document(&folder, &["--cad-part", "top-lid"]);
    let bodies = report["export"]["fcstd"]["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["body"], "top-lid");
    assert_eq!(bodies[0]["volume_mm3"].as_f64(), Some(160.));
    // an unnamed pad also gets the feature label "base"
    let selected = read_fcstd(&bytes).unwrap();
    for kind in ["App::Part", "PartDesign::Body"] {
        let labels: Vec<_> = selected
            .objects
            .iter()
            .filter(|o| o.kind == kind)
            .map(|o| o.label.as_str())
            .collect();
        assert_eq!(labels, ["top-lid"], "{kind}");
    }
}

#[test]
fn freecad_pin_has_a_constrained_circle_independent_of_the_track() {
    let track = include_str!("../../../models/ladder/marble-track.fcad");
    let folder = Folder::new("cad-freecad-pin", &[("model.fcad", track)]);
    for height in ["high=60mm", "high=65mm"] {
        let (report, bytes) = editable_document(&folder, &[STRICT_PIN, &[height]].concat());
        let bodies = report["export"]["fcstd"]["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["part"], "pin");
        assert_eq!(bodies[0]["constraints"], 3);
        assert_eq!(bodies[0]["loose_sketches"], 0);
        assert!((bodies[0]["volume_mm3"].as_f64().unwrap() - 100. * PI).abs() < 2.);
        let saved = read_fcstd(&bytes).unwrap();
        let sketch = saved
            .objects
            .iter()
            .find(|o| o.kind == "Sketcher::SketchObject")
            .unwrap();
        assert_eq!(sketch.place.map().origin.z, 0.);
        let text = xml(&bytes, "Document.xml");
        assert!(!text.contains("p_high"));
        assert_has(
            object(&text, "Sketch"),
            &["<Circle CenterX=\"0\" CenterY=\"-60\"", "Radius=\"2.5\""],
        );
        assert_has(object(&text, "Pad"), &["<Float value=\"16\"/>"]);
    }
}

#[test]
fn freecad_fallback_keeps_body_names_colors_placements_and_references_in_scope() {
    let model = r#"//! Two colored bodies beside a bought part
fn build() -> Result<Design> {
    let white = filament(slot: 1, name: "white", color: rgb(250, 250, 250))?
    let blue = filament(slot: 2, name: "blue", color: rgb(20, 40, 200))?
    let a = box(width: 10mm, depth: 10mm, height: 3mm, center: (-10mm, 0mm, 1.5mm))?
    let b = box(width: 10mm, depth: 10mm, height: 3mm, center: (10mm, 0mm, 1.5mm))?
    let pair = part_of_bodies("pair", [body("left", a)?, body("right", b, blue)?], filament: white, pieces: 2)?
    let spare = reference("spare", a, place: (0mm, 40mm, 0mm), color: rgb(90, 100, 115))?
    design(parts: [pair, spare])
}"#;
    let folder = Folder::new(
        "cad-freecad-painted",
        &[("model.fcad", model), ("old.FCStd", "mine")],
    );
    let args = &["--fcstd", "old.FCStd"][..];
    let (exit, text) = folder.told(
        &[
            &["export", "model.fcad"],
            args,
            &["--cad-history", "strict"],
        ]
        .concat(),
    );
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "strict FreeCAD history refused",
            "pair",
            "left",
            "right",
            "--cad-history allow-fixed",
        ],
    );
    let path = folder.0.join("old.FCStd");
    assert_eq!(fs::read(&path).unwrap(), b"mine");
    for (extra, labels, colors) in [
        (
            vec![],
            vec!["left", "right", "spare"],
            vec![[250, 250, 250], [20, 40, 200], [90, 100, 115]],
        ),
        (
            vec!["--cad-part", "pair"],
            vec!["left", "right"],
            vec![[250, 250, 250], [20, 40, 200]],
        ),
    ] {
        let report = export(&folder, &[args, &extra].concat());
        let history = &report["export"]["fcstd_history"];
        assert_eq!(history["editability"], "numeric_features", "{history}");
        assert!(!history["transfers"].as_array().unwrap().is_empty());
        let bodies = report["export"]["fcstd"]["bodies"].as_array().unwrap();
        assert_eq!(
            bodies
                .iter()
                .map(|b| b["body"].as_str().unwrap())
                .collect::<Vec<_>>(),
            labels
        );
        let bytes = fs::read(&path).unwrap();
        let saved = read_fcstd(&bytes).unwrap();
        let shapes: Vec<_> = saved
            .objects
            .iter()
            .filter(|o| o.kind == "Part::Box")
            .collect();
        assert_eq!(shapes.len(), labels.len());
        let gui = xml(&bytes, "GuiDocument.xml");
        for ((shape, label), [r, g, b]) in shapes.iter().zip(labels).zip(colors) {
            assert_eq!(shape.label, label);
            let y = if extra.is_empty() && label == "spare" {
                40.
            } else {
                0.
            };
            assert!(
                (shape.place.map().origin.y + 5. - y).abs() < 1e-8,
                "{shape:?}"
            );
            let view = gui
                .split_once(&format!("<ViewProvider name=\"{}\"", shape.name))
                .unwrap()
                .1
                .split_once("</ViewProvider>")
                .unwrap()
                .0;
            let packed = u32::from_be_bytes([r, g, b, 0]);
            assert_has(view, &[&format!("<PropertyColor value=\"{packed}\"/>")]);
        }
    }
    let spare_report = export(
        &folder,
        &[
            args,
            &["--cad-part", "spare", "--cad-history", "allow-fixed"],
        ]
        .concat(),
    );
    let spare_history = &spare_report["export"]["fcstd_history"];
    assert_eq!(
        spare_history["editability"], "editable_history",
        "{spare_history}"
    );
    let spare_bodies = spare_report["export"]["fcstd"]["bodies"]
        .as_array()
        .unwrap();
    assert_eq!(
        spare_bodies
            .iter()
            .map(|b| b["body"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["spare"]
    );
    let spare_bytes = fs::read(&path).unwrap();
    let spare_saved = read_fcstd(&spare_bytes).unwrap();
    let spare_part = spare_saved
        .objects
        .iter()
        .find(|o| o.kind == "App::Part")
        .unwrap();
    assert_eq!(spare_part.label, "spare");
    assert_eq!(spare_part.place.map().origin.y, 0.);
    let spare_gui = xml(&spare_bytes, "GuiDocument.xml");
    let spare_packed = u32::from_be_bytes([90, 100, 115, 0]);
    for name in ["Body", "Pad"] {
        let view = spare_gui
            .split_once(&format!("<ViewProvider name=\"{name}\""))
            .unwrap()
            .1
            .split_once("</ViewProvider>")
            .unwrap()
            .0;
        assert_has(
            view,
            &[&format!("<PropertyColor value=\"{spare_packed}\"/>")],
        );
    }
}

#[test]
fn freecad_and_inventor_keep_the_same_selected_plate_and_paint() {
    let model = r#"//! Colored stock
/// Thickness of the plate
input thick: Length = 5mm in 2mm..=8mm
fn build() -> Result<Design> {
    let blue = filament(slot: 1, name: "blue", color: rgb(20, 40, 200))?
    let s = rectangle(width: 24mm, height: 12mm, at: (12mm, 6mm))?.extrude(thick)?
    design(parts: [part("plate", s, filament: blue)?])
}"#;
    let folder = Folder::new("cad-plate-blue", &[("model.fcad", model)]);
    let (report, bytes) = editable_document(
        &folder,
        &[
            "--cad-part",
            "plate",
            "--ipt",
            "plate.ipt",
            "--cad-history",
            "strict",
        ],
    );
    assert_eq!(
        report["export"]["cad"][0]["editability"],
        "editable_history"
    );
    assert!((reopen(&folder, "plate.ipt").volume() - 1440.).abs() < 1e-4);
    let gui = xml(&bytes, "GuiDocument.xml");
    let packed = u32::from_be_bytes([20, 40, 200, 0]);
    for name in ["Body", "Pad"] {
        let view = gui
            .split_once(&format!("<ViewProvider name=\"{name}\""))
            .unwrap()
            .1
            .split_once("</ViewProvider>")
            .unwrap()
            .0;
        assert_has(view, &[&format!("<PropertyColor value=\"{packed}\"/>")]);
    }
    assert_has(
        object(&xml(&bytes, "Document.xml"), "Pad"),
        &["Parameters.p_thick"],
    );
}

#[test]
fn native_export_distinguishes_inlined_geometry_from_unsupported_motion() {
    let model = r#"//! Pin and plate
/// Pin height
input tall: Length = 5mm in 3mm..=9mm
fn size_of_pin() -> Length { tall + 1mm }
fn build() -> Result<Design> {
    let stock = rectangle(width: 6mm, height: 4mm, at: (3mm, 2mm))?.extrude(size_of_pin())?
    let plate = stock.moved((30mm, 0mm, 0mm))?
    design(parts: [part("pin", stock)?, part("plate", plate)?])
}"#;
    let folder = Folder::new("cad-inlined", &[("model.fcad", model)]);
    let report = export(
        &folder,
        &[STRICT_PIN, &["--fcstd", "pin.FCStd", "--ipt", "pin.IPT"]].concat(),
    );
    assert_eq!(
        report["export"]["fcstd_history"]["editability"],
        "editable_history"
    );
    assert_eq!(
        report["export"]["cad"][0]["editability"],
        "editable_history"
    );
    assert!((reopen(&folder, "pin.IPT").volume() - 144.).abs() < 0.01);
    let reason = refuse_part(
        &folder,
        "plate",
        "--ipt",
        "plate.IPT",
        "rigid motion is unsupported",
    );
    assert!(!reason.contains("capture_omission"));
}

#[test]
fn freecad_falls_back_only_for_the_requested_part_and_names_the_missing_driver() {
    let model = r#"//! Plate and pin
fn size_of_pin() -> Result<Length> { Ok(rectangle(width: 5mm, height: 4mm)?.bounds().width) }
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width: 10mm, height: 5mm, at: (30mm, 0mm))?.extrude(4mm)?)?
    let pin = part("pin", circle(radius: 3mm)?.extrude(size_of_pin()?)?)?
    design(parts: [plate, pin])
}"#;
    let folder = Folder::new("cad-freecad-driver", &[("model.fcad", model)]);
    let text = strict_refusal(&folder, "--fcstd", "pin.FCStd", "size_of_pin()");
    assert_has(
        &text,
        &["strict FreeCAD history refused for pin", "capture_omission"],
    );
    let args = ["--fcstd", "pin.FCStd", "--cad-part", "pin"];
    let report = export(&folder, &args);
    let history = &report["export"]["fcstd_history"];
    assert_eq!(history["editability"], "numeric_features");
    assert!(
        history["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["reason"] == "capture_omission"
                && t["consequence"].as_str().unwrap().contains("size_of_pin()"))
    );
    let bodies = report["export"]["fcstd"]["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["part"], "pin");
    let (exit, text) = folder.told(&[&["export", "model.fcad"][..], &args].concat());
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "wrote pin.FCStd: 1 of 1 body has numeric features",
            "numeric_features (fallback without authored equations), 0 native FreeCAD runs",
            "size_of_pin()",
        ],
    );
}

#[test]
fn freecad_refuses_a_disconnected_pad_before_replacing_the_file() {
    let model = r#"//! Two loose pads
fn build() -> Result<Design> {
    let a = rectangle(width: 10mm, height: 10mm)?.extrude(3mm)?
    let b = rectangle(width: 10mm, height: 10mm, at: (30mm, 0mm))?.extrude(3mm)?
    design(parts: [part("pair", a.join(b)?, pieces: 2)?])
}"#;
    let folder = Folder::new(
        "cad-freecad-pad",
        &[("model.fcad", model), ("pair.FCStd", "mine")],
    );
    let args = ["--fcstd", "pair.FCStd", "--cad-part", "pair"];
    let (exit, text) = folder.told(
        &[
            &["export", "model.fcad"][..],
            &args,
            &["--cad-history", "strict"],
        ]
        .concat(),
    );
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "pair / step_1",
            "PartDesign needs a single connected solid",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(folder.0.join("pair.FCStd")).unwrap(), b"mine");
    let report = export(&folder, &args);
    let output = &report["export"];
    assert_eq!(output["fcstd_history"]["editability"], "numeric_features");
    assert_eq!(
        output["fcstd_history"]["transfers"][0]["reason"],
        "history_writer_failed"
    );
    assert_eq!(output["fcstd"]["bodies"][0]["volume_mm3"], 600);
    assert_eq!(output["fcstd"]["features"], 2);
}

#[test]
fn freecad_keeps_a_local_definition_but_refuses_to_fix_an_assembly_mate() {
    let model = r#"//! Mated plates
fn build() -> Result<Design> {
    let a = rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?.named("stock")?
    let b = rectangle(width: 20mm, height: 10mm)?.extrude(3mm)?.named("cover")?
    let base = part("base", a)?
    let lid = part("lid", b)?
    let top = a.named_face("stock".end())?.seat(of: base)?
    let bottom = b.named_face("cover".start())?.seat(of: lid)?
    let rests = top.distance(bottom, gap: 1mm)?
    let pair = assembly("pair", parts: [base,lid])?.mated([rests], held: [base])?
    design(parts: pair.parts()?)
}"#;
    let folder = Folder::new("cad-freecad-mates", &[("model.fcad", model)]);
    let (report, bytes) =
        editable_document(&folder, &["--cad-part", "lid", "--cad-history", "strict"]);
    assert!(
        report["export"]["fcstd_history"]["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["property"] == "mates" && t["outcome"] == "unsupported")
    );
    let saved = read_fcstd(&bytes).unwrap();
    let part = saved
        .objects
        .iter()
        .find(|o| o.kind == "App::Part")
        .unwrap();
    assert_eq!(part.label, "lid");
    assert_eq!(part.place.map().origin.z, 0.);
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--fcstd",
        "model.FCStd",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "mates would become fixed placements",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(folder.0.join("model.FCStd")).unwrap(), bytes);
}

#[test]
fn freecad_whole_design_keeps_filament_and_supports_but_refuses_place() {
    let model = r#"//! Two-part design with non-placement part options
/// Plate thickness
input thick: Length = 4mm in 2mm..=8mm
fn build() -> Result<Design> {
    let blue = filament(slot: 1, name: "blue", color: rgb(20, 40, 200))?
    let a = rectangle(width: 24mm, height: 12mm, at: (12mm, 6mm))?.extrude(thick)?
    let b = rectangle(width: 10mm, height: 10mm, at: (40mm, 5mm))?.extrude(thick)?
    design(parts: [
        part("plate", a, filament: blue, supports: .Off)?,
        part("tab", b)?,
    ])
}
"#;
    let folder = Folder::new("cad-freecad-part-options", &[("model.fcad", model)]);
    let (report, bytes) = editable_document(&folder, &["--cad-history", "strict"]);
    assert_eq!(
        report["export"]["fcstd"]["bodies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let gui = xml(&bytes, "GuiDocument.xml");
    let packed = u32::from_be_bytes([20, 40, 200, 0]);
    assert!(
        gui.contains(&format!("<PropertyColor value=\"{packed}\"/>")),
        "blue whole-body color preserved"
    );

    let const_placed = r#"//! Plate moved with constant place:
/// Plate thickness
input thick: Length = 4mm in 2mm..=8mm
fn build() -> Result<Design> {
    let s = rectangle(width: 24mm, height: 12mm, at: (12mm, 6mm))?.extrude(thick)?
    design(parts: [part("plate", s, place: (10mm, 0mm, 0mm))?])
}
"#;
    let const_dir = Folder::new(
        "cad-freecad-const-placed-part",
        &[("model.fcad", const_placed)],
    );
    let (_, const_bytes) = editable_document(&const_dir, &["--cad-history", "strict"]);
    let const_saved = read_fcstd(&const_bytes).unwrap();
    let const_part = const_saved
        .objects
        .iter()
        .find(|o| o.kind == "App::Part")
        .unwrap();
    assert_eq!(const_part.place.map().origin.x, 10.);
    let (_, const_local_bytes) = editable_document(
        &const_dir,
        &["--cad-part", "plate", "--cad-history", "strict"],
    );
    let const_local_saved = read_fcstd(&const_local_bytes).unwrap();
    let const_local_part = const_local_saved
        .objects
        .iter()
        .find(|o| o.kind == "App::Part")
        .unwrap();
    assert_eq!(const_local_part.place.map().origin.x, 0.);

    let placed_model = r#"//! Plate moved with parametric place:
/// Plate thickness
input thick: Length = 4mm in 2mm..=8mm
fn build() -> Result<Design> {
    let s = rectangle(width: 24mm, height: 12mm, at: (12mm, 6mm))?.extrude(thick)?
    design(parts: [part("plate", s, place: (thick, 0mm, 0mm))?])
}
"#;
    let placed_dir = Folder::new(
        "cad-freecad-placed-part",
        &[("model.fcad", placed_model), ("model.FCStd", "keep")],
    );
    let (exit, text) = placed_dir.told(&[
        "export",
        "model.fcad",
        "--fcstd",
        "model.FCStd",
        "--cad-history",
        "strict",
    ]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "places",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(placed_dir.0.join("model.FCStd")).unwrap(), b"keep");

    // Selecting the part itself still exports in local coordinates with a places note
    let (local_report, _) = editable_document(
        &placed_dir,
        &["--cad-part", "plate", "--cad-history", "strict"],
    );
    assert!(
        local_report["export"]["fcstd_history"]["transfers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["property"] == "places" && t["outcome"] == "unsupported")
    );
}

#[test]
fn freecad_fallback_text_stays_one_line_per_loss() {
    let model = r#"//! Multi-line unsupported construction
fn build() -> Result<Design> {
    let box_loop = rectangle(
        width: 10mm,
        height: 12mm,
    )?
    let body = rectangle(
        width: box_loop.bounds().width,
        height: box_loop.bounds().height,
    )?.extrude(8mm)?
    design(parts: [part("plate", body)?])
}
"#;
    let folder = Folder::new("cad-freecad-short-fallback", &[("model.fcad", model)]);
    let (exit, text) = folder.told(&["export", "model.fcad", "--fcstd", "plate.FCStd"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "no part could be captured for editable history",
            "(use --json for details)",
        ],
    );
    assert!(
        !text.contains("the model has no part"),
        "misleading empty-model text should not appear: {text}"
    );
    assert!(
        !text.contains("height: box_loop.bounds().height"),
        "multi-line raw source should stay collapsed in text output: {text}"
    );

    // long single-line transfer details (over 96 chars) should not clip actionable reasons
    let long_bodies = r#"//! Multi-body part with descriptive body names
fn build() -> Result<Design> {
    let a = box(width: 10mm, depth: 10mm, height: 3mm, center: (-10mm, 0mm, 1.5mm))?
    let b = box(width: 10mm, depth: 10mm, height: 3mm, center: (10mm, 0mm, 1.5mm))?
    design(parts: [part_of_bodies("enclosure", [body("left-mounting-flange-housing-section", a)?, body("right-mounting-flange-housing-section", b)?], pieces: 2)?])
}
"#;
    let long_folder = Folder::new("cad-freecad-long-detail", &[("model.fcad", long_bodies)]);
    let (exit, text) = long_folder.told(&["export", "model.fcad", "--fcstd", "enclosure.FCStd"]);
    assert_eq!(exit, 0, "{text}");
    assert_has(
        &text,
        &[
            "left-mounting-flange-housing-section",
            "right-mounting-flange-housing-section",
        ],
    );
}

#[test]
fn compound_and_common_need_independent_operands() {
    let source = include_str!("../../lang/tests/parametric/compound.fcad");
    let (stock, tool, shared) = (2880., 912., 608.);
    for (shape, reason, wanted) in [
        (
            "stock.common(tool)?",
            "intersection requires a separate Boolean operand",
            shared,
        ),
        (
            "stock.cut(tool)?",
            "compound cut requires a separate Boolean operand",
            stock - shared,
        ),
        (
            "stock.join(tool)?",
            "compound join requires a separate Boolean operand",
            stock + tool - shared,
        ),
    ] {
        let model = source.replace("stock.common(tool)?", shape);
        let folder = Folder::new("cad-operand", &[("model.fcad", &model)]);
        for [flag, path] in ALL.as_chunks::<2>().0 {
            if *flag == "--f3d" {
                let (volume, _) = editable_in_fusion(&folder, "pin", &[]);
                assert!((volume - wanted).abs() < 1e-4, "{shape}: {volume}");
                continue;
            }
            let text = strict_refusal(&folder, flag, path, reason);
            assert_has(&text, &["pin", "step_1"]);
        }
    }
}

#[test]
fn blind_punches_on_raised_and_slanted_planes_stay_editable() {
    // the slanted pocket has a square of 6 mm at half a right angle in the middle of the top face
    let slanted = |deep: f64| 6. * 6. * (deep - 3.) + 6. * 13.5;
    let level = |deep: f64| 36. * deep;
    let cases: [(&str, &dyn Fn(f64) -> f64); 2] =
        [("Z", &level), ("direction((0mm, -1mm, 1mm))?", &slanted)];
    for (facing, taken) in cases {
        for depth in ["deep", "4mm"] {
            let model = format!(
                r#"//! Plate with a pocket
/// How deep the pocket is
input deep: Length = 4mm in 3mm..=6mm
fn build() -> Result<Design> {{
    let stock = box(width: 40mm, depth: 30mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let window = rectangle(width: 6mm, height: 6mm)?
    let mouth = plane(at: (0mm, 0mm, 10mm), facing: {facing})?
    design(parts: [part("pin", stock.punch(window, on: mouth, depth: {depth})?)?])
}}"#
            );
            let folder = Folder::new("cad-punch", &[("model.fcad", &model)]);
            for (size, value) in [("deep=4mm", 4.), ("deep=5.5mm", 5.5)] {
                let value = if depth == "deep" { value } else { 4. };
                let (volume, _) = editable_in_fusion(&folder, "pin", &[size]);
                let wanted = 12000. - taken(value);
                assert!(
                    (volume - wanted).abs() < 1e-3,
                    "{facing}, {depth}, {size}: {volume} and not {wanted}"
                );
            }
        }
    }
}

#[test]
fn symbolic_ground_keeps_driven_stock_on_every_target() {
    let model = r#"//! Stock
/// Width
input width: Length = 30mm in 20mm..=50mm
/// Height
input height: Length = 6mm in 4mm..=12mm
fn build() -> Result<Design> {
    let half = width / 2
    let stock = box(width, depth: 20mm, height, center: (half, 10mm, 0mm + height / 2))?
    design(parts: [part("pin", stock)?])
}"#;
    let folder = Folder::new("cad-ground", &[("model.fcad", model)]);
    for (w, h) in [(30, 6), (42, 10), (30, 6)] {
        let report = export(
            &folder,
            &[
                ALL,
                STRICT_PIN,
                &[&format!("height={h}mm"), &format!("width={w}mm")],
            ]
            .concat(),
        );
        assert_eq!(
            report["export"]["fcstd_history"]["editability"],
            "editable_history"
        );
        let document = xml(
            &fs::read(folder.0.join("plate.FCStd")).unwrap(),
            "Document.xml",
        );
        assert_has(
            &document,
            &[
                "Parameters.p_width",
                "Parameters.p_height",
                &format!("EndX=\"{w}\""),
            ],
        );
        let cad = report["export"]["cad"].as_array().unwrap();
        assert_eq!(cad.len(), 3);
        for entry in cad {
            assert_eq!(entry["editability"], "editable_history", "{entry}");
            let mesh = reopen(&folder, entry["path"].as_str().unwrap());
            assert!((mesh.volume() - f64::from(w * h * 20)).abs() < 1e-4);
            assert!(mesh.bounds().unwrap().low.len() < 1e-5);
        }
    }
}

#[test]
fn starter_box_and_lid_reopen_after_width_changes() {
    let source = include_str!("../../lang/tests/parametric/box-lid.fcad");
    let folder = Folder::new("cad-lid", &[("model.fcad", source)]);
    for (w, volume) in [(60., 13632.), (70., 15352.), (60., 13632.)] {
        let width = format!("width={w}mm");
        let (report, base) = editable_document(
            &folder,
            &[
                "--cad-part",
                "base",
                "--cad-history",
                "strict",
                "--ipt",
                "base.IPT",
                "--f3d",
                "base.F3D",
                &width,
            ],
        );
        let cad = report["export"]["cad"].as_array().unwrap();
        assert_eq!(cad.len(), 2);
        for entry in cad {
            assert_eq!(entry["editability"], "editable_history", "{entry}");
            let mesh = reopen(&folder, entry["path"].as_str().unwrap());
            assert!((mesh.volume() - volume).abs() < 1e-4);
            let bounds = mesh.bounds().unwrap();
            assert_eq!(
                [bounds.size().x, bounds.size().y, bounds.size().z],
                [w, 40., 25.]
            );
            for x in [2. - w / 2., w / 2. - 2.] {
                assert!(mesh.places().flatten().any(|p| (p.x - x).abs() < 1e-5
                    && (p.z - 2.).abs() < 1e-5
                    && (p.y.abs() - 18.).abs() < 1e-5));
            }
        }
        let lid_volume = w * 80. + (w - 4.5) * 35.5 * 4.;
        let (saved, low) = editable_in_fusion(&folder, "lid", &[&width]);
        assert!((saved - lid_volume).abs() < 1e-4, "{width}: {saved}");
        assert!(low.distance_to(v3(-w / 2., -20., 21.)) < 1e-5, "{low:?}");
        let (lid_report, lid) = editable_document(
            &folder,
            &["--cad-part", "lid", "--cad-history", "strict", &width],
        );
        for (part, report, bytes, span, z, feature, expected) in [
            ("base", report, base, w - 4., 2., "Pocket", volume),
            ("lid", lid_report, lid, w - 4.5, 21., "Pad001", lid_volume),
        ] {
            let saved = read_fcstd(&bytes).unwrap();
            assert_eq!(
                saved
                    .objects
                    .iter()
                    .filter(|o| o.kind == "PartDesign::Body")
                    .count(),
                1
            );
            let text = xml(&bytes, "Document.xml");
            let tool = object(&text, "Sketch001");
            assert_has(
                tool,
                &[
                    "Parameters.p_width",
                    "Parameters.p_wall",
                    ".Placement.Base.z",
                    &format!("Pz=\"{z}\""),
                    &format!("EndX=\"{}\"", span / 2.),
                ],
            );
            assert_has(object(&text, feature), &[".Length", "Parameters.p_"]);
            if part == "lid" {
                assert_has(object(&text, "Parameters"), &[".p_gap", ".p_inset"]);
                assert_has(tool, &["Parameters.p_lip", "Parameters.p_inset"]);
                assert_has(
                    object(&text, "Pad001"),
                    &["Parameters.p_lip", "Parameters.p_wall"],
                );
            } else {
                assert!(!text.contains("p_gap"));
                assert_has(
                    object(&text, "Pocket"),
                    &["Parameters.p_height", "<Bool value=\"true\"/>"],
                );
            }
            let body = &report["export"]["fcstd"]["bodies"][0];
            assert_eq!(body["features"], 2);
            assert!((body["volume_mm3"].as_f64().unwrap() - expected).abs() < 1e-5);
        }
    }
    for (part, flag, path, why) in [
        ("base", "--sldprt", "base.SLDPRT", "offset boss"),
        ("lid", "--sldprt", "lid.SLDPRT", "offset pad"),
        ("lid", "--ipt", "lid.IPT", "offset sketch plane"),
    ] {
        refuse_part(&folder, part, flag, path, why);
    }
}

#[test]
fn a_late_history_refusal_preserves_every_destination() {
    let model = include_str!("../../lang/tests/parametric/box-lid.fcad");
    let folder = Folder::new(
        "cad-atomic",
        &[
            ("model.fcad", model),
            ("lid.FCStd", "prior"),
            ("lid.IPT", "saved"),
        ],
    );
    let (exit, text) = folder.told(&[
        "export",
        "model.fcad",
        "--cad-history",
        "strict",
        "--cad-part",
        "lid",
        "--fcstd",
        "lid.FCStd",
        "--ipt",
        "lid.IPT",
    ]);
    assert_eq!(exit, 1, "{text}");
    assert_has(
        &text,
        &[
            "error[cad_history_refused]",
            "Inventor",
            "offset sketch plane",
            "--cad-history allow-fixed",
        ],
    );
    assert_eq!(fs::read(folder.0.join("lid.FCStd")).unwrap(), b"prior");
    assert_eq!(fs::read(folder.0.join("lid.IPT")).unwrap(), b"saved");
}

#[test]
fn a_zero_at_the_default_thickness_is_a_live_coordinate() {
    let source = r#"//! Moving stock
/// Thickness
input thick: Length = 10mm in 8mm..=12mm
fn build() -> Result<Design> {
    let stock = box(width: 30mm, depth: 20mm, height: thick, center: (thick - 10mm + 15mm, 10mm, thick / 2))?
    design(parts: [part("pin", stock)?])
}"#;
    let folder = Folder::new("cad-moving", &[("model.fcad", source)]);
    for (thick, x) in [(10, 0), (11, 1), (10, 0)] {
        let (_, bytes) = editable_document(
            &folder,
            &[STRICT_PIN, &[&format!("thick={thick}mm")]].concat(),
        );
        let xml = xml(&bytes, "Document.xml");
        assert_has(
            object(&xml, "Sketch"),
            &["Parameters.p_thick", &format!("StartX=\"{x}\"")],
        );
    }
    for (flag, path, reason) in [
        ("--ipt", "pin.IPT", "zero dimension loses its parameter"),
        ("--sldprt", "pin.SLDPRT", "offset boss"),
    ] {
        strict_refusal(&folder, flag, path, reason);
    }
    for thick in [10., 12., 8.] {
        let size = format!("thick={thick}mm");
        let (volume, low) = editable_in_fusion(&folder, "pin", &[&size]);
        assert!((volume - 600. * thick).abs() < 0.01, "{thick}: {volume}");
        assert!((low.x - (thick - 10.)).abs() < 1e-6, "{thick}: {low:?}");
    }
}

#[test]
fn freecad_drills_from_the_authored_height_after_a_skim_or_slot() {
    let source = include_str!("../../lang/tests/parametric/drill-after-cut.fcad");
    for (width, removed) in [(64, 2400.), (4, 160.)] {
        for (depth, blind) in [("", false), (", depth: 4mm", true)] {
            let model = source
                .replace("width: 64mm", &format!("width: {width}mm"))
                .replace("radius: 3mm", &format!("radius: 3mm{depth}"));
            let folder = Folder::new("cad-drill-after-cut", &[("model.fcad", &model)]);
            for height in [10, 12] {
                let (report, bytes) = editable_document(
                    &folder,
                    &["--cad-history", "strict", &format!("thick={height}mm")],
                );
                let text = xml(&bytes, "Document.xml");
                assert_has(
                    object(&text, "Sketch002"),
                    &[
                        "Parameters.p_thick",
                        ".Placement.Base.z",
                        &format!("Pz=\"{height}\""),
                    ],
                );
                let pocket = object(&text, "Pocket001");
                if blind {
                    assert_has(pocket, &["<Integer value=\"0\"/>", "<Float value=\"4\"/>"]);
                } else {
                    assert_has(pocket, &["<Integer value=\"1\"/>"]);
                }
                let length = if blind { 4. } else { f64::from(height) };
                let in_stock = if width == 64 { length - 1. } else { length };
                let expected = 2400. * f64::from(height) - removed - 9. * PI * in_stock;
                let body = &report["export"]["fcstd"]["bodies"][0];
                assert_eq!(body["features"], 3);
                assert!((body["volume_mm3"].as_f64().unwrap() - expected).abs() < 2.);
            }
        }
    }
}

#[test]
fn a_skimmed_drilled_part_keeps_its_neighbor_editable() {
    let source = include_str!("../../lang/tests/parametric/drill-after-cut.fcad").replace(
        "drilled)?]",
        "drilled)?, part(\"plain\", box(width: 10mm, depth: 12mm, height: 6mm, center: (90mm, 10mm, 3mm))?)?]",
    );
    let folder = Folder::new("cad-skim-pair", &[("model.fcad", &source)]);
    let (report, bytes) = editable_document(&folder, &["--cad-history", "strict"]);
    assert_eq!(report["export"]["fcstd"]["parametric"], 2);
    let saved = read_fcstd(&bytes).unwrap();
    let labels: Vec<_> = saved
        .objects
        .iter()
        .filter(|o| o.kind == "PartDesign::Body")
        .map(|o| o.label.as_str())
        .collect();
    assert_eq!(labels, ["plate", "plain"]);
    let (report, _) =
        editable_document(&folder, &["--cad-history", "strict", "--cad-part", "plain"]);
    assert_eq!(report["export"]["fcstd"]["bodies"][0]["volume_mm3"], 720.);
}

#[test]
fn cavity_and_later_drill_stay_editable_in_both_center_orders() {
    let source = r#"//! Tray with a drain
/// Stock height
input thick: Length = 10mm in 8mm..=16mm
fn build() -> Result<Design> {
    let stock = box(width: 60mm, depth: 40mm, height: thick, center: (30mm, 20mm, thick / 2))?
    let cavity = box(width: 56mm, depth: 36mm, height: thick, center: (30mm, 20mm, 2mm + thick / 2))?
    let tray = stock.cut(cavity)?
    let opened = tray.drill(at: (15mm, 20mm, thick), way: -Z, radius: 3mm)?
    design(parts: [part("tray", opened)?])
}"#;
    for center in ["2mm + thick / 2", "thick / 2 + 2mm"] {
        let model = source.replace("2mm + thick / 2", center);
        let folder = Folder::new("cad-tray", &[("model.fcad", &model)]);
        for height in [10, 14] {
            let report = export(
                &folder,
                &[
                    "--cad-history",
                    "strict",
                    "--ipt",
                    "tray.ipt",
                    "--f3d",
                    "tray.f3d",
                    &format!("thick={height}mm"),
                ],
            );
            let cad = report["export"]["cad"].as_array().unwrap();
            assert_eq!(cad.len(), 2);
            for entry in cad {
                assert_eq!(entry["editability"], "editable_history", "{entry}");
                let mesh = reopen(&folder, entry["path"].as_str().unwrap());
                let expected = f64::from(2400 * height - 56 * 36 * (height - 2)) - 18. * PI;
                assert!((mesh.volume() - expected).abs() < 1., "{entry}");
                for z in [0., 2.] {
                    assert!(mesh.places().flatten().any(|p| (p.z - z).abs() < 1e-5
                        && (v2(p.x - 15., p.y - 20.).len() - 3.).abs() < 1e-5));
                }
            }
        }
    }
}

#[test]
fn examples_plate_exports_strict_editable_history_in_all_four_cad_formats() {
    const EXAMPLE_PLATE: &str = include_str!("../../../examples/plate.fcad");
    let folder = Folder::new("cad-example-plate", &[("model.fcad", EXAMPLE_PLATE)]);
    let (exit, text) = folder.told(&["check", "model.fcad", "--ends"]);
    assert_eq!(exit, 0, "{text}");
    let args = [&["--cad-history", "strict"][..], ALL].concat();
    let report = export(&folder, &args);
    assert_eq!(
        report["export"]["fcstd_history"]["editability"], "editable_history",
        "{report}"
    );
    let cad = report["export"]["cad"].as_array().unwrap();
    assert_eq!(cad.len(), 3, "{report}");
    for entry in cad {
        assert_eq!(entry["editability"], "editable_history", "{entry}");
    }
}

#[test]
fn strict_part_export_keeps_discarded_helper_calls() {
    for call in [r#"part("pin", slab()?)?"#, r#"make_part("pin")?"#] {
        let model = format!(
            r#"//! Selected pin
fn slab() -> Result<Solid> {{
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}}
fn make_part(name: Text) -> Result<Part> {{ part(name, slab()?) }}
fn build() -> Result<Design> {{
    let p = {call}
    design(parts: [p])
}}"#
        );
        let folder = Folder::new("cad-helper-omission", &[("model.fcad", &model)]);
        let reason = strict_refusal(&folder, "--fcstd", "pin.FCStd", "circle(radius: 1mm)");
        assert_has(
            &reason,
            &["capture_omission", "strict FreeCAD history refused for pin"],
        );
    }
}

#[test]
fn strict_part_export_keeps_omissions_from_loop_stock() {
    let model = r#"//! Loop stock
fn slab() -> Result<Solid> {
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}
fn build() -> Result<Design> {
    let stocks = [slab()?]
    let parts = for s in stocks { part("pin", s)? }
    design(parts: parts)
}"#;
    let folder = Folder::new("cad-loop-stock", &[("model.fcad", model)]);
    let reason = strict_refusal(&folder, "--fcstd", "pin.FCStd", "circle(radius: 1mm)");
    assert_has(
        &reason,
        &["capture_omission", "strict FreeCAD history refused for pin"],
    );
}
