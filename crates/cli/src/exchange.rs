//! Filesystem boundary of the portable converter

use std::fmt::Write as _;
use std::io;
use std::path::Path;

use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, Format, Inventory, Limits, Policy, Report, Selection,
    Session, SvgLook, Target, supported_formats,
};
use serde::Serialize;
use serde_json::json;

use crate::args::{ConvertArgs, OutputFormat, SourceArgs, SourceUnit, SvgStyle};
use crate::file::{self, Destinations, Taken};
use crate::{Answer, End, show};

fn line(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string(value).expect("exchange reports contain only JSON data");
    text.push('\n');
    text
}

pub fn formats(json: bool) -> Answer {
    let pairs = supported_formats();
    let text = if json {
        line(&json!({"formats":pairs}))
    } else {
        let mut out = String::new();
        for pair in pairs {
            for target in pair.targets {
                writeln!(out, "{} -> {}", pair.source.name(), target.name()).unwrap();
            }
        }
        out
    };
    Answer {
        text,
        end: End::Done,
    }
}

impl From<OutputFormat> for Format {
    fn from(format: OutputFormat) -> Self {
        match format {
            OutputFormat::Step => Self::Step,
            OutputFormat::Xt => Self::Xt,
            OutputFormat::Xb => Self::Xb,
            OutputFormat::Iges => Self::Iges,
            OutputFormat::Fcstd => Self::Fcstd,
            OutputFormat::Ipt => Self::Ipt,
            OutputFormat::Threemf => Self::Threemf,
            OutputFormat::Obj => Self::Obj,
            OutputFormat::Glb => Self::Glb,
            OutputFormat::Stl => Self::Stl,
            OutputFormat::Dxf => Self::Dxf,
            OutputFormat::Svg => Self::Svg,
        }
    }
}

/// Whether a refusal has to name what the reader could not use
fn lists_losses(source: Format) -> bool {
    matches!(
        source,
        Format::F3d | Format::F3z | Format::Xt | Format::Xb | Format::Iges | Format::Fcstd
    )
}

fn refused(
    error: ExchangeError,
    json: bool,
    source: Option<&Inventory>,
    request: Option<Selection>,
    target: Option<Target>,
) -> Answer {
    let text = if json {
        line(&Report::refused(source, request, target, error))
    } else {
        let mut text = format!("Conversion refused. {error}\n");
        if matches!(target, Some(Target::Ipt))
            || source.is_some_and(|s| lists_losses(s.format))
            || matches!(error, ExchangeError::InvalidSource { .. })
        {
            let report = Report::refused(source, request, target, error);
            write_transfers(&mut text, &report);
        }
        text
    };
    Answer {
        text,
        end: End::Refused,
    }
}

fn open(args: &SourceArgs, target: Option<Target>) -> Result<Session, Answer> {
    let bytes = file::read(&args.file).map_err(|e| file_failure(&args.file, e, args.json))?;
    let name = args.file.file_name().unwrap_or_default().to_string_lossy();
    let unit = args.unit.map(|unit| match unit {
        SourceUnit::Um => FileUnit::Micron,
        SourceUnit::Mm => FileUnit::Millimeter,
        SourceUnit::Cm => FileUnit::Centimeter,
        SourceUnit::M => FileUnit::Meter,
        SourceUnit::In => FileUnit::Inch,
        SourceUnit::Ft => FileUnit::Foot,
    });
    Exchange::open_owned(&name, bytes, unit, Limits::default())
        .map_err(|e| refused(e, args.json, None, None, target))
}

fn file_failure(path: &Path, error: io::Error, json: bool) -> Answer {
    show::failure_of(
        "file_error",
        &format!("{}: {error}", path.display()),
        "Check the file and destination paths.",
        json,
    )
}

pub fn inspect(args: &SourceArgs) -> Answer {
    let session = match open(args, None) {
        Ok(s) => s,
        Err(answer) => return answer,
    };
    let inv = session.inspect();
    let text = if args.json {
        line(inv)
    } else {
        let mut out = format!(
            "{}, units {}, targets {}\n",
            inv.format.name(),
            inv.unit.unwrap_or("unspecified"),
            inv.targets
                .iter()
                .map(|f| f.name())
                .collect::<Vec<_>>()
                .join(", ")
        );
        writeln!(
            out,
            "Definitions: {} available, {} incomplete, {} unknown",
            inv.definitions.known, inv.definitions.incomplete, inv.definitions.unknown
        )
        .unwrap();
        writeln!(
            out,
            "Occurrences: {} available, {} incomplete, {} unknown",
            inv.occurrences.known, inv.occurrences.incomplete, inv.occurrences.unknown
        )
        .unwrap();
        for item in &inv.items {
            writeln!(
                out,
                "{}  {}  {}",
                item.id,
                item.name,
                item.occurrences.join(" ")
            )
            .unwrap();
            if let Some(reason) = &item.missing {
                writeln!(out, "  unavailable: {reason}").unwrap();
            }
        }
        for transfer in &inv.transfers {
            writeln!(
                out,
                "{}  {}  {}",
                transfer.item,
                transfer.reason,
                transfer.consequence.as_deref().unwrap_or("")
            )
            .unwrap();
        }
        out
    };
    Answer {
        text,
        end: End::Done,
    }
}

