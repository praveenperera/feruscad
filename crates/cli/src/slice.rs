//! Local slicing of one verified build

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use feruscad::Budget;
use feruscad::slicer::{Error, Estimate, OrcaSlicer, StructuredWarnings};
use feruscad_lang::diagnostic::Code;
use serde_json::json;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

use crate::args::{SliceArgs, SlicerArgs};
use crate::certificate::Certified;
use crate::model::{Done, EndsTried, Judged, Session};
use crate::show::{Command, failure, failure_of, from_report, report_json};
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
        if self.printer_profile.is_none() {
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

    /// Read the three profiles once when local slicing was requested
    pub fn open(&self, json: bool) -> Result<Option<OrcaSlicer>, Answer> {
        let (Some(printer), Some(filament), Some(process)) = (
            &self.printer_profile,
            &self.filament_profile,
            &self.process_profile,
        ) else {
            return Ok(None);
        };
        let program = self.slicer.clone().unwrap_or_else(|| "orca-slicer".into());
        OrcaSlicer::new(program, printer, filament, process)
            .map(Some)
            .map_err(|e| {
                failure(
                    Code::BadCommand,
                    &e.to_string(),
                    "check the OrcaSlicer JSON profiles",
                    json,
                )
            })
    }
}

/// Verify and slice the one selected build
pub fn slice(args: &SliceArgs) -> Result<Answer, Answer> {
    let json = args.model.json;
    let slicer = args.slicer.open(json)?.ok_or_else(|| {
        failure(
            Code::BadCommand,
            "slice requires --printer-profile, --filament-profile and --process-profile",
            "supply the three OrcaSlicer JSON files",
            json,
        )
    })?;
    let session = Session::open(&args.model)?;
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
    let estimate = slicer
        .slice(verified, Duration::from_secs(args.model.seconds))
        .map_err(|e| match e {
            Error::Refused { .. } => Answer {
                end: End::Refused,
                ..failure_of(
                    "slicer_refused",
                    &e.to_string(),
                    "check the model and profile settings against the slicer message",
                    json,
                )
            },
            _ => failure(
                Code::BadCommand,
                &e.to_string(),
                "check --slicer, the profiles and --seconds",
                json,
            ),
        })?;
    let text = if json {
        let value = json!({
            "ok": true,
            "printer": from_report(session.printer().json()),
            "report": from_report(report_json(verified.report())),
            "slice": estimate,
        });
        format!("{value}\n")
    } else {
        let mut text = format!("{}\n{}\n", session.printer().text(), describe(&estimate));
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

/// Describe a completed slice with all its warnings
pub fn describe(e: &Estimate) -> String {
    let p = &e.profiles;
    let mut text = format!(
        "OrcaSlicer {} ({}, {}, {}) — {} g, {} s",
        e.version.as_deref().unwrap_or("version unknown"),
        p.printer.name,
        p.filament.name,
        p.process.name,
        measurement(e.mass_grams),
        measurement(e.time.as_secs_f64())
    );
    if let Some(length) = e.length_mm {
        let _ = write!(text, ", {} mm", measurement(length));
    }
    if let Some(cost) = &e.cost {
        let _ = write!(text, ", {} {}", measurement(cost.amount), cost.currency);
    }
    let _ = write!(
        text,
        ", supports {}",
        match e.supports_generated {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        }
    );
    if let Some(volume) = e.support_mm3 {
        let _ = write!(text, ", {} mm³", measurement(volume));
    }
    if let Some(mass) = e.support_grams {
        let _ = write!(text, ", {} g", measurement(mass));
    }
    if e.structured_warnings == StructuredWarnings::Unavailable {
        text.push_str("\nStructured slicer warnings unavailable.");
    }
    for warning in &e.warnings {
        let _ = write!(text, "\nwarns ({}): {}", warning.source, warning.message);
    }
    text
}
