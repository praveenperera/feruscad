//! Shared IR fidelity, measured without a destination format or a CAD application
#[path = "ir_completeness/corpus.rs"]
mod corpus;
#[path = "ir_completeness/fixtures.rs"]
mod fixtures;
#[path = "ir_completeness/motion_surfaces.rs"]
mod motion_surfaces;
#[path = "ir_completeness/rebuild.rs"]
mod rebuild;
#[path = "ir_completeness/registry.rs"]
mod registry;
#[path = "ir_completeness/rule.rs"]
mod rule;

use std::path::Path;

use feruscad::{ConstructionClass, Design, Part, Point3, PointIn, Printer, mm};
use feruscad_files::parametric::{
    FirstWork, Formula, IntentKind, Key, ModelError, Operand, Origin, Outcome, ParametricModel,
    Rebuilt, Status, StepOrigin, Transfer, Work,
};
use feruscad_lang::{
    BuildOutcome, FileName, Job, capture,
    parametric::{Capture, Error, lower_part_with_context, lower_with_context, part_key},
    source::{Source, Span},
};
use feruscad_units::Quantity;

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn beside(source: &Source) -> impl Fn(FileName<'_>) -> std::io::Result<Vec<u8>> {
    let path = root().join(source.name());
    move |file| match file {
        FileName::OfModel(name) => std::fs::read(path.parent().unwrap().join(name)),
        FileName::OfCaller(_) => panic!("no file overrides in the baseline"),
    }
}

fn lower(source: &Source, name: Key) -> Result<Capture, Error> {
    lower_with_context(source, name, &Printer::unmeasured(), &beside(source))
}

fn lower_part(source: &Source, name: Key, part: Key) -> Result<Capture, Error> {
    lower_part_with_context(source, name, part, &Printer::unmeasured(), &beside(source))
}

fn evaluate(source: &Source, sizes: &[(String, String)]) -> Design {
    let mut outcome = capture::run(&Job {
        source,
        sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &beside(source),
    })
    .unwrap_or_else(|errors| panic!("{}: {errors:?}", source.name()));
    match outcome.take_result() {
        BuildOutcome::Design(design) => design,
        other => panic!("{} {sizes:?}: {other:?}", source.name()),
    }
}

fn selected<'a>(design: &'a Design, name: &str) -> &'a Part {
    design
        .parts()
        .iter()
        .find(|p| p.name().as_str() == name)
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn compare(plan: &Rebuilt, expected: &Part) {
    compare_shape(plan, expected);
    assert!(
        same_placement(plan, expected),
        "{}: placement changed",
        expected.name()
    );
}

fn same_placement(plan: &Rebuilt, expected: &Part) -> bool {
    let name = key(expected.name().as_str());
    let occurrence = plan.placed().iter().find(|p| p.name == name).unwrap();
    assert_eq!(plan.parts()[occurrence.part].name, name);
    // four independent points distinguish every rigid transform, even on a sphere
    let frame = expected.to_assembly_frame();
    [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)]
        .into_iter()
        .all(|(x, y, z)| {
            let p = Point3::new(mm(x), mm(y), mm(z));
            let target = frame.apply_point(PointIn::new(p)).point();
            occurrence.place.point(p.into()).distance_to(target.into()) < 1e-6
        })
}

