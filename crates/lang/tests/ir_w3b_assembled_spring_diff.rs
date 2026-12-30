//! Compare captures that start from another selection, and what such models need, with independent
//! builds
use feruscad::{PointIn, Printer, mm};
use feruscad_files::parametric::{
    Check, Formula, IntentKind, Key, Outcome, ParametricModel, Rebuilt, Status,
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, Error, PartialCapture, lower_at, lower_part_at, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn owned(sizes: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
    sizes.iter().map(owned).collect()
}

fn start(source: &Source, sizes: &[(&str, &str)]) -> Result<Capture, Error> {
    let printer = Printer::unmeasured();
    lower_at(
        source,
        key("model"),
        &owned(sizes),
        &printer,
        &|_| unreachable!(),
    )
}

fn complete(source: &Source) -> ParametricModel {
    start(source, &[])
        .unwrap()
        .into_complete()
        .unwrap_or_else(|p| panic!("{:?}", p.omissions()))
}

fn partial(capture: Result<Capture, Error>) -> PartialCapture {
    capture.unwrap().into_complete().expect_err("a loss")
}

/// The model of a capture whose only loss is the selection that it started from
fn pinned(capture: Result<Capture, Error>, selection: &str) -> ParametricModel {
    let partial = partial(capture);
    let [loss] = partial.omissions() else {
        panic!("{:?}", partial.omissions())
    };
    assert_eq!(
        (loss.what, loss.outcome),
        (IntentKind::Choices, Outcome::Fixed)
    );
    assert!(loss.why.contains(selection), "{}", loss.why);
    partial.into_partial_model()
}

/// Rebuilds the model with some sizes, and compares each part and its place with those of a run
fn compare(source: &Source, model: &ParametricModel, sizes: &[(&str, &str)]) -> Rebuilt {
    let all = owned(sizes);
    let mut outcome = capture::run(&Job {
        source,
        sizes: &all,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let BuildOutcome::Design(design) = outcome.take_result() else {
        panic!("{sizes:?}: {:?}", outcome.result())
    };
    let rebuilt = model.rebuild().unwrap();
    let names: Vec<_> = rebuilt.parts().iter().map(|p| &p.name).collect();
    let expected: Vec<_> = design
        .parts()
        .iter()
        .map(|p| key(p.name().as_str()))
        .collect();
    assert_eq!(names, expected.iter().collect::<Vec<_>>());
    for (part, name) in design.parts().iter().zip(&expected) {
        let bodies = part.bodies();
        let [body] = bodies.as_slice() else {
            panic!("{name}: {} bodies", bodies.len())
        };
        let solid = body.solid();
        assert!(solid.volume().in_mm3() > 1., "{name}");
        let plan = rebuilt.part(name).unwrap().single_body().unwrap();
        assert!(plan.matches_solid(solid.kernel()), "{sizes:?} {name}");
        let placed = rebuilt.placed().iter().find(|p| p.name == *name).unwrap();
        let frame = part.to_assembly_frame();
        for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
            let own = feruscad::Point3::new(mm(x), mm(y), mm(z));
            let target = frame.apply_point(PointIn::new(own)).point();
            let found = placed.place.point(own.into());
            assert!(
                found.distance_to(target.into()) < 1e-6,
                "{sizes:?} {name}: {found:?} vs {target:?}"
            );
        }
    }
    rebuilt
}

fn at(model: &ParametricModel, sizes: &[(&str, f64)]) -> ParametricModel {
    sizes.iter().fold(model.clone(), |model, &(name, value)| {
        let mut size = model.parameters().value(&key(name)).unwrap();
        size.value = value;
        model
            .with_parameter(&key(name), Formula::fixed(size))
            .unwrap()
    })
}

/// The reasons of the checks that an input range does not ask for, all of which hold
fn reasons(model: &ParametricModel) -> Vec<&str> {
    let checks = model.requirements();
    checks
        .filter(|(asked, status)| {
            assert_eq!(**status, Status::Measured, "{asked:?}");
            assert!(matches!(asked.check, Check::Formula { .. }), "{asked:?}");
            !asked.reason.contains(['<', '>'])
        })
        .map(|(asked, _)| asked.reason.as_str())
        .collect()
}

const PLUNGER: &str = r#"//! Sprung plunger
/// Room for the spring
input room: Length = 22mm in 16mm..=30mm
/// Wire diameter
input wire: Length = 1mm in 0.8mm..=1.2mm
fn build() -> Result<Design> {
    let spring = compression_spring(turns: 6, coil: 9mm, rise: .Length(room), wire)?
    ensure(room > spring.solid_length() + 4mm, "the spring closes too early")?
    let cup = circle(radius: 7mm)?.extrude(room)?
    PARTS
}"#;

#[test]
fn a_spring_follows_the_room_that_it_fills() {
    let parts = r#"design(parts: [part("cup", cup, relief: .ByPrinter)?, part("spring", spring.solid()?, least_contact: 0mm2)?])"#;
    let source = Source::new("plunger.fcad", PLUNGER.replace("PARTS", parts));
    let model = complete(&source);
    for (room, wire) in [(22., 1.), (27.5, 1.), (18., 0.8), (30., 1.2)] {
        let sizes = [("room", format!("{room}mm")), ("wire", format!("{wire}mm"))];
        let sizes = sizes.each_ref().map(|(name, size)| (*name, size.as_str()));
        let edited = at(&model, &[("room", room), ("wire", wire)]);
        let rebuilt = compare(&source, &edited, &sizes);
        assert_eq!(reasons(rebuilt.model()), ["the spring closes too early"]);
        assert!(edited.parts()[0].manufacturing.auto_relief);
        assert!(!edited.parts()[1].manufacturing.auto_relief);
    }
}

#[test]
fn a_spring_that_is_only_measured_keeps_its_own_limits() {
    let parts = r#"design(parts: [part("cup", cup)?])"#;
    let source = Source::new("plunger.fcad", PLUNGER.replace("PARTS", parts));
    let model = complete(&source);
    for room in [22., 29.] {
        let edited = at(&model, &[("room", room)]);
        let rebuilt = compare(&source, &edited, &[("room", &format!("{room}mm"))]);
        assert_eq!(
            reasons(rebuilt.model()),
            [
                "the spring closes too early",
                "the wire has room inside its coil",
                "the closed ends of the spring have their turns",
                "the spring has at most 1000 turns",
                "the coils of the spring stay apart without a load",
            ]
        );
    }
}

const CART: &str = r#"//! Cart on a rail
/// Rail width
input width: Length = 40mm in 30mm..=60mm
/// Way along the rail
input way: Length = 0mm in -8mm..=8mm
/// Add the axle and its cap
input assembled: Bool = false
fn build() -> Result<Design> {
    let rail = part("rail", rectangle(width, height: 24mm)?.extrude(4mm)?)?
    let cart = part("cart", box(width: 12mm, depth: 10mm, height: 6mm, center: (way, 0mm, 7mm))?)?
    if assembled {
        ensure(width / 2 > way + 6mm, "the cart leaves the rail")?
        let height = 11.5mm
        ensure(width > 25mm, "the rail is too short")?
        let axle = part("axle", cylinder_along(radius: 2mm, from: (way, -4mm, height + 1mm), to: (way, 4mm, height + 1mm))?.moved((0mm, 0mm, 1mm))?)?
        design(parts: [rail, cart, axle])
    } else {
        design(parts: [rail, cart])
    }
}"#;

#[test]
fn a_capture_starts_from_the_parts_of_a_selection() {
    let source = Source::new("cart.fcad", CART);
    let rail = pinned(start(&source, &[]), "only assembled = false is captured");
    let rail = compare(&source, &rail, &[]);
    assert_eq!(rail.parts().len(), 2);
    assert!(reasons(rail.model()).is_empty());

    let on = [("assembled", "true")];
    let model = pinned(start(&source, &on), "only assembled = true is captured");
    for (width, way) in [(40., 0.), (52., -7.), (34., 6.5)] {
        let edited = at(&model, &[("width", width), ("way", way)]);
        let (width, way) = (format!("{width}mm"), format!("{way}mm"));
        let sizes = [on[0], ("width", &width), ("way", &way)];
        let rebuilt = compare(&source, &edited, &sizes);
        assert_eq!(rebuilt.parts().len(), 3);
        assert_eq!(
            reasons(rebuilt.model()),
            ["the cart leaves the rail", "the rail is too short"]
        );
    }

    let printer = Printer::unmeasured();
    let axle = lower_part_at(
        &source,
        key("model"),
        key("axle"),
        &owned(&on),
        &printer,
        &|_| unreachable!(),
    );
    let axle = partial(axle).into_partial_model().rebuild().unwrap();
    assert_eq!(axle.parts().len(), 1);
    assert!((axle.parts()[0].single_body().unwrap().solid.volume() - 100.).abs() < 2.);
}

#[test]
fn sizes_of_a_start_are_the_defaults_of_the_capture() {
    let source = Source::new("cart.fcad", CART);
    let sizes = [("assembled", "true"), ("way", "3mm"), ("width", "50mm")];
    let model = pinned(start(&source, &sizes), "assembled = true");
    assert_eq!(model.parameters().value(&key("way")).unwrap().value, 3.);
    compare(&source, &model, &sizes);
    compare(
        &source,
        &at(&model, &[("way", -2.)]),
        &[sizes[0], ("way", "-2mm"), sizes[2]],
    );
}

#[test]
fn a_start_refuses_what_a_run_refuses() {
    let source = Source::new("cart.fcad", CART);
    for (sizes, expected) in [
        (&[("mounted", "true")][..], "no input `mounted`"),
        (&[("assembled", "maybe")], "assembled"),
        (&[("width", "90mm")], "width"),
        (&[("way", "1mm"), ("way", "2mm")], "`way` has two values"),
    ] {
        let Err(Error::Language(problems)) = start(&source, sizes) else {
            panic!("{sizes:?} started a capture")
        };
        assert!(
            problems.iter().any(|p| p.message.contains(expected)),
            "{sizes:?}: {problems:?}"
        );
    }
}

#[test]
fn a_comparison_of_a_size_picks_a_branch_after_an_edit() {
    let source = Source::new(
        "flag.fcad",
        r#"//! Flag that leans both ways
/// Lean
input lean: Angle = 10deg in -40deg..=40deg
/// Reach
input reach: Length = 12mm in 8mm..=20mm
fn tip(lean: Angle, reach: Length) -> Point2 {
    if lean < 0deg { (-reach, 3mm) } else {
        if reach > 15mm { (15mm, reach / 4) } else { (reach, 6mm) }
    }
}
fn build() -> Result<Design> {
    let p = tip(lean, reach)
    let flag = box(width: 4mm, depth: 4mm, height: 10mm, center: (p.x, p.y, 5mm))?
    let foot = box(width: 50mm, depth: 30mm, height: 2mm, center: (0mm, 0mm, -1mm))?
    design(parts: [part("flag", foot.join(flag)?)?])
}"#,
    );
    let model = complete(&source);
    for (lean, reach) in [
        (10., 12.),
        (0., 12.),
        (-0.5, 12.),
        (-40., 20.),
        (0., 15.),
        (5., 15.5),
        (40., 20.),
    ] {
        let edited = at(&model, &[("lean", lean), ("reach", reach)]);
        let (lean, reach) = (format!("{lean}deg"), format!("{reach}mm"));
        compare(&source, &edited, &[("lean", &lean), ("reach", &reach)]);
    }
}

#[test]
fn branches_that_may_stop_are_not_mixed() {
    let source = Source::new(
        "wedge.fcad",
        r#"//! Wedge
/// Slope
input slope: Length = 4mm in 0mm..=8mm
fn build() -> Result<Design> {
    let height = if slope > 1mm { 20mm * (1mm / slope) } else { 20mm }
    design(parts: [part("wedge", box(width: 10mm, depth: 10mm, height, center: (0mm, 0mm, 0mm))?)?])
}"#,
    );
    // the first branch divides by zero where the second one is taken
    let losses = match start(&source, &[]) {
        Ok(Capture::Partial(partial)) => partial.omissions().to_vec(),
        Err(Error::Model(_, losses)) => losses,
        other => panic!("{other:?}"),
    };
    assert!(
        losses
            .iter()
            .any(|loss| loss.outcome == Outcome::Unsupported),
        "{losses:?}"
    );
}

#[test]
fn a_chain_grows_with_a_driven_count() {
    let source = Source::new(
        "chain.fcad",
        r#"//! Chain
/// Way of the chain
input reach: Length = 21mm in 13mm..=41mm
fn build() -> Result<Design> {
    let links = floor(reach / 4mm)
    let first = sphere(radius: 2mm, center: (0mm, 0mm, 0mm))?
    let chain = for i in 0..links with body = first {
        let rod = cylinder_along(radius: 1mm, from: (i * 4mm, 0mm, 0mm), to: ((i + 1) * 4mm, 0mm, 0mm))?
        body.join(rod)?.join(sphere(radius: 2mm, center: ((i + 1) * 4mm, 0mm, 0mm))?)?
    }
    design(parts: [part("chain", chain, least_contact: 0mm2)?])
}"#,
    );
    let model = complete(&source);
    for (reach, links) in [(21., 5.), (13., 3.), (16., 4.), (41., 10.)] {
        let edited = at(&model, &[("reach", reach)]);
        let size = format!("{reach}mm");
        let rebuilt = compare(&source, &edited, &[("reach", &size)]);
        let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
        assert!((solid.bounds().size().x - (links * 4. + 4.)).abs() < 0.05);
    }
}

#[test]
fn a_worm_keeps_the_hole_for_its_shaft() {
    let source = Source::new(
        "winch.fcad",
        r#"//! Worm of a winch
/// Length of the worm
input long: Length = 16mm in 12mm..=24mm
/// Height of the drive
input lift: Length = 5mm in 0mm..=9mm
fn build() -> Result<Design> {
    let gears = worm_gears(
        module: 1mm,
        wheel_teeth: 20,
        worm_diameter: 9mm,
        worm_bore: 4mm,
        worm_length: long,
        wheel_bore: 5mm,
        wheel_thickness: 6mm,
        backlash: 0.1mm,
        hand: .Right,
        measured: .Transverse,
    )?.drive()
    let turning = gears.second().moved(gears.place())?
    design(parts: [part("worm", turning.moved(Z * lift)?, least_contact: 0mm2)?])
}"#,
    );
    let model = complete(&source);
    let mut volumes = vec![];
    for (long, lift) in [(16., 5.), (23., 5.), (12., 0.)] {
        let edited = at(&model, &[("long", long), ("lift", lift)]);
        let (long, lift) = (format!("{long}mm"), format!("{lift}mm"));
        let rebuilt = compare(&source, &edited, &[("long", &long), ("lift", &lift)]);
        let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
        // its axis runs along y beside the wheel, and the shaft goes there
        let axis = feruscad_kernel::v3(14.5, 0., solid.bounds().center().z);
        assert!(!solid.contains(axis));
        volumes.push(solid.volume());
    }
    assert!(
        volumes[1] > volumes[0] && volumes[0] > volumes[2],
        "{volumes:?}"
    );
}

#[test]
fn long_sums_of_fixed_sizes_stay_small() {
    let source = Source::new(
        "cam.fcad",
        r#"//! Lofted cam
/// Bore radius
input bore: Length = 3mm in 2mm..=5mm
fn reach(a: Angle, h: Length) -> Length {
    for k in 0..41 with least = 14mm {
        let t = acos(k / 41)
        let swing = atan2(sin(a) + 2, cos(t) + 3) / 180deg
        min(least, 9mm + h * sin(t) + 4mm * swing * (k / 20 - 1) * (k / 20 - 1))
    }
}
fn outline(h: Length) -> Result<Section> {
    let rim = polygon(corners: for i in 0..48 { polar(reach(360deg * i / 48, h), angle: 360deg * i / 48) })?
    section(rim, on: GROUND.moved(Z * h)?)
}
fn build() -> Result<Design> {
    let cam = loft(for i in 0..13 { outline(i * 0.5mm)? })?
    design(parts: [part("cam", cam.cut(cylinder(radius: bore, height: 8mm, at: (0mm, 0mm, -1mm))?)?)?])
}"#,
    );
    let model = complete(&source);
    for bore in [3., 4.5] {
        let edited = at(&model, &[("bore", bore)]);
        compare(&source, &edited, &[("bore", &format!("{bore}mm"))]);
    }
}

#[test]
fn an_assembly_that_is_only_checked_loses_no_feature() {
    let probe = "box(width: 1mm, depth: 1mm, height: 4mm, center: (15mm, 0mm, 2mm))?";
    // the model takes solids of a check from plain features alone
    let lost = format!("{probe}.simplified()?");
    let source = |probe: &str| {
        Source::new(
        "stack.fcad",
        r#"//! Two plates
/// Gap between the plates
input gap: Length = 1mm in 0.5mm..=3mm
/// Check them together
input together: Bool = false
fn build() -> Result<Design> {
    let low = part("low", box(width: 20mm, depth: 10mm, height: 2mm, center: (0mm, 0mm, 1mm))?)?
    let high = part("high", box(width: 20mm, depth: 10mm, height: 2mm, center: (0mm, 0mm, 3mm + gap))?)?
    if together {
        let probe = part("probe", PROBE)?
        let stack = assembly("stack", [low, high, probe])?
        stack.check_clearance(least: 0.4mm)?
        design(parts: [low, high])
    } else { design(parts: [low]) }
}"#.replace("PROBE", probe),
    )
    };
    let on = [("together", "true")];
    let whole = source(probe);
    let kept = pinned(start(&whole, &on), "together = true");
    compare(&whole, &kept, &on);
    let source = source(&lost);
    let partial = partial(start(&source, &on));
    let lost: Vec<_> = partial
        .omissions()
        .iter()
        .map(|l| (l.what, l.why.as_str()))
        .collect();
    let [(IntentKind::Choices, _), (IntentKind::Requirements, check)] = lost[..] else {
        panic!("{lost:?}")
    };
    assert!(check.contains("check_clearance"), "{check}");
    let model = partial.into_partial_model();
    compare(
        &source,
        &at(&model, &[("gap", 2.5)]),
        &[on[0], ("gap", "2.5mm")],
    );
}

fn omissions(capture: Result<Capture, Error>) -> Vec<(IntentKind, String)> {
    let losses = match capture {
        Ok(Capture::Partial(partial)) => partial.omissions().to_vec(),
        Err(Error::Model(_, losses)) => losses,
        other => panic!("{other:?}"),
    };
    losses.into_iter().map(|l| (l.what, l.why)).collect()
}

fn ledges(check: &str) -> Source {
    Source::new(
        "ledges.fcad",
        format!(
            r#"//! Tray with two ledges
/// Tray width
input width: Length = 40mm in 30mm..=60mm
/// How far apart the ledges are
input apart: Length = 20mm in 10mm..=40mm
fn build() -> Result<Design> {{
    let tray = box(width, depth: 30mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    for y in [-apart / 2, apart / 2] {{
        let ledge = box(width: 8mm, depth: 2mm, height: 2mm, center: (0mm, y, 2mm))?
        ensure({check}, "a ledge is missing")?
    }}
    design(parts: [part("tray", tray)?])
}}"#
        ),
    )
}

#[test]
fn a_check_in_a_loop_measures_every_row() {
    let source = ledges("tray.common(ledge)?.volume() >= ledge.volume() - 0.01mm3");
    let verdicts = |model: &ParametricModel| -> Vec<Status> {
        let rebuilt = model.rebuild().unwrap();
        let own = rebuilt.model().requirements();
        own.filter(|(own, _)| own.reason == "a ledge is missing")
            .map(|(_, status)| status.clone())
            .collect()
    };
    let model = complete(&source);
    assert_eq!(verdicts(&model), [Status::Measured, Status::Measured]);
    let beyond = verdicts(&at(&model, &[("apart", 32.)]));
    assert!(
        matches!(beyond[..], [Status::Failed { .. }, Status::Failed { .. }]),
        "{beyond:?}"
    );
}

#[test]
fn a_lost_check_in_a_loop_is_one_loss() {
    let source = ledges("floor(tray.common(ledge)?.volume() / 1mm3 + 0.5) >= 32");
    let losses = omissions(start(&source, &[]));
    let [(IntentKind::Requirements, check)] = &losses[..] else {
        panic!("{losses:?}")
    };
    assert!(check.contains("for y in"), "{check}");
}

#[test]
fn a_lost_check_hides_no_feature_of_a_part() {
    let source = Source::new(
        "stub.fcad",
        r#"//! Rounded stub
/// Height
input height: Length = 8mm in 6mm..=12mm
fn build() -> Result<Design> {
    let core = cylinder(radius: 5mm, height, at: (0mm, 0mm, 0mm))?
    let post = part("post", core)?
    let probe = part("probe", core.moved((0mm, 0mm, 20mm))?)?
    let stack = assembly("stack", [post, probe])?
    stack.check_clearance(least: 0.4mm)?
    let rows = floor(core.volume() / 100mm3)
    design(parts: [part("stub", box(width: rows * 1mm, depth: 4mm, height: 4mm, center: (0mm, 0mm, 0mm))?)?])
}"#,
    );
    let losses = omissions(start(&source, &[]));
    let has = |kind, text: &str| {
        losses
            .iter()
            .any(|(k, why)| *k == kind && why.contains(text))
    };
    assert!(
        has(IntentKind::Requirements, "check_clearance"),
        "{losses:?}"
    );
    assert!(
        has(IntentKind::Features, "cylinder(radius: 5mm"),
        "{losses:?}"
    );
}

#[test]
fn a_check_inside_a_helper_is_kept_or_named() {
    let one = "[part(\"sample\", plate(width)?)?]";
    for (binding, parts) in [
        (
            "let pair = (checked_width(w)?, 20mm)\n    let width = pair.y",
            one,
        ),
        (
            "let width = for (_, x) in [(checked_width(w)?, 5mm)] with _s = 1mm { x }",
            one,
        ),
        (
            "let width = for _i in 0..1 with _s = checked_width(w)? { 5mm }",
            one,
        ),
        (
            "let sizes: List<(Length, Length)> = [(checked_width(w)?, 20mm)]",
            "for (_a, b) in sizes { part(\"sample\", plate(b)?)? }",
        ),
    ] {
        let source = Source::new(
            "checks.fcad",
            format!(
                r#"//! Checked width
/// Width
input w: Length = 10mm in 5mm..=15mm
fn checked_width(x: Length) -> Result<Length> {{
    ensure(x >= 8mm, "too narrow")?
    Ok(x)
}}
fn plate(width: Length) -> Result<Solid> {{ rectangle(width, height: 10mm)?.extrude(5mm) }}
fn build() -> Result<Design> {{
    {binding}
    design(parts: {parts})
}}"#
            ),
        );
        let printer = Printer::unmeasured();
        let part = lower_part_at(
            &source,
            key("model"),
            key("sample"),
            &[],
            &printer,
            &|_| unreachable!(),
        );
        for capture in [start(&source, &[]), part] {
            let model = match capture {
                Ok(Capture::Complete(model)) => model,
                lost => {
                    let losses = omissions(lost);
                    assert!(
                        losses
                            .iter()
                            .any(|(_, why)| ["checked_width(w)", "x >= 8mm"]
                                .iter()
                                .any(|c| why.contains(c))),
                        "{binding}: {losses:?}"
                    );
                    continue;
                }
            };
            for (w, holds) in [(9., true), (6., false)] {
                let edited = at(&model, &[("w", w)]).rebuild().unwrap();
                let mut asked = edited.model().requirements();
                let (_, status) = asked.find(|(r, _)| r.reason == "too narrow").unwrap();
                assert_eq!(*status == Status::Measured, holds, "{binding} at {w}");
            }
        }
    }
}
