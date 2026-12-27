//! Slicer comments and modal motion in the XY plane

use std::borrow::Cow;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, TAU};

use feruscad_kernel::trig::{atan2, sin_cos};
use thiserror::Error;

use super::extruder::{Extruder, Extrusion, Flavor};
use super::geometry::{add, length, scale, sub};
use super::{BeadSegment, Coverage, FeatureKind, Layer, ObjectId, Toolpath, heights};
use crate::{MOST_BYTES, text::number};

const MOST_SEGMENTS: usize = 5_000_000;
/// What a file can have at least, and for each of its lines. An arc of a few bytes otherwise gives any number of chords
const LEAST_SEGMENTS: usize = 100_000;
const SEGMENTS_PER_LINE: usize = 200;
/// How far a bead can be from the span of its layer in mm
const LAYER_SLACK: f64 = 0.05;
/// The thickness of a layer that does not tell it, only to see which beads belong to it
const THICK_LAYER: f64 = 0.5;
/// Thinner than any bead, such as the zero of a degenerate one
const LEAST_HEIGHT: f64 = 0.01;
const MOST_HEIGHT: f64 = 10.0;
const CHORD_MM: f64 = 0.02;

/// Width to use when the slicer supplies no absolute width
#[derive(Debug, Clone, Copy)]
pub struct ToolpathOptions {
    fallback: f64,
}

impl ToolpathOptions {
    /// Set a positive fallback width in millimeters
    pub fn new(width_mm: f64) -> Result<Self, ParseError> {
        if valid_width(width_mm) {
            Ok(Self { fallback: width_mm })
        } else {
            Err(ParseError::InvalidWidth)
        }
    }
}

/// A file that cannot be reconstructed
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ParseError {
    /// Invalid caller setting
    #[error("expected a positive line width up to 100 mm")]
    InvalidWidth,
    /// Input exceeds the file reader budget
    #[error("G-code exceeds {MOST_BYTES} bytes")]
    TooLong,
    /// Specific source line and reason
    #[error("line {line}: {reason}")]
    Line {
        /// One-based input line
        line: usize,
        /// Reason the command could not be used
        reason: &'static str,
    },
    /// No evidence for any check
    #[error("no extruded XY motion")]
    NoExtrusions,
}

type Read<T> = Result<T, &'static str>;

fn valid_width(w: f64) -> bool {
    w > 0.0 && w <= 100.0
}

fn value(text: &str) -> Read<f64> {
    number(text.trim().as_bytes())
        .filter(|n| n.abs() <= 1e9)
        .ok_or("invalid number")
}

/// The text of a line that is only a comment. Slicers put what they tell there, and people write anything behind a command
fn comment(line: &str) -> Option<&str> {
    Some(line.trim_start().strip_prefix(';')?.trim())
}

/// The command of a line without `;` and `(...)` comments
fn command(line: &str) -> Cow<'_, str> {
    let end = line.find([';', '(']).unwrap_or(line.len());
    if !line[end..].starts_with('(') {
        return line[..end].into();
    }
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find([';', '(']) {
        out.push_str(&rest[..at]);
        rest = match rest[at..].split_once(')') {
            Some((inside, after)) if inside.starts_with('(') => after,
            _ => "",
        };
    }
    (out + rest).into()
}

fn is_layer_marker(comment: &str) -> bool {
    ["layer_change", "change_layer"]
        .iter()
        .any(|own| comment.eq_ignore_ascii_case(own))
        || comment.split_once(':').is_some_and(|(tag, number)| {
            tag.eq_ignore_ascii_case("layer") && number.trim().parse::<i64>().is_ok()
        })
}

/// What the profile and the whole file tell before the first move is read
#[derive(Default)]
struct Settings {
    general: Option<f64>,
    outer: Option<f64>,
    inner: Option<f64>,
    // the printer adds this to every height, and the layers of the slicer do not have it
    z_offset: f64,
    has_layer_markers: bool,
    flavor: Option<Flavor>,
    lines: usize,
}

