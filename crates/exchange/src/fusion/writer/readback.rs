//! Check the operations and edge selections returned by the independent decoder

pub(super) mod bindings;

use super::{
    super::archive::options,
    build::Corner,
    recipe::{Along, BodyId, Curve, CurveId, Part, PointId, Recipe, Rule, Sketch, SketchId, Step},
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
use cadmpeg_ir::design::ops::dressup::FilletSet;
use cadmpeg_ir::design::ops::shared::{Limit, Span};
use cadmpeg_ir::design::ops::sketch::{
    AngleOperands, AngleSector, DefiningRole, DistanceAxis, EntityDefinition, EntityRole, Operand,
    Planar, PlanarCurve, RadialMeasure, SketchEntity, SketchRelation,
};
use cadmpeg_ir::design::ops::swept::{ExtrudeDirection, ExtrudeOrigin};
use cadmpeg_ir::design::options::{Boolean, BooleanOp};
use cadmpeg_ir::design::parameter::{DesignParameter, ParameterValue};
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position};
use cadmpeg_ir::design::selection::{MemberOrder, PickTarget, Picked, Picks, PrincipalEntity};
use cadmpeg_ir::ids::BodyId as DecodedBody;
use cadmpeg_ir::scalar::Angle;
use cadmpeg_ir::units::FinitePoint2;
use cadmpeg_ir::units::UnitVector3;

