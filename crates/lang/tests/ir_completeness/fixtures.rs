//! A gap must fail for its recorded reason until it earns an edit and replay test
use feruscad::{
    Assembly, FileUnit, Mate, MeshFile, Move, Part, Plane, Point3, Seat, Solid, mm, write_stl_text,
};
use feruscad_files::parametric::{
    Depth, FirstFeature, FirstWork, IntentKind, ModelError, ModelParts, Origin, ParametricModel,
    PlannedMateRule, PlannedPart, Rebuilt, Status, Work,
};
use feruscad_files::{FixedReason, Step};
use feruscad_lang::{
    parametric::{Capture, Error, lower, lower_part},
    source::Source,
};

use super::{Replay, check_edit, compare, edit, evaluate, key, replay, same_placement, selected};
use feruscad_kernel::FaceName;

fn strict(source: &Source, name: &str) -> Rebuilt {
    let design = evaluate(source, &[]);
    let model = lower_part(source, key("model"), key(name))
        .unwrap()
        .into_complete()
        .unwrap();
    let part = selected(&design, name);
    let Replay::Editable(rebuilt) = replay(&model, std::slice::from_ref(part)) else {
        panic!("{name} was frozen")
    };
    rebuilt
}

pub(super) fn plate() -> Source {
    let source = Source::new(
        "crates/project/tests/fixtures/plate.fcad",
        include_str!("../../../project/tests/fixtures/plate.fcad"),
    );
    let initial = strict(&source, "plate");
    super::verify_edits(&source, &initial);
    let plate = &initial.model().parts()[0];
    assert!(
        matches!(&plate.first.work, FirstWork::Pad { sketch, .. } if sketch.offset().is_none())
    );
    assert_eq!(plate.then.len(), 3);
    assert!(matches!(plate.then[0].work, Work::Round { .. }));
    assert!(matches!(
        plate.then[1].work,
        Work::Pocket {
            depth: Depth::Through,
            ..
        }
    ));
    assert!(matches!(
        plate.then[2].work,
        Work::Pocket {
            depth: Depth::Blind(_),
            ..
        }
    ));
    let wide = check_edit(&source, &initial, "width", mm(72.).into());
    assert_eq!(
        wide.model().parameters().value(&key("half")).unwrap().value,
        36.
    );
    let thick = check_edit(&source, &initial, "thick", mm(12.).into());
    assert_eq!(thick.parts()[0].solid.bounds().high.z, 12.);
    // the interpreter rejects this size at the guard, before it builds a solid
    let failed = edit(&initial, &key("corner"), mm(4.).into());
    let failures: Vec<_> = failed.model().open_requirements().collect();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0.reason, "corner clearance");
    assert!(matches!(failures[0].1, Status::Failed { .. }));
    let restored = check_edit(&source, &failed, "corner", mm(3.).into());
    assert_eq!(restored.model().open_requirements().count(), 0);
    source
}

pub(super) fn bevel() -> Source {
    let source = Source::new(
        "edge.fcad",
        r#"//! Beveled block
/// Bevel width
input bevel: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let stock = box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm,10mm,3mm))?.named("stock")?
    let edge = stock.named_edges("stock".side(1, of: 4), "stock".side(2, of: 4))?
    design(parts: [part("block", stock.chamfer(edge, size: bevel)?)?])
}"#,
    );
    let first = strict(&source, "block");
    let block = &first.model().parts()[0];
    assert!(matches!(&block.first.work, FirstWork::Pad {sketch,..} if sketch.offset().is_none()));
    assert!(
        matches!(&block.then[0].work, Work::Chamfer {size,..} if size.parameters().contains("bevel"))
    );
    let changed = check_edit(&source, &first, "bevel", mm(2.).into());
    assert!(changed.parts()[0].solid.volume() < first.parts()[0].solid.volume());
    source
}

fn pin_with(sibling: &str) -> Source {
    Source::new(
        "pin.fcad",
        format!(
            r#"//! Pin
/// Height above ground
input lift: Length = 0mm in 0mm..=4mm
fn build() -> Result<Design> {{
    let pin = cylinder(radius: 2.5mm, height: 16mm, at: (0mm, -60mm, lift))?
    design(parts: [{sibling}part("pin", pin)?])
}}"#
        ),
    )
}

