//! Portable inspection and conversion of CAD files
//!
//! A session owns the decoded geometry. Only a selection checked against that session can
//! become a plan. Execution publishes bytes to the caller after target readback succeeds

mod brep;
mod drawing;
#[cfg(any(feature = "fusion", feature = "inventor"))]
mod exact;
#[cfg(any(feature = "fusion", feature = "inventor"))]
use exact::ExactBody;
#[cfg(feature = "fusion")]
mod fusion;
#[cfg(any(feature = "fusion", feature = "inventor"))]
mod geometry;
#[cfg(feature = "inventor")]
mod inventor;
mod mesh;
mod neutral;
mod output;
mod parametric;
#[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
mod placed;
mod plan;
mod relationships;
mod report;
mod select;
#[cfg(feature = "inventor")]
mod solid;
#[cfg(feature = "solidworks")]
mod solidworks;
#[cfg(feature = "inventor")]
mod step;

use feruscad_files::{MOST_BYTES, MOST_TRIANGLES, StepBody, StepRepair, read_step};
use feruscad_kernel::{Budget, Tolerance};
use serde::Serialize;

pub use feruscad_files::{FileUnit, SvgLook};
/// Fusion history inspection and export with offline readback
#[cfg(feature = "fusion")]
pub use fusion::{
    FusionAngleSector, FusionArticulation, FusionConstraint, FusionCurve, FusionDependency,
    FusionDimension, FusionDistanceAxis, FusionEditability, FusionEntity, FusionExport,
    FusionExportError, FusionExpression, FusionFeature, FusionHistory, FusionJoint,
    FusionJointMember, FusionNode, FusionOperand, FusionOperation, FusionParameter,
    FusionPatternAxis, FusionPatternDirection, FusionPatternInstance, FusionPatternLayout,
    FusionPatternSides, FusionPatternSpacing, FusionPrincipal, FusionRead, FusionReference,
    FusionRoot, FusionScalarValue, FusionSketch, FusionSketchPattern, FusionStep,
    FusionSymmetricMeasure, FusionTimeline, FusionToken, FusionValue, write_fusion,
    write_fusion_fixed,
};
#[cfg(feature = "inventor")]
pub use inventor::read::{InventorHistory, InventorParameter, inventor_format, inventor_members};
/// Inventor part export supports XY sketches, equations, pads, pockets,
/// through holes and selected upright edge rounds and chamfers.
/// Top-face bosses, blind cuts and through cuts over other editable pads
/// require fixed steps below them. Full-round ends and ambiguous multi-loop
/// first sketches also need fallback. 0 native Autodesk Inventor runs
#[cfg(feature = "inventor")]
pub use inventor::{
    InventorEditability, InventorExport, InventorExportError, export_inventor,
    export_inventor_assembly, read_inventor_assembly,
};
pub use parametric::{
    ParametricEditability, ParametricExport, ParametricExportError, ParametricTarget,
};
pub use plan::{Artifact, Plan, Progress, export_parametric};
pub use relationships::{
    Anchor, AssemblyReport, NativeJoint, RelationshipLoss, RelationshipSource, RelationshipStatus,
};
/// Editable assemblies for SOLIDWORKS and Inventor with their live mates kept apart from fixed places
#[cfg(any(feature = "inventor", feature = "solidworks"))]
pub use relationships::{
    AssemblyExport, AssemblyExportError, AssemblyPart, DrivenPlacement, DrivenValue,
    FixedPlacement, FixedReason, FunctioningRelationship, NativeMate, ReadAssembly, ReadComponent,
    ReadGeometry, ReadMate, ReadRule, ReadSide, RelationshipAccount, RelationshipError, Sense,
    UnsupportedReason, UnsupportedRelationship, ValueLink,
};
pub use report::{Coverage, ExchangeError, Origin, Outcome, Refusal, Report, Transfer};
pub use select::{Selected, Selection};
#[cfg(feature = "solidworks")]
pub use solidworks::read::{
    SolidworksDimension, SolidworksFeature, SolidworksHistory, solidworks_format,
    solidworks_members, solidworks_members_within,
};
#[cfg(feature = "solidworks")]
/// SLDPRT writers for rebuilt parts and placed fixed solids, with offline checks and transfer reports
pub use solidworks::{
    SolidworksEditability, SolidworksExport, SolidworksExportError, export_solidworks_assembly,
    read_solidworks_assembly, write_solidworks, write_solidworks_fixed,
};