fn compare_shape(plan: &Rebuilt, expected: &Part) {
    let name = expected.name().as_str();
    let part = plan
        .part(&key(name))
        .unwrap_or_else(|| panic!("lost {name}"));
    if let Some(print) = part.print {
        use feruscad_kernel::{V3, v3};
        let bed = expected.to_bed_frame().unwrap();
        let mut lift = None;
        for (x, y, z) in [(0., 0., 0.), (1., 0., 0.), (0., 1., 0.), (0., 0., 1.)] {
            let p = Point3::new(mm(x), mm(y), mm(z));
            let target = V3::from(bed.apply_point(PointIn::new(p)).point());
            let delta = target - print.point(p.into());
            let shift = lift.get_or_insert(v3(0., 0., delta.z));
            assert!(
                (delta - *shift).len() < 1e-6,
                "{name}: print orientation changed"
            );
        }
    }
    let stock = expected.bodies();
    assert_eq!(
        part.body_count(),
        stock.len(),
        "{name}: body count mismatch ({} vs {})",
        part.body_count(),
        stock.len()
    );
    for (body, expected_body) in part.bodies().zip(stock) {
        let solid = expected_body.solid();
        let bounds = body.solid.bounds();
        for (actual, target) in [
            (bounds.low, solid.bounds().low()),
            (bounds.high, solid.bounds().high()),
        ] {
            assert!(
                (actual - feruscad_kernel::V3::from(target)).len() < 1e-5,
                "{name}/{}: {actual:?} vs {target:?}",
                body.name
            );
        }
        let actual = body.solid.volume();
        let target = solid.volume().in_mm3();
        assert!(
            target > 0. && (actual - target).abs() < 1e-5,
            "{name}/{}: volume {actual} vs {target}",
            body.name
        );
        // matches_solid also checks centroid and both directions of the solid difference
        assert!(body.matches_solid(solid.kernel()), "{name}: solid mismatch");
    }
}

fn edit(plan: &Rebuilt, input: &Key, value: Quantity) -> Rebuilt {
    let before = plan.model();
    assert_ne!(before.parameters().value(input).unwrap(), value);
    let affected = before.affected_by(input).unwrap();
    assert!(
        affected.requirements.len() >= 2,
        "{input}: missing input bounds"
    );
    let updated = before.with_parameter(input, Formula::fixed(value)).unwrap();
    assert_eq!(updated.requirements().len(), before.requirements().len());
    for (requirement, status) in before.requirements() {
        if *status == Status::Declared {
            assert_eq!(
                updated.status(&requirement.name).unwrap(),
                &Status::Declared
            );
            continue;
        }
        let held = matches!(status, Status::Measured);
        assert!(
            matches!(updated.status(&requirement.name).unwrap(),
            Status::Invalidated { held_before, .. } if *held_before == held),
            "{input}: {status:?}"
        );
    }
    let after = updated.rebuild().unwrap();
    assert_eq!(after.model().parameters().value(input).unwrap(), value);
    for (_, status) in after.model().requirements() {
        assert!(
            matches!(
                status,
                Status::Declared | Status::Measured | Status::Failed { .. }
            ),
            "{input}: {status:?}"
        );
    }
    after
}

fn check_edit(source: &Source, plan: &Rebuilt, input: &str, value: Quantity) -> Rebuilt {
    let updated = edit(plan, &key(input), value);
    compare_at(source, &updated, input, value);
    assert_eq!(
        updated.model().open_requirements().count(),
        0,
        "{input} = {value}"
    );
    updated
}

fn compare_at(source: &Source, plan: &Rebuilt, input: &str, value: Quantity) {
    let independent = evaluate(source, &[(input.to_owned(), value.to_string())]);
    for part in plan.parts() {
        let expected = independent
            .parts()
            .iter()
            .find(|p| key(p.name().as_str()) == part.name)
            .unwrap();
        compare(plan, expected);
    }
}

#[derive(Debug)]
struct Omission {
    kind: IntentKind,
    outcome: Outcome,
    span: Option<Span>,
    /// Finished faces from a file have no line
    line: Option<usize>,
    text: String,
}

