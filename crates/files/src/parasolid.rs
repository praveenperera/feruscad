//! Parasolid text and neutral binary solids in millimeters
//!
//! Output is unverified by a licensed Parasolid kernel

mod binary;
mod bridge;
mod geometry;
pub mod intent;
mod look;
mod nodes;
mod read;
mod records;
pub use read::{
    ParasolidBody, ParasolidInstance, ParasolidMissing, ParasolidModel, ParasolidOccurrence,
    ParasolidReadError, ParasolidReadReport, read_parasolid,
};
mod smooth;
mod solid;
mod spline;
mod text;

use geometry::{Curve, Surface, Unit, Vector};
use look::{Color, Name};
use nodes::{Instance, Part, Refusal, Transform, Transmission};
pub use records::Schema as ParasolidSchema;
use records::Schema;
use solid::{Draft, DraftEdge, DraftFace, Ends, Fault, Solid, Use};
use spline::{Basis, Spline};

pub use bridge::BridgeError as ParasolidWriteError;
use feruscad_kernel::{Painted, Placement};
pub use look::Name as ParasolidName;
pub use nodes::Refusal as ParasolidRefusal;
pub use solid::{EdgeId, FaceId, Fault as ParasolidFault, VertexId};

const MAX_DEPTH: usize = 64;

/// A body definition with its face colors
#[derive(Debug, Clone)]
pub struct ParasolidPart<'a> {
    /// Definition name, or the occurrence name for a repeated shape
    pub name: ParasolidName,
    /// Reuse this reference to share a definition across placements
    pub shape: &'a Painted,
}

/// A single part or a tree of placed children
#[derive(Debug, Clone)]
pub enum ParasolidAssembly<'a> {
    /// A leaf in its own coordinates
    Part(ParasolidPart<'a>),
    /// A group in the coordinate system of its parent
    Group {
        /// Assembly label
        name: ParasolidName,
        /// Each placement maps child coordinates into the group
        children: Vec<(Placement, Self)>,
    },
}

impl<'a> ParasolidAssembly<'a> {
    /// Names a shape for export, keeping all of its bodies
    pub fn part(name: &str, shape: &'a Painted) -> Result<Self, ParasolidFault> {
        Ok(Self::Part(ParasolidPart {
            name: Name::new(name)?,
            shape,
        }))
    }
}

/// What one export preserved, changed or omitted
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParasolidWriteReport {
    /// Record layout in the transmitted file
    pub schema: ParasolidSchema,
    /// Counts by category, with shared bodies counted once
    pub intent: intent::Intent,
}

/// A complete transmission and its account of the design
#[derive(Clone, Debug)]
pub struct ParasolidFile<T> {
    /// Text for XT or neutral binary bytes for XB
    pub data: T,
    /// Information about this export
    pub report: ParasolidWriteReport,
}

fn write<T>(
    model: &ParasolidAssembly<'_>,
    schema: Schema,
    encode: fn(&Transmission) -> T,
) -> Result<ParasolidFile<T>, ParasolidWriteError> {
    let bridge::Exported { part, intent } = bridge::export(model)?;
    let file = Transmission::from_part(&part, schema)?;
    Ok(ParasolidFile {
        data: encode(&file),
        report: ParasolidWriteReport { schema, intent },
    })
}

/// Writes a text transmission, unverified by a licensed Parasolid kernel
pub fn write_parasolid_xt(
    model: &ParasolidAssembly<'_>,
    schema: ParasolidSchema,
) -> Result<ParasolidFile<String>, ParasolidWriteError> {
    write(model, schema, Transmission::text)
}

/// Writes a neutral binary transmission, unverified by a licensed Parasolid kernel
pub fn write_parasolid_xb(
    model: &ParasolidAssembly<'_>,
    schema: ParasolidSchema,
) -> Result<ParasolidFile<Vec<u8>>, ParasolidWriteError> {
    write(model, schema, Transmission::binary)
}