impl Settings {
    // slicers can put profile settings after the last move
    fn read(source: &str) -> Result<Self, ParseError> {
        let mut out = Self::default();
        for (i, line) in source.lines().enumerate() {
            out.lines += 1;
            if let Some(comment) = comment(line) {
                out.has_layer_markers |= is_layer_marker(comment);
                out.setting(comment).map_err(|reason| ParseError::Line {
                    line: i + 1,
                    reason,
                })?;
            }
        }
        Ok(out)
    }

    fn setting(&mut self, comment: &str) -> Read<()> {
        let Some((key, raw)) = comment.split_once('=') else {
            return Ok(());
        };
        let slot = match key.trim().to_ascii_lowercase().as_str() {
            "line_width" | "extrusion_width" => &mut self.general,
            "outer_wall_line_width"
            | "external_perimeter_extrusion_width"
            | "external perimeters extrusion width" => &mut self.outer,
            "inner_wall_line_width"
            | "perimeter_extrusion_width"
            | "perimeters extrusion width" => &mut self.inner,
            "gcode_flavor" => {
                let flavor = Flavor::read(raw);
                // two different names tell nothing
                self.flavor = Some(match self.flavor {
                    Some(own) if own != flavor => Flavor::Ambiguous,
                    _ => flavor,
                });
                return Ok(());
            }
            "z_offset" => {
                self.z_offset = value(raw).unwrap_or(self.z_offset);
                return Ok(());
            }
            _ => return Ok(()),
        };
        let raw = raw.trim();
        // a percentage, a list or a word is no width of its own
        let Ok(width) = value(raw.strip_suffix("mm").unwrap_or(raw)) else {
            return Ok(());
        };
        if width != 0.0 && !valid_width(width) {
            return Err("invalid configured width");
        }
        if width > 0.0 {
            *slot = Some(width);
        }
        Ok(())
    }

    fn for_kind(&self, kind: FeatureKind) -> Option<f64> {
        match kind {
            FeatureKind::OuterWall => self.outer,
            FeatureKind::InnerWall => self.inner,
            _ => None,
        }
        .or(self.general)
    }

    fn most_segments(&self) -> usize {
        (LEAST_SEGMENTS + self.lines.saturating_mul(SEGMENTS_PER_LINE)).min(MOST_SEGMENTS)
    }
}

impl FeatureKind {
    fn read(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "outer wall" | "external perimeter" | "overhang wall" | "overhang perimeter" => {
                Self::OuterWall
            }
            "inner wall" | "perimeter" | "internal perimeter" => Self::InnerWall,
            "internal solid infill" | "solid infill" | "gap fill" | "gap infill" => {
                Self::SolidInfill
            }
            "sparse infill" | "internal infill" | "infill" => Self::SparseInfill,
            "top surface"
            | "bottom surface"
            | "top solid infill"
            | "bottom solid infill"
            | "ironing" => Self::Surface,
            "bridge" | "bridge infill" | "internal bridge" | "internal bridge infill" => {
                Self::Bridge
            }
            "support"
            | "support material"
            | "support transition"
            | "support material transition" => Self::Support,
            "support interface" | "support material interface" => Self::SupportInterface,
            "skirt" | "brim" | "skirt/brim" | "prime tower" | "wipe tower" => Self::Auxiliary,
            "custom" => Self::Custom,
            _ => Self::Unknown,
        }
    }
}

/// The layer that the slicer announced last
#[derive(Default)]
struct Mark {
    top: Option<f64>,
    position: Option<usize>,
}

/// A number behind G or M, with the part behind the dot
#[derive(Clone, Copy)]
struct Code {
    number: u32,
    sub: Option<u32>,
}