impl Omission {
    fn parse(source: &Source, transfer: &Transfer) -> Self {
        if transfer.origin == Origin::Imported {
            return Self {
                kind: transfer.what,
                outcome: transfer.outcome,
                span: None,
                line: None,
                text: transfer.why.clone(),
            };
        }
        // lower exposes the line and verbatim fragment, without byte offsets
        let (line, text) = transfer
            .why
            .strip_prefix("line ")
            .and_then(|s| s.split_once(": "))
            .unwrap_or_else(|| {
                panic!(
                    "{}: missing source location for {transfer:?}",
                    source.name()
                )
            });
        let line: usize = line.parse().unwrap();
        let candidates: Vec<_> = source
            .text()
            .match_indices(text)
            .map(|(start, _)| Span::new(start, start + text.len()))
            .filter(|span| source.place(span.start).line == line)
            .collect();
        let span = match candidates.as_slice() {
            // a fixed selection names its input instead of quoting the source
            [] if transfer.outcome == Outcome::Fixed => None,
            [] => panic!("{}: unmatched {transfer:?}", source.name()),
            [only] => Some(*only),
            // an input name can also appear in its default file path
            _ => capture::with_syntax(source, |syntax| {
                syntax
                    .inputs()
                    .find(|(name, span, _)| *name == text && candidates.contains(span))
                    .map(|(_, span, _)| span)
            })
            .unwrap(),
        };
        Self {
            kind: transfer.what,
            outcome: transfer.outcome,
            span,
            line: Some(line),
            text: text.to_owned(),
        }
    }
}

enum Fidelity {
    CompleteEditableIr,
    PartialEditableIr(Vec<Omission>),
    GenuineFixedOnly,
    CaptureFailed(ModelError, Vec<Omission>),
}

enum Replay {
    Editable(Rebuilt),
    FixedOnly(Rebuilt),
}

fn check_authored_operand(tool: &Operand) {
    match tool {
        Operand::Prism { .. } | Operand::Mechanical(_) | Operand::Shape(_) => {}
        Operand::Construction(inner) => {
            match &inner.first.work {
                FirstWork::Mechanical(_) | FirstWork::Shape(_) => {}
                FirstWork::Pad { origin, .. } => assert_eq!(*origin, StepOrigin::Authored),
                FirstWork::Imported(_) => {
                    panic!("{}: frozen operand in authored Boolean", inner.name)
                }
            }
            for step in &inner.then {
                assert_eq!(step.origin, StepOrigin::Authored);
                if let Work::Boolean { tool, .. } = &step.work {
                    check_authored_operand(tool);
                }
            }
        }
    }
}

fn replay(model: &ParametricModel, expected: &[Part]) -> Replay {
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(model.parts().len(), expected.len());
    assert_eq!(rebuilt.placed().len(), expected.len());
    assert!(!expected.is_empty());
    let mut editable = false;
    for part in expected {
        let name = key(part.name().as_str());
        let definition = model.parts().iter().find(|p| p.name == name).unwrap();
        let replay = rebuilt.part(&name).unwrap();
        editable |= definition.first_recipe().is_some();
        assert_eq!(definition.body_count(), part.bodies().len());
        assert_eq!(replay.body_count(), definition.body_count());
        for ((body_def, body_rebuilt), expected_body) in
            definition.bodies().zip(replay.bodies()).zip(part.bodies())
        {
            match &body_def.first.work {
                FirstWork::Mechanical(_) | FirstWork::Shape(_) => editable = true,
                FirstWork::Pad { origin, .. } => {
                    assert_eq!(*origin, StepOrigin::Authored);
                    editable = true;
                }
                FirstWork::Imported(_) => {
                    assert_eq!(
                        expected_body.solid().construction().class(),
                        ConstructionClass::Imported,
                        "{name}/{}: authored stock was frozen",
                        body_def.name
                    );
                }
            }
            for feature in &body_def.then {
                assert_eq!(feature.origin, StepOrigin::Authored);
                match &feature.work {
                    Work::Boolean { tool, .. } => {
                        check_authored_operand(tool);
                        editable = true;
                    }
                    Work::Pattern(_)
                    | Work::Move(_)
                    | Work::Pad { .. }
                    | Work::Pocket { .. }
                    | Work::Round { .. }
                    | Work::Chamfer { .. } => editable = true,
                }
            }
            assert_eq!(body_rebuilt.stage_count(), 1 + body_def.then.len());
            assert!(
                body_rebuilt
                    .stage_solid(body_rebuilt.stage_count())
                    .is_none()
            );
        }
        compare(&rebuilt, part);
    }
    if !editable {
        return Replay::FixedOnly(rebuilt);
    }
    assert_eq!(rebuilt.model().open_requirements().count(), 0);
    Replay::Editable(rebuilt)
}

