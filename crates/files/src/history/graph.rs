//! One picture of how a model was made, for everything that reads it
//!
//! A [`History`](super::History) of recorded steps and a
//! [`ParametricModel`](super::parametric::ParametricModel) both give a [`FeatureGraph`]: the steps in
//! their order with their sizes, which step needs which, the sketches, and which step made each face
//! and edge of the finished solid. Every step and every rule says where the knowledge about it comes
//! from, and [`FeatureGraph::transfers`] lists what did not get there as it was
//!
//! It is a report and no definition: nothing reads it back, and nothing builds a solid from it. Splines
//! without a description, finished surfaces and the settings of a step can be missing in it, so whoever
//! wants to build the part again needs the model or its files

mod faces;
mod overlap;
mod planned;
mod recorded;

use std::sync::Arc;

use feruscad_kernel::{InspectError, Placement, Solid};
use serde::Serialize;

use super::History;
use super::parametric::{ParametricModel, Rebuilt, WrittenOutput};
use super::{IntentKind, Origin, Outcome, Transfer};

/// The name of the format in the text
const FORMAT: &str = "feruscad-features";

/// Goes up when a reader of an older text would misread a newer one
const VERSION: u32 = 1;

/// A report about the steps of a model with what connects them
///
/// It can be written and not read, on purpose. Lengths are in mm and angles in degrees
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FeatureGraph {
    /// Its name
    pub name: String,
    /// Named sizes with their equations. Recorded steps have none
    pub parameters: Vec<GraphParameter>,
    /// The parts with their steps
    pub parts: Vec<GraphPart>,
    /// Where the parts go
    pub occurrences: Vec<GraphOccurrence>,
    /// What holds the occurrences together
    pub mates: Vec<GraphMate>,
    /// What the parts have to do, with what is known about it for the model as it is
    pub requirements: Vec<GraphRequirement>,
    /// What nobody knows about the model, and what is known in part
    pub transfers: Vec<GraphTransfer>,
    /// The files that were written from it, each with what became of everything
    pub outputs: Vec<GraphOutput>,
}

/// A solid with the steps that were recorded while it was made
#[derive(Clone, Copy, Debug)]
pub struct RecordedSolid<'a> {
    /// Its name
    pub name: &'a str,
    /// Where it goes
    pub place: Placement,
    /// The finished solid where it was made
    pub solid: &'a Arc<Solid>,
    /// Its steps
    pub history: &'a History,
}

/// A named size
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphParameter {
    /// Its id, which stays when it gets another name
    pub id: String,
    /// Its name
    pub name: String,
    /// Its value now
    pub value: f64,
    /// The usual unit of what it measures, such as `mm` or `deg`. Empty for a plain number
    pub unit: String,
    /// Its equation. None for a plain number
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// The parameters in its equation
    pub needs: Vec<String>,
}

/// A part with its steps
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphPart {
    /// Its id. Recorded solids have none
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its name
    pub name: String,
    /// The owning part name when this entry is a named body of a part
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The body name within the owning part when distinct or part of a multi-body part
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Its steps, each after all those that it needs. The last one gives the part
    pub features: Vec<GraphFeature>,
    /// The faces of the finished solid
    pub faces: Vec<GraphFace>,
    /// The edges between them
    pub edges: Vec<GraphEdge>,
}

