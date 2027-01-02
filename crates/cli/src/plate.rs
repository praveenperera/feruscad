//! Combine parts from several `.3mf` or verified `.fcad` designs onto one print plate

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use feruscad::{
    Brim, Budget, CombinedPlate, Exceptions, Fault, PlacedPlatePart, PlateError, PlateFilament,
    PlatePart, Supports,
};
use feruscad_lang::diagnostic::Code;
use feruscad_lang::json::Json;
use feruscad_lang::{FileName, Job, Limits, run};

use crate::args::{PlateArgs, PlateInputSpec, PlateSourceKind};
use crate::file::{Destinations, Staged, Taken, read};
use crate::model::read_model;
use crate::printer::{Chosen, For};
use crate::show::{
    answer_fields, failure, fault_json, fault_text, line, log_json, outcome_text, problems_json,
    with_warnings,
};
use crate::{Answer, End};

const DEFAULT_OUT: &str = "out/plate.3mf";

pub fn plate(args: &PlateArgs) -> Answer {
    written(args).unwrap_or_else(|answer| answer)
}

fn written(args: &PlateArgs) -> Result<Answer, Answer> {
    let start = Instant::now();
    let first = args.inputs.first().and_then(|spec| spec.path.parent());
    let chosen = Chosen::new(
        args.printer.as_deref(),
        args.bed_margin,
        &For::Model(first.unwrap_or(Path::new(""))),
        args.json,
    )?;
    let out = args.out.clone().unwrap_or_else(|| DEFAULT_OUT.into());
    let limits = Limits {
        time: Duration::from_secs(args.seconds),
        ..Limits::default()
    };
    let mut work = Work {
        args,
        chosen: &chosen,
        limits,
        read: chosen.file().map(Path::to_path_buf).into_iter().collect(),
        told: Vec::new(),
    };
    // one budget for all that the command does with the files
    let budget = Budget::new().time(limits.time).triangles(limits.triangles);
    let made = budget
        .run(|| Ok(work.make(&out)))
        .map_err(|fault| work.refused_by(&fault))??;
    let Work { read, told, .. } = work;
    write(&made.files, args, read)?;
    let elapsed = start.elapsed();
    let text = if args.json {
        success_json(&chosen, &made, &told, elapsed)
    } else {
        success_text(&chosen, &made, &told, elapsed)
    };
    Ok(Answer {
        text,
        end: End::Done,
    })
}

/// A plate with the files that it goes into
struct Made {
    plate: CombinedPlate,
    files: Files,
}

struct Files {
    threemf: (PathBuf, Vec<u8>),
    viewer: Option<(PathBuf, Vec<u8>)>,
    picture: Option<(PathBuf, feruscad::PlatePicture)>,
}

/// What a model says though nothing is wrong
struct Told {
    file: String,
    text: String,
    problems: Vec<Json>,
    log: Json,
    warnings: Vec<String>,
}

struct Work<'a> {
    args: &'a PlateArgs,
    chosen: &'a Chosen,
    limits: Limits,
    /// All files that it read, which no output may replace
    read: Vec<PathBuf>,
    told: Vec<Told>,
}