pub fn convert(args: &ConvertArgs) -> Answer {
    run(args).unwrap_or_else(|answer| answer)
}

fn run(args: &ConvertArgs) -> Result<Answer, Answer> {
    let json = args.source.json;
    let bad_command =
        |problem: &str, hint: &str| show::failure_of("bad_command", problem, hint, json);
    let format = match (args.to, &args.out) {
        (Some(format), _) => format.into(),
        (None, out) => out
            .as_deref()
            .and_then(Path::extension)
            .and_then(|extension| Format::from_extension(&extension.to_string_lossy()))
            .ok_or_else(|| {
                bad_command(
                    "the output extension names no known format",
                    "Give the format with --to.",
                )
            })?,
    };
    if args.svg_look.is_some() && format != Format::Svg {
        return Err(bad_command(
            "--svg-look requires --to svg",
            "Remove --svg-look or use --to svg.",
        ));
    }
    let target = match format {
        Format::Svg => Target::Svg(match args.svg_look.unwrap_or(SvgStyle::Cut) {
            SvgStyle::Cut => SvgLook::Cut,
            SvgStyle::Picture => SvgLook::Picture,
        }),
        Format::Ipt => Target::Ipt,
        Format::Step => Target::Step,
        Format::Xt => Target::Xt,
        Format::Xb => Target::Xb,
        Format::Iges => Target::Iges,
        Format::Fcstd => Target::Fcstd,
        Format::Threemf => Target::Threemf,
        Format::Obj => Target::Obj,
        Format::Glb => Target::Glb,
        Format::Stl => Target::StlBinary,
        Format::Dxf => Target::Dxf,
        Format::F3d | Format::F3z => {
            return Err(bad_command(
                "Fusion files can only be read",
                "Run feruscad formats for the available outputs.",
            ));
        }
    };
    let session = open(&args.source, Some(target))?;
    let request = if args.select.is_empty() {
        Selection::Whole
    } else {
        Selection::Subset(args.select.clone())
    };
    let refusal = |e| {
        refused(
            e,
            json,
            Some(session.inspect()),
            Some(request.clone()),
            Some(target),
        )
    };
    let policy = if args.allow_repairs {
        Policy::AllowRepairs
    } else {
        Policy::Standard
    };
    let plan = session
        .select(request.clone())
        .and_then(|selected| session.plan(selected, target, policy))
        .map_err(|e| refusal(e.into()))?;

    let input = &args.source.file;
    let out = args
        .out
        .clone()
        .unwrap_or_else(|| input.with_extension(format.extension()));
    let mut destinations = Destinations::default();
    destinations.protect(Taken::Read, [input.clone()]);
    let output = destinations
        .reserve(&out)
        .map_err(|e| file_failure(&out, e, json))?;
    let report_file = args
        .report
        .as_deref()
        .map(|path| {
            destinations
                .reserve(path)
                .map(|dest| (path, dest))
                .map_err(|e| file_failure(path, e, json))
        })
        .transpose()?;

    let mut bytes = Vec::new();
    let artifact;
    let (report, staged) = if args.dry_run {
        (plan.report(), None)
    } else {
        artifact = plan.execute(&mut bytes, |_| {}).map_err(refusal)?;
        let staged = output
            .stage(&out, &bytes)
            .map_err(|e| file_failure(&out, e, json))?;
        (artifact.report(), Some(staged))
    };
    let serialized = line(report);
    // publish the artifact last so a failed report never replaces existing geometry
    if let Some((path, dest)) = report_file {
        dest.stage(path, serialized.as_bytes())
            .and_then(|file| file.commit())
            .map_err(|e| file_failure(path, e, json))?;
    }
    if let Some(file) = staged {
        file.commit().map_err(|e| file_failure(&out, e, json))?;
    }
    let text = if json {
        serialized
    } else {
        let status = if args.dry_run { "Planned" } else { "Wrote" };
        let mut text = format!("{status} {}\n", out.display());
        if !report.excluded().is_empty() {
            writeln!(text, "Excluded {}", report.excluded().join(", ")).unwrap();
        }
        write_transfers(&mut text, report);
        text
    };
    Ok(Answer {
        text,
        end: End::Done,
    })
}

fn write_transfers(text: &mut String, report: &Report<'_>) {
    for transfer in report.transfers() {
        writeln!(
            text,
            "{}  {}  {:?}  {}",
            transfer.item, transfer.property, transfer.outcome, transfer.reason
        )
        .unwrap();
        if let Some(detail) = &transfer.consequence {
            writeln!(text, "  {detail}").unwrap();
        }
    }
}
