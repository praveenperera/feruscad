//! Deposited beads from sliced G-code and checks against features in printer coordinates

mod check;
mod extruder;
mod geometry;
mod heights;
mod nozzle;
mod parse;
mod stack;
mod support;

pub use check::{
    BoreSpec, CheckReport, ClearanceSpec, FindingKind, InvalidSpec, Probe, SupportAccessCheck,
    ToolpathExpectations, ToolpathFinding, Uncheckable, WallZoneSpec, ZRange, check,
};
pub use extruder::{Extrusion, Flavor, StatedFlavor};
pub use nozzle::Nozzle;
pub use parse::{ParseError, ToolpathOptions, parse};

/// Slicer classification at the start of a bead
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeatureKind {
    /// External perimeter
    OuterWall,
    /// Internal perimeter
    InnerWall,
    /// Solid internal fill
    SolidInfill,
    /// Sparse internal fill
    SparseInfill,
    /// Top or bottom surface
    Surface,
    /// Unsupported span
    Bridge,
    /// Removable support
    Support,
    /// Contact layer of a support
    SupportInterface,
    /// Known auxiliary extrusion such as a skirt
    Auxiliary,
    /// Plastic from the custom G-code of a printer or filament profile
    Custom,
    /// No recognized classification
    #[default]
    Unknown,
}

impl FeatureKind {
    fn support(self) -> bool {
        matches!(self, Self::Support | Self::SupportInterface)
    }

    fn wall(self) -> bool {
        matches!(self, Self::OuterWall | Self::InnerWall)
    }

    // an unclassified bead could belong to the part, so it is never left out as removable
    fn part(self) -> bool {
        !self.support() && !matches!(self, Self::Auxiliary | Self::Custom)
    }
}

/// Index of a slicer label in [`Toolpath::objects`]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectId(u32);

/// One straight portion of a deposited track, including its round ends
#[derive(Debug, Clone)]
pub struct BeadSegment {
    /// Physical start in mm
    pub start: [f64; 2],
    /// Physical end in mm
    pub end: [f64; 2],
    /// Full bead width in mm
    pub width_mm: f64,
    /// Thickness below the height of the layer in mm
    pub height_mm: f64,
    /// Slicer classification
    pub feature: FeatureKind,
    /// Exact slicer label, when present
    pub object: Option<ObjectId>,
    over_air: bool,
    fallback_width: bool,
}

/// Extrusions between two layer markers, or at one height without markers
#[derive(Debug)]
pub struct Layer {
    /// One-based print order
    pub layer_index: usize,
    /// Top of the beads, without the Z offset of the printer
    pub z_mm: f64,
    /// Deposited segments in motion order
    pub segments: Vec<BeadSegment>,
}

/// Metadata and limits of the reconstruction
#[derive(Debug, Default)]
pub struct Coverage {
    /// Layers with deposition
    pub total_layers: usize,
    /// Straight segments after splitting arcs
    pub total_segments: usize,
    /// Whether a printing object comment occurred
    pub object_labels: bool,
    /// Whether a type or feature comment occurred
    pub feature_comments: bool,
    /// Whether the slicer marked its layers
    pub layer_markers: bool,
    /// Segments without a recognized feature
    pub unknown_features: usize,
    /// Segments without a printing object
    pub unlabeled_segments: usize,
    /// Segments that used the caller's width
    pub fallback_widths: usize,
    /// Segments whose thickness comes from the layers around them
    pub inferred_heights: usize,
    /// Segments of start and end G-code, which are not part of the layers
    pub custom_segments: usize,
    /// Commands outside the motion and positioning subset
    pub ignored_commands: usize,
    /// First line of a move left out because only the firmware tells whether it extrudes
    pub uncertain_extrusion: Option<usize>,
}

/// An immutable reconstruction and its coverage
#[derive(Debug)]
pub struct Toolpath {
    layers: Vec<Layer>,
    objects: Vec<String>,
    coverage: Coverage,
    wall_width: f64,
}

impl Toolpath {
    /// Layers in print order
    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    /// Distinct slicer labels in the order of the file
    pub fn objects(&self) -> &[String] {
        &self.objects
    }

    /// The label of a bead
    pub fn object_name(&self, id: ObjectId) -> &str {
        &self.objects[id.0 as usize]
    }

    /// Metadata availability and fallback use
    pub fn coverage(&self) -> &Coverage {
        &self.coverage
    }

    fn object(&self, name: &str) -> Option<ObjectId> {
        let i = self.objects.iter().position(|own| own == name)?;
        u32::try_from(i).ok().map(ObjectId)
    }
}
