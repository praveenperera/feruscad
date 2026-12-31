//! Browser WebAssembly modeler for live `.fcad` evaluation, verification, viewer HTML, and verified 3MF and STEP exports

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

use feruscad::{
    Bed, Budget, Design, Exceptions, Input, InputValue, Point3, Prepared, Printer, Report, Solid,
    mm,
};
use feruscad_lang::diagnostic::Diagnostic;
use feruscad_lang::source::Source;
use feruscad_lang::{
    BuildOutcome, FileName, InputInfo, Job, Limits, check_only, input_default_spans, run,
};
use feruscad_units::{Dimension, Quantity};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_STEPS: u64 = 500_000;
const MAX_ELEMENTS: u64 = 250_000;
const MAX_LETTERS: u64 = 1_000_000;
const MAX_TRIANGLES: usize = 300_000;
const MAX_MEMORY: u64 = 512_000_000;
const MAX_TIME_MS: u64 = 15_000;

#[derive(Debug, Serialize)]
struct ModelInput {
    name: String,
    doc: String,
    kind: String,
    unit: String,
    default_value: Value,
    min: Option<Value>,
    max: Option<Value>,
    default_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_text: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    choices: Vec<String>,
}

#[derive(Debug, Serialize)]
struct InspectResponse {
    ok: bool,
    inputs: Vec<ModelInput>,
    errors: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct BudgetBounds {
    steps: Option<u64>,
    elements: Option<u64>,
    letters: Option<u64>,
    triangles: Option<usize>,
    time_ms: Option<u64>,
    memory_bytes: Option<u64>,
}

impl BudgetBounds {
    fn limits(&self) -> Limits {
        Limits {
            steps: self.steps.unwrap_or(MAX_STEPS).min(MAX_STEPS),
            elements: self.elements.unwrap_or(MAX_ELEMENTS).min(MAX_ELEMENTS),
            letters: self.letters.unwrap_or(MAX_LETTERS).min(MAX_LETTERS),
            triangles: self.triangles.unwrap_or(MAX_TRIANGLES).min(MAX_TRIANGLES),
            memory: self.memory_bytes.unwrap_or(MAX_MEMORY).min(MAX_MEMORY),
            time: Duration::from_millis(self.time_ms.unwrap_or(MAX_TIME_MS).min(MAX_TIME_MS)),
        }
    }
}

fn default_name() -> String {
    "design".to_owned()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RebuildRequest {
    #[serde(default = "default_name")]
    name: String,
    #[serde(default)]
    overrides: BTreeMap<String, String>,
    #[serde(default = "default_true")]
    include_3mf: bool,
    #[serde(default = "default_true")]
    include_viewer: bool,
    #[serde(default)]
    include_step: bool,
    #[serde(default)]
    bed_mm: Option<[f64; 3]>,
    #[serde(default)]
    limits: BudgetBounds,
}

#[derive(Debug, Serialize)]
struct PartSummary {
    name: String,
    bounds_mm: [f64; 3],
    volume_mm3: f64,
    triangle_count: usize,
}

/// What a design measures, which needs no checks
#[derive(Debug, Default, Serialize)]
struct Measures {
    part_count: usize,
    triangle_count: usize,
    bounds_mm: [f64; 3],
    volume_mm3: f64,
    parts: Vec<PartSummary>,
}

#[derive(Debug, Serialize)]
struct RebuildSummary {
    ok: bool,
    check_text: String,
    #[serde(flatten)]
    measures: Measures,
    warnings: Vec<String>,
    errors: Vec<String>,
}

#[derive(Debug, Serialize)]
struct RebuildResponse {
    ok: bool,
    patched_source: String,
    summary: RebuildSummary,
}

/// Names one evaluated build, so that its checks never land on a later edit
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
struct BuildId(u32);

#[derive(Debug, Serialize)]
struct PreviewResponse {
    ok: bool,
    build: BuildId,
    patched_source: String,
    summary: Measures,
}

#[derive(Default)]
struct ModelReply {
    json: Vec<u8>,
    viewer_html: Vec<u8>,
    threemf: Vec<u8>,
    step: Vec<u8>,
}

impl ModelReply {
    fn json(value: impl Serialize) -> Self {
        Self {
            json: serde_json::to_vec(&value).expect("model reply is JSON"),
            ..Self::default()
        }
    }
}

fn tidy(x: f64) -> f64 {
    (x * 1e6).round() / 1e6 + 0.0
}

fn parse_input_info(info: &InputInfo) -> ModelInput {
    let (low_text, high_text) = match &info.range {
        Some((low, high)) => (Some(low.clone()), Some(high.clone())),
        None => (None, None),
    };

    if info.ty == "Text" {
        let parse_chars = |text: Option<&str>| {
            text.and_then(|s| {
                let s = s.trim();
                s.strip_suffix(" characters")
                    .or_else(|| s.strip_suffix(" character"))
                    .unwrap_or(s)
                    .trim()
                    .parse::<i64>()
                    .ok()
            })
            .map(|v| json!(v))
        };
        let min = parse_chars(low_text.as_deref());
        let max = parse_chars(high_text.as_deref());
        return ModelInput {
            name: info.name.clone(),
            doc: info.doc.clone(),
            kind: "text".to_owned(),
            unit: String::new(),
            default_value: json!(info.default),
            min,
            max,
            default_text: info.default.clone(),
            min_text: low_text,
            max_text: high_text,
            choices: Vec::new(),
        };
    }

    if info.ty == "Bool" {
        let default_value = match info.default.trim() {
            "true" => json!(true),
            "false" => json!(false),
            _ => json!(info.default),
        };
        return ModelInput {
            name: info.name.clone(),
            doc: info.doc.clone(),
            kind: "bool".to_owned(),
            unit: String::new(),
            default_value,
            min: None,
            max: None,
            default_text: info.default.clone(),
            min_text: None,
            max_text: None,
            choices: Vec::new(),
        };
    }

    if !info.choices.is_empty() {
        return ModelInput {
            name: info.name.clone(),
            doc: info.doc.clone(),
            kind: "choice".to_owned(),
            unit: String::new(),
            default_value: json!(info.default),
            min: None,
            max: None,
            default_text: info.default.clone(),
            min_text: None,
            max_text: None,
            choices: info.choices.clone(),
        };
    }

    if info.ty == "Int" || (info.default.trim().parse::<i64>().is_ok() && info.ty != "Number") {
        let default_value = info
            .default
            .trim()
            .parse::<i64>()
            .map_or_else(|_| json!(info.default), |v| json!(v));
        let min = low_text
            .as_deref()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .map(|v| json!(v));
        let max = high_text
            .as_deref()
            .and_then(|s| s.trim().parse::<i64>().ok())
            .map(|v| json!(v));
        return ModelInput {
            name: info.name.clone(),
            doc: info.doc.clone(),
            kind: "int".to_owned(),
            unit: String::new(),
            default_value,
            min,
            max,
            default_text: info.default.clone(),
            min_text: low_text,
            max_text: high_text,
            choices: Vec::new(),
        };
    }

    if let Ok(quantity) = Quantity::parse(&info.default) {
        let kind = match quantity.dimension {
            Dimension::LENGTH => Some("length"),
            Dimension::ANGLE => Some("angle"),
            Dimension::NONE => Some("number"),
            _ => None,
        };
        if let Some(kind) = kind {
            let (value, unit) = quantity.in_usual_unit();
            let parse_bound = |text: Option<&str>| {
                text.and_then(|s| Quantity::parse(s).ok())
                    .map(|q| json!(tidy(q.in_usual_unit().0)))
            };
            return ModelInput {
                name: info.name.clone(),
                doc: info.doc.clone(),
                kind: kind.to_owned(),
                unit,
                default_value: json!(tidy(value)),
                min: parse_bound(low_text.as_deref()),
                max: parse_bound(high_text.as_deref()),
                default_text: info.default.clone(),
                min_text: low_text,
                max_text: high_text,
                choices: Vec::new(),
            };
        }
    }

    ModelInput {
        name: info.name.clone(),
        doc: info.doc.clone(),
        kind: "other".to_owned(),
        unit: String::new(),
        default_value: json!(info.default),
        min: None,
        max: None,
        default_text: info.default.clone(),
        min_text: low_text,
        max_text: high_text,
        choices: Vec::new(),
    }
}

fn inspect_model(source_bytes: &[u8]) -> ModelReply {
    if source_bytes.len() > Source::MOST_BYTES {
        return ModelReply::json(InspectResponse {
            ok: false,
            inputs: Vec::new(),
            errors: vec![format!(
                "model source exceeds maximum size of {} bytes",
                Source::MOST_BYTES
            )],
        });
    }
    let source_text = match std::str::from_utf8(source_bytes) {
        Ok(text) => text,
        Err(error) => {
            return ModelReply::json(InspectResponse {
                ok: false,
                inputs: Vec::new(),
                errors: vec![format!("model source is not valid UTF-8: {error}")],
            });
        }
    };
    let source = Source::new("model.fcad", source_text);
    let checked = check_only(&source);
    let errors: Vec<String> = checked
        .problems
        .iter()
        .filter(|p| p.is_error())
        .map(|p| p.render(&source))
        .collect();
    let inputs = checked.inputs.iter().map(parse_input_info).collect();
    ModelReply::json(InspectResponse {
        ok: errors.is_empty(),
        inputs,
        errors,
    })
}

fn no_external_files(_: FileName<'_>) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "external files are not available in browser showcase",
    ))
}

