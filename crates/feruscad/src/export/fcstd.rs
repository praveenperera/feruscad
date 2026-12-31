//! The design as a FreeCAD document, with the sketches and features that made its parts

use feruscad_files::{
    self as files, FcstdBody, FcstdBodyReport, FcstdForm, FcstdModel, FcstdPaint, FcstdPart,
    FcstdWriteError,
};
use feruscad_kernel::Placement;

use crate::fault::{Fault, FaultCode, Result};
use crate::filament::{Color, Filament};
use crate::import::{name_of, refused_by_cad};
use crate::name::Name;
use crate::part::Body;
use crate::piece::AssemblyPiece;
use crate::solid::Solid;
use crate::verify::Verified;

/// A finished FreeCAD document, and what a person can change in it
///
/// A step that FreeCAD can repeat is a feature with its sizes: a pad, a pocket, a revolution, a
/// ready-made shape or a Boolean of them. Any other step, such as a loft, comes as its finished
/// surface. [`bodies`](Self::bodies) says which is which, and why
#[derive(Clone, Debug)]
pub struct WrittenFcstd(files::FcstdFile);

impl From<files::FcstdFile> for WrittenFcstd {
    fn from(file: files::FcstdFile) -> Self {
        Self(file)
    }
}

impl WrittenFcstd {
    /// The contents, for a file that ends in `.FCStd`
    pub fn bytes(&self) -> &[u8] {
        &self.0.bytes
    }

    /// The same as [`bytes`](Self::bytes), without a copy
    pub fn into_bytes(self) -> Vec<u8> {
        self.0.bytes
    }

    /// Native joints, placement expressions, saved transforms and omitted relationships
    pub fn assembly(&self) -> &files::FcstdAssemblyReport {
        &self.0.assembly
    }

    /// What became of each body, in the order of the file
    pub fn bodies(&self) -> &[FcstdBodyReport] {
        &self.0.bodies
    }

    /// How many bodies have this form
    pub fn body_count(&self, form: FcstdForm) -> usize {
        self.0.bodies.iter().filter(|b| b.form() == form).count()
    }

    /// How many features and ready-made shapes there are with sizes to change
    pub fn feature_count(&self) -> usize {
        self.0.bodies.iter().map(|b| b.features).sum()
    }

    /// How many finished surfaces there are, which have no sizes to change
    pub fn surface_count(&self) -> usize {
        self.0.bodies.iter().map(|b| b.fixed.len()).sum()
    }
}

/// The look of a body, or of all of it in one color for a part that nobody prints
fn paint_of(body: &Body, look: Option<Color>) -> FcstdPaint {
    match (look.or(body.filament().map(Filament::color)), look) {
        (None, _) => FcstdPaint::Plain,
        (Some(color), None) if body.has_painted_faces() => FcstdPaint::Faces { main: color.into() },
        (Some(color), _) => FcstdPaint::Whole(color.into()),
    }
}

impl WrittenFcstd {
    /// Writes numeric features and fixed surfaces for the given bodies
    pub fn write(model: &FcstdModel) -> Result<Self> {
        let file = format!("FreeCAD document {}", model.name);
        files::write_fcstd(model)
            .map(WrittenFcstd)
            .map_err(|e| match e {
                FcstdWriteError::Surface { body, source } => {
                    refused_by_cad(&format!("{file}, body {body}"), source)
                }
                FcstdWriteError::Empty => {
                    Fault::new(FaultCode::File, file, e.to_string()).hint("add at least one part")
                }
                FcstdWriteError::Archive(e) => Fault::new(FaultCode::File, file, e.to_string()),
            })
    }
}

impl Verified {
    /// The finished object as a FreeCAD document: every part where it goes, with its name, its color
    /// and the steps that made it
    ///
    /// FreeCAD builds the parts from these steps when it opens the file, so a person can change the
    /// size of a hole there. Parts that nobody prints are there too, each in its own color. A split
    /// part comes as its pieces and loose pins, which are finished surfaces. Refused while a part is
    /// missing that somebody made an exception for
    pub fn fcstd(&self) -> Result<WrittenFcstd> {
        WrittenFcstd::write(&self.fcstd_model(None)?)
    }

    /// Nominal bodies, labels and paint for a FreeCAD document
    ///
    /// With a part name, includes only its pieces and pins in definition coordinates
    /// Without one, keeps every piece at its assembly placement
    pub fn fcstd_model(&self, selected: Option<&Name>) -> Result<FcstdModel<'_>> {
        self.set.check_whole()?;
        let mut parts = Vec::new();
        for entry in self.set.assembly() {
            let piece = entry.piece();
            if selected.is_some_and(|name| name != piece.item.part()) {
                continue;
            }
            let look = match entry {
                AssemblyPiece::Printed(_) => None,
                AssemblyPiece::Reference(one) => Some(one.color),
            };
            let bodies = piece.nominal.iter().map(|body| {
                Ok(FcstdBody {
                    name: name_of(body.name().as_str())?,
                    solid: &body.solid().0,
                    history: body.solid().history(),
                    paint: paint_of(body, look),
                })
            });
            let place = match selected {
                Some(_) => Placement::STILL,
                None => Placement::new(piece.options.place.0).map_err(|e| {
                    let subject = format!("place of {}", piece.name);
                    Fault::new(FaultCode::BadPlace, subject, e.to_string())
                })?,
            };
            parts.push(FcstdPart {
                name: name_of(piece.name.as_str())?,
                place,
                bodies: bodies.collect::<Result<_>>()?,
            });
        }
        if let Some(name) = selected
            && parts.is_empty()
        {
            return Err(Fault::new(
                FaultCode::BadName,
                "FreeCAD document",
                format!("no part named {name}"),
            ));
        }
        Ok(FcstdModel {
            name: name_of(self.design().name().as_str())?,
            parts,
        })
    }
}

/// One solid as a FreeCAD document, with the steps that made it. [`Verified::fcstd`] has all parts of
/// a design
///
/// ```
/// use feruscad::{FcstdForm, Point3, Solid, mm, write_fcstd};
///
/// # fn main() -> feruscad::Result<()> {
/// let plate = Solid::block(mm(30.0), mm(20.0), mm(4.0), Point3::ORIGIN)?;
/// let hole = Solid::cylinder(mm(3.0), mm(10.0), Point3::new(mm(0.0), mm(0.0), mm(-5.0)))?;
/// let file = write_fcstd("plate", &plate.cut(&hole)?)?;
/// // a box, a cylinder and the cut between them
/// assert_eq!((file.feature_count(), file.surface_count()), (3, 0));
/// assert_eq!(file.bodies()[0].form(), FcstdForm::Parametric);
/// # Ok(())
/// # }
/// ```
pub fn write_fcstd(name: &str, solid: &Solid) -> Result<WrittenFcstd> {
    let name = name_of(name)?;
    let body = FcstdBody {
        name: name.clone(),
        solid: &solid.0,
        history: solid.history(),
        paint: FcstdPaint::Plain,
    };
    let part = FcstdPart {
        name: name.clone(),
        place: Placement::STILL,
        bodies: vec![body],
    };
    WrittenFcstd::write(&FcstdModel {
        name,
        parts: vec![part],
    })
}
