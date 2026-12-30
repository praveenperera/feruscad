//! Check the operations and edge selections returned by the independent decoder

pub(super) mod bindings;

use super::{
    super::archive::own_options,
    build::Corner,
    recipe::{
        Along, BodyId, Curve, CurveId, Part, PointId, Recipe, Rule, Sketch, SketchId, Stated, Step,
    },
    structure::measure::SPECK,
    write::TIP,
};
use cadmpeg_ir::CadIr;
use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::Boolean as Operation;
use feruscad_kernel::{Placement, V3, v3};
use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadmpeg_ir::design::construction::InputReference;
use cadmpeg_ir::design::container::{Container, OrderedKind};
use cadmpeg_ir::design::dimension::Dimension;
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ids::{FeatureId, SketchEntityId, SketchId as DecodedId};
use cadmpeg_ir::design::ops::body::{PatternInstances, PatternSeeds};
use cadmpeg_ir::design::ops::datum::DatumElement;
use cadmpeg_ir::design::ops::dressup::{FilletSet, HoleBottom, HoleHead, HolePositions, HoleShape};
use cadmpeg_ir::design::ops::shared::{Limit, PatternLayout, RunSides, Spacing, Span};
use cadmpeg_ir::design::ops::sketch::{
    AngleOperands, AngleSector, DefiningRole, DistanceAxis, EntityDefinition, EntityRole, Operand,
    Planar, PlanarCurve, RadialMeasure, SketchEntity, SketchPlane, SketchRelation,
};
use cadmpeg_ir::design::ops::swept::{
    ExtrudeDirection, ExtrudeOrigin, SweepOrientation, SweepSection, Twist,
};
use cadmpeg_ir::design::options::{Boolean, BooleanOp, ProfileRef, Targets};
use cadmpeg_ir::design::parameter::{DesignParameter, ParameterValue};
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position};
use cadmpeg_ir::design::selection::{MemberOrder, PickTarget, Picked, Picks, PrincipalEntity};
use cadmpeg_ir::ids::BodyId as DecodedBody;
use cadmpeg_ir::scalar::{Angle, Fraction};
use cadmpeg_ir::units::FinitePoint2;
use cadmpeg_ir::units::UnitVector3;

/// A step of a timeline with its inputs, as the format library reads it
#[derive(Clone, Debug, PartialEq)]
enum ReadStep {
    /// A plane with its origin in mm, if it looks up
    Plane(Option<[f64; 3]>),
    /// A sketch
    Sketch(DecodedId),
    /// An extrusion
    Extrude {
        /// What it does to a body, or nothing for one that makes its own
        op: Option<BooleanOp>,
        /// Whether it starts away from its sketch
        is_offset: bool,
        /// Whether it goes up from there
        is_upward: bool,
        /// What it uses
        inputs: Inputs,
    },
    /// A revolution
    Revolve {
        /// What it does to a body, or nothing for one that makes its own
        op: Option<BooleanOp>,
        /// Whether it goes all the way around
        is_full: bool,
        /// The line that it turns around, if it is a single one of a sketch
        axis: Option<SketchEntityId>,
        /// What it uses
        inputs: Inputs,
    },
    /// A sweep that joins what it makes with a body
    Swept {
        /// How far it turns on the way, in radians
        twist: Option<f64>,
        /// The ends in mm of the edge that it follows, if the library traced a single one
        path: Option<[[f64; 3]; 2]>,
        /// What it uses
        inputs: Inputs,
    },
    /// Copies of an item around an axis
    Around {
        /// The item, if it is a single one
        seed: Option<FeatureId>,
        /// The circle that gives the axis, if it is a single one of a sketch
        circle: Option<SketchEntityId>,
        /// How many there are with the first one
        count: Option<f64>,
        /// The angle over which they spread, in radians
        turn: Option<f64>,
    },
    /// A plain hole
    Hole {
        /// Whether it goes through everything
        is_through: bool,
        /// Whether it goes up from its sketch
        is_upward: bool,
        /// The sketch whose plane gives the direction, if it is a single one
        carrier: Option<DecodedId>,
        /// The point where it starts, if it is a single one of a sketch
        center: Option<SketchEntityId>,
        /// The body that it changes, if it is a single one
        target: Option<DecodedBody>,
        /// The diameter in mm
        diameter: Option<f64>,
        /// The angle at the tip, in radians
        tip: Option<f64>,
    },
    /// A fillet with the ends in mm of each edge that the library traced through the solids of all
    /// steps. An edge that it could not trace is nothing
    Fillet(Vec<Option<[[f64; 3]; 2]>>),
    /// A chamfer with its edges like those of a fillet
    Chamfer(Vec<Option<[[f64; 3]; 2]>>),
    /// A motion of bodies with the rows of its matrix in mm, if the library could compose one
    Move(Option<[[f64; 4]; 3]>),
    /// A combination of two bodies
    Combine {
        /// What happens to the material of both
        op: BooleanOp,
        /// The body that stays
        target: DecodedBody,
        /// The body that is used up
        tool: DecodedBody,
    },
    /// Any other step, by its kind
    Other,
}

/// What an item makes from the region of a sketch, and on which body
#[derive(Clone, Debug, PartialEq)]
struct Inputs {
    /// The sketch and the curves around all its regions, if the library read them
    profile: Option<(DecodedId, Vec<SketchEntityId>)>,
    /// The body that it changes, or nothing for an item that makes its own or has several
    target: Option<DecodedBody>,
}

