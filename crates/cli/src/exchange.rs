//! Filesystem boundary of the portable converter

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
};

use feruscad_exchange::{
    Exchange, ExchangeError, FileUnit, Format, Input, Inputs, Inventory, Limits, Policy, Refusal,
    Report, Selection, Session, SvgLook, Target, inventor_format, inventor_members,
    solidworks_format, solidworks_members_within, supported_formats,
};
use serde::Serialize;
use serde_json::json;

use crate::args::{ConvertArgs, OutputFormat, SourceArgs, SourceUnit, SvgStyle};
use crate::file::{self, Destinations, Taken};
use crate::{Answer, End, show};

#[derive(Serialize)]
struct Envelope<T> {
    ok: bool,
    #[serde(flatten)]
    body: T,
}

fn line(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string(value).expect("exchange reports contain only JSON data");
    text.push('\n');
    text
}

pub fn formats(json: bool) -> Answer {
    let pairs = supported_formats();
    let text = if json {
        line(&json!({"ok": true, "formats": pairs}))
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
        Format::F3d
            | Format::F3z
            | Format::Xt
            | Format::Xb
            | Format::Iges
            | Format::Fcstd
            | Format::Ipt
            | Format::Iam
            | Format::Sldprt
            | Format::Sldasm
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
        line(&Envelope {
            ok: false,
            body: Report::refused(source, request, target, error),
        })
    } else {
        let needs_repairs = matches!(error, ExchangeError::Refused(Refusal::RepairRequired));
        let mut text = format!("Conversion refused. {error}\n");
        if needs_repairs
            || matches!(target, Some(Target::Ipt))
            || source.is_some_and(|s| lists_losses(s.format))
            || matches!(error, ExchangeError::InvalidSource { .. })
        {
            let report = Report::refused(source, request, target, error);
            write_transfers(&mut text, &report);
        }
        if needs_repairs {
            text.push_str("Pass --allow-repairs to accept listed STEP repairs.\n");
        }
        text
    };
    Answer {
        text,
        end: End::Refused,
    }
}

fn read_sibling(path: &Path, remaining: usize) -> io::Result<Vec<u8>> {
    let metadata = path.symlink_metadata()?;
    let kind = metadata.file_type();
    if kind.is_symlink() {
        return Err(io::Error::other("symbolic link"));
    }
    #[cfg(unix)]
    if std::os::unix::fs::FileTypeExt::is_fifo(&kind) {
        return Err(io::Error::other("named pipe"));
    }
    if !kind.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    if metadata.len() > remaining as u64 {
        return Err(io::Error::other("exceeds the assembly input size limit"));
    }
    file::read(path)
}

#[derive(Clone, Copy)]
enum Assembly {
    Inventor,
    Solidworks,
}

impl Assembly {
    fn detect(name: &str, bytes: &[u8]) -> Option<Self> {
        // match the reader's precedence over an Inventor extension
        match solidworks_format(name, bytes) {
            Some(Format::Sldasm) => Some(Self::Solidworks),
            None if inventor_format(name, bytes) == Some(Format::Iam) => Some(Self::Inventor),
            _ => None,
        }
    }

    fn discover(self, bytes: &[u8], expanded: &mut usize, pending: &mut Vec<String>) {
        if *expanded == 0 {
            return;
        }
        let members = match self {
            // Inventor links are an uncompressed stream bounded by the input size
            Self::Inventor => inventor_members(bytes),
            Self::Solidworks => solidworks_members_within(bytes, expanded),
        };
        // keep the file for Exchange::open to report the failure with source context
        match members {
            Ok(names) => pending.extend(names),
            Err(Refusal::LimitExceeded) => *expanded = 0,
            Err(_) => {}
        }
    }
}

