//! Read-only records from the decoded design, independent of the active solids

use crate::{Inventory, Origin, Outcome, Transfer};
use cadmpeg_ir::{
    CadIr,
    design::{
        container::Container,
        dimension::{Dimension, ParameterRef, RefTarget},
        edit::{DependencyEdgeKind, DependencyNode},
        expr::{Expression, ExpressionToken, format_unit, print},
        feature::{FeatureOperation, OperationFamily},
        ids::SketchEntityId,
        ops::{
            shared::{JointKind, JointMotion},
            sketch::{AngleOperands, Operand, Planar, PlanarCurve, SketchConstraint},
        },
        parameter::{DesignParameter, ParameterDefinition, ParameterValue},
        refs::Member,
        timeline::Timelines,
        units::ValueKind,
    },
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
    /// Feature table in decoder order
    pub features: Vec<FusionFeature>,
    /// Feature order and rollback by product definition
    pub timelines: Vec<FusionTimeline>,
    /// Direct reads, including reads of earlier model states
    pub dependencies: Vec<FusionDependency>,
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

/// A planar sketch in the feature table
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
    /// Planar relations and dimensions
    pub constraints: Vec<FusionConstraint>,
    /// Evidence for the sketch
    pub origin: Origin,
}

/// A planar sketch entity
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

/// Solved geometry of a planar sketch entity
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
    /// Nonplanar result of a derived entity
    Spatial,
}

/// A planar relation with its local references
#[derive(Debug, Clone, Serialize)]
pub struct FusionConstraint {
    /// Constraint ID
    pub id: String,
    /// Saved name when available
    pub name: Option<String>,
    /// Relation type or native relation name
    pub kind: String,
    /// Principal sketch entity IDs, excluding frame and model picks
    pub entities: Vec<String>,
    /// Driving dimension for a supported dimensional relation
    pub dimension: Option<FusionDimension>,
    /// Evidence for the relation
    pub origin: Origin,
}

/// Binding of a dimension or flag
#[derive(Debug, Clone, Serialize)]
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

