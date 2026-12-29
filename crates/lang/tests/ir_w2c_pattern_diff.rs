//! Evaluate edited inputs independently of the original, editable plan.
use feruscad::{Design, Printer};
use feruscad_files::parametric::{
    Formula, Key, ParametricModel, PatternLayout, PatternOp, PlannedPattern, Status, Work,
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Error, lower, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

struct Case {
    source: Source,
    model: ParametricModel,
}

impl Case {
    fn new(text: &str) -> Self {
        let source = Source::new("pattern.fcad", text);
        let model = lower(&source, key("model"))
            .unwrap()
            .into_complete()
            .unwrap();
        let case = Self {
            source,
            model: model.rebuild().unwrap().model().clone(),
        };
        assert!(!case.patterns().is_empty());
        case.compare(&[]);
        case
    }

    fn patterns(&self) -> Vec<&PlannedPattern> {
        self.model.parts()[0]
            .single_body()
            .unwrap()
            .then
            .iter()
            .filter_map(|step| match &step.work {
                Work::Pattern(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    fn evaluate(&self, sizes: &[(String, String)]) -> Option<Design> {
        let mut run = capture::run(&Job {
            source: &self.source,
            sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        match run.take_result() {
            BuildOutcome::Design(design) => Some(design),
            BuildOutcome::Refused(_)
            | BuildOutcome::Incomplete(_)
            | BuildOutcome::BrokenRules(_) => None,
        }
    }

    fn compare(&self, edits: &[(&str, f64)]) {
        let mut model = self.model.clone();
        let mut sizes = vec![];
        for &(name, value) in edits {
            let k = key(name);
            let mut q = model.parameters().value(&k).unwrap();
            q.value = value;
            sizes.push((name.to_owned(), q.to_string()));
            model = model.with_parameter(&k, Formula::fixed(q)).unwrap();
            assert!(
                model
                    .requirements()
                    .all(|(_, s)| matches!(s, Status::Invalidated { .. }))
            );
        }
        let design = self
            .evaluate(&sizes)
            .unwrap_or_else(|| panic!("source refused {sizes:?}"));
        let built = model.rebuild().unwrap();
        assert_eq!(built.parts().len(), design.parts().len());
        assert!(built.model().requirements().len() >= 2);
        assert!(
            built
                .model()
                .requirements()
                .all(|(_, s)| matches!(s, Status::Measured))
        );
        for part in design.parts() {
            let actual = built
                .part(&key(part.name().as_str()))
                .unwrap()
                .single_body()
                .unwrap();
            let bodies = part.bodies();
            assert_eq!(bodies.len(), 1);
            let expected = bodies[0].solid().kernel();
            assert!(
                (actual.solid.volume() - expected.volume()).abs() < 1e-5,
                "{sizes:?}"
            );
            let solid = &actual.solid;
            assert!(solid.bounds().low.distance_to(expected.bounds().low) < 1e-6);
            assert!(solid.bounds().high.distance_to(expected.bounds().high) < 1e-6);
            assert!(solid.centroid().distance_to(expected.centroid()) < 1e-6);
            if let Ok(n) = model.parameters().value(&key("screws")) {
                compare_holes(solid, expected, n.value as usize);
            } else {
                assert!(actual.matches_solid(expected), "{sizes:?}");
            }
        }
    }

    fn refuses(&self, input: &str) {
        let k = key(input);
        let range = self.model.parameters().integer_bounds(&k).unwrap();
        for n in [-1., 0., f64::from(*range.end()) + 1., 1.5] {
            assert!(self.evaluate(&[(input.into(), n.to_string())]).is_none());
            assert!(self.model.with_parameter(&k, Formula::number(n)).is_err());
        }
    }
}

#[test]
fn explicit_tools() {
    let case = Case::new(include_str!("ir_completeness/patterns.fcad"));
    let patterns = case.patterns();
    assert_eq!(patterns.len(), 3);
    assert!(matches!(patterns[0].op, PatternOp::Cut(_)));
    assert!(matches!(
        *patterns[0].layout,
        PatternLayout::Linear { centered: true, .. }
    ));
    assert!(matches!(patterns[1].op, PatternOp::Join(_)));
    assert!(matches!(
        *patterns[1].layout,
        PatternLayout::Grid {
            centered: true,
            row_stagger: Some(_),
            ..
        }
    ));
    assert!(matches!(
        *patterns[2].layout,
        PatternLayout::Circular { .. }
    ));
    for n in [3., 6., 8.] {
        case.compare(&[("count", n), ("pitch", 5.5)]);
    }
    case.refuses("count");
}

fn model(expression: &str) -> String {
    let plate = if expression.contains("plate") {
        "    let plate = box(width: 70mm, depth: 50mm, height: 4mm, center: (0mm, 0mm, 2mm))?"
    } else {
        ""
    };
    format!(
        r#"//! Editable array
/// Columns
input cols: Int = 2 in 1..=4
/// Rows
input rows: Int = 1 in 1..=3
/// Spacing
input pitch: Length = 6mm in 5mm..=8mm
fn build() -> Result<Design> {{
    let seed = cylinder(radius: 1mm, height: 6mm, at: (0mm, 0mm, -1mm))?
{plate}
    let made = {expression}
    design(parts: [part("test", made)?])
}}"#
    )
}

#[test]
fn grid_body() {
    let case = Case::new(&model(
        "seed.grid(cols, rows, step_x: (pitch, 0mm, 0mm), step_y: (0mm, pitch, 0mm), centered: true, row_stagger: pitch / 2)?",
    ));
    assert!(matches!(case.patterns()[0].op, PatternOp::Body));
    case.compare(&[("cols", 4.), ("rows", 3.), ("pitch", 7.)]);
    case.compare(&[("cols", 1.), ("rows", 2.)]);
    case.refuses("cols");
    case.refuses("rows");
}

#[test]
fn folds_and_comprehensions() {
    for (expr, join) in [
        (
            "for i in 0..cols with stock = plate { stock.cut(seed.moved((pitch * i, 0mm, 0mm))?)? }",
            false,
        ),
        (
            "for i in 0..cols with stock = plate { stock.join(seed.moved((pitch * i, 0mm, 0mm))?)? }",
            true,
        ),
        (
            "plate.join_all(for i in 0..cols { seed.moved(X * (pitch * i))? })?",
            true,
        ),
        (
            "for j in 0..rows with stock = plate { let y = pitch * j\n for i in 0..cols with row = stock { row.cut(seed.moved((pitch * i, y, 0mm))?)? } }",
            false,
        ),
    ] {
        let case = Case::new(&model(expr));
        assert_eq!(case.patterns().len(), 1);
        assert_eq!(matches!(case.patterns()[0].op, PatternOp::Join(_)), join);
        case.compare(&[("cols", 4.), ("rows", 3.), ("pitch", 7.)]);
        case.compare(&[("cols", 1.), ("rows", 2.)]);
    }
}

#[test]
fn rotated_body() {
    let text = model(
        "join_all(for i in 0..cols { seed.moved(turn(10deg + i * (360deg / cols), around: Z))? })?",
    )
    .replace("(0mm, 0mm, -1mm)", "(pitch, 0mm, -1mm)");
    let case = Case::new(&text);
    assert!(matches!(case.patterns()[0].op, PatternOp::Body));
    assert!(matches!(
        *case.patterns()[0].layout,
        PatternLayout::Circular { .. }
    ));
    case.compare(&[("cols", 4.), ("pitch", 8.)]);
    case.compare(&[("cols", 3.)]);
}

#[test]
fn drawer_organizer() {
    let case = Case::new(include_str!(
        "../../../site/demos/drawer-organizer/model.fcad"
    ));
    case.compare(&[("cols", 1.), ("rows", 1.)]);
    case.compare(&[("cols", 4.), ("rows", 3.), ("wall", 3.), ("width", 180.)]);
    case.refuses("rows");
}

#[test]
fn parts_tray() {
    let case = Case::new(include_str!("../../../models/ladder/parts-tray.fcad"));
    case.compare(&[("columns", 1.), ("rows", 1.)]);
    case.compare(&[("columns", 6.), ("rows", 4.)]);
    case.refuses("columns");
}

#[test]
fn flanged_hub() {
    let case = Case::new(include_str!("../../../models/ladder/flanged-hub.fcad"));
    assert!(matches!(
        *case.patterns()[0].layout,
        PatternLayout::Circular { .. }
    ));
    for n in 3..=8 {
        case.compare(&[("screws", n.into())]);
    }
    case.refuses("screws");
}

fn omitted(source: &str) {
    match lower(&Source::new("unsupported.fcad", source), key("test")) {
        Ok(c) => assert!(!c.into_complete().unwrap_err().omissions().is_empty()),
        Err(Error::Model(_, notes)) => assert!(notes.iter().any(|n| n.outcome.is_loss())),
        other => panic!("{other:?}"),
    }
}

#[test]
fn unsupported_repetitions() {
    let grille = include_str!("../../../models/ladder/honeycomb-grille.fcad");
    let source = Source::new("grille", grille);
    let plan = lower(&source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap();
    Case {
        source,
        model: plan.rebuild().unwrap().model().clone(),
    }
    .compare(&[("rings", 2.)]);
    omitted(&grille.replace("1..=3", "1..=1000"));
    for body in [
        "seed.moved((pitch * (i * i), 0mm, 0mm))?",
        "seed.moved((pitch * (i % 2), 0mm, 0mm))?",
        "if i == 0 { seed } else { seed.moved((pitch * i, 0mm, 0mm))? }",
        "let _ = circle(radius: 1mm)?\n seed.moved((pitch * i, 0mm, 0mm))?",
        "cylinder(radius: (i + 1) * 1mm, height: 5mm, at: (pitch * i, 0mm, 0mm))?",
    ] {
        omitted(&model(&format!(
            "plate.cut_all(for i in 0..cols {{ {body} }})?"
        )));
    }
    let fold = model(
        "for i in 0..cols with stock = plate { stock.cut(seed.moved((pitch * i, 0mm, 0mm))?)? }",
    );
    omitted(&fold.replace("1..=4", "0..=4"));
    omitted(&fold.replace("1..=4", "1..=257"));
    omitted(
        &model("seed.grid(cols, rows, step_x: (pitch, 0mm, 0mm), step_y: (0mm, pitch, 0mm))?")
            .replace("1..=4", "1..=100"),
    );
    omitted(&model(
        "seed.row(count: cols % 2 + 1, step: (pitch, 0mm, 0mm))?",
    ));
}

#[test]
fn integer_checks_follow_edits() {
    use feruscad_files::parametric::{Check, Limit};
    let text = model("seed.row(count: cols + 1, step: (pitch, 0mm, 0mm))?").replace(
        "    let made",
        "    ensure(cols <= 3, \"too many columns\")?\n    let made",
    );
    let case = Case::new(&text);
    let cols = key("cols");
    assert_eq!(
        case.model.parameters().integer_bounds(&cols),
        Some(&(1..=4))
    );
    for (limit, end) in [(Limit::GreaterOrEqual, 1.), (Limit::LessOrEqual, 4.)] {
        let check = Check::Formula {
            left: Formula::of(&cols),
            limit,
            right: Formula::number(end),
        };
        assert!(case.model.requirements().any(|(r, _)| r.check == check));
    }
    case.compare(&[("cols", 3.), ("pitch", 7.)]);
    case.compare(&[("cols", 1.)]);
    assert!(case.evaluate(&[("cols".into(), "4".into())]).is_none());
    let built = case
        .model
        .with_parameter(&cols, Formula::number(4.))
        .unwrap()
        .rebuild()
        .unwrap();
    let failures: Vec<_> = built.model().open_requirements().collect();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].0.reason, "too many columns");
    assert!(matches!(failures[0].1, Status::Failed { .. }));
}

// Rotating a cylinder rotates its tessellation. For five and seven screws,
// coincident analytic walls have different triangle edges. Compare every
// exact cylindrical hole, including its axis, radius and axial extent.
fn compare_holes(actual: &feruscad_kernel::Solid, expected: &feruscad_kernel::Solid, count: usize) {
    use feruscad_kernel::{Solid, Surface, v3};
    fn holes(solid: &Solid) -> Vec<feruscad_kernel::V3> {
        let topology = solid.topology().unwrap();
        topology
            .faces()
            .iter()
            .filter_map(|f| {
                let Surface::Cylinder {
                    axis,
                    radius,
                    hollow: true,
                } = f.surface()
                else {
                    return None;
                };
                if (radius - 1.7).abs() > 1e-8 {
                    return None;
                }
                assert!(f.is_exact());
                assert!((axis.direction.vector().z.abs() - 1.).abs() < 1e-8);
                assert!(f.bounds().low.z.abs() < 1e-8);
                assert!((f.bounds().high.z - 6.).abs() < 1e-8);
                Some(v3(axis.through.x, axis.through.y, 0.))
            })
            .collect()
    }
    let a = holes(actual);
    let b = holes(expected);
    assert_eq!(a.len(), count);
    assert_eq!(b.len(), count);
    for p in a {
        assert!(b.iter().any(|q| p.distance_to(*q) < 1e-8));
    }
}
