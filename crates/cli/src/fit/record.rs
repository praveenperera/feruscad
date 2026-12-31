//! One more print in the log

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use feruscad::feedback::{CouponManifest, FitTrial, Label, Outcome, PrintLog, PrintRun};
use feruscad::{DesignedGap, Fault};
use feruscad_lang::diagnostic::Code;
use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::args::RecordArgs;
use super::{gap_json, misused, parse_log, refused, signed, table, told, usual_log};
use crate::file::read;
use crate::show::{failure, failure_of};
use crate::{Answer, End};

/// The openings that a caller may tell about, and the design that they are from
struct Sheet {
    trials: Vec<FitTrial>,
    model: Label,
    revision: Label,
}

pub fn record(args: &RecordArgs) -> Result<Answer, Answer> {
    let json = args.json;
    let sheet = match &args.manifest {
        Some(path) => of_manifest(path, args)?,
        None => of_features(args)?,
    };
    if sheet.trials.is_empty() && !matches!(args.outcome, Outcome::Failed { .. }) {
        return Err(misused(
            "it says of no mate how it went in",
            "give a --trial for each opening that you tried, or an --outcome of failed:REASON",
            json,
        ));
    }
    let run = PrintRun {
        id: args.id.clone(),
        date: args.date.clone(),
        model: sheet.model,
        revision: sheet.revision,
        setup: args.setup.setup(json)?,
        outcome: args.outcome.clone(),
        checks: Vec::new(),
        trials: sheet.trials,
    };
    // before any file is made for it
    PrintLog::try_from(vec![run.clone()]).map_err(|fault| doubled(&fault, json))?;
    let path = args.log.clone().unwrap_or_else(usual_log);
    let runs = append(&path, &run, json)?;

    let missing: Vec<_> = [
        ("--flow", run.setup.flow_percent.is_none()),
        ("--temp", run.setup.temperature_c.is_none()),
    ]
    .into_iter()
    .filter_map(|(name, is_missing)| is_missing.then_some(name))
    .collect();
    if json {
        let trials: Vec<_> = run
            .trials
            .iter()
            .map(|own| {
                json!({
                    "feature": own.feature,
                    "nominal_mm": own.nominal_mm,
                    "designed_gap": gap_json(own.designed_gap),
                    "observed_fit": own.observed_fit.as_str(),
                })
            })
            .collect();
        let value = json!({
            "ok": true,
            "log": path.display().to_string(),
            "runs": runs,
            "id": run.id,
            "trials": trials,
            "unrecorded": missing,
        });
        return Ok(told(&value, End::Done));
    }
    let mut text = format!(
        "recorded {} in {}, which has {runs} {} now\n",
        run.id.as_str(),
        path.display(),
        if runs == 1 { "print" } else { "prints" }
    );
    let rows: Vec<_> = run
        .trials
        .iter()
        .map(|own| {
            vec![
                own.feature.as_str().to_owned(),
                f64::from(own.nominal_mm).to_string(),
                signed(own.designed_gap.per_side_mm()),
                signed(own.designed_gap.total_mm()),
                own.observed_fit.to_string(),
            ]
        })
        .collect();
    if !rows.is_empty() {
        let titles = ["feature", "size mm", "per side mm", "total mm", "observed"];
        text.push_str(&table(&titles, &rows));
    }
    if !missing.is_empty() {
        text.push_str(&format!(
            "No answer will use this print, as {} is missing and nothing shows which prints match\n",
            missing.join(" and ")
        ));
    }
    if matches!(run.outcome, Outcome::Failed { .. }) {
        text.push_str(
            "No answer will use this print, as it failed. It only counts as one that did\n",
        );
    }
    Ok(Answer {
        text,
        end: End::Done,
    })
}

/// The openings of a coupon that the caller tried
fn of_manifest(path: &Path, args: &RecordArgs) -> Result<Sheet, Answer> {
    let json = args.json;
    let name = path.display();
    let hint = "name the coupon.json that `feruscad fit coupon` wrote";
    let bytes = read(path).map_err(|error| {
        failure(
            Code::MissingFile,
            &format!("{name} cannot be read: {error}"),
            hint,
            json,
        )
    })?;
    let manifest: CouponManifest = serde_json::from_slice(&bytes).map_err(|error| {
        failure(
            Code::BadValues,
            &format!("{name} is no sheet of a coupon: {error}"),
            hint,
            json,
        )
    })?;
    // Parsing the sheet guarantees a unique feature for each key.
    let index: std::collections::BTreeMap<_, _> = manifest
        .targets
        .iter()
        .map(|t| (t.feature.as_str(), t))
        .collect();
    let mut trials = Vec::new();
    for tried in &args.trials {
        let own = index.get(tried.feature.as_str());
        let Some(own) = own else {
            let openings = manifest
                .targets
                .iter()
                .filter(|own| own.designed_gap.is_some());
            let names: Vec<_> = openings.map(|own| own.feature.as_str()).collect();
            return Err(unknown(&tried.feature, &names, json));
        };
        let trial = own.tried(tried.observed, tried.actual);
        trials.push(trial.map_err(|fault| refused(&fault, json))?);
    }
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .take(6)
        .map(|own| format!("{own:02x}"))
        .collect();
    let usual = |given: &Option<Label>, usual: String| match given {
        Some(own) => Ok(own.clone()),
        None => Label::try_from(usual).map_err(|fault| refused(&fault, json)),
    };
    Ok(Sheet {
        trials,
        model: usual(&args.model, super::coupon::NAME.into())?,
        revision: usual(&args.revision, digest)?,
    })
}

