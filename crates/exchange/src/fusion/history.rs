//! Read-only records from the decoded design, independent of the active solids

use crate::{Inventory, Origin, Outcome, Transfer};
use cadmpeg_ir::{
    CadIr,
    design::{
        construction::{AnyConstruction, ConstructionInput, InputReference, ScalarDimension},
        container::Container,
        dimension::{Dimension, ParameterRef, RefTarget},
        edit::{DependencyEdgeKind, DependencyNode},
        expr::{Expression, ExpressionToken, format_unit, print},
        feature::{FeatureOperation, OperationFamily},
        names::{NativeName, NativeNameValue},
        ops::{
            shared::{JointConnector, JointKind, JointMotion, RunSides, Spacing, UpToFill},
            sketch::{
                AngleOperands, AngleSector, Contact, DistanceAxis, Operand, Planar, PlanarCurve,
                SketchConstraint, SketchPattern, SketchPatternAxis, SketchPatternDirection,
                SketchPatternLayout, SketchSpace, SlotKind, Spatial, SpatialCurve,
            },
        },
        options::{NativeOption, SymmetricMeasure},
        parameter::{DesignParameter, ParameterDefinition, ParameterValue},
        selection::{
            OccurrencePath, OrderedSelection, PickContext, Picks, PrincipalEntity, StepRef,
        },
        timeline::Timelines,
        units::ValueKind,
    },
    geometry::InlineCurve,
    physics::PhysicsTarget,
    report::export::FeatureOperationKind,
};
use eyre::{OptionExt, Result, ensure};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Saved Fusion design evidence, without evaluation or feature replay
#[derive(Debug, Clone, Serialize)]
pub struct FusionHistory {
    /// Named and anonymous dimensions and their definitions
    pub parameters: Vec<FusionParameter>,
    /// Planar sketches with their own entities and relations
    pub sketches: Vec<FusionSketch>,
    /// 3D spatial sketches with their own entities and relations
    pub spatial_sketches: Vec<FusionSketch>,
    /// Feature table in decoder order
    pub features: Vec<FusionFeature>,
    /// Feature order and rollback by product definition
    pub timelines: Vec<FusionTimeline>,
    /// Direct reads, including reads of earlier scope states, when within dependency limits
    pub dependencies: Option<Vec<FusionDependency>>,
    /// Assembly features that relate components
    pub joints: Vec<FusionJoint>,
    /// Roots of stored articulated systems
    pub articulations: Vec<FusionArticulation>,
}

/// A parameter and its separate cached value
#[derive(Debug, Clone, Serialize)]
pub struct FusionParameter {
    /// Parameter ID in this archive
    pub id: String,
    /// Product definition ID
    pub scope: String,
    /// Source name when present
    pub name: Option<String>,
    /// Definition without recomputation
    pub expression: FusionExpression,
    /// Cached value in canonical units for a known quantity
    pub value: Option<FusionValue>,
    /// Unit declared by the source, independent of the cache
    pub unit: Option<String>,
    /// Exponents of mm, kg, rad and s for a known numeric cache
    pub quantity: Option<[i8; 4]>,
    /// Evidence for the parameter record
    pub origin: Origin,
}

/// A cached parameter value
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionValue {
    /// Real quantity
    Number(f64),
    /// Whole number
    Integer(i64),
    /// Logical value
    Boolean(bool),
    /// Text value
    Text(String),
}

/// How a parameter gets its value
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum FusionExpression {
    /// A signed number in the expression's own unit
    Literal {
        /// Numeric part
        value: f64,
        /// Unit of the literal
        unit: String,
    },
    /// Translated nonliteral expression
    Formula {
        /// Canonical text with zero-based $i and @i placeholders
        text: String,
        /// Parameter targets for $i
        references: Vec<FusionReference>,
        /// Cached measurement values for @i, if available
        measures: Vec<Option<f64>>,
    },
    /// Untranslated source expression
    Source {
        /// Text and resolved references in source order
        tokens: Vec<FusionToken>,
        /// References without a known position
        unplaced: Vec<FusionReference>,
    },
    /// Reference dimension determined by geometry
    Driven,
    /// Assigned by a parameter program
    Assigned {
        /// Program ID
        program: String,
    },
    /// No definition supplied
    Unset,
}

/// A fragment of a source formula
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionToken {
    /// Uninterpreted text
    Text(String),
    /// Parameter binding
    Reference(FusionReference),
}

/// Target of a formula reference
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionReference {
    /// Parameter ID in this archive
    Parameter(String),
    /// Name in an unavailable document
    External {
        /// Product definition ID
        definition: String,
        /// Parameter name
        name: String,
    },
}

/// A planar or 3D sketch in the feature table
#[derive(Debug, Clone, Serialize)]
pub struct FusionSketch {
    /// Sketch ID
    pub id: String,
    /// Owning feature ID
    pub owner: String,
    /// Saved name when available
    pub name: Option<String>,
    /// Entity table in source order
    pub entities: Vec<FusionEntity>,
    /// Planar or 3D relations and dimensions
    pub constraints: Vec<FusionConstraint>,
    /// Evidence for the sketch
    pub origin: Origin,
}

/// A planar or 3D sketch entity
#[derive(Debug, Clone, Serialize)]
pub struct FusionEntity {
    /// Entity ID
    pub id: String,
    /// Curve type when there is a solved curve
    pub kind: Option<FusionCurve>,
    /// Whether this is construction geometry, if stated
    pub construction: Option<bool>,
    /// Evidence for the entity
    pub origin: Origin,
}

/// Solved geometry of a planar or 3D sketch entity
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionCurve {
    /// Point
    Point,
    /// Line segment
    Line,
    /// Unbounded line
    InfiniteLine,
    /// Full circle
    Circle,
    /// Circular arc
    Arc,
    /// Ellipse or part of one
    Ellipse,
    /// Parabolic curve
    Parabola,
    /// Hyperbolic curve
    Hyperbola,
    /// Spline
    Nurbs,
    /// Polyline curve
    Polyline,
    /// Nonplanar result of a derived entity
    Spatial,
}

/// Sketch coordinate frame origin, axis or plane
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionPrincipal {
    /// XY plane
    XyPlane,
    /// XZ plane
    XzPlane,
    /// YZ plane
    YzPlane,
    /// X axis
    XAxis,
    /// Y axis
    YAxis,
    /// Z axis
    ZAxis,
    /// Origin point
    Origin,
    /// Whole coordinate frame
    Frame,
}

/// Target referenced by a sketch constraint
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionOperand {
    /// Sketch entity ID
    Entity(String),
    /// Sketch frame origin, axis or plane
    Frame(FusionPrincipal),
    /// Model geometry selection outside the sketch
    Model,
}

/// Measurement axis of a sketch distance dimension
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionDistanceAxis {
    /// Euclidean distance
    Aligned,
    /// Signed distance along the sketch X axis
    Horizontal,
    /// Signed distance along the sketch Y axis
    Vertical,
    /// Distance measured parallel to an operand
    Along(FusionOperand),
}

/// Sector measured by a sketch angle dimension
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionAngleSector {
    /// Non-reflex angle
    Minor,
    /// Reflex angle
    Major,
    /// Directed angle from the first operand to the second
    Directed {
        /// Whether the second operand direction is reversed
        second_reversed: bool,
        /// Whether the angle sweeps clockwise about the sketch normal
        clockwise: bool,
    },
    /// Unclassified source sector
    Native(String),
}

/// Symmetric run measurement mode for a sketch pattern
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionSymmetricMeasure {
    /// Value measures each side
    PerSide,
    /// Value measures total extent across both sides
    Total,
}

/// Spacing specification for one sketch pattern run
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionPatternSpacing {
    /// Count and step between neighbors
    Pitch {
        /// Number of instances including seed
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<FusionDimension<u32>>,
        /// Step in mm or radians
        #[serde(skip_serializing_if = "Option::is_none")]
        pitch: Option<FusionDimension>,
    },
    /// Count and total span from first to last instance
    Span {
        /// Number of instances including seed
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<FusionDimension<u32>>,
        /// Total span in mm or radians
        #[serde(skip_serializing_if = "Option::is_none")]
        span: Option<FusionDimension>,
    },
    /// Step and total span with derived count
    PitchSpan {
        /// Step in mm or radians
        #[serde(skip_serializing_if = "Option::is_none")]
        pitch: Option<FusionDimension>,
        /// Total span in mm or radians
        #[serde(skip_serializing_if = "Option::is_none")]
        span: Option<FusionDimension>,
    },
    /// Count spread over the whole turn or path
    Fit {
        /// Number of instances including seed
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<FusionDimension<u32>>,
    },
    /// Linear run filled up to a reference
    UpTo {
        /// Instance count when fill is by count
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<FusionDimension<u32>>,
        /// Step when fill is by pitch
        #[serde(skip_serializing_if = "Option::is_none")]
        pitch: Option<FusionDimension>,
        /// Stop offset short of the reference
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<FusionDimension>,
    },
    /// Explicit per-neighbor spacing list
    List(Vec<Option<FusionDimension>>),
    /// Unclassified source spacing
    Native(String),
}

/// Where a sketch pattern run places instances relative to its seed
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionPatternSides {
    /// Along the run direction
    One,
    /// Against the run direction
    Against,
    /// Mirrored onto both sides
    Symmetric {
        /// How the stored count is measured
        #[serde(skip_serializing_if = "Option::is_none")]
        count: Option<FusionSymmetricMeasure>,
        /// How the stored extent is measured
        #[serde(skip_serializing_if = "Option::is_none")]
        extent: Option<FusionSymmetricMeasure>,
    },
    /// Separate reverse arm with its own spacing
    Reverse(Box<FusionPatternSpacing>),
}

/// Direction of one linear sketch pattern axis
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionPatternDirection {
    /// Along a sketch entity, frame axis or model pick
    Along {
        /// Line or axis operand
        line: FusionOperand,
        /// Whether the run goes opposite the line direction
        #[serde(skip_serializing_if = "Option::is_none")]
        reversed: Option<bool>,
    },
    /// Angle from the sketch X axis in radians
    Angle(FusionDimension),
}

/// One axis of a linear sketch pattern
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FusionPatternAxis {
    /// Direction when stated
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<FusionPatternDirection>,
    /// Count and step or span
    pub spacing: FusionPatternSpacing,
    /// Side placement mode when stated
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sides: Option<FusionPatternSides>,
}

/// Layout of a sketch pattern constraint
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionPatternLayout {
    /// One or two linear directions
    Linear {
        /// Directions in source order
        directions: Vec<FusionPatternAxis>,
    },
    /// Circular turn about a center
    Circular {
        /// Center point or frame operand
        center: FusionOperand,
        /// Angular count and spacing
        spacing: FusionPatternSpacing,
        /// Side placement mode when stated
        #[serde(skip_serializing_if = "Option::is_none")]
        sides: Option<FusionPatternSides>,
    },
    /// Unclassified source layout
    Native(String),
}

