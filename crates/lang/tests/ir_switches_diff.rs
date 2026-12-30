//! Compare captures that read true or false inputs with independent builds
use feruscad::Printer;
use feruscad_files::parametric::{Check, Formula, IntentKind, Key, Outcome, ParametricModel};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, PartialCapture, lower, lower_part, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn whole(source: &Source) -> Capture {
    lower(source, key("model")).unwrap()
}

fn one(source: &Source, part: &str) -> Capture {
    lower_part(source, key("model"), key(part)).unwrap()
}

fn complete(capture: Capture) -> ParametricModel {
    capture
        .into_complete()
        .unwrap_or_else(|p| panic!("{:?}", p.omissions()))
}

fn partial(capture: Capture) -> PartialCapture {
    capture.into_complete().expect_err("a loss")
}

fn pinned(capture: Capture, expected: &str) -> ParametricModel {
    let partial = partial(capture);
    let [loss] = partial.omissions() else {
        panic!("{:?}", partial.omissions())
    };
    assert_eq!(
        (loss.what, loss.outcome),
        (IntentKind::Choices, Outcome::Fixed)
    );
    assert!(loss.why.contains(expected), "{}", loss.why);
    partial.into_partial_model()
}

fn compare(source: &Source, model: &ParametricModel, sizes: &[(&str, &str)], names: &[&str]) {
    let sizes: Vec<_> = sizes
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let mut outcome = capture::run(&Job {
        source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let BuildOutcome::Design(design) = outcome.take_result() else {
        panic!("{sizes:?}: {:?}", outcome.result())
    };
    let rebuilt = model.rebuild().unwrap();
    let found: Vec<_> = rebuilt.parts().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(found, names);
    for name in names {
        let plan = rebuilt.part(&key(name)).unwrap().single_body().unwrap();
        let part = design
            .parts()
            .iter()
            .find(|p| p.name().as_str() == *name)
            .unwrap();
        let bodies = part.bodies();
        let [body] = bodies.as_slice() else {
            panic!("{name}: {} bodies", bodies.len())
        };
        let solid = body.solid();
        let (actual, expected) = (plan.solid.volume(), solid.volume().in_mm3());
        assert!(
            expected > 1. && (actual - expected).abs() < 1e-6,
            "{sizes:?} {name}: {actual} vs {expected}"
        );
        assert!(plan.matches_solid(solid.kernel()), "{sizes:?} {name}");
    }
}

#[test]
fn a_switch_selects_sizes_that_stay_editable() {
    let source = Source::new(
        "vent.fcad",
        r#"//! Vented plate
struct Slot { width: Length, depth: Length }
/// Plate width
input width: Length = 40mm in 30mm..=60mm
/// Open the vent
input vented: Bool = false
fn slot(open: Bool, width: Length) -> Slot {
    if open { Slot(width: width / 4, depth: 6mm) } else { Slot(width: 4mm, depth: printer.hole(3mm)) }
}
fn build() -> Result<Design> {
    let height = if !vented { width / 10 } else { 7mm }
    let (x, y) = if vented == true { (5mm, width / 20) } else { (-3mm, 1mm) }
    let slot = slot(open: vented && true, width)
    let stock = rectangle(width, height: 24mm)?.extrude(height)?
    let tool = rectangle(width: slot.width, height: slot.depth, at: (x, y))?.extrude(height)?
    design(parts: [part("plate", stock.cut(tool)?)?])
}"#,
    );
    let model = complete(whole(&source));
    let (choice, arms) = model.parameters().choice_rule(&key("height")).unwrap();
    assert_eq!((choice.as_str(), arms.unwrap().len()), ("vented", 2));
    for vented in ["false", "true"] {
        let switched = model.with_choice(&key("vented"), vented).unwrap();
        compare(&source, &switched, &[("vented", vented)], &["plate"]);
        let wide = switched
            .with_parameter(&key("width"), Formula::mm(52.))
            .unwrap();
        compare(
            &source,
            &wide,
            &[("vented", vented), ("width", "52mm")],
            &["plate"],
        );
    }
}

const KIT: &str = r#"//! Bracket kit
/// Plate width
input width: Length = 40mm in 30mm..=60mm
/// Show the kit with its cover
input assembled: Bool = false
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width, height: 24mm)?.extrude(4mm)?)?
    let bore = if assembled { 2mm } else { printer.hole(5mm) / 2 }
    let ring = part("ring", circle(radius: width / 4)?.with_holes([circle(radius: bore)?])?.extrude(3mm)?)?
    if assembled {
        let cover = part("cover", rectangle(width, height: 30mm)?.extrude(2mm)?)?
        design(parts: [plate, ring, cover])
    } else {
        design(parts: [plate, ring])
    }
}"#;