/// One host-supplied file, with a logical name only
#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    /// Display name
    pub name: &'a str,
    /// Complete contents
    pub bytes: &'a [u8],
}

/// The only data accessible to the reader
#[derive(Debug)]
pub struct Inputs<'a> {
    /// File to open
    pub primary: Input<'a>,
    /// Explicit local dependencies, matched by basename for external assemblies
    pub dependencies: Vec<Input<'a>>,
    /// Required for STL and OBJ, optional override for drawing coordinates
    pub unit: Option<FileUnit>,
}

impl<'a> Inputs<'a> {
    /// A standalone file using its own physical scale
    pub fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            primary: Input { name, bytes },
            dependencies: Vec::new(),
            unit: None,
        }
    }
}

/// Admission and execution bounds
#[derive(Clone, Debug)]
pub struct Limits {
    /// Total bytes across all supplied files
    pub input_bytes: usize,
    /// Maximum unpacked stream bytes read from compressed archives
    pub expanded_bytes: usize,
    /// Maximum encoded artifact size
    pub output_bytes: usize,
    /// Maximum triangles across selected occurrences, however the target stores them
    pub triangles: usize,
    /// Maximum triangles built for the output. A target with shared shapes counts each shape once,
    /// and STL and OBJ count every placed copy
    pub encoded_triangles: usize,
    /// Per-stage kernel limits and cancellation
    pub budget: Budget,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            input_bytes: MOST_BYTES,
            expanded_bytes: 128 << 20,
            output_bytes: MOST_BYTES,
            triangles: MOST_TRIANGLES,
            encoded_triangles: MOST_TRIANGLES,
            budget: Budget::default(),
        }
    }
}

/// File families known to the converter. See [supported_formats] for available pairs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// Fusion document
    F3d,
    /// Fusion package with embedded documents
    F3z,
    /// Inventor part
    Ipt,
    /// Inventor assembly
    Iam,
    /// SOLIDWORKS part
    #[cfg(feature = "solidworks")]
    Sldprt,
    /// SOLIDWORKS assembly
    #[cfg(feature = "solidworks")]
    Sldasm,
    /// STEP solids and assemblies
    Step,
    /// Parasolid text transmission
    Xt,
    /// Parasolid neutral binary transmission
    Xb,
    /// IGES 5.3 solids
    Iges,
    /// FreeCAD document
    Fcstd,
    /// 3MF Core
    #[serde(rename = "3mf")]
    Threemf,
    /// Wavefront OBJ
    Obj,
    /// Binary glTF
    Glb,
    /// Binary STL
    Stl,
    /// SVG paths
    Svg,
    /// Text DXF
    Dxf,
}

