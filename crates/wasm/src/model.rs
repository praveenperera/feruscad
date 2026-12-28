//! Browser WebAssembly modeler for live `.fcad` evaluation, verification, viewer HTML, and `.3mf` export

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

use feruscad::{
    Budget, Design, Exceptions, Input, InputValue, Point3, Printer, Report, Solid, Verified,
};
use feruscad_lang::diagnostic::Diagnostic;
use feruscad_lang::source::Source;
use feruscad_lang::{BuildOutcome, FileName, InputInfo, Job, Limits, check_only, run};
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
    limits: BudgetBounds,
}

#[derive(Debug, Serialize)]
struct PartSummary {
    name: String,
    bounds_mm: [f64; 3],
    volume_mm3: f64,
    triangle_count: usize,
}

#[derive(Debug, Serialize)]
struct RebuildSummary {
    ok: bool,
    check_text: String,
    part_count: usize,
    triangle_count: usize,
    bounds_mm: [f64; 3],
    volume_mm3: f64,
    warnings: Vec<String>,
    errors: Vec<String>,
    parts: Vec<PartSummary>,
}

#[derive(Debug, Serialize)]
struct RebuildResponse {
    ok: bool,
    patched_source: String,
    summary: RebuildSummary,
}

#[derive(Default)]
struct ModelReply {
    json: Vec<u8>,
    viewer_html: Vec<u8>,
    threemf: Vec<u8>,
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
    if info.ty == "Int"
        || (info.choices.is_empty()
            && info.default.trim().parse::<i64>().is_ok()
            && info.ty != "Number")
    {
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

    let kind = if info.ty == "Text" { "text" } else { "other" };
    ModelInput {
        name: info.name.clone(),
        doc: info.doc.clone(),
        kind: kind.to_owned(),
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
            part_count: 0,
            triangle_count: 0,
            bounds_mm: [0.0, 0.0, 0.0],
            volume_mm3: 0.0,
            warnings: Vec::new(),
            errors,
            parts: Vec::new(),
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
        "all parts: {estimate} ({}). It is no sliced print mass, which depends on walls, infill and supports",
        estimate.basis()
    );
}

fn measure_design(design: &Design) -> (usize, usize, [f64; 3], f64, Vec<PartSummary>) {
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
    (
        design.parts().len(),
        total_triangles,
        bounds_mm,
        volume_mm3,
        parts,
    )
}

fn render_check_text(
    source: &Source,
    problems: &[Diagnostic],
    design: &Design,
    report: &Report,
    ok: bool,
    warnings_count: usize,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "printer with defaults, as no printer.json lies beside the model"
    );
    for problem in problems {
        let _ = writeln!(out, "{}", problem.render(source));
    }
    write_parts_text(&mut out, design);
    let _ = writeln!(out, "{report}\n{}", report.tally());
    if ok {
        match warnings_count {
            0 => out.push_str("ok\n"),
            1 => out.push_str("ok, with 1 warning\n"),
            n => {
                let _ = writeln!(out, "ok, with {n} warnings");
            }
        }
    } else {
        let open = report.open().count();
        let all = report.answers.len();
        let _ = writeln!(out, "refused: {open} of {all} requirements are open");
    }
    out
}

fn format_input_literal(value: &InputValue) -> Option<String> {
    match value {
        InputValue::Quantity(q) => Some(q.to_string()),
        InputValue::Count(n) => Some(n.to_string()),
        InputValue::Switch(b) => Some(if *b { "true" } else { "false" }.to_owned()),
        InputValue::Choice(name) => Some(format!(".{name}")),
        InputValue::Text(text) => serde_json::to_string(text).ok(),
        InputValue::File(_) | _ => None,
    }
}