impl Inputs {
    fn of(profile: &ProfileRef, boolean: Option<&Boolean>) -> Self {
        Self {
            profile: regions(&profile.picks),
            target: match boolean {
                Some(Boolean::Apply {
                    targets: Some(own), ..
                }) => only_target(own),
                _ => None,
            },
        }
    }
}

fn only_target(targets: &Targets) -> Option<DecodedBody> {
    match targets {
        Targets::Selected(own) => only_body(&own.picks),
        _ => None,
    }
}

/// The curves around some regions of a single sketch, with those of their holes
fn regions<O: MemberOrder>(picked: &Picks<O>) -> Option<(DecodedId, Vec<SketchEntityId>)> {
    let mut found: Option<(DecodedId, Vec<SketchEntityId>)> = None;
    for own in picks(picked) {
        let PickTarget::SketchRegion { sketch, region } = &own.target else {
            return None;
        };
        let (of, around) = found.get_or_insert_with(|| (sketch.clone(), Vec::new()));
        let uses = region.outer.iter().chain(region.holes.iter().flatten());
        for own in uses {
            // a part of a curve is no curve of a loop
            if own.fragment.is_some() || of != sketch {
                return None;
            }
            around.push(own.entity.clone());
        }
    }
    found
}

/// A step of a timeline with its name in the file
type ReadFeature<'a> = (&'a FeatureId, ReadStep);

impl ReadStep {
    fn of(operation: &FeatureOperation, sizes: &[DesignParameter]) -> Self {
        match operation {
            FeatureOperation::Datum(datum) => match &datum.element {
                DatumElement::Plane(plane) => {
                    let own = plane.resolved.as_ref();
                    let own = own.filter(|own| own.normal == UnitVector3::Z_AXIS);
                    Self::Plane(own.map(|own| {
                        let at = own.origin.get();
                        [at.x, at.y, at.z]
                    }))
                }
                _ => Self::Other,
            },
            FeatureOperation::Sketch(id) => Self::Sketch(id.clone()),
            FeatureOperation::Extrude(extrude) => Self::Extrude {
                op: match &extrude.output.boolean {
                    Some(Boolean::Apply { op, .. }) => Some(op.clone()),
                    Some(Boolean::NewBody) => None,
                    None => return Self::Other,
                },
                is_offset: matches!(extrude.origin, Some(ExtrudeOrigin::Offset(_))),
                is_upward: match &extrude.direction {
                    Some(ExtrudeDirection::ProfileNormal { reversed }) => {
                        *reversed == Some(Dimension::Literal(false))
                    }
                    Some(ExtrudeDirection::Along { direction, .. }) => {
                        direction.resolved == Some(UnitVector3::Z_AXIS)
                    }
                    None => false,
                },
                inputs: Inputs::of(&extrude.profile, extrude.output.boolean.as_ref()),
            },
            FeatureOperation::Revolve(revolve) => Self::Revolve {
                op: match &revolve.output.boolean {
                    Some(Boolean::Apply { op, .. }) => Some(op.clone()),
                    Some(Boolean::NewBody) => None,
                    None => return Self::Other,
                },
                is_full: revolve
                    .span
                    .as_ref()
                    .is_some_and(|span| is_full_turn(span, sizes)),
                axis: revolve
                    .axis
                    .as_ref()
                    .and_then(|axis| match axis.inputs.as_slice() {
                        [input] => only_curve(input.reference.as_ref()?),
                        _ => None,
                    }),
                inputs: Inputs::of(&revolve.profile, revolve.output.boolean.as_ref()),
            },
            FeatureOperation::Sweep(sweep) => {
                let share = |own: &Option<Dimension<Fraction>>| {
                    evaluated(own.as_ref()?, sizes, |own| own.get())
                };
                let extent = sweep.extent.as_ref();
                let extent = extent.map(|own| [share(&own.along), share(&own.against)]);
                let SweepSection::Profile(profile) = &sweep.section else {
                    return Self::Other;
                };
                let is_plain = extent == Some([Some(1.0), Some(0.0)])
                    && sweep.controls.orientation == Some(SweepOrientation::FollowPath)
                    && sweep.controls.scaling.is_none()
                    && sweep.guides.is_empty()
                    && matches!(
                        sweep.output.boolean,
                        Some(Boolean::Apply {
                            op: BooleanOp::Join,
                            ..
                        })
                    );
                if !is_plain {
                    return Self::Other;
                }
                Self::Swept {
                    twist: match &sweep.controls.twist {
                        Some(Twist::Angle(own)) => evaluated(own, sizes, |own| own.get()),
                        _ => None,
                    },
                    path: match picks(&sweep.path.picks)[..] {
                        [one] => traced(one),
                        _ => None,
                    },
                    inputs: Inputs::of(profile, sweep.output.boolean.as_ref()),
                }
            }
            FeatureOperation::Pattern(pattern) => {
                let PatternLayout::Circular(layout) = &pattern.layout else {
                    return Self::Other;
                };
                let Spacing::Span { count, span } = &layout.angular.spacing else {
                    return Self::Other;
                };
                let is_plain = layout.angular.sides == Some(RunSides::One)
                    && layout.angular.seed.is_none()
                    && layout.radial.is_none()
                    && pattern.instances == PatternInstances::Implicit(Vec::new());
                if !is_plain {
                    return Self::Other;
                }
                Self::Around {
                    seed: match &pattern.seeds {
                        PatternSeeds::Features { features, .. } => only_feature(&features.picks),
                        _ => None,
                    },
                    circle: match layout.axis.inputs.as_slice() {
                        [input] => input.reference.as_ref().and_then(only_curve),
                        _ => None,
                    },
                    count: count
                        .as_ref()
                        .and_then(|own| evaluated(own, sizes, |own| f64::from(*own))),
                    turn: span
                        .as_ref()
                        .and_then(|own| evaluated(own, sizes, |own| own.get())),
                }
            }
            FeatureOperation::Hole(hole) => {
                let way = hole.direction.as_ref().and_then(|d| d.resolved.as_ref());
                let HoleShape::Bore(bore) = &hole.shape else {
                    return Self::Other;
                };
                let Some(HoleBottom::DrillPoint { angle, .. }) = &bore.bottom else {
                    return Self::Other;
                };
                let is_plain = bore.head == Some(HoleHead::Plain)
                    && bore.taper.is_none()
                    && hole.thread.is_none()
                    && hole.standard.is_none()
                    && hole.series.is_empty();
                let (HolePositions::Points { points, .. }, true) = (&hole.positions, is_plain)
                else {
                    return Self::Other;
                };
                Self::Hole {
                    is_through: matches!(hole.extent, Some(Limit::ThroughAll)),
                    is_upward: way == Some(&UnitVector3::Z_AXIS),
                    carrier: hole.start.as_ref().and_then(|own| only_plane(&own.picks)),
                    center: only_entity(&points.picks),
                    target: hole.targets.as_ref().and_then(only_target),
                    diameter: bore
                        .diameter
                        .as_ref()
                        .and_then(|own| evaluated(own, sizes, |own| own.get())),
                    tip: angle
                        .as_ref()
                        .and_then(|own| evaluated(own, sizes, |own| own.get())),
                }
            }
            FeatureOperation::Fillet(fillet) => {
                let edges = fillet.sets.iter().flat_map(|set| match set {
                    FilletSet::Edges { edges, .. } => picks(&edges.picks),
                    _ => Vec::new(),
                });
                Self::Fillet(edges.map(traced).collect())
            }
            FeatureOperation::Chamfer(chamfer) => {
                let edges = chamfer.sets.iter().flat_map(|set| picks(&set.edges.picks));
                Self::Chamfer(edges.map(traced).collect())
            }
            FeatureOperation::TransformBodies(motion) => {
                let resolved = motion.transformation.resolved;
                Self::Move(resolved.map(|matrix| matrix.affine_rows()))
            }
            FeatureOperation::Combine(combine) => {
                let target = combine
                    .target
                    .as_ref()
                    .and_then(|own| only_body(&own.picks));
                let tool = only_body(&combine.tools.picks);
                match (&combine.op, target.zip(tool)) {
                    (Some(op), Some((target, tool))) => Self::Combine {
                        op: op.clone(),
                        target,
                        tool,
                    },
                    _ => Self::Other,
                }
            }
            _ => Self::Other,
        }
    }
}

