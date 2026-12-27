//! Drawings in DXF files

mod entities;
mod entity;
mod join;
mod spline;
mod write;

use feruscad_kernel::{Chain, Drawing, FillRule, Loop, Path, REACH, ShapeErrorKind::OutOfReach};

use crate::error::{ImportError, ImportErrorKind};
use crate::outline::{check_curves, drawing_of};
use crate::skipped::Skipped;
use crate::text::{check_length, name, without_mark};
use crate::unit::{FileUnit, Scale};

use entities::{Entities, Entity};
use entity::Kind;
use join::{Piece, join};

pub use write::write_dxf;

/// Ends of different entities closer than this belong together, in mm. Programs round what they
/// write
const JOIN: f64 = 0.001;

/// What to read from a DXF file
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DxfOptions {
    /// Only this layer, or all of them
    pub layer: Option<String>,
    /// The unit of the numbers, whatever the file says. Without it, the file decides, and a file
    /// that names no unit is in millimeters, which [`Dxf::scale`] says
    pub unit: Option<FileUnit>,
    /// Join only within a layer. By default an outline can span layers
    pub keep_layers: bool,
}

/// The outlines of a DXF file, in millimeters
#[derive(Clone, Debug, PartialEq)]
pub struct Dxf {
    /// In the order of their first entities in the file
    pub outlines: Vec<DxfOutline>,
    /// Kinds of entities that were left out, such as `TEXT` and `INSERT`, with their number
    pub skipped: Vec<(String, usize)>,
    /// How long one unit of the file is, and whether the file says so
    pub scale: Scale,
    /// Number of endpoint pairs joined within 0.001 mm
    pub joined: usize,
    /// Entities omitted for having no length at the reader's tolerance
    pub degenerate: usize,
    /// Display properties outside the outline model
    pub presentation: DxfPresentation,
}

/// Counts of display settings on entities and in the layer table
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DxfPresentation {
    /// Explicit indexed and true color settings
    pub colors: usize,
    /// Line patterns other than the default for the record
    pub linetypes: usize,
    /// Line weights other than the default for the record
    pub lineweights: usize,
    /// Layers switched off by a negative color number
    pub off: usize,
    /// Layers frozen by the layer flags
    pub frozen: usize,
    /// Display attributes whose values could not be read
    pub unreadable: usize,
}

/// Curves of a DXF file that hang together
#[derive(Clone, Debug, PartialEq)]
pub struct DxfOutline {
    /// The layer of its first curve
    pub layer: String,
    /// The height of the plane that it lies in
    pub height: f64,
    /// Its curves, seen from above
    pub chain: Chain,
}

impl DxfOutline {
    /// Whether joining outlines would discard this entity as a dot
    pub fn below_join_tolerance(&self) -> bool {
        matches!(&self.chain, Chain::Open(path) if is_dot(path))
    }
}

impl Dxf {
    /// The drawing plane if all outlines agree within the DXF joining tolerance
    pub fn plane_height(&self) -> Option<f64> {
        let first = self.outlines.first()?.height;
        let (low, high) = self.outlines.iter().fold((first, first), |(low, high), o| {
            (low.min(o.height), high.max(o.height))
        });
        (high - low <= JOIN).then_some(first)
    }

    /// Every outline and its holes, whatever their layer and height
    ///
    /// Fails with `OpenOutline` when the ends of a chain are apart
    pub fn drawing(&self) -> Result<Drawing, ImportError> {
        let loops = self.outlines.iter().map(|o| match &o.chain {
            Chain::Closed(l) => Ok(l.clone()),
            Chain::Open(_) => Err(ImportErrorKind::OpenOutline),
        });
        let loops: Vec<Loop> = loops.collect::<Result<_, _>>()?;
        Ok(drawing_of(&loops, FillRule::EvenOdd)?)
    }
}

/// Reads the outlines of a text DXF file: LINE, CIRCLE, ARC, ELLIPSE, LWPOLYLINE, POLYLINE and
/// SPLINE
///
/// Curves whose ends meet become one chain, whatever their order and direction. Set
/// [`DxfOptions::keep_layers`] to keep chains on separate layers apart. Where more than two
/// ends meet, the chains stop. An entity that leaves the horizontal plane is refused. Blocks, texts,
/// hatches and other kinds are counted in [`Dxf::skipped`]. Fails when nothing is left
pub fn read_dxf(data: &[u8], options: &DxfOptions) -> Result<Dxf, ImportError> {
    decode(data, options, Reading::Outlines)
}

/// Read individual DXF entities before joining their endpoints
///
/// Keeps short paths that [`read_dxf`] would omit so an output check can measure
/// the strokes actually written. Paths collapsed by the kernel are still counted
/// in [`Dxf::degenerate`]
pub fn read_dxf_entities(data: &[u8], options: &DxfOptions) -> Result<Dxf, ImportError> {
    decode(data, options, Reading::Entities)
}

