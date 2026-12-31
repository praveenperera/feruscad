//! A gap must fail for its recorded reason until it earns an edit and replay test
use std::collections::BTreeMap;

use feruscad::{
    Angle, Assembly, FileUnit, Mate, MeshFile, Move, Part, Plane, Point3, Seat, Solid, mm,
    write_stl_text,
};
use feruscad_files::parametric::{
    Boolean, Check, Depth, FirstFeature, FirstWork, Formula, IntentKind, ModelError, ModelParts,
    Operand, Origin, ParametricModel, PlannedDirection, PlannedDrillHead, PlannedLoop,
    PlannedMateRule, PlannedPart, PlannedRule, Rebuilt, Status, Work,
};
use feruscad_files::{FixedReason, Step};
use feruscad_lang::{
    calls,
    parametric::{Capture, Error, lower, lower_part},
    source::Source,
};

use super::{Replay, check_edit, compare, edit, evaluate, key, replay, same_placement, selected};
use feruscad_kernel::{FaceName, Placement, v3};

pub(super) fn strict(source: &Source, name: &str) -> Rebuilt {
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

pub(super) fn features(text: &str, driver: &str, value: f64) -> Source {
    let source = Source::new("features.fcad", text);
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    let design = evaluate(&source, &[]);
    let Replay::Editable(initial) = replay(&model, design.parts()) else {
        panic!("expected editable features")
    };
    check_edit(&source, &initial, driver, mm(value).into());
    source
}

pub(super) fn plate() -> Source {
    let source = Source::new(
        "crates/project/tests/fixtures/plate.fcad",
        include_str!("../../../project/tests/fixtures/plate.fcad"),
    );
    let initial = strict(&source, "plate");
    super::verify_edits(&source, &initial);
    let plate = initial.model().parts()[0].single_body().unwrap();
    assert!(matches!(&plate.first.work, FirstWork::Pad { on, .. } if on.offset().is_none()));
    assert_eq!(plate.then.len(), 3);
    assert!(matches!(plate.then[0].work, Work::Round { .. }));
    assert!(matches!(
        plate.then[1].work,
        Work::Pocket {
            depth: Depth::Drill {
                depth: None,
                head: PlannedDrillHead::Plain,
            },
            ..
        }
    ));
    assert!(matches!(
        plate.then[2].work,
        Work::Pocket {
            depth: Depth::Drill {
                depth: Some(_),
                head: PlannedDrillHead::Plain,
            },
            ..
        }
    ));
    let wide = check_edit(&source, &initial, "width", mm(72.).into());
    assert_eq!(
        wide.model().parameters().value(&key("half")).unwrap().value,
        36.
    );
    let thick = check_edit(&source, &initial, "thick", mm(12.).into());
    assert_eq!(
        thick.parts()[0]
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .high
            .z,
        12.
    );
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

pub(super) fn bore() -> Source {
    let source = Source::new(
        "holes.fcad",
        r#"//! Independently sized holes
/// Stock width
input width: Length = 60mm in 50mm..=70mm
/// Stock depth
input depth: Length = 40mm in 35mm..=45mm
/// Stock height
input thick: Length = 10mm in 8mm..=12mm
/// Horizontal center
input cx: Length = 0mm in -3mm..=3mm
/// Vertical center
input cy: Length = 0mm in -3mm..=3mm
/// Through hole radius
input bore: Length = 3mm in 2mm..=4mm
/// Blind hole radius
input recess: Length = 2mm in 1mm..=3mm
/// Blind hole depth
input plunge: Length = 4mm in 2mm..=6mm
/// Horizontal distance
input dx: Length = 10mm in 8mm..=12mm
/// Vertical distance
input dy: Length = 3mm in 1mm..=5mm
fn build() -> Result<Design> {
    let stock = rectangle(width, height: depth, at: (cx,cy))?.extrude(thick)?
    let drilled = stock.drill(at: (dx,dy,thick), way: -Z, radius: bore)?
    let result = drilled.drill(at: (-dx,-dy,thick), way: -Z, radius: recess, depth: plunge)?
    design(parts: [part("block",result)?])
}"#,
    );
    let initial = strict(&source, "block");
    super::verify_edits(&source, &initial);
    source
}

#[test]
fn a_constant_zero_offset_is_elided() {
    let source = Source::new(
        "zero.fcad",
        r#"//! Grounded block
fn build() -> Result<Design> {
    let solid = box(width: 30mm, depth: 20mm, height: 6mm, center: (15mm,10mm,3mm))?
    design(parts: [part("block",solid)?])
}"#,
    );
    let plan = strict(&source, "block");
    let body = plan.model().parts()[0].single_body().unwrap();
    assert!(matches!(&body.first.work, FirstWork::Pad { on, .. } if on.offset().is_none()));
}

pub(super) fn bevel() -> Source {
    let source = Source::new(
        "edge.fcad",
        r#"//! Beveled block
/// Bevel width
input bevel: Length = 1mm in 0.5mm..=2mm
/// Stock width
input width: Length = 30mm in 25mm..=35mm
/// Stock depth
input depth: Length = 20mm in 15mm..=25mm
/// Stock height
input height: Length = 6mm in 5mm..=8mm
/// Stock center along X
input cx: Length = 15mm in 14mm..=16mm
/// Stock center along Y
input cy: Length = 10mm in 9mm..=11mm
/// Stock center along Z
input cz: Length = 3mm in 2mm..=4mm
fn build() -> Result<Design> {
    let stock = box(width, depth, height, center: (cx,cy,cz))?.named("stock")?
    let edge = stock.named_edges("stock".side(1, of: 4), "stock".side(2, of: 4))?
    design(parts: [part("block", stock.chamfer(edge, size: bevel)?)?])
}"#,
    );
    let first = strict(&source, "block");
    let block = first.model().parts()[0].single_body().unwrap();
    assert!(matches!(&block.first.work, FirstWork::Pad { on, .. } if on.offset().is_some()));
    super::verify_edits(&source, &first);
    assert!(
        matches!(&block.then[0].work, Work::Chamfer {size,..} if size.parameters().contains("bevel"))
    );
    let changed = check_edit(&source, &first, "bevel", mm(2.).into());
    assert!(
        changed.parts()[0].single_body().unwrap().solid.volume()
            < first.parts()[0].single_body().unwrap().solid.volume()
    );
    source
}

fn pin_with(sibling: &str) -> Source {
    Source::new(
        "pin.fcad",
        format!(
            r#"//! Pin
/// Height above ground
input lift: Length = 0mm in 0mm..=4mm
/// Pin radius
input radius: Length = 2.5mm in 1mm..=4mm
/// Pin length
input height: Length = 16mm in 10mm..=20mm
/// Position along X
input cx: Length = 0mm in -4mm..=4mm
/// Position along Y
input cy: Length = 60mm in 55mm..=65mm
fn build() -> Result<Design> {{
    let pin = cylinder(radius, height, at: (cx, -cy, lift))?
    design(parts: [{sibling}part("pin", pin)?])
}}"#
        ),
    )
}

#[test]
fn a_live_zero_offset_moves_even_when_a_sibling_cannot_be_captured() {
    let source = pin_with(r#"part("other", bolt(.M6, 16mm)?.solid()?)?, "#);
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
    super::verify_edits(source, &original);
    let FirstWork::Pad { on, .. } = &original.model().parts()[0]
        .single_body()
        .unwrap()
        .first
        .work
    else {
        panic!("pin lost its pad")
    };
    assert!(on.offset().unwrap().parameters().contains("lift"));
    let raised = check_edit(source, &original, "lift", mm(3.).into());
    assert_eq!(
        raised.parts()[0]
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .low
            .z,
        3.
    );
    let restored = check_edit(source, &raised, "lift", mm(0.).into());
    assert_eq!(
        restored.parts()[0]
            .single_body()
            .unwrap()
            .solid
            .bounds()
            .low
            .z,
        0.
    );
}

#[test]
fn the_track_height_does_not_move_the_pin() {
    let source = Source::new(
        "models/ladder/marble-track.fcad",
        include_str!("../../../../models/ladder/marble-track.fcad"),
    );
    let pin = strict(&source, "pin");
    assert!(pin.model().parameters().formulas().is_empty());
    let pin_body = pin.model().parts()[0].single_body().unwrap();
    assert!(matches!(&pin_body.first.work, FirstWork::Pad { on, .. } if on.offset().is_none()));
    let changed = evaluate(&source, &[("high".into(), "65mm".into())]);
    compare(&pin, selected(&changed, "pin"));
    let bounds = pin.parts()[0].single_body().unwrap().solid.bounds();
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
    let definition = PlannedPart::single(
        key("stock"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Imported(solid.clone()),
        },
        vec![],
    );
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
    let body = built.model().parts()[0].single_body().unwrap();
    assert_eq!(body.first.origin(), Origin::Imported);
    assert!(matches!(body.first.work, FirstWork::Imported(_)));
    assert!((built.parts()[0].single_body().unwrap().solid.volume() - 24.).abs() < 1e-5);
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
fn named_bodies_preserve_independent_construction_through_edits() {
    let source = Source::new(
        "bodies.fcad",
        r#"//! Two pieces
/// Left cylinder radius
input left_r: Length = 2mm in 1.5mm..=3mm
/// Right cylinder height
input right_h: Length = 5mm in 4mm..=8mm
fn build() -> Result<Design> {
    let left = body("left", cylinder(radius: left_r, height: 5mm, at: (-4mm,0mm,0mm))?)?
    let right = body("right", cylinder(radius: 2mm, height: right_h, at: (4mm,0mm,0mm))?)?
    design(parts: [part_of_bodies("sample", [left, right])?])
}"#,
    );
    let initial = strict(&source, "sample");
    assert_eq!(initial.model().parts()[0].body_count(), 2);
    super::verify_edits(&source, &initial);
}

#[test]
fn raised_stock_through_drill() {
    features(
        r#"//! Through hole
/// Hole radius
input r: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let result = box(width: 30mm, depth: 20mm, height: 6mm, center: (0mm,0mm,5mm))?.drill(at: (0mm,0mm,8mm), way: -Z, radius: r)?
    design(parts: [part("sample",result)?])
}"#,
        "r",
        2.,
    );
}

#[test]
fn boolean_tools_preserve_independent_operands_through_edits() {
    let common = Source::new(
        "common.fcad",
        r#"//! Intersected stock
/// Cylinder radius
input cut_r: Length = 12mm in 8mm..=14mm
/// Stock width
input width: Length = 30mm in 24mm..=36mm
fn build() -> Result<Design> {
    let stock = rectangle(width, height: 20mm)?.extrude(6mm)?
    let tool = cylinder(radius: cut_r, height: 10mm, at: (0mm, 0mm, -2mm))?
    design(parts: [part("sample", stock.common(tool)?)?])
}"#,
    );
    let initial = strict(&common, "sample");
    assert!(matches!(
        initial.model().parts()[0].single_body().unwrap().then[0].work,
        Work::Boolean {
            op: Boolean::Common,
            ..
        }
    ));
    super::verify_edits(&common, &initial);

    let compound = Source::new(
        "compound-cut.fcad",
        r#"//! Compound Boolean tool
/// Outer tool radius
input outer: Length = 5mm in 4mm..=7mm
/// Inner tool radius
input inner: Length = 2mm in 1mm..=3mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    let ring = cylinder(radius: outer, height: 8mm, at: (0mm, 0mm, -1mm))?
        .cut(cylinder(radius: inner, height: 10mm, at: (0mm, 0mm, -2mm))?)?
    design(parts: [part("sample", stock.cut(ring)?)?])
}"#,
    );
    let initial = strict(&compound, "sample");
    assert!(matches!(
        initial.model().parts()[0].single_body().unwrap().then[0].work,
        Work::Boolean {
            op: Boolean::Cut,
            tool: Operand::Construction(_),
        }
    ));
    super::verify_edits(&compound, &initial);
}

#[test]
fn datum_plane_extrusions_preserve_frames_through_edits() {
    let source = Source::new(
        "front-extrude.fcad",
        r#"//! Extrusion on shifted FRONT plane
/// Pin radius
input r: Length = 4mm in 2mm..=6mm
/// Extrusion length
input len: Length = 8mm in 5mm..=12mm
/// Plane offset along Y
input y_off: Length = 3mm in 0mm..=8mm
fn build() -> Result<Design> {
    let pin = circle(radius: r)?.extrude(len, on: FRONT.moved((0mm, y_off, 0mm))?)?
    design(parts: [part("sample", pin)?])
}"#,
    );
    let initial = strict(&source, "sample");
    super::verify_edits(&source, &initial);
}

#[test]
fn composed_mirrors_still_need_live_transforms() {
    shape_gap(
        3,
        "mirror(",
        &format!("{STOCK}.moved(mirror(through: GROUND).then(turn(20deg, around: X)))?"),
    );
}

pub(super) fn moving_plate() -> Source {
    let source = Source::new(
        "moving.fcad",
        r#"//! Drilled plate
/// Pin height
input rise: Length = 5mm in 4mm..=8mm
/// Plate rotation
input spin: Angle = 20deg in 10deg..=40deg
fn build() -> Result<Design> {
    let w = sqrt(rise * rise) + 30mm
    let r = min(3mm, max(1mm, rise / 2))
    let pos = polar(radius: 1mm, angle: spin)
    let plate = rounded_rectangle(width: w, height: 20mm, radius: r, at: pos)?.extrude(3mm)?
    let left = cylinder(radius: 2mm, height: rise, at: (-10mm, 0mm, 2mm))?
    let right = cylinder(radius: 2mm, height: rise, at: (10mm, 0mm, 2mm))?
    let rod = cylinder_along(radius: 1mm, from: (0mm, -1mm, -1mm), to: (1mm, 0mm, rise))?
    let bore = cylinder(radius: 1mm, height: rise, at: (5mm, 0mm, -0.5mm))?
    let tools = [[rod]].flat().concat([bore])
    let drilled = join_all([plate,left])?.join_all([right])?.cut_all(tools)?
    let by = turn(spin, around: Z).then((rise * cos(spin), rise * sin(spin), rise * tan(spin)))
    design(parts: [part("sample", drilled.moved(by)?, print: turn(spin, around: X))?])
}"#,
    );
    let initial = strict(&source, "sample");
    assert_eq!(initial.parts()[0].single_body().unwrap().stage_count(), 6);
    super::verify_edits(&source, &initial);
    source
}

#[test]
fn fixed_rows_expand_and_bounded_rows_lift_without_guards() {
    let source = Source::new(
        "pattern.fcad",
        r#"//! Row of bores
/// Center spacing
input apart: Length = 10mm in 8mm..=16mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    let points: List<(Length, Int)> = [(-apart / 2, -1), (0mm, 0), (apart / 2, 1)]
    let tools = for (x, i) in points if i.abs() == 1 {
        cylinder(radius: 2mm, height: 8mm, at: (x,0mm,-1mm))?
    }
    design(parts: [part("sample", stock.cut_all(tools)?)?])
}"#,
    );
    let built = strict(&source, "sample");
    assert_eq!(built.parts()[0].single_body().unwrap().stage_count(), 3);
    check_edit(&source, &built, "apart", mm(14.).into());
    for series in ["0..cols", "0..=2 if i < cols"] {
        let source = Source::new(
            "dynamic.fcad",
            format!(
                r#"//! Dynamic row
/// Number of holes
input cols: Int = 2 in 1..=3
fn build() -> Result<Design> {{
    let tools = for i in {series} {{ cylinder(radius: 1mm, height: 8mm, at: (4mm * i,0mm,-1mm))? }}
    design(parts: [part("sample", {STOCK}.cut_all(tools)?)?])
}}"#
            ),
        );
        if series == "0..cols" {
            let plan = strict(&source, "sample");
            assert!(matches!(
                plan.model().parts()[0].single_body().unwrap().then[0].work,
                Work::Pattern(_)
            ));
            check_edit(&source, &plan, "cols", feruscad_units::Quantity::number(3.));
        } else {
            gap(4, &source, Gap::NoPart(IntentKind::Features), "for i in");
        }
    }
}

#[test]
fn expansion_limits_and_discarded_helper_work_are_visible() {
    let source = Source::new(
        "large.fcad",
        format!(
            r#"//! Bounded expansion
fn build() -> Result<Design> {{
    let tools = for i in 0..2049 if i == 1 {{ cylinder(radius: 2mm, height: 8mm, at: (0mm,0mm,-1mm))? }}
    design(parts: [part("sample", {STOCK}.cut_all(tools)?)?])
}}"#
        ),
    );
    gap(4, &source, Gap::NoPart(IntentKind::Features), "for i in");
    let source = Source::new(
        "discarded.fcad",
        r#"//! Discarded tool
fn slab() -> Result<Solid> {
    let _ = circle(radius: 1mm)?
    rectangle(width: 30mm, height: 20mm)?.extrude(6mm)
}
fn build() -> Result<Design> {
    let stock=slab()?
    design(parts: [part("sample", stock)?])
}"#,
    );
    gap(
        4,
        &source,
        Gap::Partial(IntentKind::Features),
        "circle(radius:",
    );
}

#[test]
fn helper_arguments_and_local_shadowing_stay_live() {
    let source = Source::new(
        "helper.fcad",
        r#"//! Local radius
/// Cylinder radius
input r: Length = 3mm in 2mm..=4mm
/// Base level
input z: Length = 1mm in 0mm..=5mm
fn level() -> Result<Plane> { plane(at: (0mm,0mm,z), facing: Z) }
fn pin(height: Length, diameter: Length) -> Result<Solid> {
    let r = diameter / 2
    circle(radius: r)?.extrude(height, on: level()?)
}
fn build() -> Result<Design> {
    let first = pin(diameter: 2 * r, height: 8mm)?
    let other = pin(height: 6mm, diameter: 4mm)?.moved((12mm,0mm,0mm))?
    design(parts: [part("sample", first)?,part("other", other)?])
}"#,
    );
    let built = strict(&source, "sample");
    assert_eq!(built.model().parameters().formulas().len(), 2);
    super::verify_edits(&source, &built);
    let other = strict(&source, "other");
    assert!(other.model().parameters().value(&key("r")).is_err());
    check_edit(&source, &other, "z", mm(4.).into());
}

#[test]
fn signed_pads_keep_the_authored_caps_after_edits() {
    let source = Source::new(
        "negative.fcad",
        r#"//! Downward stock
/// Depth below the sketch
input drop: Length = 5mm in 2mm..=10mm
fn build() -> Result<Design> {
    let body = rectangle(width: 10mm, height: 6mm)?.extrude(-drop)?.named("slab")?
    design(parts: [part("sample",body)?])
}"#,
    );
    let built = strict(&source, "sample");
    let edited = check_edit(&source, &built, "drop", mm(9.).into());
    for (plan, h) in [(&built, 5.), (&edited, 9.)] {
        let solid = &plan.parts()[0].single_body().unwrap().solid;
        assert_eq!((solid.bounds().low.z, solid.bounds().high.z), (-h, 0.));
        assert!((solid.volume() - 60. * h).abs() < 1e-8);
        let topology = solid.topology().unwrap();
        let slab = FaceName::feature("slab");
        for (cap, z, sign) in [(slab.start(), 0., 1.), (slab.end(), -h, -1.)] {
            let face = topology.named_face(&cap).unwrap();
            let feruscad_kernel::Surface::Flat { through, outward } = face.surface() else {
                panic!("lost cap")
            };
            assert_eq!((through.z, outward.vector().z), (z, sign));
        }
    }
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
        if name == "teeth" {
            let plan = strict(&source, "sample");
            check_edit(&source, &plan, name, feruscad_units::Quantity::number(12.));
        } else if name == "fit" {
            let plan = strict(&source, "sample");
            let edited = plan
                .model()
                .with_choice(&key(name), "Loose")
                .unwrap()
                .rebuild()
                .unwrap();
            compare(
                &edited,
                selected(
                    &evaluate(&source, &[(name.into(), "Loose".into())]),
                    "sample",
                ),
            );
        } else {
            gap(6, &source, Gap::NoPart(IntentKind::Equations), name);
        }
    }
    features(include_str!("kernel_shapes.fcad"), "h", 9.);
}

