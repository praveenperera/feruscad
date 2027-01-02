//! Bounds and reports for the optimize command

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use clap::ValueEnum;
use feruscad::optimize::{
    Evaluation, Material, Objective, Options, Orientation, ProblemError, SearchBudget, SearchResult,
};
use feruscad::slicer::OrcaSlicer;
use feruscad::{Density, Verdict};
use feruscad_lang::diagnostic::Code;
use feruscad_lang::json::Json;
use feruscad_lang::{FileName, Job, Limits, OptimizeError};
use serde_json::{Value, json};

use crate::args::{Goal, OptimizeArgs};
use crate::file::read;
use crate::list::shell_word;
use crate::model::{design_name, read_model};
use crate::printer::{Chosen, For};
use crate::show::{failure, from_report, json_line, plain_lines, report_json};
use crate::slice::slice_error;
use crate::{Answer, End};

pub fn optimize(args: &OptimizeArgs) -> Answer {
    let source = match read_model(&args.file, args.json) {
        Ok(source) => source,
        Err(answer) => return answer,
    };
    let folder = args.file.parent().unwrap_or(Path::new(""));
    let printer = match Chosen::new(
        args.printer.as_deref(),
        None,
        &For::Model(folder),
        args.json,
    ) {
        Ok(printer) => printer,
        Err(answer) => return answer,
    };
    let files = Mutex::new(BTreeMap::<PathBuf, Vec<u8>>::new());
    let read_once = |name: FileName<'_>| {
        let file = match name {
            FileName::OfModel(path) => folder.join(path),
            FileName::OfCaller(path) => PathBuf::from(path),
        };
        let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(bytes) = files.get(&file) {
            return Ok(bytes.clone());
        }
        let bytes = read(&file)?;
        files.insert(file, bytes.clone());
        Ok(bytes)
    };
    let job = Job {
        source: &source,
        sizes: &args.sizes,
        printer: printer.printer.clone(),
        limits: Limits {
            time: Duration::from_secs(args.seconds),
            ..Limits::default()
        },
        read: &read_once,
    };
    let available = std::iter::once(Orientation::Modeled).chain(Orientation::CARDINAL);
    let orientations = available
        .filter(|way| {
            args.orientations || way.as_str() == args.orientation.as_deref().unwrap_or("modeled")
        })
        .collect();
    let objective = match args.goal {
        Goal::Volume => Objective::Volume,
        Goal::Mass => Objective::Mass,
        Goal::Cost => Objective::Cost,
        Goal::Height => Objective::Height,
        Goal::PrintTime => Objective::PrintTime,
    };
    let slicer = match args.slicer.open(args.json) {
        Ok(slicer) => slicer,
        Err(answer) => return answer,
    };
    let price_per_kg = args
        .price_per_kg
        .or_else(|| slicer.as_ref()?.price_per_kg());
    // without one price for all, each design costs what its own filaments do
    if objective == Objective::Cost
        && price_per_kg.is_none()
        && let Some(Err(error)) = slicer.as_ref().map(OrcaSlicer::clear_filaments)
    {
        return slice_error(&error, args.json);
    }
    let options = Options {
        orientations,
        objective,
        material: Material {
            density: Density::grams_per_cm3(args.density),
            price_per_kg,
        },
        strength: args.strength.clone(),
        budget: SearchBudget {
            evaluations: args.evaluations as usize,
            time: job.limits.time,
        },
    };
    let name = design_name(&args.file.file_stem().unwrap_or_default().to_string_lossy());
    match feruscad_lang::optimize(
        &job,
        Some(&name),
        options,
        None,
        slicer
            .as_ref()
            .map(|s| s as &(dyn feruscad::optimize::SlicerCheck + Sync)),
    ) {
        Err(OptimizeError::Model(problems)) => {
            let text = if args.json {
                let problems = problems
                    .iter()
                    .map(|problem| problem.to_json(&source))
                    .collect();
                crate::show::line(vec![
                    ("ok", Json::Bool(false)),
                    ("problems", Json::List(problems)),
                ])
            } else {
                problems
                    .iter()
                    .map(|problem| format!("{}\n", problem.render(&source)))
                    .collect()
            };
            Answer {
                text,
                end: End::Refused,
            }
        }
        Err(OptimizeError::Problem(ProblemError::MissingPrice)) => failure(
            Code::BadCommand,
            "cost requires a positive --price-per-kg or filament_cost in the filament profile",
            "supply a price per kilogram, with --price-per-kg or --set filament_cost=25",
            args.json,
        ),
        Err(OptimizeError::Problem(error)) => failure(
            Code::BadCommand,
            &error.to_string(),
            "check the bounds, material density and price",
            args.json,
        ),
        Ok(result) => answer(args, &printer, &result, price_per_kg),
    }
}

