//! Slicer comments and modal motion in the XY plane

use std::collections::HashMap;

use thiserror::Error;

use super::extruder::{Extrusion, StatedFlavor};
use super::nozzle::{Move, Nozzle, Read, Step, comment, value};
use super::{BeadSegment, Coverage, FeatureKind, Layer, ObjectId, Toolpath, heights};
use crate::MOST_BYTES;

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

fn valid_width(w: f64) -> bool {
    w > 0.0 && w <= 100.0
}

fn is_layer_marker(comment: &str) -> bool {
    ["layer_change", "change_layer"]
        .iter()
        .any(|own| comment.eq_ignore_ascii_case(own))
        || comment.split_once(':').is_some_and(|(tag, number)| {
            tag.eq_ignore_ascii_case("layer") && number.trim().parse::<i64>().is_ok()
        })
}

/// Which object a comment ends
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop<'a> {
    /// The one with this label
    Named(&'a str),
    /// One that the slicer only numbers
    ///
    /// Bambu Studio has no other stop, and it comes before the next start. OrcaSlicer adds it to the names, and only
    /// writes it on the first move of the next object
    Numbered,
    /// Whatever is printing
    Any,
}

impl<'a> Stop<'a> {
    fn read(comment: &'a str) -> Option<Self> {
        const STOP: &str = "stop printing object";
        let (words, rest) = comment.split_at_checked(STOP.len())?;
        if !words.eq_ignore_ascii_case(STOP) {
            return None;
        }
        Some(if rest.trim().is_empty() {
            Self::Any
        } else if rest.starts_with(char::is_whitespace) {
            Self::Named(rest.trim())
        } else if rest.to_ascii_lowercase().starts_with(", unique label id:") {
            Self::Numbered
        } else {
            Self::Any
        })
    }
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
    /// Names alone then tell where each object ends
    has_named_stops: bool,
    flavor: StatedFlavor,
    lines: usize,
}

impl Settings {
    // slicers can put profile settings after the last move
    fn read(source: &str) -> Result<Self, ParseError> {
        let mut out = Self::default();
        for (i, line) in source.lines().enumerate() {
            out.lines += 1;
            out.flavor.line(line);
            if let Some(comment) = comment(line) {
                out.has_layer_markers |= is_layer_marker(comment);
                out.has_named_stops |= matches!(Stop::read(comment), Some(Stop::Named(_)));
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

struct Machine<'a> {
    settings: &'a Settings,
    fallback: f64,
    path: Toolpath,
    ids: HashMap<String, ObjectId>,
    /// Straight segments so far, with those of start G-code
    segments: usize,
    nozzle: Nozzle,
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
            nozzle: Nozzle::new(settings.flavor.flavor()),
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
        } else if let Some(stop) = Stop::read(text) {
            if self.is_ended_by(stop) {
                self.object = None;
            }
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

    fn is_ended_by(&self, stop: Stop<'_>) -> bool {
        match stop {
            Stop::Named(label) => self
                .object
                .is_some_and(|own| self.path.object_name(own) == label),
            Stop::Numbered => !self.settings.has_named_stops,
            Stop::Any => true,
        }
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
        match self.nozzle.step(line)? {
            Step::Unknown => self.path.coverage.ignored_commands += 1,
            Step::Nothing => {}
            Step::Move(own) => self.motion(own, line_number)?,
        }
        Ok(())
    }

    fn motion(&mut self, own: Move, line_number: usize) -> Read<()> {
        let Move {
            code,
            start,
            end,
            words,
            extrusion,
        } = own;
        if words.xyz[2].is_some() {
            self.z_hint = None;
        }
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
            self.nozzle.xyz[2] = z + self.settings.z_offset;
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
        let z = self.nozzle.xyz[2] - self.settings.z_offset;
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
            None => machine.command(line, i + 1),
        };
        read.map_err(|reason| ParseError::Line {
            line: i + 1,
            reason,
        })?;
    }
    machine.finish()
}