fn failed_reply(patched_source: String, check_text: String, errors: Vec<String>) -> ModelReply {
    ModelReply::json(RebuildResponse {
        ok: false,
        patched_source,
        summary: RebuildSummary {
            ok: false,
            check_text,
            measures: Measures::default(),
            warnings: Vec::new(),
            errors,
        },
    })
}

fn corner_text(at: Point3) -> String {
    format!("({:.3}, {:.3}, {:.3})", at.x, at.y, at.z)
}

fn write_parts_text(out: &mut String, design: &Design) {
    for part in design.parts() {
        for body in part.bodies() {
            let solid: &Solid = body.solid();
            let bounds = solid.bounds();
            let own = if body.name() == part.name() {
                String::new()
            } else {
                format!(" {}", body.name())
            };
            let what = if part.is_reference() {
                "reference part"
            } else {
                "part"
            };
            if part.is_reference() {
                let _ = writeln!(
                    out,
                    "{what} {}{own}: size {}, from {}, volume {:.3}",
                    part.name(),
                    corner_text(bounds.size()),
                    corner_text(bounds.low()),
                    solid.volume(),
                );
            } else {
                let _ = writeln!(
                    out,
                    "{what} {}{own}: size {}, from {}, volume {:.3}, rough solid mass {}",
                    part.name(),
                    corner_text(bounds.size()),
                    corner_text(bounds.low()),
                    solid.volume(),
                    body.solid_estimate().mass_text()
                );
            }
        }
    }
    let estimate = design.solid_estimate();
    let _ = writeln!(
        out,
        "printed parts: {estimate} ({}). It is no sliced print mass, which depends on walls, infill and supports",
        estimate.basis()
    );
}

fn measure_design(design: &Design) -> Measures {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    let mut total_triangles = 0usize;
    let mut parts = Vec::with_capacity(design.parts().len());

    for part in design.parts() {
        let mut p_low = [f64::INFINITY; 3];
        let mut p_high = [f64::NEG_INFINITY; 3];
        let mut p_tris = 0usize;
        let mut p_vol = 0.0f64;

        for body in part.bodies() {
            let solid = body.solid();
            let b = solid.bounds();
            let lo = [b.low().x.in_mm(), b.low().y.in_mm(), b.low().z.in_mm()];
            let hi = [b.high().x.in_mm(), b.high().y.in_mm(), b.high().z.in_mm()];
            for i in 0..3 {
                p_low[i] = p_low[i].min(lo[i]);
                p_high[i] = p_high[i].max(hi[i]);
                low[i] = low[i].min(lo[i]);
                high[i] = high[i].max(hi[i]);
            }
            p_tris += solid.triangle_count();
            p_vol += solid.volume().in_mm3();
        }
        total_triangles += p_tris;
        let p_bounds = if p_low[0].is_finite() {
            [
                tidy(p_high[0] - p_low[0]),
                tidy(p_high[1] - p_low[1]),
                tidy(p_high[2] - p_low[2]),
            ]
        } else {
            [0.0, 0.0, 0.0]
        };
        parts.push(PartSummary {
            name: part.name().to_string(),
            bounds_mm: p_bounds,
            volume_mm3: tidy(p_vol),
            triangle_count: p_tris,
        });
    }

    let bounds_mm = if low[0].is_finite() {
        [
            tidy(high[0] - low[0]),
            tidy(high[1] - low[1]),
            tidy(high[2] - low[2]),
        ]
    } else {
        [0.0, 0.0, 0.0]
    };
    let volume_mm3 = tidy(design.solid_estimate().volume.in_mm3());
    Measures {
        part_count: design.parts().len(),
        triangle_count: total_triangles,
        bounds_mm,
        volume_mm3,
        parts,
    }
}