#[test]
fn a_switch_between_part_lists_fixes_only_the_switch() {
    for (selected, other, names) in [
        ("false", "true", &["plate", "ring"][..]),
        ("true", "false", &["plate", "ring", "cover"]),
    ] {
        let text = KIT.replace("Bool = false", &format!("Bool = {selected}"));
        let source = Source::new("kit.fcad", text);
        let model = pinned(
            whole(&source),
            &format!("only assembled = {selected} is captured"),
        );
        compare(&source, &model, &[], names);
        let wide = model
            .with_parameter(&key("width"), Formula::mm(55.))
            .unwrap();
        compare(&source, &wide, &[("width", "55mm")], names);
        assert!(model.with_choice(&key("assembled"), selected).is_ok());
        assert!(model.with_choice(&key("assembled"), other).is_err());
    }
}

#[test]
fn a_selected_part_reports_only_the_switches_it_reads() {
    let source = Source::new("kit.fcad", KIT);
    let plate = complete(one(&source, "plate"));
    assert_eq!(plate.parameters().choices().count(), 0);
    compare(&source, &plate, &[], &["plate"]);

    let ring = pinned(one(&source, "ring"), "only assembled = false is captured");
    let choices: Vec<_> = ring.parameters().choices().collect();
    assert_eq!(
        choices,
        [(&key("assembled"), &["false".to_owned()][..], "false")]
    );
    let wide = ring
        .with_parameter(&key("width"), Formula::mm(55.))
        .unwrap();
    compare(&source, &wide, &[("width", "55mm")], &["ring"]);
}

#[test]
fn a_switch_without_a_table_follows_the_selected_value() {
    let source = Source::new(
        "row.fcad",
        r#"//! Peg row
/// Peg height
input tall: Length = 5mm in 2mm..=9mm
/// Center the row
input centered: Bool = true
/// Leave out the last peg
input short: Bool = true
fn build() -> Result<Design> {
    let pegs = row(circle(radius: 2mm)?.extrude(tall)?, count: 3, step: (6mm, 0mm, 0mm), centered)?
    let pads = for i in 0..3 if !short || i < 2 { circle(radius: 1mm, at: (9mm * i, 0mm))? }
    let base = rectangle(width: 60mm, height: 12mm)?.with_holes(pads)?.extrude(1mm)?
    design(parts: [part("pegs", base.join(pegs)?)?])
}"#,
    );
    let partial = partial(whole(&source));
    let losses: Vec<_> = partial
        .omissions()
        .iter()
        .map(|t| (t.outcome, t.why.split(" is captured").next().unwrap()))
        .collect();
    assert_eq!(
        losses,
        [
            (Outcome::Fixed, "line 9: only centered = true"),
            (Outcome::Fixed, "line 10: only short = true"),
        ]
    );
    let model = partial.into_partial_model();
    compare(&source, &model, &[], &["pegs"]);
    let tall = model.with_parameter(&key("tall"), Formula::mm(8.)).unwrap();
    compare(&source, &tall, &[("tall", "8mm")], &["pegs"]);
}

#[test]
fn an_unknown_tuple_value_belongs_to_its_readers() {
    let source = Source::new(
        "pair.fcad",
        r#"//! Peg and plate
/// Plate width
input width: Length = 40mm in 30mm..=60mm
fn build() -> Result<Design> {
    let (count, gap): (Number, Length) = (asin(width / 90mm) / 1deg, 2mm)
    let plate = part("plate", rectangle(width, height: 24mm)?.extrude(4mm)?)?
    let peg = part("peg", circle(radius: gap)?.extrude(count * 1mm)?)?
    design(parts: [plate, peg])
}"#,
    );
    let plate = complete(one(&source, "plate"));
    compare(&source, &plate, &[], &["plate"]);
    let error = lower_part(&source, key("model"), key("peg")).unwrap_err();
    assert!(
        format!("{error:?}").contains("asin(width / 90mm)"),
        "{error:?}"
    );
}