impl Work<'_> {
    fn make(&mut self, out: &Path) -> Result<Made, Answer> {
        let mut parts: Vec<PlatePart> = Vec::new();
        for spec in &self.args.inputs {
            self.read.push(spec.path.clone());
            parts.extend(match spec.kind {
                PlateSourceKind::ThreeMf => self.threemf_parts(spec)?,
                PlateSourceKind::Fcad => self.model_parts(spec)?,
            });
        }
        let title = stem_label(out, "plate");
        let plate = CombinedPlate::layout(&title, &self.chosen.printer, &parts)
            .map_err(|e| self.no_plate(&e))?;
        let fault = |fault: Fault| self.refused_by(&fault);
        let viewer = self.args.viewer.clone();
        let picture = self.args.picture.clone();
        let files = Files {
            threemf: (out.into(), plate.threemf().map_err(fault)?),
            viewer: viewer
                .map(|path| Ok((path, plate.viewer().map_err(fault)?.into_bytes())))
                .transpose()?,
            picture: picture
                .map(|path| Ok((path, plate.picture().map_err(fault)?)))
                .transpose()?,
        };
        Ok(Made { plate, files })
    }

    fn threemf_parts(&self, spec: &PlateInputSpec) -> Result<Vec<PlatePart>, Answer> {
        let label = spec.path.display().to_string();
        let bytes = read(&spec.path).map_err(|error| {
            let message = format!("{label} cannot be read: {error}");
            let hint = "check the path to the .3mf file";
            failure(Code::MissingFile, &message, hint, self.args.json)
        })?;
        let stem = stem_label(&spec.path, "part");
        PlatePart::from_threemf(&label, &stem, &bytes, spec.part.as_deref())
            .map_err(|e| self.no_plate(&e))
    }

    fn model_parts(&mut self, spec: &PlateInputSpec) -> Result<Vec<PlatePart>, Answer> {
        let source = read_model(&spec.path, self.args.json)?;
        let folder = spec.path.parent().unwrap_or(Path::new("")).to_path_buf();
        let seen: Mutex<Vec<PathBuf>> = Mutex::default();
        let outcome = run(&Job {
            source: &source,
            sizes: &[],
            printer: self.chosen.printer.clone(),
            limits: self.limits,
            read: &|name: FileName<'_>| {
                let path = match name {
                    FileName::OfModel(path) => folder.join(path),
                    FileName::OfCaller(path) => path.into(),
                };
                if let Ok(mut guard) = seen.lock() {
                    guard.push(path.clone());
                }
                read(&path)
            },
        });
        self.read.extend(seen.into_inner().unwrap_or_default());

        let file = source.name();
        let problems = problems_json(&source, &outcome);
        let mut text = String::new();
        outcome_text(&mut text, &source, &outcome);
        let Some(design) = outcome.design.clone() else {
            let _ = writeln!(text, "refused: {file} could not be built for plating");
            return Err(self.refused(problems, text));
        };
        let verified = match design.verify(&Exceptions::none()) {
            Ok(verified) => verified,
            Err(refused) => {
                let open: Vec<String> = refused.report.open().map(ToString::to_string).collect();
                let message = format!("{file} failed verification before plating");
                let hint = format!("run `feruscad check {file}` to inspect the failures");
                let _ = writeln!(text, "error[not_verified]: {message}");
                for item in &open {
                    let _ = writeln!(text, "  {item}");
                }
                let _ = writeln!(text, "  hint: {hint}");
                let problem = Json::Object(vec![
                    ("code", "not_verified".into()),
                    ("severity", "error".into()),
                    ("message", format!("{message}: {}", open.join("; ")).into()),
                    ("hint", hint.into()),
                ]);
                return Err(self.refused(problems.into_iter().chain([problem]).collect(), text));
            }
        };
        // two parts of one model say the same
        if self.told.iter().all(|own| own.file != file) {
            let answers = verified.report().answers.iter();
            let warnings = answers.filter(|a| a.is_warning && !a.verdict.is_open());
            self.told.push(Told {
                file: file.to_owned(),
                text,
                problems,
                log: log_json(&source, &outcome),
                warnings: warnings.map(ToString::to_string).collect(),
            });
        }
        let stem = stem_label(&spec.path, "part");
        PlatePart::from_verified(file, &stem, &verified, spec.part.as_deref())
            .map_err(|e| self.no_plate(&e))
    }

    /// The answer when no plate comes of inputs that could be read
    fn refused(&self, problems: Vec<Json>, text: String) -> Answer {
        let text = if self.args.json {
            line(vec![
                ("ok", Json::Bool(false)),
                ("printer", self.chosen.json()),
                ("problems", Json::List(problems)),
            ])
        } else {
            format!("{}\n{text}", self.chosen.text())
        };
        Answer {
            text,
            end: End::Refused,
        }
    }

    fn refused_by(&self, fault: &Fault) -> Answer {
        let mut text = String::new();
        fault_text(&mut text, fault);
        self.refused(vec![fault_json(fault)], text)
    }

    fn no_plate(&self, e: &PlateError) -> Answer {
        let answer = self.refused(vec![plate_error_json(e)], plate_error_text(e));
        let end = if e.is_refusal() {
            End::Refused
        } else {
            End::Failed
        };
        Answer { end, ..answer }
    }
}