fn open(args: &SourceArgs, target: Option<Target>) -> Result<(Session, Vec<PathBuf>), Answer> {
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
    let limits = Limits::default();
    let reject = |e| refused(e, args.json, None, None, target);
    let Some(assembly) = Assembly::detect(&name, &bytes) else {
        return Exchange::open_owned(&name, bytes, unit, limits)
            .map(|session| (session, vec![]))
            .map_err(reject);
    };
    let (part_ext, assembly_ext) = match assembly {
        Assembly::Inventor => (Format::Ipt.extension(), Format::Iam.extension()),
        Assembly::Solidworks => (Format::Sldprt.extension(), Format::Sldasm.extension()),
    };
    let mut expanded = limits.expanded_bytes;
    let mut pending = Vec::new();
    assembly.discover(&bytes, &mut expanded, &mut pending);
    // only paths returned by the host directory listing can reach file::read
    let dir = args
        .file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let failure = |e| file_failure(dir, e, args.json);
    let mut siblings = HashMap::<String, Vec<_>>::new();
    for entry in fs::read_dir(dir).map_err(failure)? {
        let entry = entry.map_err(failure)?;
        let label = entry.file_name();
        if label == args.file.file_name().unwrap_or_default() {
            continue;
        }
        let Ok(label) = label.into_string() else {
            continue;
        };
        let path = entry.path();
        let Some(ext) = path.extension() else {
            continue;
        };
        let nested = ext.eq_ignore_ascii_case(assembly_ext);
        if nested || ext.eq_ignore_ascii_case(part_ext) {
            siblings
                .entry(label.to_ascii_lowercase())
                .or_default()
                .push((label, path, nested));
        }
    }
    let mut members = vec![];
    let mut paths = vec![];
    let mut total = bytes.len();
    let mut skipped = BTreeSet::new();
    while let Some(key) = pending.pop() {
        for (label, path, nested) in siblings.remove(&key).unwrap_or_default() {
            let data = match read_sibling(&path, limits.input_bytes.saturating_sub(total)) {
                Ok(data) => data,
                Err(error) => {
                    skipped.insert(format!("{label} ({error})"));
                    continue;
                }
            };
            total = total.saturating_add(data.len());
            if total > limits.input_bytes {
                return Err(reject(Refusal::LimitExceeded.into()));
            }
            if nested {
                assembly.discover(&data, &mut expanded, &mut pending);
            }
            members.push((label, data));
            paths.push(path);
        }
    }
    let mut inputs = Inputs::new(&name, &bytes);
    inputs.unit = unit;
    inputs.dependencies = members
        .iter()
        .map(|(name, bytes)| Input { name, bytes })
        .collect();
    Exchange::open(inputs, limits)
        .map(|session| (session, paths))
        .map_err(|mut error| {
            if !skipped.is_empty() {
                match &mut error {
                    ExchangeError::InvalidSource {
                        reason: Refusal::MissingMembers { skipped: list, .. },
                        ..
                    } => {
                        *list = skipped.into_iter().collect();
                    }
                    ExchangeError::InvalidSource {
                        reason: Refusal::InvalidInput { message },
                        ..
                    } => {
                        message.push_str(". Skipped ");
                        message.push_str(&skipped.into_iter().collect::<Vec<_>>().join(", "));
                    }
                    _ => {}
                }
            }
            reject(error)
        })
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
    let (session, _) = match open(args, None) {
        Ok(s) => s,
        Err(answer) => return answer,
    };
    let inv = session.inspect();
    let text = if args.json {
        line(&Envelope {
            ok: true,
            body: inv,
        })
    } else {
        let targets = if inv.targets.is_empty() {
            "none".to_owned()
        } else {
            inv.targets
                .iter()
                .map(|f| f.name())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut out = format!(
            "{}, units {}, targets {targets}\n",
            inv.format.name(),
            inv.unit.unwrap_or("unspecified"),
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
            if item.occurrences.is_empty() {
                writeln!(out, "{}  {}", item.id, item.name).unwrap();
            } else {
                writeln!(
                    out,
                    "{}  {}  {}",
                    item.id,
                    item.name,
                    item.occurrences.join(" ")
                )
                .unwrap();
            }
            if let Some(reason) = &item.missing {
                writeln!(out, "  unavailable: {reason}").unwrap();
            }
        }
        if let Some(history) = &inv.fusion_history {
            let params = history.parameters.len();
            let sketches = history.sketches.len() + history.spatial_sketches.len();
            let features = history.features.len();
            writeln!(
                out,
                "Fusion history (read-only): {params} {}, {sketches} {}, {features} {} (use --json for details)",
                show::counted(params, "parameter", "parameters"),
                show::counted(sketches, "sketch", "sketches"),
                show::counted(features, "feature", "features"),
            )
            .unwrap();
        }
        if !inv.inventor_history.is_empty() {
            let params: usize = inv
                .inventor_history
                .iter()
                .map(|h| h.parameters.len())
                .sum();
            let sketches: usize = inv.inventor_history.iter().map(|h| h.sketches.len()).sum();
            let features: usize = inv.inventor_history.iter().map(|h| h.features.len()).sum();
            writeln!(
                out,
                "Inventor history (read-only): {params} {}, {sketches} {}, {features} {} (use --json for details)",
                show::counted(params, "parameter", "parameters"),
                show::counted(sketches, "sketch", "sketches"),
                show::counted(features, "feature", "features"),
            )
            .unwrap();
        }
        if !inv.solidworks_history.is_empty() {
            let features: usize = inv
                .solidworks_history
                .iter()
                .map(|h| h.features.len())
                .sum();
            let equations: usize = inv
                .solidworks_history
                .iter()
                .map(|h| h.equations.len())
                .sum();
            writeln!(
                out,
                "SOLIDWORKS history (read-only): {features} {}, {equations} {} (use --json for details)",
                show::counted(features, "feature", "features"),
                show::counted(equations, "equation", "equations"),
            )
            .unwrap();
        }
        for transfer in &inv.transfers {
            write!(
                out,
                "{}  {}  {}",
                transfer.item,
                show::outcome_str(transfer.outcome),
                transfer.reason
            )
            .unwrap();
            if let Some(detail) = &transfer.consequence {
                write!(out, "  {detail}").unwrap();
            }
            out.push('\n');
            if let Some(remedy) = transfer.remedy {
                writeln!(out, "  hint: {remedy}").unwrap();
            }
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
        Format::Iam => {
            return Err(bad_command(
                "Inventor assemblies can only be read by feruscad convert",
                "Use --to ipt for a single solid, feruscad export --ipt for Inventor parts, or run feruscad formats.",
            ));
        }
        Format::F3d | Format::F3z => {
            return Err(bad_command(
                "Fusion files can only be read by feruscad convert",
                "Use feruscad export --f3d for Fusion parts, or run feruscad formats.",
            ));
        }
        Format::Sldprt | Format::Sldasm => {
            return Err(bad_command(
                "SOLIDWORKS files can only be read by feruscad convert",
                "Use feruscad export --sldprt for SOLIDWORKS parts, or run feruscad formats.",
            ));
        }
    };
    let (session, dependencies) = open(&args.source, Some(target))?;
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
    destinations.protect(Taken::Read, dependencies);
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
    // publish the artifact last so a failed report never replaces existing geometry
    if let Some((path, dest)) = report_file {
        let serialized = line(report);
        dest.stage(path, serialized.as_bytes())
            .and_then(|file| file.commit())
            .map_err(|e| file_failure(path, e, json))?;
    }
    if let Some(file) = staged {
        file.commit().map_err(|e| file_failure(&out, e, json))?;
    }
    let text = if json {
        line(&Envelope {
            ok: true,
            body: report,
        })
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
            "{}  {}  {}  {}",
            transfer.item,
            transfer.property,
            show::outcome_str(transfer.outcome),
            transfer.reason
        )
        .unwrap();
        if let Some(detail) = &transfer.consequence {
            writeln!(text, "  {detail}").unwrap();
        }
        if let Some(remedy) = transfer.remedy {
            writeln!(text, "  hint: {remedy}").unwrap();
        }
    }
}