fn toggled(source: &Source, model: &ParametricModel, input: &str, names: &[&str]) {
    for selected in ["false", "true", "false"] {
        let switched = model.with_choice(&key(input), selected).unwrap();
        compare(source, &switched, &[(input, selected)], names);
    }
}

#[test]
fn an_inactive_size_may_divide_by_a_value_that_is_zero_now() {
    let source = Source::new(
        "shim.fcad",
        r#"//! Shim
/// Use the thin shim
input thin: Bool = false
/// Shim width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let factor = if thin { 2mm } else { 0mm }
    let height = if thin { 8mm * (1mm / factor) } else { 5mm }
    design(parts: [part("shim", rectangle(width, height: 10mm)?.extrude(height)?)?])
}"#,
    );
    let model = complete(whole(&source));
    let height = |model: &ParametricModel| model.parameters().value(&key("height")).unwrap().value;
    assert_eq!(height(&model), 5.);
    let thin = model.with_choice(&key("thin"), "true").unwrap();
    assert_eq!(height(&thin), 4.);
    toggled(&source, &model, "thin", &["shim"]);
    let wide = thin
        .with_parameter(&key("width"), Formula::mm(28.))
        .unwrap();
    compare(
        &source,
        &wide,
        &[("thin", "true"), ("width", "28mm")],
        &["shim"],
    );
}

#[test]
fn a_switch_selects_the_number_of_copies() {
    for count in [
        "let count = if many { 4 } else { 2 }",
        "let (count, _unused): (Int, Length) = if many { (4, 1mm) } else { (2, 3mm) }",
        "let count = 1 + if many { 3 } else { 1 }",
    ] {
        let source = Source::new(
            "studs.fcad",
            format!(
                r#"//! Stud row
/// Use four studs
input many: Bool = false
fn build() -> Result<Design> {{
    {count}
    let studs = row(circle(radius: 1mm)?.extrude(4mm)?, count, step: (6mm, 0mm, 0mm))?
    let base = rectangle(width: 60mm, height: 8mm)?.extrude(1mm)?
    design(parts: [part("studs", base.join(studs)?)?])
}}"#
            ),
        );
        let model = complete(whole(&source));
        toggled(&source, &model, "many", &["studs"]);
    }

    let source = Source::new(
        "ratio.fcad",
        r#"//! Scaled plate
/// Use the high plate
input high: Bool = false
fn build() -> Result<Design> {
    let ratio = if high { 2.5 } else { 1.0 }
    design(parts: [part("plate", rectangle(width: 9mm, height: 8mm)?.extrude(ratio * 2mm)?)?])
}"#,
    );
    toggled(&source, &complete(whole(&source)), "high", &["plate"]);
}

const PAIR: &str = r#"//! Two plates with one name
/// Plate width
input width: Length = 20mm in 10mm..=30mm
/// Use the tall plate
input tall: Bool = false
fn pick(up: Bool, high: Part, low: Part) -> Part {
    if up { high } else { low }
}
fn build() -> Result<Design> {
    let low = part("plate", rectangle(width, height: 9mm)?.extrude(3mm)?)?
    let high = part("plate", rectangle(width, height: 9mm)?.extrude(8mm)?)?
    let base = part("base", rectangle(width: 9mm, height: 9mm, at: (50mm, 0mm))?.extrude(1mm)?)?
    CHOOSE
}"#;