/// Writes all files or none of them
fn write(files: &Files, args: &PlateArgs, read: Vec<PathBuf>) -> Result<(), Answer> {
    let refused = |path: &Path, option: &str, error: io::Error| {
        let message = format!("{} cannot be written: {error}", path.display());
        let hint = format!("name another file in a folder that is there with {option}");
        failure(Code::UnwritableFile, &message, &hint, args.json)
    };
    let (out, threemf) = &files.threemf;
    if args.out.is_none()
        && let Some(folder) = out.parent()
    {
        fs::create_dir_all(folder).map_err(|e| refused(folder, "--out", e))?;
    }
    let viewer = files.viewer.as_ref().map(|(path, html)| (path, &html[..]));
    let picture = files
        .picture
        .as_ref()
        .map(|(path, own)| (path, &own.png[..]));
    let all = [
        ("--out", Some((out, &threemf[..]))),
        ("--viewer", viewer),
        ("--picture", picture),
    ];
    let mut taken = Destinations::default();
    taken.protect(Taken::Read, read);
    let mut staged: Vec<(&str, &Path, Staged)> = Vec::new();
    for (option, file) in all {
        let Some((path, bytes)) = file else { continue };
        let place = taken.reserve(path);
        let file = place.and_then(|place| place.stage(path, bytes));
        staged.push((option, path, file.map_err(|e| refused(path, option, e))?));
    }
    for (option, path, file) in staged {
        file.commit().map_err(|e| refused(path, option, e))?;
    }
    Ok(())
}

fn stem_label(path: &Path, fallback: &str) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str());
    stem.filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

fn plate_error_json(err: &PlateError) -> Json {
    let mut fields = vec![
        ("code", err.code().into()),
        ("severity", "error".into()),
        ("message", err.to_string().into()),
        ("hint", Json::text_or_null(err.hint())),
    ];
    match err {
        PlateError::UnknownPart {
            source,
            requested,
            available,
        } => {
            fields.push(("source", source.as_str().into()));
            fields.push(("requested", requested.as_str().into()));
            fields.push((
                "available",
                Json::List(available.iter().map(|s| s.as_str().into()).collect()),
            ));
        }
        PlateError::SettingsRefused {
            source,
            part,
            issues,
        } => {
            fields.push(("source", source.as_str().into()));
            fields.push(("part", Json::text_or_null(part.as_deref())));
            fields.push((
                "issues",
                Json::List(issues.iter().map(|s| s.as_str().into()).collect()),
            ));
        }
        PlateError::LayoutRefused {
            plates_needed,
            answers,
            ..
        } => {
            let answers = answers.iter().map(|a| Json::Object(answer_fields(a)));
            fields.push(("plates_needed", (*plates_needed).into()));
            fields.push(("answers", Json::List(answers.collect())));
        }
        _ => {}
    }
    Json::Object(fields)
}

fn plate_error_text(err: &PlateError) -> String {
    let mut out = format!("error[{}]: {err}\n", err.code());
    if let PlateError::LayoutRefused { answers, .. } = err {
        for answer in answers.iter().filter(|a| a.verdict.is_open()) {
            let _ = writeln!(out, "  {} {answer}", answer.verdict.as_str());
        }
    }
    if let Some(hint) = err.hint() {
        let _ = writeln!(out, "  hint: {hint}");
    }
    out
}

