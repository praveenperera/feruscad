//! Local slicing of one verified build

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use feruscad::Budget;
use feruscad::slicer::{
    ArchiveSettings, EmbeddedHook, Error, Estimate, FilamentReason, HookKind, OrcaSlicer,
    ProfileKind, ProfileSource, SETTINGS_VERSION, ScriptPolicy, SlicerOptions, StructuredWarnings,
    ThreeMfSource, setting_names,
};
use feruscad::visible::Shown;
use feruscad_lang::diagnostic::Code;
use feruscad_lang::nearest::nearest;
use serde_json::{Value, json};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

use crate::args::{ModelArgs, SliceArgs, SlicerArgs};
use crate::certificate::Certified;
use crate::file::{Destinations, Taken};
use crate::model::{Done, EndsTried, Judged, Session};
use crate::show::{Command, failure, failure_of, from_report, json_line, report_json};
use crate::{Answer, End};

#[cfg(unix)]
fn ignored(signal: i32) -> std::io::Result<bool> {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: a null action only queries the signal. The output points to
    // writable storage and sigaction sets the handler on success
    #[expect(
        unsafe_code,
        reason = "signal-hook has no query for inherited dispositions"
    )]
    unsafe {
        if libc::sigaction(signal, std::ptr::null(), action.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(action.assume_init().sa_sigaction == libc::SIG_IGN)
    }
}

fn register_interrupt(signal: i32, stop: &Arc<AtomicBool>) -> std::io::Result<()> {
    #[cfg(unix)]
    if ignored(signal)? {
        return Ok(());
    }
    flag::register(signal, stop.clone())?;
    Ok(())
}

impl SlicerArgs {
    /// Stop the whole search when the user interrupts the local slicer
    pub fn run(&self, json: bool, work: impl FnOnce() -> Answer) -> Answer {
        if !self.is_configured() {
            return work();
        }
        let stop = Arc::new(AtomicBool::new(false));
        for signal in [
            SIGINT,
            SIGTERM,
            #[cfg(unix)]
            signal_hook::consts::SIGHUP,
        ] {
            if let Err(error) = register_interrupt(signal, &stop) {
                return failure(
                    Code::BadCommand,
                    &error.to_string(),
                    "cannot handle slicer interrupts",
                    json,
                );
            }
        }
        Budget::new()
            .stop_with(stop)
            .run(|| Ok(work()))
            .unwrap_or_else(|_| {
                failure_of(
                    "interrupted",
                    &Error::Interrupted.to_string(),
                    "run the command again to retry",
                    json,
                )
            })
    }

