//! Compare edits of one captured model with independent language runs.
use feruscad::{Design, Exceptions, Point3, PointIn, Printer, Subject, Verdict, mm};
use feruscad_files::parametric::{
    Check, Formula, IntentKind, Key, ParametricModel, RebuildError, Rebuilt, Status,
};
use feruscad_kernel::{Placement, V3, v3};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    diagnostic::Code,
    parametric::{lower, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

struct Case {
    source: Source,
    original: Rebuilt,
}

impl Case {
    fn new(text: &str) -> Self {
        let source = Source::new("diff.fcad", text);
        let model = lower(&source, key("model"))
            .unwrap()
            .into_complete()
            .unwrap();
        let original = model.rebuild().unwrap();
        let case = Self { source, original };
        case.compare(&[], &[]);
        case
    }

    fn edit(&self, edits: &[(&str, f64)]) -> ParametricModel {
        let mut model = self.original.model().clone();
        for &(name, value) in edits {
            let input = key(name);
            let mut size = model.parameters().value(&input).unwrap();
            size.value = value;
            model = model.with_parameter(&input, Formula::fixed(size)).unwrap();
            assert!(
                model
                    .requirements()
                    .all(|(_, s)| matches!(s, Status::Invalidated { .. }))
            );
        }
        model
    }

    fn evaluate(&self, edits: &[(&str, f64)]) -> Option<Design> {
        let sizes: Vec<_> = edits
            .iter()
            .map(|&(name, value)| {
                let mut size = self
                    .original
                    .model()
                    .parameters()
                    .value(&key(name))
                    .unwrap();
                size.value = value;
                (name.to_owned(), size.to_string())
            })
            .collect();
        let mut run = capture::run(&Job {
            source: &self.source,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        match run.take_result() {
            BuildOutcome::Design(design) => Some(design),
            BuildOutcome::Refused(_) | BuildOutcome::BrokenRules(_) => None,
            BuildOutcome::Incomplete([error]) if error.code == Code::SizeOutOfRange => None,
            other => panic!("{edits:?}: {other:?}"),
        }
    }

    fn compare(&self, edits: &[(&str, f64)], failures: &[Subject]) {
        let design = self
            .evaluate(edits)
            .unwrap_or_else(|| panic!("source refused {edits:?}"));
        let rebuilt = self.edit(edits).rebuild().unwrap();
        compare_parts(&design, &rebuilt);
        let count = design.fits().len() + design.requirements().len();
        let report = match design.verify(&Exceptions::none()) {
            Ok(good) => good.report().clone(),
            Err(bad) => bad.report,
        };
        let mut answers: Vec<_> = report
            .answers
            .iter()
            .filter(|a| {
                matches!(
                    a.subject,
                    Subject::Clearance | Subject::RestsOn | Subject::AssemblyOrder
                )
            })
            .collect();
        assert_eq!(answers.len(), count, "{edits:?}");
        let mut failed = vec![];
        for (req, status) in rebuilt.model().requirements() {
            let (subject, names) = match &req.check {
                Check::Formula { .. } => {
                    assert_eq!(*status, Status::Measured, "{req:?}");
                    continue;
                }
                Check::Clearance { between, .. } => (Subject::Clearance, between.to_vec()),
                Check::RestsOn { upper, lower, .. } => {
                    (Subject::RestsOn, vec![upper.clone(), lower.clone()])
                }
                Check::AssemblyOrder { base, steps } => {
                    let mut names = base.clone();
                    names.extend(steps.iter().map(|s| s.part.clone()));
                    (Subject::AssemblyOrder, names)
                }
                other => panic!("uncompared requirement {other:?}"),
            };
            let index = answers
                .iter()
                .position(|a| {
                    a.subject == subject
                        && a.parts
                            .iter()
                            .map(|p| key(p.as_str()))
                            .eq(names.iter().cloned())
                })
                .unwrap_or_else(|| panic!("missing {subject:?} {names:?} in {answers:?}"));
            let answer = answers.remove(index);
            assert!(
                matches!(
                    (answer.verdict, status),
                    (Verdict::Holds(_), Status::Measured)
                        | (Verdict::Fails(_), Status::Failed { .. })
                ),
                "{edits:?}: {answer:?} vs {status:?}"
            );
            if !answer.verdict.is_holds() {
                failed.push(subject);
            }
        }
        assert!(answers.is_empty(), "{answers:?}");
        assert_eq!(failed, failures, "{edits:?}");
    }

    fn refuses(&self, name: &str, value: f64) {
        let edits = [(name, value)];
        assert!(self.evaluate(&edits).is_none(), "source accepted {edits:?}");
        let edited = self.edit(&edits);
        match edited.rebuild() {
            Err(RebuildError::Drill { .. } | RebuildError::NoSize { .. }) => {}
            Ok(plan) => assert!(
                plan.model()
                    .requirements()
                    .any(|(_, s)| matches!(s, Status::Failed { .. })),
                "IR accepted {edits:?}"
            ),
            Err(other) => panic!("{edits:?}: {other:?}"),
        }
    }
}

fn compare_parts(design: &Design, plan: &Rebuilt) {
    assert_eq!(design.parts().len(), plan.parts().len());
    assert_eq!(design.parts().len(), plan.placed().len());
    for part in design.parts() {
        let name = key(part.name().as_str());
        let placed = plan.placed().iter().find(|p| p.name == name).unwrap();
        let actual = &plan.parts()[placed.part];
        assert_eq!(actual.name, name);
        assert_eq!(actual.body_count(), part.bodies().len());
        for (a, b) in actual.bodies().zip(part.bodies()) {
            // Includes volume, both bounds, centroid and symmetric difference.
            assert!(a.matches_solid(b.solid().kernel()), "{name}");
        }
        let bed = part.to_bed_frame().unwrap();
        let print = actual.print.unwrap_or(Placement::STILL);
        let mut lift = None;
        for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
            let p = Point3::new(mm(x), mm(y), mm(z));
            let expected = part
                .to_assembly_frame()
                .apply_point(PointIn::new(p))
                .point();
            assert!(
                placed.place.point(p.into()).distance_to(expected.into()) < 1e-6,
                "{name}"
            );
            let delta = V3::from(bed.apply_point(PointIn::new(p)).point()) - print.point(p.into());
            let shift = lift.get_or_insert(v3(0., 0., delta.z));
            assert!((delta - *shift).len() < 1e-6, "{name}");
        }
    }
}

#[test]
fn real_designs() {
    let snap = Case::new(include_str!("../../../models/ladder/snap-cover.fcad"));
    for h in [6., 20.] {
        snap.compare(&[("high", h)], &[]);
    }
    snap.refuses("high", 21.);
    let pot = Case::new(include_str!("../../../site/demos/plant-pot/model.fcad"));
    for [d, h, drain, wall] in [[70., 60., 6., 2.4], [130., 120., 14., 4.4]] {
        pot.compare(
            &[
                ("diameter", d),
                ("height", h),
                ("drainage", drain),
                ("wall", wall),
            ],
            &[],
        );
    }
}

const COVER: &str = include_str!("ir_completeness/cover.fcad");

#[test]
fn pulled_gap_rest_and_insertion() {
    use Subject::{AssemblyOrder, Clearance, RestsOn};
    let cover = Case::new(COVER);
    cover.compare(&[("pull", 1.02)], &[]);
    cover.compare(&[("pull", 0.)], &[Clearance]);
    cover.compare(&[("lift", 0.2), ("pull", 0.8)], &[RestsOn]);
    cover.compare(&[("lift", 0.2), ("pull", 0.8), ("travel", 0.21)], &[]);
    cover.compare(&[("approach", 1.)], &[AssemblyOrder]);
    cover.compare(
        &[("lift", 1.), ("approach", 2.)],
        &[Clearance, RestsOn, AssemblyOrder],
    );
    cover.compare(
        &[("lift", 1.), ("approach", 2.), ("stroke", 0.5)],
        &[Clearance, RestsOn],
    );
    cover.compare(&[("stroke", 8.), ("travel", 0.)], &[]);
    for value in [-1., 0., 1000001.] {
        cover.refuses("stroke", value);
    }
    for value in [-1., 1000001.] {
        cover.refuses("travel", value);
    }
    cover.refuses("approach", 0.);
}

#[test]
fn blind_counterbore_and_through_countersink() {
    let cover = Case::new(COVER);
    for (name, value) in [
        ("head_size", 2.),
        ("head_size", 4.),
        ("cone", 75.),
        ("cone", 120.),
        ("seat_depth", 1.),
        ("seat_depth", 3.),
        ("plunge", 5.),
        ("spin", 0.),
        ("spin", 165.),
    ] {
        cover.compare(&[(name, value)], &[]);
    }
    for (name, value) in [
        ("head_size", 1.),
        ("seat_depth", 0.),
        ("seat_depth", 7.),
        ("plunge", 1.),
        ("cone", 0.),
        ("cone", 180.),
    ] {
        cover.refuses(name, value);
    }
}

fn pair(options: &str) -> String {
    format!(
        r#"//! Two blocks
/// Separation
input space: Length = 1mm in 0mm..=2mm
/// Required gap
input wanted: Length = 1mm in -1mm..=2mm
/// Allowed error
input tolerance: Length = 0.1mm in -1mm..=2mm
/// Orientation
input spin: Angle = 60deg in 0deg..=180deg
fn build() -> Result<Design> {{
    let solid = rectangle(width: 6mm, height: 5mm)?.extrude(4mm)?
    let a = part("block-a", solid)?
    let b = part("block-b", solid.moved(X * (6mm + space))?)?
    design(parts: [a,b], {options})
}}"#
    )
}

#[test]
fn exact_clearance() {
    let blocks = Case::new(&pair(
        "fits: [a.clearance(b, gap: wanted, within: tolerance)?]",
    ));
    for d in [0.9, 1.1] {
        blocks.compare(&[("space", d)], &[]);
    }
    blocks.compare(&[("space", 0.)], &[Subject::Clearance]);
    blocks.compare(&[("wanted", 1.11)], &[Subject::Clearance]);
    blocks.compare(&[("wanted", 1.11), ("tolerance", 0.12)], &[]);
    for value in [-1., 0., 1.] {
        blocks.refuses("tolerance", value);
    }
    for value in [-1., 0., 0.1] {
        blocks.refuses("wanted", value);
    }
    let edits = [("space", 0.015), ("wanted", 0.015), ("tolerance", 0.005)];
    assert!(blocks.evaluate(&edits).is_none());
    assert_eq!(
        blocks
            .edit(&edits)
            .rebuild()
            .unwrap()
            .model()
            .open_requirements()
            .count(),
        1
    );
}

#[test]
fn fixed_axis_and_moving_pivot() {
    let text = pair("fits: [rests_on(b,a,down: direction((-wanted,0mm,0mm))?,within: space)?]")
        .replace("part(\"block-a\", solid)", "part(\"block-a\", solid, print: turn(spin, around: axis(through: (space,0mm,0mm), along: Z)).then(turn(spin, around: direction((1mm,2mm,3mm))?)))");
    let blocks = Case::new(&text);
    blocks.compare(&[("spin", 135.), ("space", 0.5)], &[]);
    blocks.compare(&[("wanted", -1.)], &[Subject::RestsOn]);
}

#[test]
fn the_second_insertion_must_clear_the_first() {
    let case = Case::new(
        r#"//! Stack
/// Approach to the top of the stack
input approach: Length = -1mm in -2mm..=2mm
fn build() -> Result<Design> {
    let solid = rectangle(width: 6mm, height: 5mm)?.extrude(4mm)?
    let a = part("block-a", solid)?
    let b = part("block-b", solid.moved(Z * 4mm)?)?
    let c = part("block-c", solid.moved(Z * 8mm)?)?
    let order = assembly_order(base: [a], steps: [
        insert_step(b, -Z, 10mm)?,
        insert_step(c, direction((0mm,0mm,approach))?, 3mm)?,
    ])?
    design(parts: [c,b,a], requirements: [order])
}"#,
    );
    case.compare(&[("approach", -2.)], &[]);
    case.compare(&[("approach", 1.)], &[Subject::AssemblyOrder]);
}

#[test]
fn unsupported_checks_remain_open() {
    for call in [
        "press(a,b)",
        "clearance(a,b,gap: .Sliding)",
        "clearance(a,b,gap: wanted,round_hole: true)",
        "clearance(a,b,gap: wanted,along: X)",
        "clearance(a,b,gap: wanted,around: Y)",
        "rests_on(body_at(a,(0mm,0mm,1mm))?,b)",
        "rests_on(a,part(\"block-b\",solid)?)",
    ] {
        let list = if call.starts_with("assembly_order") {
            "requirements"
        } else {
            "fits"
        };
        let source = Source::new("outside.fcad", pair(&format!("{list}: [{call}?]")));
        let partial = lower(&source, key("model"))
            .unwrap()
            .into_complete()
            .expect_err(call);
        assert!(
            partial
                .omissions()
                .iter()
                .any(|n| n.what == IntentKind::Requirements && n.why.contains(call)),
            "{call}"
        );
        let built = partial.into_partial_model().rebuild().unwrap();
        let open: Vec<_> = built.model().open_requirements().collect();
        assert_eq!(open.len(), 1, "{call}");
        assert!(matches!(open[0].0.check, Check::Outside));
    }
}

#[test]
fn printer_dependent_checks_and_holes_follow_edits() {
    for call in [
        "clearance(a,b,gap: space,pulled: (0mm,0mm,printer.hole(space)))",
        "rests_on(b,a,down: -X,within: printer.hole(space))",
        "assembly_order(base: [a], steps: [insert_step(b,-Z,printer.hole(space))?])",
    ] {
        let list = if call.starts_with("assembly_order") {
            "requirements"
        } else {
            "fits"
        };
        let text = pair(&format!("{list}: [{call}?]"));
        let case = Case::new(&text);
        case.compare(&[("space", 1.5)], &[]);
    }
    let drilled = r#"part("block-a",solid.drill(
        at: (0mm,0mm,4mm),way: -Z,radius: 1mm,head: .Countersink(printer.hole(space),90deg))?)?"#;
    let text = pair("fits: []")
        .replace("part(\"block-a\", solid)?", drilled)
        .replace("space: Length = 1mm", "space: Length = 1.5mm");
    Case::new(&text).compare(&[("space", 1.75)], &[]);
}