/// Record at one end of a dependency
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionNode {
    /// Parameter ID
    Parameter(String),
    /// Feature ID
    Feature(String),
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

/// A joint, as-built joint, mate or rigid group
#[derive(Debug, Clone, Serialize)]
pub struct FusionJoint {
    /// Feature ID
    pub feature: String,
    /// Motion, relation or native kind, if known
    pub kind: String,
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

fn curve(c: &PlanarCurve) -> FusionCurve {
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

fn dimension<T, U>(d: &Dimension<T>, literal: impl FnOnce(&T) -> U) -> FusionDimension<U> {
    match d {
        Dimension::Literal(n) => FusionDimension::Literal(literal(n)),
        Dimension::Parameter(id) => FusionDimension::Parameter(id.as_str().into()),
        Dimension::Negated(id) => FusionDimension::Negated(id.as_str().into()),
    }
}

fn entity(id: &SketchEntityId) -> String {
    id.as_str().into()
}

fn operands<'a>(items: impl IntoIterator<Item = &'a Operand<Planar>>) -> Vec<String> {
    items
        .into_iter()
        .filter_map(|o| match o {
            Operand::Entity(id) => Some(entity(id)),
            Operand::Frame(_) | Operand::Model(_) => None,
        })
        .collect()
}

fn constraint(c: &SketchConstraint<Planar>) -> FusionConstraint {
    use cadmpeg_ir::design::ops::sketch::{RadialMeasure, SketchRelation as R};
    let (kind, entities) = match &c.relation {
        R::Coincident { a, b } => ("coincident", operands([a, b])),
        R::Concentric { a, b } => ("concentric", operands([a, b])),
        R::Collinear { a, b } => ("collinear", operands([a, b])),
        R::Parallel { a, b } => ("parallel", operands([a, b])),
        R::Perpendicular { a, b } => ("perpendicular", operands([a, b])),
        R::Tangent { a, b, .. } => ("tangent", operands([a, b])),
        R::Curvature { a, b, .. } => ("curvature", operands([a, b])),
        R::Horizontal { a, b } => ("horizontal", operands(std::iter::once(a).chain(b))),
        R::Vertical { a, b } => ("vertical", operands(std::iter::once(a).chain(b))),
        R::Midpoint { point, of } | R::Pierce { point, curve: of } => {
            let kind = if matches!(c.relation, R::Midpoint { .. }) {
                "midpoint"
            } else {
                "pierce"
            };
            let mut ids = vec![entity(point)];
            ids.extend(operands([of]));
            (kind, ids)
        }
        R::Symmetric { a, b, about } => ("symmetric", operands([a, b, about])),
        R::Equal { members } => ("equal", operands(members)),
        R::EqualDistance { first, second } => {
            ("equal_distance", operands(first.iter().chain(second)))
        }
        R::Fixed { of } => ("fixed", operands([of])),
        R::Distance { a, b, .. } => ("distance", operands([a, b])),
        R::Angle { between, .. } => (
            "angle",
            match between {
                AngleOperands::Between(pair) => operands(pair),
                AngleOperands::Sweep(id) => vec![entity(id)],
                AngleOperands::Points(ids) => ids.iter().map(entity).collect(),
            },
        ),
        R::Radial { of, measure, .. } => (
            match measure {
                RadialMeasure::Radius => "radius",
                RadialMeasure::Diameter => "diameter",
                RadialMeasure::MajorRadius => "major_radius",
                RadialMeasure::MinorRadius => "minor_radius",
            },
            vec![entity(of)],
        ),
        R::Length { of, .. } => ("length", of.iter().map(entity).collect()),
        R::Offset(o) => ("offset", o.pairs.iter().flatten().map(entity).collect()),
        R::Pattern(p) => ("pattern", p.seeds.iter().map(entity).collect()),
        R::Polygon(p) => (
            "polygon",
            std::iter::once(&p.center)
                .chain(&p.edges)
                .chain(&p.circle)
                .map(entity)
                .collect(),
        ),
        R::Slot(s) => (
            "slot",
            s.centers.iter().chain(&s.edges).map(entity).collect(),
        ),
        R::Weight { pole, .. } => ("weight", vec![entity(pole)]),
        R::FixedLength { of } => ("fixed_length", of.iter().map(entity).collect()),
        R::FixedAngle { of } => ("fixed_angle", of.iter().map(entity).collect()),
        R::Native {
            kind,
            operands: items,
            ..
        } => (kind.as_str(), operands(items)),
    };
    FusionConstraint {
        id: c.id.as_str().into(),
        name: c.name.clone(),
        kind: kind.into(),
        entities,
        dimension: match &c.relation {
            R::Distance { value, .. } | R::Radial { value, .. } | R::Length { value, .. } => {
                Some(dimension(value, |n| n.get()))
            }
            R::Offset(o) => Some(dimension(&o.distance, |n| n.get())),
            R::Angle { value, .. } => Some(dimension(value, |n| n.get())),
            R::Weight { value, .. } => Some(dimension(value, |n| n.get())),
            _ => None,
        },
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
            id: entity(&e.id),
            kind: e.definition.solved_curve().map(curve),
            construction: e.construction,
            origin: origin(e.native_ref.is_some()),
        });
    }
    for c in &d.sketch_constraints {
        let &i = index
            .get(&c.sketch)
            .ok_or_eyre("unknown constraint sketch")?;
        sketches[i].constraints.push(constraint(c));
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
        let edges = graph.direct_edges(&reader);
        ensure!(
            edges.len() <= EDGES - dependencies.len(),
            "dependency edge limit"
        );
        for edge in edges {
            let (via, origin) = match edge.kind {
                DependencyEdgeKind::ExpressionRef => (FusionRead::Expression, Origin::Imported),
                DependencyEdgeKind::FeatureRef => (FusionRead::Feature, Origin::Imported),
                DependencyEdgeKind::OverrideRef => (FusionRead::Override, Origin::Imported),
                DependencyEdgeKind::ProgramRef => (FusionRead::Program, Origin::Imported),
                DependencyEdgeKind::StateRead => (FusionRead::State, Origin::Inferred),
                _ => (FusionRead::Unknown, Origin::Inferred),
            };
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

// the dependency index copies a container path per member, and state reads
// can expand to every preceding feature even in a compact design
fn timelines(ir: &CadIr) -> Result<Vec<FusionTimeline>> {
    let d = &ir.design;
    ensure!(
        d.scopes.len() <= 128 && d.containers.len() <= 128,
        "timeline scope or container limit"
    );
    let mut members = 0;
    for c in &d.containers {
        let n = match c {
            Container::Ordered { members, .. } => members.len(),
            Container::Unordered { members, .. } | Container::Unstated { members, .. } => {
                members.len()
            }
        };
        members += n;
        ensure!(
            members <= 2048 && c.id().as_str().len() <= 256,
            "timeline member or identifier limit"
        );
        ensure!(
            c.members().iter().all(|member| match member {
                Member::Feature(id) => id.as_str().len() <= 256,
                Member::Container(id) => id.as_str().len() <= 256,
            }),
            "timeline member identifier limit"
        );
    }
    let index = Timelines::new(d);
    let mut remaining = 4096;
    let mut result = Vec::with_capacity(d.scopes.len());
    for scope in &d.scopes {
        ensure!(
            scope.roots.len() <= 2048 && scope.roots.iter().all(|id| id.as_str().len() <= 256),
            "timeline root limit"
        );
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

fn extract(ir: &CadIr, timelines: Vec<FusionTimeline>) -> Result<FusionHistory> {
    let d = &ir.design;
    ensure!(
        d.features.len() <= 512 && d.parameters.len() <= 2048,
        "feature or parameter limit"
    );
    ensure!(
        d.entity_count() + ir.model.articulations.len() <= 16_384,
        "design record limit"
    );
    let mut ids = HashSet::new();
    for id in d
        .features
        .iter()
        .map(|f| f.id.as_str())
        .chain(d.parameters.iter().map(|p| p.id.as_str()))
    {
        ensure!(id.len() <= 256, "dependency identifier limit");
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
    Ok(FusionHistory {
        parameters: d
            .parameters
            .iter()
            .map(|p| parameter(p, &mut remaining))
            .collect::<Result<_>>()?,
        sketches: sketches(ir)?,
        features,
        timelines,
        dependencies: dependencies(ir)?,
        joints,
        articulations,
    })
}

pub(super) fn inspect(ir: &CadIr, inv: &mut Inventory) -> Result<usize> {
    // assembly presence also traverses the timelines to exclude rolled-back instances
    let timelines = timelines(ir).map_err(|_| crate::Refusal::LimitExceeded)?;
    let rolled_back = timelines
        .iter()
        .flat_map(|t| &t.steps)
        .filter(|s| s.rolled_back)
        .count();
    match extract(ir, timelines) {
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
    use super::{FusionRoot, inspect};
    use crate::{Format, Inventory, Origin};
    use cadmpeg_ir::{
        design::{
            dimension::{ParameterRef, RefTarget},
            expr::{Expression, ExpressionDialect},
            ids::{ContainerId, FeatureId, ParameterId},
            parameter::{DesignParameter, ParameterDefinition},
            units::Quantity,
        },
        examples::unit_cube,
        ids::ArticulationId,
        physics::{Articulation, PhysicsTarget},
        references::InstanceTarget,
    };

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
    fn a_dense_graph_never_returns_a_partial_edge_list() {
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
        assert!(over.fusion_history.is_none());
        assert_eq!(over.transfers[0].reason, "fusion_history_unavailable");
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
        assert_eq!(history.dependencies.len(), 32_768);
        assert_eq!(history.parameters[0].origin, Origin::Inferred);
    }
}
