//! Nominal model geometry in a Core 3MF package

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{self, BufWriter, Cursor, Write};

use feruscad_kernel::{Affine, Color, Id, Limit, Painted, limit_now};
use quick_xml::escape::escape;
use thiserror::Error;
use zip::{
    CompressionMethod, DateTime, System, ZipWriter, result::ZipError, write::SimpleFileOptions,
};

use super::{LONGEST_NAME, model::MOST_PLACED};
use crate::{MOST_BYTES, MOST_TRIANGLES, unit::check_place};

const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/></Types>"#;
const RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="model" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/></Relationships>"#;

/// One named solid in millimeters and every placement of its mesh
pub struct ThreeMfObject<'a> {
    /// Label of the shared definition
    pub name: &'a str,
    /// Nominal geometry with optional face colors
    pub shape: &'a Painted,
    /// Images of the axes and origin for each copy
    pub places: &'a [Affine],
}

/// Why the model cannot be written
#[derive(Debug, Error)]
pub enum ThreeMfWriteError {
    /// A model or object without placements
    #[error("3MF requires at least one placement per object")]
    Empty,
    /// A label the reader cannot preserve
    #[error("invalid 3MF object name")]
    Name,
    /// A singular or out-of-range transform
    #[error("invalid 3MF placement")]
    Placement,
    /// The model exceeds the reader's size limits
    #[error("3MF exceeds the file, object or triangle limit")]
    TooLarge,
    /// The caller stopped the operation
    #[error(transparent)]
    Budget(#[from] Limit),
    /// Package error
    #[error(transparent)]
    Archive(#[from] ZipError),
    /// Compression error
    #[error(transparent)]
    Write(#[from] io::Error),
}

/// Fits a label to a 3MF object name without splitting UTF-8 characters
pub fn threemf_name(label: &str) -> Cow<'_, str> {
    let text = label.trim();
    let text = text[..text.floor_char_boundary(LONGEST_NAME)].trim_end();
    let invalid = |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}');
    if text.contains(invalid) {
        Cow::Owned(text.replace(invalid, "_"))
    } else {
        Cow::Borrowed(text)
    }
}

const LIGHT_GRAY: Color = Color {
    red: 200,
    green: 200,
    blue: 200,
};

/// Writes Core 3MF in build order with one mesh per definition and no printer settings
pub fn write_threemf(objects: &[ThreeMfObject<'_>]) -> Result<Vec<u8>, ThreeMfWriteError> {
    use ThreeMfWriteError::{Empty, Name, Placement, TooLarge};
    if objects.is_empty() {
        return Err(Empty);
    }
    let mut copies = MOST_PLACED;
    let mut remaining = MOST_TRIANGLES;
    let mut palette = HashMap::new();
    let mut colors = Vec::new();
    let mut defaults = Vec::with_capacity(objects.len());
    let mut index = |color| {
        *palette.entry(color).or_insert_with(|| {
            colors.push(color);
            colors.len() - 1
        })
    };
    for object in objects {
        limit_now().map_or(Ok(()), Err)?;
        if object.places.is_empty() {
            return Err(Empty);
        }
        let name = object.name;
        if threemf_name(name) != name {
            return Err(Name);
        }
        copies = copies.checked_sub(object.places.len()).ok_or(TooLarge)?;
        let solid = object.shape.solid();
        remaining = remaining
            .checked_sub(solid.triangle_count().saturating_mul(object.places.len()))
            .ok_or(TooLarge)?;
        for &place in object.places {
            if check_place(place).is_err()
                || solid
                    .points()
                    .iter()
                    .any(|&p| !place.point(p).is_in_reach())
            {
                return Err(Placement);
            }
        }
        // Core requires a default property on every object with painted triangles
        let paint = object.shape.triangle_colors();
        let mut first = None;
        for &color in paint.iter().flatten() {
            first.get_or_insert(index(color));
        }
        defaults.push(match first {
            Some(_) if paint.iter().any(Option::is_none) => Some(index(LIGHT_GRAY)),
            other => other,
        });
    }

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .system(System::Unix);
    for (path, text) in [("[Content_Types].xml", TYPES), ("_rels/.rels", RELS)] {
        zip.start_file(path, options)?;
        zip.write_all(text.as_bytes())?;
    }
    zip.start_file("3D/3dmodel.model", options)?;
    let mut xml = BufWriter::new(&mut zip);
    writeln!(
        xml,
        r#"<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02"><resources>"#
    )?;
    if !colors.is_empty() {
        writeln!(xml, r#"<basematerials id="1">"#)?;
        for color in colors {
            writeln!(xml, r#"<base name="{color}" displaycolor="{color}"/>"#)?;
        }
        writeln!(xml, "</basematerials>")?;
    }
    for (index, object) in objects.iter().enumerate() {
        mesh(&mut xml, index + 2, object, &palette, defaults[index])?;
    }
    writeln!(xml, "</resources><build>")?;
    for (index, object) in objects.iter().enumerate() {
        for place in object.places {
            write!(xml, "<item objectid=\"{}\" transform=\"", index + 2)?;
            for (i, v) in place.columns().iter().enumerate() {
                if i != 0 {
                    write!(xml, " ")?;
                }
                write!(xml, "{} {} {}", v.x, v.y, v.z)?;
            }
            writeln!(xml, "\"/>")?;
        }
    }
    writeln!(xml, "</build></model>")?;
    xml.flush()?;
    drop(xml);
    let bytes = zip.finish()?.into_inner();
    if bytes.len() > MOST_BYTES {
        return Err(TooLarge);
    }
    Ok(bytes)
}

fn mesh(
    xml: &mut impl Write,
    id: usize,
    object: &ThreeMfObject<'_>,
    palette: &HashMap<Color, usize>,
    default: Option<usize>,
) -> Result<(), ThreeMfWriteError> {
    let name = escape(object.name);
    let shape = object.shape;
    let solid = shape.solid();
    write!(xml, r#"<object id="{id}" name="{name}" type="model""#)?;
    if let Some(row) = default {
        write!(xml, r#" pid="1" pindex="{row}""#)?;
    }
    writeln!(xml, "><mesh><vertices>")?;
    for p in solid.points().iter() {
        writeln!(xml, r#"<vertex x="{}" y="{}" z="{}"/>"#, p.x, p.y, p.z)?;
    }
    writeln!(xml, "</vertices><triangles>")?;
    let colors = shape.triangle_colors();
    for t in solid.triangles() {
        if t.row().is_multiple_of(4096) {
            limit_now().map_or(Ok(()), Err)?;
        }
        let [a, b, c] = t.sides().map(|h| solid.corners()[h].row());
        write!(xml, r#"<triangle v1="{a}" v2="{b}" v3="{c}""#)?;
        if let Some(color) = colors[t] {
            write!(xml, r#" pid="1" p1="{}""#, palette[&color])?;
        }
        writeln!(xml, "/>")?;
    }
    writeln!(xml, "</triangles></mesh></object>")?;
    Ok(())
}