#[test]
fn a_part_selected_after_its_construction_keeps_the_switch() {
    for choose in [
        "let chosen = if tall { high } else { low }\n    design(parts: [chosen, base])",
        "let chosen = pick(up: tall, high, low)\n    design(parts: [chosen, base])",
        "if tall { design(parts: [high, base]) } else { design(parts: [low, base]) }",
        "let (chosen, _other) = if tall { (high, low) } else { (low, high) }\n    design(parts: [chosen, base])",
        "let parts = if tall { [base, high] } else { [base, low] }\n    design(parts)",
        "let parts = for i in 0..2 if (i == 1) == tall { [low, high][i] }\n    design(parts: parts.concat([base]))",
        "let chosen = for i in 0..1 with one = low if tall { high }\n    design(parts: [chosen, base])",
        "let parts = for i in 0..2 if tall || i == 1 { [high, low][i] }\n    design(parts: [parts[0], base])",
        "let parts = for i in 0..2 if !tall || i == 1 { [low, high][i] }\n    design(parts: [parts[0], base])",
        "let kept = for i in 0..2 if tall || i == 1 { i }\n    let chosen = [high, low][kept[0]]\n    design(parts: [chosen, base])",
        "let kept = for i in 0..2 if tall || i == 1 { i }\n    let parts = for i in kept { [high, low][i] }\n    design(parts: [parts[0], base])",
        "let kept = for i in 0..2 if tall || i == 1 { i }\n    let chosen = [low, high][kept.len() - 1]\n    design(parts: [chosen, base])",
        "let kept = for i in 0..2 if tall || i == 1 { i }\n    let last = for i in 1..kept.len() with one = low { high }\n    design(parts: [last, base])",
        "let up = if tall { true } else { false }\n    let chosen = if up { high } else { low }\n    design(parts: [chosen, base])",
        "let size = if tall { \"high\" } else { \"low\" }\n    let chosen = if size == \"high\" { high } else { low }\n    design(parts: [chosen, base])",
        "let size = if tall { \"high\" } else { \"low\" }\n    let chosen = match size { \"high\" => high, _ => low }\n    design(parts: [chosen, base])",
        "let turned = if tall { [high, low].reversed() } else { [high, low] }\n    design(parts: [turned[1], base])",
    ] {
        for selected in ["false", "true"] {
            let other = if selected == "true" { "false" } else { "true" };
            let source = Source::new(
                "pair.fcad",
                PAIR.replace("CHOOSE", choose)
                    .replace("Bool = false", &format!("Bool = {selected}")),
            );
            let plate = pinned(
                one(&source, "plate"),
                &format!("only tall = {selected} is captured"),
            );
            let choices: Vec<_> = plate.parameters().choices().collect();
            assert_eq!(
                choices,
                [(&key("tall"), &[selected.to_owned()][..], selected)],
                "{choose}"
            );
            assert!(plate.with_choice(&key("tall"), other).is_err());
            let wide = plate
                .with_parameter(&key("width"), Formula::mm(28.))
                .unwrap();
            compare(&source, &wide, &[("width", "28mm")], &["plate"]);

            let base = complete(one(&source, "base"));
            assert_eq!(base.parameters().choices().count(), 0, "{choose}");
        }
    }
}