#[test]
fn every_optional_part_argument_replays_or_discloses_its_loss() {
    use IntentKind::{Places, Requirements};
    let mut cases = BTreeMap::from([
        ("print", ("turn(180deg, around: X)", Requirements)),
        ("bed", (r#""stock".end()"#, Requirements)),
        ("place", ("(7mm,0mm,0mm)", Places)),
        ("plate", ("2", Requirements)),
        // a spot is only legal on a specified plate, so plate and spot are exercised together
        ("spot", ("(10mm,20mm), plate: 1", Requirements)),
        ("pieces", ("2", Requirements)),
        ("least_contact", ("12mm2", Requirements)),
        ("most_overhang", ("2mm2", Requirements)),
        ("most_reach", ("2mm", Requirements)),
        ("most_mid_air", ("2", Requirements)),
        ("least_width", ("1mm", Requirements)),
        ("walls", ("6", Requirements)),
        ("infill", ("40", Requirements)),
        ("supports", (".Everywhere", Requirements)),
        ("brim", (".Off", Requirements)),
        ("body_gap", (".Loose", Requirements)),
        ("relief", (".ByPrinter", Requirements)),
        (
            "filament",
            (
                r#"filament(slot: 1, name: "blue", color: rgb(10,20,30))?"#,
                Requirements,
            ),
        ),
    ]);
    let live = calls(None);
    let signature = live
        .iter()
        .find_map(|call| {
            call.signature
                .strip_prefix("part(name: Text, solid: Solid, ")?
                .strip_suffix(") -> Result<Part>")
        })
        .unwrap();
    for parameter in signature.split(", ") {
        let (name, ty) = parameter.split_once(": ").unwrap();
        assert!(
            ty.starts_with("Option<") && ty.ends_with('>'),
            "{parameter}"
        );
        let (value, expected) = cases
            .remove(name)
            .unwrap_or_else(|| panic!("missing part option test for {name}"));
        let setting = format!("{name}: {value}");
        let source = Source::new(
            "settings.fcad",
            format!(
                r#"//! Print settings
fn build() -> Result<Design> {{
    let stock = rectangle(width: 20mm, height: 10mm)?.extrude(6mm)?.named("stock")?
    design(parts: [part("sample", stock, {setting})?])
}}"#
            ),
        );
        let design = evaluate(&source, &[]);
        for result in [
            lower(&source, key("model")),
            lower_part(&source, key("model"), key("sample")),
        ] {
            if matches!(
                name,
                "plate"
                    | "spot"
                    | "least_contact"
                    | "most_overhang"
                    | "most_reach"
                    | "least_width"
                    | "body_gap"
                    | "brim"
                    | "relief"
            ) {
                let model = result.unwrap().into_complete().unwrap();
                let m = &model.parts()[0].manufacturing;
                match name {
                    "plate" => assert_eq!(m.plate, Some(2)),
                    "spot" => assert_eq!(m.spot, Some([Formula::mm(10.), Formula::mm(20.)])),
                    "least_contact" => assert!(m.least_contact.is_some()),
                    "most_overhang" => assert!(m.most_overhang.is_some()),
                    "most_reach" => assert_eq!(m.most_reach, Some(Formula::mm(2.))),
                    "least_width" => assert_eq!(m.least_width, Some(Formula::mm(1.))),
                    "body_gap" => assert_eq!(
                        model
                            .parameters()
                            .value_of(m.body_gap.as_ref().unwrap())
                            .unwrap()
                            .value,
                        0.3
                    ),
                    "brim" => assert_eq!(m.brim, Some(false)),
                    "relief" => assert!(m.auto_relief),
                    _ => unreachable!(),
                }
                assert!(matches!(
                    replay(&model, design.parts()),
                    Replay::Editable(_)
                ));
                continue;
            }
            if matches!(name, "pieces" | "supports" | "walls" | "infill") {
                let model = result.unwrap().into_complete().unwrap();
                let settings = model.parts()[0].print_settings.as_ref().unwrap();
                match name {
                    "walls" => assert_eq!(settings.walls, Some(Formula::number(6.))),
                    "infill" => assert_eq!(settings.infill, Some(Formula::number(40.))),
                    _ => {}
                }
                assert!(matches!(
                    replay(&model, design.parts()),
                    Replay::Editable(_)
                ));
                continue;
            }
            if name == "print" {
                let model = result.unwrap().into_complete().unwrap();
                let Replay::Editable(plan) = replay(&model, design.parts()) else {
                    panic!("fixed part")
                };
                assert_eq!(
                    plan.parts()[0].print.unwrap().point(v3(1., 2., 3.)),
                    v3(1., -2., -3.)
                );
                continue;
            }
            if name == "place" {
                let model = result.unwrap().into_complete().unwrap();
                assert_eq!(
                    model.occurrences()[0].place.point(v3(0., 0., 0.)),
                    v3(7., 0., 0.)
                );
                assert!(matches!(
                    replay(&model, design.parts()),
                    Replay::Editable(_)
                ));
                continue;
            }
            let super::Fidelity::PartialEditableIr(losses) =
                super::measure(&source, design.parts(), result)
            else {
                panic!("rank 7: verify capture of {setting} before promoting it")
            };
            assert!(
                losses.iter().any(|loss| loss.kind == expected
                    && loss.outcome.is_loss()
                    && loss.text.contains(&setting)),
                "missing {expected:?} loss for {setting}"
            );
        }
    }
    assert!(cases.is_empty(), "stale part option fixtures: {cases:?}");
}

pub(super) fn cover() -> Source {
    let source = Source::new("cover.fcad", include_str!("cover.fcad"));
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    let Replay::Editable(plan) = replay(&model, evaluate(&source, &[]).parts()) else {
        panic!("fixed cover")
    };
    check_edit(&source, &plan, "head_size", mm(3.5).into());
    check_edit(&source, &plan, "stroke", mm(10.).into());
    assert_way_in(&plan, -15.);
    for degrees in [10., 25.] {
        let edited = check_edit(&source, &plan, "lean", Angle::degrees(degrees).into());
        assert_way_in(&edited, -degrees);
    }
    source
}

/// The cover goes straight down, turned by so many degrees around x
fn assert_way_in(plan: &Rebuilt, degrees: f64) {
    let model = plan.model();
    let steps = model.requirements().find_map(|(own, _)| match &own.check {
        Check::AssemblyOrder { steps, .. } => Some(steps),
        _ => None,
    });
    let PlannedDirection::Vector(way) = &steps.expect("an order")[0].approach else {
        panic!("a fixed way in");
    };
    let way = way
        .clone()
        .map(|f| model.parameters().value_of(&f).unwrap().value);
    let (sin, cos) = feruscad_trig::sin_cos(degrees.to_radians());
    let wanted = [0., -sin, -cos];
    assert!(
        way.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-12),
        "{way:?}"
    );
}

#[test]
fn side_clearance_and_motion_still_need_path_checks() {
    for (argument, fragment) in [
        ("fits: [a.clearance(b, gap: 1mm, along: X)?]", "along: X"),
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
    design(parts: pair.parts()?, fits: [clearance(plate, lid, gap: space)?])
}"#,
    )
}