enum CheckOutcome<'a> {
    Passed { warnings: usize },
    RefusedRequirements,
    ExportFailed(&'a [String]),
}

fn render_check_text(
    source: &Source,
    problems: &[Diagnostic],
    design: &Design,
    report: &Report,
    bed_mm: Option<[f64; 3]>,
    outcome: CheckOutcome<'_>,
) -> String {
    let mut out = String::new();
    if let Some([width, depth, height]) = bed_mm {
        let _ = writeln!(
            out,
            "printer with custom bed: {width} x {depth} x {height} mm"
        );
    } else {
        let _ = writeln!(
            out,
            "printer with defaults, as no printer.json lies beside the model"
        );
    }
    for problem in problems {
        let _ = writeln!(out, "{}", problem.render(source));
    }
    write_parts_text(&mut out, design);
    let _ = writeln!(out, "{report}\n{}", report.tally());
    match outcome {
        CheckOutcome::Passed { warnings: 0 } => out.push_str("ok\n"),
        CheckOutcome::Passed { warnings: 1 } => out.push_str("ok, with 1 warning\n"),
        CheckOutcome::Passed { warnings: n } => {
            let _ = writeln!(out, "ok, with {n} warnings");
        }
        CheckOutcome::RefusedRequirements => {
            let open = report.open().count();
            let all = report.answers.len();
            let _ = writeln!(out, "refused: {open} of {all} requirements are open");
        }
        CheckOutcome::ExportFailed(export_errors) => {
            for error in export_errors {
                let _ = writeln!(out, "{error}");
            }
            out.push_str("refused: export failed\n");
        }
    }
    out
}

fn format_fcad_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn format_input_literal(value: &InputValue) -> Option<String> {
    match value {
        InputValue::Quantity(q) => Some(q.to_string()),
        InputValue::Count(n) => Some(n.to_string()),
        InputValue::Switch(b) => Some(if *b { "true" } else { "false" }.to_owned()),
        InputValue::Choice(name) => Some(format!(".{name}")),
        InputValue::Text(text) => Some(format_fcad_text(text)),
        InputValue::File(_) | _ => None,
    }
}

/// Replaces the default literal expression of overridden top-level `input` declarations
/// using parsed AST spans while preserving surrounding formatting, ranges, and comments.
fn patch_source_defaults(source: &Source, inputs: &[Input]) -> String {
    let mut replacements: BTreeMap<&str, String> = BTreeMap::new();
    for input in inputs {
        if !input.is_default()
            && let Some(literal) = format_input_literal(input.value())
        {
            replacements.insert(input.name(), literal);
        }
    }
    if replacements.is_empty() {
        return source.text().to_owned();
    }

    let text = source.text();
    let mut edits: Vec<(std::ops::Range<usize>, &str)> = input_default_spans(source)
        .into_iter()
        .filter_map(|(name, range)| {
            let literal = replacements.get(name.as_str())?.as_str();
            (range.start <= range.end
                && range.end <= text.len()
                && text.is_char_boundary(range.start)
                && text.is_char_boundary(range.end))
            .then_some((range, literal))
        })
        .collect();
    if edits.is_empty() {
        return text.to_owned();
    }

    // apply from back to front so earlier byte offsets stay valid
    edits.sort_by_key(|a| std::cmp::Reverse(a.0.start));
    let mut out = text.to_owned();
    for (range, literal) in edits {
        out.replace_range(range, literal);
    }
    out
}

/// An evaluated model that can be shown now and checked later, without running it again
struct EvaluatedBuild {
    source: Source,
    problems: Vec<Diagnostic>,
    patched_source: String,
    prepared: Prepared,
    budget: Budget,
    include_viewer: bool,
    include_3mf: bool,
    include_step: bool,
    bed_mm: Option<[f64; 3]>,
}

/// The viewer page of a build, or why it has none. The checks usually tell the reason better
type ViewerPage = Result<Vec<u8>, String>;

impl EvaluatedBuild {
    /// Runs the model once, or gives the reply that tells why it made no design
    fn evaluate(request_bytes: &[u8], source_bytes: &[u8]) -> Result<Self, ModelReply> {
        let refused = |msg: String| failed_reply(String::new(), msg.clone(), vec![msg]);
        let request: RebuildRequest = serde_json::from_slice(request_bytes)
            .map_err(|error| refused(format!("invalid rebuild request: {error}")))?;
        if source_bytes.len() > Source::MOST_BYTES {
            return Err(refused(format!(
                "model source exceeds maximum size of {} bytes",
                Source::MOST_BYTES
            )));
        }
        let source_text = std::str::from_utf8(source_bytes)
            .map_err(|error| refused(format!("model source is not valid UTF-8: {error}")))?;

        let mut printer = Printer::unmeasured();
        if let Some([width, depth, height]) = request.bed_mm {
            if ![width, depth, height].into_iter().all(f64::is_finite) {
                return Err(refused("bed_mm dimensions must be finite".into()));
            }
            printer = printer
                .with_bed(Bed {
                    width: mm(width),
                    depth: mm(depth),
                    height: mm(height),
                })
                .map_err(|fault| refused(format!("invalid bed_mm: {fault}")))?;
        }
        let limits = request.limits.limits();
        let sizes: Vec<(String, String)> = request.overrides.into_iter().collect();
        let source = Source::new(format!("{}.fcad", request.name), source_text);
        let mut outcome = run(&Job {
            source: &source,
            sizes: &sizes,
            printer,
            limits,
            read: &no_external_files,
        });
        let design = match outcome.take_result() {
            BuildOutcome::Design(design) => design,
            BuildOutcome::BrokenRules(_)
            | BuildOutcome::Refused(_)
            | BuildOutcome::Incomplete(_) => {
                return Err(unbuilt_reply(&source, &outcome.checked.problems));
            }
        };

        let patched_source = patch_source_defaults(&source, design.inputs());
        let budget = Budget::new().time(limits.time).triangles(limits.triangles);
        let prepared = design
            .with_name(&request.name)
            .and_then(|named| budget.run(|| Ok(named.prepare())))
            .map_err(|fault| {
                let msg = fault.to_string();
                failed_reply(patched_source.clone(), msg.clone(), vec![msg])
            })?;
        Ok(Self {
            source,
            problems: outcome.checked.problems,
            patched_source,
            prepared,
            budget,
            include_viewer: request.include_viewer,
            include_3mf: request.include_3mf,
            include_step: request.include_step,
            bed_mm: request.bed_mm,
        })
    }