impl Format {
    /// Name in commands and reports
    pub fn name(self) -> &'static str {
        match self {
            Self::F3d => "f3d",
            Self::F3z => "f3z",
            Self::Ipt => "ipt",
            Self::Iam => "iam",
            #[cfg(feature = "solidworks")]
            Self::Sldprt => "sldprt",
            #[cfg(feature = "solidworks")]
            Self::Sldasm => "sldasm",
            Self::Step => "step",
            Self::Xt => "xt",
            Self::Xb => "xb",
            Self::Iges => "iges",
            Self::Fcstd => "fcstd",
            Self::Glb => "glb",
            Self::Threemf => "3mf",
            Self::Stl => "stl",
            Self::Obj => "obj",
            Self::Svg => "svg",
            Self::Dxf => "dxf",
        }
    }

    /// Whether the reader gives solids with surfaces instead of triangles
    pub(crate) fn has_exact_solids(self) -> bool {
        match self {
            Self::F3d
            | Self::F3z
            | Self::Ipt
            | Self::Iam
            | Self::Step
            | Self::Xt
            | Self::Xb
            | Self::Iges
            | Self::Fcstd => true,
            #[cfg(feature = "solidworks")]
            Self::Sldprt | Self::Sldasm => true,
            Self::Threemf | Self::Obj | Self::Glb | Self::Stl | Self::Svg | Self::Dxf => false,
        }
    }

    /// Usual file extension without the dot
    pub fn extension(self) -> &'static str {
        match self {
            Self::Xt => "x_t",
            Self::Xb => "x_b",
            other => other.name(),
        }
    }

    /// The format that a file extension stands for, in upper or lower case and without the dot
    pub fn from_extension(extension: &str) -> Option<Self> {
        Some(match extension.to_ascii_lowercase().as_str() {
            "f3d" => Self::F3d,
            "f3z" => Self::F3z,
            "ipt" => Self::Ipt,
            "iam" => Self::Iam,
            #[cfg(feature = "solidworks")]
            "sldprt" => Self::Sldprt,
            #[cfg(feature = "solidworks")]
            "sldasm" => Self::Sldasm,
            "step" | "stp" => Self::Step,
            "x_t" => Self::Xt,
            "x_b" => Self::Xb,
            "iges" | "igs" => Self::Iges,
            "fcstd" => Self::Fcstd,
            "3mf" => Self::Threemf,
            "obj" => Self::Obj,
            "glb" => Self::Glb,
            "stl" => Self::Stl,
            "svg" => Self::Svg,
            "dxf" => Self::Dxf,
            _ => return None,
        })
    }
}

/// Supported directions for one reader
#[derive(Debug, Serialize)]
pub struct Capability {
    /// Source format
    pub source: Format,
    /// Implemented writers for this source
    pub targets: &'static [Format],
}

/// All implemented pairs, also used by planning
pub fn supported_formats() -> &'static [Capability] {
    use Format::{Dxf, Fcstd, Glb, Iges, Obj, Step, Stl, Svg, Threemf, Xb, Xt};
    const MESH: &[Format] = &[Glb, Stl, Threemf, Obj];
    const SOLID: &[Format] = &[Glb, Stl, Threemf, Obj, Step, Xt, Xb, Iges, Fcstd];
    #[cfg(any(feature = "fusion", feature = "inventor", feature = "solidworks"))]
    const FIXED_PART: &[Format] = &[
        Glb,
        Stl,
        Threemf,
        Obj,
        Step,
        Xt,
        Xb,
        Iges,
        Fcstd,
        #[cfg(feature = "inventor")]
        Format::Ipt,
    ];
    &[
        Capability {
            source: Step,
            #[cfg(feature = "inventor")]
            targets: FIXED_PART,
            #[cfg(not(feature = "inventor"))]
            targets: SOLID,
        },
        Capability {
            source: Xt,
            targets: SOLID,
        },
        Capability {
            source: Xb,
            targets: SOLID,
        },
        Capability {
            source: Iges,
            targets: SOLID,
        },
        Capability {
            source: Fcstd,
            targets: SOLID,
        },
        #[cfg(feature = "fusion")]
        Capability {
            source: Format::F3d,
            targets: FIXED_PART,
        },
        #[cfg(feature = "fusion")]
        Capability {
            source: Format::F3z,
            targets: FIXED_PART,
        },
        #[cfg(feature = "inventor")]
        Capability {
            source: Format::Ipt,
            targets: FIXED_PART,
        },
        #[cfg(feature = "inventor")]
        Capability {
            source: Format::Iam,
            targets: FIXED_PART,
        },
        #[cfg(feature = "solidworks")]
        Capability {
            source: Format::Sldprt,
            targets: FIXED_PART,
        },
        #[cfg(feature = "solidworks")]
        Capability {
            source: Format::Sldasm,
            targets: FIXED_PART,
        },
        Capability {
            source: Threemf,
            targets: MESH,
        },
        Capability {
            source: Glb,
            targets: MESH,
        },
        Capability {
            source: Stl,
            targets: MESH,
        },
        Capability {
            source: Obj,
            targets: MESH,
        },
        Capability {
            source: Svg,
            targets: &[Dxf],
        },
        Capability {
            source: Dxf,
            targets: &[Svg],
        },
    ]
}

