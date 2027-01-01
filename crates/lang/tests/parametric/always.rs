//! A captured requirement holds for every design that the model accepts
use feruscad::Printer;
use feruscad_files::parametric::{Check, Edit, Formula, Limit, ParametricModel};
use feruscad_lang::{BuildOutcome, Job, parametric::Capture, source::Source};

use super::{capture, k};

/// What a construct does with a step that may fail
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// The capture proves that it holds for every accepted design
    Proven,
    /// Some accepted design breaks it
    Skippable,
    /// It always holds, and the capture does not see that
    Missed,
}
use Step::{Missed, Proven, Skippable};

/// `STEP` stands for a call that fails unless `a` is more than `b` by a limit
const CONSTRUCTS: &[(Step, &str)] = &[
    // statements and names
    (Proven, "let _own = STEP?"),
    (Proven, "let gap = STEP\n    let _own = gap?"),
    (Proven, "let _own = { let gap = STEP\n gap }?"),
    (Proven, "let (_own, _other) = (STEP?, 2mm)"),
    (
        Proven,
        "if a < 6mm { return Err(fault(\"small\")) }\n    let _own = STEP?",
    ),
    (Skippable, "let _own = STEP"),
    (Skippable, "let _own = { let gap = STEP\n gap }"),
    (
        Skippable,
        "if a < 15mm { return design(parts: [part(\"small\", box(width: a, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?)?]) }\n    let _own = STEP?",
    ),
    (
        Skippable,
        "let gap = STEP\n    if a < 15mm { return design(parts: [part(\"small\", box(width: a, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?)?]) }\n    let _own = gap?",
    ),
    // operators
    (Proven, "let _own = STEP? > 1mm && a > 15mm"),
    (Proven, "let _own = STEP? > 1mm || a > 15mm"),
    (Proven, "let _own = true && STEP? > 1mm"),
    (Proven, "let _own = false || STEP? > 1mm"),
    (Proven, "let _own = a > 1mm && STEP? > 1mm"),
    (Proven, "let _own = 2 * -STEP? + 1mm"),
    (Skippable, "let _own = a > 15mm && STEP? > 1mm"),
    (Skippable, "let _own = a < 15mm || STEP? > 1mm"),
    (
        Skippable,
        "let _own = a < 15mm || { let gap = STEP?\n gap > 1mm }",
    ),
    (Skippable, "let _own = false && STEP? > 1mm"),
    (Skippable, "let _own = more && STEP? > 1mm"),
    (
        Skippable,
        "let gap = STEP\n    let _own = a > 25mm && gap? > 1mm",
    ),
    (
        Skippable,
        "let gap = STEP\n    let _own = a < 15mm || gap? > 1mm",
    ),
    // conditions of a step
    (Proven, "require STEP? > 0.5mm"),
    (Proven, "require a > 1mm && STEP? > 0.5mm"),
    (
        Proven,
        "require (if a > 1mm { STEP? } else { 2mm }) > 0.5mm && (a < 1mm || STEP? > 0.5mm)",
    ),
    (Skippable, "require a < 15mm || STEP? > 0.5mm"),
    // branches
    (Proven, "let _own = if STEP? > 2mm { 1mm } else { 2mm }"),
    (Proven, "let _own = if a > 1mm { STEP? } else { 2mm }"),
    (Proven, "let _own = if a < 1mm { 2mm } else { STEP? }"),
    (Proven, "let _own = if more { STEP? } else { 2mm }"),
    (
        Proven,
        "let _own = if more { if more { STEP? } else { 1mm } } else { 2mm }",
    ),
    (
        Missed,
        "let _own = if a > 15mm { STEP? } else { STEP? + 1mm }",
    ),
    (Skippable, "let _own = if a > 15mm { STEP? } else { 2mm }"),
    (Skippable, "let _own = if more { 2mm } else { STEP? }"),
    (
        Skippable,
        "let _own = if more { Some(STEP?) } else { None }",
    ),
    (
        Skippable,
        "let gap = STEP\n    let _own = if a > 25mm { gap? } else { 2mm }",
    ),
    // matches
    (
        Proven,
        "let _own = match STEP { Ok(own) => own, Err(why) => return Err(why) }",
    ),
    (
        Proven,
        "let _own = match same(a) { Ok(own) => own + STEP?, Err(why) => return Err(why) }",
    ),
    (
        Proven,
        "let _own = match STEP? > 2mm { true => 1mm, false => 2mm }",
    ),
    (
        Skippable,
        "let _own = match STEP { Ok(own) => own, Err(_) => 2mm }",
    ),
    (
        Skippable,
        "let _own = match same(b - 10mm) { Ok(_) => STEP?, Err(_) => 2mm }",
    ),
    (
        Skippable,
        "let _own = match same(b - 10mm) { Ok(_) => Ok(STEP?), Err(why) => Err(why) }",
    ),
    (
        Skippable,
        "let _own = match size { Small => 2mm, Large => STEP? }",
    ),
    (
        Skippable,
        "let _own = match size { Small => STEP?, Large => 2mm }",
    ),
    (
        Skippable,
        "let _own = match more { true => STEP?, false => 2mm }",
    ),
    // loops
    (Proven, "let _own = for _ in 0..2 { STEP? }"),
    (Proven, "let _own = for _ in 0..2 if a > 1mm { STEP? }"),
    (Proven, "let _own = for _ in 0..1 if STEP? > 1mm { 1mm }"),
    (Proven, "let _own = for x in [STEP?, 2mm] { x }"),
    (
        Proven,
        "let _own = for _ in 0..0 with all = STEP? { all + 1mm }",
    ),
    (
        Proven,
        "let _own = for _ in 0..1 with all = 0mm { let gap = STEP\n all + gap? }",
    ),
    (Proven, "for _ in 0..1 { require STEP? > 0.5mm }"),
    (Skippable, "let _own = for _ in 0..0 { STEP? }"),
    (Skippable, "let _own = for _ in 0..2 if a > 15mm { STEP? }"),
    (
        Skippable,
        "let _own = for _ in 0..2 if a > 15mm && STEP? > 1mm { 1mm }",
    ),
    (Skippable, "let _own = for _ in 0..count { STEP? }"),
    (
        Skippable,
        "let _own = for _ in 0..count with all = 0mm { all + STEP? }",
    ),
    (Skippable, "let _own = for i in 0..count { [STEP? * i] }"),
    (
        Skippable,
        "let gap = STEP\n    let _own = for _ in 0..count { gap? }",
    ),
    (Skippable, "for _ in 0..count { require STEP? > 0.5mm }"),
    // values inside of others
    (Proven, "let _own = [STEP?, 2mm]"),
    (Proven, "let _own = (STEP?, 2mm).x"),
    (Proven, "let _own = [1mm, STEP?][0]"),
    (Proven, "let _own = Pair(one: 1mm, other: STEP?)"),
    (Missed, "let _own = Some(STEP?)"),
    (Proven, "let _own = dbg(STEP?)"),
    (Proven, "let _own = \"{STEP? / 1mm}\""),
    (Skippable, "let _own = [STEP]"),
    (Skippable, "let _own = Some(STEP)"),
    // functions of the model, of the SDK and of the language
    (Proven, "let _own = same(STEP?)?"),
    (Proven, "let _own = same(STEP?)"),
    (
        Proven,
        "let _own = box(width: STEP?, depth: 5mm, height: 5mm, center: (0mm, 0mm, 0mm))?",
    ),
    (Proven, "let _own = STEP?.max(2mm)"),
    (Proven, "let _own = max(2mm, STEP?)"),
    (Proven, "let _own = (1mm).clamp(0mm, STEP?)"),
    (Proven, "ensure(STEP? > 0.5mm, \"wide\")?"),
    (Missed, "let _own = Some(STEP?).or(2mm)"),
    (Skippable, "let _own = same_of(STEP)"),
    (Skippable, "ensure(a > 1mm, \"not {STEP? / 1mm}\")?"),
    (
        Skippable,
        "let gap = STEP\n    ensure(a > 1mm, \"not {gap? / 1mm}\")?",
    ),
    (Skippable, "let _own = Some(a).or(STEP?)"),
    (
        Skippable,
        "let gap = STEP\n    let some: Option<Length> = Some(a)\n    let _own = some.or(gap?)",
    ),
    (
        Skippable,
        "let _own = Some(a).ok_or(\"not {STEP? / 1mm}\")?",
    ),
    (
        Skippable,
        "let gap = STEP\n    let _own = Some(a).ok_or(\"not {gap? / 1mm}\")?",
    ),
    (
        Skippable,
        "let _own = [a].first().ok_or(\"not {STEP? / 1mm}\")?",
    ),
];