#[test]
fn mirrored_print_is_omitted() {
    let text = pair("fits: []").replace(
        "part(\"block-a\", solid)?",
        "part(\"block-a\",solid,print: mirror(GROUND))?",
    );
    let partial = lower(&Source::new("options.fcad", text), key("model"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(partial.omissions().iter().any(|n| n.why.contains("mirror")));
}

#[test]
fn stock_shrinking_below_the_mouth_cannot_silently_shorten_a_head() {
    for head in [
        ".Counterbore(radius: 3mm, depth: 2mm)",
        "DrillHead.Countersink(3mm,90deg)",
    ] {
        let case = Case::new(&format!(
            r#"//! Side drill
/// Stock width
input width: Length = 20mm in 12mm..=20mm
/// Hole radius
input shaft: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {{
    let stock = rectangle(width: width,height: 12mm)?.extrude(8mm)?
    let cut = stock.drill(at: (10mm,0mm,4mm),way: -X,radius: shaft,head: {head})?
    design(parts: [part("block",cut)?])
}}"#
        ));
        case.compare(&[("shaft", 1.5)], &[]);
        for width in [19.99, 14.] {
            let edit = [("width", width)];
            assert!(case.evaluate(&edit).is_none());
            assert!(matches!(
                case.edit(&edit).rebuild(),
                Err(RebuildError::LostHead { .. })
            ));
        }
    }
}

#[test]
fn independent_parts_captures_completely_with_its_authored_reason() {
    let text = pair(r#"requirements: [independent_parts("spares on one plate")?]"#);
    let model = lower(&Source::new("independent.fcad", text), key("model"))
        .unwrap()
        .into_complete()
        .expect("independent_parts should not degrade capture to partial");
    let reqs: Vec<_> = model
        .requirements()
        .filter(|(r, _)| r.check == Check::IndependentParts)
        .collect();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].0.reason, "spares on one plate");
    let built = model.rebuild().unwrap();
    assert_eq!(
        built.model().status(&reqs[0].0.name).unwrap(),
        &Status::Declared
    );
    assert!(built.model().open_requirements().next().is_none());
}

#[test]
fn shared_turn_axes_are_captured_once_even_when_the_term_budget_runs_out() {
    use std::fmt::Write as _;
    use std::time::{Duration, Instant};

    for angle in ["9deg", "lean"] {
        let input = if angle == "lean" {
            "/// Tilt angle\ninput lean: Angle = 9deg in 0deg..=30deg"
        } else {
            ""
        };
        let mut turns = String::from("let d0 = Y\n");
        for i in 0..35 {
            writeln!(
                turns,
                "    let d{} = d{i}.turned({angle}, around: d{i})?",
                i + 1
            )
            .unwrap();
        }
        let text = format!(
            r#"//! Shared rotation axes
{input}
fn build() -> Result<Design> {{
    let a = part("a", box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
    let b = part("b", box(width: 10mm, depth: 10mm, height: 4mm, center: (20mm, 0mm, 2mm))?)?
    {turns}
    design(parts: [a, b], requirements: [assembly_order(base: [a], steps: [insert_step(b, d35, 15mm)?])?])
}}"#
        );
        let start = Instant::now();
        let result = lower(&Source::new("shared.fcad", text), key("model"))
            .unwrap()
            .into_complete();
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "{angle} took {:?}",
            start.elapsed()
        );
        if angle == "lean" {
            assert!(
                result
                    .unwrap_err()
                    .omissions()
                    .iter()
                    .any(|n| n.what == IntentKind::Requirements)
            );
        } else {
            let model = result.unwrap();
            assert!(
                model
                    .requirements()
                    .any(|(req, _)| matches!(req.check, Check::AssemblyOrder { .. }))
            );
            assert!(
                model
                    .rebuild()
                    .unwrap()
                    .model()
                    .open_requirements()
                    .next()
                    .is_none()
            );
        }
    }
}

#[test]
fn chained_direction_turns_stay_bounded_and_constant_chains_stay_complete() {
    let ten_parametric = (0..10).fold("Y".to_owned(), |acc, _| {
        format!("{acc}.turned(lean, around: X)?")
    });
    let parametric_src = format!(
        r#"//! Chained parametric turns
/// Tilt angle
input lean: Angle = 5deg in 0deg..=30deg
fn build() -> Result<Design> {{
    let a = part("block-a", box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
    let b = part("block-b", box(width: 10mm, depth: 10mm, height: 4mm, center: (20mm, 0mm, 2mm))?)?
    let way = {ten_parametric}
    design(
        parts: [a, b],
        requirements: [assembly_order(base: [a], steps: [insert_step(b, way, 15mm)?])?],
    )
}}"#
    );
    let partial = lower(&Source::new("chained.fcad", parametric_src), key("model"))
        .unwrap()
        .into_complete()
        .expect_err("deep parametric turn chain should hit the term limit cleanly");
    assert!(
        partial
            .omissions()
            .iter()
            .any(|n| n.what == IntentKind::Requirements)
    );

    let ten_fixed = (0..10).fold("Y".to_owned(), |acc, _| {
        format!("{acc}.turned(9deg, around: X)?")
    });
    let fixed_src = format!(
        r#"//! Chained constant turns
fn build() -> Result<Design> {{
    let a = part("block-a", box(width: 10mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
    let b = part("block-b", box(width: 10mm, depth: 10mm, height: 4mm, center: (20mm, 0mm, 2mm))?)?
    let way = {ten_fixed}
    design(
        parts: [a, b],
        requirements: [assembly_order(base: [a], steps: [insert_step(b, way, 15mm)?])?],
    )
}}"#
    );
    let model = lower(&Source::new("fixed.fcad", fixed_src), key("model"))
        .unwrap()
        .into_complete()
        .expect("constant turn chain should fold numerically and stay complete");
    let built = model.rebuild().unwrap();
    assert!(built.model().open_requirements().next().is_none());
}
