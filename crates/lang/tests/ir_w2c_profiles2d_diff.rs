//! Compare an edited typed plan with an independent run of the language.
use feruscad::Printer;
use feruscad_files::parametric::{Formula, Key, ParametricModel};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, Error, lower, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn compare(source: &Source, plan: &ParametricModel, edits: &[(&str, f64)]) {
    for change in std::iter::once(None).chain(edits.iter().copied().map(Some)) {
        let mut sizes = vec![];
        let mut model = plan.clone();
        if let Some((name, value)) = change {
            let input = key(name);
            let mut q = model.parameters().value(&input).unwrap();
            q.value = value;
            sizes.push((name.to_owned(), q.to_string()));
            model = model.with_parameter(&input, Formula::fixed(q)).unwrap();
        }
        let mut run = capture::run(&Job {
            source,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        let design = match run.take_result() {
            BuildOutcome::Design(d) => d,
            other => panic!("{sizes:?}: {other:?}"),
        };
        let rebuilt = model.rebuild().unwrap();
        assert!(!rebuilt.parts().is_empty());
        for part in rebuilt.parts() {
            let expected = design
                .parts()
                .iter()
                .find(|p| key(p.name().as_str()) == part.name)
                .unwrap();
            assert_eq!(part.body_count(), expected.bodies().len());
            for (actual, body) in part.bodies().zip(expected.bodies()) {
                // Volume, bounds, centroid and symmetric difference.
                assert!(
                    actual.matches_solid(body.solid().kernel()),
                    "{} {sizes:?} volume {} vs {}",
                    part.name,
                    actual.solid.volume(),
                    body.solid().volume().in_mm3()
                );
            }
        }
    }
}

fn complete(text: &str, edits: &[(&str, f64)]) {
    let source = Source::new("profile.fcad", text);
    let plan = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    compare(&source, &plan, edits);
}

#[test]
fn paths_slots_and_boolean_holes() {
    complete(
        include_str!("ir_completeness/profiles2d.fcad"),
        &[("size", 2.5), ("size", 4.)],
    );
}

#[test]
fn slot_endpoints_length_and_width() {
    complete(
        r#"//! Sloped slot
/// Start
input x: Length = 1mm in 0mm..=5mm
/// Axial reach
input length: Length = 18mm in 10mm..=30mm
/// Rise
input rise: Length = 4mm in 0mm..=8mm
/// Cutter
input width: Length = 5mm in 3mm..=8mm
fn build() -> Result<Design> {
    let hole = slot(from: (x, 0mm), to: (x + length, rise), width)?
    design(parts: [part("slot", hole.extrude(4mm)?)?])
}"#,
        &[("x", 4.), ("length", 25.), ("rise", 0.), ("width", 7.)],
    );
}

#[test]
fn editable_regular_polygons() {
    for polygon in [
        "regular_polygon(sides, radius, rotation, center: (cx, 1mm))?",
        "regular(sides, across: radius, at: (cx, 1mm))?.turned(rotation)?",
    ] {
        complete(
            &format!(
                r#"//! Turned polygon
/// Vertex count
input sides: Int = 6 in 3..=12
/// Size
input radius: Length = 12mm in 6mm..=18mm
/// Orientation
input rotation: Angle = 20deg in 0deg..=90deg
/// Center
input cx: Length = 2mm in 0mm..=6mm
fn build() -> Result<Design> {{
    design(parts: [part("nut", {polygon}.extrude(4mm)?)?])
}}"#
            ),
            &[
                ("sides", 5.),
                ("sides", 8.),
                ("rotation", 70.),
                ("radius", 15.),
                ("cx", 5.),
            ],
        );
    }
}

#[test]
fn nested_booleans_as_stock_boss_and_tool() {
    complete(
        r#"//! Raised tab
/// Size of the tab
input r: Length = 6mm in 4mm..=8mm
/// Through bore
input bore: Length = 2mm in 1mm..=3mm
fn build() -> Result<Design> {
    let blank = rounded_rectangle(width: 30mm, height: 20mm, radius: 3mm)?
    let tab = circle(radius: r, at: (15mm, 0mm))?
    let fence = rectangle(width: 38mm, height: 24mm)?
    let stock = blank.join(tab)?.common(fence)?.extrude(4mm)?
    let pad = regular_polygon(sides: 5, radius: r)?.extrude(7mm)?
    let drill = circle(radius: bore)?.offset(0.5mm)?.extrude(10mm)?
    design(parts: [part("tab", stock.join(pad)?.cut(drill)?)?])
}"#,
        &[("r", 7.), ("bore", 3.)],
    );
}

#[test]
fn signed_offsets() {
    for corner in ["", ", join: .Miter", ", join: .Round", ", join: .Bevel"] {
        complete(
            &format!(
                r#"//! Offset rectangle
/// Allowance
input d: Length = 1mm in -3mm..=3mm
fn build() -> Result<Design> {{
    let plate = rectangle(width: 20mm, height: 12mm)?.offset(d{corner})?
    design(parts: [part("plate", plate.extrude(2mm)?)?])
}}"#
            ),
            &[("d", -2.), ("d", 0.), ("d", 2.5)],
        );
    }
}

fn omitted(text: &str) {
    match lower(&Source::new("unsupported.fcad", text), key("model")) {
        Err(Error::Model(_, notes)) => assert!(!notes.is_empty()),
        Ok(Capture::Partial(p)) => assert!(!p.omissions().is_empty()),
        other => panic!("expected explicit omissions: {other:?}"),
    }
}

#[test]
fn unsupported_curve_is_not_a_line() {
    omitted(
        r#"//! Curved outline
fn build() -> Result<Design> {
    let outline = path(from: (0mm, 0mm))?.curve(leave: (2mm, -4mm), arrive: (8mm, -4mm), to: (10mm, 0mm))?.line((5mm, 5mm))?.close()?
    design(parts: [part("curve", outline.extrude(3mm)?)?])
}"#,
    );
}

#[test]
fn pipe_saddle() {
    complete(
        include_str!("../../../models/ladder/pipe-saddle.fcad"),
        &[("pipe", 20.), ("pipe", 38.)],
    );
}

#[test]
fn phone_stand() {
    let source = Source::new(
        "stand.fcad",
        include_str!("../../../site/demos/phone-stand/model.fcad"),
    );
    let partial = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(partial.omissions().iter().all(|note| matches!(
        note.what,
        feruscad_files::parametric::IntentKind::Requirements
            | feruscad_files::parametric::IntentKind::Places
    )));
    let plan = partial.into_partial_model();
    assert_eq!(plan.parts().len(), 2);
    compare(&source, &plan, &[("width", 82.), ("lip", 11.)]);
}

#[test]
fn cable_organizer_fixed_pattern() {
    let text = include_str!("../../../site/demos/cable-organizer/model.fcad");
    assert!(
        lower(&Source::new("organizer-full.fcad", text), key("model"))
            .unwrap()
            .into_complete()
            .is_ok()
    );
    // Also verify specializing the dynamic count still compares cleanly.
    let original = Source::new("organizer.fcad", text);
    let fixed = text
        .split("test \"")
        .next()
        .unwrap()
        .replace("input count: Int = 5 in 3..=8", "let count = 5");
    let plan = lower(&Source::new("fixed.fcad", fixed), key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    compare(
        &original,
        &plan,
        &[("depth", 27.), ("cable_dia", 7.), ("base", 5.)],
    );
}

#[test]
fn channel_sector() {
    let text = include_str!("../../../examples/channel.fcad");
    omitted(text);
    // Keep the actual sector helper and inputs, before printer-dependent splitting.
    let inputs = text.split("/// Dovetails").next().unwrap();
    let helper = &text[text.find("fn sector(").unwrap()..];
    complete(
        &format!(
            r#"{inputs}
fn build() -> Result<Design> {{
    let ring = sector(inner: radius - width / 2, outer: radius + width / 2, from: 0mm, to: height)?
    design(parts: [part("ring", ring)?])
}}
{helper}"#
        ),
        &[("radius", 430.), ("turn", 46.)],
    );
}

#[test]
fn bracket_before_edge_selection() {
    let text = include_str!("../../../examples/bracket.fcad");
    complete(text, &[("width", 36.), ("screw", 5.)]);
    let stock = text
        .lines()
        .filter(|line| !line.contains(".chamfer("))
        .collect::<Vec<_>>()
        .join("\n");
    complete(&stock, &[("width", 36.), ("screw", 5.)]);
}

#[test]
fn manifold_before_revolved_bends() {
    let text = include_str!("../../../models/ladder/crossing-manifold.fcad");
    assert!(
        lower(&Source::new("manifold-full.fcad", text), key("model"))
            .unwrap()
            .into_complete()
            .is_ok()
    );
    // Also verify the planar subset before the revolved bends still compares cleanly.
    let stock = text.split("    let branch").next().unwrap();
    let pipe = text
        .lines()
        .find(|line| line.starts_with("fn pipe("))
        .unwrap();
    complete(
        &format!(
            r#"{stock}
    design(parts: [part("part", block.cut(entry)?)?])
}}
{pipe}"#
        ),
        &[("bore", 8.)],
    );
}

#[test]
fn face_boss_and_pocket() {
    complete(
        include_str!("ir_completeness/profile_tools.fcad"),
        &[("travel", 3.), ("width", 5.)],
    );
}

#[test]
fn relative_path_coordinates() {
    complete(
        r#"//! Offset arch
/// Radius
input radius: Length = 6mm in 4mm..=10mm
/// Horizontal position
input x: Length = 2mm in 0mm..=5mm
fn build() -> Result<Design> {
    let at = (x, 0mm)
    let arch = path(from: at + polar(radius, 180deg))?
        .line_to(at + polar(radius, 0deg))?
        .arc_to(through: at + polar(radius, 90deg), to: at + polar(radius, 180deg))?
        .close()?
    design(parts: [part("arch", arch.extrude(3mm)?)?])
}"#,
        &[("radius", 9.), ("x", 4.)],
    );
}

#[test]
fn retained_profiles_are_typed() {
    use feruscad_files::parametric::{
        FirstWork, PlannedCornerJoin, PlannedLoop, PlannedProfile2d as Profile, PlannedSegment2d,
        ProfileBoolOp,
    };
    let source = Source::new(
        "profiles.fcad",
        include_str!("ir_completeness/profiles2d.fcad"),
    );
    let plan = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    let body = plan.parts()[0].single_body().unwrap();
    let FirstWork::Pad { sketch, .. } = &body.first.work else {
        panic!("expected a pad")
    };
    fn profile(outline: &PlannedLoop) -> &Profile {
        let PlannedLoop::Profile2d(profile) = outline else {
            panic!("expected a computed profile")
        };
        profile
    }
    let Profile::Boolean {
        op: ProfileBoolOp::Difference,
        left,
        right,
    } = profile(sketch.outline())
    else {
        panic!("expected a cut")
    };
    assert!(matches!(**right, Profile::RegularPolygon { .. }));
    let Profile::Boolean {
        op: ProfileBoolOp::Intersection,
        left,
        right,
    } = left.as_ref()
    else {
        panic!("expected a common area")
    };
    assert!(matches!(**right, Profile::Loop(_)));
    assert!(matches!(
        **left,
        Profile::Boolean {
            op: ProfileBoolOp::Union,
            ..
        }
    ));
    let holes = sketch.holes();
    let Profile::Path {
        closed: true,
        segments,
        ..
    } = profile(&holes[0])
    else {
        panic!("expected a closed path")
    };
    assert!(matches!(
        segments.as_slice(),
        [
            PlannedSegment2d::LineTo { .. },
            PlannedSegment2d::ArcTo { .. },
            PlannedSegment2d::LineTo { .. },
            PlannedSegment2d::ArcTo { .. }
        ]
    ));
    assert!(matches!(profile(&holes[2]), Profile::Slot { .. }));
    assert!(matches!(
        profile(&holes[4]),
        Profile::Offset {
            join: PlannedCornerJoin::Bevel,
            ..
        }
    ));
    assert!(matches!(
        profile(&holes[5]),
        Profile::Offset {
            join: PlannedCornerJoin::Miter,
            ..
        }
    ));
}

#[test]
fn lidded_box() {
    complete(
        include_str!("../../../models/ladder/lidded-box.fcad"),
        &[("height", 30.), ("height", 65.)],
    );
}

#[test]
fn retained_assembly_parts() {
    use feruscad_lang::parametric::lower_part;
    for (text, name, edits) in [
        (
            include_str!("../../../models/ladder/crank-slider.fcad"),
            "rod",
            &[("throw", 12.)][..],
        ),
        (
            include_str!("../../../models/ladder/spring-button.fcad"),
            "base",
            &[("stop", 15.)][..],
        ),
        (
            include_str!("../../../models/ladder/step-drive.fcad"),
            "crank",
            &[][..],
        ),
    ] {
        let source = Source::new("assembly.fcad", text);
        let plan = lower_part(&source, key("model"), key(name))
            .unwrap()
            .into_complete()
            .unwrap_err()
            .into_partial_model();
        assert_eq!(plan.parts().len(), 1);
        compare(&source, &plan, edits);
    }
}