fn replay(args: &OptimizeArgs, evaluation: &Evaluation) -> Vec<String> {
    let mut command = vec![
        "feruscad".into(),
        "optimize".into(),
        "--goal".into(),
        args.goal
            .to_possible_value()
            .expect("parsed goal")
            .get_name()
            .into(),
        "--orientation".into(),
        evaluation.candidate.orientation.as_str().into(),
        "--evaluations".into(),
        "1".into(),
        "--seconds".into(),
        args.seconds.to_string(),
        "--density".into(),
        args.density.to_string(),
    ];
    if let Some(price) = args.price_per_kg {
        command.extend(["--price-per-kg".into(), price.to_string()]);
    }
    if let Some(printer) = &args.printer {
        command.extend(["--printer".into(), printer.display().to_string()]);
    }
    for (flag, path) in [
        ("--slicer", &args.slicer.slicer),
        ("--printer-profile", &args.slicer.printer_profile),
        ("--filament-profile", &args.slicer.filament_profile),
        ("--process-profile", &args.slicer.process_profile),
        ("--settings-from", &args.slicer.settings_from),
    ] {
        if let Some(path) = path {
            command.extend([flag.into(), path.display().to_string()]);
        }
    }
    for setting in &args.slicer.set {
        command.extend(["--set".into(), setting.to_string()]);
    }
    if let Some(pick) = &args.slicer.filament {
        command.extend(["--filament".into(), pick.to_string()]);
    }
    if args.slicer.allow_scripts {
        command.push("--allow-scripts".into());
    }
    command.extend(["--".into(), args.file.display().to_string()]);
    command.extend(
        evaluation
            .candidate
            .overrides
            .iter()
            .map(|(name, value)| format!("{name}={value}")),
    );
    command
}

fn evaluation_json(evaluation: &Evaluation) -> Value {
    let checks: Vec<_> = evaluation
        .checks
        .iter()
        .map(|check| {
            json!({
                "name": check.name, "verdict": check.verdict.as_str(), "detail": check.detail,
            })
        })
        .collect();
    json!({
        "candidate": evaluation.candidate,
        "metric": evaluation.metric,
        "slice": evaluation.estimate,
        "feasible": evaluation.is_feasible(),
        "report": evaluation.report.as_ref().map(|report| from_report(report_json(report))),
        "checks": checks,
        "notes": evaluation.notes,
    })
}

