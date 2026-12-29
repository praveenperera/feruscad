//! Versioned evidence for inspection, planning, execution and refusal

use feruscad_files::{StepRepair, SvgLook};
use feruscad_kernel::Limit;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use thiserror::Error;

use crate::{Inventory, Selection, Target};

fn format_missing_members(members: &[String], skipped: &[String]) -> String {
    let plural = if members.len() == 1 { "" } else { "s" };
    let mut text = format!("missing supplied member{plural} {}", members.join(", "));
    if !skipped.is_empty() {
        text.push_str(". Skipped ");
        text.push_str(&skipped.join(", "));
    }
    text
}

/// Where a property came from, independent of how it was transferred
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Recorded by the designer
    Authored,
    /// Read directly from a file
    Imported,
    /// Deduced from other properties
    Inferred,
    /// Created by a conversion step
    Generated,
}

/// What the destination gets for a property
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Same representation
    Preserved,
    /// Equivalent in another representation
    Translated,
    /// Subject to geometric error
    Approximated,
    /// Repaired on import
    Fixed,
    /// Outside the supported representation
    Unsupported,
    /// Required input unavailable
    Missing,
    /// No longer applicable
    Invalidated,
}

/// A single property of a source item or of the document
#[derive(Debug, Clone, Serialize)]
pub struct Transfer {
    /// Inventory ID, file entity type or document
    pub item: String,
    /// Aspect of the item
    pub property: &'static str,
    /// Evidence for the property
    pub origin: Origin,
    /// Result of this step
    pub outcome: Outcome,
    /// Stable explanation code
    pub reason: &'static str,
    /// Effect on the result
    #[serde(skip_serializing_if = "Option::is_none")]
    pub consequence: Option<String>,
    /// Action available to the caller
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remedy: Option<&'static str>,
}

impl Transfer {
    pub(crate) fn boundary_repairs(item: &str, repair: StepRepair) -> impl Iterator<Item = Self> {
        let reasons: &[&str] = match repair {
            StepRepair::None => &[],
            StepRepair::Sewn => &["edges_sewn"],
            StepRepair::SewnAndReoriented => &["edges_sewn", "outlines_reoriented"],
        };
        reasons
            .iter()
            .map(move |reason| Self::imported(item, "boundary", Outcome::Fixed, reason))
    }

    pub(crate) fn imported(
        item: &str,
        property: &'static str,
        outcome: Outcome,
        reason: &'static str,
    ) -> Self {
        Self {
            item: item.into(),
            property,
            origin: Origin::Imported,
            outcome,
            reason,
            consequence: None,
            remedy: None,
        }
    }

    pub(crate) fn detail(mut self, text: impl Into<String>) -> Self {
        self.consequence = Some(text.into());
        self
    }
}