fn program(lines: &str) -> String {
    format!(
        r#"//! Plate beside a step that may fail
enum Size {{ Small, Large }}
struct Pair {{ one: Length, other: Length }}
/// One side
input a: Length = 20mm in 5mm..=30mm
/// Other side
input b: Length = 8mm in 5mm..=30mm
/// Whether there is more to it
input more: Bool = true
/// How often
input count: Int = 2 in 0..=3
/// Which one
input size: Size = .Small
fn near(a: Length, b: Length) -> Result<Length> {{
    require a - b >= 1mm, "apart"
    Ok(a - b)
}}
fn coil(a: Length, b: Length) -> Result<Length> {{
    let own = compression_spring(wire: 1mm, coil: 16mm, turns: 5, rise: .Pitch(a - b))?
    Ok(own.solid_length())
}}
fn closed(own: Spring) -> Length {{ own.solid_length() }}
fn wound(a: Length, b: Length) -> Result<Length> {{
    let own = compression_spring(wire: 1mm, coil: 16mm, turns: 5, rise: .Pitch(a - b))?
    Ok(closed(own))
}}
fn same(own: Length) -> Result<Length> {{
    require own > 0mm
    Ok(own)
}}
fn same_of(own: Result<Length>) -> Result<Length> {{ own }}
fn build() -> Result<Design> {{
    {lines}
    design(parts: [part("plate", box(width: a, depth: 20mm, height: b, center: (0mm, 0mm, 0mm))?)?])
}}"#
    )
}