/// The openings that the caller describes
fn of_features(args: &RecordArgs) -> Result<Sheet, Answer> {
    let json = args.json;
    let (Some(kind), Some(size), Some(basis), Some(model), Some(revision)) = (
        args.kind,
        args.size,
        args.basis.basis(),
        &args.model,
        &args.revision,
    ) else {
        return Err(misused(
            "a --feature needs --kind, --size, --per-side or --total, --model and --revision",
            "give them, or name the sheet of a coupon with --manifest",
            json,
        ));
    };
    for (i, (name, _)) in args.features.iter().enumerate() {
        if args.features[..i].iter().any(|(own, _)| own == name) {
            let message = format!("--feature {} is there twice", name.as_str());
            return Err(misused(
                &message,
                "give each opening a name of its own",
                json,
            ));
        }
    }
    let mut trials = Vec::new();
    for tried in &args.trials {
        let own = args
            .features
            .iter()
            .find(|(name, _)| *name == tried.feature);
        let Some((_, gap)) = own else {
            let names: Vec<_> = args.features.iter().map(|(own, _)| own.as_str()).collect();
            return Err(unknown(&tried.feature, &names, json));
        };
        trials.push(FitTrial {
            feature: tried.feature.clone(),
            kind: kind.geometry(args.orientation),
            nominal_mm: size,
            designed_gap: DesignedGap::new(*gap, basis).map_err(|fault| refused(&fault, json))?,
            observed_fit: tried.observed,
            engagement_mm: args.depth,
            actual_mm: tried.actual,
        });
    }
    Ok(Sheet {
        trials,
        model: model.clone(),
        revision: revision.clone(),
    })
}

fn unknown(feature: &Label, names: &[&str], json: bool) -> Answer {
    let message = format!("no opening has the name {:?}", feature.as_str());
    let hint = format!("there are {}", names.join(", "));
    misused(&message, &hint, json)
}

fn log_target(path: &Path) -> io::Result<PathBuf> {
    let mut target = path.to_owned();
    while target.is_symlink() {
        match target.canonicalize() {
            Ok(existing) => return Ok(existing),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                target = target.with_file_name(target.read_link()?);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(target)
}

/// Adds a print at the end of a log, which stays as it was unless the whole line gets there. The number
/// of prints that it has then
fn append(path: &Path, run: &PrintRun, json: bool) -> Result<usize, Answer> {
    let unwritable = |error: io::Error| {
        let message = format!("{} cannot be written: {error}", path.display());
        failure(Code::UnwritableFile, &message, "name another --log", json)
    };
    // Lock and replace the same file even when callers use different aliases.
    let resolved = log_target(path).map_err(unwritable)?;
    let path = resolved.as_path();
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(unwritable)?;
    lock.lock().map_err(unwritable)?;
    let bytes = match read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(unwritable(error)),
    };
    let is_line_open = bytes.last().is_some_and(|own| *own != b'\n');
    let log = parse_log(path, &bytes, json)?
        .with_run(run.clone())
        .map_err(|fault| doubled(&fault, json))?;
    let line = serde_json::to_string(run)
        .map_err(|error| failure(Code::Internal, &error.to_string(), "report it", json))?;
    let start = if is_line_open { "\n" } else { "" };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut next = tempfile::NamedTempFile::new_in(parent).map_err(unwritable)?;
    next.write_all(&bytes).map_err(unwritable)?;
    writeln!(next, "{start}{line}").map_err(unwritable)?;
    #[cfg(unix)]
    match path.metadata() {
        Ok(existing) => next
            .as_file()
            .set_permissions(existing.permissions())
            .map_err(unwritable)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(unwritable(error)),
    }
    next.as_file().sync_all().map_err(unwritable)?;
    next.persist(path).map_err(|e| unwritable(e.error))?;
    #[cfg(unix)]
    let _ = std::fs::File::open(parent).and_then(|dir| dir.sync_all());
    Ok(log.runs().len())
}

fn doubled(fault: &Fault, json: bool) -> Answer {
    let message = format!("{}: {}", fault.subject, fault.reason);
    let hint = "give each print an --id of its own, and each opening one --trial";
    failure_of(fault.code.as_str(), &message, hint, json)
}
