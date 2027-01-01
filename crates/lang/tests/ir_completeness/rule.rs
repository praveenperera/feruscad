//! What a model captures as a requirement holds for every design that it accepts
use std::sync::Mutex;
use std::{fs, thread};

use feruscad::Printer;
use feruscad_files::parametric::{
    Check, Edit, Formula, FormulaExpr, Key, Limit, Parameters, ParametricModel,
};
use feruscad_lang::{BuildOutcome, Job, capture, parametric::Capture, source::Source};

use super::{beside, corpus, key, lower};

/// An end of the range of an input, as a formula and as a caller writes it
type End = (Key, Formula, String);

/// Whether a comparison is wrong by more than the last digits
fn is_broken(own: &Parameters, left: &Formula, limit: Limit, right: &Formula) -> bool {
    let (Ok(left), Ok(right)) = (own.value_of(left), own.value_of(right)) else {
        return false;
    };
    let more = left.value - right.value;
    match limit {
        Limit::AtLeast | Limit::GreaterOrEqual | Limit::Greater => more < -1e-9,
        Limit::AtMost | Limit::LessOrEqual | Limit::Less => more > 1e-9,
        Limit::Equal => more.abs() > 1e-9,
        Limit::NotEqual => false,
    }
}

/// The ends of all inputs, and the other comparisons of sizes
fn compared(model: &ParametricModel) -> (Vec<End>, Vec<(Formula, Limit, Formula)>) {
    let (mut ends, mut rest) = (vec![], vec![]);
    for (own, _) in model.requirements() {
        let Check::Formula { left, limit, right } = &own.check else {
            continue;
        };
        let end = match left.view() {
            FormulaExpr::Parameter(name) => {
                let bound = format!("{name} {} ", limit.as_str());
                own.reason.strip_prefix(&bound).map(|end| (name, end))
            }
            _ => None,
        };
        match end {
            Some((name, end)) => ends.push((name.clone(), right.clone(), end.to_owned())),
            None => rest.push((left.clone(), *limit, right.clone())),
        }
    }
    (ends, rest)
}

/// How many requirements some sizes break. The model has to refuse each of these sizes
fn refused(path: &str) -> usize {
    let source = Source::new(path, fs::read_to_string(super::root().join(path)).unwrap());
    let model = match lower(&source, key("model")).unwrap() {
        Capture::Complete(model) => model,
        Capture::Partial(partial) => partial.into_partial_model(),
    };
    let (ends, rest) = compared(&model);
    let mut open = rest;
    let mut count = 0;
    let pairs = ends.iter().enumerate();
    let pairs = pairs.flat_map(|(at, one)| ends[at..].iter().map(move |other| [one, other]));
    for pair in pairs {
        if open.is_empty() {
            break;
        }
        let [(one, _, _), (other, _, _)] = pair;
        if one == other && !std::ptr::eq(pair[0], pair[1]) {
            continue;
        }
        let edits = pair.map(|(name, end, _)| Edit::Parameter(name.clone(), end.clone()));
        let edits = if one == other {
            &edits[..1]
        } else {
            &edits[..]
        };
        let Ok(changed) = model.with_edits(edits) else {
            continue;
        };
        let known = open.len();
        open.retain(|(left, limit, right)| !is_broken(changed.parameters(), left, *limit, right));
        if open.len() == known {
            continue;
        }
        count += known - open.len();
        let mut sizes = pair
            .map(|(name, _, end)| (name.to_string(), end.clone()))
            .to_vec();
        sizes.dedup();
        let mut outcome = capture::run(&Job {
            source: &source,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &beside(&source),
        })
        .unwrap();
        match outcome.take_result() {
            BuildOutcome::BrokenRules(_) | BuildOutcome::Refused(_) => {}
            BuildOutcome::Design(_) => panic!("{path}: {sizes:?} break a captured requirement"),
            BuildOutcome::Incomplete(why) => panic!("{path}: {sizes:?} {why:?}"),
        }
    }
    count
}

#[test]
fn sizes_that_break_a_captured_requirement_are_refused() {
    let queue = Mutex::new(corpus::paths().into_iter());
    let worker = || {
        std::iter::from_fn(|| queue.lock().unwrap().next())
            .map(|path| refused(&path))
            .sum::<usize>()
    };
    let count: usize = thread::scope(|scope| {
        let count = thread::available_parallelism().map_or(2, |all| all.get().clamp(2, 6));
        let workers: Vec<_> = (0..count).map(|_| scope.spawn(worker)).collect();
        workers.into_iter().map(|own| own.join().unwrap()).sum()
    });
    assert!(count >= 4, "only {count} requirements can be broken");
}