/// A step of a part
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphFeature {
    /// Its id. Recorded steps have none, and their names count from the start of the history
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its name in the part. A later step never changes the names of those before it
    pub name: String,
    /// What it does
    pub kind: FeatureKind,
    /// `authored`, `imported`, `inferred` or `generated`
    pub origin: &'static str,
    /// The steps whose result it works on, the base first
    pub needs: Vec<String>,
    /// The faces of earlier steps that it lies on or works on
    pub on: Vec<GraphFaceName>,
    /// Its own sizes
    pub sizes: Vec<GraphSize>,
    /// Where it goes: x, y and z of the frame and its origin. None for a step without a place of its
    /// own
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[f64; 12]>,
    /// What it pushes or turns
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sketch: Option<GraphSketch>,
    /// Why nothing more is known about it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The kinds of steps
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it")]
pub enum FeatureKind {
    Mechanical,
    Block,
    Cylinder,
    Cone,
    Ball,
    Ring,
    Loft,
    Pipe,
    Hull,
    Mirror,
    Resize,
    Shell,
    Hollow,
    Offset,
    /// A sketch pushed along its normal
    Prism,
    /// A sketch turned around an axis
    Turned,
    Cut,
    Join,
    Common,
    /// A sketch pushed out of a plane or a face, and joined
    Pad,
    /// A sketch pushed into a plane or a face, and cut
    Pocket,
    Fillet,
    Chamfer,
    Move,
    /// Repeated bodies or tools
    Pattern,
    /// Finished faces from a file
    Imported,
    /// Finished faces of a step without a description
    Fixed,
}

/// A size of a step
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphSize {
    /// What it is, such as `radius`
    pub name: String,
    /// Its value now
    pub value: f64,
    /// The usual unit of what it measures, such as `mm` or `deg`. Empty for a plain number
    pub unit: String,
    /// What it follows from. None for a plain number
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
}

/// A sketch with its rules
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphSketch {
    /// Its id. Recorded ones have none
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its lines, circles and arcs, the one around the material first
    pub elements: Vec<GraphElement>,
    /// Its rules
    pub constraints: Vec<GraphConstraint>,
    /// In how many ways it can still move
    pub freedom: usize,
}

/// A line of a sketch in the coordinates of its plane
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum GraphElement {
    RoundedRectangle {
        name: String,
        center: [f64; 2],
        width: f64,
        height: f64,
        radius: f64,
    },
    Line {
        name: String,
        from: [f64; 2],
        to: [f64; 2],
    },
    Circle {
        name: String,
        center: [f64; 2],
        radius: f64,
    },
    /// Counterclockwise from one angle to a larger one, in degrees
    Arc {
        name: String,
        center: [f64; 2],
        radius: f64,
        from: f64,
        to: f64,
    },
    /// A B-spline that keeps its shape
    Spline {
        name: String,
        degree: usize,
        /// Each with its weight
        poles: Vec<[f64; 3]>,
    },
}

/// A rule of a sketch
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphConstraint {
    /// What it asks for
    pub kind: &'static str,
    /// Whether somebody said it (`authored`), it was read out of the drawing (`inferred`), or it is
    /// one of several sizes that would say the same (`generated`)
    pub origin: &'static str,
    /// The elements or points that it is about, in the order that its kind needs
    pub of: Vec<String>,
    /// Its sizes, if it has any
    pub sizes: Vec<GraphSize>,
}

/// A name of a face that stays when sizes change
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct GraphFaceName {
    /// The step that made it
    pub feature: String,
    /// Which face of that step
    pub part: String,
}

/// A face of the finished solid
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphFace {
    /// `plane`, `cylinder`, `cone`, `sphere`, `torus`, `turned` or `free`
    pub surface: &'static str,
    /// The radius of a cylinder or a ball, or that of the tube of a ring
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// In mm²
    pub area: f64,
    /// A place in its middle, which can lie beside a bent face
    pub center: [f64; 3],
    /// Every step that made a part of it. Several where faces of steps are flush, and none where
    /// nobody can tell
    pub names: Vec<GraphFaceName>,
}

/// An edge of the finished solid
///
/// The names of both faces are its name, as edges have no better one
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct GraphEdge {
    /// The faces on both sides, by their place in [`GraphPart::faces`]
    pub between: [usize; 2],
    /// `line`, `circle` or `other`
    pub kind: &'static str,
    /// In mm
    pub length: f64,
}

/// A part at a place
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphOccurrence {
    /// Its id. A part without occurrences is there once, as itself
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its name
    pub name: String,
    /// The part
    pub part: String,
    /// Where it goes: x, y and z of the frame and its origin
    pub place: [f64; 12],
    /// Whether it stands still
    pub is_held: bool,
}

/// A mate between faces of two occurrences
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphMate {
    /// Its id
    pub id: String,
    /// Its name
    pub name: String,
    /// `coincident`, `concentric`, `distance` or `angle`
    pub kind: &'static str,
    /// The occurrence that stays, and its face
    pub stays: (String, GraphFaceName),
    /// The occurrence that moves, and its face
    pub moves: (String, GraphFaceName),
    /// Its gap or angle, if it has one
    pub sizes: Vec<GraphSize>,
}

/// Something that the model has to keep to
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GraphRequirement {
    /// Its id
    pub id: String,
    /// Its name
    pub name: String,
    /// `functional` or `manufacturing`
    pub purpose: &'static str,
    /// Why it is there
    pub reason: String,
    /// What is measured, or that somebody outside has to say it
    pub check: String,
    /// `unchecked`, `measured`, `declared`, `claimed`, `failed` or `invalidated`. None of them verifies a design
    pub status: &'static str,
    /// Who said so, what is wrong, or which change took the verdict away
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What became of one piece of knowledge
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GraphTransfer {
    /// The kind of knowledge, such as `equations`
    pub what: &'static str,
    /// The id of what it is about, if that has one
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Its name
    pub of: String,
    /// Where it came from: `authored`, `imported`, `inferred` or `generated`
    pub origin: &'static str,
    /// `preserved`, `translated`, `approximated`, `fixed`, `unsupported`, `missing` or `invalidated`
    pub outcome: &'static str,
    /// Why, for a person
    pub why: String,
}

/// A file that was written from the model
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GraphOutput {
    /// Its id
    pub id: String,
    /// Its name
    pub name: String,
    /// `step_ap214`, `step_ap242` or `fcstd`
    pub format: &'static str,
    /// What became of each thing in the model
    pub transfers: Vec<GraphTransfer>,
}

impl GraphTransfer {
    fn new(own: &Transfer, model: &ParametricModel) -> Self {
        let id = own.of.to_string();
        Self {
            of: model.name_of(own.of).unwrap_or_else(|| id.clone()),
            id: Some(id),
            what: own.what.as_str(),
            origin: own.origin.as_str(),
            outcome: own.outcome.as_str(),
            why: own.why.clone(),
        }
    }

    /// One about recorded steps, which have no ids
    fn recorded(what: IntentKind, of: &str, origin: Origin, outcome: Outcome, why: &str) -> Self {
        Self {
            what: what.as_str(),
            id: None,
            of: of.into(),
            origin: origin.as_str(),
            outcome: outcome.as_str(),
            why: why.into(),
        }
    }
}

#[derive(Serialize)]
struct Written<'a> {
    format: &'static str,
    version: u32,
    /// So that nobody takes the text for something to build a part from
    purpose: &'static str,
    unit: &'static str,
    #[serde(flatten)]
    graph: &'a FeatureGraph,
}

impl FeatureGraph {
    /// The recorded steps of some solids
    ///
    /// Moves are no steps of their own: every step lies where it goes, in its final size. Recorded
    /// steps have sizes and no equations, and the graph says so
    pub fn of_solids<'a>(
        name: &str,
        solids: impl IntoIterator<Item = RecordedSolid<'a>>,
    ) -> Result<Self, InspectError> {
        recorded::graph(name, solids)
    }

    /// A parametric model with the solids that it gives now, and the files that were written from it
    pub fn of_model(built: &Rebuilt, written: &[WrittenOutput]) -> Result<Self, InspectError> {
        planned::graph(built, written)
    }

    /// The graph as JSON text, which starts with `format`, `version` and `purpose`
    pub fn to_json(&self) -> serde_json::Result<String> {
        let written = Written {
            format: FORMAT,
            version: VERSION,
            purpose: "report",
            unit: "mm",
            graph: self,
        };
        serde_json::to_string_pretty(&written)
    }

    /// The step with this name in a part
    pub fn feature(&self, part: &str, name: &str) -> Option<&GraphFeature> {
        let part = self.parts.iter().find(|own| own.name == part)?;
        part.features.iter().find(|own| own.name == name)
    }
}

impl GraphPart {
    /// The faces of the finished solid that no step owns up to
    pub fn nameless_faces(&self) -> usize {
        self.faces.iter().filter(|own| own.names.is_empty()).count()
    }
}