    fn viewer(&self) -> ViewerPage {
        if !self.include_viewer {
            return Ok(Vec::new());
        }
        self.budget
            .run(|| self.prepared.viewer())
            .map(|file| file.bytes().to_vec())
            .map_err(|fault| format!("viewer build failed: {fault}"))
    }

    /// Checks the design and builds its files. The viewer comes back only for a design that holds
    fn finish(self, viewer: ViewerPage) -> ModelReply {
        let Self {
            source,
            problems,
            patched_source,
            prepared,
            budget,
            include_viewer: _,
            include_3mf,
            include_step,
            bed_mm,
        } = self;
        let checked = match budget.run(|| Ok(prepared.verify(&Exceptions::none()))) {
            Ok(checked) => checked,
            Err(fault) => {
                let msg = format!("verification exceeded browser budget: {fault}");
                return failed_reply(patched_source, msg.clone(), vec![msg]);
            }
        };

        let (design, report) = match &checked {
            Ok(verified) => (verified.design(), verified.report()),
            Err(refused) => (&refused.design, &refused.report),
        };
        let mut warnings = model_warnings(&source, &problems);
        warnings.extend(
            report
                .answers
                .iter()
                .filter(|a| a.is_warning && !a.verdict.is_open())
                .map(ToString::to_string),
        );

        let mut viewer_html = Vec::new();
        let mut threemf = Vec::new();
        let mut step = Vec::new();
        let mut errors = Vec::new();
        match &checked {
            Ok(verified) => {
                match viewer {
                    Ok(page) => viewer_html = page,
                    Err(fault) => errors.push(fault),
                }
                if include_3mf {
                    match budget.run(|| verified.project_3mf()) {
                        Ok(file) => threemf = file.bytes().to_vec(),
                        Err(fault) => errors.push(format!("3MF export failed: {fault}")),
                    }
                }
                if include_step {
                    match budget.run(|| {
                        verified
                            .step_assembly()
                            .and_then(|assembly| assembly.write())
                    }) {
                        Ok(written) => step = written.into_text().into_bytes(),
                        Err(fault) => errors.push(format!("STEP export failed: {fault}")),
                    }
                }
            }
            Err(_) => errors.extend(report.open().map(|a| format!("{} {a}", a.verdict.as_str()))),
        }

        let outcome = match (&checked, errors.is_empty()) {
            (Ok(_), true) => CheckOutcome::Passed {
                warnings: warnings.len(),
            },
            (Ok(_), false) => CheckOutcome::ExportFailed(&errors),
            (Err(_), _) => CheckOutcome::RefusedRequirements,
        };
        let ok = matches!(outcome, CheckOutcome::Passed { .. });
        let check_text = render_check_text(&source, &problems, design, report, bed_mm, outcome);
        let mut reply = ModelReply::json(RebuildResponse {
            ok,
            patched_source,
            summary: RebuildSummary {
                ok,
                check_text,
                measures: measure_design(design),
                warnings,
                errors,
            },
        });
        if ok {
            reply.viewer_html = viewer_html;
            reply.threemf = threemf;
            reply.step = step;
        }
        reply
    }
}

fn model_warnings(source: &Source, problems: &[Diagnostic]) -> Vec<String> {
    problems
        .iter()
        .filter(|p| !p.is_error())
        .map(|p| p.render(source))
        .collect()
}

fn unbuilt_reply(source: &Source, problems: &[Diagnostic]) -> ModelReply {
    let mut check_text = String::new();
    let mut errors = Vec::new();
    for problem in problems {
        let rendered = problem.render(source);
        let _ = writeln!(check_text, "{rendered}");
        if problem.is_error() {
            errors.push(rendered);
        }
    }
    if errors.is_empty() {
        errors.push("model build failed without a design".to_owned());
    }
    let _ = writeln!(check_text, "refused: {}", errors.len());
    ModelReply::json(RebuildResponse {
        ok: false,
        patched_source: source.text().to_owned(),
        summary: RebuildSummary {
            ok: false,
            check_text,
            measures: Measures::default(),
            warnings: model_warnings(source, problems),
            errors,
        },
    })
}

fn rebuild_model(request_bytes: &[u8], source_bytes: &[u8]) -> ModelReply {
    match EvaluatedBuild::evaluate(request_bytes, source_bytes) {
        Ok(build) => {
            let viewer = build.viewer();
            build.finish(viewer)
        }
        Err(reply) => reply,
    }
}

/// A build whose preview is out and whose checks are still to come
struct PendingBuild {
    id: BuildId,
    build: EvaluatedBuild,
    viewer_fault: Option<String>,
}

/// Holds at most one evaluated build between its preview and its checks
#[derive(Default)]
struct Session {
    last: BuildId,
    pending: Option<PendingBuild>,
}

impl Session {
    /// Shows the model before its checks and keeps the build for [`Session::finish`]
    ///
    /// The build before it is gone, also when this model makes no design
    fn preview(&mut self, request_bytes: &[u8], source_bytes: &[u8]) -> ModelReply {
        self.pending = None;
        let build = match EvaluatedBuild::evaluate(request_bytes, source_bytes) {
            Ok(build) => build,
            Err(reply) => return reply,
        };
        self.last = BuildId(self.last.0.wrapping_add(1));
        let mut reply = ModelReply::json(PreviewResponse {
            ok: true,
            build: self.last,
            patched_source: build.patched_source.clone(),
            summary: measure_design(build.prepared.design()),
        });
        let viewer_fault = match build.viewer() {
            Ok(page) => {
                reply.viewer_html = page;
                None
            }
            Err(fault) => Some(fault),
        };
        self.pending = Some(PendingBuild {
            id: self.last,
            build,
            viewer_fault,
        });
        reply
    }

