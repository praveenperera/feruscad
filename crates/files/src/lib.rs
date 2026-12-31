//! Reads the files of other programs, and writes some of them
//!
//! Nobody trusts what comes in here. A reader checks the size of a file before it takes memory for
//! it, says the line or the entry of a fault, and never guesses what is missing. All lengths are in
//! millimeters after reading

mod blueprint;
mod brep;
mod colored;
mod dxf;
mod error;
mod fcstd;
pub mod gcode;
mod glb;
mod history;
pub mod iges;
mod mesh;
mod obj;
mod outline;
pub mod parasolid;
mod part_name;
mod picture;
mod relationships;
mod skipped;
mod step;
mod stl;
mod svg;
mod text;
mod threemf;
mod unit;
mod xml;

pub use blueprint::{Blueprint, BlueprintError, Layer, LayerName, LayerNameError, LinePurpose};
pub use colored::ColoredMesh;
pub use dxf::{
    Dxf, DxfOptions, DxfOutline, DxfPresentation, read_dxf, read_dxf_entities, write_dxf,
};
pub use error::{FilePlace, GlbList, ImportError, ImportErrorKind};
pub use fcstd::{
    FcstdAssemblyReport, FcstdBody, FcstdBodyReport, FcstdCache, FcstdFile, FcstdForm,
    FcstdJointType, FcstdModel, FcstdObject, FcstdPaint, FcstdPart, FcstdRead, FcstdReadError,
    FcstdRelationship, FcstdRelationshipKind, FcstdRelationshipSource, FcstdShapeError,
    FcstdUnsupportedRelationship, FcstdWriteError, read_fcstd, read_fcstd_within, write_fcstd,
};
pub use glb::{
    Glb, GlbFile, GlbPart, GlbPlacement, GlbWriteError, read_glb, read_glb_instances,
    read_glb_placements, write_glb,
};
pub use history::{
    EdgeTrace, Finish, FixedReason, History, Primitive, PrimitiveKind, Prism, Similarity, Step,
    Turned,
};
pub use history::{graph, parametric};
pub use iges::{
    IgesAssembly, IgesBody, IgesEntity, IgesFaceColor, IgesFile, IgesIssue, IgesKind, IgesLoss,
    IgesModel, IgesNameChange, IgesPlacement, IgesReadError, IgesReadReport, IgesReport,
    IgesWriteError, read_iges, write_iges,
};
pub use mesh::{MOST_TRIANGLES, MeshPart, mesh_of};
pub use obj::{
    Obj, read_obj, read_obj_details, write_obj, write_obj_with_counts, write_obj_with_counts_within,
};
pub use outline::{MOST_CURVES, drawing_of};
pub use parasolid::{
    ParasolidAssembly, ParasolidBody, ParasolidFault, ParasolidFile, ParasolidInstance,
    ParasolidMissing, ParasolidModel, ParasolidName, ParasolidOccurrence, ParasolidPart,
    ParasolidReadError, ParasolidReadReport, ParasolidSchema, ParasolidWriteError,
    ParasolidWriteReport, read_parasolid, write_parasolid_xb, write_parasolid_xt,
};
pub use part_name::{NameError, PartName};
pub use picture::{MOST_PIXELS, PictureChannel, PictureError, PictureHeights, read_height_picture};
pub use relationships::{RelationshipLoss, RelationshipSource};
pub use step::{
    BadStepId, BodyNumber, CurvedFaces, FacetReason, Incomplete, KeptPart, LostBody, MOST_EDGE_GAP,
    NoSuchBody, PatchExport, ReadBody, ReferenceKind, RoundFaces, StepBody, StepChild, StepCopy,
    StepFault, StepFile, StepForm, StepGroup, StepId, StepMissing, StepModel, StepPart,
    StepReference, StepRepair, StepSchema, StepShape, StepWriteError, WholeStep, read_step,
    write_step,
};
pub use stl::{
    StlFacets, StlWriter, read_stl, read_stl_bounds, read_stl_details, read_stl_facets,
    write_stl_text,
};
pub use svg::{Svg, SvgLook, SvgScale, SvgShape, read_svg, read_svg_path, write_svg};
pub use text::MOST_BYTES;
pub use threemf::{
    SlicerObject, SlicerPart, ThreeMf, ThreeMfObject, ThreeMfPart, ThreeMfScene, ThreeMfWriteError,
    read_slicer_objects, read_threemf, read_threemf_scene, read_threemf_scene_within, threemf_name,
    write_threemf,
};
pub use unit::{FileUnit, Scale, ScaleSource};

/// A local mesh and its placement, both in millimeters with Z up
#[derive(Debug)]
pub struct MeshInstance {
    /// File-local identity of the mesh, shared by all its copies
    pub definition: usize,
    /// Label at this placement
    pub name: String,
    /// Shape before applying the placement
    pub mesh: ColoredMesh,
    /// Transform from local to assembly coordinates
    pub place: feruscad_kernel::Affine,
    /// How the source specified the axes of this placement
    pub axes: MeshAxes,
    /// Appearance changes when reducing the source to plain triangle colors
    pub appearance: MeshAppearance,
    /// Triangles omitted because two corners coincided
    pub collapsed: usize,
}

/// Source of a mesh placement's axes, including parent nodes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshAxes {
    /// Rigid placements without a matrix
    Rigid,
    /// A matrix whose rotation coefficients can have rounding errors
    Matrix,
    /// An explicit non-unit scale that must survive conversion
    Scaled,
}

/// Losses during import of one mesh definition
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshAppearance {
    /// Some properties could not be read as plain display colors
    pub non_plain: bool,
    /// At least one triangle uses its first corner color instead of a gradient
    pub gradients: bool,
    /// Source opacity cannot be represented by RGB alone
    pub transparent: bool,
    /// A material label holds information beyond its display color
    pub named_material: bool,
}