/// A step of a timeline with its inputs, as the format library reads it
#[derive(Clone, Debug, PartialEq)]
enum ReadStep {
    /// A sketch
    Sketch(DecodedId),
    /// An extrusion
    Extrude {
        /// Whether it takes material away
        is_cut: bool,
        /// Whether it starts away from its sketch
        is_offset: bool,
        /// Whether it goes up from there
        is_upward: bool,
    },
    /// A revolution to a new body
    Revolve {
        /// Whether it goes all the way around
        is_full: bool,
        /// The line that it turns around, if it is a single one of a sketch
        axis: Option<SketchEntityId>,
    },
    /// A hole
    Hole {
        /// Whether it goes through everything
        is_through: bool,
        /// Whether it goes up from its sketch
        is_upward: bool,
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

/// A step of a timeline with its name in the file
type ReadFeature<'a> = (&'a FeatureId, ReadStep);

impl ReadStep {
    fn of(operation: &FeatureOperation, sizes: &[DesignParameter]) -> Self {
        match operation {
            FeatureOperation::Sketch(id) => Self::Sketch(id.clone()),
            FeatureOperation::Extrude(extrude) => Self::Extrude {
                is_cut: matches!(
                    extrude.output.boolean,
                    Some(Boolean::Apply {
                        op: BooleanOp::Cut,
                        ..
                    })
                ),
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
            },
            FeatureOperation::Revolve(revolve) => Self::Revolve {
                is_full: revolve.output.boolean == Some(Boolean::NewBody)
                    && revolve
                        .span
                        .as_ref()
                        .is_some_and(|span| is_full_turn(span, sizes)),
                axis: revolve
                    .axis
                    .as_ref()
                    .and_then(|axis| match axis.inputs.as_slice() {
                        [input] => only_line(input.reference.as_ref()?),
                        _ => None,
                    }),
            },
            FeatureOperation::Hole(hole) => {
                let way = hole.direction.as_ref().and_then(|d| d.resolved.as_ref());
                Self::Hole {
                    is_through: matches!(hole.extent, Some(Limit::ThroughAll)),
                    is_upward: way == Some(&UnitVector3::Z_AXIS),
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
        Limit::Amount(Dimension::Literal(turn)) => Some(turn.get()),
        Limit::Amount(Dimension::Parameter(id)) => sizes
            .iter()
            .find(|size| size.id == *id)
            .and_then(|size| match size.value {
                Some(ParameterValue::Number(turn)) => Some(turn.get()),
                _ => None,
            }),
        _ => None,
    };
    matches!(**start, Limit::AtOrigin) && turn.is_some_and(|turn| (turn.abs() - TAU).abs() < SPECK)
}

fn only_line(picked: &InputReference) -> Option<SketchEntityId> {
    let InputReference::Picks(selection) = picked else {
        return None;
    };
    match picks(&selection.picks)[..] {
        [one] => match &one.target {
            PickTarget::SketchEntity(line) => Some(line.clone()),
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

const SPECK: f64 = 1e-6;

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
) -> Result<()> {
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
        return Ok(());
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
    let limits = options().policy.limits;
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

/// Each body that a combination uses has to come from the step that made it
fn check_combined_bodies(recipe: &Recipe, ir: &CadIr, steps: &[ReadFeature<'_>]) -> Result<()> {
    let first = first_steps(ir, steps)?;
    let mut makers = BTreeMap::new();
    for (step, (id, read)) in recipe.steps().zip(steps) {
        if let Some(body) = step.made() {
            makers.insert(body, *id);
        }
        let (
            Step::Combine { body, tool, .. },
            ReadStep::Combine {
                target, tool: used, ..
            },
        ) = (step, read)
        else {
            continue;
        };
        for (role, own, found) in [("target", body, target), ("tool", tool, used)] {
            let (wanted, maker) = (makers.get(own).copied(), first.get(found));
            ensure!(
                wanted.is_some() && wanted == maker,
                "decoded {role} of a combination changed: {maker:?} made it and not {wanted:?}"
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
    for (step, (_, found)) in recipe.steps().zip(&steps) {
        if let (Step::Sketch(id), ReadStep::Sketch(decoded)) = (step, found) {
            sketches.insert(*id, decoded.clone());
        }
        ensure!(
            is_as_stated(recipe, ir, step, found)?,
            "decoded operation changed: {found:?}"
        );
    }
    check_combined_bodies(recipe, ir, &steps)?;
    let rules: usize = recipe
        .steps()
        .map(|step| match step {
            Step::Sketch(id) => recipe.sketch_of(*id).all_rules().len(),
            _ => 0,
        })
        .sum();
    ensure!(
        ir.design.sketch_constraints.len() == rules,
        "sketch constraint count changed"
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
    for (id, decoded_id) in &sketches {
        let dims = dims_by_sketch.remove(id).unwrap_or_default();
        let geom = geom_by_sketch.remove(decoded_id).unwrap_or_default();
        verify_sketch(recipe.sketch_of(*id), decoded_id, ir, &dims, &geom)?;
    }
    ensure!(geom_by_sketch.is_empty(), "unexpected sketch constraints");
    Ok(())
}

fn is_as_stated(recipe: &Recipe, ir: &CadIr, step: &Step, found: &ReadStep) -> Result<bool> {
    Ok(match (step, found) {
        (Step::Sketch(_), ReadStep::Sketch(_)) => true,
        (
            Step::Extrude { start, .. } | Step::Pocket { start, .. },
            ReadStep::Extrude {
                is_cut,
                is_offset,
                is_upward,
            },
        ) => {
            *is_cut == matches!(step, Step::Pocket { .. })
                && *is_offset == start.is_some()
                && *is_upward
        }
        (
            Step::Revolve { sketch, axis, .. },
            ReadStep::Revolve {
                is_full: true,
                axis: Some(found),
            },
        ) => is_line(recipe.sketch_of(*sketch), *axis, ir, found),
        (Step::Move { by, .. }, ReadStep::Move(Some(rows))) => is_motion(*by, rows),
        (Step::Combine { op, .. }, ReadStep::Combine { op: found, .. }) => matches!(
            (op, found),
            (Operation::Join, BooleanOp::Join)
                | (Operation::Cut, BooleanOp::Cut)
                | (Operation::Common, BooleanOp::Intersect)
        ),
        (
            Step::Hole { .. },
            ReadStep::Hole {
                is_through,
                is_upward,
            },
        ) => *is_through && *is_upward,
        (Step::Fillet { body, corners, .. }, ReadStep::Fillet(edges))
        | (Step::Chamfer { body, corners, .. }, ReadStep::Chamfer(edges)) => {
            are_edges(recipe, *body, corners, edges)?
        }
        _ => false,
    })
}

/// Whether an entity of the file is a line of a sketch
fn is_line(sketch: &Sketch, line: CurveId, ir: &CadIr, found: &SketchEntityId) -> bool {
    let Curve::Line { start: a, end: b } = sketch.curve_of(line) else {
        return false;
    };
    let mut entities = ir.design.sketch_entities.iter();
    let entity = entities.find(|own| own.id == *found);
    entity.is_some_and(|own| match &own.definition {
        EntityDefinition::Free(PlanarCurve::Line { start, end }) => {
            near(sketch, a, start) && near(sketch, b, end)
        }
        _ => false,
    })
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
