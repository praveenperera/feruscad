//! A gauge and its mates, checked for the printer and written as files

use std::path::{Path, PathBuf};

use feruscad::feedback::{Coupon, CouponSpec, Target};
use feruscad::{DesignedGap, Exceptions, LayoutPolicy, Printer};
use feruscad_lang::diagnostic::Code;
use serde_json::json;

use super::args::CouponArgs;
use super::{HERE, misused, refused, signed, table, told};
use crate::file::put;
use crate::list::shell_word;
use crate::printer::{Chosen, For};
use crate::show::{failure, failure_of, file_hint};
use crate::{Answer, End};

/// The name of its design, and so of its project for a slicer
pub const NAME: &str = "fit-coupon";
/// The sheet with the size and the gap of every opening
const SHEET: &str = "coupon.json";

pub fn coupon(args: &CouponArgs) -> Result<Answer, Answer> {
    let json = args.json;
    let chosen = Chosen::new(
        args.printer.as_deref(),
        None,
        &For::Model(Path::new(HERE)),
        json,
    )?;
    let coupon = made(args)?;
    let design = coupon
        .design(&chosen.printer)
        .and_then(|own| own.with_name(NAME))
        .map_err(|fault| refused(&fault, json))?;
    let verified = design.verify(&Exceptions::none()).map_err(|refusal| {
        let all: Vec<_> = refusal.report.open().map(ToString::to_string).collect();
        let message = format!(
            "the coupon does not hold on this printer: {}",
            all.join("; ")
        );
        let hint = "take fewer or smaller sizes, fewer steps, or another --depth";
        let answer = failure_of("coupon_refused", &message, hint, json);
        Answer {
            end: End::Refused,
            ..answer
        }
    })?;

    let out = args
        .out
        .clone()
        .unwrap_or_else(|| PathBuf::from("out").join(NAME));
    let layout = if args.anew {
        LayoutPolicy::Regenerate
    } else {
        LayoutPolicy::Preserve
    };
    let export = verified.export_with(&out, layout).map_err(|fault| {
        let hint = file_hint(
            &fault,
            "take another folder with --out, or --anew if no project of the slicer uses these files",
        );
        failure_of(fault.code.as_str(), &format!("{}: {}", fault.subject, fault.reason), &hint, json)
    })?;
    let sheet = out.join(SHEET);
    let text = serde_json::to_string_pretty(&coupon.manifest).map_err(|error| error.to_string());
    text.and_then(|text| put(&sheet, format!("{text}\n").as_bytes()).map_err(|e| e.to_string()))
        .map_err(|error| {
            let message = format!("{} cannot be written: {error}", sheet.display());
            failure(
                Code::UnwritableFile,
                &message,
                "take another folder with --out",
                json,
            )
        })?;

    let mut files: Vec<_> = export
        .files
        .iter()
        .map(|own| own.display().to_string())
        .collect();
    files.push(sheet.display().to_string());
    let next = next_command(&sheet, &chosen, &coupon.manifest.targets);
    if json {
        let value = json!({
            "ok": true,
            "out": out.display().to_string(),
            "files": files,
            "manifest_file": sheet.display().to_string(),
            "manifest": coupon.manifest,
            "printer_profile": chosen.file().map(|own| own.display().to_string()),
            "profile_digest": chosen.printer.digest().to_string(),
            "next": next,
        });
        return Ok(told(&value, End::Done));
    }
    let mut text = format!("{}\n", chosen.text());
    text.push_str(&sheet_text(&coupon));
    for file in files
        .iter()
        .filter(|own| own.ends_with(".3mf") || own.ends_with(SHEET))
    {
        text.push_str(&format!("wrote {file}\n"));
    }
    text.push_str(&format!(
        "The numbers on the gauge are hundredths of a millimeter, beside an underlined {}. Print it without scaling and without hole compensation, try each mate in its row from the loosest opening on, and record what your hands say:\n  {next}\n",
        match args.basis.basis() {
            Some(feruscad::GapBasis::Total) => "T, as they count both sides together",
            _ => "S, as they count one side",
        }
    ));
    Ok(Answer {
        text,
        end: End::Done,
    })
}

fn made(args: &CouponArgs) -> Result<Coupon, Answer> {
    let json = args.json;
    let Some(basis) = args.basis.basis() else {
        return Err(misused(
            "it does not say what the steps count",
            "give --per-side or --total",
            json,
        ));
    };
    let steps: Result<Vec<_>, _> = args
        .steps
        .iter()
        .map(|own| DesignedGap::new(*own, basis))
        .collect();
    let spec = CouponSpec::Fit {
        geometry: args.kind.geometry(args.orientation),
        nominals: args.sizes.iter().map(|own| own.length()).collect(),
        steps: steps.map_err(|fault| refused(&fault, json))?,
        depth: args.depth.length(),
    };
    spec.build().map_err(|fault| refused(&fault, json))
}

fn sheet_text(coupon: &Coupon) -> String {
    let rows: Vec<_> = coupon
        .manifest
        .targets
        .iter()
        .map(|own| {
            let [per_side, total, designed] = match own.designed_gap {
                Some(gap) => [
                    signed(gap.per_side_mm()),
                    signed(gap.total_mm()),
                    gap.designed().to_string(),
                ],
                None => ["".into(), "".into(), "the mate".into()],
            };
            vec![
                own.feature.as_str().to_owned(),
                own.mark.clone().unwrap_or_default(),
                f64::from(own.nominal_mm).to_string(),
                f64::from(own.target_mm).to_string(),
                per_side,
                total,
                designed,
            ]
        })
        .collect();
    let titles = [
        "feature",
        "mark",
        "size mm",
        "drawn mm",
        "per side mm",
        "total mm",
        "designed",
    ];
    table(&titles, &rows)
}

/// The command that records the print, with words in capitals where only the caller knows
fn next_command(sheet: &Path, chosen: &Chosen, targets: &[Target]) -> String {
    let profile = match chosen.file() {
        Some(path) => format!("--profile {}", shell_word(&path.display().to_string())),
        None => format!("--profile-digest {}", chosen.printer.digest()),
    };
    let name = |own: &Printer| own.name().map_or_else(|| "NAME".into(), shell_word);
    let trials: Vec<_> = targets
        .iter()
        .filter(|own| own.designed_gap.is_some())
        .map(|own| format!("--trial {}=FIT", shell_word(own.feature.as_str())))
        .collect();
    format!(
        "feruscad fit record --manifest {} --id ID --date YYYY-MM-DD --printer {} {profile} --filament NAME --slicer NAME --nozzle MM --layer MM --walls N --flow PERCENT --temp CELSIUS --outcome worked {}",
        shell_word(&sheet.display().to_string()),
        name(&chosen.printer),
        trials.join(" "),
    )
}