#[test]
fn a_part_with_one_definition_reports_only_the_checks_that_a_switch_chose() {
    const OTHERS: &str = "only the requirements for tall = false are captured";
    for (parts, kept, lost) in [
        (
            "design(parts: [low, base], requirements: [low.volume_at_most(9cm3)?])",
            1,
            &[][..],
        ),
        (
            "let gauge = if tall { high } else { low }\n    design(parts: [low, base], requirements: [gauge.volume_at_most(9cm3)?])",
            0,
            &["gauge.volume_at_most(9cm3)"],
        ),
        (
            "let checks = if tall { [low.volume_at_most(9cm3)?] } else { [low.volume_at_most(8cm3)?] }\n    design(parts: [low, base], requirements: checks)",
            0,
            &["low.volume_at_most(8cm3)"],
        ),
        (
            "let most = low.volume_at_most(9cm3)?\n    let checks = if tall { [most, low.volume_at_most(8cm3)?] } else { [most] }\n    design(parts: [low, base], requirements: checks)",
            1,
            &[OTHERS],
        ),
        (
            "let more = for n in 1..3 if tall { low.volume_at_most(n * 1cm3)? }\n    design(parts: [low, base], requirements: [low.volume_at_most(9cm3)?].concat(more))",
            1,
            &[OTHERS],
        ),
        (
            "if tall { design(parts: [low, base], requirements: [low.volume_at_most(9cm3)?]) } else { design(parts: [low, base]) }",
            0,
            &[OTHERS],
        ),
        (
            "let most = if tall { (2cm3, \"high\") } else { (9cm3, \"low\") }\n    let (limit, _name) = most\n    design(parts: [low, base], requirements: [low.volume_at_most(limit)?])",
            0,
            &["low.volume_at_most(limit)"],
        ),
        (
            "let gauge = if tall { high } else { low }\n    require gauge.size().z <= 5mm\n    design(parts: [low, base])",
            0,
            &["gauge.size().z <= 5mm"],
        ),
        (
            "let gauges = for i in 0..2 if tall || i == 1 { [high, low][i] }\n    require 5mm >= gauges[0].size().z\n    design(parts: [low, base])",
            0,
            &["5mm >= gauges[0].size().z"],
        ),
        (
            "require low.size().z <= 5mm\n    design(parts: [low, base])",
            1,
            &[],
        ),
    ] {
        let source = Source::new("pair.fcad", PAIR.replace("CHOOSE", parts));
        let model = match one(&source, "plate") {
            Capture::Complete(model) => {
                assert!(lost.is_empty(), "{parts}");
                model
            }
            Capture::Partial(partial) => {
                let losses = partial.omissions();
                assert_eq!(losses.len(), lost.len(), "{parts}: {losses:?}");
                for (loss, expected) in losses.iter().zip(lost) {
                    assert_eq!(
                        (loss.what, loss.outcome),
                        (IntentKind::Requirements, Outcome::Unsupported)
                    );
                    assert!(loss.why.ends_with(expected), "{}", loss.why);
                }
                partial.into_partial_model()
            }
        };
        let measured = model
            .requirements()
            .filter(|(own, _)| matches!(own.check, Check::Measured { .. }))
            .count();
        assert_eq!(measured, kept, "{parts}");
        assert_eq!(model.parameters().choices().count(), 0);
        compare(&source, &model, &[], &["plate"]);
    }
}

#[test]
fn a_nested_switch_keeps_the_switch_that_reaches_another_part() {
    let source = Source::new(
        "pair.fcad",
        PAIR.replace(
            "/// Use the tall plate",
            "/// Keep the low plate\ninput low_only: Bool = true\n/// Use the tall plate",
        )
        .replace(
            "CHOOSE",
            "let chosen = if low_only { low } else { if tall { high } else { low } }\n    design(parts: [chosen, base])",
        ),
    );
    pinned(one(&source, "plate"), "only low_only = true is captured");
}

#[test]
fn a_switch_between_large_shared_lists_costs_what_the_lists_hold() {
    let source = Source::new(
        "pair.fcad",
        PAIR.replace(
            "CHOOSE",
            "let lows = for i in 0..200 { low }
    let highs = for i in 0..200 { high }
    let lows = for i in 0..200 { lows }
    let highs = for i in 0..200 { highs }
    let lows = for i in 0..200 { lows }
    let highs = for i in 0..200 { highs }
    let lows = for i in 0..200 { lows }
    let highs = for i in 0..200 { highs }
    let nest = if tall { highs } else { lows }
    design(parts: [nest[199][199][199][199], base])",
        ),
    );
    let plate = pinned(one(&source, "plate"), "only tall = false is captured");
    compare(&source, &plate, &[], &["plate"]);
}

#[test]
fn a_selection_that_is_too_large_to_follow_leaves_the_captured_one_alone() {
    let source = Source::new(
        "pair.fcad",
        PAIR.replace(
            "CHOOSE",
            &format!(
                "let chosen = if tall {{
        let steps = for i in 0..1500 {{ i{} }}
        if steps.len() > 0 {{ high }} else {{ low }}
    }} else {{ low }}
    design(parts: [chosen, base])",
                " + 1".repeat(50)
            ),
        ),
    );
    let plate = pinned(one(&source, "plate"), "only tall = false is captured");
    let wide = plate
        .with_parameter(&key("width"), Formula::mm(28.))
        .unwrap();
    compare(&source, &wide, &[("width", "28mm")], &["plate"]);
}