    /// Profile and project files read by this slicer configuration
    pub fn input_paths(&self) -> Vec<PathBuf> {
        [
            &self.printer_profile,
            &self.filament_profile,
            &self.process_profile,
            &self.settings_from,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }

    /// Read the profiles once when local slicing was requested
    pub fn open(&self, json: bool) -> Result<Option<OrcaSlicer>, Answer> {
        let source = if let Some(path) = &self.settings_from {
            ProfileSource::ThreeMf(ThreeMfSource {
                path,
                filaments: self.filament.as_ref(),
                scripts: if self.allow_scripts {
                    ScriptPolicy::Allow
                } else {
                    ScriptPolicy::Refuse
                },
            })
        } else if let (Some(printer), Some(filament), Some(process)) = (
            &self.printer_profile,
            &self.filament_profile,
            &self.process_profile,
        ) {
            ProfileSource::Files {
                printer,
                filament,
                process,
            }
        } else {
            return Ok(None);
        };
        let program = self.slicer.clone().unwrap_or_else(|| "orca-slicer".into());
        let options = SlicerOptions {
            source,
            overrides: &self.set,
        };
        OrcaSlicer::open(program, options)
            .map(Some)
            .map_err(|e| slice_error(&e, json))
    }
}

/// Verify and slice the one selected build
pub fn slice(args: &SliceArgs) -> Result<Answer, Answer> {
    let json = args.model.json;
    let slicer = args.slicer.open(json)?.ok_or_else(|| {
        failure(
            Code::BadCommand,
            "slice requires --settings-from or --printer-profile, --filament-profile and --process-profile",
            "supply a sliced .gcode.3mf / .3mf project with --settings-from, or the three OrcaSlicer JSON files",
            json,
        )
    })?;
    // the session takes `out` for a folder of exports
    let model = ModelArgs {
        out: None,
        ..args.model.clone()
    };
    let session = Session::open(&model)?;
    session.only_one("slice", json)?;
    if let Some(results) = session.no_sizes() {
        return Err(session.answer(results, Command::Check, json, End::Refused));
    }
    let run = &session.runs()[0];
    let build = session.main_build(run);
    let Judged::Verified(verified) = &build.judged else {
        let done = Done {
            run,
            build,
            ends: EndsTried::NotAsked,
            written: None,
            certificate: Certified::NotAsked,
            there: None,
            ready: None,
            is_good: false,
        };
        return Err(session.answer(
            session.results(vec![done]),
            Command::Check,
            json,
            End::Refused,
        ));
    };

    let output_target = match &args.model.out {
        Some(path) => {
            let mut taken = Destinations::default();
            taken.protect(Taken::Read, session.inputs());
            taken.protect(Taken::Read, args.slicer.input_paths());
            let target = taken.reserve(path).map_err(|error| {
                failure(
                    Code::UnwritableFile,
                    &format!("{} cannot be written: {error}", Shown(path.display())),
                    "choose a separate file in an existing folder with --out",
                    json,
                )
            })?;
            Some((path, target))
        }
        None => None,
    };

    let timeout = Duration::from_secs(args.model.seconds);
    let (estimate, archive_bytes) = if output_target.is_some() {
        let sliced = slicer
            .slice_archive(verified, timeout)
            .map_err(|e| slice_error(&e, json))?;
        (sliced.estimate, Some(sliced.archive))
    } else {
        let estimate = slicer
            .slice(verified, timeout)
            .map_err(|e| slice_error(&e, json))?;
        (estimate, None)
    };

    let written_out = match (output_target, archive_bytes) {
        (Some((path, target)), Some(bytes)) => {
            target
                .stage(path, &bytes)
                .and_then(|staged| staged.commit())
                .map_err(|error| {
                    failure(
                        Code::UnwritableFile,
                        &format!("{} cannot be written: {error}", Shown(path.display())),
                        "name a file in a folder that is there with --out",
                        json,
                    )
                })?;
            Some(path)
        }
        _ => None,
    };

    let text = if json {
        let value = json!({
            "ok": true,
            "printer": from_report(session.printer().json()),
            "report": from_report(report_json(verified.report())),
            "slice": estimate,
            "out": written_out.map(|p| p.display().to_string()),
        });
        json_line(&value)
    } else {
        let mut text = format!("{}\n{}\n", session.printer().text(), describe(&estimate));
        if let Some(path) = written_out {
            let _ = writeln!(text, "wrote {}", Shown(path.display()));
        }
        for answer in &verified.report().answers {
            if answer.is_warning || !answer.verdict.is_holds() {
                let _ = writeln!(text, "{} — {}", answer.id(), answer.finding());
            }
        }
        text
    };
    Ok(Answer {
        text,
        end: End::Done,
    })
}

pub fn slice_error(e: &Error, json: bool) -> Answer {
    let (code, hint) = match e {
        Error::Refused { .. } => {
            let hint = "check the model and profile settings against the slicer message";
            let answer = failure_of("slicer_refused", &e.to_string(), hint, json);
            return Answer {
                end: End::Refused,
                ..answer
            };
        }
        Error::ScriptsRefused { .. } => (
            "scripts_refused",
            "pass --allow-scripts only if you trust the file and its scripts, or leave them out with --set KEY=".into(),
        ),
        Error::Filaments { .. } => (
            Code::BadCommand.text(),
            "the number of a filament is its place in the list of the slicer".into(),
        ),
        Error::UnknownSetting(key) => {
            let near = nearest(key, setting_names());
            let near = near.map_or(String::new(), |own| format!("did you mean {own}? "));
            let hint = format!("{near}--set takes the names that OrcaSlicer writes into its JSON");
            (Code::BadCommand.text(), hint)
        }
        Error::Override(_) => (
            Code::BadCommand.text(),
            "--set KEY=VALUE gives all entries of a list one value, KEY=[\"1\",\"2\"] gives each its own, and KEY= clears a text".into(),
        ),
        Error::ReadProfile(..) | Error::Profile(..) => (
            Code::BadCommand.text(),
            "check the OrcaSlicer JSON profiles or the file of --settings-from".into(),
        ),
        _ => (
            Code::BadCommand.text(),
            "check --slicer, the profiles and --seconds".into(),
        ),
    };
    failure_of(code, &e.to_string(), &hint, json)
}

fn measurement(value: f64) -> String {
    // keep small positive amounts distinct from zero
    if value > 0.0 && value < 0.000001 {
        return format!("{value:.6e}");
    }
    format!("{value:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// A filament by its number in the 3MF file, or the preset
fn place(profile: ProfileKind, filament: Option<u32>) -> String {
    filament.map_or(profile.to_string(), |number| format!("{profile} {number}"))
}

/// A value of a setting. One that is not there is `(unset)`
fn told(value: &Value) -> String {
    if value.is_null() {
        "(unset)".into()
    } else {
        Shown(value).to_string()
    }
}

fn listed(all: &[impl ToString]) -> String {
    let all: Vec<_> = all.iter().map(ToString::to_string).collect();
    all.join(", ")
}

fn hook_text(hook: &EmbeddedHook) -> String {
    const MOST_SHOWN: usize = 80;
    let (key, place) = (&hook.key, place(hook.profile, hook.filament));
    match hook.kind {
        HookKind::Program => format!("script ({place}): {key} = {}", listed(&hook.values)),
        HookKind::Gcode => {
            let lines = hook.values.iter().flat_map(|own| own.lines());
            let mut lines = lines.map(str::trim).filter(|own| !own.is_empty());
            let first = lines.next().unwrap_or_default();
            let mut shown: String = first.chars().take(MOST_SHOWN).collect();
            if shown.len() < first.len() {
                shown.push('…');
            }
            let more = match lines.count() {
                0 => String::new(),
                1 => " (and 1 more line)".into(),
                many => format!(" (and {many} more lines)"),
            };
            format!("gcode hook ({place}): {key} = {}{more}", Shown(shown))
        }
    }
}

/// What came from a 3MF file, and what of it is another one or did not fit
fn archive_lines(own: &ArchiveSettings) -> Vec<String> {
    let why = match own.reason {
        FilamentReason::Picked => "picked with --filament",
        FilamentReason::OnlyOne => "the only one of the 3MF file",
        FilamentReason::OnlyOneUsed => "the only one that the job in the 3MF file used",
        FilamentReason::SameCount => "one of the 3MF file for each slot",
    };
    let is_one = own.filaments.iter().all(|one| *one == own.filaments[0]);
    let slots = if is_one {
        &own.filaments[..1]
    } else {
        &own.filaments
    };
    let mut lines = vec![format!("filament {} — {why}", listed(slots))];
    if !own.unused_filaments.is_empty() {
        lines.push(format!("unused filament {}", listed(&own.unused_filaments)));
    }
    lines.extend(own.adapted.iter().map(|one| {
        let (from, to) = (told(&one.from), told(&one.to));
        format!(
            "adapted (process): {} = {from} -> {to}: {}",
            one.key, one.reason
        )
    }));
    lines.extend(own.hooks.iter().map(hook_text));
    if !own.unknown_settings.is_empty() {
        lines.push(format!(
            "passed on, though OrcaSlicer {SETTINGS_VERSION} does not know them: {}",
            listed(&own.unknown_settings)
        ));
    }
    lines
}

/// Describe a completed slice
pub fn describe(e: &Estimate) -> String {
    let p = &e.profiles;
    let version = e.version.clone();
    let mut first = format!(
        "OrcaSlicer {} ({}, {}, {}) — {} g, {} s",
        version.unwrap_or_else(|| "version unknown".into()),
        p.printer.name,
        p.filament.name,
        p.process.name,
        measurement(e.mass_grams),
        measurement(e.time.as_secs_f64())
    );
    if let Some(length) = e.length_mm {
        let _ = write!(first, ", {} mm", measurement(length));
    }
    if let Some(cost) = &e.cost {
        let _ = write!(first, ", {} {}", measurement(cost.amount), cost.currency);
    }
    let _ = write!(
        first,
        ", supports {}",
        match e.supports_generated {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        }
    );
    if let Some(volume) = e.support_mm3 {
        let _ = write!(first, ", {} mm³", measurement(volume));
    }
    if let Some(mass) = e.support_grams {
        let _ = write!(first, ", {} g", measurement(mass));
    }
    let mut lines = vec![first];
    lines.extend(e.settings_from.iter().flat_map(archive_lines));
    lines.extend(e.overrides.iter().map(|own| {
        let (from, to) = (told(&own.from), told(&own.to));
        let place = place(own.profile, own.filament);
        format!("override ({place}): {} = {from} -> {to}", own.key)
    }));
    if e.structured_warnings == StructuredWarnings::Unavailable {
        lines.push("Structured slicer warnings unavailable.".into());
    }
    let warnings = e.warnings.iter();
    lines.extend(warnings.map(|own| format!("warns ({}): {}", own.source, own.message)));
    lines.join("\n")
}