impl Code {
    /// Nothing for a word that only starts with the letter, such as a macro of Klipper
    fn read(rest: &str) -> Read<Option<(Self, &str)>> {
        let digits =
            |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if rest.starts_with(|c: char| c == '_' || c.is_alphabetic()) {
            return Ok(None);
        }
        let read = |text: &str| text.parse::<u32>().map_err(|_| "invalid command");
        let (number, args) = rest.split_at(digits(rest));
        let number = read(number)?;
        let Some(after) = args.strip_prefix('.') else {
            return Ok(Some((Self { number, sub: None }, args)));
        };
        let (sub, args) = after.split_at(digits(after));
        let sub = Some(read(sub)?);
        Ok(Some((Self { number, sub }, args)))
    }
}

struct Machine<'a> {
    settings: &'a Settings,
    fallback: f64,
    path: Toolpath,
    ids: HashMap<String, ObjectId>,
    /// Straight segments so far, with those of start G-code
    segments: usize,
    xyz: [f64; 3],
    offset: [f64; 3],
    relative: bool,
    extruder: Extruder,
    /// First uncertain move of custom G-code that could still be of the end G-code
    uncertain_custom: Option<usize>,
    mark: Option<Mark>,
    z_hint: Option<f64>,
    feature: FeatureKind,
    over_air: bool,
    object: Option<ObjectId>,
    width: Option<f64>,
    height: Option<f64>,
}

impl<'a> Machine<'a> {
    fn new(settings: &'a Settings, fallback: f64) -> Self {
        Self {
            settings,
            fallback,
            path: Toolpath {
                layers: Vec::new(),
                objects: Vec::new(),
                coverage: Coverage {
                    layer_markers: settings.has_layer_markers,
                    ..Coverage::default()
                },
                wall_width: settings
                    .for_kind(FeatureKind::OuterWall)
                    .unwrap_or(fallback),
            },
            ids: HashMap::new(),
            segments: 0,
            xyz: [0.0; 3],
            offset: [0.0; 3],
            relative: false,
            extruder: Extruder::new(settings.flavor.unwrap_or_default()),
            uncertain_custom: None,
            mark: None,
            z_hint: None,
            feature: FeatureKind::default(),
            over_air: false,
            object: None,
            width: None,
            height: None,
        }
    }