/// Values of `a`, `b`, `more`, `count` and `size`
type State = (f64, f64, bool, i32, &'static str);

/// On both sides of the limit, with each way through the constructs
const STATES: [State; 9] = [
    (20., 8., true, 2, "Small"),
    (20., 8., false, 0, "Large"),
    (20., 19.5, true, 2, "Small"),
    (20., 19.5, false, 2, "Small"),
    (26., 28., true, 0, "Large"),
    (10., 8., true, 1, "Large"),
    (10., 9.5, true, 2, "Small"),
    (10., 12., false, 3, "Large"),
    (7., 9., true, 1, "Small"),
];

fn is_accepted(source: &Source, (a, b, more, count, size): State) -> bool {
    let sizes = [
        ("a", format!("{a}mm")),
        ("b", format!("{b}mm")),
        ("more", more.to_string()),
        ("count", count.to_string()),
        ("size", size.to_string()),
    ]
    .map(|(name, value)| (name.to_owned(), value));
    let mut outcome = feruscad_lang::run(&Job {
        source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    });
    match outcome.take_result() {
        BuildOutcome::Design(_) => true,
        BuildOutcome::BrokenRules(_) | BuildOutcome::Refused(_) => false,
        BuildOutcome::Incomplete(problems) => panic!("{}: {problems:?}", source.text()),
    }
}

/// The model with these values, unless it was only captured for another selection
fn edited(model: &ParametricModel, (a, b, more, count, size): State) -> Option<ParametricModel> {
    let selected = [("more", more.to_string()), ("size", size.to_string())];
    let choices = model.parameters().choices();
    let choices: Vec<_> = choices
        .map(|(name, labels, _)| (name.clone(), labels.to_vec()))
        .collect();
    let mut edits = vec![];
    for (name, label) in selected {
        let (_, labels) = choices.iter().find(|(own, _)| *own == k(name))?;
        labels.contains(&label).then_some(())?;
        edits.push(Edit::Choice(k(name), label));
    }
    edits.push(Edit::Parameter(k("a"), Formula::mm(a)));
    edits.push(Edit::Parameter(k("b"), Formula::mm(b)));
    edits.push(Edit::Parameter(k("count"), Formula::number(count.into())));
    Some(model.with_edits(&edits).unwrap())
}

/// The captured comparisons of sizes that are about both sides
fn proofs(model: &ParametricModel) -> Vec<[Formula; 2]> {
    let both = [k("a"), k("b")];
    let all = model
        .requirements()
        .filter_map(|(own, _)| match &own.check {
            Check::Formula { left, limit, right } => {
                let mut names = left.parameters();
                names.extend(right.parameters());
                both.iter()
                    .all(|name| names.contains(name))
                    .then(|| match limit {
                        Limit::GreaterOrEqual | Limit::Greater => [left.clone(), right.clone()],
                        other => panic!("{other:?}"),
                    })
            }
            _ => None,
        });
    all.collect()
}

fn every_construct(call: &str) {
    let mut wrong = vec![];
    for (step, lines) in CONSTRUCTS {
        let text = program(&lines.replace("STEP", call));
        let source = Source::new("plate.fcad", text.as_str());
        let model = match capture(&text) {
            Capture::Complete(model) => model,
            Capture::Partial(partial) => partial.into_partial_model(),
        };
        let found = proofs(&model);
        if found.is_empty() == (*step == Proven) {
            wrong.push(format!("not {step:?}: {lines}\n{found:?}"));
        }
        let mut is_broken = false;
        for state in STATES {
            if !is_accepted(&source, state) {
                continue;
            }
            is_broken |= state.0 - state.1 < 1.;
            let Some(own) = edited(&model, state) else {
                continue;
            };
            for [more, less] in proofs(&own) {
                let value = |of| own.parameters().value_of(of).unwrap().value;
                if value(&more) < value(&less) {
                    wrong.push(format!("a broken proof at {state:?}: {lines}"));
                }
            }
        }
        // a step that only one selection takes is proven for the models that keep the selection
        let is_selected = *step == Proven && lines.contains("if more");
        if is_broken != (*step == Skippable || is_selected) {
            wrong.push(format!("accepted without the step is {is_broken}: {lines}"));
        }
    }
    assert!(wrong.is_empty(), "{call}\n{}", wrong.join("\n"));
}

#[test]
fn a_requirement_of_every_construct_holds_for_all_accepted_designs() {
    every_construct("near(a, b)");
}

#[test]
fn a_spring_of_every_construct_holds_for_all_accepted_designs() {
    every_construct("coil(a, b)");
}

#[test]
fn a_spring_that_a_helper_measures_holds_for_all_accepted_designs() {
    every_construct("wound(a, b)");
}
