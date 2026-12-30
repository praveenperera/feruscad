//! FreeCAD documents that a person can go on working with
//!
//! A STEP file has the finished faces of a part. A FreeCAD document from here has what made them:
//! sketches with their rules and sizes, and the features on top of each other. FreeCAD builds the
//! solids itself when it reads the file, so a change of one size changes the part. A step without a
//! description that FreeCAD shares comes as the finished surface, and the report says so

pub(crate) mod authored;
mod brep;
mod document;
mod edges;
mod joint;
mod object;
mod plan;
mod read;
mod relationships;
mod ride;
mod shape;
mod tools;

use std::io::{Cursor, Write};
use std::sync::Arc;

use feruscad_kernel::{Color, Placement, Solid};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipWriter};

use self::document::Documents;
use self::object::Id;
use self::plan::Planner;
use crate::history::sketch::Sketched;
use crate::history::{FixedReason, History};
use crate::{PartName, StepWriteError};
pub use joint::FcstdJointType;
pub use read::{
    FcstdCache, FcstdObject, FcstdRead, FcstdReadError, FcstdShapeError, read_fcstd,
    read_fcstd_within,
};
pub use relationships::{
    FcstdAssemblyReport, FcstdRelationship, FcstdRelationshipKind, FcstdRelationshipSource,
    FcstdUnsupportedRelationship,
};

/// The parts of a FreeCAD document
#[derive(Clone, Debug)]
pub struct FcstdModel<'a> {
    /// The name of the document. Several parts are in a group with this name
    pub name: PartName,
    /// The parts, in the order in which FreeCAD lists them
    pub parts: Vec<FcstdPart<'a>>,
}

/// One part at its place, with one or more bodies
#[derive(Clone, Debug)]
pub struct FcstdPart<'a> {
    /// The name that FreeCAD shows
    pub name: PartName,
    /// Where it goes
    pub place: Placement,
    /// What it is made of
    pub bodies: Vec<FcstdBody<'a>>,
}

/// A solid with the steps that made it
#[derive(Clone, Debug)]
pub struct FcstdBody<'a> {
    /// The name that FreeCAD shows
    pub name: PartName,
    /// The finished solid, for what the steps cannot say
    pub solid: &'a Arc<Solid>,
    /// How it was made
    pub history: &'a History,
    /// What it looks like
    pub paint: FcstdPaint,
}

/// The colors of a body. FreeCAD builds the faces of a feature itself, so all of them look alike
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FcstdPaint {
    /// FreeCAD uses its own color
    #[default]
    Plain,
    /// All of it has one color
    Whole(Color),
    /// Faces have colors of their own, and only the one of the body itself can be in the file
    Faces {
        /// The color of the body itself
        main: Color,
    },
}

impl FcstdPaint {
    fn main(self) -> Option<Color> {
        match self {
            Self::Plain => None,
            Self::Whole(color) | Self::Faces { main: color } => Some(color),
        }
    }
}

/// How much of a body a person can change by its sizes
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FcstdForm {
    /// Every step is a feature or a ready-made shape
    Parametric,
    /// Some steps are, and work on finished surfaces
    Mixed,
    /// The body is one finished surface
    Fixed,
}

/// What became of a body in a FreeCAD document
#[derive(Clone, Debug, PartialEq)]
pub struct FcstdBodyReport {
    /// The name of its part
    pub part: PartName,
    /// Its own name
    pub body: PartName,
    /// How large it is in mm³. The solid that FreeCAD builds has round faces where this one has flat
    /// facets, so it is a little larger or smaller
    pub volume: f64,
    /// Pads, pockets, ready-made shapes, Booleans and all else that FreeCAD builds from sizes
    pub features: usize,
    /// The sketches behind them
    pub sketches: usize,
    /// Rules between the elements of all sketches, with their sizes
    pub constraints: usize,
    /// Those among the rules that were read out of the drawing, such as that two circles are equally
    /// wide. In the file their names start with `inferred_`, for a person to delete those that only
    /// look like it
    pub inferred_constraints: usize,
    /// Pockets that go through all of the part because their tool came out on the other side, and
    /// not because somebody said so
    pub inferred_through_pockets: usize,
    /// Sketches where something can still move, as no rule holds it
    pub loose_sketches: usize,
    /// Why each finished surface in it has no description
    pub fixed: Vec<FixedReason>,
    /// Analytic curved and spline faces in the fixed shapes
    pub curved_faces: usize,
    /// Planes in the fixed shapes, including facets of unrecovered patches
    pub planar_faces: usize,
    /// Whether faces had other colors than the body, which the file does not have
    pub lost_colors: bool,
}

impl FcstdBodyReport {
    /// How much of the body a person can change by its sizes
    pub fn form(&self) -> FcstdForm {
        match (self.fixed.is_empty(), self.features) {
            (true, _) => FcstdForm::Parametric,
            (false, 0) => FcstdForm::Fixed,
            (false, _) => FcstdForm::Mixed,
        }
    }
}

/// A finished FreeCAD document, and what is in it
#[derive(Clone, Debug)]
pub struct FcstdFile {
    /// The contents, for a file that ends in `.FCStd`
    pub bytes: Vec<u8>,
    /// Every body, in the order of the file
    pub bodies: Vec<FcstdBodyReport>,
    /// What holds the parts at their places
    pub assembly: FcstdAssemblyReport,
}