/// One generated instance of a sketch pattern
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FusionPatternInstance {
    /// Instance grid coordinates
    pub index: Vec<i32>,
    /// Generated entity IDs in seed order
    pub entities: Vec<String>,
    /// Whether this instance is suppressed
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<bool>,
}

/// Layout and generated instances of a sketch pattern constraint
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FusionSketchPattern {
    /// Pattern layout and driving parameters
    pub layout: FusionPatternLayout,
    /// Generated instances and their entity IDs
    pub instances: Vec<FusionPatternInstance>,
}

/// Scalar or composite value carried by a native sketch relation
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionScalarValue {
    /// Length in mm
    Length(FusionDimension),
    /// Angle in radians
    Angle(FusionDimension),
    /// Dimensionless ratio or arc-length fraction
    Ratio(FusionDimension),
    /// Surface UV coordinates
    Uv {
        /// U parameter
        u: FusionDimension,
        /// V parameter
        v: FusionDimension,
    },
    /// Point coordinates in mm
    Position {
        /// X coordinate
        x: FusionDimension,
        /// Y coordinate
        y: FusionDimension,
        /// Z coordinate
        z: FusionDimension,
    },
    /// Direction or axis components
    Components {
        /// X component
        x: FusionDimension,
        /// Y component
        y: FusionDimension,
        /// Z component
        z: FusionDimension,
    },
    /// Plane coefficients ax + by + cz = d
    PlaneEquation {
        /// X coefficient
        a: FusionDimension,
        /// Y coefficient
        b: FusionDimension,
        /// Z coefficient
        c: FusionDimension,
        /// Constant term in mm
        d: FusionDimension,
    },
    /// Curve parameter-range fraction
    ParameterRatio(FusionDimension),
}

/// A sketch relation or dimension with its typed operands
#[derive(Debug, Clone, Serialize)]
pub struct FusionConstraint {
    /// Constraint ID
    pub id: String,
    /// Saved name when available
    pub name: Option<String>,
    /// Relation type or native relation name
    pub kind: String,
    /// Operands referenced by the relation, including sketch entities, frame picks and model picks
    pub operands: Vec<FusionOperand>,
    /// Driving dimension for a supported dimensional relation
    pub dimension: Option<FusionDimension>,
    /// Measurement axis for a distance or linear diameter dimension
    #[serde(skip_serializing_if = "Option::is_none")]
    pub along: Option<FusionDistanceAxis>,
    /// Whether a linear distance is doubled across a centerline (diameter)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doubled: Option<bool>,
    /// Measured sector for an angle dimension
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sector: Option<FusionAngleSector>,
    /// Pattern layout and instances for a sketch pattern constraint
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<FusionSketchPattern>,
    /// Typed values carried by a native sketch relation
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<FusionScalarValue>,
    /// Evidence for the relation
    pub origin: Origin,
}

/// Binding of a dimension or flag
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionDimension<T = f64> {
    /// Value in mm, radians or scalar units, or a logical flag
    Literal(T),
    /// Parameter ID
    Parameter(String),
    /// Parameter ID whose value is negated or inverted
    Negated(String),
}

/// An operation in the feature table
#[derive(Debug, Clone, Serialize)]
pub struct FusionFeature {
    /// Feature ID used in timelines and dependencies
    pub id: String,
    /// Display name when available
    pub name: Option<String>,
    /// Product definition under which the feature is listed, if known
    pub component: Option<String>,
    /// Suppression flag or parameter binding when stated
    pub suppressed: Option<FusionDimension<bool>>,
    /// Operation family or native type
    pub operation: FusionOperation,
    /// Evidence for the feature
    pub origin: Origin,
}

/// How much is known about an operation
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "name")]
pub enum FusionOperation {
    /// Identified operation family
    Typed(String),
    /// Family identified but operation incomplete
    Unresolved(String),
    /// Native operation name
    Native(String),
    /// Geometry defines the feature
    Stored,
}

/// Saved feature order in one product definition
#[derive(Debug, Clone, Serialize)]
pub struct FusionTimeline {
    /// Product definition ID
    pub scope: String,
    /// Steps in traversal order
    pub steps: Vec<FusionStep>,
    /// Missing or repeated members found during traversal
    pub problems: Vec<String>,
}

/// One feature in a timeline
#[derive(Debug, Clone, Serialize)]
pub struct FusionStep {
    /// Feature ID
    pub feature: String,
    /// Immediate container ID
    pub container: String,
    /// Zero-based slot in an ordered container
    pub ordinal: Option<usize>,
    /// Excluded by this container's rollback or an ancestor's
    pub rolled_back: bool,
}

/// Direct dependency between two design records
#[derive(Debug, Clone, Serialize)]
pub struct FusionDependency {
    /// Record that reads another record
    pub reader: FusionNode,
    /// Record being read
    pub target: FusionNode,
    /// Source of this dependency
    pub via: FusionRead,
    /// Stated reference or inferred state dependency
    pub origin: Origin,
}

/// Record or model state at one end of a dependency
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionNode {
    /// Parameter ID
    Parameter(String),
    /// Feature ID
    Feature(String),
    /// Earlier model state of a product definition scope
    State(String),
}

/// How a design record reads another
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionRead {
    /// Formula reference
    Expression,
    /// Feature or sketch reference
    Feature,
    /// Configuration or occurrence override
    Override,
    /// Parameter program
    Program,
    /// Read of a model state
    State,
    /// Unclassified read
    Unknown,
}

/// Component or occurrence referenced by a joint or rigid group
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum FusionJointMember {
    /// Path of occurrence IDs from the owning product definition
    Occurrence(Vec<String>),
    /// Path of occurrence IDs resolved through an enclosing assembly definition
    InContext {
        /// Enclosing assembly product definition ID where `path` starts
        assembly: String,
        /// Path of occurrence IDs from `assembly`
        path: Vec<String>,
    },
    /// Product definition ID referenced without an occurrence path
    Definition(String),
    /// Owning product definition itself
    Owner,
    /// Unresolved target kept with its native name when the source stored one
    Unresolved(Option<String>),
}

/// A joint, as-built joint, mate or rigid group
#[derive(Debug, Clone, Serialize)]
pub struct FusionJoint {
    /// Feature ID
    pub feature: String,
    /// Motion, relation or native kind, if known
    pub kind: String,
    /// Connected occurrences or definitions referenced by the joint or rigid group
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<FusionJointMember>,
    /// Evidence for the feature
    pub origin: Origin,
}

/// A stored articulation with a model root
#[derive(Debug, Clone, Serialize)]
pub struct FusionArticulation {
    /// Articulation ID
    pub id: String,
    /// Target of the articulation
    pub root: FusionRoot,
    /// Evidence for this articulation
    pub origin: Origin,
}

/// Model entity at the root of an articulation
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionRoot {
    /// Body ID
    Body(String),
    /// Occurrence ID
    Occurrence(String),
    /// Product definition ID
    Definition(String),
}

fn origin(stated: bool) -> Origin {
    if stated {
        Origin::Imported
    } else {
        Origin::Inferred
    }
}

fn reference(r: &ParameterRef) -> FusionReference {
    match &r.target {
        RefTarget::Parameter(id) => FusionReference::Parameter(id.as_str().into()),
        RefTarget::External { definition, name } => FusionReference::External {
            definition: definition.as_str().into(),
            name: name.as_str().into(),
        },
    }
}

fn parameter(p: &DesignParameter, remaining: &mut usize) -> Result<FusionParameter> {
    // the formula printer uses a linear search for every reference
    if let Some(expression) = p.definition.expression() {
        let limit = (*remaining).min(1024);
        let count = match expression {
            Expression::Neutral(tree) => {
                let mut pending = vec![&tree.0];
                let mut count = 0;
                while let Some(node) = pending.pop() {
                    count += 1;
                    for operand in node.operands() {
                        ensure!(pending.len() + count < limit, "formula size limit");
                        pending.push(operand);
                    }
                }
                count
            }
            Expression::Source {
                tokens, unplaced, ..
            } => tokens.len() + unplaced.len(),
        };
        ensure!(count <= limit, "formula size limit");
        *remaining -= count;
    }
    let expression = match &p.definition {
        ParameterDefinition::Driven => FusionExpression::Driven,
        ParameterDefinition::Assigned(id) => FusionExpression::Assigned {
            program: id.as_str().into(),
        },
        ParameterDefinition::Unset => FusionExpression::Unset,
        ParameterDefinition::Expression(Expression::Neutral(tree)) => {
            if let Some((value, unit)) = tree.0.as_literal() {
                FusionExpression::Literal {
                    value,
                    unit: format_unit(unit),
                }
            } else {
                let wire = print(&tree.0)?;
                FusionExpression::Formula {
                    text: wire.text,
                    references: wire.refs.iter().map(reference).collect(),
                    measures: wire
                        .measures
                        .iter()
                        .map(|m| m.cached.map(|v| v.get()))
                        .collect(),
                }
            }
        }
        ParameterDefinition::Expression(Expression::Source {
            tokens, unplaced, ..
        }) => FusionExpression::Source {
            tokens: tokens
                .iter()
                .map(|t| match t {
                    ExpressionToken::Text(text) => FusionToken::Text(text.clone()),
                    ExpressionToken::Reference(r) => FusionToken::Reference(reference(r)),
                })
                .collect(),
            unplaced: unplaced.iter().map(reference).collect(),
        },
    };
    Ok(FusionParameter {
        id: p.id.as_str().into(),
        scope: p.scope.as_str().into(),
        name: p.name.as_ref().map(|s| s.as_str().into()),
        expression,
        unit: p.unit.as_ref().map(format_unit),
        quantity: match p.kind {
            Some(ValueKind::Quantity(q)) => Some([q.length, q.mass, q.angle, q.time]),
            _ => None,
        },
        value: p.value.as_ref().map(|v| match v {
            ParameterValue::Number(n) => FusionValue::Number(n.get()),
            ParameterValue::Integer(n) => FusionValue::Integer(*n),
            ParameterValue::Boolean(b) => FusionValue::Boolean(*b),
            ParameterValue::Text(s) => FusionValue::Text(s.clone()),
        }),
        origin: origin(p.native_ref.is_some()),
    })
}

fn planar_curve(c: &PlanarCurve) -> FusionCurve {
    match c {
        PlanarCurve::Point(_) => FusionCurve::Point,
        PlanarCurve::Line { .. } => FusionCurve::Line,
        PlanarCurve::InfiniteLine { .. } => FusionCurve::InfiniteLine,
        PlanarCurve::Circle { .. } => FusionCurve::Circle,
        PlanarCurve::Arc { .. } => FusionCurve::Arc,
        PlanarCurve::Ellipse { .. } => FusionCurve::Ellipse,
        PlanarCurve::Parabola { .. } => FusionCurve::Parabola,
        PlanarCurve::Hyperbola { .. } => FusionCurve::Hyperbola,
        PlanarCurve::Nurbs(_) => FusionCurve::Nurbs,
        PlanarCurve::Spatial(_) => FusionCurve::Spatial,
    }
}

