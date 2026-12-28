//! Check deposited tracks against features in printer coordinates

use std::fmt::{self, Write as _};
use std::marker::PhantomData;
use std::path::Path;

use feruscad::FaultCode;
use feruscad_files::gcode::{
    BoreSpec, CheckReport, ClearanceSpec, Coverage, FindingKind, InvalidSpec, Probe,
    SupportAccessCheck, Toolpath, ToolpathExpectations, ToolpathFinding, ToolpathOptions,
    Uncheckable, WallZoneSpec, ZRange, check, parse,
};
use feruscad_lang::diagnostic::Code;
use feruscad_lang::json::Json;
use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, MapAccess, Visitor};

use crate::args::ToolpathArgs;
use crate::{Answer, End, file, show};

/// Require named fields because Serde also accepts a positional array for a struct
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Named<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Named<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object with named fields")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(Named(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Expectations {
    bores: Vec<Object<Bore>>,
    walls: Vec<Object<Wall>>,
    clearances: Vec<Object<Clearance>>,
    support: bool,
    fallback_width_mm: f64,
}

impl Default for Expectations {
    fn default() -> Self {
        Self {
            bores: Vec::new(),
            walls: Vec::new(),
            clearances: Vec::new(),
            support: false,
            fallback_width_mm: 0.42,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bore {
    name: String,
    center_xy: [f64; 2],
    nominal_diameter_mm: f64,
    min_clear_diameter_mm: f64,
    z_range: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wall {
    name: String,
    probe: WallProbe,
    min_wall_lines: usize,
    z_range: [f64; 2],
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WallProbe {
    Point([f64; 2]),
    Segment([[f64; 2]; 2]),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clearance {
    name: String,
    object_a: String,
    object_b: String,
    min_gap_mm: f64,
    z_range: [f64; 2],
}

impl Expectations {
    fn checks(
        self,
        args: &ToolpathArgs,
    ) -> Result<(ToolpathOptions, ToolpathExpectations), Answer> {
        let support = (self.support || args.support).then_some(SupportAccessCheck);
        if support.is_none()
            && self.bores.is_empty()
            && self.walls.is_empty()
            && self.clearances.is_empty()
        {
            return Err(show::failure(
                Code::BadCommand,
                "no toolpath checks requested",
                "use --support or give at least one check in --expect FILE",
                args.json,
            ));
        }
        let width = args.fallback_width.unwrap_or(self.fallback_width_mm);
        let options = ToolpathOptions::new(width).map_err(|error| {
            show::failure(
                Code::BadCommand,
                &format!("fallback width {width} mm: {error}"),
                "set --fallback-width or fallback_width_mm to a value above 0 and at most 100 mm",
                args.json,
            )
        })?;
        let invalid = |name: &str, error: InvalidSpec| {
            show::failure(
                Code::BadCommand,
                &format!("--expect check {name:?}: {error}"),
                "check the dimensions in mm and give the lower Z limit first",
                args.json,
            )
        };
        let range = |name: &str, [low, high]: [f64; 2]| {
            ZRange::new(low, high).map_err(|e| invalid(name, e))
        };
        let mut checks = ToolpathExpectations {
            support,
            ..Default::default()
        };
        for Object(b) in self.bores {
            let z = range(&b.name, b.z_range)?;
            let bore = BoreSpec::new(
                &b.name,
                b.center_xy,
                b.nominal_diameter_mm,
                b.min_clear_diameter_mm,
                z,
            )
            .map_err(|e| invalid(&b.name, e))?;
            checks.bores.push(bore);
        }
        for Object(w) in self.walls {
            let probe = match w.probe {
                WallProbe::Point(p) => Probe::Point(p),
                WallProbe::Segment([a, b]) => Probe::Segment(a, b),
            };
            let z = range(&w.name, w.z_range)?;
            let wall = WallZoneSpec::new(&w.name, probe, z, w.min_wall_lines)
                .map_err(|e| invalid(&w.name, e))?;
            checks.walls.push(wall);
        }
        for Object(c) in self.clearances {
            let z = range(&c.name, c.z_range)?;
            let gap = ClearanceSpec::new(&c.name, &c.object_a, &c.object_b, c.min_gap_mm, z)
                .map_err(|e| invalid(&c.name, e))?;
            checks.clearances.push(gap);
        }
        Ok((options, checks))
    }
}

fn read(path: &Path, json: bool) -> Result<Vec<u8>, Answer> {
    file::read(path).map_err(|error| {
        show::failure(
            Code::MissingFile,
            &format!("{} cannot be read: {error}", path.display()),
            "give the path to a readable file of at most 64 MiB",
            json,
        )
    })
}

fn inputs(args: &ToolpathArgs) -> Result<(Toolpath, ToolpathExpectations), Answer> {
    let spec = if let Some(path) = &args.expect {
        let Object(spec) = serde_json::from_slice(&read(path, args.json)?).map_err(|error| {
            show::failure(
                Code::BadCommand,
                &format!("{}: {error}", path.display()),
                "use the JSON format in `feruscad guide toolpath-check.md#expectations`",
                args.json,
            )
        })?;
        spec
    } else {
        Expectations::default()
    };
    let (options, checks) = spec.checks(args)?;
    let bad_file = |message: String| {
        show::failure_of(
            FaultCode::BadFile.as_str(),
            &format!("{}: {message}", args.gcode.display()),
            "export plain UTF-8 G-code with slicer comments and G1, G2 or G3 extrusion moves",
            args.json,
        )
    };
    let bytes = read(&args.gcode, args.json)?;
    let source = std::str::from_utf8(&bytes).map_err(|e| bad_file(e.to_string()))?;
    let path = parse(source, options).map_err(|e| bad_file(e.to_string()))?;
    Ok((path, checks))
}

pub(crate) fn run(args: &ToolpathArgs) -> Answer {
    let (path, checks) = match inputs(args) {
        Ok(results) => results,
        Err(answer) => return answer,
    };
    let report = check(&path, &checks);
    let text = if args.json {
        json(path.coverage(), &report)
    } else {
        text(path.coverage(), &report)
    };
    Answer {
        text,
        end: if report.passed() {
            End::Done
        } else {
            End::Refused
        },
    }
}

fn finding(kind: FindingKind) -> (&'static str, Option<(usize, usize)>) {
    match kind {
        FindingKind::ClosedBore => ("closed_bore", None),
        FindingKind::ShrunkBore => ("shrunk_bore", None),
        FindingKind::MissingBoreWall => ("missing_bore_wall", None),
        FindingKind::MissingWall { required } => ("missing_wall", Some((0, required))),
        FindingKind::TooFewWallLines { measured, required } => {
            ("too_few_wall_lines", Some((measured, required)))
        }
        FindingKind::UnprintedHeight => ("unprinted_height", None),
        FindingKind::Fused => ("fused", None),
        FindingKind::NarrowGap => ("narrow_gap", None),
        FindingKind::TrappedSupport => ("trapped_support", None),
    }
}

fn explain(reason: &Uncheckable) -> (&'static str, String) {
    match reason {
        Uncheckable::NoExpectations => (
            "no_expectations",
            "request checks with --expect or --support".into(),
        ),
        Uncheckable::NoLayers(name) => (
            "no_layers",
            format!("{name}: no plastic in this Z range. Check the heights in printer coordinates"),
        ),
        Uncheckable::ObjectLabels {
            feature_name,
            layer_index,
        } => (
            "object_labels",
            format!(
                "{feature_name}, layer {layer_index}: enable object labels and use the full names of both objects printed at this height"
            ),
        ),
        Uncheckable::FeatureLabels {
            feature_name,
            layer_index,
        } => (
            "feature_labels",
            format!(
                "{feature_name}, layer {layer_index}: unknown feature. Keep the slicer's TYPE or FEATURE comments"
            ),
        ),
        Uncheckable::ExtrusionMode { line } => (
            "extrusion_mode",
            format!(
                "line {line}: uncertain extrusion. Set the firmware flavor in the slicer or specify M82 or M83 after a change of mode"
            ),
        ),
        Uncheckable::LayerHeight { layer_index } => (
            "layer_height",
            format!(
                "layer {layer_index}: unknown thickness above a gap. Keep the slicer's layer height comments"
            ),
        ),
        Uncheckable::SupportResolution => (
            "support_resolution",
            "some support is too small for the 0.2 mm grid. Inspect it in the slicer".into(),
        ),
        Uncheckable::GridLimit => (
            "grid_limit",
            "the support grid is too large. Slice fewer objects together".into(),
        ),
        Uncheckable::WorkLimit(name) => (
            "work_limit",
            format!("{name}: the check reached its work limit. Slice a simpler print"),
        ),
    }
}

fn text(c: &Coverage, report: &CheckReport) -> String {
    let verdict = if report.passed() { "PASS" } else { "FAIL" };
    let mut out = format!(
        "{verdict}  layers: {}, segments: {}, findings: {}, uncheckable: {}\n",
        c.total_layers,
        c.total_segments,
        report.findings().len(),
        report.uncheckable().len()
    );
    for (present, label) in [
        (c.layer_markers, "layer markers"),
        (c.feature_comments, "TYPE or FEATURE comments"),
        (c.object_labels, "object labels"),
    ] {
        if !present {
            let _ = writeln!(out, "  missing {label}");
        }
    }
    for (count, label) in [
        (c.unknown_features, "segments with unknown features"),
        (c.unlabeled_segments, "segments without object labels"),
        (c.fallback_widths, "segments with fallback width"),
        (c.inferred_heights, "segments with inferred height"),
        (c.custom_segments, "start or end segments"),
        (c.ignored_commands, "ignored commands"),
    ] {
        if count > 0 {
            let _ = writeln!(out, "  {label}: {count}");
        }
    }
    if let Some(line) = c.uncertain_extrusion {
        let _ = writeln!(out, "  first uncertain extrusion at line {line}");
    }
    for hit in report.findings() {
        let (kind, lines) = finding(hit.kind);
        let [x, y] = hit.location_xy;
        let _ = write!(
            out,
            "{kind} for {}, layer {}, Z {} mm, XY [{x}, {y}] mm: measured {} mm, required {} mm",
            hit.feature_name, hit.layer_index, hit.z_mm, hit.measured_mm, hit.required_mm
        );
        if let Some((measured, required)) = lines {
            let _ = write!(out, " ({measured} of {required} wall lines)");
        }
        out.push('\n');
    }
    for reason in report.uncheckable() {
        let (kind, message) = explain(reason);
        let _ = writeln!(out, "uncheckable {kind}: {message}");
    }
    out
}

fn json(c: &Coverage, report: &CheckReport) -> String {
    let coverage = Json::Object(vec![
        ("total_layers", c.total_layers.into()),
        ("total_segments", c.total_segments.into()),
        ("object_labels", Json::Bool(c.object_labels)),
        ("feature_comments", Json::Bool(c.feature_comments)),
        ("layer_markers", Json::Bool(c.layer_markers)),
        ("unknown_features", c.unknown_features.into()),
        ("unlabeled_segments", c.unlabeled_segments.into()),
        ("fallback_widths", c.fallback_widths.into()),
        ("inferred_heights", c.inferred_heights.into()),
        ("custom_segments", c.custom_segments.into()),
        ("ignored_commands", c.ignored_commands.into()),
        (
            "uncertain_extrusion",
            c.uncertain_extrusion.map_or(Json::Null, Json::from),
        ),
    ]);
    show::line(vec![
        ("ok", Json::Bool(report.passed())),
        ("passed", Json::Bool(report.passed())),
        ("coverage", coverage),
        (
            "findings",
            Json::List(report.findings().iter().map(finding_json).collect()),
        ),
        (
            "uncheckable",
            Json::List(report.uncheckable().iter().map(reason_json).collect()),
        ),
    ])
}

fn finding_json(hit: &ToolpathFinding) -> Json {
    let (kind, lines) = finding(hit.kind);
    let mut fields = vec![
        ("kind", kind.into()),
        ("feature_name", hit.feature_name.as_str().into()),
        ("layer_index", hit.layer_index.into()),
        ("z_mm", Json::Number(hit.z_mm)),
        (
            "location_xy",
            Json::List(hit.location_xy.map(Json::Number).into()),
        ),
        ("measured_mm", Json::Number(hit.measured_mm)),
        ("required_mm", Json::Number(hit.required_mm)),
    ];
    if let Some((measured, required)) = lines {
        fields.push(("measured_lines", measured.into()));
        fields.push(("required_lines", required.into()));
    }
    Json::Object(fields)
}

fn reason_json(reason: &Uncheckable) -> Json {
    let (kind, message) = explain(reason);
    let mut fields = vec![("kind", kind.into()), ("message", message.into())];
    match reason {
        Uncheckable::NoLayers(name) | Uncheckable::WorkLimit(name) => {
            fields.push(("feature_name", name.as_str().into()));
        }
        Uncheckable::ObjectLabels {
            feature_name,
            layer_index,
        }
        | Uncheckable::FeatureLabels {
            feature_name,
            layer_index,
        } => {
            fields.push(("feature_name", feature_name.as_str().into()));
            fields.push(("layer_index", (*layer_index).into()));
        }
        Uncheckable::ExtrusionMode { line } => fields.push(("line", (*line).into())),
        Uncheckable::LayerHeight { layer_index } => {
            fields.push(("layer_index", (*layer_index).into()))
        }
        Uncheckable::NoExpectations | Uncheckable::SupportResolution | Uncheckable::GridLimit => {}
    }
    Json::Object(fields)
}