    /// Checks the build that `preview` showed. The host has its viewer already
    fn finish(&mut self, id: BuildId) -> ModelReply {
        match self.take(id) {
            Some(pending) => {
                let viewer = pending.viewer_fault.map_or(Ok(Vec::new()), Err);
                pending.build.finish(viewer)
            }
            None => {
                let msg = "a newer model replaced this one before its checks".to_owned();
                failed_reply(String::new(), msg.clone(), vec![msg])
            }
        }
    }

    fn take(&mut self, id: BuildId) -> Option<PendingBuild> {
        self.pending.take_if(|pending| pending.id == id)
    }
}

// only the exported C-ABI symbol names need the unsafe attribute
#[allow(unsafe_code)]
mod abi {
    use super::{BuildId, MAX_REQUEST_BYTES, ModelReply, Session, inspect_model, rebuild_model};
    use std::cell::RefCell;
    use std::mem;
    use std::ptr;

    #[derive(Default)]
    struct State {
        request: Vec<u8>,
        reply: ModelReply,
        session: Session,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    // host writes request bytes into this buffer before calling inspect or rebuild
    #[unsafe(no_mangle)]
    extern "C" fn model_reserve_v1(size: usize) -> *mut u8 {
        if size > MAX_REQUEST_BYTES {
            return ptr::null_mut();
        }
        STATE.with_borrow_mut(|state| {
            state.reply = ModelReply::default();
            state.request.resize(size, 0);
            state.request.as_mut_ptr()
        })
    }

    #[unsafe(no_mangle)]
    extern "C" fn model_inspect_v1(source_len: usize) {
        STATE.with_borrow_mut(|state| {
            let bytes = mem::take(&mut state.request);
            let source = &bytes[..source_len.min(bytes.len())];
            state.reply = inspect_model(source);
        });
    }

    #[unsafe(no_mangle)]
    extern "C" fn model_rebuild_v1(json_len: usize) {
        STATE.with_borrow_mut(|state| {
            let bytes = mem::take(&mut state.request);
            let split = json_len.min(bytes.len());
            let (request, source) = bytes.split_at(split);
            state.reply = rebuild_model(request, source);
        });
    }

    #[unsafe(no_mangle)]
    extern "C" fn model_preview_v1(json_len: usize) {
        STATE.with_borrow_mut(|state| {
            let bytes = mem::take(&mut state.request);
            let (request, source) = bytes.split_at(json_len.min(bytes.len()));
            state.reply = state.session.preview(request, source);
        });
    }

    #[unsafe(no_mangle)]
    extern "C" fn model_finish_v1(build: u32) {
        STATE.with_borrow_mut(|state| {
            state.reply = ModelReply::default();
            state.reply = state.session.finish(BuildId(build));
        });
    }

    // frees a build whose checks nobody waits for
    #[unsafe(no_mangle)]
    extern "C" fn model_discard_v1(build: u32) {
        STATE.with_borrow_mut(|state| drop(state.session.take(BuildId(build))));
    }

    // borrowed until the next request, low 32 bits address and high 32 bits length
    #[unsafe(no_mangle)]
    extern "C" fn model_read_v1(index: u32) -> u64 {
        STATE.with_borrow(|state| {
            let bytes = match index {
                0 => &state.reply.json,
                1 => &state.reply.viewer_html,
                2 => &state.reply.threemf,
                3 => &state.reply.step,
                _ => return 0,
            };
            ((bytes.len() as u64) << 32) | bytes.as_ptr() as u64
        })
    }

    #[cfg(test)]
    pub(super) mod test_support {
        use super::{STATE, model_read_v1, model_rebuild_v1};