const NESTED: &str = r#"//! Nested sizes
/// Use the deep plate
input deep: Bool = false
/// Use the finer size
input fine: Bool = false
/// Plate width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let divisor = if deep { 2mm } else { 0mm }
    SIZE
    design(parts: [part("plate", rectangle(width, height: 9mm)?.extrude(height)?)?])
}"#;

#[test]
fn a_nested_size_is_solved_only_with_its_outer_selection() {
    for (size, heights) in [
        (
            "let height = if deep { if fine { 8mm * (1mm / divisor) } else { 12mm * (1mm / divisor) } } else { 5mm }",
            [5., 5., 6., 4.],
        ),
        (
            "let height = if deep { let piece = if fine { 8mm * (1mm / divisor) } else { 12mm * (1mm / divisor) }\n 9mm * (1mm / piece) + 3mm } else { 5mm }",
            [5., 5., 4.5, 5.25],
        ),
        (
            "let height = if fine { 7mm } else { if deep { if width > 0mm { 12mm * (1mm / divisor) } else { 1mm } } else { 5mm } }",
            [5., 7., 6., 7.],
        ),
        (
            "let height = if deep { if fine { sqrt((divisor - 1mm) * 16mm) } else { sqrt((divisor - 1mm) * 36mm) } } else { 5mm }",
            [5., 5., 6., 4.],
        ),
        (
            "let height = if deep { printer.hole(8mm * (1mm / divisor)) } else { 5mm }",
            [5., 5., 4.2, 4.2],
        ),
    ] {
        let source = Source::new("nested.fcad", NESTED.replace("SIZE", size));
        let mut model = complete(whole(&source));
        for step in [0, 1, 3, 2, 0, 3, 0] {
            let (deep, fine) = (step & 2 != 0, step & 1 != 0);
            for (name, on) in [("deep", deep), ("fine", fine)] {
                model = model
                    .with_choice(&key(name), &on.to_string())
                    .unwrap_or_else(|e| panic!("{size}: {e}"));
            }
            let found = model.parameters().value(&key("height")).unwrap().value;
            assert!((found - heights[step]).abs() < 1e-9, "{size}: {found}");
            let sizes = [("deep", deep.to_string()), ("fine", fine.to_string())];
            let sizes = sizes.each_ref().map(|(name, on)| (*name, on.as_str()));
            compare(&source, &model, &sizes, &["plate"]);
        }
        for (selected, other) in [("deep", "fine"), ("fine", "deep")] {
            let text = NESTED.replace("SIZE", size).replace(
                &format!("{selected}: Bool = false"),
                &format!("{selected}: Bool = true"),
            );
            let source = Source::new("nested.fcad", text);
            let model = complete(whole(&source));
            for on in ["true", "false"] {
                let model = model.with_choice(&key(other), on).unwrap();
                compare(&source, &model, &[(other, on)], &["plate"]);
                let model = model.with_choice(&key(selected), "false").unwrap();
                compare(
                    &source,
                    &model,
                    &[(other, on), (selected, "false")],
                    &["plate"],
                );
            }
        }
    }
}

#[test]
fn a_switch_between_grid_shapes_counts_the_copies_of_each_shape() {
    for tool in [
        "let pins = pin.grid(cols, rows, step_x: (3mm, 0mm, 0mm), step_y: (0mm, 3mm, 0mm))?",
        "let pins = pin.grid(cols: cols + 0, rows: rows * 1, step_x: (3mm, 0mm, 0mm), step_y: (0mm, 3mm, 0mm))?",
        "let pins = pin.row(count: cols * rows, step: (1mm, 0mm, 0mm))?",
        "let all = for i in 0..cols { for j in 0..rows { pin.moved((3mm * i, 3mm * j, 0mm))? } }\n    let pins = join_all(all.flat())?",
    ] {
        let source = Source::new(
            "pins.fcad",
            format!(
                r#"//! Pin grid
/// Put the long side along X
input wide: Bool = false
fn build() -> Result<Design> {{
    let (cols, rows) = if wide {{ (20, 2) }} else {{ (2, 20) }}
    let pin = circle(radius: 1mm)?.extrude(4mm)?
    let base = rectangle(width: 70mm, height: 70mm, at: (30mm, 30mm))?.extrude(1mm)?
    {tool}
    design(parts: [part("pins", base.join(pins)?)?])
}}"#
            ),
        );
        let model = complete(whole(&source));
        toggled(&source, &model, "wide", &["pins"]);
    }
}