fn success_text(chosen: &Chosen, made: &Made, told: &[Told], elapsed: Duration) -> String {
    let mut out = format!("{}\n", chosen.text());
    for own in told {
        out.push_str(&own.text);
    }
    let Made { plate, files } = made;
    for part in plate.parts() {
        let size = format!(
            "{:.1} x {:.1} x {:.1} mm",
            part.size.x.in_mm(),
            part.size.y.in_mm(),
            part.size.z.in_mm()
        );
        let provenance = if part.renamed {
            format!(" (from {}:{})", part.source, part.source_part)
        } else {
            format!(" (from {})", part.source)
        };
        let turn = if part.rotation_deg != 0.0 {
            ", turned 90°"
        } else {
            ""
        };
        let _ = write!(
            out,
            "{}{provenance}: {size}, {:.1} mm3, plate {} at ({:.1}, {:.1}) mm{turn}",
            part.name,
            part.volume.in_mm3(),
            part.plate,
            part.spot_mm[0],
            part.spot_mm[1]
        );
        let filaments: Vec<String> = part.filaments.iter().map(format_filament).collect();
        if !filaments.is_empty() {
            let _ = write!(out, ", filament {}", filaments.join(" and "));
        }
        if let Some(walls) = part.wall_loops {
            let plural = if walls.get() == 1 { "" } else { "s" };
            let _ = write!(out, ", {} wall loop{plural}", walls.get());
        }
        if let Some(infill) = part.infill {
            let _ = write!(out, ", {}% infill", infill.in_percent());
        }
        match part.supports {
            None => {}
            Some(Supports::Everywhere) => out.push_str(", supports everywhere"),
            Some(Supports::FromBed) => out.push_str(", supports from the bed"),
            Some(Supports::Off) => out.push_str(", supports off"),
        }
        match part.brim {
            None => {}
            Some(Brim::On) => out.push_str(", brim on"),
            Some(Brim::Auto) => out.push_str(", automatic brim"),
            Some(Brim::Width(wide)) => {
                let _ = write!(out, ", brim {:.1} mm wide", wide.in_mm());
            }
            Some(Brim::Off) => out.push_str(", brim off"),
        }
        out.push('\n');
    }

    let warnings = warnings(plate, told);
    for warning in &warnings {
        let _ = writeln!(out, "warning: {warning}");
    }

    let _ = writeln!(out, "wrote {}", files.threemf.0.display());
    if let Some((path, _)) = &files.viewer {
        let _ = writeln!(out, "wrote {}", path.display());
    }
    if let Some((path, own)) = &files.picture {
        let (path, width, height) = (path.display(), own.width, own.height);
        let _ = writeln!(out, "wrote {path} ({width} x {height} pixels)");
    }

    let count = plate.parts().len();
    let word = if count == 1 { "part" } else { "parts" };
    let of_models: usize = told.iter().map(|own| own.problems.len()).sum();
    let warned = with_warnings(warnings.len() + of_models);
    let time = elapsed.as_millis();
    let _ = writeln!(out, "ok: {count} {word} on 1 plate{warned}, in {time} ms");
    out
}

/// What somebody should look at, of the inputs and of the plate
fn warnings(plate: &CombinedPlate, told: &[Told]) -> Vec<String> {
    let of_models = told.iter().flat_map(|own| {
        let warnings = own.warnings.iter();
        warnings.map(|text| format!("{}: {text}", own.file))
    });
    let of_slots = plate.parts().iter().filter_map(|part| {
        Some(format!(
            "{}: filament slot {} of the only body of part {:?} does not count, as OrcaSlicer takes the one of the object",
            part.source, part.idle_slot?, part.source_part
        ))
    });
    of_models
        .chain(of_slots)
        .chain(plate.warnings().map(ToString::to_string))
        .collect()
}

fn format_filament(f: &PlateFilament) -> String {
    let color = f.color.map(|c| c.to_string());
    let unchosen = (!f.is_chosen).then(|| "not chosen, as the input names no slot".into());
    let label: Vec<String> = f.name.iter().cloned().chain(color).collect();
    let label = (!label.is_empty()).then(|| label.join(" "));
    let notes: Vec<String> = label.into_iter().chain(unchosen).collect();
    if notes.is_empty() {
        f.slot.to_string()
    } else {
        format!("{} ({})", f.slot, notes.join(", "))
    }
}

