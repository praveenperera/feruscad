//! Deterministic IGES 5.3 closed solids in millimeters

mod geometry;
mod read;
pub use read::{
    IgesBody, IgesEntity, IgesFaceColor, IgesIssue, IgesKind, IgesLoss, IgesModel, IgesPlacement,
    IgesReadError, IgesReadReport, read_iges,
};
mod placement;
mod records;
mod topology;

use feruscad_kernel::{InspectError, Limit, Painted, Placement, ShapeError, Solid, V3};
use std::collections::HashMap;
use thiserror::Error;

use crate::PartName;
use crate::brep::{self, Body, ExactError, FaceError, FacetReason, Frame};
use records::File;

/// Why a solid could not be represented as a closed IGES B-rep
#[derive(Debug, Error)]
pub enum IgesWriteError {
    /// There are no placed bodies
    #[error("there is no solid to write")]
    Empty,
    /// Surface or wall recovery failed
    #[error(transparent)]
    Recovery(InspectError),
    /// The model exceeded the kernel's work budget
    #[error(transparent)]
    OverBudget(Limit),
    /// A wall, slit or edge below the file resolution
    #[error("a wall, a slit or an edge is too thin for an IGES file, near ({}, {}, {})", .0.x, .0.y, .0.z)]
    TooThin(V3),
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
    /// A section or the whole output would exceed the file limit
    #[error("the file exceeds the IGES record or byte limit")]
    TooLarge,
}

impl From<ExactError> for IgesWriteError {
    fn from(error: ExactError) -> Self {
        match error {
            ExactError::Faces(FaceError::TooThin(at)) => Self::TooThin(at),
            ExactError::Faces(FaceError::Faces(e)) => Self::Recovery(e),
            ExactError::Faces(FaceError::OverBudget(limit)) => Self::OverBudget(limit),
            ExactError::Tolerance(e) => Self::Placement(e),
            ExactError::UnknownSurface => Self::UnknownSurface,
            ExactError::Facets(reasons) => Self::Facets(reasons),
            ExactError::Boundary => Self::Boundary,
        }
    }
}

impl From<crate::StepWriteError> for IgesWriteError {
    fn from(error: crate::StepWriteError) -> Self {
        match error {
            crate::StepWriteError::TooThin(at) => Self::TooThin(at),
            crate::StepWriteError::Empty => Self::Empty,
            crate::StepWriteError::TooLarge { .. } => Self::TooLarge,
            crate::StepWriteError::Faces(e) => Self::Recovery(e),
            crate::StepWriteError::OverBudget(limit) => Self::OverBudget(limit),
        }
    }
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

// key by the borrowed definition, including its paint. Equal names need not
// refer to the same part and the same solid can have two different finishes
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Definition {
    Plain(*const Solid),
    Colored(*const Painted),
}

impl Part<'_> {
    fn key(&self) -> Definition {
        match *self {
            Self::Plain(s) => Definition::Plain(s),
            Self::Colored(p) => Definition::Colored(p),
        }
    }

    fn recover(&self) -> Result<Vec<Body>, IgesWriteError> {
        Ok(match self {
            Self::Plain(s) => brep::bodies(&s.painted())?,
            Self::Colored(p) => brep::bodies(p)?,
        })
    }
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

/// Writes the entire assembly or returns an error without a partial file
pub fn write_iges(assembly: &IgesAssembly<'_>) -> Result<IgesFile, IgesWriteError> {
    let mut last = HashMap::new();
    let mut extent = 0.0_f64;
    for (i, (_, part, place)) in assembly.parts.iter().enumerate() {
        last.insert(part.key(), i);
        let bounds = match part {
            Part::Plain(s) => s.bounds(),
            Part::Colored(p) => p.solid().bounds(),
        };
        extent = extent.max(bounds.low.len() + bounds.high.len() + place.map().origin.len());
    }
    let mut file = File::new(extent);
    let mut report = IgesReport::default();
    let mut shared = HashMap::<Definition, Vec<Body>>::new();
    for (i, (name, part, place)) in assembly.parts.iter().enumerate() {
        let key = part.key();
        // release the original on its last use. A single copy needs no clone
        let bodies = if last[&key] == i {
            match shared.remove(&key) {
                Some(bodies) => bodies,
                None => part.recover()?,
            }
        } else if let Some(bodies) = shared.get(&key) {
            bodies.clone()
        } else {
            let bodies = part.recover()?;
            shared.insert(key, bodies.clone());
            bodies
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
        for mut body in bodies {
            body.place(*place)?;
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
