//! Free-form solids, feature edits, repairs and solids from files, lowered from a program and
//! compared with what the same program builds at the same sizes.
use std::fs;
use std::io;
use std::path::PathBuf;

use feruscad::{
    Design, Direction, Drill, FileUnit, MeshFile, Point3, Printer, Solid, mm, write_stl_text,
};
use feruscad_files::parametric::{
    Formula, Key, ModelError, Origin, Outcome, ParametricModel, Rebuilt, Transfer,
};
use feruscad_files::{FixedReason, Step};
use feruscad_lang::{
    BuildOutcome, FileName, Job, capture,
    parametric::{Capture, Error, lower_with_context, part_key},
    source::Source,
};

type Files<'a> = &'a [(&'a str, &'a [u8])];

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn source(body: &str) -> Source {
    let input = if body.contains("scan.") {
        "/// A part from another program\ninput scan: File = \"scan.stl\"\n"
    } else {
        ""
    };
    let text = format!(
        r#"//! Free-form replay
/// The size that drives the shape
input h: Length = 6mm in 4mm..=8mm
{input}fn build() -> Result<Design> {{
{body}
}}
"#
    );
    Source::new("freeform.fcad", text)
}

fn reader<'a>(files: Files<'a>) -> impl Fn(FileName<'_>) -> io::Result<Vec<u8>> + 'a {
    move |name| {
        let FileName::OfModel(name) = name else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let own = files.iter().find(|(own, _)| *own == name);
        own.map(|(_, bytes)| bytes.to_vec())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

fn captured(source: &Source, files: Files<'_>) -> Result<Capture, Error> {
    let printer = Printer::unmeasured();
    lower_with_context(source, key("model"), &printer, &reader(files))
}

fn built(source: &Source, files: Files<'_>, sizes: &[(String, String)]) -> Design {
    let mut run = capture::run(&Job {
        source,
        sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &reader(files),
    })
    .unwrap();
    match run.take_result() {
        BuildOutcome::Design(design) => design,
        other => panic!("{other:?}"),
    }
}

fn verify(rebuilt: &Rebuilt, design: &Design) {
    assert_eq!(rebuilt.parts().len(), design.parts().len());
    for part in design.parts() {
        let name = key(part.name().as_str());
        let plan = rebuilt.part(&name).unwrap();
        assert_eq!(plan.body_count(), part.bodies().len());
        for (body, expected) in plan.bodies().zip(part.bodies()) {
            let (own, fresh) = (body.solid.as_ref(), expected.solid().kernel());
            let (a, b) = (own.volume_props(), fresh.volume_props());
            let off = (a.volume - b.volume).abs();
            assert!(off < 1e-6 * b.volume, "{name}: {off} mm³ off {}", b.volume);
            assert!(a.center.distance_to(b.center) < 1e-6, "{name}");
            let (a, b) = (own.bounds(), fresh.bounds());
            assert!(a.low.distance_to(b.low) < 1e-6, "{name}: {a:?} {b:?}");
            assert!(a.high.distance_to(b.high) < 1e-6, "{name}: {a:?} {b:?}");
        }
    }
}

/// Compares the model with the program at the default and after an edit, which must not touch the
/// parts in `still`
fn replay_edit(
    source: &Source,
    files: Files<'_>,
    model: &ParametricModel,
    (driver, size): (&str, f64),
    still: &[&str],
) {
    let fresh = built(source, files, &[]);
    let first = model.rebuild().unwrap();
    verify(&first, &fresh);
    let edited = model.with_parameter(&key(driver), Formula::mm(size));
    let (next, report) = edited.unwrap().rebuild_from(&first).unwrap();
    let sizes = [(driver.to_owned(), format!("{size}mm"))];
    let fresh = built(source, files, &sizes);
    verify(&next, &fresh);
    let still: Vec<_> = still.iter().map(|name| key(name)).collect();
    assert_eq!(report.reused_parts, still);
    assert_eq!(
        report.rebuilt_parts.len() + still.len(),
        fresh.parts().len()
    );
}

fn complete(source: &Source, files: Files<'_>) -> ParametricModel {
    match captured(source, files).unwrap() {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => panic!("{:#?}", partial.omissions()),
    }
}

/// The model of a program with a part from a file, about which only the origin of that is lost
fn with_import(source: &Source, files: Files<'_>) -> ParametricModel {
    let Capture::Partial(partial) = captured(source, files).unwrap() else {
        panic!("the file is no recipe, and the model has to say so");
    };
    only_the_import_is_lost(partial.omissions());
    partial.into_partial_model()
}

/// A solid that `h` drives, next to a part that it does not
fn replay_with(files: Files<'_>, steps: &str, solid: &str) {
    let source = source(&format!(
        r#"{steps}
    let sample = part("sample", {solid})?
    let block = part("block", box(width: 5mm, depth: 5mm, height: 5mm, center: (90mm, 0mm, 0mm))?)?
    design(parts: [sample, block])"#
    ));
    let model = if files.is_empty() {
        complete(&source, files)
    } else {
        with_import(&source, files)
    };
    replay_edit(&source, files, &model, ("h", 7.), &["block"]);
}

fn replay(steps: &str, solid: &str) {
    replay_with(&[], steps, solid);
}

fn plate() -> Solid {
    let hole = |solid: Solid, x| {
        let hole = Drill::through(at(x, 0., 0.), Direction::Z, mm(1.5));
        solid.drill(hole).unwrap()
    };
    let block = Solid::block(mm(40.), mm(30.), mm(6.), at(0., 0., 3.)).unwrap();
    hole(hole(block, -10.), 10.)
}

fn plate_file() -> Vec<u8> {
    write_stl_text(&[plate()], "plate").unwrap().into_bytes()
}

/// A plate that lost its first triangle
fn torn_file() -> Vec<u8> {
    let text = String::from_utf8(plate_file()).unwrap();
    let start = text.find("facet normal").unwrap();
    let end = text.find("endfacet").unwrap() + "endfacet".len();
    format!("{}{}", &text[..start], &text[end..]).into_bytes()
}

#[test]
fn shaped_extrudes() {
    replay(
        "    let outline = rectangle(width: 14mm, height: 9mm)?",
        "outline.extrude_shaped(12mm, on: plane(at: (1mm, 2mm, 3mm), facing: X)?, twist: 25deg, end_scale: h / 8mm, eased: true, back: h / 2)?",
    );
    replay(
        "    let outline = circle(radius: h)?",
        "outline.extrude_shaped(10mm, end_scale: 0.5, taper: 3deg)?",
    );
}

#[test]
fn surfaces_through_points() {
    replay(
        "    let rows = for i in 0..3 { for j in 0..3 { (10mm * j, 10mm * i, if i * j == 1 { h + 2mm } else { 5mm }) } }",
        "surface_through(rows)?.with_thickness(1mm, .Front)?",
    );
    replay(
        "    let rows = for i in 0..5 { for j in 0..7 { (5mm * j, 5mm * i, h + (if (i + j) % 2 == 0 { 0.7mm } else { -0.7mm })) } }",
        "surface_near(rows, within: h / 60)?.down_to(GROUND)?",
    );
    replay(
        "    let rows = for i in 0..4 { for j in 0..4 { (8mm * j, 8mm * i, if i == 1 { h } else { 2mm }) } }
    let weights = for i in 0..4 { for j in 0..4 { if j == 2 { h / 3mm } else { 1 } } }",
        "surface_from_controls(rows, degree_up: 2, weights: weights)?.with_thickness(1mm, .Middle)?",
    );
}

#[test]
fn surface_lofts() {
    replay(
        "    let foot = rectangle(width: 20mm, height: 16mm)?.on(GROUND)
    let neck = circle(radius: h)?.on(plane(at: (0mm, 0mm, 20mm), facing: Z)?)",
        "loft([foot, neck], start: .Along(Z), end: .Round((0mm, 0mm, 20mm + h)), start_pull: 1.5, bulge: 3mm)?.filled()?",
    );
    replay(
        "    let rim = wire_circle(radius: 9mm, around: axis(through: (0mm, 0mm, 0mm), along: Z))?",
        "loft([rim, rim.moved((0mm, 0mm, 2 * h))?], end: .Leaning(20deg))?.filled()?",
    );
}

#[test]
fn swept_surfaces() {
    replay(
        "    let way = path((0mm, 0mm))?.line((0mm, 15mm))?.arc(through: (17mm - 17mm * cos(45deg), 15mm + 17mm * sin(45deg)), to: (17mm, 32mm))?.on(FRONT)?",
        "circle(radius: h / 2)?.swept_surface(way, up: Y)?.filled()?",
    );
    replay(
        "    let way = wire_bezier([(0mm, 0mm, 0mm), (0mm, 0mm, 12mm), (h, 0mm, 20mm), (15mm, 0mm, 30mm)])?",
        "rectangle(width: 6mm, height: 4mm)?.swept_surface(way, up: Y, twist: .Eased(30deg), size: .Stops([size_at(part: 0, x: 1, y: 1), size_at(part: 1, x: h / 4mm, y: 1.2)]))?.filled()?",
    );
    replay(
        "    let way = wire_through([(0mm, 0mm, 0mm), (h, 0mm, 15mm), (0mm, 0mm, 30mm)])?
    let foot = circle(radius: 5mm)?.drawing()
    let neck = circle(radius: h / 2)?.drawing()",
        "[drawing_at(0, foot), drawing_at(1, neck)].swept_surface(way, up: Y, frame: .Upright(Y), bulge: 2mm)?.filled()?",
    );
    replay(
        "    let way = wire_helix(radius: 12mm, pitch: h, height: 3 * h, around: axis(through: (0mm, 0mm, 0mm), along: Z), hand: .Left)?",
        "circle(radius: 1mm)?.swept_surface(way, frame: .Upright(Z))?.filled()?",
    );
    replay(
        "    let way = wire_bent([(0mm, 0mm, 0mm), (0mm, 0mm, 20mm), (25mm, 0mm, 20mm)], radius: h)?",
        "circle(radius: 2mm)?.swept_surface(way, up: Y)?.filled()?",
    );
    replay(
        "    let bend = wire_tangent_arc((0mm, 0mm, 10mm), leave: Z, to: (h, 0mm, 10mm + h))?
    let way = joined_wires([wire([(0mm, 0mm, 0mm), (0mm, 0mm, 10mm)])?, bend])?",
        "circle(radius: 2mm)?.swept_surface(way, up: Y)?.filled()?",
    );
}

#[test]
fn patches() {
    replay(
        "    let rim = joined_wires([
        wire([(0mm, 0mm, 0mm), (30mm, 0mm, 0mm)])?,
        wire_arc(from: (30mm, 0mm, 0mm), through: (15mm, 2 * h, h), to: (0mm, 0mm, 0mm))?,
    ])?",
        "patch(rim)?.with_thickness(1mm, .Middle)?",
    );
    replay(
        "    let rim = circle(radius: 10mm)?.on(GROUND)",
        "patch(rim, points: [(0mm, 0mm, h / 2)], facing: Z)?.down_to(plane(at: (0mm, 0mm, -4mm), facing: Z)?)?",
    );
    replay(
        "    let rim = wire_circle(radius: 10mm, around: axis(through: (0mm, 0mm, 0mm), along: Z))?",
        "patch(rim, points: [(0mm, 0mm, h / 2)], facing: Z)?.filled()?",
    );
}

#[test]
fn implicit_solids() {
    replay(
        "    let ball = implicit_sphere(radius: h)?
    let bar = capsule(from: (-9mm, 0mm, 0mm), to: (9mm, 0mm, 0mm), radius: 2mm)?
    let both = ball.smooth_join(bar, width: 2mm)?.cut(ball.offset(distance: -2mm)?)?",
        "both.common(half_space(GROUND))?.to_solid(cell: 0.6mm)?",
    );
    replay(
        "    let stock = implicit_box(width: 16mm, depth: 16mm, height: 16mm, radius: 2mm)?
    let up = axis(through: (0mm, 0mm, -8mm), along: Z)
    let wall = graded_along(up, from: 0mm, to: 16mm, first: 1.4mm, last: h / 3)",
        "stock.common(lattice(.Gyroid, period: 8mm, wall: wall)?)?.to_solid(cell: 0.5mm)?",
    );
    replay(
        "    let ring = implicit_torus(ring: 8mm, tube: 2mm)?.moved((0mm, 0mm, h))?
    let post = implicit_cylinder(radius: 3mm, height: 2 * h)?
    let near = graded_away_from(ring, from: 0mm, to: 6mm, first: 2mm, last: 0.5mm)",
        "post.smooth_join(ring, width: near)?.join(implicit_cone(radius: 6mm, height: h)?)?.to_solid()?",
    );
}

#[test]
fn trimmed_frames() {
    let bars = "    let top = (0mm, 0mm, 3 * h)
    let bars = [bar((-12mm, 0mm, 0mm), top, radius: 1.5mm), bar((12mm, 0mm, 0mm), top, radius: 2mm)]";
    replay(
        bars,
        "frame(bars, ball: 3mm, trim: box(width: 60mm, depth: 60mm, height: 60mm, center: (0mm, 0mm, 30mm))?)?",
    );
    replay_with(
        &[("scan.stl", &plate_file())],
        "    let within = scan.read_stl(unit: .Millimeter)?.solid()?
    let bars = [bar((-30mm, 0mm, 3mm), (30mm, 0mm, 3mm), radius: h / 3)]",
        "frame(bars, trim: within, bodies: .Several)?",
    );
}

#[test]
fn feature_edits() {
    let stock =
        "    let block = box(width: 40mm, depth: 30mm, height: 6mm, center: (0mm, 0mm, 3mm))?
    let one = block.cut(cylinder(radius: 1.5mm, height: 20mm, at: (-10mm, 0mm, -5mm))?)?
    let plate = one.cut(cylinder(radius: 2.5mm, height: 20mm, at: (10mm, 0mm, -5mm))?)?
";
    replay(
        &format!(
            "{stock}    let hole = plate.find_feature(features().holes().with_radius(1.5mm).along(Z))?"
        ),
        "plate.move_feature(hole, by: (0mm, h, 0mm))?",
    );
    replay(
        &format!(
            "{stock}    let hole = plate.nearest_feature(features().holes().or(features().slots()), to: (9mm, 1mm, 6mm))?
    let wide = plate.resize_feature(hole, radius: h / 2)?
    let other = wide.find_feature(features().through().not(features().at((10mm, 0mm, 6mm))).within((-20mm, -5mm, -1mm), (0mm, 5mm, 7mm)))?"
        ),
        "wide.move_feature(other, by: (0mm, 4mm, 0mm))?",
    );
    let block =
        "    let block = box(width: 20mm, depth: 16mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let plate = block.fillet(edges().at((10mm, 8mm, 5mm)), radius: 2mm)?
    let edge = plate.find_feature(features().rounds())?
";
    for finish in [".Round(h / 2)", ".Chamfer(h / 3)"] {
        replay(
            block,
            &format!("plate.change_edge(edge, finish: {finish})?"),
        );
    }
    replay(
        "    let block = box(width: 20mm, depth: 16mm, height: 2 * h, center: (0mm, 0mm, h))?
    let plate = block.chamfer(edges().at((10mm, 8mm, h)), size: 2mm)?
    let edge = plate.find_feature(features().any_of([features().chamfers()]))?",
        "plate.change_edge(edge, finish: .Sharp)?",
    );
}

#[test]
fn edits_of_a_solid_from_a_file() {
    let bytes = plate_file();
    let files: Files<'_> = &[("scan.stl", &bytes)];
    let read = "    let given = scan.read_stl(unit: .Millimeter)?.solid()?
    let holes = given.features(features().holes())?
";
    let cases = [
        // a classic step where the file says
        "given.cut(cylinder(radius: h / 2, height: 20mm, at: holes[0].at() - Z * 10mm)?)?",
        "given.resize_feature(holes[1], radius: h / 2)?",
        "given.move_feature(given.nearest_feature(features().holes(), to: (9mm, 0mm, 6mm))?, by: (0mm, h, 0mm))?",
    ];
    for solid in cases {
        let source = source(&format!(
            "{read}    design(parts: [part(\"sample\", {solid})?])"
        ));
        let model = with_import(&source, files);
        replay_edit(&source, files, &model, ("h", 7.), &[]);
    }
}

fn only_the_import_is_lost(omissions: &[Transfer]) {
    assert!(!omissions.is_empty());
    let is_import = |own: &Transfer| own.origin == Origin::Imported;
    assert!(omissions.iter().all(is_import), "{omissions:#?}");
}

#[test]
fn repairs_of_a_torn_scan() {
    let bytes = torn_file();
    let scan = MeshFile::stl(&bytes, FileUnit::Millimeter).unwrap();
    assert!(scan.solid().is_err());
    let source = source(
        r#"    let torn = scan.read_stl(unit: .Millimeter)?.parts()[0]
    design(parts: [part("sample", torn.voxel_repaired(cell: h / 6, thin: .LeaveOut)?)?])"#,
    );
    let files: Files<'_> = &[("scan.stl", &bytes)];
    let model = with_import(&source, files);
    replay_edit(&source, files, &model, ("h", 7.), &[]);
}

#[test]
fn bodies_of_one_part() {
    let source = source(
        r#"    let ball = implicit_sphere(radius: h)?.to_solid(cell: 1mm)?
    let post = rectangle(width: 8mm, height: 5mm)?.extrude_shaped(12mm, on: plane(at: (30mm, 0mm, 0mm), facing: Z)?, end_scale: 0.5)?
    design(parts: [part_of_bodies("pair", [body("ball", ball)?, body("post", post)?])?])"#,
    );
    let model = complete(&source, &[]);
    replay_edit(&source, &[], &model, ("h", 7.), &[]);
}

#[test]
fn prints_are_no_part_of_a_shape() {
    let source = source(
        r#"    let block = box(width: h, depth: 5mm, height: dbg(8mm), center: (0mm, 0mm, 0mm))?
    dbg(block.volume())
    let sizes = [1mm, h]
    for size in sizes if size > 2mm { dbg("a size of {size}") }
    if h > 5mm { h.dbg() }
    design(parts: [part("sample", block)?])"#,
    );
    let model = complete(&source, &[]);
    let prints = model.transfers();
    let prints = prints.iter().filter(|own| own.why.contains("`dbg` prints"));
    let prints: Vec<_> = prints.collect();
    assert_eq!(prints.len(), 4, "{prints:#?}");
    assert!(prints.iter().all(|own| own.outcome == Outcome::Translated));
    replay_edit(&source, &[], &model, ("h", 7.), &[]);
}

fn losses(body: &str) -> Vec<Transfer> {
    match captured(&source(body), &[("scan.stl", &plate_file())]) {
        Ok(Capture::Partial(partial)) => partial.omissions().to_vec(),
        Err(Error::Model(ModelError::Empty, notes)) => notes,
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_the_model_cannot_ask_again_is_refused() {
    let plate = "    let plate = box(width: 40mm, depth: 30mm, height: h, center: (0mm, 0mm, 3mm))?.cut(cylinder(radius: 1.5mm, height: 20mm, at: (0mm, 0mm, -5mm))?)?\n";
    let part = |solid: &str| format!("    design(parts: [part(\"sample\", {solid})?])");
    let cases = [
        // the number of a feature in a list of a solid that can change
        format!(
            "{plate}{}",
            part("plate.resize_feature(plate.find_features(features().holes())?[0], radius: 2mm)?")
        ),
        // a mirrored shape has no rigid motion
        part("implicit_cone(radius: 5mm, height: h)?.moved(mirror(through: GROUND))?.to_solid()?"),
        // a file cannot be a tool, as a model starts a body from it
        format!(
            "    let given = scan.read_stl(unit: .Millimeter)?.solid()?\n{}",
            part("box(width: 90mm, depth: 90mm, height: h, center: (0mm, 0mm, 0mm))?.cut(given)?")
        ),
        // what can fail is more than a print
        format!(
            "    dbg(circle(radius: h - 5mm)?.area())\n{}",
            part("box(width: h, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?")
        ),
        // and so is a number that can be missing for another size
        format!(
            "    dbg(4mm / (h - 5mm))\n{}",
            part("box(width: h, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?")
        ),
    ];
    for body in cases {
        let losses = losses(&body);
        let is_told =
            |own: &Transfer| own.origin == Origin::Authored && own.outcome == Outcome::Unsupported;
        assert!(losses.iter().any(is_told), "{body}: {losses:#?}");
    }
}

fn models() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "../../models"]
        .iter()
        .collect()
}

fn model_file(path: &str) -> Source {
    Source::new(path, fs::read_to_string(models().join(path)).unwrap())
}

#[test]
fn ladder_tube_holder() {
    let source = model_file("ladder/tube-holder.fcad");
    let machine = fs::read(models().join("ladder/given/machine.stl")).unwrap();
    let files: Files<'_> = &[("given/machine.stl", &machine)];
    let model = complete(&source, files);
    let told = model.transfers();
    let told = told.iter().find(|own| own.origin == Origin::Imported);
    assert!(told.unwrap().why.contains("given/machine.stl"));
    replay_edit(&source, files, &model, ("reach", 45.), &[]);
}

#[test]
fn measured_file() {
    let source = model_file("measure.fcad");
    let machine = fs::read(models().join("ladder/given/machine.stl")).unwrap();
    let files: Files<'_> = &[("ladder/given/machine.stl", &machine)];
    let Capture::Partial(partial) = captured(&source, files).unwrap() else {
        panic!("a file is no recipe");
    };
    let (switches, others): (Vec<_>, Vec<_>) = partial
        .omissions()
        .iter()
        .cloned()
        .partition(|own| own.why.contains("list_faces = false"));
    // the program prints more with the switch on, and the model holds one of the two
    assert_eq!(switches.len(), 1, "{switches:#?}");
    only_the_import_is_lost(&others);
    let model = partial.into_partial_model();
    let rebuilt = model.rebuild().unwrap();
    verify(&rebuilt, &built(&source, files, &[]));
    let body = rebuilt.parts()[0].single_body().unwrap();
    let step = body.history.step();
    assert!(matches!(
        step,
        Step::Fixed {
            why: FixedReason::Imported,
            ..
        }
    ));
}