/// Why a selection or target cannot be used
#[derive(Debug, Clone, Error, Serialize, PartialEq, Eq)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Refusal {
    /// The requested whole includes absent items
    #[error("the assembly is incomplete, select available items explicitly")]
    IncompleteAssembly {
        /// Definition coverage before selection
        definitions: Coverage,
        /// Instances without usable geometry or a rigid placement
        missing_occurrences: usize,
    },
    /// A requested ID does not belong to this input or is unavailable
    #[error("unknown or unavailable selection {id}")]
    UnavailableItem {
        /// Requested ID
        id: String,
    },
    /// An explicit subset must have at least one item
    #[error("select at least one item")]
    EmptySelection,
    /// The part writer requires exactly one placed solid
    #[error("IPT needs one placed solid. {remedy}")]
    OneSolidRequired {
        /// How to choose one placement
        remedy: &'static str,
    },
    /// Another session owns the selected geometry
    #[error("selection belongs to another input")]
    WrongSession,
    /// Projection is outside this conversion
    #[error("a solid needs a projection to make a drawing")]
    ProjectionRequired,
    /// A drawing cannot provide a mesh
    #[error("a drawing has no solid to mesh")]
    SolidRequired,
    /// No writer for this pair
    #[error("unsupported conversion pair")]
    UnsupportedPair,
    /// The host supplied no unit for an STL or OBJ file
    #[error("the mesh has no physical scale. {remedy}")]
    UnspecifiedUnits {
        /// How to supply a physical scale
        remedy: &'static str,
    },
    /// Physical dimensions are unknown
    #[error("the drawing has no physical scale, specify --unit")]
    UnitRequired,
    /// Combining planes would silently flatten the drawing
    #[error("the drawing has multiple heights")]
    MultipleHeights,
    /// A boundary repair requires explicit acceptance
    #[error("the selected geometry needs a repair")]
    RepairRequired,
    /// A number of bytes or triangles exceeds the session limit
    #[error("conversion exceeds the resource limit")]
    LimitExceeded,
    /// The host requested cancellation
    #[error("conversion stopped by the host")]
    Stopped,
    /// Unsupported input
    #[error("unrecognized source format")]
    UnsupportedFormat,
    /// External assembly files referenced by the input were not supplied
    #[error("{}", format_missing_members(members, skipped))]
    MissingMembers {
        /// Distinct missing sibling basenames in sorted order
        members: Vec<String>,
        /// Unusable sibling paths skipped by the host, when reported
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skipped: Vec<String>,
    },
    /// Damaged or unrepresentable input
    #[error("{message}")]
    InvalidInput {
        /// Reader diagnostic
        message: String,
    },
    /// The requested encoding is unavailable for this geometry
    #[error("{message}")]
    EncodingFailed {
        /// Writer diagnostic
        message: String,
    },
    /// The output reader rejected the result
    #[error("output readback failed: {message}")]
    ReadbackFailed {
        /// Reader diagnostic
        message: String,
    },
}

impl From<Limit> for Refusal {
    fn from(limit: Limit) -> Self {
        match limit {
            Limit::Stopped => Self::Stopped,
            Limit::Time | Limit::Triangles => Self::LimitExceeded,
        }
    }
}

/// A complete denominator for a refused whole assembly
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Coverage {
    /// Definitions listed in the input
    pub expected: usize,
    /// Usable definitions
    pub available: usize,
}

/// A failed import, conversion or output check
#[derive(Debug, Error)]
pub enum ExchangeError {
    /// A refused file with evidence collected before the failure
    #[error("{reason}")]
    InvalidSource {
        /// Reason the file could not be admitted
        reason: Refusal,
        /// Readable source information, with no available targets
        inventory: Box<Inventory>,
    },
    /// Conversion policy or input error
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// The host stopped the work
    #[error(transparent)]
    Budget(#[from] Limit),
}

impl From<feruscad_files::ImportError> for ExchangeError {
    fn from(error: feruscad_files::ImportError) -> Self {
        Refusal::InvalidInput {
            message: error.to_string(),
        }
        .into()
    }
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("format", self.format().name())?;
        map.serialize_entry(
            "unit",
            if matches!(self, Self::Glb | Self::Xt | Self::Xb) {
                "m"
            } else {
                "mm"
            },
        )?;
        match self {
            Self::Step => map.serialize_entry("schema", "AP242")?,
            Self::Xt | Self::Xb => {
                map.serialize_entry("schema", "SCH_1300000_13006")?;
                map.serialize_entry("geometry", "fixed_brep")?;
                map.serialize_entry("licensed_parasolid_runs", &0)?;
            }
            Self::Iges => {
                map.serialize_entry("schema", "IGES 5.3")?;
                map.serialize_entry("geometry", "fixed_brep")?;
            }
            Self::Fcstd => {
                map.serialize_entry("geometry", "fixed_brep")?;
                map.serialize_entry("editable_history", &false)?;
            }
            Self::Ipt => {
                map.serialize_entry("geometry", "fixed_imported_brep")?;
                map.serialize_entry("editable_timeline", &false)?;
                map.serialize_entry("native_inventor_runs", &0)?;
            }
            Self::Glb | Self::Threemf | Self::Obj | Self::StlBinary => {
                if matches!(self, Self::StlBinary) {
                    map.serialize_entry("encoding", "binary")?;
                } else {
                    map.serialize_entry("geometry", "mesh")?;
                }
                if matches!(self, Self::Obj | Self::StlBinary) {
                    map.serialize_entry("unitless", &true)?;
                }
                map.serialize_entry("up", if matches!(self, Self::Glb) { "y" } else { "z" })?;
            }
            Self::Svg(look) => {
                let look = match look {
                    SvgLook::Cut => "cut",
                    SvgLook::Picture => "picture",
                };
                map.serialize_entry("look", look)?;
            }
            Self::Dxf => {}
        }
        map.end()
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Chosen {
    #[serde(flatten)]
    pub request: Selection,
    pub definitions: usize,
    pub occurrences: usize,
    pub excluded: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Scope {
    Requested(Selection),
    Resolved(Chosen),
}

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum State {
    Planned {
        artifact: (),
    },
    Written {
        artifact: Written,
    },
    Refused {
        #[serde(flatten)]
        refusal: Refusal,
        artifact: (),
    },
}

#[derive(Debug, Serialize)]
struct Written {
    bytes: usize,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Source<'a> {
    Session(&'a Inventory),
    Refused(Box<Inventory>),
}

impl Source<'_> {
    fn inventory(&self) -> &Inventory {
        match self {
            Self::Session(source) => source,
            Self::Refused(source) => source,
        }
    }
}

/// The feruscad.exchange version 1 report
#[derive(Debug, Serialize)]
pub struct Report<'a> {
    schema: &'static str,
    version: u8,
    #[serde(flatten)]
    state: State,
    source: Option<Source<'a>>,
    selection: Option<Scope>,
    target: Option<Target>,
    transfers: Vec<Transfer>,
    checks: Checks,
}

#[derive(Debug, Serialize)]
struct Checks {
    output_readback: &'static str,
    design_requirements: &'static str,
}

impl<'a> Report<'a> {
    pub(crate) fn planned(
        source: &'a Inventory,
        chosen: Chosen,
        target: Target,
        transfers: Vec<Transfer>,
    ) -> Self {
        Self {
            schema: "feruscad.exchange",
            version: 1,
            state: State::Planned { artifact: () },
            source: Some(Source::Session(source)),
            selection: Some(Scope::Resolved(chosen)),
            target: Some(target),
            transfers,
            checks: Checks {
                output_readback: "not_run",
                design_requirements: "not_run",
            },
        }
    }