fn success_json(chosen: &Chosen, made: &Made, told: &[Told], elapsed: Duration) -> String {
    let Made { plate, files } = made;
    let path_json = |path: &Path| Json::from(path.display().to_string());
    let parts = plate.parts().iter().map(part_json).collect();
    let answers = plate.answers().iter();
    let answers = answers.map(|a| Json::Object(answer_fields(a))).collect();
    let warnings = warnings(plate, told).into_iter().map(Json::from).collect();
    let models = told.iter().map(|own| {
        Json::Object(vec![
            ("file", own.file.as_str().into()),
            ("problems", Json::List(own.problems.clone())),
            ("log", own.log.clone()),
        ])
    });
    let picture = files.picture.as_ref().map_or(Json::Null, |(path, own)| {
        Json::Object(vec![
            ("path", path_json(path)),
            ("width", own.width.into()),
            ("height", own.height.into()),
        ])
    });
    let viewer = files.viewer.as_ref();
    line(vec![
        ("ok", Json::Bool(true)),
        ("printer", chosen.json()),
        ("out", path_json(&files.threemf.0)),
        ("viewer", viewer.map_or(Json::Null, |(p, _)| path_json(p))),
        ("picture", picture),
        ("plates", 1usize.into()),
        ("parts", Json::List(parts)),
        ("answers", Json::List(answers)),
        ("warnings", Json::List(warnings)),
        ("models", Json::List(models.collect())),
        ("problems", Json::List(Vec::new())),
        ("elapsed_ms", Json::Number(elapsed.as_millis() as f64)),
    ])
}

fn part_json(part: &PlacedPlatePart) -> Json {
    let supports = part.supports.map(|s| match s {
        Supports::Everywhere => "everywhere",
        Supports::FromBed => "from-bed",
        Supports::Off => "off",
    });
    let (brim, brim_mm) = match part.brim {
        None => (None, None),
        Some(Brim::Auto) => (Some("auto"), None),
        Some(Brim::On) => (Some("on"), None),
        Some(Brim::Width(w)) => (Some("width"), Some(w.in_mm())),
        Some(Brim::Off) => (Some("off"), None),
    };
    let filaments = part
        .filaments
        .iter()
        .map(|f| {
            Json::Object(vec![
                ("slot", (f.slot as usize).into()),
                ("is_chosen", Json::Bool(f.is_chosen)),
                ("name", Json::text_or_null(f.name.as_deref())),
                ("color", Json::text_or_null(f.color.map(|c| c.to_string()))),
            ])
        })
        .collect();
    Json::Object(vec![
        ("name", part.name.as_str().into()),
        ("source", part.source.as_str().into()),
        ("source_part", part.source_part.as_str().into()),
        ("renamed", Json::Bool(part.renamed)),
        ("plate", part.plate.into()),
        (
            "spot_mm",
            Json::List(vec![
                Json::Number(part.spot_mm[0]),
                Json::Number(part.spot_mm[1]),
            ]),
        ),
        ("rotation_deg", Json::Number(part.rotation_deg)),
        (
            "size_mm",
            Json::List(vec![
                Json::Number(part.size.x.in_mm()),
                Json::Number(part.size.y.in_mm()),
                Json::Number(part.size.z.in_mm()),
            ]),
        ),
        ("volume_mm3", Json::Number(part.volume.in_mm3())),
        ("filaments", Json::List(filaments)),
        (
            "wall_loops",
            part.wall_loops
                .map_or(Json::Null, |w| usize::from(w.get()).into()),
        ),
        (
            "infill_percent",
            part.infill
                .map_or(Json::Null, |i| usize::from(i.in_percent()).into()),
        ),
        ("supports", Json::text_or_null(supports)),
        ("brim", Json::text_or_null(brim)),
        ("brim_mm", brim_mm.map_or(Json::Null, Json::Number)),
    ])
}