/// Replaces the default literal expression of overridden top-level `input` declarations
/// while preserving all surrounding formatting, ranges, and comments.
fn patch_source_defaults(source: &str, inputs: &[Input]) -> String {
    let mut replacements: BTreeMap<&str, String> = BTreeMap::new();
    for input in inputs {
        if !input.is_default()
            && let Some(literal) = format_input_literal(input.value())
        {
            replacements.insert(input.name(), literal);
        }
    }
    if replacements.is_empty() {
        return source.to_owned();
    }

    let mut out = String::with_capacity(source.len() + 64);
    let mut brace_depth = 0usize;
    let mut in_string = false;

    for segment in source.split_inclusive('\n') {
        let (line, newline) = match segment.strip_suffix('\n') {
            Some(stripped) => (stripped, "\n"),
            None => (segment, ""),
        };
        let (line_body, cr) = match line.strip_suffix('\r') {
            Some(stripped) => (stripped, "\r"),
            None => (line, ""),
        };

        let patched = if brace_depth == 0 && !in_string {
            patch_input_line(line_body, &replacements)
        } else {
            None
        };
        match patched {
            Some(new_line) => out.push_str(&new_line),
            None => out.push_str(line_body),
        }
        out.push_str(cr);
        out.push_str(newline);

        // track top-level brace depth outside strings and line comments
        let bytes = line_body.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if in_string {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'"' {
                    in_string = false;
                }
                i += 1;
                continue;
            }
            if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            match bytes[i] {
                b'"' => in_string = true,
                b'{' => brace_depth += 1,
                b'}' => brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
            i += 1;
        }
    }

    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn patch_input_line(line: &str, replacements: &BTreeMap<&str, String>) -> Option<String> {
    let trimmed_start = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[trimmed_start..];
    let after_kw = rest.strip_prefix("input")?;
    let first_ws = after_kw.as_bytes().first().copied()?;
    if !matches!(first_ws, b' ' | b'\t') {
        return None;
    }

    let name_start_rel = after_kw.len() - after_kw.trim_start_matches([' ', '\t']).len();
    let name_rest = &after_kw[name_start_rel..];
    let name_len = name_rest.bytes().take_while(|&b| is_ident_byte(b)).count();
    if name_len == 0 {
        return None;
    }
    let name = &name_rest[..name_len];
    let replacement = replacements.get(name)?;

    // locate ':' then top-level '=' outside brackets/strings
    let after_name = &name_rest[name_len..];
    let colon_trimmed = after_name.trim_start_matches([' ', '\t']);
    if !colon_trimmed.starts_with(':') {
        return None;
    }
    let colon_offset = line.len() - colon_trimmed.len();
    let bytes = line.as_bytes();
    let mut eq_pos = None;
    let mut depth = 0usize;
    let mut i = colon_offset + 1;
    while i < bytes.len() {
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        match bytes[i] {
            b'(' | b'[' | b'<' => depth += 1,
            b')' | b']' | b'>' => depth = depth.saturating_sub(1),
            b'=' if depth == 0 && bytes.get(i + 1) != Some(&b'=') => {
                eq_pos = Some(i);
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let eq_pos = eq_pos?;

    let mut val_start = eq_pos + 1;
    while val_start < bytes.len() && matches!(bytes[val_start], b' ' | b'\t') {
        val_start += 1;
    }

    // default expression ends before top-level `in` keyword, `//` comment, `;`, or EOL
    let mut val_end = bytes.len();
    let mut expr_depth = 0usize;
    let mut in_str = false;
    let mut j = val_start;
    while j < bytes.len() {
        if in_str {
            if bytes[j] == b'\\' {
                j += 2;
                continue;
            }
            if bytes[j] == b'"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if bytes[j] == b'/' && bytes.get(j + 1) == Some(&b'/') {
            val_end = j;
            break;
        }
        match bytes[j] {
            b'"' => in_str = true,
            b'(' | b'[' | b'{' => expr_depth += 1,
            b')' | b']' | b'}' => expr_depth = expr_depth.saturating_sub(1),
            b';' if expr_depth == 0 => {
                val_end = j;
                break;
            }
            b'i' if expr_depth == 0
                && bytes.get(j + 1) == Some(&b'n')
                && j > val_start
                && !is_ident_byte(bytes[j - 1])
                && bytes.get(j + 2).is_none_or(|&next| !is_ident_byte(next)) =>
            {
                val_end = j;
                break;
            }
            _ => {}
        }
        j += 1;
    }

    while val_end > val_start && matches!(bytes[val_end - 1], b' ' | b'\t') {
        val_end -= 1;
    }
    if val_start >= val_end {
        return None;
    }

    let mut patched = String::with_capacity(line.len() + replacement.len());
    patched.push_str(&line[..val_start]);
    patched.push_str(replacement);
    patched.push_str(&line[val_end..]);
    Some(patched)
}

fn rebuild_model(request_bytes: &[u8], source_bytes: &[u8]) -> ModelReply {
    let request: RebuildRequest = match serde_json::from_slice(request_bytes) {
        Ok(req) => req,
        Err(error) => {
            let msg = format!("invalid rebuild request: {error}");
            return failed_reply(String::new(), msg.clone(), vec![msg]);
        }
    };
    if source_bytes.len() > Source::MOST_BYTES {
        let msg = format!(
            "model source exceeds maximum size of {} bytes",
            Source::MOST_BYTES
        );
        return failed_reply(String::new(), msg.clone(), vec![msg]);
    }
    let source_text = match std::str::from_utf8(source_bytes) {
        Ok(text) => text,
        Err(error) => {
            let msg = format!("model source is not valid UTF-8: {error}");
            return failed_reply(String::new(), msg.clone(), vec![msg]);
        }
    };

    let limits = request.limits.limits();
    let sizes: Vec<(String, String)> = request
        .overrides
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let source = Source::new(format!("{}.fcad", request.name), source_text);
    let job = Job {
        source: &source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits,
        read: &no_external_files,
    };

    let mut outcome = run(&job);
    let model_warnings: Vec<String> = outcome
        .checked
        .problems
        .iter()
        .filter(|p| !p.is_error())
        .map(|p| p.render(&source))
        .collect();

    let design = match outcome.take_result() {
        BuildOutcome::Design(design) => design,
        BuildOutcome::BrokenRules(_) | BuildOutcome::Refused(_) | BuildOutcome::Incomplete(_) => {
            let mut check_text = String::new();
            let mut errors = Vec::new();
            for problem in &outcome.checked.problems {
                let rendered = problem.render(&source);
                let _ = writeln!(check_text, "{rendered}");
                if problem.is_error() {
                    errors.push(rendered);
                }
            }
            if errors.is_empty() {
                errors.push("model build failed without a design".to_owned());
            }
            let _ = writeln!(check_text, "refused: {}", errors.len());
            return ModelReply::json(RebuildResponse {
                ok: false,
                patched_source: source_text.to_owned(),
                summary: RebuildSummary {
                    ok: false,
                    check_text,
                    part_count: 0,
                    triangle_count: 0,
                    bounds_mm: [0.0, 0.0, 0.0],
                    volume_mm3: 0.0,
                    warnings: model_warnings,
                    errors,
                    parts: Vec::new(),
                },
            });
        }
    };

    let patched_source = patch_source_defaults(source_text, design.inputs());
    let design = match design.with_name(&request.name) {
        Ok(named) => named,
        Err(fault) => {
            let msg = fault.to_string();
            return failed_reply(patched_source, msg.clone(), vec![msg]);
        }
    };

    let budget = Budget::new().time(limits.time).triangles(limits.triangles);
    let verify_result = budget.run(|| Ok(design.verify(&Exceptions::none())));
    let verified: Verified = match verify_result {
        Ok(Ok(verified)) => verified,
        Ok(Err(refused)) => {
            let (part_count, triangle_count, bounds_mm, volume_mm3, parts) =
                measure_design(&refused.design);
            let mut warnings = model_warnings;
            warnings.extend(
                refused
                    .report
                    .answers
                    .iter()
                    .filter(|a| a.is_warning && !a.verdict.is_open())
                    .map(ToString::to_string),
            );
            let errors: Vec<String> = refused
                .report
                .open()
                .map(|a| format!("{} {a}", a.verdict.as_str()))
                .collect();
            let check_text = render_check_text(
                &source,
                &outcome.checked.problems,
                &refused.design,
                &refused.report,
                false,
                warnings.len(),
            );
            return ModelReply::json(RebuildResponse {
                ok: false,
                patched_source,
                summary: RebuildSummary {
                    ok: false,
                    check_text,
                    part_count,
                    triangle_count,
                    bounds_mm,
                    volume_mm3,
                    warnings,
                    errors,
                    parts,
                },
            });
        }
        Err(fault) => {
            let msg = format!("verification exceeded browser budget: {fault}");
            return failed_reply(patched_source, msg.clone(), vec![msg]);
        }
    };

    let (part_count, triangle_count, bounds_mm, volume_mm3, parts) =
        measure_design(verified.design());
    let mut warnings = model_warnings;
    warnings.extend(
        verified
            .report()
            .answers
            .iter()
            .filter(|a| a.is_warning && !a.verdict.is_open())
            .map(ToString::to_string),
    );
    let mut errors = Vec::new();
    let mut viewer_html = Vec::new();
    let mut threemf = Vec::new();

    if request.include_viewer {
        match budget.run(|| verified.viewer()) {
            Ok(file) => viewer_html = file.bytes().to_vec(),
            Err(fault) => errors.push(format!("viewer build failed: {fault}")),
        }
    }
    if request.include_3mf {
        match budget.run(|| verified.project_3mf()) {
            Ok(file) => threemf = file.bytes().to_vec(),
            Err(fault) => errors.push(format!("3MF export failed: {fault}")),
        }
    }

    let ok = errors.is_empty();
    let check_text = render_check_text(
        &source,
        &outcome.checked.problems,
        verified.design(),
        verified.report(),
        ok,
        warnings.len(),
    );
    let mut reply = ModelReply::json(RebuildResponse {
        ok,
        patched_source,
        summary: RebuildSummary {
            ok,
            check_text,
            part_count,
            triangle_count,
            bounds_mm,
            volume_mm3,
            warnings,
            errors,
            parts,
        },
    });
    if ok {
        reply.viewer_html = viewer_html;
        reply.threemf = threemf;
    }
    reply
}

// only the four exported C-ABI symbol names need the unsafe attribute
#[allow(unsafe_code)]
mod abi {
    use super::{MAX_REQUEST_BYTES, ModelReply, inspect_model, rebuild_model};
    use std::cell::RefCell;
    use std::mem;
    use std::ptr;

    #[derive(Default)]
    struct State {
        request: Vec<u8>,
        reply: ModelReply,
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

    // borrowed until the next request, low 32 bits address and high 32 bits length
    #[unsafe(no_mangle)]
    extern "C" fn model_read_v1(index: u32) -> u64 {
        STATE.with_borrow(|state| {
            let bytes = match index {
                0 => &state.reply.json,
                1 => &state.reply.viewer_html,
                2 => &state.reply.threemf,
                _ => return 0,
            };
            ((bytes.len() as u64) << 32) | bytes.as_ptr() as u64
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL_BRACKET: &str = include_str!("../../../site/demos/wall-bracket/model.fcad");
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
}
