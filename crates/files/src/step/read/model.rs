//! What a STEP file holds

use std::fmt;

use feruscad_kernel::{Bounds, Painted, Placement, Solid, TrimmedErrorKind};
use thiserror::Error;

use super::fault::StepFault;
use crate::step::identity::StepId;

/// Names that an error lists
const MOST_NAMES: usize = 20;

/// Bodies that an error lists with their reasons
const MOST_REASONS: usize = 5;

/// What a STEP file holds: every body once, with the places where it goes
///
/// A body that cannot be read is here too, with the reason, so nothing goes missing without a word
#[derive(Clone, Debug)]
pub struct StepModel {
    /// In the order of the assembly. There is at least one
    pub bodies: Vec<StepBody>,
    /// Points and lines that a designer drew beside the bodies. No solid is missing with them
    pub references: Vec<StepReference>,
    /// Millimeters per source unit when all bodies have the same known length unit
    pub unit: Option<f64>,
}

/// Points or lines in a STEP file that belong to no body, such as the axis of a hole or a sketch
///
/// They enclose nothing and were never meant to. Surfaces that enclose nothing are a [`StepBody`]
/// without a shape instead, as they may be all that is left of a solid
#[derive(Clone, Debug, PartialEq)]
pub struct StepReference {
    /// The name of the part that they belong to, or nothing. Several can have the same
    pub name: String,
    /// What they are
    pub kind: ReferenceKind,
    /// How many of them there are
    pub count: usize,
    /// At how many places of the assembly they are
    pub places: usize,
}

/// What geometry that encloses nothing consists of
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    /// Only points
    Points,
    /// Only lines and other curves
    Curves,
    /// Only axes
    Axes,
    /// Several of these
    Mixed,
}

impl ReferenceKind {
    /// What so many of them are called
    pub(crate) fn noun(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Points, 1) => "point",
            (Self::Points, _) => "points",
            (Self::Curves, 1) => "curve",
            (Self::Curves, _) => "curves",
            (Self::Axes, 1) => "axis",
            (Self::Axes, _) => "axes",
            (Self::Mixed, _) => "points, curves and axes",
        }
    }
}

impl fmt::Display for ReferenceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.noun(2))
    }
}

/// A file whose bodies all have a shape, so that what is written from it has all of them
///
/// Only [`StepModel::whole`] makes one
#[derive(Clone, Debug)]
pub struct WholeStep<'a> {
    bodies: Vec<ReadBody<'a>>,
}

/// A body of a file with its shape
#[derive(Clone, Copy, Debug)]
pub struct ReadBody<'a> {
    /// The name of the part in the file
    pub name: &'a str,
    /// The solid with its color, where it was drawn
    pub painted: &'a Painted,
    /// What the file calls the part
    pub definition: &'a StepId,
    /// Its copies in the assembly
    pub copies: &'a [StepCopy],
}

impl<'a> WholeStep<'a> {
    /// Every body, in the order of the assembly
    pub fn bodies(&self) -> &[ReadBody<'a>] {
        &self.bodies
    }
}

/// A body of a file that has no shape
#[derive(Clone, Debug, PartialEq)]
pub struct LostBody {
    /// Its name
    pub name: String,
    /// At how many places of the assembly it is missing
    pub places: usize,
    /// Why nobody can read it
    pub fault: StepFault,
}

/// One place of a body
#[derive(Clone, Debug, PartialEq)]
pub struct StepCopy {
    /// What the file calls this copy. No other copy in the file has the same
    pub id: StepId,
    /// Where the assembly puts it
    pub place: Placement,
}

/// One body of a STEP file
#[derive(Clone, Debug)]
pub struct StepBody {
    /// Millimeters per source unit for this body. Decoded geometry already uses millimeters
    pub unit: Option<f64>,
    /// The name of the part in the file, with a number behind it where several bodies would have the
    /// same
    pub name: String,
    /// What the file calls the part, which stays the same when its name or its shape changes
    pub definition: StepId,
    /// Its copies in the assembly. A file without an assembly has one
    pub copies: Vec<StepCopy>,
    /// Occurrences with an unusable transform, absent from `copies`
    pub unplaced: usize,
    /// The shape where it was drawn, or why there is none
    pub shape: Result<StepShape, StepFault>,
    /// The box around its edges where it was drawn, also for a body without a shape. A round side
    /// can reach beyond it, and `None` means that not all of its edges could be read
    pub span: Option<Bounds>,
}

/// The shape of a body in a STEP file
#[derive(Clone, Debug)]
pub struct StepShape {
    /// The solid with its color. Each plain face has its exact surface
    pub painted: Painted,
    /// Styled faces whose color could not be read or had no triangles to receive it
    pub lost_face_colors: usize,
    /// How far the edges miss the surfaces beside them at most, in mm. The files of makers are often
    /// a little off
    pub off: f64,
    /// Repairs needed to close the boundary
    pub repair: StepRepair,
}

