//! Deterministic IGES 5.3 closed solids in millimeters

mod geometry;
mod records;
mod topology;

use feruscad_kernel::{
    Color, FaceNumber, Painted, Placement, ShapeError, Solid, Table, TrimmedBody, V3,
};
use std::collections::HashMap;
use thiserror::Error;

use crate::{FacetReason, PartName, StepWriteError, step::recover};
use records::File;

/// Why a solid could not be represented as a closed IGES B-rep
#[derive(Debug, Error)]
pub enum IgesWriteError {
    /// There are no placed bodies
    #[error("there is no solid to write")]
    Empty,
    /// Surface or wall recovery failed
    #[error(transparent)]
    Recovery(#[from] StepWriteError),
    /// A placed copy exceeded the kernel coordinate range
    #[error(transparent)]
    Placement(#[from] ShapeError),
    /// A mesh without a recorded surface cannot establish exact geometry
    #[error("the solid contains faces of unknown geometry")]
    UnknownSurface,
    /// Patches that would need planar facets, with one reason per patch
    #[error("one or more patches require facets: {0:?}")]
    Facets(Vec<FacetReason>),
    /// An unsupported trim or degenerate geometric element
    #[error("the boundary cannot be represented as a closed IGES shell")]
    Boundary,
    /// A directory or parameter record number would overflow its field
    #[error("the file exceeds the IGES record limit")]
    TooLarge,
}

/// A part name that needed printable ASCII
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgesNameChange {
    /// Name supplied by the caller
    pub original: PartName,
    /// Name in the full name property
    pub written: String,
}

/// What the file contains, counting every placed copy
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IgesReport {
    /// Manifold solids
    pub solids: usize,
    /// All faces, including the walls of enclosed voids
    pub faces: usize,
    /// Planes, cylinders, cones, spheres and tori
    pub analytic: usize,
    /// B-spline surfaces, including rational ones
    pub splines: usize,
    /// Faces substituted by facets, always zero on success
    pub faceted: usize,
    /// Largest reported spline fit error in millimeters
    pub max_fit_error: f64,
    /// Full names that changed, in occurrence order
    pub names: Vec<IgesNameChange>,
}

impl IgesReport {
    /// Information that cannot be inferred from a successful export
    pub const SCOPE: &'static str = "IGES carries boundary geometry, colors and names only. It omits feature history, equations, mates and verification status.";
}

/// A complete ASCII file and its export report
#[derive(Clone, Debug)]
pub struct IgesFile {
    text: String,
    /// Counts and changes for this file
    pub report: IgesReport,
}

impl IgesFile {
    /// Contents of the .igs file
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Takes the file contents without copying
    pub fn into_text(self) -> String {
        self.text
    }
}

/// Named occurrences of solids and painted parts
#[derive(Default, Debug)]
pub struct IgesAssembly<'a> {
    parts: Vec<(PartName, Part<'a>, Placement)>,
}

#[derive(Debug)]
enum Part<'a> {
    Plain(&'a Solid),
    Colored(&'a Painted),
}

impl<'a> IgesAssembly<'a> {
    /// Starts with no occurrences
    pub fn new() -> Self {
        Self::default()
    }
    /// Adds a solid at its modeled position
    pub fn part(&mut self, name: PartName, solid: &'a Solid) -> &mut Self {
        self.parts
            .push((name, Part::Plain(solid), Placement::STILL));
        self
    }
    /// Adds a painted part at its modeled position
    pub fn colored(&mut self, name: PartName, shape: &'a Painted) -> &mut Self {
        self.place(name, shape, Placement::STILL)
    }
    /// Places one named copy of a painted part, which may be shared among copies
    pub fn place(&mut self, name: PartName, shape: &'a Painted, place: Placement) -> &mut Self {
        self.parts.push((name, Part::Colored(shape), place));
        self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) x: V3,
    pub(crate) z: V3,
}

pub(crate) struct Body {
    pub(crate) shape: TrimmedBody,
    pub(crate) colors: Table<FaceNumber, Option<Color>>,
    pub(crate) shells: Vec<Vec<FaceNumber>>,
    pub(crate) frames: HashMap<FaceNumber, Frame>,
    pub(crate) fit: f64,
}

/// Writes the entire assembly or returns an error without a partial file
pub fn write_iges(assembly: &IgesAssembly<'_>) -> Result<IgesFile, IgesWriteError> {
    let mut file = File::default();
    let mut report = IgesReport::default();
    for (name, part, place) in &assembly.parts {
        let plain;
        let paint = match part {
            Part::Plain(solid) => {
                plain = solid.painted();
                &plain
            }
            Part::Colored(paint) => *paint,
        };
        let moved;
        let paint = if *place == Placement::STILL {
            paint
        } else {
            // some readers ignore the transformation field on a manifold solid
            moved = paint.moved(place.map())?;
            &moved
        };
        let original = name.to_string();
        let label: String = original
            .chars()
            .map(|c| if c.is_ascii() { c } else { '_' })
            .collect();
        if !original.is_ascii() {
            report.names.push(IgesNameChange {
                original: name.clone(),
                written: label.clone(),
            });
        }
        let bounds = paint.solid().bounds();
        file.extent = file.extent.max(bounds.low.len() + bounds.high.len());
        for mut body in recover::bodies(paint)? {
            file.body(&mut body, &label, &mut report)?;
        }
    }
    if report.solids == 0 {
        return Err(IgesWriteError::Empty);
    }
    Ok(IgesFile {
        text: file.finish()?,
        report,
    })
}