    fn comment(&mut self, text: &str) -> Read<()> {
        if is_layer_marker(text) {
            self.mark = Some(Mark::default());
            self.height = None;
            return Ok(());
        }
        let lower = text.to_ascii_lowercase();
        if lower.starts_with("printing object ") {
            let label = text["printing object ".len()..].trim();
            if label.len() > 1024 {
                return Err("object name too long");
            }
            self.object = Some(self.object_id(label)?);
            self.path.coverage.object_labels = true;
        } else if lower.starts_with("stop printing object") {
            self.object = None;
        } else if let Some((tag, raw)) = lower.split_once(':') {
            let tag = tag.trim();
            if matches!(tag, "type" | "feature") {
                self.path.coverage.feature_comments = true;
                self.feature = FeatureKind::read(raw);
                // slicers give these the thickness of a round line in the air
                self.over_air = self.feature == FeatureKind::Bridge || raw.contains("overhang");
                return Ok(());
            }
            // a comment that only looks like one of these tells nothing
            let Ok(number) = value(raw) else {
                return Ok(());
            };
            match tag {
                "z" | "z_height" => {
                    self.z_hint = Some(number);
                    if let Some(mark) = &mut self.mark
                        && mark.position.is_none()
                    {
                        mark.top = Some(number);
                    }
                }
                "height" | "layer_height" => {
                    self.height = (LEAST_HEIGHT..=MOST_HEIGHT)
                        .contains(&number)
                        .then_some(number);
                }
                "width" | "line_width" => {
                    if number != 0.0 && !valid_width(number) {
                        return Err("invalid bead width");
                    }
                    self.width = (number > 0.0).then_some(number);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn object_id(&mut self, label: &str) -> Read<ObjectId> {
        if let Some(&id) = self.ids.get(label) {
            return Ok(id);
        }
        let id = u32::try_from(self.path.objects.len()).map_err(|_| "too many objects")?;
        let id = ObjectId(id);
        self.path.objects.push(label.to_owned());
        self.ids.insert(label.to_owned(), id);
        Ok(id)
    }

    fn command(&mut self, line: &str, line_number: usize) -> Read<()> {
        let line = line.split('*').next().unwrap_or("").trim();
        let line = match line.strip_prefix(['N', 'n']) {
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start(),
            _ => line,
        };
        let Some(kind) = line.as_bytes().first() else {
            return Ok(());
        };
        let kind = kind.to_ascii_uppercase();
        let code = if matches!(kind, b'G' | b'M') {
            Code::read(&line[1..])?
        } else {
            None
        };
        let Some((Code { number, sub }, args)) = code else {
            self.path.coverage.ignored_commands += 1;
            return Ok(());
        };
        match (kind, number, sub) {
            (b'G', 0..=3, None) => self.motion(number, Words::read(args)?, line_number)?,
            (b'G', 0..=3 | 5, _) => return Err("unsupported motion command"),
            (b'G', 92, None) => {
                let words = Words::read(args)?;
                for (i, axis) in words.xyz.iter().enumerate() {
                    if let Some(position) = axis {
                        self.offset[i] = self.xyz[i] - position;
                    }
                }
                if let Some(e) = words.e {
                    self.extruder.reset(e);
                }
            }
            // both take the offsets of G92 away
            (b'G', 92, Some(1 | 2)) => {
                self.offset = [0.0; 3];
                if let Some(e) = Words::read(args)?.e {
                    self.extruder.reset(e);
                }
            }
            (b'G', 92, _) => return Err("unsupported coordinate offset"),
            (b'G', 90 | 91, None) => {
                self.relative = number == 91;
                self.extruder.set_motion(self.relative);
            }
            (b'G', 17 | 21, _) | (b'G', 91, Some(1)) => {}
            (b'G', 18..=20 | 90 | 91, _) => {
                return Err("expected XY arcs, relative centers and millimeters");
            }
            (b'M', 82 | 83, None) => self.extruder.set_extrusion(number == 83),
            _ => self.path.coverage.ignored_commands += 1,
        }
        Ok(())
    }

    fn motion(&mut self, code: u32, words: Words, line_number: usize) -> Read<()> {
        let start = [self.xyz[0], self.xyz[1]];
        for (i, axis) in words.xyz.iter().enumerate() {
            if let Some(position) = axis {
                self.xyz[i] = position
                    + if self.relative {
                        self.xyz[i]
                    } else {
                        self.offset[i]
                    };
                if self.xyz[i].abs() > 1e9 {
                    return Err("position out of range");
                }
            }
        }
        if words.xyz[2].is_some() {
            self.z_hint = None;
        }
        let Some(e) = words.e else { return Ok(()) };
        let extrusion = self.extruder.advance(e);
        let end = [self.xyz[0], self.xyz[1]];
        if code == 0 || (code == 1 && start == end) {
            return Ok(());
        }
        match extrusion {
            Extrusion::Nothing => return Ok(()),
            Extrusion::Uncertain => {
                self.note_uncertain(line_number);
                return Ok(());
            }
            Extrusion::Deposits => {}
        }
        if let Some(z) = self.z_hint.take() {
            self.xyz[2] = z + self.settings.z_offset;
        }
        let layer = (!self.is_before_print()).then(|| self.layer());
        if self.feature != FeatureKind::Custom {
            // the print goes on, so the custom G-code before was no end G-code
            let first = &mut self.path.coverage.uncertain_extrusion;
            let both = [*first, self.uncertain_custom.take()];
            *first = both.into_iter().flatten().min();
        }
        let width = self.width.or_else(|| self.settings.for_kind(self.feature));
        let most = self.settings.most_segments();
        let mut from = start;
        let deposit = |to| {
            if self.segments == most {
                return Err("too many deposited segments");
            }
            self.segments += 1;
            if let Some(layer) = layer {
                self.path.layers[layer].segments.push(BeadSegment {
                    start: from,
                    end: to,
                    width_mm: width.unwrap_or(self.fallback),
                    height_mm: self.height.unwrap_or(0.0),
                    feature: self.feature,
                    object: self.object,
                    over_air: self.over_air,
                    fallback_width: width.is_none(),
                });
            }
            from = to;
            Ok(())
        };
        if code == 1 {
            let mut deposit = deposit;
            deposit(end)
        } else {
            words.arc(start, end, code == 2, deposit)
        }
    }

    /// Keeps the first place where the print could have plastic that no check sees
    fn note_uncertain(&mut self, line_number: usize) {
        if self.is_before_print() {
            return;
        }
        let first = if self.feature == FeatureKind::Custom {
            &mut self.uncertain_custom
        } else {
            &mut self.path.coverage.uncertain_extrusion
        };
        first.get_or_insert(line_number);
    }

    /// Whether plastic is of the start G-code, such as a purge line
    fn is_before_print(&self) -> bool {
        match self.feature {
            FeatureKind::Custom => self.path.layers.is_empty(),
            FeatureKind::Unknown => self.settings.has_layer_markers && self.mark.is_none(),
            _ => false,
        }
    }

    /// The position of the layer for plastic at the current height
    fn layer(&mut self) -> usize {
        let layers = &mut self.path.layers;
        let add = |layers: &mut Vec<Layer>, z_mm| {
            layers.push(Layer {
                layer_index: layers.len() + 1,
                z_mm,
                segments: Vec::new(),
            });
            layers.len() - 1
        };
        let z = self.xyz[2] - self.settings.z_offset;
        // a scarf seam or a spiral climbs through its layer, which stays one
        if let Some(mark) = &mut self.mark {
            let thick = self.height.unwrap_or(THICK_LAYER) + LAYER_SLACK;
            match (mark.top, mark.position) {
                (Some(top), position) if top - thick <= z && z <= top + LAYER_SLACK => {
                    let position = position.unwrap_or_else(|| add(layers, top));
                    mark.position = Some(position);
                    return position;
                }
                (None, None) => {
                    let position = add(layers, z);
                    mark.position = Some(position);
                    return position;
                }
                (None, Some(position)) if (z - layers[position].z_mm).abs() <= thick => {
                    let layer = &mut layers[position];
                    layer.z_mm = layer.z_mm.max(z);
                    return position;
                }
                _ => {}
            }
        }
        match layers.last() {
            Some(last) if (last.z_mm - z).abs() <= 1e-7 => layers.len() - 1,
            _ => add(layers, z),
        }
    }

    fn finish(self) -> Result<Toolpath, ParseError> {
        let Self {
            mut path, segments, ..
        } = self;
        // plastic behind the last bead of the print is of the end G-code
        while let Some(layer) = path.layers.last_mut() {
            let printed = layer
                .segments
                .iter()
                .rposition(|b| b.feature != FeatureKind::Custom);
            layer.segments.truncate(printed.map_or(0, |i| i + 1));
            if printed.is_some() {
                break;
            }
            path.layers.pop();
        }
        if path.layers.is_empty() {
            return Err(match path.coverage.uncertain_extrusion {
                Some(line) => ParseError::Line {
                    line,
                    reason: "only the firmware tells whether E is relative here",
                },
                None => ParseError::NoExtrusions,
            });
        }
        heights::settle(&mut path);
        let coverage = &mut path.coverage;
        coverage.total_layers = path.layers.len();
        for bead in path.layers.iter().flat_map(|l| &l.segments) {
            coverage.total_segments += 1;
            coverage.unknown_features += usize::from(bead.feature == FeatureKind::Unknown);
            coverage.unlabeled_segments += usize::from(bead.object.is_none());
            coverage.fallback_widths += usize::from(bead.fallback_width);
        }
        coverage.custom_segments = segments - coverage.total_segments;
        Ok(path)
    }
}

#[derive(Default)]
struct Words {
    xyz: [Option<f64>; 3],
    e: Option<f64>,
    i: Option<f64>,
    j: Option<f64>,
    r: Option<f64>,
}

impl Words {
    fn read(mut args: &str) -> Read<Self> {
        let mut words = Self::default();
        while let Some((&key, _)) = args.trim_start().as_bytes().split_first() {
            if !key.is_ascii_alphabetic() {
                return Err("expected a motion word");
            }
            let text = args.trim_start()[1..].trim_start();
            args = text
                .trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'));
            let text = &text[..text.len() - args.len()];
            // a template can leave the speed out, and firmware then keeps the last one
            if text.is_empty() && matches!(key, b'F' | b'f') {
                continue;
            }
            let n = value(text)?;
            let slot = match key.to_ascii_uppercase() {
                b'X' => &mut words.xyz[0],
                b'Y' => &mut words.xyz[1],
                b'Z' => &mut words.xyz[2],
                b'E' => &mut words.e,
                b'I' => &mut words.i,
                b'J' => &mut words.j,
                b'R' => &mut words.r,
                b'F' | b'S' | b'H' => continue,
                b'P' if n == 1.0 => continue,
                _ => return Err("unsupported motion word"),
            };
            if slot.replace(n).is_some() {
                return Err("duplicate motion word");
            }
        }
        Ok(words)
    }

    fn arc(
        self,
        start: [f64; 2],
        end: [f64; 2],
        clockwise: bool,
        mut deposit: impl FnMut([f64; 2]) -> Read<()>,
    ) -> Read<()> {
        let direction = if clockwise { -1.0 } else { 1.0 };
        let center = match (self.r, self.i, self.j) {
            (Some(r), None, None) => {
                let [x, y] = sub(end, start);
                let chord = length([x, y]);
                let height_sq = r * r - chord * chord * 0.25;
                if chord == 0.0 || height_sq < -1e-10 {
                    return Err("impossible radius arc");
                }
                let side = direction * r.signum() * height_sq.max(0.0).sqrt() / chord;
                add(scale(add(start, end), 0.5), scale([-y, x], side))
            }
            (None, i, j) if i.is_some() || j.is_some() => {
                add(start, [i.unwrap_or(0.0), j.unwrap_or(0.0)])
            }
            _ => return Err("arc needs either I/J or R"),
        };
        let [x, y] = sub(start, center);
        let [u, v] = sub(end, center);
        let radius = length([x, y]);
        // reserve part of the chord budget for rounded slicer endpoints
        let tolerance = CHORD_MM - (radius - length([u, v])).abs();
        if radius == 0.0 || tolerance <= 0.0 {
            return Err("arc endpoints disagree with center");
        }
        let angle = atan2(y, x);
        let sweep = if start == end {
            TAU
        } else {
            (direction * (atan2(v, u) - angle)).rem_euclid(TAU)
        };
        // sagitta <= radius * step² / 8
        let step = (8.0 * tolerance / radius).sqrt().min(FRAC_PI_2);
        let count = (sweep / step).ceil() as usize;
        for k in 1..count {
            let (s, c) = sin_cos(angle + direction * sweep * (k as f64 / count as f64));
            deposit(add(center, scale([c, s], radius)))?;
        }
        deposit(end)
    }
}

/// Read millimeter G-code, preserving physical coordinates across register resets
pub fn parse(source: &str, options: ToolpathOptions) -> Result<Toolpath, ParseError> {
    if source.len() > MOST_BYTES {
        return Err(ParseError::TooLong);
    }
    let source = source.trim_start_matches('\u{feff}');
    let settings = Settings::read(source)?;
    let mut machine = Machine::new(&settings, options.fallback);
    for (i, line) in source.lines().enumerate() {
        let read = match comment(line) {
            Some(comment) => machine.comment(comment),
            None => machine.command(&command(line), i + 1),
        };
        read.map_err(|reason| ParseError::Line {
            line: i + 1,
            reason,
        })?;
    }
    machine.finish()
}
