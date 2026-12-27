//! Versioned evidence for inspection, planning, execution and refusal

use feruscad_files::SvgLook;
use feruscad_kernel::Limit;
use serde::{Serialize, Serializer};
use serde_json::json;
use thiserror::Error;

use crate::{Inventory, Selection, Target};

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
    /// A STEP repair requires explicit acceptance
    #[error("the selected STEP geometry needs a repair")]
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
        let value = match self {
            Self::Glb => json!({"format":"glb","geometry":"mesh","unit":"m","up":"y"}),
            Self::StlBinary => {
                json!({"format":"stl","encoding":"binary","unit":"mm","unitless":true,"up":"z"})
            }
            Self::Threemf => json!({"format":"3mf","geometry":"mesh","unit":"mm","up":"z"}),
            Self::Obj => {
                json!({"format":"obj","geometry":"mesh","unit":"mm","unitless":true,"up":"z"})
            }
            Self::Svg(look) => {
                json!({"format":"svg","unit":"mm","look":match look { SvgLook::Cut=>"cut", SvgLook::Picture=>"picture" }})
            }
            Self::Dxf => json!({"format":"dxf","unit":"mm"}),
        };
        value.serialize(serializer)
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

/// The feruscad.exchange version 1 report
#[derive(Debug, Serialize)]
pub struct Report<'a> {
    schema: &'static str,
    version: u8,
    #[serde(flatten)]
    state: State,
    source: Option<&'a Inventory>,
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
            source: Some(source),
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
        let refusal = match error {
            ExchangeError::Refused(reason) => reason,
            ExchangeError::Budget(limit) => limit.into(),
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
            transfers: source.map(|i| i.transfers.clone()).unwrap_or_default(),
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
