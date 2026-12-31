//! Gaps for fits from trials: a coupon to print, a log of what happened, and what that log supports

pub mod args;
mod coupon;
pub mod note;
mod query;
mod record;

use std::path::{Path, PathBuf};

use feruscad::feedback::{KnownSetup, Label, PrintLog, Setup};
use feruscad::{DesignedGap, Fault, Printer};
use feruscad_lang::diagnostic::Code;
use serde_json::{Value, json};

use crate::file::read;
use crate::printer::{self, nearest, profile};
use crate::show::{failure, failure_of, file_hint};
use crate::{Answer, End};

use args::{FitCommand, SetupArgs};

/// The log that is used without a word of the caller, in this folder or above it in the same repository
pub const LOG: &str = "fit-log.jsonl";

/// The folder of the caller, as short as it can be written
const HERE: &str = "";

pub fn fit(command: &FitCommand) -> Answer {
    let answer = match command {
        FitCommand::Coupon(own) => coupon::coupon(own),
        FitCommand::Record(own) => record::record(own),
        FitCommand::Query(own) => query::query(own),
    };
    answer.unwrap_or_else(|refusal| refusal)
}

fn refused(fault: &Fault, json: bool) -> Answer {
    let hint = file_hint(
        fault,
        "`feruscad guide feedback.md` says how coupons and their log work",
    );
    let message = format!("{}: {}", fault.subject, fault.reason);
    failure_of(fault.code.as_str(), &message, &hint, json)
}

fn misused(message: &str, hint: &str, json: bool) -> Answer {
    failure(Code::BadCommand, message, hint, json)
}

fn told(value: &Value, end: End) -> Answer {
    Answer {
        text: format!("{value}\n"),
        end,
    }
}

/// Reads a log. A file that is not there is None
fn log_at(path: &Path, json: bool) -> Result<Option<PrintLog>, Answer> {
    let bytes = match read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            let message = format!("{} cannot be read: {error}", path.display());
            return Err(failure(
                Code::MissingFile,
                &message,
                "name another --log",
                json,
            ));
        }
    };
    parse_log(path, bytes, json).map(Some)
}

fn parse_log(path: &Path, bytes: Vec<u8>, json: bool) -> Result<PrintLog, Answer> {
    let parsed = String::from_utf8(bytes)
        .map_err(|_| "it is no text in UTF-8".to_owned())
        .and_then(|text| {
            PrintLog::from_jsonl(&text)
                .map_err(|fault| format!("{}: {}", fault.subject, fault.reason))
        });
    parsed.map_err(|why| {
        let message = format!("{} is no log of prints: {why}", path.display());
        let hint = "put that line right. Nothing was changed, and no answer goes without it";
        failure(Code::BadValues, &message, hint, json)
    })
}

/// Where the log is without a word of the caller, or where a new one goes
fn usual_log() -> PathBuf {
    let here = Path::new(HERE);
    nearest(here, LOG).unwrap_or_else(|| {
        let beside = nearest(here, printer::FILE);
        beside.map_or_else(|| here.join(LOG), |own| own.with_file_name(LOG))
    })
}

impl SetupArgs {
    /// The setup, with the name and the digest of the profile unless the caller gives them
    fn setup(&self, json: bool) -> Result<Setup, Answer> {
        let path = match (&self.profile, &self.profile_digest) {
            (Some(path), _) => Some(path.clone()),
            (None, Some(_)) => None,
            (None, None) => nearest(Path::new(HERE), printer::FILE),
        };
        let read = |path: &PathBuf| {
            let hint = "name the JSON file of a printer with --profile, or give the --profile-digest of the print";
            profile(path).map_err(|message| failure(Code::BadProfile, &message, hint, json))
        };
        let profile = path.as_ref().map(read).transpose()?;
        let of_profile = |what: fn(&Printer) -> Option<String>| {
            let text = profile.as_ref().and_then(what)?;
            Label::try_from(text).ok()
        };
        let digest = self.profile_digest.clone();
        let Some(profile_digest) =
            digest.or_else(|| of_profile(|own| Some(own.digest().to_string())))
        else {
            return Err(misused(
                "it does not say which printer profile the print was made for",
                "give --profile printer.json. For a print without any, take the digest that `feruscad fit coupon` told",
                json,
            ));
        };
        let name = self.printer.clone();
        let Some(printer) = name.or_else(|| of_profile(|own| own.name().map(str::to_owned))) else {
            return Err(misused(
                "it does not say which machine it is about, and the profile has no name",
                "give a name with --printer, always the same one for the same machine",
                json,
            ));
        };
        Ok(Setup {
            printer,
            profile_digest,
            filament: self.filament.clone(),
            slicer: self.slicer.clone(),
            nozzle_mm: self.nozzle,
            layer_mm: self.layer,
            walls: self.walls,
            flow_percent: self.flow,
            temperature_c: self.temp,
        })
    }

    fn known(&self, json: bool) -> Result<KnownSetup, Answer> {
        KnownSetup::try_from(self.setup(json)?).map_err(|fault| {
            let hint = "give --flow and --temp, as both change how parts fit";
            misused(&fault.reason, hint, json)
        })
    }
}

/// A gap with both of its numbers, for a program
fn gap_json(gap: DesignedGap) -> Value {
    json!({
        "per_side_mm": gap.per_side_mm(),
        "total_mm": gap.total_mm(),
        "basis": gap.basis().as_str(),
        "designed": gap.designed().as_str(),
    })
}

/// Rows of cells below their titles, each column as wide as its widest cell
fn table(titles: &[&str], rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let cells = rows.iter().map(|row| row[i].chars().count());
            cells.chain([title.chars().count()]).max().unwrap_or(0)
        })
        .collect();
    let line = |cells: &mut dyn Iterator<Item = &str>| {
        let padded: Vec<_> = cells
            .zip(&widths)
            .map(|(cell, &width)| format!("{cell:width$}"))
            .collect();
        format!("  {}\n", padded.join("  ").trim_end())
    };
    let mut out = line(&mut titles.iter().copied());
    for row in rows {
        out.push_str(&line(&mut row.iter().map(String::as_str)));
    }
    out
}

/// A number with its sign, and zero without one
fn signed(mm: f64) -> String {
    if mm > 0.0 {
        format!("+{mm}")
    } else {
        // zero may have a sign of its own
        format!("{}", mm + 0.0)
    }
}