        pub(crate) fn rebuild_and_read_step(
            request: &[u8],
            source: &[u8],
        ) -> (u64, u64, u64, Vec<u8>) {
            STATE.with_borrow_mut(|state| {
                state.request = [request, source].concat();
            });
            model_rebuild_v1(request.len());
            let slot3 = model_read_v1(3);
            let slot4 = model_read_v1(4);
            let (expected_slot3, step_bytes) = STATE.with_borrow(|state| {
                let bytes = &state.reply.step;
                (
                    ((bytes.len() as u64) << 32) | bytes.as_ptr() as u64,
                    bytes.clone(),
                )
            });
            (slot3, expected_slot3, slot4, step_bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL_BRACKET: &str = include_str!("../../../site/demos/wall-bracket/model.fcad");
    const SENSOR_ENCLOSURE: &str = include_str!("../../../site/demos/sensor-enclosure/model.fcad");
    const SPUR_GEARS: &str = include_str!("../../../site/demos/spur-gears/model.fcad");

    #[test]
    fn inspect_extracts_typed_inputs_and_ranges() {
        let reply = inspect_model(WALL_BRACKET.as_bytes());
        let data: Value = serde_json::from_slice(&reply.json).unwrap();
        assert_eq!(data["ok"], true, "{data}");
        let inputs = data["inputs"].as_array().unwrap();
        assert_eq!(inputs.len(), 3);
        assert_eq!(inputs[0]["name"], "width");
        assert_eq!(inputs[0]["kind"], "length");
        assert_eq!(inputs[0]["unit"], "mm");
        assert_eq!(inputs[0]["default_value"], 44.0);
        assert_eq!(inputs[0]["min"], 40.0);
        assert_eq!(inputs[0]["max"], 100.0);

        let gears = inspect_model(SPUR_GEARS.as_bytes());
        let data: Value = serde_json::from_slice(&gears.json).unwrap();
        assert_eq!(data["ok"], true, "{data}");
        let inputs = data["inputs"].as_array().unwrap();
        assert_eq!(inputs[0]["name"], "teeth");
        assert_eq!(inputs[0]["kind"], "int");
        assert_eq!(inputs[0]["unit"], "");
        assert_eq!(inputs[0]["default_value"], 36);
        assert_eq!(inputs[0]["min"], 24);
        assert_eq!(inputs[0]["max"], 60);
    }

    #[test]
    fn rebuild_updates_geometry_exports_3mf_and_patches_source() {
        let nominal_req = serde_json::to_vec(&json!({
            "name": "wall-bracket",
            "overrides": {},
            "include_3mf": true,
            "include_viewer": true
        }))
        .unwrap();
        let nominal = rebuild_model(&nominal_req, WALL_BRACKET.as_bytes());
        let nominal_json: Value = serde_json::from_slice(&nominal.json).unwrap();
        assert_eq!(nominal_json["ok"], true, "{nominal_json}");
        assert!(nominal.threemf.starts_with(b"PK"));
        assert!(!nominal.viewer_html.is_empty());
        assert_eq!(
            nominal_json["summary"]["bounds_mm"],
            json!([44.0, 55.0, 65.0])
        );

        let wide_req = serde_json::to_vec(&json!({
            "name": "wall-bracket",
            "overrides": { "width": "80mm" },
            "include_3mf": true,
            "include_viewer": true
        }))
        .unwrap();
        let wide = rebuild_model(&wide_req, WALL_BRACKET.as_bytes());
        let wide_json: Value = serde_json::from_slice(&wide.json).unwrap();
        assert_eq!(wide_json["ok"], true, "{wide_json}");
        assert_eq!(wide_json["summary"]["bounds_mm"], json!([80.0, 55.0, 65.0]));
        assert!(
            wide_json["summary"]["volume_mm3"].as_f64().unwrap()
                > nominal_json["summary"]["volume_mm3"].as_f64().unwrap()
        );
        assert_ne!(wide.threemf, nominal.threemf);
        assert_ne!(wide.viewer_html, nominal.viewer_html);

        let patched = wide_json["patched_source"].as_str().unwrap();
        assert!(patched.contains("input width: Length = 80mm in 40mm..=100mm"));
        // feeding patched source back with empty overrides produces identical bounds and volume
        let roundtrip = rebuild_model(&nominal_req, patched.as_bytes());
        let roundtrip_json: Value = serde_json::from_slice(&roundtrip.json).unwrap();
        assert_eq!(roundtrip_json["ok"], true, "{roundtrip_json}");
        assert_eq!(
            roundtrip_json["summary"]["bounds_mm"],
            wide_json["summary"]["bounds_mm"]
        );
        assert_eq!(
            roundtrip_json["summary"]["volume_mm3"],
            wide_json["summary"]["volume_mm3"]
        );
    }

    fn request(name: &str, overrides: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({ "name": name, "overrides": overrides })).unwrap()
    }

    fn read(reply: &ModelReply) -> Value {
        serde_json::from_slice(&reply.json).unwrap()
    }

    fn build_of(preview: &Value) -> BuildId {
        BuildId(u32::try_from(preview["build"].as_u64().unwrap()).unwrap())
    }

    const CYLINDER: &[u8] = br#"
fn build() -> Result<Design> {
    let body = cylinder(radius: 10mm, height: 20mm, at: (0mm, 0mm, 0mm))?
    design(parts: [part("pin", body)?])
}
"#;

    #[test]
    fn slot_three_returns_verified_step_and_clears_when_omitted() {
        let with_step = br#"{"include_step":true,"include_3mf":false,"include_viewer":false}"#;
        let (slot3, expected_slot3, slot4, bytes) =
            abi::test_support::rebuild_and_read_step(with_step, CYLINDER);
        assert!(bytes.starts_with(b"ISO-10303-21;"));
        assert_eq!(slot3, expected_slot3);
        assert_eq!(slot4, 0);

        let without_step = br#"{"include_step":false,"include_3mf":false,"include_viewer":false}"#;
        let (cleared_slot3, _, _, cleared_bytes) =
            abi::test_support::rebuild_and_read_step(without_step, CYLINDER);
        assert!(cleared_bytes.is_empty());
        assert_eq!(cleared_slot3 >> 32, 0);
    }

    #[test]
    fn post_verify_export_error_renders_as_export_failure() {
        let build = match EvaluatedBuild::evaluate(
            br#"{"include_viewer":false,"include_3mf":false,"include_step":false}"#,
            CYLINDER,
        ) {
            Ok(build) => build,
            Err(reply) => panic!("expected cylinder to evaluate: {}", read(&reply)),
        };
        let reply = build.finish(Err("viewer build failed: synthetic fault".to_owned()));
        let data = read(&reply);
        assert_eq!(data["ok"], false, "{data}");
        let check_text = data["summary"]["check_text"].as_str().unwrap();
        assert!(
            check_text.contains("viewer build failed: synthetic fault"),
            "{check_text}"
        );
        assert!(
            check_text.contains("refused: export failed"),
            "{check_text}"
        );
        assert!(
            !check_text.contains("0 of"),
            "export failure should not report 0 open requirements:\n{check_text}"
        );
    }

    #[test]
    fn step_is_opt_in_and_only_available_after_verification() {
        for request in [b"{}".as_slice(), br#"{"include_step":false}"#] {
            let reply = rebuild_model(request, CYLINDER);
            assert_eq!(read(&reply)["ok"], true);
            assert!(reply.step.is_empty());
        }

        let request = br#"{"include_step":true}"#;
        let whole = rebuild_model(request, CYLINDER);
        assert_eq!(read(&whole)["ok"], true, "{}", read(&whole));
        let text = std::str::from_utf8(&whole.step).unwrap();
        assert!(text.starts_with("ISO-10303-21;"));
        assert!(text.trim_end().ends_with("END-ISO-10303-21;"));
        assert!(text.contains("CYLINDRICAL_SURFACE("));

        let mut session = Session::default();
        let preview = session.preview(request, CYLINDER);
        assert!(preview.step.is_empty());
        let finished = session.finish(build_of(&read(&preview)));
        assert_eq!(finished.step, whole.step);
    }

    #[test]
    fn smaller_bed_refuses_a_beam_and_withholds_both_exports() {
        let beam = br#"
fn build() -> Result<Design> {
    let body = box(width: 200mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    design(parts: [part("beam", body)?])
}
"#;
        let default = read(&rebuild_model(b"{}", beam));
        assert_eq!(default["ok"], true, "{default}");
        assert!(
            default["summary"]["check_text"]
                .as_str()
                .unwrap()
                .starts_with("printer with defaults, as no printer.json lies beside the model\n")
        );

        let reply = rebuild_model(br#"{"bed_mm":[180,180,180],"include_step":true}"#, beam);
        let data = read(&reply);
        assert_eq!(data["ok"], false, "{data}");
        let summary = &data["summary"];
        assert!(
            summary["check_text"]
                .as_str()
                .unwrap()
                .starts_with("printer with custom bed: 180 x 180 x 180 mm")
        );
        let errors = summary["errors"].to_string();
        assert!(
            errors.contains("beam") && errors.contains("bed"),
            "{errors}"
        );
        assert!(reply.threemf.is_empty() && reply.step.is_empty());
    }

    #[test]
    fn custom_bed_bounds_the_arranged_3mf_parts() {
        let parts = br#"
fn build() -> Result<Design> {
    require printer.bed().x == 180mm, "expected the selected bed"
    let one = box(width: 160mm, depth: 50mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let two = box(width: 160mm, depth: 50mm, height: 10mm, center: (300mm, 0mm, 5mm))?
    design(parts: [part("one", one)?, part("two", two)?])
}
"#;
        let reply = rebuild_model(br#"{"bed_mm":[180,180,180]}"#, parts);
        assert_eq!(read(&reply)["ok"], true, "{}", read(&reply));
        // Read the packaged model with its build transforms applied.
        let file = feruscad::MeshFile::threemf(&reply.threemf).unwrap();
        assert_eq!(file.parts().len(), 2);
        for part in file.parts() {
            let bounds = part.bounds().unwrap();
            for point in [bounds.low(), bounds.high()] {
                for axis in [point.x, point.y] {
                    assert!((0.0..=180.0).contains(&axis.in_mm()), "{bounds:?}");
                }
            }
        }
    }

    #[test]
    fn invalid_bed_dimensions_are_structured_refusals() {
        for dimensions in ["0,180,180", "180,-10,180", "180,180,99999", "1e999,180,180"] {
            let request = format!(r#"{{"bed_mm":[{dimensions}]}}"#);
            let reply = rebuild_model(request.as_bytes(), CYLINDER);
            let data = read(&reply);
            assert_eq!(data["ok"], false, "{data}");
            assert!(!data["summary"]["errors"][0].as_str().unwrap().is_empty());
            assert!(reply.threemf.is_empty() && reply.step.is_empty());
        }
    }

    #[test]
    fn preview_and_finish_give_what_one_rebuild_gives() {
        for (name, source, overrides) in [
            ("wall-bracket", WALL_BRACKET, json!({ "width": "80mm" })),
            (
                "sensor-enclosure",
                SENSOR_ENCLOSURE,
                json!({ "board_x": "75mm" }),
            ),
        ] {
            let request = request(name, overrides);
            let whole = rebuild_model(&request, source.as_bytes());
            let whole_json = read(&whole);
            assert_eq!(whole_json["ok"], true, "{whole_json}");

            let mut session = Session::default();
            let shown = session.preview(&request, source.as_bytes());
            let shown_json = read(&shown);
            assert_eq!(shown_json["ok"], true, "{shown_json}");
            assert_eq!(shown_json["build"], 1);
            assert_eq!(shown_json["patched_source"], whole_json["patched_source"]);
            for key in ["bounds_mm", "part_count", "triangle_count", "volume_mm3"] {
                assert_eq!(
                    shown_json["summary"][key], whole_json["summary"][key],
                    "{key}"
                );
            }
            assert!(shown_json["summary"]["check_text"].is_null());
            assert_eq!(shown.viewer_html, whole.viewer_html);
            assert!(shown.threemf.is_empty());

            let finished = session.finish(build_of(&shown_json));
            assert_eq!(read(&finished), whole_json);
            assert_eq!(finished.threemf, whole.threemf);
            assert!(finished.viewer_html.is_empty());
            assert!(session.pending.is_none());
        }
    }

    #[test]
    fn finish_only_checks_the_latest_preview() {
        let mut session = Session::default();
        let mut show = |width: &str| {
            let request = request("wall-bracket", json!({ "width": width }));
            read(&session.preview(&request, WALL_BRACKET.as_bytes()))
        };
        let old = build_of(&show("50mm"));
        let new = build_of(&show("80mm"));
        assert_ne!(old, new);

        let stale = session.finish(old);
        assert_eq!(read(&stale)["ok"], false);
        assert!(stale.threemf.is_empty());

        let latest = read(&session.finish(new));
        assert_eq!(latest["ok"], true, "{latest}");
        assert_eq!(latest["summary"]["bounds_mm"], json!([80.0, 55.0, 65.0]));
        assert_eq!(read(&session.finish(new))["ok"], false);
    }

    #[test]
    fn a_failed_preview_drops_the_build_before_it() {
        let mut session = Session::default();
        let good = request("wall-bracket", json!({}));
        let id = build_of(&read(&session.preview(&good, WALL_BRACKET.as_bytes())));
        let bad = request("wall-bracket", json!({ "width": "999mm" }));
        let failed = session.preview(&bad, WALL_BRACKET.as_bytes());
        assert_eq!(read(&failed)["ok"], false);
        assert!(failed.viewer_html.is_empty());
        assert!(session.pending.is_none());
        assert_eq!(read(&session.finish(id))["ok"], false);
    }

    #[test]
    fn checks_refuse_a_bad_model_after_its_preview() {
        let clash = r#"
fn build() -> Result<Design> {
    let one = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let two = box(width: 20mm, depth: 20mm, height: 10mm, center: (5mm, 0mm, 5mm))?
    design(parts: [part("one", one)?, part("two", two)?])
}
"#;
        let too_wide = r#"
fn build() -> Result<Design> {
    let body = box(width: 900mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    design(parts: [part("beam", body)?])
}
"#;
        // its tails are wider than the bar, so it has no pieces to show
        let uncut = r#"
fn build() -> Result<Design> {
    let bar = box(width: 80mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let joint: Joint = .Dovetails(slide: -Z, depth: 400mm)
    let cut = plane(at: (0mm, 0mm, 0mm), facing: X)?
    design(parts: [split("bar", bar, seams: [seam(cut, joint)?])?])
}
"#;
        for (source, has_viewer, told) in [
            (clash, true, "two"),
            (too_wide, true, "beam"),
            (uncut, false, "bar"),
        ] {
            let mut session = Session::default();
            let shown = session.preview(&request("shape", json!({})), source.as_bytes());
            let shown_json = read(&shown);
            assert_eq!(shown_json["ok"], true, "{shown_json}");
            assert_eq!(!shown.viewer_html.is_empty(), has_viewer);

            let finished = session.finish(build_of(&shown_json));
            let data = read(&finished);
            assert_eq!(data["ok"], false, "{data}");
            let first = data["summary"]["errors"][0].as_str().unwrap();
            assert!(first.contains(told), "{first}");
            assert!(finished.threemf.is_empty());
        }
    }

    #[test]
    fn out_of_range_override_returns_structured_refusal() {
        let bad_req = serde_json::to_vec(&json!({
            "name": "wall-bracket",
            "overrides": { "width": "999mm" },
            "include_3mf": true,
            "include_viewer": true
        }))
        .unwrap();
        let reply = rebuild_model(&bad_req, WALL_BRACKET.as_bytes());
        let data: Value = serde_json::from_slice(&reply.json).unwrap();
        assert_eq!(data["ok"], false, "{data}");
        assert!(!data["summary"]["errors"].as_array().unwrap().is_empty());
        assert!(reply.threemf.is_empty());
        assert!(reply.viewer_html.is_empty());
    }

    #[test]
    fn inspect_keeps_numeric_looking_text_inputs_as_text_with_char_limits() {
        let source = r#"
/// Tag with digits
input label: Text = "123" in 1..=40
/// Tag looking like a length
input size_tag: Text = "10mm" in 2..=20

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let _ = size_tag
    design(parts: [part(label, body)?], requirements: [])
}
"#;
        let reply = inspect_model(source.as_bytes());
        let data: Value = serde_json::from_slice(&reply.json).unwrap();
        assert_eq!(data["ok"], true, "{data}");
        let inputs = data["inputs"].as_array().unwrap();
        assert_eq!(inputs[0]["name"], "label");
        assert_eq!(inputs[0]["kind"], "text");
        assert_eq!(inputs[0]["default_value"], "123");
        assert_eq!(inputs[0]["min"], 1);
        assert_eq!(inputs[0]["max"], 40);
        assert_eq!(inputs[1]["name"], "size_tag");
        assert_eq!(inputs[1]["kind"], "text");
        assert_eq!(inputs[1]["default_value"], "10mm");
        assert_eq!(inputs[1]["min"], 2);
        assert_eq!(inputs[1]["max"], 20);
    }

    #[test]
    fn patch_source_handles_multiline_and_parenthesized_defaults() {
        let split_after_eq = WALL_BRACKET.replace(
            "input width: Length = 44mm in 40mm..=100mm",
            "input width: Length =\n    44mm in 40mm..=100mm",
        );
        let parenthesized = WALL_BRACKET.replace(
            "input width: Length = 44mm in 40mm..=100mm",
            "input width: Length = (\n    44mm\n) in 40mm..=100mm",
        );
        let wide_req = serde_json::to_vec(&json!({
            "name": "wall-bracket",
            "overrides": { "width": "80mm" },
            "include_3mf": false,
            "include_viewer": false
        }))
        .unwrap();
        let nominal_req = serde_json::to_vec(&json!({
            "name": "wall-bracket",
            "overrides": {},
            "include_3mf": false,
            "include_viewer": false
        }))
        .unwrap();

        for variant in [split_after_eq, parenthesized] {
            let wide = rebuild_model(&wide_req, variant.as_bytes());
            let wide_json: Value = serde_json::from_slice(&wide.json).unwrap();
            assert_eq!(wide_json["ok"], true, "{wide_json}");
            assert_eq!(wide_json["summary"]["bounds_mm"], json!([80.0, 55.0, 65.0]));

            let patched = wide_json["patched_source"].as_str().unwrap();
            let roundtrip = rebuild_model(&nominal_req, patched.as_bytes());
            let roundtrip_json: Value = serde_json::from_slice(&roundtrip.json).unwrap();
            assert_eq!(roundtrip_json["ok"], true, "{roundtrip_json}");
            assert_eq!(
                roundtrip_json["summary"]["bounds_mm"],
                json!([80.0, 55.0, 65.0]),
                "patched source lost override:\n{patched}"
            );
        }
    }

    #[test]
    fn patch_source_escapes_text_interpolation_braces() {
        let source = r#"
/// Custom label
input label: Text = "box" in 1..=40

fn build() -> Result<Design> {
    let body = box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let _ = label
    design(parts: [part("block", body)?], requirements: [])
}
"#;
        let req = serde_json::to_vec(&json!({
            "name": "text-test",
            "overrides": { "label": "item {x} \\ \"ok\" end}" },
            "include_3mf": false,
            "include_viewer": false
        }))
        .unwrap();
        let built = rebuild_model(&req, source.as_bytes());
        let built_json: Value = serde_json::from_slice(&built.json).unwrap();
        assert_eq!(built_json["ok"], true, "{built_json}");
        let patched = built_json["patched_source"].as_str().unwrap();
        assert!(
            patched.contains(r#"item \{x\} \\ \"ok\" end\}"#),
            "{patched}"
        );

        let nominal_req = serde_json::to_vec(&json!({
            "name": "text-test",
            "overrides": {},
            "include_3mf": false,
            "include_viewer": false
        }))
        .unwrap();
        let roundtrip = rebuild_model(&nominal_req, patched.as_bytes());
        let roundtrip_json: Value = serde_json::from_slice(&roundtrip.json).unwrap();
        assert_eq!(
            roundtrip_json["ok"], true,
            "roundtrip failed:\n{patched}\n{roundtrip_json}"
        );

        let inspected = inspect_model(patched.as_bytes());
        let inspected_json: Value = serde_json::from_slice(&inspected.json).unwrap();
        assert_eq!(inspected_json["ok"], true, "{inspected_json}");
        assert_eq!(
            inspected_json["inputs"][0]["default_value"],
            "item {x} \\ \"ok\" end}"
        );
    }
}