    pub(crate) fn written(mut self, bytes: usize) -> Self {
        self.state = State::Written {
            artifact: Written { bytes },
        };
        self.checks.output_readback = "passed";
        self
    }

    /// Report a failure before publication, including the input evidence when available
    pub fn refused(
        source: Option<&'a Inventory>,
        selection: Option<Selection>,
        target: Option<Target>,
        error: ExchangeError,
    ) -> Self {
        let (source, refusal) = match error {
            ExchangeError::Refused(reason) => (source.map(Source::Session), reason),
            ExchangeError::Budget(limit) => (source.map(Source::Session), limit.into()),
            ExchangeError::InvalidSource { reason, inventory } => {
                (Some(Source::Refused(inventory)), reason)
            }
        };
        let transfers = source
            .as_ref()
            .map(|s| s.inventory().transfers.clone())
            .unwrap_or_default();
        #[cfg(feature = "inventor")]
        let transfers = if matches!(target, Some(Target::Ipt)) {
            transfers
                .into_iter()
                .chain(crate::inventor::notices(Outcome::Missing))
                .collect()
        } else {
            transfers
        };
        let output_readback = if matches!(refusal, Refusal::ReadbackFailed { .. }) {
            "failed"
        } else {
            "not_run"
        };
        Self {
            schema: "feruscad.exchange",
            version: 1,
            state: State::Refused {
                refusal,
                artifact: (),
            },
            source,
            selection: selection.map(Scope::Requested),
            target,
            transfers,
            checks: Checks {
                output_readback,
                design_requirements: "not_run",
            },
        }
    }

    /// Items left out of an explicitly resolved selection
    pub fn excluded(&self) -> &[String] {
        match &self.selection {
            Some(Scope::Resolved(scope)) => &scope.excluded,
            _ => &[],
        }
    }

    pub(crate) fn record(&mut self, transfers: Vec<Transfer>) {
        self.transfers.extend(transfers);
    }

    /// Properties and losses in input order
    pub fn transfers(&self) -> &[Transfer] {
        &self.transfers
    }
}