/// A writer and only the options it understands
#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// One fixed solid at its world placement
    Ipt,
    /// AP242 solids and placements
    Step,
    /// Parasolid text solids and placements, not verified by a licensed program
    Xt,
    /// The same Parasolid model in neutral binary form
    Xb,
    /// IGES 5.3 solids in millimeters, one for each placed copy
    Iges,
    /// FreeCAD document with fixed solids and no editable features
    Fcstd,
    /// Shared meshes in meters with Y up
    Glb,
    /// Placed triangles in millimeters
    StlBinary,
    /// Shared nominal model meshes in millimeters
    Threemf,
    /// Named OBJ meshes in millimeters without a material library
    Obj,
    /// Vector drawing in the requested style
    Svg(SvgLook),
    /// Vector drawing in millimeters
    Dxf,
}

impl Target {
    /// Format of the artifact
    pub fn format(self) -> Format {
        match self {
            Self::Step => Format::Step,
            Self::Xt => Format::Xt,
            Self::Xb => Format::Xb,
            Self::Iges => Format::Iges,
            Self::Fcstd => Format::Fcstd,
            Self::Ipt => Format::Ipt,
            Self::Glb => Format::Glb,
            Self::StlBinary => Format::Stl,
            Self::Threemf => Format::Threemf,
            Self::Obj => Format::Obj,
            Self::Svg(_) => Format::Svg,
            Self::Dxf => Format::Dxf,
        }
    }
}

/// Permission for geometry repairs beyond ordinary target conversion
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Reject sewing and outline changes on selected solids
    #[default]
    Standard,
    /// Accept recorded boundary repairs in STEP, Parasolid and SOLIDWORKS files
    AllowRepairs,
}

/// Counts of available, unusable and unresolved items
#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Counts {
    /// Available items
    pub known: usize,
    /// Identified but unusable items
    pub incomplete: usize,
    /// Items whose contents could not be determined
    pub unknown: usize,
}

impl Counts {
    fn missing(self) -> usize {
        self.incomplete + self.unknown
    }
}

/// A selectable solid definition or drawing layer
#[derive(Debug, Serialize)]
pub struct Item {
    /// Stable ID within this file
    pub id: String,
    /// Label from the file
    pub name: String,
    /// IDs of its placements in file order
    pub occurrences: Vec<String>,
    /// Why it cannot be selected
    pub missing: Option<String>,
}

/// Inspection evidence, independent of any output
#[derive(Debug, Serialize)]
pub struct Inventory {
    /// Logical input name
    pub name: String,
    /// Detected and decoded format
    pub format: Format,
    /// Unit of decoded geometry, absent for a unitless drawing
    pub unit: Option<&'static str>,
    /// Original millimeters per coordinate unit when known and common to all bodies
    pub millimeters_per_unit: Option<f64>,
    /// Definition or layer coverage
    pub definitions: Counts,
    /// Placement coverage
    pub occurrences: Counts,
    /// Selection IDs and any missing components
    pub items: Vec<Item>,
    /// Pairs supported by the reader for the available geometry
    pub targets: &'static [Format],
    /// Import decisions and losses
    pub transfers: Vec<Transfer>,
    /// Read-only records from a decoded Fusion design or package
    #[cfg(feature = "fusion")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fusion_history: Option<FusionHistory>,
    /// Read-only design records per supplied Inventor document
    #[cfg(feature = "inventor")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inventor_history: Vec<InventorHistory>,
    /// Read-only records from the saved SOLIDWORKS indexes
    #[cfg(feature = "solidworks")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub solidworks_history: Vec<SolidworksHistory>,
}

/// The entry point for byte-based conversion
pub struct Exchange;

/// Decoded, immutable geometry and its evidence
#[derive(Debug)]
pub struct Session {
    inventory: Inventory,
    model: Model,
    limits: Limits,
}

#[derive(Debug)]
enum Model {
    Step {
        bodies: Vec<StepBody>,
        #[cfg(feature = "inventor")]
        boundaries: step::Boundaries,
    },
    #[cfg(feature = "fusion")]
    Fusion(Box<exact::ExactAssembly>),
    #[cfg(feature = "inventor")]
    Inventor(Box<exact::ExactAssembly>),
    #[cfg(feature = "solidworks")]
    Solidworks(Box<placed::ExactAssembly<solidworks::read::Body>>),
    Neutral(Vec<Option<neutral::Definition>>),
    Meshes(Vec<Option<mesh::Definition>>),
    Drawing(Vec<drawing::SourceLayer>),
}

