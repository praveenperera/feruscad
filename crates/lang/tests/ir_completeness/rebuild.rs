use super::{check_edit, evaluate, fixtures::strict, key};
use feruscad::Printer;
use feruscad_files::parametric::{
    Check, Formula, IntentKind, Limit, ModelParts, ParametricModel, PlannedRequirement, Purpose,
    Status,
};
use feruscad_kernel::{FaceName, v3};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, lower, lower_part},
    source::Source,
};

fn refused(source: &Source, input: &str, value: &str) -> String {
    let mut run = capture::run(&Job {
        source,
        sizes: &[(input.to_owned(), value.to_owned())],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    match run.take_result() {
        BuildOutcome::Refused(why) => why.message.clone(),
        other => panic!("expected a source refusal for {input} = {value}, got {other:?}"),
    }
}

fn check_loss(source: &Source, call: &str) {
    let _ = evaluate(source, &[]);
    for capture in [
        lower(source, key("model")),
        lower_part(source, key("model"), key("pin")),
    ] {
        let partial = capture.unwrap().into_complete().expect_err(call);
        assert!(
            partial
                .omissions()
                .iter()
                .any(|note| note.why.contains(call)),
            "{:?}",
            partial.omissions()
        );
    }
}

fn stock(body: &str) -> Source {
    Source::new(
        "local.fcad",
        format!(
            r#"//! Selected stock
fn slab() -> Result<Solid> {{
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}}
fn build() -> Result<Design> {{
    {body}
}}"#
        ),
    )
}

#[test]
fn loop_stock_keeps_helper_omissions() {
    check_loss(
        &stock(
            r#"let stocks = [slab()?]
    let parts = for s in stocks { part("pin", s)? }
    design(parts: parts)"#,
        ),
        "circle(radius: 1mm)",
    );
}

#[test]
fn inline_loop_reaches_stock_through_a_block_and_helper() {
    let source = Source::new(
        "nested.fcad",
        r#"//! Nested dependencies
fn slab() -> Result<Solid> {
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}
fn wrapped(s: Solid) -> Result<Part> { part("pin", s) }
fn build() -> Result<Design> {
    let raw = slab()?
    let stocks = [raw]
    design(parts: for s in stocks {
        let alias = s
        wrapped(alias)?
    })
}"#,
    );
    check_loss(&source, "circle(radius: 1mm)");
}

#[test]
fn block_stock_keeps_helper_omissions() {
    check_loss(
        &stock(
            r#"let raw = slab()?
    let p = { let s = raw
        part("pin", s)? }
    design(parts: [p])"#,
        ),
        "circle(radius: 1mm)",
    );
}

#[test]
fn loop_stock_keeps_checks_on_discarded_fields() {
    let source = Source::new(
        "checks.fcad",
        r#"//! Loop check
/// Width
input w: Length = 10mm in 5mm..=15mm
fn checked_width(x: Length) -> Result<Length> {
    ensure(x >= 8mm, "too narrow")?
    Ok(x)
}
fn build() -> Result<Design> {
    let sizes: List<(Length, Length)> = [(checked_width(w)?, 20mm)]
    let parts = for (_a, b) in sizes { part("pin", rectangle(width: b, height: 10mm)?.extrude(5mm)?)? }
    design(parts: parts)
}"#,
    );
    assert!(refused(&source, "w", "6mm").contains("too narrow"));
    let whole = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap()
        .with_parameter(&key("w"), Formula::mm(6.))
        .unwrap()
        .rebuild()
        .unwrap();
    let (_, narrow) = whole
        .model()
        .requirements()
        .find(|(own, _)| own.reason == "too narrow")
        .unwrap();
    assert!(matches!(narrow, Status::Failed { .. }), "{narrow:?}");
    let pin = lower_part(&source, key("model"), key("pin"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        pin.omissions()
            .iter()
            .any(|own| { own.what == IntentKind::Requirements && own.why.contains("x >= 8mm") }),
        "{:?}",
        pin.omissions()
    );
    // no size of the pin comes from the width
    assert!(
        pin.into_partial_model()
            .parameters()
            .value(&key("w"))
            .is_err()
    );
}

fn stock_height(solid: &str) -> Source {
    Source::new(
        "height.fcad",
        format!(
            r#"//! Stock height
/// Height
input h: Length = 5mm in -5mm..=10mm
fn build() -> Result<Design> {{
    let stock = {solid}
    design(parts: [part("pin", stock)?])
}}"#
        ),
    )
}

fn drilled(height: &str, depth: &str) -> Source {
    stock_height(&format!(
        "rectangle(width: 10mm, height: 8mm)?.extrude({height})?.drill(at: (0mm,0mm,{height}), way: -Z, radius: 1mm{depth})?"
    ))
}

#[test]
fn downward_pad_keeps_its_through_hole() {
    let source = drilled("-h", "");
    let plan = strict(&source, "pin");
    check_edit(&source, &plan, "h", feruscad::mm(7.).into());
}

#[test]
fn reversing_a_pad_keeps_its_through_hole() {
    let source = drilled("h", "");
    let plan = strict(&source, "pin");
    let edited = check_edit(&source, &plan, "h", feruscad::mm(-4.).into());
    let (writer, _) = edited.extrusions(&key("pin")).unwrap();
    assert!(matches!(
        writer.then[0].work,
        feruscad_files::parametric::Work::Pocket {
            depth: feruscad_files::parametric::Depth::Drill {
                depth: None,
                head: feruscad_files::parametric::PlannedDrillHead::Plain,
            },
            ..
        }
    ));
}

fn reject_negative_height(source: &Source) {
    let plan = strict(source, "pin");
    assert!(!refused(source, "h", "-4mm").is_empty());
    let result = plan.model().with_parameter(&key("h"), Formula::mm(-4.));
    assert!(matches!(
        result,
        Err(feruscad_files::parametric::ModelError::Formula {
            why: feruscad_files::parametric::FormulaError::NonPositive(_),
            ..
        })
    ));
}

#[test]
fn reversing_a_pad_refuses_a_backwards_blind_drill() {
    let source = drilled("h", ", depth: 2mm");
    let plan = strict(&source, "pin");
    assert!(!refused(&source, "h", "-4mm").is_empty());
    let edited = plan
        .model()
        .with_parameter(&key("h"), Formula::mm(-4.))
        .unwrap();
    assert!(
        matches!(edited.rebuild(), Err(feruscad_files::parametric::RebuildError::Drill { why, .. }) if why.kind == feruscad_kernel::FeatureErrorKind::Backwards)
    );
}

#[test]
fn box_height_must_remain_positive() {
    reject_negative_height(&stock_height(
        "box(width: 10mm, depth: 8mm, height: h, center: (0mm,0mm,0mm))?",
    ));
}

#[test]
fn a_primitive_tool_cannot_reverse_inside_a_cut() {
    reject_negative_height(&stock_height(
        "rectangle(width: 10mm, height: 8mm)?.extrude(3mm)?.cut(cylinder(radius: 1mm, height: h, at: (0mm,0mm,-1mm))?)?",
    ));
}

#[test]
fn cylinder_height_must_remain_positive() {
    reject_negative_height(&stock_height(
        "cylinder(radius: 3mm, height: h, at: (0mm,0mm,0mm))?",
    ));
}

#[test]
fn a_moving_joined_boss_drives_the_lid_and_height_check() {
    let source = Source::new(
        "boss.fcad",
        r#"//! Moving boss
/// Height
input h: Length = 2mm in 1mm..=4mm
fn build() -> Result<Design> {
    let boss = rectangle(width: 4mm, height: 4mm)?.extrude(5mm)?.named("boss")?.moved((0mm,0mm,h))?
    let base = rectangle(width: 10mm, height: 8mm)?.extrude(3mm)?.named("base")?.join(boss)?
    let cover = rectangle(width: 10mm, height: 8mm)?.extrude(2mm)?.named("cover")?
    let plate = part("plate", base)?
    let lid = part("lid", cover)?
    let top = base.named_face("boss".end())?.seat(of: plate)?
    let bottom = cover.named_face("cover".start())?.seat(of: lid)?
    let a = assembly(name: "g", parts: [plate, lid])?
    let m = a.mated(mates: [distance(stays: top, moves: bottom, gap: 1mm)?])?
    design(parts: m.parts()?)
}"#,
    );
    let plan = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    let mut requirements: Vec<_> = plan.requirements().map(|(r, _)| r.clone()).collect();
    requirements.push(PlannedRequirement {
        name: key("height"),
        purpose: Purpose::Functional,
        reason: "Maximum boss height".into(),
        check: Check::Distance {
            part: key("plate"),
            between: [
                FaceName::feature("base").start(),
                FaceName::feature("boss").end(),
            ],
            limit: Limit::AtMost,
            size: Formula::mm(7.5),
        },
    });
    let model = ParametricModel::new(
        key("model"),
        ModelParts {
            parameters: plan.parameters().clone(),
            parts: plan.parts().to_vec(),
            occurrences: plan.occurrences().to_vec(),
            mates: plan.mates().to_vec(),
            requirements,
            ..Default::default()
        },
    )
    .unwrap();
    let before = model.rebuild().unwrap();
    let after = super::edit(&before, &key("h"), feruscad::mm(3.).into());
    for (built, height) in [(&before, 8.), (&after, 9.)] {
        assert!((built.place(&key("lid")).unwrap().point(v3(0., 0., 0.)).z - height).abs() < 1e-6);
    }
    assert!(matches!(
        before.model().status(&key("height")).unwrap(),
        Status::Measured
    ));
    assert!(matches!(
        after.model().status(&key("height")).unwrap(),
        Status::Failed { .. }
    ));
    let affected = model.affected_by(&key("h")).unwrap();
    assert_eq!(
        (
            affected.mates.contains("mate_1"),
            affected.requirements.contains("height")
        ),
        (true, true)
    );
}

#[test]
fn if_condition_omissions_stay_in_lower_part_without_untaken_branch() {
    for (name, body) in [
        (
            "bound",
            r#"let p = if flag {
        part("pin", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?
    } else {
        let _ = sphere(radius: 2mm, center: (0mm, 0mm, 0mm))?
        part("other", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?
    }
    design(parts: [p])"#,
        ),
        (
            "inline",
            r#"design(parts: [if flag {
        part("pin", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?
    } else {
        let _ = sphere(radius: 2mm, center: (0mm, 0mm, 0mm))?
        part("other", rectangle(width: 20mm, height: 10mm)?.extrude(5mm)?)?
    }])"#,
        ),
    ] {
        let source = Source::new(
            "cond.fcad",
            format!(
                r#"//! Selected stock
fn slab() -> Result<Solid> {{
    let _ = circle(radius: 1mm)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}}
fn build() -> Result<Design> {{
    let flag = {{
        let _ = slab()?
        true
    }}
    {body}
}}"#
            ),
        );
        let partial = match lower_part(&source, key("model"), key("pin")).unwrap() {
            Capture::Partial(partial) => partial,
            Capture::Complete(_) => panic!("{name}: expected partial capture from condition"),
        };
        let notes: Vec<_> = partial
            .omissions()
            .iter()
            .map(|loss| loss.why.as_str())
            .collect();
        assert!(
            notes.iter().any(|why| why.contains("circle(radius: 1mm)")),
            "{name}: missing condition omission: {notes:?}"
        );
        assert!(
            !notes.iter().any(|why| why.contains("sphere(radius: 2mm")),
            "{name}: pulled untaken branch omission: {notes:?}"
        );
    }
}

#[test]
fn loop_stock_discarded_call_keeps_input_bounds_and_require_checks() {
    let source = Source::new(
        "loop_discard.fcad",
        r#"//! Loop discarded fallible call with input
/// Radius
input r: Length = 2mm in 1mm..=5mm
require r >= 1.5mm
fn slab(rad: Length) -> Result<Solid> {
    let _ = circle(radius: rad)?
    rectangle(width: 20mm, height: 10mm)?.extrude(5mm)
}
fn build() -> Result<Design> {
    let stocks = [slab(r)?]
    let parts = for s in stocks { part("pin", s)? }
    design(parts: parts)
}"#,
    );
    let partial = match lower_part(&source, key("model"), key("pin")).unwrap() {
        Capture::Partial(partial) => partial,
        Capture::Complete(_) => panic!("expected partial capture from discarded circle"),
    };
    let notes: Vec<String> = partial
        .omissions()
        .iter()
        .map(|loss| loss.why.clone())
        .collect();
    let model = partial.into_partial_model();
    let params: Vec<_> = model
        .parameters()
        .formulas()
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(params, ["r"]);
    let reasons: Vec<_> = model
        .requirements()
        .map(|(req, _)| req.reason.as_str())
        .collect();
    assert!(
        reasons.iter().any(|r| r.contains("r >= 1.5mm")),
        "missing require check: {reasons:?}"
    );
    assert!(
        reasons.iter().any(|r| r.contains("r >= 1mm"))
            && reasons.iter().any(|r| r.contains("r <= 5mm")),
        "missing input bounds: {reasons:?}"
    );
    assert!(
        notes.iter().any(|why| why.contains("circle(radius: rad)")),
        "missing discarded call omission: {notes:?}"
    );
    assert!(
        !notes.iter().any(|why| why.contains("r >= 1.5mm")),
        "dropped representable require check: {notes:?}"
    );
}