#[test]
fn selecting_one_part_must_disclose_its_mate() {
    gap(7, &pair(), Gap::Partial(IntentKind::Mates), "[rests]");
}

#[test]
fn an_unsupported_mate_is_reported_as_partial_instead_of_panicking() {
    let source = Source::new(
        "plane-mate.fcad",
        r#"//! Plane-seated mate
fn build() -> Result<Design> {
    let base = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    let cover = rectangle(width: 30mm, height: 20mm)?.extrude(2mm)?
    let plate = part("sample", base)?
    let lid = part("lid", cover)?
    let top = plane(at: (0mm, 0mm, 6mm), facing: Z)?.seat(of: plate)
    let bottom = GROUND.seat(of: lid)
    let rests = top.distance(bottom, gap: 1mm)?
    let pair = assembly("gearbox", parts: [plate, lid])?.mated([rests], held: [plate])?
    design(parts: pair.parts()?, fits: [clearance(plate, lid, gap: 1mm)?])
}"#,
    );
    let design = evaluate(&source, &[]);
    let super::Fidelity::PartialEditableIr(losses) =
        super::measure(&source, design.parts(), lower(&source, key("model")))
    else {
        panic!("expected a partial result with a disclosed mate loss")
    };
    assert!(
        losses
            .iter()
            .any(|loss| loss.kind == IntentKind::Mates && loss.outcome.is_loss()),
        "missing mate loss: {losses:?}"
    );
    assert!(
        losses
            .iter()
            .any(|loss| loss.kind == IntentKind::Requirements && loss.text.contains("clearance("))
    );
}