/// Changes to a STEP boundary before building a solid
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StepRepair {
    /// The original boundary closed
    #[default]
    None,
    /// Corners and edges within the sewing tolerance were identified
    Sewn,
    /// Sewing also required reversing inconsistent outlines
    SewnAndReoriented,
}

/// A file that is not whole, with every body that has no shape
#[derive(Clone, Debug, PartialEq, Error)]
#[error("{} of its {bodies} bodies cannot be read: {}", .lost.len(), named(.lost))]
pub struct Incomplete {
    /// How many bodies the file has
    pub bodies: usize,
    /// Those without a shape. At least one
    pub lost: Vec<LostBody>,
}

fn named(lost: &[LostBody]) -> String {
    let first = lost.iter().take(MOST_REASONS);
    let mut out: Vec<String> = first
        .map(|own| format!("\"{}\", because {}", own.name, own.fault))
        .collect();
    if let Some(more @ 1..) = lost.len().checked_sub(MOST_REASONS) {
        out.push(format!("and {more} more"));
    }
    out.join("; ")
}

/// A body that a program asked for and that is not there
#[derive(Clone, Debug, PartialEq, Error)]
pub enum StepMissing {
    /// The reader could not read it
    #[error("the body \"{name}\" cannot be read: {fault}")]
    Unread {
        /// Its name
        name: String,
        /// Why
        fault: StepFault,
    },
    /// No body has this name
    #[error("no body has this name. There are: {}", .names.join(", "))]
    NoBody {
        /// The names that there are, up to 20
        names: Vec<String>,
    },
}

impl StepModel {
    /// The body with a name
    pub fn body(&self, name: &str) -> Result<&StepBody, StepMissing> {
        let found = self.bodies.iter().find(|b| b.name == name);
        found.ok_or_else(|| StepMissing::NoBody {
            names: self
                .bodies
                .iter()
                .take(MOST_NAMES)
                .map(|b| b.name.clone())
                .collect(),
        })
    }

    /// The bodies that have no shape, with the reasons. Empty when nothing is missing
    pub fn lost(&self) -> Vec<LostBody> {
        self.bodies
            .iter()
            .filter_map(|body| body.read().err())
            .collect()
    }

    /// The file as one that has the shape of every body
    ///
    /// Fails with all bodies that have none, so that nobody writes a file with a part missing and
    /// takes it for the whole. Points and lines beside the bodies do not count
    pub fn whole(&self) -> Result<WholeStep<'_>, Incomplete> {
        let read: Result<Vec<_>, LostBody> = self.bodies.iter().map(StepBody::read).collect();
        read.map(|bodies| WholeStep { bodies })
            .map_err(|_| Incomplete {
                bodies: self.bodies.len(),
                lost: self.lost(),
            })
    }

    /// Every body at every place
    ///
    /// Fails at the first one that could not be read, so nothing is left out in silence
    pub fn solids(&self) -> Result<Vec<Solid>, StepMissing> {
        let mut out = Vec::new();
        for body in &self.bodies {
            out.extend(body.placed()?);
        }
        Ok(out)
    }
}

impl StepBody {
    fn read(&self) -> Result<ReadBody<'_>, LostBody> {
        match &self.shape {
            Ok(shape) => Ok(ReadBody {
                name: &self.name,
                painted: &shape.painted,
                definition: &self.definition,
                copies: &self.copies,
            }),
            Err(fault) => Err(LostBody {
                name: self.name.clone(),
                places: self.copies.len(),
                fault: fault.clone(),
            }),
        }
    }

    fn unread(&self, fault: StepFault) -> StepMissing {
        StepMissing::Unread {
            name: self.name.clone(),
            fault,
        }
    }

    /// Where the assembly puts it, once for each copy
    pub fn places(&self) -> impl ExactSizeIterator<Item = Placement> + Clone {
        self.copies.iter().map(|own| own.place)
    }

    /// The solid with its color, where it was drawn
    pub fn painted(&self) -> Result<&Painted, StepMissing> {
        match &self.shape {
            Ok(shape) => Ok(&shape.painted),
            Err(fault) => Err(self.unread(fault.clone())),
        }
    }

    /// The solid where it was drawn. [`placed`](Self::placed) has it where the assembly puts it
    pub fn solid(&self) -> Result<&Solid, StepMissing> {
        Ok(self.painted()?.solid())
    }

    /// The solid at each of its places
    pub fn placed(&self) -> Result<Vec<Solid>, StepMissing> {
        let solid = self.solid()?;
        let moved = self.places().map(|place| {
            solid.moved(place.map()).map_err(|e| {
                let kind = TrimmedErrorKind::Shape(e.kind);
                self.unread(StepFault::Broken(kind.into()))
            })
        });
        moved.collect()
    }
}