fn is_full_turn(span: &Span<Angle>, sizes: &[DesignParameter]) -> bool {
    let Span::Between { start, end } = span else {
        return false;
    };
    let turn = match &**end {
        Limit::ThroughAll => return matches!(**start, Limit::AtOrigin),
        Limit::Amount(turn) => evaluated(turn, sizes, |turn| turn.get()),
        _ => None,
    };
    matches!(**start, Limit::AtOrigin) && turn.is_some_and(|turn| (turn.abs() - TAU).abs() < SPECK)
}

/// The value of a dimension that the file states or computes
fn evaluated<T>(
    of: &Dimension<T>,
    sizes: &[DesignParameter],
    literal: impl Fn(&T) -> f64,
) -> Option<f64> {
    match of {
        Dimension::Literal(own) => Some(literal(own)),
        Dimension::Parameter(id) => {
            let size = sizes.iter().find(|size| size.id == *id)?;
            match size.value.as_ref()? {
                ParameterValue::Number(own) => Some(own.get()),
                ParameterValue::Integer(own) => i32::try_from(*own).ok().map(f64::from),
                _ => None,
            }
        }
        _ => None,
    }
}

fn only_feature<O: MemberOrder>(picked: &Picks<O>) -> Option<FeatureId> {
    match picks(picked)[..] {
        [one] => match &one.target {
            PickTarget::FeatureResult(id) => Some(id.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn only_curve(picked: &InputReference) -> Option<SketchEntityId> {
    let InputReference::Picks(selection) = picked else {
        return None;
    };
    only_entity(&selection.picks)
}

/// The point or curve of a selection that has a single one
fn only_entity<O: MemberOrder>(picked: &Picks<O>) -> Option<SketchEntityId> {
    match picks(picked)[..] {
        [one] => match &one.target {
            PickTarget::SketchEntity(own) => Some(own.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The sketch of a selection that has only its plane
fn only_plane<O: MemberOrder>(picked: &Picks<O>) -> Option<DecodedId> {
    match picks(picked)[..] {
        [one] => match &one.target {
            PickTarget::SketchFrame {
                sketch,
                entity: PrincipalEntity::XyPlane,
            } => Some(sketch.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn picks<O: MemberOrder>(picks: &Picks<O>) -> Vec<&Picked> {
    match picks {
        Picks::Unread => Vec::new(),
        Picks::Named(members) => members.as_slice().iter().collect(),
        Picks::Rule { terms, .. } => {
            let seeds = terms.iter().flat_map(|term| term.seeds.as_slice());
            seeds.collect()
        }
    }
}

/// The body of a selection that has a single one
fn only_body<O: MemberOrder>(picked: &Picks<O>) -> Option<DecodedBody> {
    match picks(picked)[..] {
        [one] => match one.resolved.as_deref()? {
            [EntityRef::Body(body)] => Some(body.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn traced(edge: &Picked) -> Option<[[f64; 3]; 2]> {
    let is_one = |found: &&Vec<EntityRef>| matches!(found[..], [EntityRef::Edge(_)]);
    edge.resolved.as_ref().filter(is_one)?;
    let ends = edge.witness.as_ref()?.endpoints.as_ref()?;
    let mut ends = ends.each_ref().map(|end| {
        let at = end.get();
        [at.x, at.y, at.z]
    });
    ends.sort_by(|a, b| a[2].total_cmp(&b[2]));
    Some(ends)
}

/// The library lists features in an order of its own, and the timeline names them in theirs
fn decoded_steps(ir: &CadIr) -> Vec<ReadFeature<'_>> {
    let members = ir.design.containers.iter().filter_map(|c| match c {
        Container::Ordered {
            kind: OrderedKind::Timeline,
            members,
            ..
        } => Some(members),
        _ => None,
    });
    let features = members.flatten().filter_map(|member| {
        let Member::Feature(id) = member else {
            return None;
        };
        ir.design.features.iter().find(|f| f.id == *id)
    });
    features
        .map(|f| {
            (
                &f.id,
                ReadStep::of(&f.definition.operation, &ir.design.parameters),
            )
        })
        .collect()
}

// match the decoded geometry in its own sketch by both coordinates and curve
// roles, so coincident centers of distinct curves remain distinguishable, then
// verify both driving dimensions and geometric constraints
struct SketchMap<'a> {
    points: &'a [SketchEntityId],
    curves: &'a [SketchEntityId],
}

impl SketchMap<'_> {
    fn entity(&self, part: Part, actual: &SketchEntityId) -> bool {
        match part {
            Part::Point(p) => self.points.get(p.index()) == Some(actual),
            Part::Curve(c) => self.curves.get(c.index()) == Some(actual),
            Part::Origin => false,
        }
    }

    fn operand(&self, expected: Part, actual: &Operand<Planar>) -> bool {
        match actual {
            Operand::Frame(PrincipalEntity::Origin) => expected == Part::Origin,
            Operand::Entity(id) => self.entity(expected, id),
            _ => false,
        }
    }

    // Fusion distances are unsigned and geometric relations are symmetric in their two operands
    fn pair(&self, from: Part, to: Part, a: &Operand<Planar>, b: &Operand<Planar>) -> bool {
        (self.operand(from, a) && self.operand(to, b))
            || (self.operand(from, b) && self.operand(to, a))
    }

    fn matches(&self, rule: Rule, actual: &SketchRelation<Planar>) -> bool {
        match (rule, actual) {
            (
                Rule::Distance(from, to, axis, _),
                SketchRelation::Distance {
                    a,
                    b,
                    along: Some(along),
                    doubled: None,
                    ..
                },
            ) => {
                matches!(
                    (axis, along),
                    (Along::X, DistanceAxis::Horizontal)
                        | (Along::Y, DistanceAxis::Vertical)
                        | (Along::Shortest, DistanceAxis::Aligned)
                ) && self.pair(from, to, a, b)
            }
            (
                Rule::Radius(c, _),
                SketchRelation::Radial {
                    of,
                    measure: RadialMeasure::Radius,
                    ..
                },
            ) => self.entity(Part::Curve(c), of),
            (
                Rule::Angle(from, to, _),
                SketchRelation::Angle {
                    between: AngleOperands::Between([a, b]),
                    sector: None | Some(AngleSector::Minor),
                    ..
                },
            ) => self.pair(Part::Curve(from), Part::Curve(to), a, b),
            (Rule::Coincident(from, to), SketchRelation::Coincident { a, b }) => {
                self.pair(from, to, a, b)
            }
            (Rule::Horizontal(line), SketchRelation::Horizontal { a, b: None }) => {
                self.operand(Part::Curve(line), a)
            }
            (Rule::Vertical(line), SketchRelation::Vertical { a, b: None }) => {
                self.operand(Part::Curve(line), a)
            }
            (Rule::Level(from, to), SketchRelation::Horizontal { a, b: Some(b) }) => {
                self.pair(from, to, a, b)
            }
            (Rule::Plumb(from, to), SketchRelation::Vertical { a, b: Some(b) }) => {
                self.pair(from, to, a, b)
            }
            (Rule::Parallel(from, to), SketchRelation::Parallel { a, b }) => {
                self.pair(Part::Curve(from), Part::Curve(to), a, b)
            }
            (Rule::Perpendicular(from, to), SketchRelation::Perpendicular { a, b }) => {
                self.pair(Part::Curve(from), Part::Curve(to), a, b)
            }
            (Rule::SameLength(from, to), SketchRelation::Equal { members })
                if members.len() == 2 =>
            {
                self.pair(Part::Curve(from), Part::Curve(to), &members[0], &members[1])
            }
            _ => false,
        }
    }
}

fn near(sketch: &Sketch, point: PointId, value: &FinitePoint2) -> bool {
    let [x, y] = sketch.place(point);
    let at = value.get();
    (x - at.u).abs() < SPECK && (y - at.v).abs() < SPECK
}

fn roles_match(
    sketch: &Sketch,
    point: PointId,
    curves: &[SketchEntityId],
    actual: &[EntityRole<Planar>],
) -> bool {
    let mut expected = Vec::new();
    for (c, curve) in sketch.curves() {
        let of = &curves[c.index()];
        if let Some([start, end]) = curve.ends() {
            if start == point {
                expected.push((of, DefiningRole::Start));
            }
            if end == point {
                expected.push((of, DefiningRole::End));
            }
        }
        if curve.center() == Some(point) {
            expected.push((of, DefiningRole::Center));
        }
    }
    if expected.len() != actual.len() {
        return false;
    }
    let mut used = vec![false; actual.len()];
    expected.into_iter().all(|(of, role)| {
        actual
            .iter()
            .enumerate()
            .position(|(i, got)| !used[i] && &got.of == of && got.role == role)
            .is_some_and(|i| {
                used[i] = true;
                true
            })
    })
}

fn match_geometric(
    map: &SketchMap<'_>,
    expected: &[Rule],
    actual: &[&SketchRelation<Planar>],
    used: &mut [bool],
) -> bool {
    let Some((&first, rest)) = expected.split_first() else {
        return true;
    };
    for (i, &relation) in actual.iter().enumerate() {
        if !used[i] && map.matches(first, relation) {
            used[i] = true;
            if match_geometric(map, rest, actual, used) {
                return true;
            }
            used[i] = false;
        }
    }
    false
}

type DimCheck<'a> = (String, Rule, &'a SketchRelation<Planar>);

fn verify_sketch(
    sketch: &Sketch,
    decoded_id: &DecodedId,
    ir: &CadIr,
    dims: &[DimCheck<'_>],
    geom_actual: &[&SketchRelation<Planar>],
) -> Result<Found> {
    let geom_expected: Vec<Rule> = sketch
        .all_rules()
        .iter()
        .copied()
        .filter(|rule| rule.size().is_none())
        .collect();
    ensure!(
        geom_expected.len() == geom_actual.len(),
        "geometric sketch constraint count changed"
    );

    let entities: Vec<&SketchEntity<Planar>> = ir
        .design
        .sketch_entities
        .iter()
        .filter(|e| &e.sketch == decoded_id)
        .collect();
    let decoded_points: Vec<&SketchEntity<Planar>> = entities
        .iter()
        .copied()
        .filter(|e| matches!(e.definition, EntityDefinition::Free(PlanarCurve::Point(_))))
        .collect();
    let decoded_curves: Vec<&SketchEntity<Planar>> = entities
        .iter()
        .copied()
        .filter(|e| {
            matches!(
                e.definition,
                EntityDefinition::Free(
                    PlanarCurve::Line { .. } | PlanarCurve::Arc { .. } | PlanarCurve::Circle { .. }
                )
            )
        })
        .collect();

    let curve_candidates: Vec<Vec<usize>> = sketch
        .curves()
        .map(|(_, curve)| {
            decoded_curves
                .iter()
                .enumerate()
                .filter_map(|(i, entity)| {
                    let EntityDefinition::Free(geometry) = &entity.definition else {
                        return None;
                    };
                    let ok = match (curve, geometry) {
                        (Curve::Line { start: a, end: b }, PlanarCurve::Line { start, end }) => {
                            near(sketch, a, start) && near(sketch, b, end)
                        }
                        (
                            Curve::Arc {
                                center: p,
                                start: a,
                                end: b,
                            },
                            PlanarCurve::Arc { center, .. },
                        ) => {
                            near(sketch, p, center)
                                && geometry.ends().is_some_and(|[start, end]| {
                                    near(sketch, a, &start) && near(sketch, b, &end)
                                })
                        }
                        (
                            Curve::Circle {
                                center: p,
                                radius: r,
                            },
                            PlanarCurve::Circle { center, radius },
                        ) => near(sketch, p, center) && (r.mm() - radius.get()).abs() < SPECK,
                        _ => false,
                    };
                    ok.then_some(i)
                })
                .collect()
        })
        .collect();

    let point_candidates: Vec<(PointId, Vec<usize>)> = sketch
        .points()
        .map(|(p, _)| {
            let cands = decoded_points
                .iter()
                .enumerate()
                .filter_map(|(i, entity)| {
                    let EntityDefinition::Free(PlanarCurve::Point(pos)) = &entity.definition else {
                        return None;
                    };
                    near(sketch, p, pos).then_some(i)
                })
                .collect();
            (p, cands)
        })
        .collect();

    struct Search<'a> {
        sketch: &'a Sketch,
        decoded_points: &'a [&'a SketchEntity<Planar>],
        decoded_curves: &'a [&'a SketchEntity<Planar>],
        curve_candidates: &'a [Vec<usize>],
        point_candidates: &'a [(PointId, Vec<usize>)],
        dims: &'a [DimCheck<'a>],
        geom_expected: &'a [Rule],
        geom_actual: &'a [&'a SketchRelation<Planar>],
        used_curves: Vec<bool>,
        used_points: Vec<bool>,
        curves: Vec<SketchEntityId>,
        points: Vec<SketchEntityId>,
        first_dim_error: Option<String>,
        saw_mapping: bool,
    }

    impl Search<'_> {
        fn assign_curves(&mut self, index: usize) -> bool {
            if index == self.curve_candidates.len() {
                return self.assign_points(0);
            }
            for &cand in &self.curve_candidates[index] {
                if self.used_curves[cand] {
                    continue;
                }
                self.used_curves[cand] = true;
                self.curves.push(self.decoded_curves[cand].id.clone());
                if self.assign_curves(index + 1) {
                    return true;
                }
                self.curves.pop();
                self.used_curves[cand] = false;
            }
            false
        }

        fn assign_points(&mut self, index: usize) -> bool {
            if index == self.point_candidates.len() {
                self.saw_mapping = true;
                let map = SketchMap {
                    points: &self.points,
                    curves: &self.curves,
                };
                for (name, rule, relation) in self.dims {
                    if !map.matches(*rule, relation) {
                        if self.first_dim_error.is_none() {
                            self.first_dim_error = Some(name.clone());
                        }
                        return false;
                    }
                }
                let mut used = vec![false; self.geom_actual.len()];
                return match_geometric(&map, self.geom_expected, self.geom_actual, &mut used);
            }
            let (point, cands) = &self.point_candidates[index];
            for &cand in cands {
                if self.used_points[cand] {
                    continue;
                }
                let entity = self.decoded_points[cand];
                if !roles_match(self.sketch, *point, &self.curves, &entity.roles) {
                    continue;
                }
                self.used_points[cand] = true;
                self.points.push(entity.id.clone());
                if self.assign_points(index + 1) {
                    return true;
                }
                self.points.pop();
                self.used_points[cand] = false;
            }
            false
        }
    }

    let mut search = Search {
        sketch,
        decoded_points: &decoded_points,
        decoded_curves: &decoded_curves,
        curve_candidates: &curve_candidates,
        point_candidates: &point_candidates,
        dims,
        geom_expected: &geom_expected,
        geom_actual,
        used_curves: vec![false; decoded_curves.len()],
        used_points: vec![false; decoded_points.len()],
        curves: Vec::with_capacity(curve_candidates.len()),
        points: Vec::with_capacity(point_candidates.len()),
        first_dim_error: None,
        saw_mapping: false,
    };
    if search.assign_curves(0) {
        return Ok(Found {
            id: decoded_id.clone(),
            points: search.points,
            curves: search.curves,
        });
    }
    if let Some(name) = search.first_dim_error {
        eyre::bail!("wrong sketch members or direction for {name}");
    }
    if !search.saw_mapping {
        if let Some((name, _, _)) = dims.first() {
            eyre::bail!("wrong sketch members or direction for {name}");
        }
        eyre::bail!("could not match decoded sketch entities");
    }
    eyre::bail!("wrong geometric sketch constraints")
}

/// The first step of a timeline after which each body is there
fn first_steps(ir: &CadIr, steps: &[ReadFeature<'_>]) -> Result<BTreeMap<DecodedBody, FeatureId>> {
    let limits = own_options().policy.limits;
    let mut states = ir.state_bodies();
    let mut first = BTreeMap::new();
    for (id, _) in steps {
        let after = Evaluated::State(Position::After(Member::Feature((*id).clone())));
        let evaluations = ir.design.evaluations.iter().enumerate();
        let own = evaluations.filter(|(_, own)| own.of == after && own.content.is_some());
        for (index, _) in own {
            for body in states.at(index, &limits)? {
                let body = DecodedBody::mint(*body)?;
                first.entry(body).or_insert_with(|| (*id).clone());
            }
        }
    }
    Ok(first)
}

/// Each body that a step uses has to come from the step that made it
fn check_bodies(recipe: &Recipe, ir: &CadIr, steps: &[ReadFeature<'_>]) -> Result<()> {
    let first = first_steps(ir, steps)?;
    let mut makers = BTreeMap::new();
    for (step, (id, read)) in recipe.steps().zip(steps) {
        if let Some(body) = step.made() {
            makers.insert(body, *id);
        }
        let check = |role: &str, own: BodyId, found: Option<&DecodedBody>| {
            let maker = found.and_then(|found| first.get(found));
            let wanted = makers.get(&own).copied();
            ensure!(
                wanted.is_some() && wanted == maker,
                "decoded {role} changed: {maker:?} made it and not {wanted:?}"
            );
            Ok(())
        };
        match (step, read) {
            (
                Step::Combine { body, tool, .. },
                ReadStep::Combine {
                    target, tool: used, ..
                },
            ) => {
                check("target of a combination", *body, Some(target))?;
                check("tool of a combination", *tool, Some(used))?;
            }
            (Step::Hole { body, .. }, ReadStep::Hole { target, .. }) => {
                check("target of a hole", *body, target.as_ref())?;
            }
            (
                Step::Raised { body, .. } | Step::Turned { body, .. } | Step::Swept { body, .. },
                ReadStep::Extrude { inputs, .. }
                | ReadStep::Revolve { inputs, .. }
                | ReadStep::Swept { inputs, .. },
            ) => check("target of a profile", *body, inputs.target.as_ref())?,
            _ => {}
        }
    }
    Ok(())
}

/// A sketch as the library read it, with its points and curves in the order of the recipe
struct Found {
    id: DecodedId,
    points: Vec<SketchEntityId>,
    curves: Vec<SketchEntityId>,
}

/// Each step has to use the points, curves and regions of its own sketch
fn check_drawings(
    recipe: &Recipe,
    steps: &[ReadFeature<'_>],
    sketches: &BTreeMap<SketchId, Found>,
) -> Result<()> {
    for (step, (_, read)) in recipe.steps().zip(steps) {
        let Some(sketch) = step.sketch() else {
            continue;
        };
        let own = sketches.get(&sketch).ok_or_eyre("a step has no sketch")?;
        let curve = |id: CurveId| own.curves.get(id.index());
        match (step, read) {
            (
                Step::Hole { center, .. },
                ReadStep::Hole {
                    carrier,
                    center: at,
                    ..
                },
            ) => {
                ensure!(
                    at.is_some() && at.as_ref() == own.points.get(center.index()),
                    "decoded position of a hole changed"
                );
                ensure!(
                    carrier.as_ref() == Some(&own.id),
                    "decoded carrier of a hole changed"
                );
            }
            (Step::Around { circle, .. }, ReadStep::Around { circle: at, .. }) => ensure!(
                at.is_some() && at.as_ref() == curve(*circle),
                "decoded axis of a pattern changed"
            ),
            (
                Step::Revolve { axis, .. } | Step::Turned { axis, .. },
                ReadStep::Revolve { axis: at, .. },
            ) => ensure!(
                at.is_some() && at.as_ref() == curve(*axis),
                "decoded axis of a revolution changed"
            ),
            _ => {}
        }
        if let ReadStep::Extrude { inputs, .. }
        | ReadStep::Revolve { inputs, .. }
        | ReadStep::Swept { inputs, .. } = read
        {
            let drawing = recipe.sketch_of(sketch);
            let around = drawing.curves().map(|(id, _)| id);
            let around = around.filter(|id| !drawing.is_guide(*id));
            let mut wanted: Vec<_> = around.filter_map(curve).cloned().collect();
            wanted.sort_unstable();
            let found = inputs.profile.clone().map(|(of, mut around)| {
                around.sort_unstable();
                (of, around)
            });
            ensure!(
                found == Some((own.id.clone(), wanted)),
                "decoded profile changed: {found:?}"
            );
        }
    }
    Ok(())
}

pub(super) fn features(
    recipe: &Recipe,
    ir: &CadIr,
    mut targets: bindings::Dimensions,
) -> Result<()> {
    let steps = decoded_steps(ir);
    ensure!(
        steps.len() == recipe.steps().count(),
        "incomplete decoded timeline"
    );
    let mut sketches = BTreeMap::new();
    let mut before = None;
    for (step, (id, found)) in recipe.steps().zip(&steps) {
        if let (Step::Sketch(id), ReadStep::Sketch(decoded)) = (step, found) {
            sketches.insert(*id, decoded.clone());
        }
        ensure!(
            is_as_stated(recipe, ir, step, found)?,
            "decoded operation changed: {found:?}"
        );
        if let ReadStep::Around { seed, .. } = found {
            ensure!(seed.as_ref() == before, "a pattern repeats another step");
        }
        before = Some(*id);
    }
    check_bodies(recipe, ir, &steps)?;
    let rules: usize = recipe
        .steps()
        .map(|step| match step {
            Step::Sketch(id) => recipe.sketch_of(*id).all_rules().len(),
            _ => 0,
        })
        .sum();
    ensure!(
        ir.design.sketch_constraints.len() == rules,
        "{rules} sketch constraints became {}",
        ir.design.sketch_constraints.len()
    );
    let mut dims_by_sketch: BTreeMap<SketchId, Vec<DimCheck<'_>>> = BTreeMap::new();
    let mut geom_by_sketch: BTreeMap<DecodedId, Vec<&SketchRelation<Planar>>> = BTreeMap::new();
    for constraint in &ir.design.sketch_constraints {
        let driver = match &constraint.relation {
            SketchRelation::Distance {
                value: Dimension::Parameter(p),
                ..
            }
            | SketchRelation::Radial {
                value: Dimension::Parameter(p),
                ..
            }
            | SketchRelation::Angle {
                value: Dimension::Parameter(p),
                ..
            } => Some(p),
            _ => None,
        };
        if let Some(driver) = driver {
            let name = ir
                .design
                .parameters
                .iter()
                .find(|p| &p.id == driver)
                .and_then(|p| p.name.as_ref())
                .ok_or_eyre("missing decoded dimension name")?
                .as_str();
            let (id, rule) = targets
                .remove(name)
                .ok_or_eyre("unexpected decoded dimension")?;
            ensure!(
                sketches.get(&id) == Some(&constraint.sketch),
                "wrong sketch members or direction for {name}"
            );
            dims_by_sketch.entry(id).or_default().push((
                name.to_owned(),
                rule,
                &constraint.relation,
            ));
        } else {
            geom_by_sketch
                .entry(constraint.sketch.clone())
                .or_default()
                .push(&constraint.relation);
        }
    }
    ensure!(targets.is_empty(), "missing decoded dimensions");
    let mut found = BTreeMap::new();
    for (id, decoded_id) in &sketches {
        let dims = dims_by_sketch.remove(id).unwrap_or_default();
        let geom = geom_by_sketch.remove(decoded_id).unwrap_or_default();
        let own = verify_sketch(recipe.sketch_of(*id), decoded_id, ir, &dims, &geom)?;
        found.insert(*id, own);
    }
    ensure!(geom_by_sketch.is_empty(), "unexpected sketch constraints");
    check_drawings(recipe, &steps, &found)
}

fn is_as_stated(recipe: &Recipe, ir: &CadIr, step: &Step, found: &ReadStep) -> Result<bool> {
    Ok(match (step, found) {
        (Step::Plane { level, .. }, ReadStep::Plane(Some(at))) => is_level(*at, level.value()),
        (Step::Sketch(id), ReadStep::Sketch(found)) => {
            let level = recipe.plane_of(*id).map_or(0.0, Stated::value);
            let mut sketches = ir.design.sketches.iter();
            let found = sketches.find(|own| own.id == *found);
            found.is_some_and(|own| lies_at(&own.plane, level))
        }
        (
            Step::Extrude { start, .. } | Step::Raised { start, .. },
            ReadStep::Extrude {
                op,
                is_offset,
                is_upward,
                ..
            },
        ) => {
            let is_same = match (step, op) {
                (Step::Raised { op, .. }, Some(own)) => is_joining(*op, own),
                (Step::Extrude { .. }, None) => true,
                _ => false,
            };
            is_same && *is_offset == start.is_some() && *is_upward
        }
        (
            Step::Revolve { .. },
            ReadStep::Revolve {
                op: None,
                is_full: true,
                ..
            },
        ) => true,
        (
            Step::Turned { op, .. },
            ReadStep::Revolve {
                op: Some(own),
                is_full: true,
                ..
            },
        ) => is_joining(*op, own),
        (
            Step::Swept {
                body,
                corner,
                twist,
                ..
            },
            ReadStep::Swept {
                twist: Some(found),
                path,
                ..
            },
        ) => {
            (found - twist.value().to_radians()).abs() < SPECK
                && are_edges(recipe, *body, &[*corner], &[*path])?
        }
        (
            Step::Around { count, turn, .. },
            ReadStep::Around {
                count: Some(many),
                turn: Some(angle),
                ..
            },
        ) => {
            let wanted = turn.as_ref().map_or(TAU, |turn| turn.value().to_radians());
            (many - count.value()).abs() < SPECK && (angle - wanted).abs() < SPECK
        }
        (Step::Move { by, .. }, ReadStep::Move(Some(rows))) => is_motion(*by, rows),
        (Step::Combine { op, .. }, ReadStep::Combine { op: found, .. }) => is_joining(*op, found),
        (
            Step::Hole { diameter, .. },
            ReadStep::Hole {
                is_through,
                is_upward,
                diameter: Some(wide),
                tip: Some(tip),
                ..
            },
        ) => {
            *is_through
                && *is_upward
                && (wide - recipe.length(*diameter)?.mm()).abs() < SPECK
                && (tip - TIP.to_radians()).abs() < SPECK
        }
        (Step::Fillet { body, corners, .. }, ReadStep::Fillet(edges))
        | (Step::Chamfer { body, corners, .. }, ReadStep::Chamfer(edges)) => {
            are_edges(recipe, *body, corners, edges)?
        }
        _ => false,
    })
}

/// Whether a place is straight above the origin at a level in mm
fn is_level([x, y, z]: [f64; 3], level: f64) -> bool {
    [x, y, z - level].iter().all(|off| off.abs() < SPECK)
}

/// Whether the axes of a sketch are those of the file at a level in mm
fn lies_at(plane: &SketchPlane, level: f64) -> bool {
    let SketchPlane::Placed(own) = plane else {
        return false;
    };
    own.resolved.as_ref().is_some_and(|own| {
        let at = own.origin.get();
        is_level([at.x, at.y, at.z], level)
            && [own.x_axis, own.y_axis, own.z_axis]
                == [
                    UnitVector3::X_AXIS,
                    UnitVector3::Y_AXIS,
                    UnitVector3::Z_AXIS,
                ]
    })
}

fn is_joining(op: Operation, found: &BooleanOp) -> bool {
    matches!(
        (op, found),
        (Operation::Join, BooleanOp::Join)
            | (Operation::Cut, BooleanOp::Cut)
            | (Operation::Common, BooleanOp::Intersect)
    )
}

/// Whether a matrix of rows puts every place where a motion puts it
fn is_motion(by: Placement, rows: &[[f64; 4]; 3]) -> bool {
    let [x, y, z, origin] = by.map().columns();
    let columns = [x, y, z, origin].map(|v| [v.x, v.y, v.z]);
    rows.iter().enumerate().all(|(row, own)| {
        let wanted = columns.iter().map(|column| column[row]);
        own.iter().zip(wanted).all(|(a, b)| (a - b).abs() < SPECK)
    })
}

/// Whether a reader found the edges over some corners, in their order
fn are_edges(
    recipe: &Recipe,
    body: BodyId,
    corners: &[PointId],
    edges: &[Option<[[f64; 3]; 2]>],
) -> Result<bool> {
    let is_near = |a: [f64; 3], b: V3| (v3(a[0], a[1], a[2]) - b).len() < SPECK;
    let mut are_there = edges.len() == corners.len();
    for (&corner, edge) in corners.iter().zip(edges) {
        let [low, high] = Corner::of(recipe, body, corner)?.edge();
        are_there &= edge.is_some_and(|[a, b]| is_near(a, low) && is_near(b, high));
    }
    Ok(are_there)
}