#[test]
fn a_mate_to_a_part_without_a_plan_leaves_the_others_editable() {
    let cover = "rectangle(width: 30mm, height: 20mm)?.extrude(2mm)?";
    let scaled = "rectangle(width: 20mm, height: 10mm)?.drawing().scaled(1.5)?.extrude(2mm)?";
    let text = pair().text().replace(cover, scaled);
    assert!(text.contains(scaled));
    let partial = lower(&Source::new("scaled.fcad", text), key("model"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    let mates = partial.omissions().iter();
    let mates: Vec<_> = mates
        .filter(|own| own.what == IntentKind::Mates && own.outcome.is_loss())
        .collect();
    assert_eq!(mates.len(), 1, "{mates:?}");
    assert!(mates[0].why.contains("top.distance(bottom"), "{mates:?}");
    let model = partial.into_partial_model();
    assert!(model.mates().is_empty());
    let [plate] = model.parts() else {
        panic!("only the plate has a plan")
    };
    assert_eq!(plate.name, key("sample"));
    assert!(plate.single_body().is_some());
    let rebuilt = model.rebuild().unwrap();
    let solid = &rebuilt.parts()[0];
    assert!((solid.single_body().unwrap().solid.volume() - 3600.).abs() < 1e-6);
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
fn paths_and_constrained_offsets_replay() {
    profiles();
    for solid in [
        "path(from: (0mm,0mm))?.arc(through: (5mm,-5mm), to: (10mm,0mm))?.line(to: (10mm,5mm))?.line(to: (0mm,5mm))?.close()?.extrude(3mm)?",
        "sketch_polygon(near: [(0mm,0mm),(10mm,0mm),(10mm,10mm),(0mm,10mm)], rules: [pin_at(0,(0mm,0mm)), horizontal(0,1), vertical(1,2), horizontal(2,3), vertical(3,0), sketch_distance(0,1,10mm), sketch_distance(1,2,10mm)], outline: [0,1,2,3])?.offset(1mm)?.extrude(2mm)?",
    ] {
        let source = Source::new(
            "outline.fcad",
            format!(
                r#"//! Profile
fn build() -> Result<Design> {{ design(parts: [part("sample", {solid})?]) }}"#
            ),
        );
        strict(&source, "sample");
    }
}

pub(super) fn profiles() -> Source {
    let source = Source::new("profiles2d.fcad", include_str!("profiles2d.fcad"));
    let plan = strict(&source, "plate");
    check_edit(&source, &plan, "size", mm(4.).into());
    source
}

#[test]
fn gears_threads_and_hardware_need_mechanical_parameters() {
    shape_gap(
        9,
        "gear(",
        "gear(teeth: 18, module: 2mm, backlash: 0.15mm, thickness: 10mm, bore: 6mm)?.ring_around(teeth: 54, rim: 4mm)?.solid()",
    );
    features(
        r#"//! Threads with their own profile
/// Thread pitch
input pitch: Length = 2mm in 1.5mm..=3mm
fn build() -> Result<Design> {
    let rod = threaded_rod(diameter: 12mm, pitch, length: 10mm, clearance: 0.1mm, crest: 0.2, root: 0.3, depth: pitch / 3, lead_in: true)?
    let cutter = thread_cutter(diameter: 12mm, pitch, length: 10mm, clearance: 0.1mm, crest: 0.2, root: 0.3, depth: pitch / 3, lead_in: false)?
    design(parts: [part("rod", rod)?, part("cutter", cutter)?])
}"#,
        "pitch",
        2.5,
    );
    shape_gap(9, "bolt(", "bolt(.M6, 16mm)?.solid()?");
}

#[test]
fn sections_guides_and_shells_need_typed_replay() {
    features(include_str!("advanced.fcad"), "width", 14.);
    shape_gap(
        10,
        "loft(",
        "loft([section(circle(radius: 4mm)?, on: GROUND), section(circle(radius: 2mm)?, on: plane(at: (0mm,0mm,6mm), facing: Z)?)], end: (0mm,0mm,9mm))?",
    );
    features(
        r#"//! Open tray
/// Side wall thickness
input wall: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let block = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?
    design(parts: [part("tray", block.shell(open: faces().flat().facing(Z), wall: wall)?)?])
}"#,
        "wall",
        1.5,
    );
}

#[test]
fn off_axis_through_drill() {
    features(
        r#"//! Through hole
/// Hole radius
input r: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let result = rectangle(width: 30mm, height: 20mm)?.extrude(6mm)?.drill(at: (15mm,0mm,3mm), way: -X, radius: r)?
    design(parts: [part("sample",result)?])
}"#,
        "r",
        2.,
    );
}

fn square_source() -> Source {
    Source::new(
        "square.fcad",
        r#"//! Constrained square
/// Side length
input run: Length = 10mm in 8mm..=15mm
/// Anchor along X
input anchor_x: Length = 0mm in -1mm..=1mm
/// Anchor along Y
input anchor_y: Length = 0mm in -1mm..=1mm
fn build() -> Result<Design> {
    let profile = sketch_polygon(
        near: [(0mm,0mm),(10mm,0mm),(10mm,10mm),(0mm,10mm),(5mm,5mm),(0mm,0mm)],
        rules: [pin_at(0,(anchor_x,anchor_y)), horizontal(0,1), vertical(1,2), parallel(0,1,3,2),
            perpendicular(0,1,0,3), equal_length(0,1,1,2), sketch_distance(0,1,run),
            symmetric(0,2,4), tangent(0,1,2), coincident(0,5), sketch_angle(1,2,2,3,90deg)],
        outline: [0,1,2,3])?
    design(parts: [part("square",profile.extrude(2mm)?)?])
}"#,
    )
}

fn square_rules(plan: &Rebuilt) -> &[PlannedRule] {
    let FirstWork::Pad { sketch, .. } = &plan.model().parts()[0].single_body().unwrap().first.work
    else {
        panic!("missing square profile")
    };
    assert_eq!(
        sketch.outline(),
        &PlannedLoop::UnorientedPolygon(["p0", "p1", "p2", "p3"].map(key).into())
    );
    sketch.rules()
}

fn check_square_rules(actual: &[PlannedRule]) {
    use PlannedRule::{Angle, At, Distance, EqualLength, Horizontal, Vertical};
    let angle = |a, b, c, d, value| Angle {
        a: key(a),
        b: key(b),
        c: key(c),
        d: key(d),
        angle: Formula::degrees(value),
    };
    let equal = |a, b, c, d| EqualLength {
        a: key(a),
        b: key(b),
        c: key(c),
        d: key(d),
    };
    let expected = [
        At {
            point: key("p0"),
            x: Formula::parameter(key("anchor_x")),
            y: Formula::parameter(key("anchor_y")),
        },
        Horizontal {
            a: key("p0"),
            b: key("p1"),
        },
        Vertical {
            a: key("p1"),
            b: key("p2"),
        },
        angle("p0", "p1", "p3", "p2", 0.),
        angle("p0", "p1", "p0", "p3", 90.),
        equal("p0", "p1", "p1", "p2"),
        Distance {
            a: key("p0"),
            b: key("p1"),
            length: Formula::parameter(key("run")),
        },
        // symmetry requires both equal distances from the center and opposing rays
        equal("p4", "p0", "p4", "p2"),
        angle("p4", "p0", "p4", "p2", 180.),
        angle("p0", "p1", "p1", "p2", 90.),
        Distance {
            a: key("p0"),
            b: key("p5"),
            length: Formula::mm(0.),
        },
        angle("p1", "p2", "p2", "p3", 90.),
    ];
    assert_eq!(actual, expected, "square constraint mismatch");
}

#[test]
#[should_panic(expected = "square constraint mismatch")]
fn even_a_redundant_tangent_must_survive() {
    let initial = strict(&square_source(), "square");
    let mut rules = square_rules(&initial).to_vec();
    rules.remove(9);
    check_square_rules(&rules);
}

pub(super) fn square() -> Source {
    let source = square_source();
    let initial = strict(&source, "square");
    check_square_rules(square_rules(&initial));
    for name in ["anchor_x", "anchor_y"] {
        let moved = check_edit(&source, &initial, name, mm(0.5).into());
        check_square_rules(square_rules(&moved));
    }
    let edited = check_edit(&source, &initial, "run", mm(12.).into());
    check_square_rules(square_rules(&edited));
    let body = edited.parts()[0].single_body().unwrap();
    let sketch = &body.sketches[0];
    assert!((sketch.places[4].1.x - 6.).abs() < 1e-5);
    assert!((body.solid.bounds().high.y - 12.).abs() < 1e-5);
    source
}

pub(super) fn washer() -> Source {
    let source = Source::new(
        "washer.fcad",
        r#"//! Ring
/// Outer radius
input radius: Length = 12mm in 5mm..=20mm
/// Radius of the cutout
input inside: Length = 3mm in 2mm..=4mm
/// Offset of the cutout along X
input dx: Length = 0mm in -1mm..=1mm
/// Offset of the cutout along Y
input dy: Length = 0mm in -1mm..=1mm
/// Ring height
input thick: Length = 2mm in 1mm..=3mm
/// Available width
input room_x: Length = 30mm in 20mm..=35mm
/// Available depth
input room_y: Length = 30mm in 20mm..=35mm
/// Available height
input room_z: Length = 3mm in 1mm..=4mm
fn build() -> Result<Design> {
    let outline = circle(radius)?
    let hole = circle(radius: inside, at: (dx,dy))?
    let ring = outline.with_holes([hole])?.extrude(thick)?
    let washer = part("washer",ring)?
    design(parts: [washer], requirements: [washer.fits_in((room_x,room_y,room_z))?])
}"#,
    );
    // the three limits are design inputs independent of the selected solid
    let design = evaluate(&source, &[]);
    let model = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    let Replay::Editable(initial) = replay(&model, design.parts()) else {
        panic!("washer was frozen")
    };
    super::verify_edits(&source, &initial);
    for (axis, limit) in [("room_x", 20.), ("room_y", 20.), ("room_z", 1.)] {
        let too_small = edit(&initial, &key(axis), mm(limit).into());
        let open: Vec<_> = too_small.model().open_requirements().collect();
        assert_eq!(open.len(), 1, "{axis}");
        assert!(matches!(open[0].1, Status::Failed { .. }));
        assert!(open[0].0.reason.contains("fits_in"));
    }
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
fn repeated_failures_on_one_line_do_not_guess_a_byte_range() {
    let expression = "bolt(.M6, 16mm)?.solid()?";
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
        panic!("expected two missing bolts")
    };
    let bolts: Vec<_> = losses
        .iter()
        .filter(|loss| loss.kind == IntentKind::Sketches)
        .collect();
    assert_eq!(bolts.len(), 2);
    for loss in bolts {
        assert!(loss.text.starts_with("bolt("));
        assert_eq!(loss.span, None);
    }
    let selected_part = super::measure(
        &source,
        std::slice::from_ref(selected(&design, "second")),
        lower_part(&source, key("model"), key("second")),
    );
    assert!(
        selected_part
            .json()
            .to_string()
            .contains(r#""start_byte":null,"end_byte":null,"source":"bolt("#)
    );
    let super::Fidelity::CaptureFailed(ModelError::Empty, losses) = selected_part else {
        panic!("expected a missing bolt")
    };
    let bolt = losses
        .iter()
        .find(|loss| loss.kind == IntentKind::Sketches)
        .unwrap();
    assert_eq!(bolt.line, Some(3));
    assert_eq!(bolt.span, None);
    let part = losses
        .iter()
        .find(|loss| loss.text.contains("\"second\""))
        .unwrap();
    assert!(source.slice(part.span.unwrap()).contains("\"second\""));
}

#[test]
#[should_panic(expected = "pin: placement changed")]
fn a_siblings_placement_loss_cannot_hide_a_shifted_pin() {
    let source = pin_with(
        r#"part("other", rectangle(width: 8mm, height: 6mm)?.extrude(3mm)?, place: turn(30deg, around: direction((height, 1mm, 0mm))?))?, "#,
    );
    let design = evaluate(&source, &[]);
    let Capture::Partial(partial) = lower(&source, key("model")).unwrap() else {
        panic!("expected the sibling's placement loss")
    };
    let notes = partial.omissions().to_vec();
    assert!(notes.iter().any(|loss| loss.what == IntentKind::Places));
    let plan = partial.into_partial_model();
    super::compare_retained(&source, design.parts(), &plan.rebuild().unwrap(), &notes);
    let mut occurrences = plan.occurrences().to_vec();
    let pin = occurrences
        .iter_mut()
        .find(|item| item.name == key("pin"))
        .unwrap();
    pin.place = Placement::shift(v3(7., 0., 0.)).unwrap();
    let shifted = ParametricModel::new(
        key("model"),
        ModelParts {
            parameters: plan.parameters().clone(),
            parts: plan.parts().to_vec(),
            occurrences,
            ..Default::default()
        },
    )
    .unwrap()
    .rebuild()
    .unwrap();
    super::compare_retained(&source, design.parts(), &shifted, &notes);
}

#[test]
fn real_ladder_models_rebuild_after_edits() {
    for (path, text, part, input, value) in [
        (
            "electronics-box.fcad",
            include_str!("../../../../models/ladder/electronics-box.fcad"),
            "part",
            "length",
            90.,
        ),
        (
            "ribbed-cover.fcad",
            include_str!("../../../../models/ladder/ribbed-cover.fcad"),
            "part",
            "wall",
            2.5,
        ),
        (
            "sensor-housing.fcad",
            include_str!("../../../../models/ladder/sensor-housing.fcad"),
            "plate",
            "length",
            95.,
        ),
        (
            "shelf-bracket.fcad",
            include_str!("../../../../models/ladder/shelf-bracket.fcad"),
            "part",
            "height",
            90.,
        ),
        (
            "vent-grille.fcad",
            include_str!("../../../../models/ladder/vent-grille.fcad"),
            "part",
            "thick",
            5.,
        ),
    ] {
        let source = Source::new(path, text);
        let initial = strict(&source, part);
        assert_eq!(
            initial.parts()[0].print.is_some(),
            matches!(path, "ribbed-cover.fcad" | "shelf-bracket.fcad")
        );
        let after = check_edit(&source, &initial, input, mm(value).into());
        assert!(
            after.parts()[0].single_body().unwrap().solid.volume()
                > initial.parts()[0].single_body().unwrap().solid.volume(),
            "{path}"
        );
    }
}

#[test]
fn real_parts_keep_live_geometry_and_disclose_cross_part_checks() {
    for (path, text, parts, input, value) in [
        (
            "starter.fcad",
            include_str!("../../../../examples/starter.fcad"),
            &["base", "lid"][..],
            "width",
            70.,
        ),
        (
            "snap-cover.fcad",
            include_str!("../../../../models/ladder/snap-cover.fcad"),
            &["frame", "cover"][..],
            "high",
            12.,
        ),
        (
            "plant-pot.fcad",
            include_str!("../../../../site/demos/plant-pot/model.fcad"),
            &["pot", "tray"][..],
            "diameter",
            105.,
        ),
    ] {
        let source = Source::new(path, text);
        for name in parts {
            let Ok(Capture::Partial(partial)) = lower_part(&source, key("model"), key(name)) else {
                panic!("{path} {name}")
            };
            assert!(!partial.omissions().is_empty());
            assert!(
                partial
                    .omissions()
                    .iter()
                    .all(|t| t.what == IntentKind::Requirements),
                "{path} {name} {:?}",
                partial.omissions()
            );
            let initial = partial.into_partial_model().rebuild().unwrap();
            compare(&initial, selected(&evaluate(&source, &[]), name));
            let after = check_edit(&source, &initial, input, mm(value).into());
            assert_ne!(
                after.parts()[0].single_body().unwrap().solid.bounds(),
                initial.parts()[0].single_body().unwrap().solid.bounds(),
                "{path} {name}"
            );
        }
    }
}

#[test]
fn bound_parts_keep_discarded_helper_calls_in_their_own_scope() {
    for call in [r#"part("sample", slab()?)?"#, r#"make_part("sample")?"#] {
        let source = Source::new(
            "owner.fcad",
            format!(
                r#"//! Selected part
fn slab() -> Result<Solid> {{
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}}
fn make_part(name: Text) -> Result<Part> {{ part(name, slab()?) }}
fn build() -> Result<Design> {{
    let p = {call}
    let sibling = part("other", rectangle(width: 12mm, height: 10mm, at: (40mm,0mm))?.extrude(2mm)?)?
    design(parts: [p,sibling])
}}"#
            ),
        );
        for result in [
            lower(&source, key("model")),
            lower_part(&source, key("model"), key("sample")),
        ] {
            let missed = result.unwrap().into_complete().unwrap_err();
            assert!(
                missed
                    .omissions()
                    .iter()
                    .any(|note| note.what == IntentKind::Features
                        && note.why == "line 3: circle(radius: 1mm)"),
                "{call} {:?}",
                missed.omissions()
            );
        }
        let other = strict(&source, "other");
        assert_eq!(other.parts().len(), 1);
    }
}

#[test]
fn selected_parts_keep_their_own_loop_block_and_branch_inputs() {
    for body in [
        r#"let rows: List<(Text, Length, Length)> = [("first", w, 0mm), ("second", 20mm, 40mm)]
    let parts = for (name, size, x) in rows {
        part(name, rectangle(width: size, height: 10mm, at: (x,0mm))?.extrude(5mm)?)?
    }
    design(parts: parts)"#,
        r#"let p = { let size = w
        part("first", rectangle(width: size, height: 10mm)?.extrude(5mm)?)? }
    design(parts: [p])"#,
        r#"let p = if true { let size = w
        part("first", rectangle(width: size, height: 10mm)?.extrude(5mm)?)? }
    else { part("other", rectangle(width: 4mm, height: 4mm)?.extrude(5mm)?)? }
    design(parts: [p])"#,
    ] {
        let source = Source::new(
            "locals.fcad",
            format!(
                r#"//! Parts with local dimensions
/// Width
input w: Length = 12mm in 10mm..=20mm
fn build() -> Result<Design> {{
    {body}
}}"#
            ),
        );
        let selected = strict(&source, "first");
        assert_eq!(selected.model().requirements().len(), 2);
        let updated = check_edit(&source, &selected, "w", mm(18.).into());
        assert!((updated.parts()[0].single_body().unwrap().solid.volume() - 900.).abs() < 1e-7);
        if body.contains("second") {
            let other = strict(&source, "second");
            assert!(other.model().parameters().value(&key("w")).is_err());
        }
    }
}

pub(super) fn profile_tools() -> Source {
    let source = Source::new("profile_tools.fcad", include_str!("profile_tools.fcad"));
    for part in ["raised", "sunk"] {
        let plan = strict(&source, part);
        check_edit(&source, &plan, "travel", mm(3.).into());
    }
    source
}