fn inline_curve(c: &InlineCurve, bounded: bool) -> FusionCurve {
    match c {
        InlineCurve::Line(_) => {
            if bounded {
                FusionCurve::Line
            } else {
                FusionCurve::InfiniteLine
            }
        }
        InlineCurve::Circle(_) => {
            if bounded {
                FusionCurve::Arc
            } else {
                FusionCurve::Circle
            }
        }
        InlineCurve::Ellipse(_) => FusionCurve::Ellipse,
        InlineCurve::Parabola(_) => FusionCurve::Parabola,
        InlineCurve::Hyperbola(_) => FusionCurve::Hyperbola,
        InlineCurve::Nurbs(_) => FusionCurve::Nurbs,
        InlineCurve::Polyline(_) => FusionCurve::Polyline,
        InlineCurve::Transformed { basis, .. } => inline_curve(basis, bounded),
    }
}

fn spatial_curve(c: &SpatialCurve) -> FusionCurve {
    match c {
        SpatialCurve::Point(_) => FusionCurve::Point,
        SpatialCurve::Bounded(b) => inline_curve(&b.carrier, b.range.is_some()),
    }
}

fn dimension<T, U>(d: &Dimension<T>, literal: impl FnOnce(&T) -> U) -> FusionDimension<U> {
    match d {
        Dimension::Literal(n) => FusionDimension::Literal(literal(n)),
        Dimension::Parameter(id) => FusionDimension::Parameter(id.as_str().into()),
        Dimension::Negated(id) => FusionDimension::Negated(id.as_str().into()),
    }
}

fn principal(p: PrincipalEntity) -> FusionPrincipal {
    match p {
        PrincipalEntity::XyPlane => FusionPrincipal::XyPlane,
        PrincipalEntity::XzPlane => FusionPrincipal::XzPlane,
        PrincipalEntity::YzPlane => FusionPrincipal::YzPlane,
        PrincipalEntity::XAxis => FusionPrincipal::XAxis,
        PrincipalEntity::YAxis => FusionPrincipal::YAxis,
        PrincipalEntity::ZAxis => FusionPrincipal::ZAxis,
        PrincipalEntity::Origin => FusionPrincipal::Origin,
        PrincipalEntity::Frame => FusionPrincipal::Frame,
    }
}