fn answer(
    args: &OptimizeArgs,
    printer: &Chosen,
    result: &SearchResult,
    price_per_kg: Option<f64>,
) -> Answer {
    let best = result.best_evaluation();
    let end = if best.is_some() {
        End::Done
    } else {
        End::Refused
    };
    let text = if args.json {
        let evaluations: Vec<_> = result.evaluations.iter().map(evaluation_json).collect();
        let value = json!({
            "format": "feruscad-optimization",
            "version": 1,
            "ok": best.is_some(),
            "objective": result.objective,
            "stop_reason": result.stop,
            "evaluation_limit": result.budget.evaluations,
            "time_limit_seconds": result.budget.time.as_secs_f64(),
            "baseline": result.baseline().map(|_| 0),
            "best": result.best,
            "evaluations": evaluations,
            "replay": best.map(|evaluation| replay(args, evaluation)),
            "printer": from_report(printer.json()),
            "density_g_cm3": args.density,
            "price_per_kg": price_per_kg,
            "slicer": if args.slicer.is_configured() { "OrcaSlicer" } else { "not_run" },
            "required_strength": args.strength,
        });
        json_line(&value)
    } else {
        let mut text = format!("{}\n", printer.text());
        describe(&mut text, "Baseline", result.baseline());
        describe(&mut text, "Best feasible design found", best);
        let _ = writeln!(
            text,
            "Stopped with {} after {} of {} allowed evaluations ({} s limit).",
            result.stop.as_str(),
            result.evaluations.len(),
            result.budget.evaluations,
            result.budget.time.as_secs()
        );
        if args.slicer.is_configured() {
            for (i, evaluation) in result.evaluations.iter().enumerate() {
                if let Some(estimate) = &evaluation.estimate {
                    let _ = writeln!(
                        text,
                        "Evaluation {i} — {}",
                        crate::slice::describe(estimate)
                    );
                }
            }
        } else {
            text.push_str("No slicer check was run.\n");
        }
        if !args.slicer.is_configured()
            && matches!(result.objective, Objective::Mass | Objective::Cost)
        {
            let _ = writeln!(
                text,
                "Rough mass uses {} g/cm³ for every filament slot and assumes a fully solid print.",
                args.density
            );
        }
        if let Some(best) = best {
            let command: Vec<_> = replay(args, best)
                .iter()
                .map(|word| shell_word(word))
                .collect();
            let _ = writeln!(text, "Reproduce with `{}`", command.join(" "));
        }
        if let Some(report) = result
            .baseline()
            .and_then(|baseline| baseline.report.as_ref())
        {
            for answer in report.open() {
                let _ = writeln!(
                    text,
                    "Baseline {} {} — {}",
                    answer.verdict.as_str(),
                    answer.id(),
                    answer.finding()
                );
            }
        }
        let mut caveats = BTreeSet::new();
        for evaluation in &result.evaluations {
            for check in &evaluation.checks {
                if !check.verdict.is_holds() {
                    caveats.insert((
                        check.verdict.as_str(),
                        check.name.clone(),
                        check.detail.clone(),
                    ));
                }
            }
            if let Some(report) = &evaluation.report {
                for answer in report
                    .open()
                    .filter(|a| matches!(a.verdict, Verdict::NotClear | Verdict::NotSupported))
                {
                    caveats.insert((answer.verdict.as_str(), answer.id(), answer.finding()));
                }
            }
        }
        for (verdict, name, detail) in caveats {
            let _ = writeln!(
                text,
                "{}",
                plain_lines(&format!("{verdict} {name} — {detail}"))
            );
        }
        if let Some(report) = best.and_then(|evaluation| evaluation.report.as_ref()) {
            for warning in report.answers.iter().filter(|answer| answer.is_warning) {
                let _ = writeln!(text, "{} — {}", warning.id(), warning.finding());
            }
        }
        let defaults = printer.printer.defaults();
        if !defaults.is_empty() {
            let _ = writeln!(text, "Printer defaults ({})", defaults.join(", "));
        }
        text
    };
    Answer { text, end }
}

fn describe(out: &mut String, label: &str, evaluation: Option<&Evaluation>) {
    let Some(evaluation) = evaluation else {
        let _ = writeln!(out, "{label} unavailable.");
        return;
    };
    let feasible = if evaluation.is_feasible() {
        "feasible"
    } else {
        "refused"
    };
    if let Some(metric) = &evaluation.metric {
        let _ = writeln!(
            out,
            "{label} — {} {} ({}, {feasible}, {})",
            metric.value,
            metric.unit,
            metric.basis.label(),
            evaluation.candidate.orientation.as_str()
        );
    } else {
        let _ = writeln!(out, "{label} — objective unavailable ({feasible})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_values_keep_counts_and_missing_measurements() {
        let fields = Json::Object(vec![
            ("count", 3_usize.into()),
            (
                "data",
                Json::List(vec![
                    Json::Number(0.125),
                    Json::Number(f64::NAN),
                    Json::Null,
                ]),
            ),
            ("ok", Json::Bool(false)),
            ("name", "lid".into()),
        ]);
        assert_eq!(
            from_report(fields),
            json!({
                "count": 3, "data": [0.125, null, null], "ok": false, "name": "lid"
            })
        );
    }
}