#[derive(Clone, Copy)]
enum Reading {
    Outlines,
    Entities,
}

fn decode(data: &[u8], options: &DxfOptions, reading: Reading) -> Result<Dxf, ImportError> {
    check_length(data)?;
    if data.starts_with(b"AutoCAD Binary DXF") {
        return Err(ImportErrorKind::Unsupported.on_line(1));
    }
    let file = Entities::read(without_mark(data))?;
    let scale = match options.unit {
        Some(unit) => unit.into(),
        None => file.scale()?,
    };
    let mut skipped = Skipped::default();
    let mut presentation = file.presentation;
    // with the number of the first entity of each, to give them back in the order of the file
    let mut outlines: Vec<(usize, DxfOutline)> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut count = 0;
    let mut degenerate = 0;
    let mut entities = file.iter().enumerate().peekable();
    while let Some((order, e)) = entities.next() {
        let kind = Kind::of(e.kind);
        let mut points: Vec<Entity<'_>> = Vec::new();
        if kind == Kind::Polyline {
            while let Some((_, p)) = entities.next_if(|(_, p)| p.kind == b"VERTEX") {
                points.push(p);
            }
            if entities.next_if(|(_, p)| p.kind == b"SEQEND").is_none() {
                return Err(e.fault(ImportErrorKind::Truncated));
            }
        }
        let layer = e
            .group(8)
            .map_or_else(|| "0".into(), |g| spelled_out(&name(g.value)));
        if options.layer.as_ref().is_some_and(|l| *l != layer) {
            continue;
        }
        for &group in e.groups {
            presentation.entity_group(group);
        }
        // group 67 marks what belongs to a sheet of paper and not to the model, and 60 what is not
        // visible
        let is_away = e.count(67)? == Some(1) || presentation.hidden(e);
        let drawn = if is_away {
            None
        } else {
            kind.draw(e, &points, scale.millimeters)?
        };
        let Some((pen, height)) = drawn else {
            skipped.add(&name(e.kind), 1);
            continue;
        };
        // the points are checked as they are drawn, but the height is not one of them
        if height.is_nan() || height.abs() > REACH {
            return Err(e.fault(ImportErrorKind::Shape(OutOfReach.into())));
        }
        count += pen.curve_count();
        check_curves(count).map_err(|kind| e.fault(kind))?;
        let Some(chain) = pen.finish(false).map_err(|s| e.fault(s.into()))? else {
            degenerate += 1;
            continue;
        };
        match (reading, chain) {
            // the ends of a dot would join each other
            (Reading::Outlines, Chain::Open(path)) if is_dot(&path) => degenerate += 1,
            (Reading::Outlines, Chain::Open(path)) => pieces.push(Piece {
                order,
                layer,
                height,
                path,
            }),
            (_, chain) => outlines.push((
                order,
                DxfOutline {
                    layer,
                    height,
                    chain,
                },
            )),
        }
    }
    let chains = join(&pieces, options.keep_layers)?;
    // a closed chain also joins its last endpoint to its first
    let joined = pieces.len()
        - chains
            .iter()
            .filter(|(_, o)| matches!(o.chain, Chain::Open(_)))
            .count();
    outlines.extend(chains);
    if outlines.is_empty() {
        return Err(ImportErrorKind::Empty.into());
    }
    outlines.sort_by_key(|&(order, _)| order);
    Ok(Dxf {
        outlines: outlines.into_iter().map(|(_, o)| o).collect(),
        skipped: skipped.into_counts(),
        scale,
        joined,
        degenerate,
        presentation,
    })
}

/// The name of a layer with its real letters. A file before the year 2007 has the ones outside of its
/// own character set as `\U+` and four hexadecimal digits
fn spelled_out(name: &str) -> String {
    let mut parts = name.split("\\U+");
    let mut out = String::from(parts.next().unwrap_or_default());
    for part in parts {
        // a line break or another control character is no letter of a name
        let letter = part
            .get(..4)
            .filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
            .and_then(char::from_u32)
            .filter(|letter| !letter.is_control());
        match letter {
            Some(letter) => {
                out.push(letter);
                out.push_str(&part[4..]);
            }
            None => {
                out.push_str("\\U+");
                out.push_str(part);
            }
        }
    }
    out
}

/// Whether everything of a path is so close together that its ends could not be told apart. A thin
/// arc may be long and still end where it starts
fn is_dot(p: &Path) -> bool {
    let first = p.curves().first().map(|c| c.from_point());
    first.is_none_or(|first| {
        let quarters = [0.25, 0.5, 0.75, 1.0];
        p.curves()
            .iter()
            .all(|c| quarters.iter().all(|&t| (c.at(t) - first).len() <= JOIN))
    })
}