impl Exchange {
    /// Decode supplied bytes once without opening paths or resolving links
    pub fn open(inputs: Inputs<'_>, limits: Limits) -> Result<Session, ExchangeError> {
        let Input { name, bytes } = inputs.primary;
        let total = inputs
            .dependencies
            .iter()
            .try_fold(bytes.len(), |n, input| n.checked_add(input.bytes.len()));
        if total.is_none_or(|n| n > limits.input_bytes) {
            return Err(Refusal::LimitExceeded.into());
        }
        Self::decode(
            name,
            bytes.into(),
            &inputs.dependencies,
            inputs.unit,
            limits,
        )
    }

    /// Take ownership of one file so a STEP session can keep its trim data without copying it
    #[cfg(feature = "inventor")]
    pub fn open_owned(
        name: &str,
        bytes: Vec<u8>,
        unit: Option<FileUnit>,
        limits: Limits,
    ) -> Result<Session, ExchangeError> {
        if bytes.len() > limits.input_bytes {
            return Err(Refusal::LimitExceeded.into());
        }
        Self::decode(name, bytes.into(), &[], unit, limits)
    }

    fn decode(
        name: &str,
        source: std::borrow::Cow<'_, [u8]>,
        _dependencies: &[Input<'_>],
        unit: Option<FileUnit>,
        limits: Limits,
    ) -> Result<Session, ExchangeError> {
        let (mut inventory, model) = limits.budget.run(|| {
            let bytes = source.as_ref();
            #[cfg(feature = "solidworks")]
            if let Some(document) = solidworks::read::detect(bytes, limits.expanded_bytes)? {
                if unit.is_some() {
                    return Err(Refusal::InvalidInput {
                        message: "SOLIDWORKS units come from the file".into(),
                    }
                    .into());
                }
                return solidworks::read::open(Input { name, bytes }, _dependencies, document);
            }
            #[cfg(feature = "inventor")]
            if let Some(source) = inventor::read::detect(name, bytes, limits.expanded_bytes)? {
                if unit.is_some() {
                    return Err(Refusal::InvalidInput {
                        message: "Inventor units come from the file".into(),
                    }
                    .into());
                }
                return inventor::read::open(Input { name, bytes }, _dependencies, source);
            }
            let data = bytes
                .strip_prefix(b"\xef\xbb\xbf")
                .unwrap_or(bytes)
                .trim_ascii_start();
            if let Some(format) = neutral::detect(bytes) {
                return neutral::open(name, bytes, format, unit, limits.expanded_bytes);
            }
            #[cfg(feature = "fusion")]
            if let Some(format) = fusion::detect(name, bytes) {
                if unit.is_some() {
                    return Err(Refusal::InvalidInput {
                        message: "Fusion units come from the file".into(),
                    }
                    .into());
                }
                return fusion::open(name, bytes, format, limits.expanded_bytes);
            }
            // an unreadable archive says nothing else about itself
            if bytes.starts_with(b"PK")
                && let Some(format) = neutral::claimed(name, bytes)
            {
                return neutral::open(name, bytes, format, unit, limits.expanded_bytes);
            }
            if let Some(format) = mesh::detect(name, bytes, data) {
                mesh::open(name, bytes, format, unit, limits.expanded_bytes)
            } else if data.starts_with(b"ISO-10303-21") || data.starts_with(b"/*") {
                if unit.is_some() {
                    return Err(Refusal::InvalidInput {
                        message: "STEP units come from the file".into(),
                    }
                    .into());
                }
                let start = bytes.len() - data.len();
                assembly(name, source, start)
            } else if data.starts_with(b"<") {
                drawing::svg(name, bytes, unit)
            } else if data.starts_with(b"0") || data.starts_with(b"999") {
                drawing::dxf(name, bytes, unit)
            } else if let Some(format) = neutral::claimed(name, bytes) {
                neutral::open(name, bytes, format, unit, limits.expanded_bytes)
            } else {
                Err(Refusal::UnsupportedFormat.into())
            }
        })??;
        if inventory.items.iter().any(|item| item.missing.is_none()) {
            inventory.targets = supported_formats()
                .iter()
                .find(|c| c.source == inventory.format)
                .expect("each reader has a writer")
                .targets;
        }
        Ok(Session {
            inventory,
            model,
            limits,
        })
    }
}

impl Session {
    /// Inspect this file without writing it
    pub fn inspect(&self) -> &Inventory {
        &self.inventory
    }
}

impl Inventory {
    fn new(name: &str, format: Format, scale: Option<f64>) -> Self {
        Self {
            name: name.into(),
            format,
            unit: Some("mm"),
            millimeters_per_unit: scale,
            definitions: Counts::default(),
            occurrences: Counts::default(),
            items: Vec::new(),
            targets: &[],
            transfers: Vec::new(),
            #[cfg(feature = "fusion")]
            fusion_history: None,
            #[cfg(feature = "inventor")]
            inventor_history: Vec::new(),
            #[cfg(feature = "solidworks")]
            solidworks_history: Vec::new(),
        }
    }
}

fn assembly(
    name: &str,
    source: std::borrow::Cow<'_, [u8]>,
    start: usize,
) -> Result<(Inventory, Model), ExchangeError> {
    let model = read_step(&source[start..], Tolerance::STANDARD)?;
    let mut inv = Inventory::new(name, Format::Step, model.unit);
    let mut scales = model.bodies.iter().filter_map(|b| b.unit);
    if let Some(first) = scales.next()
        && scales.any(|scale| scale != first)
    {
        inv.transfers.push(
            Transfer::imported(
                "document",
                "units",
                Outcome::Translated,
                "mixed_source_units",
            )
            .detail("STEP bodies use different length units. Decoded geometry uses mm"),
        );
    }
    if model.unit.is_some_and(|scale| scale != 1.) {
        inv.transfers.push(Transfer::imported(
            "document",
            "units",
            Outcome::Translated,
            "physical_scale_to_mm",
        ));
    }
    for (index, body) in model.bodies.iter().enumerate() {
        let id = format!("body-{}", index + 1);
        if model.unit.is_none()
            && let Some(scale) = body.unit
        {
            let (outcome, reason, detail) = match scale {
                1. => (
                    Outcome::Preserved,
                    "source_mm",
                    "Source coordinates use mm".into(),
                ),
                25.4 => (
                    Outcome::Translated,
                    "physical_scale_to_mm",
                    "25.4 mm per inch".into(),
                ),
                _ => (
                    Outcome::Translated,
                    "physical_scale_to_mm",
                    format!("{scale} mm per source unit"),
                ),
            };
            inv.transfers
                .push(Transfer::imported(&id, "units", outcome, reason).detail(detail));
        }
        let count = body.copies.len() + body.unplaced;
        let missing = match &body.shape {
            Ok(shape) => {
                inv.definitions.known += 1;
                inv.occurrences.known += count;
                if shape.repair != StepRepair::None {
                    inv.transfers.push(Transfer::imported(
                        &id,
                        "boundary",
                        Outcome::Fixed,
                        "edges_sewn",
                    ));
                }
                if shape.repair == StepRepair::SewnAndReoriented {
                    inv.transfers.push(Transfer::imported(
                        &id,
                        "boundary",
                        Outcome::Fixed,
                        "outlines_reoriented",
                    ));
                }
                None
            }
            Err(fault) => {
                inv.definitions.incomplete += 1;
                inv.occurrences.incomplete += body.copies.len();
                inv.occurrences.unknown += body.unplaced;
                inv.transfers.push(
                    Transfer::imported(&id, "solid", Outcome::Missing, "unavailable_body")
                        .detail(fault.to_string()),
                );
                Some(fault.to_string())
            }
        };
        let occurrences = (1..=count).map(|n| format!("{id}.{n}")).collect();
        inv.items.push(Item {
            id,
            name: body.name.clone(),
            occurrences,
            missing,
        });
    }
    Ok((
        inv,
        Model::Step {
            bodies: model.bodies,
            #[cfg(feature = "inventor")]
            boundaries: step::Boundaries::new(source.into_owned(), start),
        },
    ))
}