#[test]
fn a_repeated_switch_in_an_alternate_arm_reports_its_extra_requirement() {
    let source = Source::new(
        "repeated.fcad",
        r#"//! Repeated switch in alternate arm
/// Use the checked arm
input tall: Bool = false
/// Plate width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width, height: 10mm)?.extrude(4mm)?)?
    if tall {
        let checks = if tall { [plate.volume_at_most(9cm3)?] } else { [] }
        design(parts: [plate], requirements: checks)
    } else {
        design(parts: [plate])
    }
}"#,
    );
    let partial = partial(one(&source, "plate"));
    assert!(
        partial
            .omissions()
            .iter()
            .any(|loss| loss.what == IntentKind::Requirements),
        "expected requirement loss, got {:?}",
        partial.omissions()
    );
}

#[test]
fn outer_list_length_ignores_switches_inside_nested_lists() {
    let source = Source::new(
        "nested_len.fcad",
        r#"//! Invariant outer list length
/// Change inner list length
input tall: Bool = false
/// Plate width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let groups = [if tall { [0, 1] } else { [0] }]
    let plate = part("plate", rectangle(width, height: 10mm)?.extrude(4mm)?)?
    design(parts: [plate], requirements: [plate.volume_at_most(9cm3 * groups.len())?])
}"#,
    );
    let model = complete(one(&source, "plate"));
    let measured = model
        .requirements()
        .filter(|(own, _)| matches!(own.check, Check::Measured { .. }))
        .count();
    assert_eq!(measured, 1);
    compare(&source, &model, &[], &["plate"]);
}

#[test]
fn nonfinite_tangent_in_inactive_nested_arm_does_not_block_capture() {
    let source = Source::new(
        "nested_tan.fcad",
        NESTED.replace(
            "SIZE",
            "let height = if deep { if fine { 6mm } else { 1mm * tan(90deg) } } else { 5mm }",
        ),
    );
    let model = complete(whole(&source));
    let found = model.parameters().value(&key("height")).unwrap().value;
    assert!((found - 5.).abs() < 1e-9, "{found}");
    compare(&source, &model, &[], &["plate"]);
}

#[test]
fn tabular_nested_same_switch_keeps_complete_requirement_on_selected_part() {
    let source = Source::new(
        "tabular_repeated.fcad",
        r#"//! Tabular repeated switch keeps requirement
/// Use tall limit
input tall: Bool = false
/// Plate width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let limit = if tall { if tall { 12cm3 } else { 2cm3 } } else { 9cm3 }
    let plate = part("plate", rectangle(width, height: 10mm)?.extrude(4mm)?)?
    design(parts: [plate], requirements: [plate.volume_at_most(limit)?])
}"#,
    );
    let model = complete(one(&source, "plate"));
    let measured = model
        .requirements()
        .filter(|(own, _)| matches!(own.check, Check::Measured { .. }))
        .count();
    assert_eq!(measured, 1);
    compare(&source, &model, &[], &["plate"]);
}

#[test]
fn repeated_switch_in_boolean_and_inside_alternate_arm_reports_requirement_loss() {
    let source = Source::new(
        "repeated_and.fcad",
        r#"//! Repeated switch combined with another switch
/// Outer switch
input tall: Bool = false
/// Inner switch
input extra: Bool = true
/// Plate width
input width: Length = 20mm in 10mm..=30mm
fn build() -> Result<Design> {
    let plate = part("plate", rectangle(width, height: 10mm)?.extrude(4mm)?)?
    if tall {
        let checks = if tall && extra { [plate.volume_at_most(9cm3)?] } else { [] }
        design(parts: [plate], requirements: checks)
    } else {
        design(parts: [plate])
    }
}"#,
    );
    let partial = partial(one(&source, "plate"));
    assert!(
        partial
            .omissions()
            .iter()
            .any(|loss| loss.what == IntentKind::Requirements),
        "expected requirement loss, got {:?}",
        partial.omissions()
    );
}
