//! The exact boundary of a solid, made ready once for every format that keeps exact faces
//!
//! STEP, IGES, FreeCAD and Parasolid files all need the same answers about a solid: which curve lies
//! along each edge, which triangles are one flat face, and where the poles and the seam of a ball go
//! so that a CAD program can work with it. Those answers are here. How a format spells them, how it
//! rounds and what it does with a face that it cannot hold stays in its own module

mod cone;
mod error;
mod exact;
mod flat;
mod frame;
mod outcome;
mod recover;

pub use self::outcome::{CurvedFaces, FacetReason, PatchExport, RoundFaces};

pub(crate) use self::cone::{CLEAR, Meridian, is_pinned, places_around, winding};
pub(crate) use self::error::{ExactError, FaceError};
pub(crate) use self::exact::{ConeSeams, ExactBody, Rounds, SphereTrim};
pub(crate) use self::flat::{Anchor, FlatBody, FlatFace, PLACE_DECIMALS, decimals_for, steps_of};
pub(crate) use self::frame::{Frame, axes};
pub(crate) use self::recover::{Body, bodies, face_colors};