/// A part in the document, with the object of each of its bodies
struct Grouped {
    group: Id,
    roots: Vec<Id>,
}

impl Grouped {
    /// Its body, if it has just one
    fn single_root(&self) -> Option<Id> {
        match self.roots.as_slice() {
            [only] => Some(*only),
            _ => None,
        }
    }
}

/// Why a model cannot be written as a FreeCAD document
#[derive(Debug, Error)]
pub enum FcstdWriteError {
    /// No part to write, or one without a body
    #[error("there is no part to write")]
    Empty,
    /// A finished surface that no CAD program could read
    #[error("{body}: {source}")]
    Surface {
        /// The body that it belongs to
        body: PartName,
        /// What is wrong with it
        source: StepWriteError,
    },
    /// The archive cannot take the files
    #[error(transparent)]
    Archive(#[from] zip::result::ZipError),
}

/// Parts as a FreeCAD document, with sketches, features and Booleans instead of finished faces
///
/// FreeCAD 1.0 and later build the solids when they open the file, so there it asks for a recompute.
/// The same model always gives the same bytes. Fails with `Empty` without any body, and with
/// `Surface` for a finished surface with a wall that is too thin for a CAD program
pub fn write_fcstd(model: &FcstdModel) -> Result<FcstdFile, FcstdWriteError> {
    let mut planner = Planner::default();
    let assembled = assemble(model, &mut planner, |planner, _, own| {
        planner
            .body(own)
            .map_err(|source| FcstdWriteError::Surface {
                body: own.name.clone(),
                source,
            })
    })?;
    assembled.enclose(model, &mut planner);
    Ok(FcstdFile {
        bytes: archive(&model.name, &planner)?,
        bodies: assembled.bodies,
        assembly: FcstdAssemblyReport {
            fixed_placements: model.parts.iter().map(|own| own.name.clone()).collect(),
            ..FcstdAssemblyReport::default()
        },
    })
}

/// The parts of a document before anything encloses them
struct Assembled {
    parts: Vec<Grouped>,
    bodies: Vec<FcstdBodyReport>,
}

impl Assembled {
    /// Puts several parts into one group with the name of the document
    fn enclose(&self, model: &FcstdModel, planner: &mut Planner) {
        if self.parts.len() > 1 {
            let groups = self.parts.iter().map(|own| own.group).collect();
            planner.group(model.name.to_string(), Placement::STILL, groups);
        }
    }
}

// both writers use the same assembly tree, paint and counts from the emitted objects
fn assemble<E: From<FcstdWriteError>>(
    model: &FcstdModel,
    planner: &mut Planner,
    mut body: impl FnMut(&mut Planner, &FcstdPart, &FcstdBody) -> Result<plan::Planned, E>,
) -> Result<Assembled, E> {
    let mut reports = Vec::new();
    let mut groups = Vec::new();
    for part in &model.parts {
        if part.bodies.is_empty() {
            return Err(FcstdWriteError::Empty.into());
        }
        let mut children = Vec::with_capacity(part.bodies.len());
        let mut roots = Vec::with_capacity(part.bodies.len());
        for own in &part.bodies {
            let first = planner.objects.len();
            let planned = body(planner, part, own)?;
            children.extend(planned.members);
            roots.push(planned.root);
            let sketches = || planner.objects.sketches_from(first);
            let (curved_faces, planar_faces) = planner
                .objects
                .from(first)
                .filter_map(|id| match &planner.objects.get(id).kind {
                    object::Kind::Fixed(s) => Some(s),
                    _ => None,
                })
                .fold((0, 0), |(c, p), s| {
                    (c + s.curved, p + s.face_count - s.curved)
                });
            reports.push(FcstdBodyReport {
                part: part.name.clone(),
                body: own.name.clone(),
                volume: own.solid.volume(),
                features: planner.objects.features_from(first),
                sketches: sketches().count(),
                constraints: sketches().map(|own| own.rules.len()).sum(),
                inferred_constraints: sketches().map(Sketched::inferred_rules).sum(),
                inferred_through_pockets: planner.objects.inferred_pockets_from(first),
                loose_sketches: sketches().filter(|own| own.freedom > 0).count(),
                fixed: planned.fixed,
                curved_faces,
                planar_faces,
                lost_colors: matches!(own.paint, FcstdPaint::Faces { .. }),
            });
        }
        groups.push(Grouped {
            group: planner.group(part.name.to_string(), part.place, children),
            roots,
        });
    }
    if groups.is_empty() {
        return Err(FcstdWriteError::Empty.into());
    }
    Ok(Assembled {
        parts: groups,
        bodies: reports,
    })
}

fn archive(name: &PartName, planner: &Planner) -> Result<Vec<u8>, FcstdWriteError> {
    let Documents {
        document,
        gui,
        files,
    } = Documents::of(name, &planner.objects);
    let first = [("Document.xml", document.as_bytes())];
    let files = files.iter().map(|(name, own)| (name.as_str(), &own[..]));
    let last = [("GuiDocument.xml", gui.as_bytes())];
    let entries = first.into_iter().chain(files).chain(last);
    Ok(zipped(entries)?)
}

/// An archive without times and with one system named as its writer, whichever wrote it, so that
/// the same entries give the same bytes
fn zipped<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> zip::result::ZipResult<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .system(System::Unix);
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        archive.start_file(name, options)?;
        archive.write_all(bytes)?;
    }
    Ok(archive.finish()?.into_inner())
}

#[cfg(test)]
mod tests;