fn operand<S: SketchSpace>(
    o: &Operand<S>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionOperand {
    match o {
        Operand::Entity(id) => FusionOperand::Entity(entity_id(id).into()),
        Operand::Frame(p) => FusionOperand::Frame(principal(*p)),
        Operand::Model(_) => FusionOperand::Model,
    }
}

fn operands<'a, S: SketchSpace + 'a>(
    items: impl IntoIterator<Item = &'a Operand<S>>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> Vec<FusionOperand> {
    items
        .into_iter()
        .map(|item| operand(item, entity_id))
        .collect()
}

fn contact_operands<S: SketchSpace>(
    contact: &Option<Contact<S>>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> Vec<FusionOperand> {
    match contact {
        None => Vec::new(),
        Some(Contact::Via(p)) => vec![FusionOperand::Entity(entity_id(p).into())],
        Some(Contact::Ends([a, b])) => vec![
            FusionOperand::Entity(entity_id(a).into()),
            FusionOperand::Entity(entity_id(b).into()),
        ],
    }
}

fn distance_axis<S: SketchSpace>(
    axis: &DistanceAxis<S>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionDistanceAxis {
    match axis {
        DistanceAxis::Aligned => FusionDistanceAxis::Aligned,
        DistanceAxis::Horizontal => FusionDistanceAxis::Horizontal,
        DistanceAxis::Vertical => FusionDistanceAxis::Vertical,
        DistanceAxis::Along(op) => FusionDistanceAxis::Along(operand(op, entity_id)),
    }
}

fn angle_sector(sector: &AngleSector) -> FusionAngleSector {
    match sector {
        AngleSector::Minor => FusionAngleSector::Minor,
        AngleSector::Major => FusionAngleSector::Major,
        AngleSector::Directed {
            second_reversed,
            clockwise,
        } => FusionAngleSector::Directed {
            second_reversed: *second_reversed,
            clockwise: *clockwise,
        },
        AngleSector::Native(name) => FusionAngleSector::Native(name.as_str().into()),
    }
}

fn symmetric_measure(m: SymmetricMeasure) -> FusionSymmetricMeasure {
    match m {
        SymmetricMeasure::PerSide => FusionSymmetricMeasure::PerSide,
        SymmetricMeasure::Total => FusionSymmetricMeasure::Total,
    }
}

fn pattern_spacing<Q>(s: &Spacing<Q>, value: impl Copy + Fn(&Q) -> f64) -> FusionPatternSpacing {
    match s {
        Spacing::Pitch { count, pitch } => FusionPatternSpacing::Pitch {
            count: count.as_ref().map(|d| dimension(d, |n| *n)),
            pitch: pitch.as_ref().map(|d| dimension(d, value)),
        },
        Spacing::Span { count, span } => FusionPatternSpacing::Span {
            count: count.as_ref().map(|d| dimension(d, |n| *n)),
            span: span.as_ref().map(|d| dimension(d, value)),
        },
        Spacing::PitchSpan { pitch, span } => FusionPatternSpacing::PitchSpan {
            pitch: pitch.as_ref().map(|d| dimension(d, value)),
            span: span.as_ref().map(|d| dimension(d, value)),
        },
        Spacing::Fit { count } => FusionPatternSpacing::Fit {
            count: count.as_ref().map(|d| dimension(d, |n| *n)),
        },
        Spacing::UpTo {
            reference: _,
            fill,
            offset,
            from: _,
        } => {
            let (count, pitch) = match fill {
                Some(UpToFill::Count(c)) => (Some(dimension(c, |n| *n)), None),
                Some(UpToFill::Pitch(p)) => (None, Some(dimension(p, value))),
                None => (None, None),
            };
            FusionPatternSpacing::UpTo {
                count,
                pitch,
                offset: offset.as_ref().map(|d| dimension(d, value)),
            }
        }
        Spacing::List(items) => FusionPatternSpacing::List(
            items
                .iter()
                .map(|item| item.as_ref().map(|d| dimension(d, value)))
                .collect(),
        ),
        Spacing::Native(name) => FusionPatternSpacing::Native(name.as_str().into()),
    }
}

fn pattern_sides<Q>(sides: &RunSides<Q>, value: impl Copy + Fn(&Q) -> f64) -> FusionPatternSides {
    match sides {
        RunSides::One => FusionPatternSides::One,
        RunSides::Against => FusionPatternSides::Against,
        RunSides::Symmetric { count, extent } => FusionPatternSides::Symmetric {
            count: count.map(symmetric_measure),
            extent: extent.map(symmetric_measure),
        },
        RunSides::Reverse(spacing) => {
            FusionPatternSides::Reverse(Box::new(pattern_spacing(spacing, value)))
        }
    }
}

fn pattern_direction<S: SketchSpace>(
    dir: &SketchPatternDirection<S>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionPatternDirection {
    match dir {
        SketchPatternDirection::Along { line, reversed } => FusionPatternDirection::Along {
            line: operand(line, entity_id),
            reversed: *reversed,
        },
        SketchPatternDirection::Angle(angle) => {
            FusionPatternDirection::Angle(dimension(angle, |a| a.get()))
        }
    }
}

fn pattern_axis<S: SketchSpace>(
    axis: &SketchPatternAxis<S>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionPatternAxis {
    FusionPatternAxis {
        direction: axis
            .direction
            .as_ref()
            .map(|d| pattern_direction(d, entity_id)),
        spacing: pattern_spacing(&axis.spacing, |l| l.get()),
        sides: axis.sides.as_ref().map(|s| pattern_sides(s, |l| l.get())),
    }
}

fn sketch_pattern<S: SketchSpace>(
    p: &SketchPattern<S>,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionSketchPattern {
    let layout = match &p.layout {
        SketchPatternLayout::Linear { directions } => FusionPatternLayout::Linear {
            directions: directions
                .iter()
                .map(|d| pattern_axis(d, entity_id))
                .collect(),
        },
        SketchPatternLayout::Circular {
            center,
            spacing,
            sides,
        } => FusionPatternLayout::Circular {
            center: operand(center, entity_id),
            spacing: pattern_spacing(spacing, |a| a.get()),
            sides: sides.as_ref().map(|s| pattern_sides(s, |a| a.get())),
        },
        SketchPatternLayout::Native(name) => FusionPatternLayout::Native(name.as_str().into()),
    };
    let instances = p
        .instances
        .iter()
        .map(|inst| FusionPatternInstance {
            index: inst.index.0.clone(),
            entities: inst.entities.iter().map(|e| entity_id(e).into()).collect(),
            suppressed: inst.suppressed,
        })
        .collect();
    FusionSketchPattern { layout, instances }
}

fn scalar_value(v: &ScalarDimension) -> FusionScalarValue {
    match v {
        ScalarDimension::Length(d) => FusionScalarValue::Length(dimension(d, |l| l.get())),
        ScalarDimension::Angle(d) => FusionScalarValue::Angle(dimension(d, |a| a.get())),
        ScalarDimension::Ratio(d) => FusionScalarValue::Ratio(dimension(d, |r| r.get())),
        ScalarDimension::Uv { u, v } => FusionScalarValue::Uv {
            u: dimension(u, |r| r.get()),
            v: dimension(v, |r| r.get()),
        },
        ScalarDimension::Position { x, y, z } => FusionScalarValue::Position {
            x: dimension(x, |l| l.get()),
            y: dimension(y, |l| l.get()),
            z: dimension(z, |l| l.get()),
        },
        ScalarDimension::Components { x, y, z } => FusionScalarValue::Components {
            x: dimension(x, |r| r.get()),
            y: dimension(y, |r| r.get()),
            z: dimension(z, |r| r.get()),
        },
        ScalarDimension::PlaneEquation { a, b, c, d } => FusionScalarValue::PlaneEquation {
            a: dimension(a, |r| r.get()),
            b: dimension(b, |r| r.get()),
            c: dimension(c, |r| r.get()),
            d: dimension(d, |l| l.get()),
        },
        ScalarDimension::ParameterRatio(d) => {
            FusionScalarValue::ParameterRatio(dimension(d, |r| r.get()))
        }
    }
}

fn constraint<S: SketchSpace>(
    c: &SketchConstraint<S>,
    constraint_id: &str,
    entity_id: impl Copy + Fn(&S::Entity) -> &str,
) -> FusionConstraint {
    use cadmpeg_ir::design::ops::sketch::{RadialMeasure, SketchRelation as R};
    let entity = |id: &S::Entity| FusionOperand::Entity(entity_id(id).into());
    let mut along_out = None;
    let mut doubled_out = None;
    let mut sector_out = None;
    let mut dim_out = None;
    let mut pattern_out = None;
    let mut values_out = Vec::new();
    let (kind, ops) = match &c.relation {
        R::Coincident { a, b } => ("coincident", operands([a, b], entity_id)),
        R::Concentric { a, b } => ("concentric", operands([a, b], entity_id)),
        R::Collinear { a, b } => ("collinear", operands([a, b], entity_id)),
        R::Parallel { a, b } => ("parallel", operands([a, b], entity_id)),
        R::Perpendicular { a, b } => ("perpendicular", operands([a, b], entity_id)),
        R::Tangent { a, b, contact } => {
            let mut ops = operands([a, b], entity_id);
            ops.extend(contact_operands(contact, entity_id));
            ("tangent", ops)
        }
        R::Curvature { a, b, contact } => {
            let mut ops = operands([a, b], entity_id);
            ops.extend(contact_operands(contact, entity_id));
            ("curvature", ops)
        }
        R::Horizontal { a, b } => (
            "horizontal",
            operands(std::iter::once(a).chain(b), entity_id),
        ),
        R::Vertical { a, b } => ("vertical", operands(std::iter::once(a).chain(b), entity_id)),
        R::Midpoint { point, of } => ("midpoint", vec![entity(point), operand(of, entity_id)]),
        R::Pierce { point, curve } => ("pierce", vec![entity(point), operand(curve, entity_id)]),
        R::Symmetric { a, b, about } => ("symmetric", operands([a, b, about], entity_id)),
        R::Equal { members } => ("equal", operands(members, entity_id)),
        R::EqualDistance { first, second } => (
            "equal_distance",
            operands(first.iter().chain(second), entity_id),
        ),
        R::Fixed { of } => ("fixed", operands([of], entity_id)),
        R::Distance {
            a,
            b,
            along,
            doubled,
            value,
        } => {
            along_out = along.as_ref().map(|ax| distance_axis(ax, entity_id));
            doubled_out = *doubled;
            dim_out = Some(dimension(value, |n| n.get()));
            let kind = if *doubled == Some(true) {
                "linear_diameter"
            } else {
                match along {
                    Some(DistanceAxis::Horizontal) => "horizontal_distance",
                    Some(DistanceAxis::Vertical) => "vertical_distance",
                    Some(DistanceAxis::Along(_)) => "directional_distance",
                    Some(DistanceAxis::Aligned) | None => "distance",
                }
            };
            (kind, operands([a, b], entity_id))
        }
        R::Angle {
            between,
            sector,
            value,
        } => {
            sector_out = sector.as_ref().map(angle_sector);
            dim_out = Some(dimension(value, |n| n.get()));
            (
                "angle",
                match between {
                    AngleOperands::Between(pair) => operands(pair, entity_id),
                    AngleOperands::Sweep(id) => vec![entity(id)],
                    AngleOperands::Points(ids) => ids.iter().map(entity).collect(),
                },
            )
        }
        R::Radial { of, measure, value } => {
            dim_out = Some(dimension(value, |n| n.get()));
            (
                match measure {
                    RadialMeasure::Radius => "radius",
                    RadialMeasure::Diameter => "diameter",
                    RadialMeasure::MajorRadius => "major_radius",
                    RadialMeasure::MinorRadius => "minor_radius",
                },
                vec![entity(of)],
            )
        }
        R::Length { of, value } => {
            dim_out = Some(dimension(value, |n| n.get()));
            ("length", of.iter().map(entity).collect())
        }
        R::Offset(o) => {
            dim_out = Some(dimension(&o.distance, |n| n.get()));
            ("offset", o.pairs.iter().flatten().map(entity).collect())
        }
        R::Pattern(p) => {
            pattern_out = Some(sketch_pattern(p, entity_id));
            ("pattern", p.seeds.iter().map(entity).collect())
        }
        R::Polygon(p) => (
            "polygon",
            std::iter::once(&p.center)
                .chain(&p.edges)
                .chain(&p.circle)
                .map(entity)
                .collect(),
        ),
        R::Slot(s) => (
            match &s.kind {
                SlotKind::Straight => "straight_slot",
                SlotKind::CenterStraight => "center_straight_slot",
                SlotKind::Arc => "arc_slot",
                SlotKind::CenterArc => "center_arc_slot",
                SlotKind::Native(name) => name.as_str(),
            },
            s.centers.iter().chain(&s.edges).map(entity).collect(),
        ),
        R::Weight { pole, value } => {
            dim_out = Some(dimension(value, |n| n.get()));
            ("weight", vec![entity(pole)])
        }
        R::FixedLength { of } => ("fixed_length", of.iter().map(entity).collect()),
        R::FixedAngle { of } => ("fixed_angle", of.iter().map(entity).collect()),
        R::Native {
            kind,
            operands: items,
            values,
        } => {
            values_out = values.iter().map(scalar_value).collect();
            (kind.as_str(), operands(items, entity_id))
        }
    };
    FusionConstraint {
        id: constraint_id.into(),
        name: c.name.clone(),
        kind: kind.into(),
        operands: ops,
        dimension: dim_out,
        along: along_out,
        doubled: doubled_out,
        sector: sector_out,
        pattern: pattern_out,
        values: values_out,
        origin: origin(c.native_ref.is_some()),
    }
}

fn sketches(ir: &CadIr) -> Result<Vec<FusionSketch>> {
    let d = &ir.design;
    let mut index = HashMap::with_capacity(d.sketches.len());
    let mut sketches = Vec::with_capacity(d.sketches.len());
    for s in &d.sketches {
        ensure!(
            index.insert(&s.id, sketches.len()).is_none(),
            "duplicate sketch ID"
        );
        sketches.push(FusionSketch {
            id: s.id.as_str().into(),
            name: s.name.clone(),
            owner: s.owner.as_str().into(),
            entities: Vec::new(),
            constraints: Vec::new(),
            origin: origin(s.native_ref.is_some()),
        });
    }
    for e in &d.sketch_entities {
        let &i = index.get(&e.sketch).ok_or_eyre("unknown entity sketch")?;
        sketches[i].entities.push(FusionEntity {
            id: e.id.as_str().into(),
            kind: e.definition.solved_curve().map(planar_curve),
            construction: e.construction,
            origin: origin(e.native_ref.is_some()),
        });
    }
    for c in &d.sketch_constraints {
        let &i = index
            .get(&c.sketch)
            .ok_or_eyre("unknown constraint sketch")?;
        sketches[i]
            .constraints
            .push(constraint::<Planar>(c, c.id.as_str(), |id| id.as_str()));
    }
    Ok(sketches)
}

fn spatial_sketches(ir: &CadIr) -> Result<Vec<FusionSketch>> {
    let d = &ir.design;
    let mut index = HashMap::with_capacity(d.spatial_sketches.len());
    let mut sketches = Vec::with_capacity(d.spatial_sketches.len());
    for s in &d.spatial_sketches {
        ensure!(
            index.insert(&s.id, sketches.len()).is_none(),
            "duplicate spatial sketch ID"
        );
        sketches.push(FusionSketch {
            id: s.id.as_str().into(),
            name: s.name.clone(),
            owner: s.owner.as_str().into(),
            entities: Vec::new(),
            constraints: Vec::new(),
            origin: origin(s.native_ref.is_some()),
        });
    }
    for e in &d.spatial_sketch_entities {
        let &i = index
            .get(&e.sketch)
            .ok_or_eyre("unknown spatial entity sketch")?;
        sketches[i].entities.push(FusionEntity {
            id: e.id.as_str().into(),
            kind: e.definition.solved_curve().map(spatial_curve),
            construction: e.construction,
            origin: origin(e.native_ref.is_some()),
        });
    }
    for c in &d.spatial_sketch_constraints {
        let &i = index
            .get(&c.sketch)
            .ok_or_eyre("unknown spatial constraint sketch")?;
        sketches[i]
            .constraints
            .push(constraint::<Spatial>(c, c.id.as_str(), |id| id.as_str()));
    }
    Ok(sketches)
}

fn joint(op: &FeatureOperation) -> Option<&str> {
    Some(match op {
        FeatureOperation::Joint(j) => match &j.kind {
            JointKind::Motion { motion, .. } => match motion {
                JointMotion::Rigid => "rigid",
                JointMotion::Revolute { .. } => "revolute",
                JointMotion::Slider { .. } => "slider",
                JointMotion::Cylindrical { .. } => "cylindrical",
                JointMotion::Planar { .. } => "planar",
                JointMotion::Ball => "ball",
                JointMotion::PinSlot { .. } => "pin_slot",
                JointMotion::Native(name) => name.as_str(),
            },
            JointKind::Coincident { .. } => "coincident",
            JointKind::Concentric => "concentric",
            JointKind::Insert { .. } => "insert",
            JointKind::Distance { .. } => "distance",
            JointKind::Angle { .. } => "angle",
            JointKind::Parallel => "parallel",
            JointKind::Perpendicular => "perpendicular",
            JointKind::Tangent { .. } => "tangent",
            JointKind::PointOnAxis { .. } => "point_on_axis",
            JointKind::Symmetric { .. } => "symmetric",
            JointKind::Width { .. } => "width",
            JointKind::Slot { .. } => "slot",
            JointKind::Path { .. } => "path",
            JointKind::Coupling { .. } => "coupling",
            JointKind::Native(name) => name.as_str(),
        },
        FeatureOperation::RigidGroup(_)
        | FeatureOperation::Unresolved {
            family: OperationFamily::RigidGroup,
            ..
        } => "rigid_group",
        FeatureOperation::Unresolved {
            family: OperationFamily::Joint,
            ..
        } => "joint",
        FeatureOperation::Native { kind, .. }
            if [
                "f3d:joint",
                "f3d:asbuiltjoint",
                "f3d:mate",
                "f3d:rigidgroup",
            ]
            .iter()
            .any(|s| kind.as_str().eq_ignore_ascii_case(s)) =>
        {
            kind.as_str()
        }
        _ => return None,
    })
}

fn operation(op: &FeatureOperation) -> Result<FusionOperation> {
    // use the library's stable family tag without serializing feature payloads
    let name = |family: OperationFamily| -> Result<String> {
        Ok(serde_json::from_value(serde_json::to_value(family)?)?)
    };
    Ok(match FeatureOperationKind::from_operation(op) {
        FeatureOperationKind::Typed(family) => FusionOperation::Typed(name(family)?),
        FeatureOperationKind::Unresolved(family) => FusionOperation::Unresolved(name(family)?),
        FeatureOperationKind::Stored => FusionOperation::Stored,
        FeatureOperationKind::Native => {
            let FeatureOperation::Native { kind, .. } = op else {
                eyre::bail!("unknown feature family")
            };
            FusionOperation::Native(kind.as_str().into())
        }
    })
}

fn node(n: &DependencyNode) -> FusionNode {
    match n {
        DependencyNode::Feature(id) => FusionNode::Feature(id.as_str().into()),
        DependencyNode::Parameter(id) => FusionNode::Parameter(id.as_str().into()),
    }
}

const EDGES: usize = 32_768;

fn dependencies(ir: &CadIr) -> Result<Vec<FusionDependency>> {
    let graph = ir.design_dependencies()?;
    let readers = ir
        .design
        .parameters
        .iter()
        .map(|p| DependencyNode::Parameter(p.id.clone()))
        .chain(
            ir.design
                .features
                .iter()
                .map(|f| DependencyNode::Feature(f.id.clone())),
        );
    let mut dependencies = Vec::new();
    for reader in readers {
        feruscad_kernel::check_budget()?;
        let mut seen_state_scopes = HashSet::new();
        for edge in graph.direct_edges(&reader) {
            if edge.kind == DependencyEdgeKind::StateRead {
                // collapse quadratic per-preceding-feature state reads into one edge per scope
                let target = match &edge.to {
                    DependencyNode::Feature(id) => match graph.scope_of(id) {
                        Some(scope) => {
                            if !seen_state_scopes.insert(scope.as_str().to_owned()) {
                                continue;
                            }
                            FusionNode::State(scope.as_str().into())
                        }
                        None => node(&edge.to),
                    },
                    DependencyNode::Parameter(_) => node(&edge.to),
                };
                ensure!(dependencies.len() < EDGES, "dependency edge limit");
                dependencies.push(FusionDependency {
                    reader: node(&reader),
                    target,
                    via: FusionRead::State,
                    origin: Origin::Inferred,
                });
                continue;
            }
            let (via, origin) = match edge.kind {
                DependencyEdgeKind::ExpressionRef => (FusionRead::Expression, Origin::Imported),
                DependencyEdgeKind::FeatureRef => (FusionRead::Feature, Origin::Imported),
                DependencyEdgeKind::OverrideRef => (FusionRead::Override, Origin::Imported),
                DependencyEdgeKind::ProgramRef => (FusionRead::Program, Origin::Imported),
                DependencyEdgeKind::StateRead => unreachable!(),
                _ => (FusionRead::Unknown, Origin::Inferred),
            };
            ensure!(dependencies.len() < EDGES, "dependency edge limit");
            dependencies.push(FusionDependency {
                reader: node(&reader),
                target: node(&edge.to),
                via,
                origin,
            });
        }
    }
    Ok(dependencies)
}

// tie traversal caps to the 2,048 archive entry budget so valid multi-document packages stay open
fn timelines(ir: &CadIr) -> Result<Vec<FusionTimeline>> {
    let d = &ir.design;
    ensure!(
        d.scopes.len() <= 2048 && d.containers.len() <= 4096,
        "timeline scope or container limit"
    );
    let mut members = 0usize;
    for c in &d.containers {
        let n = match c {
            Container::Ordered { members, .. } => members.len(),
            Container::Unordered { members, .. } | Container::Unstated { members, .. } => {
                members.len()
            }
        };
        members = members.saturating_add(n);
        ensure!(members <= 8192, "timeline member limit");
    }
    let index = Timelines::new(d);
    let mut remaining = 16_384;
    let mut result = Vec::with_capacity(d.scopes.len());
    for scope in &d.scopes {
        ensure!(scope.roots.len() <= 2048, "timeline root limit");
        let timeline = index.of(scope);
        let count = timeline.features.len() + timeline.problems.len();
        ensure!(count <= remaining, "timeline step or problem limit");
        remaining -= count;
        let steps = timeline
            .features
            .iter()
            .map(|entry| {
                let container = timeline.containers[entry.container].container;
                FusionStep {
                    feature: entry.feature.as_str().into(),
                    container: container.id().as_str().into(),
                    ordinal: matches!(container, Container::Ordered { .. })
                        .then_some(entry.ordinal),
                    rolled_back: entry.rolled_back,
                }
            })
            .collect();
        result.push(FusionTimeline {
            scope: scope.definition.as_str().into(),
            steps,
            problems: timeline.problems.iter().map(ToString::to_string).collect(),
        });
    }
    Ok(result)
}

#[derive(Debug, Clone, Copy)]
enum MissingPickContext {
    Owner,
    Unresolved,
}

fn format_native_name(name: &NativeName) -> String {
    match &name.value {
        NativeNameValue::Text(text) => format!("{}:{}", name.codec.as_str(), text.as_str()),
        NativeNameValue::Integers(nums) => format!("{}:{nums:?}", name.codec.as_str()),
        NativeNameValue::Bytes(_) => format!("{}:<bytes>", name.codec.as_str()),
    }
}

fn push_joint_member(out: &mut Vec<FusionJointMember>, member: FusionJointMember) {
    // keep every unresolved endpoint separate so two unknown targets never collapse into one
    if matches!(member, FusionJointMember::Unresolved(_)) || !out.contains(&member) {
        out.push(member);
    }
}

fn occurrence_path_steps(path: &OccurrencePath) -> Vec<String> {
    path.0
        .iter()
        .map(|step| match &step.occurrence {
            StepRef::Occurrence(id) => id.as_str().into(),
            StepRef::Native(name) => format_native_name(name),
        })
        .collect()
}

fn joint_member_from_path(path: &OccurrencePath) -> FusionJointMember {
    if path.0.is_empty() {
        return FusionJointMember::Owner;
    }
    FusionJointMember::Occurrence(occurrence_path_steps(path))
}

fn collect_selection_members(
    sel: &OrderedSelection,
    missing_context: MissingPickContext,
    out: &mut Vec<FusionJointMember>,
) {
    let picks = match &sel.picks {
        Picks::Named(members) => Some(members.as_slice()),
        Picks::Rule {
            resolved: Some(members),
            ..
        } => Some(members.as_slice()),
        Picks::Unread | Picks::Rule { resolved: None, .. } => None,
    };
    let Some(picks) = picks else {
        if let Some(native) = &sel.native {
            for name in native.as_slice() {
                push_joint_member(out, FusionJointMember::Unresolved(Some(name.clone())));
            }
        } else {
            push_joint_member(out, FusionJointMember::Unresolved(None));
        }
        return;
    };
    for pick in picks {
        match &pick.context {
            Some(PickContext::Occurrence(path)) => {
                push_joint_member(out, joint_member_from_path(path));
            }
            Some(PickContext::Definition(def)) => {
                push_joint_member(
                    out,
                    FusionJointMember::Definition(def.definition.as_str().into()),
                );
            }
            Some(PickContext::InContext {
                assembly, target, ..
            }) => {
                if let Some(path) = target.as_ref().filter(|path| !path.0.is_empty()) {
                    push_joint_member(
                        out,
                        FusionJointMember::InContext {
                            assembly: assembly.definition.as_str().into(),
                            path: occurrence_path_steps(path),
                        },
                    );
                } else {
                    push_joint_member(
                        out,
                        FusionJointMember::Definition(assembly.definition.as_str().into()),
                    );
                }
            }
            None => match missing_context {
                MissingPickContext::Owner => push_joint_member(out, FusionJointMember::Owner),
                MissingPickContext::Unresolved => push_joint_member(
                    out,
                    FusionJointMember::Unresolved(pick.native.as_ref().map(format_native_name)),
                ),
            },
        }
    }
}

fn collect_construction_members(
    inputs: &[ConstructionInput],
    resolved: bool,
    depth: usize,
    out: &mut Vec<FusionJointMember>,
) {
    if depth == 0 {
        return;
    }
    let missing_context = if resolved {
        MissingPickContext::Owner
    } else {
        MissingPickContext::Unresolved
    };
    for input in inputs {
        match &input.reference {
            Some(InputReference::Picks(sel)) => {
                collect_selection_members(sel, missing_context, out)
            }
            Some(InputReference::Built(nested)) => {
                let (nested_inputs, nested_resolved) = match &**nested {
                    AnyConstruction::Point(c) => (&c.inputs, c.resolved.is_some()),
                    AnyConstruction::Direction(c) => (&c.inputs, c.resolved.is_some()),
                    AnyConstruction::Axis(c) => (&c.inputs, c.resolved.is_some()),
                    AnyConstruction::Plane(c) => (&c.inputs, c.resolved.is_some()),
                    AnyConstruction::Frame(c) => (&c.inputs, c.resolved.is_some()),
                    AnyConstruction::Curve(c) => (&c.inputs, c.resolved.is_some()),
                };
                collect_construction_members(
                    nested_inputs,
                    resolved && nested_resolved,
                    depth - 1,
                    out,
                );
            }
            None => {}
        }
    }
}

fn joint_members(op: &FeatureOperation) -> Vec<FusionJointMember> {
    let mut out = Vec::new();
    match op {
        FeatureOperation::Joint(j) => {
            for connector in &j.connectors {
                match connector {
                    JointConnector::Frame(c) => {
                        collect_construction_members(&c.inputs, c.resolved.is_some(), 8, &mut out)
                    }
                    JointConnector::Plane(c) => {
                        collect_construction_members(&c.inputs, c.resolved.is_some(), 8, &mut out)
                    }
                    JointConnector::Axis(c) => {
                        collect_construction_members(&c.inputs, c.resolved.is_some(), 8, &mut out)
                    }
                    JointConnector::Direction(c) => {
                        collect_construction_members(&c.inputs, c.resolved.is_some(), 8, &mut out)
                    }
                    JointConnector::Point(c) => {
                        collect_construction_members(&c.inputs, c.resolved.is_some(), 8, &mut out)
                    }
                    // geometric relationship entity picks leave context empty only when descent fails
                    JointConnector::Entity(sel) => {
                        collect_selection_members(sel, MissingPickContext::Unresolved, &mut out)
                    }
                }
            }
        }
        FeatureOperation::RigidGroup(group) => {
            for path in &group.members {
                push_joint_member(&mut out, joint_member_from_path(path));
            }
            let mut unresolved = Vec::new();
            for (key, option) in &group.native_options {
                let Some((codec, name)) = key.as_str().split_once(':') else {
                    continue;
                };
                let Some(suffix) = name.strip_prefix("unresolved_member.") else {
                    continue;
                };
                let label = match option {
                    NativeOption::Text(Dimension::Literal(text)) => {
                        Some(format!("{codec}:{}", text.as_str()))
                    }
                    _ => None,
                };
                unresolved.push((suffix.parse::<usize>().ok(), key.as_str(), label));
            }
            unresolved.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
            for (_, _, label) in unresolved {
                push_joint_member(&mut out, FusionJointMember::Unresolved(label));
            }
        }
        _ => {}
    }
    out
}

fn extract(
    ir: &CadIr,
    timelines: Vec<FusionTimeline>,
    inv: &mut Inventory,
) -> Result<FusionHistory> {
    let d = &ir.design;
    ensure!(
        d.features.len() <= 2048 && timelines.iter().all(|t| t.steps.len() <= 512),
        "feature limit"
    );
    let mut params_per_scope: HashMap<&str, usize> = HashMap::new();
    for p in &d.parameters {
        let count = params_per_scope.entry(p.scope.as_str()).or_default();
        *count += 1;
        ensure!(*count <= 2048, "parameter limit");
    }
    ensure!(d.parameters.len() <= 8192, "parameter limit");
    ensure!(
        d.entity_count() + ir.model.articulations.len() <= 32_768,
        "design record limit"
    );
    let mut ids = HashSet::new();
    for id in d
        .features
        .iter()
        .map(|f| f.id.as_str())
        .chain(d.parameters.iter().map(|p| p.id.as_str()))
    {
        ensure!(ids.insert(id), "duplicate dependency ID");
    }
    let mut features = Vec::with_capacity(d.features.len());
    let mut joints = Vec::new();
    for f in &d.features {
        let op = &f.definition.operation;
        let origin = origin(f.native_ref.is_some());
        if let Some(kind) = joint(op) {
            joints.push(FusionJoint {
                feature: f.id.as_str().into(),
                kind: kind.into(),
                members: joint_members(op),
                origin,
            });
        }
        features.push(FusionFeature {
            id: f.id.as_str().into(),
            name: f.name.clone(),
            component: f.component.as_ref().map(|id| id.as_str().into()),
            suppressed: f.suppressed.as_ref().map(|s| dimension(s, |flag| *flag)),
            operation: operation(op)?,
            origin,
        });
    }
    let articulations = ir
        .model
        .articulations
        .iter()
        .map(|a| FusionArticulation {
            id: a.id.as_str().into(),
            root: match &a.root.entity {
                PhysicsTarget::Body { body } => FusionRoot::Body(body.as_str().into()),
                PhysicsTarget::Occurrence { occurrence } => {
                    FusionRoot::Occurrence(occurrence.as_str().into())
                }
                PhysicsTarget::Definition { definition } => {
                    FusionRoot::Definition(definition.as_str().into())
                }
            },
            origin: Origin::Imported,
        })
        .collect();
    let mut remaining = 65_536;
    let parameters = d
        .parameters
        .iter()
        .map(|p| parameter(p, &mut remaining))
        .collect::<Result<_>>()?;
    let planar = sketches(ir)?;
    let spatial = spatial_sketches(ir)?;
    let dependencies = match dependencies(ir) {
        Ok(edges) => Some(edges),
        Err(error) => {
            inv.transfers.push(
                Transfer::imported(
                    "document",
                    "dependencies",
                    Outcome::Unsupported,
                    "fusion_dependencies_unavailable",
                )
                .detail(format!("Fusion dependencies unavailable: {error}")),
            );
            None
        }
    };
    Ok(FusionHistory {
        parameters,
        sketches: planar,
        spatial_sketches: spatial,
        features,
        timelines,
        dependencies,
        joints,
        articulations,
    })
}

pub(super) fn inspect(ir: &CadIr, inv: &mut Inventory) -> Result<usize> {
    // assembly presence also traverses the timelines to exclude rolled-back instances
    let timelines = match timelines(ir) {
        Ok(timelines) => timelines,
        Err(error) => {
            inv.transfers.push(
                Transfer::imported(
                    "document",
                    "timeline",
                    Outcome::Unsupported,
                    "fusion_timeline_limit",
                )
                .detail(format!("Fusion timeline limit exceeded: {error}")),
            );
            return Err(crate::Refusal::LimitExceeded.into());
        }
    };
    let rolled_back = timelines
        .iter()
        .flat_map(|t| &t.steps)
        .filter(|s| s.rolled_back)
        .count();
    match extract(ir, timelines, inv) {
        Ok(history) => inv.fusion_history = Some(history),
        Err(error) => inv.transfers.push(
            Transfer::imported(
                "document",
                "history",
                Outcome::Unsupported,
                "fusion_history_unavailable",
            )
            .detail(format!("Fusion history unavailable: {error}")),
        ),
    }
    Ok(rolled_back)
}

#[cfg(test)]
mod tests {
    use super::{
        FusionAngleSector, FusionCurve, FusionDimension, FusionDistanceAxis, FusionJointMember,
        FusionOperand, FusionPatternInstance, FusionPatternLayout, FusionPatternSpacing,
        FusionPrincipal, FusionRead, FusionRoot, FusionScalarValue, FusionSketchPattern, inspect,
    };
    use crate::{Format, Inventory, Origin};
    use cadmpeg_core::text::NonBlankString;
    use cadmpeg_ir::{
        design::{
            construction::{Construction, FrameValue, ScalarDimension},
            container::{Container, OrderedKind},
            dimension::{Dimension, ParameterRef, RefTarget},
            evaluation::EvaluationStatus,
            expr::{Expression, ExpressionDialect},
            feature::{Feature, FeatureDefinition, FeatureOperation},
            ids::{
                ContainerId, FeatureId, ParameterId, SketchConstraintId, SketchEntityId, SketchId,
                SpatialSketchEntityId, SpatialSketchId,
            },
            names::{CodecName, InstanceIndex, NativeName, NativeNameValue},
            ops::{
                assembly::RigidGroup,
                body::DeleteBodies,
                shared::{Joint, JointConnector, JointKind, JointMotion, JointOffset, Spacing},
                sketch::{
                    AngleOperands, AngleSector, BoundedCurve, DistanceAxis, EntityDefinition,
                    Operand, Planar, Sketch, SketchConstraint, SketchEntity, SketchPattern,
                    SketchPatternInstance, SketchPatternLayout, SketchPlane, SketchRelation,
                    SketchSolve, Spatial, SpatialCurve, SpatialSketch,
                },
            },
            options::NativeOption,
            parameter::{DesignParameter, ParameterDefinition},
            refs::Member,
            selection::{
                Anchor, DefinitionRef, OccurrencePath, OrderedSelection, PickContext, PickTarget,
                Picked, PrincipalEntity, SetSelection,
            },
            units::Quantity,
        },
        examples::unit_cube,
        ids::{ArticulationId, OccurrenceId},
        math::Point3,
        physics::{Articulation, PhysicsTarget},
        references::InstanceTarget,
        scalar::{Angle, Length},
        units::{FinitePoint3, UnitVector3},
    };
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn missing_container_is_a_scope_problem_and_articulation_keeps_its_root() {
        let mut ir = unit_cube().unwrap();
        let root = ir.model.product_definitions[0].id.clone();
        ir.scope_entry(&root)
            .roots
            .push(ContainerId::mint("test:design:container#missing").unwrap());
        ir.model.articulations.push(Articulation {
            id: ArticulationId::mint("test:model:articulation#arm").unwrap(),
            root: InstanceTarget::new(PhysicsTarget::Definition {
                definition: root.clone(),
            }),
        });
        let mut inv = Inventory::new("arm", Format::F3d, Some(10.));
        inspect(&ir, &mut inv).unwrap();
        let h = inv.fusion_history.unwrap();
        assert_eq!(
            h.timelines[0].problems,
            ["container test:design:container#missing is missing"]
        );
        assert!(
            matches!(&h.articulations[0].root, FusionRoot::Definition(id) if id == root.as_str())
        );
        assert_eq!(h.articulations[0].origin, Origin::Imported);
    }

    #[test]
    fn a_dense_graph_keeps_history_and_marks_dependencies_unavailable() {
        let mut ir = unit_cube().unwrap();
        let root = ir.model.product_definitions[0].id.clone();
        let owner = FeatureId::mint("test:design:feature#sketch").unwrap();
        let id = |n| ParameterId::mint(format!("test:design:parameter#{n}")).unwrap();
        let unplaced: Vec<_> = (0..128)
            .map(|n| ParameterRef {
                target: RefTarget::Parameter(id(n)),
                through: None,
            })
            .collect();
        for n in 0..385 {
            let mut p =
                DesignParameter::driven(id(n), root.clone(), owner.clone(), Quantity::LENGTH, None);
            if n >= 128 {
                p.definition = ParameterDefinition::Expression(Expression::Source {
                    dialect: ExpressionDialect::Fusion,
                    tokens: vec![],
                    unplaced: unplaced.clone(),
                });
            }
            ir.design.parameters.push(p);
        }
        let mut over = Inventory::new("dense", Format::F3d, Some(10.));
        inspect(&ir, &mut over).unwrap();
        let history = over.fusion_history.unwrap();
        assert_eq!(history.parameters.len(), 385);
        assert!(history.dependencies.is_none());
        assert_eq!(over.transfers[0].reason, "fusion_dependencies_unavailable");
        assert!(
            over.transfers[0]
                .consequence
                .as_deref()
                .unwrap()
                .contains("dependency edge limit")
        );
        ir.design.parameters.pop();
        let mut exact = Inventory::new("full", Format::F3d, Some(10.));
        inspect(&ir, &mut exact).unwrap();
        let history = exact.fusion_history.unwrap();
        assert_eq!(history.dependencies.as_ref().unwrap().len(), 32_768);
        assert_eq!(history.parameters[0].origin, Origin::Inferred);
    }

    #[test]
    fn distance_qualifiers_angle_sectors_frame_operands_and_spatial_sketches_survive() {
        let mut ir = unit_cube().unwrap();
        let owner = FeatureId::mint("test:design:feature#sk1").unwrap();
        let sk_id = SketchId::mint("test:design:sketch#1").unwrap();
        let e1 = SketchEntityId::mint("test:design:entity#1").unwrap();
        let e2 = SketchEntityId::mint("test:design:entity#2").unwrap();
        ir.design.sketches.push(Sketch {
            id: sk_id.clone(),
            owner: owner.clone(),
            name: Some("Profile".into()),
            plane: SketchPlane::Block,
            origin: None,
            solve: SketchSolve {
                state: None,
                status: EvaluationStatus::Current,
            },
            loops: Vec::new(),
            native_options: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            native_ref: None,
        });
        let add_constraint = |id: &str, relation: SketchRelation<Planar>| SketchConstraint {
            id: SketchConstraintId::mint(id).unwrap(),
            sketch: sk_id.clone(),
            relation,
            name: None,
            active: None,
            native_options: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            native_ref: None,
        };
        ir.design.sketch_constraints.push(add_constraint(
            "test:design:constraint#diam",
            SketchRelation::Distance {
                a: Operand::Entity(e1.clone()),
                b: Operand::Entity(e2.clone()),
                along: Some(DistanceAxis::Horizontal),
                doubled: Some(true),
                value: Dimension::Literal(Length::new(5.5).unwrap()),
            },
        ));
        ir.design.sketch_constraints.push(add_constraint(
            "test:design:constraint#vert",
            SketchRelation::Distance {
                a: Operand::Entity(e1.clone()),
                b: Operand::Frame(PrincipalEntity::Origin),
                along: Some(DistanceAxis::Vertical),
                doubled: Some(false),
                value: Dimension::Literal(Length::new(12.0).unwrap()),
            },
        ));
        ir.design.sketch_constraints.push(add_constraint(
            "test:design:constraint#ang",
            SketchRelation::Angle {
                between: AngleOperands::Between([
                    Operand::Entity(e1.clone()),
                    Operand::Frame(PrincipalEntity::XAxis),
                ]),
                sector: Some(AngleSector::Directed {
                    second_reversed: true,
                    clockwise: false,
                }),
                value: Dimension::Literal(Angle::new(0.5).unwrap()),
            },
        ));
        let sp_id = SpatialSketchId::mint("test:design:spatial_sketch#1").unwrap();
        let sp_e = SpatialSketchEntityId::mint("test:design:spatial_entity#1").unwrap();
        ir.design.spatial_sketches.push(SpatialSketch {
            id: sp_id.clone(),
            owner,
            name: Some("Wire3D".into()),
            solve: SketchSolve {
                state: None,
                status: EvaluationStatus::Current,
            },
            native_options: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            native_ref: None,
        });
        let seg = BoundedCurve::segment(
            FinitePoint3::new(Point3::new(0., 0., 0.)).unwrap(),
            FinitePoint3::new(Point3::new(10., 0., 5.)).unwrap(),
        )
        .unwrap();
        ir.design
            .spatial_sketch_entities
            .push(SketchEntity::<Spatial> {
                id: sp_e.clone(),
                sketch: sp_id,
                definition: EntityDefinition::Free(SpatialCurve::Bounded(seg)),
                roles: Vec::new(),
                construction: Some(false),
                centerline: None,
                native: None,
                native_options: BTreeMap::new(),
                source_settings: BTreeMap::new(),
                native_ref: None,
            });
        let mut inv = Inventory::new("qualifiers", Format::F3d, Some(10.));
        inspect(&ir, &mut inv).unwrap();
        let h = inv.fusion_history.unwrap();
        let cs = &h.sketches[0].constraints;
        assert_eq!(cs[0].kind, "linear_diameter");
        assert_eq!(cs[0].along, Some(FusionDistanceAxis::Horizontal));
        assert_eq!(cs[0].doubled, Some(true));
        assert_eq!(cs[1].kind, "vertical_distance");
        assert_eq!(cs[1].along, Some(FusionDistanceAxis::Vertical));
        assert_eq!(cs[1].doubled, Some(false));
        assert_eq!(
            cs[1].operands,
            vec![
                FusionOperand::Entity(e1.as_str().into()),
                FusionOperand::Frame(FusionPrincipal::Origin),
            ]
        );
        assert_eq!(cs[2].kind, "angle");
        assert_eq!(
            cs[2].sector,
            Some(FusionAngleSector::Directed {
                second_reversed: true,
                clockwise: false,
            })
        );
        assert_eq!(h.spatial_sketches.len(), 1);
        assert_eq!(h.spatial_sketches[0].name.as_deref(), Some("Wire3D"));
        assert_eq!(
            h.spatial_sketches[0].entities[0].kind,
            Some(FusionCurve::Line)
        );
    }

    #[test]
    fn timeline_limit_refusal_names_the_limit_in_inventory() {
        let mut ir = unit_cube().unwrap();
        let root = ir.model.product_definitions[0].id.clone();
        for _ in 0..2049 {
            ir.design
                .scopes
                .push(cadmpeg_ir::design::scope::DesignScope::new(root.clone()));
        }
        let mut inv = Inventory::new("many-scopes", Format::F3d, Some(10.));
        let err = inspect(&ir, &mut inv).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<crate::Refusal>(),
            Some(crate::Refusal::LimitExceeded)
        ));
        assert!(inv.transfers.iter().any(|t| {
            t.reason == "fusion_timeline_limit"
                && t.consequence
                    .as_deref()
                    .unwrap()
                    .contains("timeline scope or container limit")
        }));
    }

    #[test]
    fn sketch_pattern_native_values_and_joint_members_survive() {
        let mut ir = unit_cube().unwrap();
        let owner = FeatureId::mint("test:design:feature#sk1").unwrap();
        let sk_id = SketchId::mint("test:design:sketch#1").unwrap();
        let seed = SketchEntityId::mint("test:design:entity#seed").unwrap();
        let center = SketchEntityId::mint("test:design:entity#center").unwrap();
        let copy1 = SketchEntityId::mint("test:design:entity#copy1").unwrap();
        let count_p = ParameterId::mint("test:design:parameter#count").unwrap();
        let angle_p = ParameterId::mint("test:design:parameter#angle").unwrap();
        let gap_p = ParameterId::mint("test:design:parameter#gap").unwrap();
        ir.design.sketches.push(Sketch {
            id: sk_id.clone(),
            owner,
            name: Some("Patterned".into()),
            plane: SketchPlane::Block,
            origin: None,
            solve: SketchSolve {
                state: None,
                status: EvaluationStatus::Current,
            },
            loops: Vec::new(),
            native_options: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            native_ref: None,
        });
        let add_constraint = |id: &str, relation: SketchRelation<Planar>| SketchConstraint {
            id: SketchConstraintId::mint(id).unwrap(),
            sketch: sk_id.clone(),
            relation,
            name: None,
            active: None,
            native_options: BTreeMap::new(),
            source_settings: BTreeMap::new(),
            native_ref: None,
        };
        ir.design.sketch_constraints.push(add_constraint(
            "test:design:constraint#pattern",
            SketchRelation::Pattern(Box::new(SketchPattern {
                seeds: vec![seed.clone()],
                layout: SketchPatternLayout::Circular {
                    center: Operand::Entity(center.clone()),
                    spacing: Spacing::Span {
                        count: Some(Dimension::Parameter(count_p.clone())),
                        span: Some(Dimension::Parameter(angle_p.clone())),
                    },
                    sides: None,
                },
                instances: vec![SketchPatternInstance {
                    index: InstanceIndex(vec![1]),
                    entities: vec![copy1.clone()],
                    suppressed: Some(false),
                }],
            })),
        ));
        ir.design.sketch_constraints.push(add_constraint(
            "test:design:constraint#native",
            SketchRelation::Native {
                kind: NonBlankString::new("f3d:repeated_distance").unwrap(),
                operands: vec![
                    Operand::Entity(seed.clone()),
                    Operand::Entity(copy1.clone()),
                ],
                values: vec![
                    ScalarDimension::Length(Dimension::Parameter(gap_p.clone())),
                    ScalarDimension::Ratio(Dimension::Literal(
                        cadmpeg_ir::scalar::FiniteReal::new(2.5).unwrap(),
                    )),
                ],
            },
        ));
        let occ_a = OccurrenceId::mint("test:model:occurrence#a").unwrap();
        let occ_b = OccurrenceId::mint("test:model:occurrence#b").unwrap();
        let pick_occ = |occ: &OccurrenceId| {
            OrderedSelection::one(
                Anchor::Input,
                Picked {
                    target: PickTarget::Component,
                    context: Some(PickContext::Occurrence(OccurrencePath::from_iter([
                        occ.clone()
                    ]))),
                    native: None,
                    domain: None,
                    witness: None,
                    resolved: None,
                    resolution: None,
                },
            )
        };
        let identity_frame = FrameValue {
            origin: FinitePoint3::new(Point3::new(0.0, 0.0, 0.0)).unwrap(),
            x_axis: UnitVector3::X_AXIS,
            y_axis: UnitVector3::Y_AXIS,
            z_axis: UnitVector3::Z_AXIS,
        };
        let pick_owner = OrderedSelection::one(
            Anchor::Input,
            Picked {
                target: PickTarget::Native { within: None },
                context: None,
                native: None,
                domain: None,
                witness: None,
                resolved: None,
                resolution: None,
            },
        );
        let joint_id = FeatureId::mint("test:design:feature#joint1").unwrap();
        ir.design.features.push(Feature {
            id: joint_id.clone(),
            name: Some("Rigid1".into()),
            suppressed: None,
            definition: FeatureDefinition {
                operation: FeatureOperation::Joint(Box::new(Joint {
                    connectors: [
                        JointConnector::Frame(Construction::on_pick(
                            None,
                            pick_occ(&occ_a),
                            Some(identity_frame.clone()),
                        )),
                        JointConnector::Frame(Construction::on_pick(
                            None,
                            pick_owner,
                            Some(identity_frame),
                        )),
                    ],
                    kind: JointKind::Motion {
                        motion: JointMotion::Rigid,
                        axes: None,
                        offset: JointOffset {
                            x: None,
                            y: None,
                            z: None,
                            angle: None,
                        },
                        limits: Vec::new(),
                        drives: Vec::new(),
                    },
                    alignment: None,
                    native_options: BTreeMap::new(),
                    source_settings: BTreeMap::new(),
                })),
                assembly: None,
                refine: None,
                fuzzy_tolerance: None,
            },
            placement: None,
            component: None,
            driven_by: None,
            unstated: None,
            native_ref: None,
        });
        let group_id = FeatureId::mint("test:design:feature#rg1").unwrap();
        let mut members = BTreeSet::new();
        members.insert(OccurrencePath::from_iter([occ_a.clone()]));
        members.insert(OccurrencePath::from_iter([occ_b.clone()]));
        ir.design.features.push(Feature {
            id: group_id.clone(),
            name: Some("Group1".into()),
            suppressed: None,
            definition: FeatureDefinition {
                operation: FeatureOperation::RigidGroup(Box::new(RigidGroup {
                    members,
                    native_options: BTreeMap::new(),
                    source_settings: BTreeMap::new(),
                })),
                assembly: None,
                refine: None,
                fuzzy_tolerance: None,
            },
            placement: None,
            component: None,
            driven_by: None,
            unstated: None,
            native_ref: None,
        });
        let mut inv = Inventory::new("patterns-and-joints", Format::F3d, Some(10.));
        inspect(&ir, &mut inv).unwrap();
        let h = inv.fusion_history.unwrap();
        let cs = &h.sketches[0].constraints;
        assert_eq!(
            cs[0].pattern,
            Some(FusionSketchPattern {
                layout: FusionPatternLayout::Circular {
                    center: FusionOperand::Entity(center.as_str().into()),
                    spacing: FusionPatternSpacing::Span {
                        count: Some(FusionDimension::Parameter(count_p.as_str().into())),
                        span: Some(FusionDimension::Parameter(angle_p.as_str().into())),
                    },
                    sides: None,
                },
                instances: vec![FusionPatternInstance {
                    index: vec![1],
                    entities: vec![copy1.as_str().into()],
                    suppressed: Some(false),
                }],
            })
        );
        assert_eq!(
            cs[1].values,
            vec![
                FusionScalarValue::Length(FusionDimension::Parameter(gap_p.as_str().into())),
                FusionScalarValue::Ratio(FusionDimension::Literal(2.5)),
            ]
        );
        assert_eq!(h.joints.len(), 2);
        assert_eq!(h.joints[0].feature, joint_id.as_str());
        assert_eq!(h.joints[0].kind, "rigid");
        assert_eq!(
            h.joints[0].members,
            vec![
                FusionJointMember::Occurrence(vec![occ_a.as_str().into()]),
                FusionJointMember::Owner,
            ]
        );
        assert_eq!(h.joints[1].feature, group_id.as_str());
        assert_eq!(h.joints[1].kind, "rigid_group");
        assert_eq!(
            h.joints[1].members,
            vec![
                FusionJointMember::Occurrence(vec![occ_a.as_str().into()]),
                FusionJointMember::Occurrence(vec![occ_b.as_str().into()]),
            ]
        );
    }

    #[test]
    fn single_scope_512_feature_limit_and_linear_state_dependencies() {
        let mut ir = unit_cube().unwrap();
        let root = ir.model.product_definitions[0].id.clone();
        let container_id = ContainerId::mint("test:design:container#main").unwrap();
        let make_step = |n: usize| {
            let fid = FeatureId::mint(format!("test:design:feature#f{n}")).unwrap();
            let feature = Feature {
                id: fid.clone(),
                name: Some(format!("Step{n}")),
                suppressed: None,
                definition: FeatureDefinition {
                    operation: FeatureOperation::DeleteBodies(Box::new(DeleteBodies {
                        bodies: SetSelection::one(
                            Anchor::Input,
                            Picked {
                                target: PickTarget::Component,
                                context: None,
                                native: None,
                                domain: None,
                                witness: None,
                                resolved: None,
                                resolution: None,
                            },
                        ),
                        retain: None,
                        native_options: BTreeMap::new(),
                        source_settings: BTreeMap::new(),
                    })),
                    assembly: None,
                    refine: None,
                    fuzzy_tolerance: None,
                },
                placement: None,
                component: None,
                driven_by: None,
                unstated: None,
                native_ref: None,
            };
            (fid, feature)
        };
        let mut members = Vec::with_capacity(512);
        for n in 0..512 {
            let (fid, feature) = make_step(n);
            ir.design.features.push(feature);
            members.push(Member::Feature(fid));
        }
        ir.design.containers.push(Container::Ordered {
            id: container_id.clone(),
            name: None,
            kind: OrderedKind::Timeline,
            members,
            folders: Vec::new(),
            rollback: None,
            placement: None,
        });
        ir.scope_entry(&root).roots = vec![container_id];

        let mut ok_inv = Inventory::new("scope512", Format::F3d, Some(10.));
        inspect(&ir, &mut ok_inv).unwrap();
        let h = ok_inv.fusion_history.unwrap();
        assert_eq!(h.features.len(), 512);
        assert_eq!(h.timelines[0].steps.len(), 512);
        let deps = h.dependencies.as_ref().unwrap();
        let state_edges = deps.iter().filter(|e| e.via == FusionRead::State).count();
        assert!(
            state_edges > 0 && state_edges <= 512,
            "state_edges={state_edges}"
        );

        let (extra, feature) = make_step(512);
        ir.design.features.push(feature);
        if let Container::Ordered { members, .. } = &mut ir.design.containers[0] {
            members.push(Member::Feature(extra));
        }
        let mut over_inv = Inventory::new("scope513", Format::F3d, Some(10.));
        inspect(&ir, &mut over_inv).unwrap();
        assert!(over_inv.fusion_history.is_none());
        assert!(over_inv.transfers.iter().any(|t| {
            t.reason == "fusion_history_unavailable"
                && t.consequence.as_deref().unwrap().contains("feature limit")
        }));
    }

    #[test]
    fn joint_targets_separate_owner_unresolved_in_context_and_rigid_group_losses() {
        let mut ir = unit_cube().unwrap();
        let root = ir.model.product_definitions[0].id.clone();
        let occ_a = OccurrenceId::mint("test:model:occurrence#a").unwrap();
        let occ_b = OccurrenceId::mint("test:model:occurrence#b").unwrap();
        let occ_c = OccurrenceId::mint("test:model:occurrence#c").unwrap();
        let f3d = cadmpeg_ir::codec_id!("f3d");

        let external_pick = |label: &str| {
            OrderedSelection::one(
                Anchor::Input,
                Picked {
                    target: PickTarget::Native { within: None },
                    context: None,
                    native: Some(NativeName::text(
                        f3d.clone(),
                        NonBlankString::new(label).unwrap(),
                    )),
                    domain: None,
                    witness: None,
                    resolved: None,
                    resolution: None,
                },
            )
        };
        let geom_pick = |group_sel: i64| {
            OrderedSelection::one(
                Anchor::Input,
                Picked {
                    target: PickTarget::Native { within: None },
                    context: None,
                    native: Some(NativeName {
                        codec: f3d.clone(),
                        value: NativeNameValue::Integers(vec![group_sel]),
                    }),
                    domain: None,
                    witness: None,
                    resolved: None,
                    resolution: None,
                },
            )
        };
        let in_context_pick = |target: Option<OccurrencePath>| {
            OrderedSelection::one(
                Anchor::Input,
                Picked {
                    target: PickTarget::Component,
                    context: Some(PickContext::InContext {
                        assembly: DefinitionRef {
                            definition: root.clone(),
                            configuration: None,
                        },
                        own: Some(OccurrencePath::from_iter([occ_b.clone()])),
                        target,
                    }),
                    native: None,
                    domain: None,
                    witness: None,
                    resolved: None,
                    resolution: None,
                },
            )
        };
        let rigid_kind = || JointKind::Motion {
            motion: JointMotion::Rigid,
            axes: None,
            offset: JointOffset {
                x: None,
                y: None,
                z: None,
                angle: None,
            },
            limits: Vec::new(),
            drives: Vec::new(),
        };
        let push_feature = |ir: &mut cadmpeg_ir::CadIr, id: &str, op: FeatureOperation| {
            ir.design.features.push(Feature {
                id: FeatureId::mint(id).unwrap(),
                name: None,
                suppressed: None,
                definition: FeatureDefinition {
                    operation: op,
                    assembly: None,
                    refine: None,
                    fuzzy_tolerance: None,
                },
                placement: None,
                component: None,
                driven_by: None,
                unstated: None,
                native_ref: None,
            });
        };

        // Two external unresolved connectors stay distinct and never collapse into Owner
        push_feature(
            &mut ir,
            "test:design:feature#ext",
            FeatureOperation::Joint(Box::new(Joint {
                connectors: [
                    JointConnector::Frame(Construction::on_pick(
                        None,
                        external_pick("doc-a/obj-1"),
                        None,
                    )),
                    JointConnector::Frame(Construction::on_pick(
                        None,
                        external_pick("doc-b/obj-2"),
                        None,
                    )),
                ],
                kind: rigid_kind(),
                alignment: None,
                native_options: BTreeMap::new(),
                source_settings: BTreeMap::new(),
            })),
        );

        // GeometricRelationship Entity picks with context: None are unresolved, not Owner
        push_feature(
            &mut ir,
            "test:design:feature#geom",
            FeatureOperation::Joint(Box::new(Joint {
                connectors: [
                    JointConnector::Entity(geom_pick(400)),
                    JointConnector::Entity(geom_pick(400)),
                ],
                kind: rigid_kind(),
                alignment: None,
                native_options: BTreeMap::new(),
                source_settings: BTreeMap::new(),
            })),
        );

        // InContext keeps the starting assembly ID when target has a path, or Definition when None
        push_feature(
            &mut ir,
            "test:design:feature#ctx",
            FeatureOperation::Joint(Box::new(Joint {
                connectors: [
                    JointConnector::Entity(in_context_pick(Some(OccurrencePath::from_iter([
                        occ_a.clone(),
                        occ_c.clone(),
                    ])))),
                    JointConnector::Entity(in_context_pick(None)),
                ],
                kind: rigid_kind(),
                alignment: None,
                native_options: BTreeMap::new(),
                source_settings: BTreeMap::new(),
            })),
        );

        // RigidGroup preserves unresolved_member.N options in ordinal order after resolved members
        let mut members = BTreeSet::new();
        members.insert(OccurrencePath::from_iter([occ_a.clone()]));
        members.insert(OccurrencePath::from_iter([occ_b.clone()]));
        let mut native_options = BTreeMap::new();
        native_options.insert(
            CodecName::new(&f3d, "unresolved_member.10").unwrap(),
            NativeOption::Text(Dimension::Literal(
                NonBlankString::new("doc/missing-ten").unwrap(),
            )),
        );
        native_options.insert(
            CodecName::new(&f3d, "unresolved_member.2").unwrap(),
            NativeOption::Text(Dimension::Literal(
                NonBlankString::new("doc/missing-two").unwrap(),
            )),
        );
        push_feature(
            &mut ir,
            "test:design:feature#rg",
            FeatureOperation::RigidGroup(Box::new(RigidGroup {
                members,
                native_options,
                source_settings: BTreeMap::new(),
            })),
        );

        let mut inv = Inventory::new("joint-targets", Format::F3d, Some(10.));
        inspect(&ir, &mut inv).unwrap();
        let h = inv.fusion_history.unwrap();
        assert_eq!(h.joints.len(), 4);
        assert_eq!(
            h.joints[0].members,
            vec![
                FusionJointMember::Unresolved(Some("f3d:doc-a/obj-1".into())),
                FusionJointMember::Unresolved(Some("f3d:doc-b/obj-2".into())),
            ]
        );
        assert_eq!(
            h.joints[1].members,
            vec![
                FusionJointMember::Unresolved(Some("f3d:[400]".into())),
                FusionJointMember::Unresolved(Some("f3d:[400]".into())),
            ]
        );
        assert_eq!(
            h.joints[2].members,
            vec![
                FusionJointMember::InContext {
                    assembly: root.as_str().into(),
                    path: vec![occ_a.as_str().into(), occ_c.as_str().into()],
                },
                FusionJointMember::Definition(root.as_str().into()),
            ]
        );
        assert_eq!(
            h.joints[3].members,
            vec![
                FusionJointMember::Occurrence(vec![occ_a.as_str().into()]),
                FusionJointMember::Occurrence(vec![occ_b.as_str().into()]),
                FusionJointMember::Unresolved(Some("f3d:doc/missing-two".into())),
                FusionJointMember::Unresolved(Some("f3d:doc/missing-ten".into())),
            ]
        );
    }
}