#[test]
fn a_live_zero_offset_moves_even_when_a_sibling_cannot_be_captured() {
    let source = pin_with(r#"part("other", sphere(radius: 2mm, center: (15mm, 0mm, 0mm))?)?, "#);
    assert!(matches!(
        lower_part(&source, key("model"), key("other")),
        Err(Error::Model(ModelError::Empty, _))
    ));
    check_lift(&source);
}

pub(super) fn pin() -> Source {
    let source = pin_with("");
    check_lift(&source);
    source
}

fn check_lift(source: &Source) {
    let original = strict(source, "pin");
    let FirstWork::Pad { sketch, .. } = &original.model().parts()[0].first.work else {
        panic!("pin lost its pad")
    };
    assert!(sketch.offset().unwrap().parameters().contains("lift"));
    let raised = check_edit(source, &original, "lift", mm(3.).into());
    assert_eq!(raised.parts()[0].solid.bounds().low.z, 3.);
    let restored = check_edit(source, &raised, "lift", mm(0.).into());
    assert_eq!(restored.parts()[0].solid.bounds().low.z, 0.);
}

#[test]
fn the_track_height_does_not_move_the_pin() {
    let source = Source::new(
        "models/ladder/marble-track.fcad",
        include_str!("../../../../models/ladder/marble-track.fcad"),
    );
    let pin = strict(&source, "pin");
    assert!(pin.model().parameters().formulas().is_empty());
    assert!(
        matches!(&pin.model().parts()[0].first.work, FirstWork::Pad {sketch,..} if sketch.offset().is_none())
    );
    let changed = evaluate(&source, &[("high".into(), "65mm".into())]);
    compare(&pin, selected(&changed, "pin"));
    let bounds = pin.parts()[0].solid.bounds();
    assert_eq!((bounds.low.z, bounds.high.z), (0., 16.));
}

#[test]
fn an_import_rebuilds_without_earning_editable_credit() {
    let stock = Solid::block(mm(2.), mm(3.), mm(4.), Point3::ORIGIN).unwrap();
    let text = write_stl_text(&[stock], "stock").unwrap();
    let imported = MeshFile::stl(text.as_bytes(), FileUnit::Millimeter)
        .unwrap()
        .solid()
        .unwrap();
    let Step::Fixed {
        solid,
        why: FixedReason::Imported,
    } = imported.history().step()
    else {
        panic!("expected imported stock")
    };
    let definition = PlannedPart {
        name: key("stock"),
        first: FirstFeature {
            name: key("base"),
            work: FirstWork::Imported(solid.clone()),
        },
        then: vec![],
    };
    let model = ParametricModel::new(
        key("reference"),
        ModelParts {
            parts: vec![definition],
            ..Default::default()
        },
    )
    .unwrap();
    let expected = Part::new("stock", &imported).unwrap();
    let Replay::FixedOnly(built) = replay(&model, &[expected]) else {
        panic!("import counted as editable")
    };
    assert_eq!(built.model().parts()[0].first.origin(), Origin::Imported);
    assert!(matches!(
        built.model().parts()[0].first.work,
        FirstWork::Imported(_)
    ));
    assert!((built.parts()[0].solid.volume() - 24.).abs() < 1e-5);
}

enum Gap {
    NoPart(IntentKind),
    Partial(IntentKind),
}

fn gap(rank: u8, source: &Source, expected: Gap, fragment: &str) {
    // a parse error, an invalid solid or a misspelled selection cannot satisfy a debt test
    let design = evaluate(source, &[]);
    selected(&design, "sample");
    let result = lower_part(source, key("model"), key("sample"));
    let (kind, losses) = match (expected, result) {
        (Gap::NoPart(kind), Err(Error::Model(ModelError::Empty, notes))) => (kind, notes),
        (Gap::Partial(kind), Ok(Capture::Partial(partial))) => (kind, partial.omissions().to_vec()),
        (_, Ok(Capture::Complete(_))) => {
            panic!("rank {rank}: promote {fragment} to an edit and replay fixture")
        }
        (_, other) => panic!("rank {rank}: unexpected capture for {fragment}: {other:?}"),
    };
    assert!(
        losses
            .iter()
            .any(|note| note.what == kind && note.outcome.is_loss() && note.why.contains(fragment)),
        "rank {rank}: expected {kind:?} at {fragment}, got {losses:?}"
    );
}

fn shape_gap(rank: u8, fragment: &str, expression: &str) {
    let source = Source::new(
        "shape.fcad",
        format!(
            r#"//! Shape
fn build() -> Result<Design> {{
    let result = {expression}
    design(parts: [part("sample", result)?])
}}"#
        ),
    );
    gap(rank, &source, Gap::NoPart(IntentKind::Sketches), fragment);
}

const STOCK: &str = "rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?";

#[test]
fn named_bodies_need_independent_construction() {
    gap(
        2,
        &Source::new(
            "bodies.fcad",
            r#"//! Two pieces
fn build() -> Result<Design> {
    let left = body("left", cylinder(radius: 2mm, height: 5mm, at: (-2mm,0mm,0mm))?)?
    let right = body("right", cylinder(radius: 2mm, height: 5mm, at: (2mm,0mm,0mm))?)?
    design(parts: [part_of_bodies("sample", [left, right])?])
}"#,
        ),
        Gap::NoPart(IntentKind::Features),
        "part_of_bodies",
    );
}

#[test]
fn raised_stock_needs_a_top_support_for_the_drill() {
    // a nonzero base alone already replays. A drill on that stock still loses its support
    shape_gap(
        2,
        ".drill(",
        "box(width: 30mm, depth: 20mm, height: 6mm, center: (0mm,0mm,5mm))?.drill(at: (0mm,0mm,8mm), way: -Z, radius: 2mm)?",
    );
}

#[test]
fn intersection_and_free_tools_need_their_own_operands() {
    // common is the language spelling of solid intersection
    shape_gap(
        2,
        ".common(",
        &format!("{STOCK}.common(cylinder(radius: 12mm, height: 10mm, at: (0mm,0mm,-2mm))?)?"),
    );
    shape_gap(
        2,
        ".cut(",
        &format!(
            "{STOCK}.cut(cylinder(radius: 4mm, height: 8mm, at: (0mm,0mm,-1mm))?.cut(cylinder(radius: 2mm, height: 10mm, at: (0mm,0mm,-2mm))?)?)?"
        ),
    );
}

#[test]
fn frames_and_mirrors_need_live_transforms() {
    shape_gap(3, ".moved(", &format!("{STOCK}.moved((1mm,2mm,3mm))?"));
    shape_gap(
        3,
        "mirror(",
        &format!("{STOCK}.moved(mirror(through: GROUND))?"),
    );
    shape_gap(
        3,
        "on: FRONT",
        "circle(radius: 4mm)?.extrude(8mm, on: FRONT)?",
    );
}

#[test]
fn pattern_needs_a_seed_and_count() {
    gap(
        4,
        &Source::new(
            "pattern.fcad",
            r#"//! Row of bores
fn build() -> Result<Design> {
    let stock = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    let tools = for x in [-5mm, 5mm] { cylinder(radius: 2mm, height: 8mm, at: (x,0mm,-1mm))? }
    design(parts: [part("sample", stock.cut_all(tools)?)?])
}"#,
        ),
        Gap::NoPart(IntentKind::Features),
        "for x in",
    );
}

#[test]
fn helper_needs_a_scope() {
    gap(
        5,
        &Source::new(
            "helper.fcad",
            r#"//! Local radius
fn pin(r: Length) -> Result<Solid> {
    cylinder(radius: r, height: 8mm, at: (0mm,0mm,0mm))
}
fn build() -> Result<Design> {
    design(parts: [part("sample", pin(3mm)?)?])
}"#,
        ),
        Gap::NoPart(IntentKind::Sketches),
        "pin(3mm)",
    );
}

#[test]
fn counts_text_and_printer_inputs_need_live_drivers() {
    for (name, input, radius) in [
        ("teeth", "Int = 10 in 8..=12", "teeth * 1mm"),
        (
            "label",
            r#"Text = "AB" in 1..=8"#,
            "label.chars().len() * 1mm",
        ),
        ("fit", "Fit = .Sliding", "printer.gap(fit) + 2mm"),
    ] {
        let source = Source::new(
            "input.fcad",
            format!(
                r#"//! Typed input
/// Driver
input {name}: {input}
fn build() -> Result<Design> {{
    design(parts: [part("sample", circle(radius: {radius})?.extrude(5mm)?)?])
}}"#
            ),
        );
        gap(6, &source, Gap::NoPart(IntentKind::Equations), name);
    }
    shape_gap(
        6,
        "printer.hole",
        "circle(radius: printer.hole(4mm))?.extrude(5mm)?",
    );
}

#[test]
fn manufacturing_settings_are_missing_from_the_plan() {
    for setting in ["supports: .Everywhere", "brim: .Off", "relief: .ByPrinter"] {
        let source = Source::new(
            "settings.fcad",
            format!(
                r#"//! Print settings
fn build() -> Result<Design> {{
    design(parts: [part("sample", circle(radius: 5mm)?.extrude(6mm)?, {setting})?])
}}"#
            ),
        );
        gap(7, &source, Gap::Partial(IntentKind::Requirements), setting);
    }
}

#[test]
fn fits_and_motion_must_retain_both_part_references() {
    for (argument, fragment) in [
        ("fits: [a.clearance(b, gap: 1mm)?]", "clearance("),
        (
            "requirements: [a.slide_clearance(b, along: Z, from: 0mm, to: 2mm, gap: 1mm)?]",
            "slide_clearance(",
        ),
    ] {
        gap(
            7,
            &Source::new(
                "motion.fcad",
                format!(
                    r#"//! Checked movement
fn build() -> Result<Design> {{
    let a = part("sample", circle(radius: 2mm)?.extrude(3mm)?)?
    let b = part("stop", circle(radius: 2mm, at: (10mm,0mm))?.extrude(3mm)?)?
    design(parts: [a,b], {argument})
}}"#
                ),
            ),
            Gap::Partial(IntentKind::Requirements),
            fragment,
        );
    }
}

fn pair() -> Source {
    Source::new(
        "mate.fcad",
        r#"//! Held plate
/// Running clearance
input space: Length = 1mm in 0.5mm..=4mm
fn build() -> Result<Design> {
    let base = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?.named("base")?
    let cover = rectangle(width: 30mm, height: 20mm)?.extrude(2mm)?.named("cover")?
    let plate = part("sample", base)?
    let lid = part("lid", cover)?
    let top = base.named_face("base".end())?.seat(of: plate)?
    let bottom = cover.named_face("cover".start())?.seat(of: lid)?
    let rests = top.distance(bottom, gap: space)?
    let pair = assembly("gearbox", parts: [plate,lid])?.mated([rests], held: [plate])?
    design(parts: pair.parts()?)
}"#,
    )
}

#[test]
fn selecting_one_part_must_disclose_its_mate() {
    gap(7, &pair(), Gap::Partial(IntentKind::Mates), "[rests]");
}

pub(super) fn mated() -> Source {
    let source = pair();
    let design = evaluate(&source, &[]);
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    // rank 7 still loses the authored assembly name despite capturing the mate
    assert_eq!(model.name(), &key("model"));
    assert!(
        model
            .affected_by(&key("space"))
            .unwrap()
            .mates
            .contains("mate_1")
    );
    let Replay::Editable(original) = replay(&model, design.parts()) else {
        panic!("the assembly was frozen")
    };
    let changed = check_edit(&source, &original, "space", mm(2.).into());
    assert!(!same_placement(&changed, selected(&design, "lid")));
    // the evaluated design has flattened the constraint graph, so solve it independently
    let mut assembly = Assembly::group("gearbox").unwrap();
    for part in design.parts() {
        assembly = assembly
            .with(Assembly::of(&part.with_place(Move::NONE).unwrap()).unwrap())
            .unwrap();
    }
    for (plan, space) in [(&original, mm(1.)), (&changed, mm(2.))] {
        let [mate] = plan.model().mates() else {
            panic!("expected one mate")
        };
        assert_eq!(mate.stays.of, key("sample"));
        assert_eq!(mate.moves.of, key("lid"));
        assert_eq!(mate.stays.face, FaceName::feature("base").end());
        assert_eq!(mate.moves.face, FaceName::feature("cover").start());
        let PlannedMateRule::Distance(distance) = &mate.rule else {
            panic!("expected distance")
        };
        assert_eq!(
            plan.model().parameters().value_of(distance).unwrap(),
            space.into()
        );
        let top = Seat::plane("sample", Plane::level(mm(6.)).unwrap());
        let bottom = Seat::plane("lid", Plane::ground());
        let rule = Mate::distance(&top, &bottom, space).unwrap();
        let solved = assembly.mated(&["sample"], &[rule]).unwrap();
        assert_eq!(plan.model().occurrences().len(), 2);
        for occurrence in plan.model().occurrences() {
            assert_eq!(occurrence.is_held, occurrence.name == key("sample"));
            let placed = plan
                .placed()
                .iter()
                .find(|p| p.name == occurrence.name)
                .unwrap();
            assert_eq!(
                placed.freedom,
                solved.freedom_of(placed.name.as_str()).unwrap()
            );
        }
    }
    source
}

#[test]
fn paths_and_constrained_offsets_need_profile_dependencies() {
    shape_gap(
        8,
        ".arc(",
        "path(from: (0mm,0mm))?.arc(through: (5mm,-5mm), to: (10mm,0mm))?.line(to: (10mm,5mm))?.line(to: (0mm,5mm))?.close()?.extrude(3mm)?",
    );
    shape_gap(
        8,
        ".offset(",
        "sketch_polygon(near: [(0mm,0mm),(10mm,0mm),(10mm,10mm),(0mm,10mm)], rules: [pin_at(0,(0mm,0mm)), horizontal(0,1), vertical(1,2), horizontal(2,3), vertical(3,0), sketch_distance(0,1,10mm), sketch_distance(1,2,10mm)], outline: [0,1,2,3])?.offset(1mm)?.extrude(2mm)?",
    );
}

#[test]
fn gears_threads_and_hardware_need_mechanical_parameters() {
    shape_gap(
        9,
        "gear(",
        "gear(teeth: 18, module: 2mm, backlash: 0.15mm, thickness: 10mm, bore: 6mm)?.solid()",
    );
    shape_gap(
        9,
        "threaded_rod(",
        "threaded_rod(diameter: 8mm, pitch: 1.25mm, length: 10mm, clearance: 0.1mm)?",
    );
    shape_gap(9, "bolt(", "bolt(.M6, 16mm)?.solid()?");
}

#[test]
fn sections_guides_and_shells_need_typed_replay() {
    shape_gap(
        10,
        ".revolve(",
        "rectangle(width: 2mm, height: 6mm, at: (5mm,3mm))?.revolve(around: Z, on: FRONT)?",
    );
    shape_gap(
        10,
        "loft(",
        "loft([section(circle(radius: 4mm)?, on: GROUND), section(circle(radius: 2mm)?, on: plane(at: (0mm,0mm,6mm), facing: Z)?)])?",
    );
    shape_gap(
        10,
        ".sweep(",
        "circle(radius: 2mm)?.sweep(wire([(0mm,0mm,0mm),(0mm,0mm,8mm)])?)?",
    );
    shape_gap(
        10,
        ".shell(",
        &format!("{STOCK}.shell(open: faces().flat().facing(Z), wall: 1mm)?"),
    );
}

#[test]
fn off_axis_and_countersunk_drills_need_more_than_a_pocket() {
    shape_gap(
        11,
        "way: -X",
        &format!("{STOCK}.drill(at: (15mm,0mm,3mm), way: -X, radius: 1mm)?"),
    );
    shape_gap(
        11,
        ".Countersink",
        &format!(
            "{STOCK}.drill(at: (0mm,0mm,6mm), way: -Z, radius: 1mm, head: .Countersink(2mm, 90deg))?"
        ),
    );
}

pub(super) fn square() -> Source {
    let source = Source::new(
        "square.fcad",
        r#"//! Constrained square
/// Side length
input run: Length = 10mm in 8mm..=15mm
fn build() -> Result<Design> {
    let profile = sketch_polygon(
        near: [(0mm,0mm),(10mm,0mm),(10mm,10mm),(0mm,10mm),(5mm,5mm),(0mm,0mm)],
        rules: [pin_at(0,(0mm,0mm)), horizontal(0,1), vertical(1,2), parallel(0,1,3,2),
            perpendicular(0,1,0,3), equal_length(0,1,1,2), sketch_distance(0,1,run),
            symmetric(0,2,4), tangent(0,1,2), coincident(0,5), sketch_angle(0,1,1,2,90deg)],
        outline: [0,1,2,3])?
    design(parts: [part("square",profile.extrude(2mm)?)?])
}"#,
    );
    let initial = strict(&source, "square");
    let edited = check_edit(&source, &initial, "run", mm(12.).into());
    let sketch = &edited.parts()[0].sketches[0];
    assert!((sketch.places[4].1.x - 6.).abs() < 1e-5);
    assert!((edited.parts()[0].solid.bounds().high.y - 12.).abs() < 1e-5);
    source
}

pub(super) fn washer() -> Source {
    let source = Source::new(
        "washer.fcad",
        r#"//! Ring
/// Outer radius
input radius: Length = 12mm in 5mm..=20mm
fn build() -> Result<Design> {
    let outline = circle(radius)?
    let hole = circle(radius: radius / 4)?
    let ring = outline.with_holes([hole])?.extrude(2mm)?
    let washer = part("washer",ring)?
    design(parts: [washer], requirements: [washer.fits_in((30mm,30mm,3mm))?])
}"#,
    );
    let initial = strict(&source, "washer");
    check_edit(&source, &initial, "radius", mm(14.).into());
    let failed = edit(&initial, &key("radius"), mm(16.).into());
    assert_eq!(failed.model().open_requirements().count(), 2);
    source
}

#[test]
fn stl_import_still_lacks_a_fixed_seed() {
    let source = Source::new(
        "models/ladder/import.fcad",
        r#"//! Fixed mesh
/// Imported body
input machine: File = "given/machine.stl"
fn build() -> Result<Design> {
    let given = machine.read_stl(unit: .Millimeter)?.solid()?
    design(parts: [part("sample", given)?])
}"#,
    );
    gap(2, &source, Gap::NoPart(IntentKind::Sketches), "read_stl(");
}

fn holes(first: i32, second: i32) -> Source {
    Source::new(
        "holes.fcad",
        format!(
            r#"//! Two drilled holes
fn build() -> Result<Design> {{
    let stock = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    let bored = stock.drill(at: ({first}mm,0mm,6mm), way: -Z, radius: 2mm)?
    let result = bored.drill(at: ({second}mm,0mm,6mm), way: -Z, radius: 2mm)?
    design(parts: [part("block", result)?])
}}"#
        ),
    )
}

#[test]
#[should_panic(expected = "block: solid mismatch")]
fn a_shifted_hole_fails_comparison() {
    let plan = strict(&holes(-5, 5), "block");
    compare(&plan, selected(&evaluate(&holes(-4, 5), &[]), "block"));
}

#[test]
#[should_panic(expected = "block: solid mismatch")]
fn symmetric_hole_moves_fail_even_with_unchanged_centroid() {
    let plan = strict(&holes(-5, 5), "block");
    compare(&plan, selected(&evaluate(&holes(-4, 4), &[]), "block"));
}

#[test]
fn repeated_failures_on_one_line_get_distinct_spans() {
    let expression = "sphere(radius: 2mm, center: (0mm,0mm,0mm))?";
    let source = Source::new(
        "repeat.fcad",
        format!(
            r#"//! Two missing parts
fn build() -> Result<Design> {{
    design(parts: [part("first", {expression})?, part("second", {expression})?])
}}"#
        ),
    );
    let design = evaluate(&source, &[]);
    let super::Fidelity::CaptureFailed(ModelError::Empty, losses) =
        super::measure(&source, design.parts(), lower(&source, key("model")))
    else {
        panic!("expected two missing spheres")
    };
    let spans: Vec<_> = losses
        .iter()
        .filter(|loss| loss.kind == IntentKind::Sketches)
        .map(|loss| loss.span)
        .collect();
    assert_eq!(spans.len(), 2);
    assert!(spans[0].end <= spans[1].start);
    for span in spans {
        assert!(source.slice(span).starts_with("sphere("));
    }
}