fn verify_edits(source: &Source, rebuilt: &Rebuilt) {
    let edits: Vec<_> = capture::with_syntax(source, |syntax| {
        syntax
            .inputs()
            .filter_map(|(name, _, range)| Some((name.to_owned(), range?)))
            .collect()
    })
    .unwrap();
    for (input, [default, low, high]) in edits {
        let end = if high != default { high } else { low };
        if end != default {
            let mut next = default;
            next.value = default.value.midpoint(default.value.midpoint(end.value));
            if let Ok(value) = rebuilt.model().parameters().value(&key(&input)) {
                assert_eq!(value, default);
                check_edit(source, rebuilt, &input, next);
            } else {
                // a pruned sibling input must leave every selected solid unchanged
                compare_at(source, rebuilt, &input, next);
            }
        }
    }
}

fn compare_retained(source: &Source, expected: &[Part], plan: &Rebuilt, notes: &[Transfer]) {
    assert!(!plan.parts().is_empty());
    let has_mate_loss = notes
        .iter()
        .any(|note| note.what == IntentKind::Mates && note.outcome.is_loss());
    for retained in plan.parts() {
        let part = expected
            .iter()
            .find(|part| key(part.name().as_str()) == retained.name)
            .unwrap();
        // lowering tags source losses as model-wide even for one part. Reuse its
        // selection filter for per-part placement losses; whole-design mate losses
        // apply to the assembly even though single-part capture summarizes the
        // mates list with a different note
        let mut places = notes
            .iter()
            .filter(|note| note.what == IntentKind::Places && note.outcome.is_loss())
            .peekable();
        let disclosed = has_mate_loss
            || (places.peek().is_some()
                && match lower_part(source, key("model"), retained.name.clone()) {
                    Ok(Capture::Partial(scoped)) => {
                        places.any(|note| scoped.omissions().contains(note))
                    }
                    Ok(Capture::Complete(_)) => false,
                    Err(error) => panic!("cannot check placement of {}: {error:?}", retained.name),
                });
        if disclosed {
            compare_shape(plan, part);
        } else {
            compare(plan, part);
        }
    }
}

fn measure(source: &Source, expected: &[Part], capture: Result<Capture, Error>) -> Fidelity {
    let losses = |notes: &[Transfer]| {
        notes
            .iter()
            .map(|note| Omission::parse(source, note))
            .collect()
    };
    match capture {
        Ok(Capture::Complete(model)) => match replay(&model, expected) {
            Replay::Editable(rebuilt) => {
                verify_edits(source, &rebuilt);
                Fidelity::CompleteEditableIr
            }
            Replay::FixedOnly(_) => Fidelity::GenuineFixedOnly,
        },
        Ok(Capture::Partial(partial)) => {
            let notes = partial.omissions().to_vec();
            let model = partial.into_partial_model();
            if notes.iter().all(|note| note.origin == Origin::Imported) {
                return match replay(&model, expected) {
                    Replay::Editable(rebuilt) => {
                        verify_edits(source, &rebuilt);
                        Fidelity::PartialEditableIr(losses(&notes))
                    }
                    Replay::FixedOnly(_) => Fidelity::GenuineFixedOnly,
                };
            }
            let rebuilt = model.rebuild().unwrap();
            compare_retained(source, expected, &rebuilt, &notes);
            Fidelity::PartialEditableIr(losses(&notes))
        }
        Err(Error::Model(error, notes)) => Fidelity::CaptureFailed(error, losses(&notes)),
        Err(error) => panic!("{}: {error:?}", source.name()),
    }
}
