//! Rebuild a part from the timeline, sketches and equations that a Fusion file holds, with other
//! values for its parameters

use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fmt::Debug;
use std::io::Cursor;

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::codec::DecodeOptions;
use cadmpeg_ir::design::construction::{ConstructionInput, InputReference, ScalarDimension};
use cadmpeg_ir::design::container::{Container, OrderedKind};
use cadmpeg_ir::design::dimension::{Dimension, ParameterRef, RefTarget};
use cadmpeg_ir::design::edit::{EvalError, Value, evaluate};
use cadmpeg_ir::design::expr::{Expression, ExpressionToken, Node, parse};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ids::{FeatureId, ParameterId, SketchEntityId, SketchId};
use cadmpeg_ir::design::ops::datum::DatumElement;
use cadmpeg_ir::design::ops::shared::{Limit, Span};
use cadmpeg_ir::design::ops::sketch::{
    DefiningRole, DistanceAxis, EntityDefinition, Operand, Planar, PlanarCurve, RadialMeasure,
    SketchEntity, SketchPlane, SketchRelation,
};
use cadmpeg_ir::design::ops::swept::{Extrude, ExtrudeOrigin, Revolve};
use cadmpeg_ir::design::options::{Boolean, BooleanOp, ProfileRef, Targets};
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position};
use cadmpeg_ir::design::selection::{
    MemberOrder, PickTarget, Picked, Picks, PrincipalEntity, SketchRegion,
};
use cadmpeg_ir::ids::BodyId;
use cadmpeg_ir::scalar::{Angle, Length};
use cadmpeg_ir::{CadIr, Codec};
use feruscad_kernel::{
    Affine, Affine2, Axis, Curve, Direction, Drawing, Loop, Pin, Plane, PlaneName, Profile, Sketch,
    SketchRule, Solid, Tolerance, V2, extrude, trig, v2, v3,
};

/// A saved design
pub struct Design {
    ir: CadIr,
}

/// The parts of a sketch at the places that its rules give them
struct Drawn {
    level: f64,
    points: BTreeMap<SketchEntityId, V2>,
    curves: BTreeMap<SketchEntityId, Shape>,
}

/// A curve between points of its sketch
enum Shape {
    Line([SketchEntityId; 2]),
    /// An arc counterclockwise from its start to its end
    Arc {
        center: SketchEntityId,
        ends: [SketchEntityId; 2],
    },
    Circle {
        center: SketchEntityId,
        radius: f64,
    },
}

impl Drawn {
    fn ends(&self, line: &SketchEntityId) -> [V2; 2] {
        let Shape::Line(ends) = &self.curves[line] else {
            panic!("{line:?} is no line");
        };
        ends.each_ref().map(|end| self.points[end])
    }

    /// The region inside of an outline that the file lists
    fn region(&self, outline: &SketchRegion) -> Profile {
        assert!(outline.holes.is_empty(), "a region has holes");
        let curves = outline.outer.iter().map(|own| &self.curves[&own.entity]);
        let mut left: Vec<_> = curves.collect();
        if let [Shape::Circle { center, radius }] = left[..] {
            let V2 { x, y } = self.points[center];
            let circle = Loop::circle(*radius).unwrap();
            return Profile::new(circle.moved(Affine2::shift(x, y)).unwrap()).unwrap();
        }
        let mut edges = Vec::new();
        let mut end = None;
        while !left.is_empty() {
            let next = left.iter().position(|own| {
                let [a, b] = own.ends();
                end.is_none_or(|end| a == end || b == end)
            });
            let next = left.swap_remove(next.expect("an outline is open"));
            let [a, b] = next.ends();
            let is_ahead = end.is_none_or(|end| a == end);
            end = Some(if is_ahead { b } else { a });
            let edge = self.edge(next);
            edges.push(if is_ahead { edge } else { edge.reversed() });
        }
        Profile::new(Loop::from_curves(&edges).unwrap()).unwrap()
    }

    fn edge(&self, own: &Shape) -> Curve {
        let [from, to] = own.ends().map(|end| self.points[end]);
        let Shape::Arc { center, .. } = own else {
            return Curve::Line { from, to };
        };
        let center = self.points[center];
        let [a, b] = [from, to].map(|end| end - center);
        let [start, end] = [a, b].map(|way| trig::atan2(way.y, way.x));
        let middle = start + (end - start).rem_euclid(TAU) / 2.;
        let radius = trig::hypot(a.x, a.y);
        let middle = center + v2(trig::cos(middle), trig::sin(middle)) * radius;
        Curve::arc_through(from, middle, to).unwrap()
    }
}

impl Shape {
    fn ends(&self) -> [&SketchEntityId; 2] {
        match self {
            Self::Line(ends) | Self::Arc { ends, .. } => ends.each_ref(),
            Self::Circle { .. } => panic!("a circle has no ends"),
        }
    }
}

/// The pins of a sketch while its rules are solved
struct Bench<'a> {
    solver: Sketch,
    pins: BTreeMap<&'a SketchEntityId, (Pin, V2)>,
    origin: Pin,
}

impl Bench<'_> {
    fn pin(&self, of: &Operand<Planar>) -> (Pin, V2) {
        match of {
            Operand::Frame(PrincipalEntity::Origin) => (self.origin, v2(0., 0.)),
            Operand::Entity(id) => *self.pins.get(id).expect("a rule holds a point"),
            other => panic!("unsupported part of a rule: {other:?}"),
        }
    }

    /// A point level with one and straight above or below another
    fn corner(&mut self, level: (Pin, V2), above: (Pin, V2)) -> Pin {
        let pin = self.solver.pin(v2(above.1.x, level.1.y));
        let (a, b) = (level.0, above.0);
        self.solver.require(SketchRule::Horizontal { a: pin, b: a });
        self.solver.require(SketchRule::Vertical { a: pin, b });
        pin
    }
}

impl Design {
    pub fn read(bytes: &[u8]) -> Self {
        let read = F3dCodec.decode(&mut Cursor::new(bytes), &DecodeOptions::default());
        Self {
            ir: read.unwrap().into_parts().0,
        }
    }

    /// The part after a person types one other expression, with the units of Fusion, or why a size
    /// has no value then
    pub fn edited(&self, name: &str, expression: &str) -> Result<Solid, EvalError> {
        let mut found = self.ir.design.parameters.iter();
        let id = found.find(|own| own.name.as_ref().is_some_and(|own| own.as_str() == name));
        let id = &id.unwrap_or_else(|| panic!("no parameter {name}")).id;
        let typed = parse(&plain(expression), &[], &[]).unwrap();
        let values = self.values((id, &typed))?;
        Ok(self.built(&values))
    }

    /// Every size computed from the equations of the file, and not from the values it caches
    fn values(&self, typed: (&ParameterId, &Node<ParameterRef>)) -> Result<Values, EvalError> {
        let sizes = self.ir.design.parameters.iter();
        let mut left: Vec<_> = sizes
            .map(|own| {
                let words = own.definition.expression().expect("a size has an equation");
                let tree = match (typed, words) {
                    ((id, typed), _) if own.id == *id => typed.clone(),
                    (_, Expression::Neutral(tree)) => tree.0.clone(),
                    (_, Expression::Source { tokens, .. }) => tree(tokens),
                };
                (&own.id, tree)
            })
            .collect();
        let mut known = BTreeMap::<ParameterId, Value>::new();
        while !left.is_empty() {
            let is_known = |own: &&ParameterRef| known.contains_key(target(own));
            let is_ready =
                |(_, tree): &(_, Node<ParameterRef>)| tree.references().iter().all(is_known);
            let next = left.iter().position(is_ready);
            let (id, tree) = left.swap_remove(next.expect("sizes follow from each other"));
            let value = evaluate(&tree, &mut |own| known.get(target(own)).cloned())?;
            known.insert(ParameterId::clone(id), value);
        }
        Ok(Values(known))
    }

    fn timeline(&self) -> Vec<(&FeatureId, &FeatureOperation)> {
        let members = self.ir.design.containers.iter().find_map(|own| match own {
            Container::Ordered {
                kind: OrderedKind::Timeline,
                members,
                ..
            } => Some(members),
            _ => None,
        });
        let steps = members.expect("a design has a timeline").iter();
        let steps = steps.map(|member| {
            let Member::Feature(id) = member else {
                panic!("unsupported member of a timeline: {member:?}");
            };
            let mut all = self.ir.design.features.iter();
            let own = all.find(|own| own.id == *id).unwrap();
            (id, &own.definition.operation)
        });
        steps.collect()
    }

    /// The step that made each body
    fn makers(&self, steps: &[(&FeatureId, &FeatureOperation)]) -> BTreeMap<BodyId, FeatureId> {
        let limits = DecodeOptions::default().policy.limits;
        let mut states = self.ir.state_bodies();
        let mut makers = BTreeMap::new();
        for (id, _) in steps {
            let after = Evaluated::State(Position::After(Member::Feature((*id).clone())));
            let all = self.ir.design.evaluations.iter().enumerate();
            for (state, _) in all.filter(|(_, own)| own.of == after && own.content.is_some()) {
                for body in states.at(state, &limits).unwrap() {
                    let body = BodyId::mint(*body).unwrap();
                    makers.entry(body).or_insert_with(|| (*id).clone());
                }
            }
        }
        makers
    }

    fn built(&self, values: &Values) -> Solid {
        let steps = self.timeline();
        let makers = self.makers(&steps);
        let mut bodies = BTreeMap::<FeatureId, Solid>::new();
        let mut drawn = BTreeMap::new();
        // the reader does not tell the plane of a sketch, which comes right before it if there is one
        let mut plane = None;
        for (id, operation) in steps {
            match operation {
                FeatureOperation::Datum(own) => {
                    let DatumElement::Plane(own) = &own.element else {
                        panic!("unsupported datum: {own:?}");
                    };
                    let cached = own.resolved.as_ref().unwrap().origin.get().z;
                    plane = Some((self.offset(&own.inputs, values), cached));
                }
                FeatureOperation::Sketch(sketch) => {
                    let (level, cached) = plane.take().unwrap_or_default();
                    assert!((cached - self.cached_level(sketch)).abs() < 1e-6);
                    drawn.insert(sketch.clone(), self.solved(sketch, level, values));
                }
                FeatureOperation::Extrude(own) => {
                    let tool = extruded(own, &drawn, values);
                    self.put(id, tool, own.output.boolean.as_ref(), &makers, &mut bodies);
                }
                FeatureOperation::Revolve(own) => {
                    let tool = revolved(own, &drawn, values);
                    self.put(id, tool, own.output.boolean.as_ref(), &makers, &mut bodies);
                }
                FeatureOperation::Combine(own) => {
                    let target = own.target.as_ref().and_then(|own| only_body(&own.picks));
                    let tool = only_body(&own.tools.picks).expect("a tool is one body");
                    let tool = bodies.remove(&makers[&tool]).unwrap();
                    let target = &makers[&target.expect("a target is one body")];
                    let after = combined(&bodies[target], &tool, own.op.as_ref().unwrap());
                    bodies.insert(target.clone(), after);
                }
                other => panic!("unsupported step: {other:?}"),
            }
        }
        let mut left = bodies.into_values();
        let part = left.next().unwrap();
        assert!(left.next().is_none(), "a part is one body");
        part
    }

    /// Makes a body of a step or changes the one that it names
    fn put(
        &self,
        step: &FeatureId,
        tool: Solid,
        output: Option<&Boolean>,
        makers: &BTreeMap<BodyId, FeatureId>,
        bodies: &mut BTreeMap<FeatureId, Solid>,
    ) {
        match output.expect("a step says what it does") {
            Boolean::NewBody => {
                bodies.insert(step.clone(), tool);
            }
            Boolean::Apply { op, targets } => {
                let Some(Targets::Selected(own)) = targets else {
                    panic!("a step names the body it changes: {targets:?}");
                };
                let target = &makers[&only_body(&own.picks).expect("a target is one body")];
                let after = combined(&bodies[target], &tool, op);
                bodies.insert(target.clone(), after);
            }
        }
    }

    /// The plane that the file caches for a sketch
    fn cached_level(&self, of: &SketchId) -> f64 {
        let sketch = self.ir.design.sketches.iter().find(|own| own.id == *of);
        let SketchPlane::Placed(plane) = &sketch.unwrap().plane else {
            panic!("a sketch has a plane");
        };
        plane.resolved.as_ref().unwrap().origin.get().z
    }

    /// How far a plane is above the ground through the planes that it is made from
    fn offset(&self, inputs: &[ConstructionInput], values: &Values) -> f64 {
        let [input] = inputs else {
            panic!("unsupported plane: {inputs:#?}");
        };
        let by = match &input.value {
            None => 0.,
            Some(ScalarDimension::Length(own)) => values.length(own),
            other => panic!("unsupported plane: {other:?}"),
        };
        let Some(InputReference::Picks(picked)) = &input.reference else {
            panic!("unsupported plane: {input:#?}");
        };
        by + match &only(&picked.picks).target {
            PickTarget::Principal { .. } => 0.,
            PickTarget::Datum { feature, .. } => {
                let mut all = self.ir.design.features.iter();
                let own = all.find(|own| own.id == *feature).unwrap();
                let FeatureOperation::Datum(own) = &own.definition.operation else {
                    panic!("unsupported plane: {own:?}");
                };
                let DatumElement::Plane(own) = &own.element else {
                    panic!("unsupported plane: {own:?}");
                };
                self.offset(&own.inputs, values)
            }
            other => panic!("unsupported plane: {other:?}"),
        }
    }

    /// Solves the rules of a sketch, starting from the places in the file
    fn solved(&self, id: &SketchId, level: f64, values: &Values) -> Drawn {
        let entities = self.ir.design.sketch_entities.iter();
        let entities: Vec<_> = entities.filter(|own| own.sketch == *id).collect();
        let mut solver = Sketch::new();
        let place = v2(0., 0.);
        let origin = solver.pin(place);
        solver.require(SketchRule::At { pin: origin, place });
        let mut bench = Bench {
            solver,
            pins: BTreeMap::new(),
            origin,
        };
        for own in &entities {
            if let PlanarCurve::Point(at) = free(own) {
                let at = v2(at.get().u, at.get().v);
                bench.pins.insert(&own.id, (bench.solver.pin(at), at));
            }
        }
        let mut arcs = Vec::new();
        let point = |of: &SketchEntityId, role: &DefiningRole| {
            let mut points = entities
                .iter()
                .filter(|own| bench.pins.contains_key(&own.id));
            let found = points.find(|own| {
                let mut roles = own.roles.iter();
                roles.any(|own| own.of == *of && own.role == *role)
            });
            found.expect("a curve has its points").id.clone()
        };
        let ends = |of| [DefiningRole::Start, DefiningRole::End].map(|role| point(of, &role));
        let mut curves = BTreeMap::new();
        for own in &entities {
            let shape = match free(own) {
                PlanarCurve::Point(_) => continue,
                PlanarCurve::Line { .. } => Shape::Line(ends(&own.id)),
                PlanarCurve::Arc { start, end, .. } => {
                    assert!(end.get() > start.get(), "an arc goes clockwise");
                    let center = point(&own.id, &DefiningRole::Center);
                    let ends = ends(&own.id);
                    let [c, a, b] = [&center, &ends[0], &ends[1]].map(|own| bench.pins[own].0);
                    arcs.push(SketchRule::EqualLength {
                        a: c,
                        b: a,
                        c,
                        d: b,
                    });
                    Shape::Arc { center, ends }
                }
                PlanarCurve::Circle { .. } => Shape::Circle {
                    center: point(&own.id, &DefiningRole::Center),
                    radius: f64::NAN,
                },
                other => panic!("unsupported curve: {other:?}"),
            };
            curves.insert(own.id.clone(), shape);
        }
        for rule in arcs {
            bench.solver.require(rule);
        }
        let mut drawn = Drawn {
            level,
            points: BTreeMap::new(),
            curves,
        };
        let rules = self.ir.design.sketch_constraints.iter();
        for rule in rules.filter(|own| own.sketch == *id) {
            require(&mut bench, &mut drawn, &rule.relation, values);
        }
        let places = bench.solver.solve().unwrap();
        assert_eq!(places.freedom(), 0, "a sketch has open places");
        let points = bench.pins.iter();
        let points = points.map(|(id, (pin, _))| ((*id).clone(), places.place(*pin).unwrap()));
        drawn.points = points.collect();
        drawn
    }
}

fn require(
    bench: &mut Bench<'_>,
    drawn: &mut Drawn,
    rule: &SketchRelation<Planar>,
    values: &Values,
) {
    match rule {
        SketchRelation::Distance {
            a,
            b,
            along: Some(along),
            doubled: None,
            value,
        } => {
            let (from, to) = (bench.pin(a), bench.pin(b));
            let length = values.length(value);
            assert!(length >= 0., "a dimension of {length} mm");
            let (a, b) = match along {
                DistanceAxis::Horizontal => (from.0, bench.corner(from, to)),
                DistanceAxis::Vertical => (from.0, bench.corner(to, from)),
                DistanceAxis::Aligned => (from.0, to.0),
                other => panic!("unsupported dimension: {other:?}"),
            };
            bench.solver.require(SketchRule::Distance { a, b, length });
        }
        SketchRelation::Radial {
            of,
            measure: RadialMeasure::Radius,
            value,
        } => {
            let length = values.length(value);
            match drawn.curves.get_mut(of) {
                Some(Shape::Circle { radius, .. }) => *radius = length,
                Some(Shape::Arc { center, ends }) => {
                    let [a, b] = [&*center, &ends[0]].map(|own| bench.pins[own].0);
                    bench.solver.require(SketchRule::Distance { a, b, length });
                }
                _ => panic!("no curve with a radius: {of:?}"),
            }
        }
        SketchRelation::Coincident { a, b } => {
            let [(a, _), (b, _)] = [bench.pin(a), bench.pin(b)];
            bench.solver.require(SketchRule::Horizontal { a, b });
            bench.solver.require(SketchRule::Vertical { a, b });
        }
        SketchRelation::Horizontal { a, b } => {
            let [a, b] = sides(bench, drawn, a, b.as_ref());
            bench.solver.require(SketchRule::Horizontal { a, b });
        }
        SketchRelation::Vertical { a, b } => {
            let [a, b] = sides(bench, drawn, a, b.as_ref());
            bench.solver.require(SketchRule::Vertical { a, b });
        }
        other => panic!("unsupported rule: {other:?}"),
    }
}

/// Two points, or the ends of a line
fn sides(
    bench: &Bench<'_>,
    drawn: &Drawn,
    a: &Operand<Planar>,
    b: Option<&Operand<Planar>>,
) -> [Pin; 2] {
    match (a, b) {
        (a, Some(b)) => [bench.pin(a).0, bench.pin(b).0],
        (Operand::Entity(line), None) => drawn.curves[line].ends().map(|end| bench.pins[end].0),
        (other, None) => panic!("no line: {other:?}"),
    }
}

/// The value of every size, in mm and radians
struct Values(BTreeMap<ParameterId, Value>);

impl Values {
    fn of(&self, id: &ParameterId) -> f64 {
        match &self.0[id] {
            Value::Number { value, .. } => value.get(),
            other => panic!("no number: {other:?}"),
        }
    }

    fn length(&self, of: &Dimension<Length>) -> f64 {
        match of {
            Dimension::Literal(own) => own.get(),
            Dimension::Parameter(id) => self.of(id),
            Dimension::Negated(id) => -self.of(id),
        }
    }

    fn angle(&self, of: &Dimension<Angle>) -> f64 {
        match of {
            Dimension::Literal(own) => own.get(),
            Dimension::Parameter(id) => self.of(id),
            Dimension::Negated(id) => -self.of(id),
        }
    }
}

fn target(of: &ParameterRef) -> &ParameterId {
    match &of.target {
        RefTarget::Parameter(id) => id,
        other => panic!("{other:?} is in another file"),
    }
}

/// Words of Fusion in the notation of the reader, which separates the values of a function and marks
/// units in another way
fn plain(words: &str) -> String {
    let words = words.replace(';', ",");
    words.replace(" mm", "[mm]").replace(" deg", "[deg]")
}

fn tree(tokens: &[ExpressionToken<ParameterRef>]) -> Node<ParameterRef> {
    let mut text = String::new();
    let mut sizes = Vec::new();
    for token in tokens {
        match token {
            ExpressionToken::Text(own) => text.push_str(&plain(own)),
            ExpressionToken::Reference(own) => {
                text.push_str(&format!("${}", sizes.len()));
                sizes.push(own.clone());
            }
        }
    }
    parse(&text, &sizes, &[]).unwrap_or_else(|why| panic!("{text}: {why}"))
}

fn free(own: &SketchEntity<Planar>) -> &PlanarCurve {
    match &own.definition {
        EntityDefinition::Free(curve) => curve,
        other => panic!("unsupported part of a sketch: {other:?}"),
    }
}

fn combined(solid: &Solid, tool: &Solid, op: &BooleanOp) -> Solid {
    match op {
        BooleanOp::Join => solid.union(tool),
        BooleanOp::Cut => solid.cut(tool),
        BooleanOp::Intersect => solid.intersect(tool),
        other => panic!("unsupported combination: {other:?}"),
    }
    .unwrap()
}

/// The sketch of a profile and the only region that it takes of it
fn profile_of<'a>(
    profile: &'a ProfileRef,
    drawn: &'a BTreeMap<SketchId, Drawn>,
) -> (&'a Drawn, Profile) {
    let PickTarget::SketchRegion { sketch, region } = &only(&profile.picks).target else {
        panic!("unsupported profile: {profile:?}");
    };
    let sketch = &drawn[sketch];
    (sketch, sketch.region(region))
}

fn extruded(own: &Extrude, drawn: &BTreeMap<SketchId, Drawn>, values: &Values) -> Solid {
    let (sketch, region) = profile_of(&own.profile, drawn);
    let Some(Span::Between { start, end }) = &own.span else {
        panic!("unsupported extent: {:?}", own.span);
    };
    let (Limit::AtOrigin, Limit::Amount(height)) = (&**start, &**end) else {
        panic!("unsupported extent: {start:?} to {end:?}");
    };
    let from = match &own.origin {
        None | Some(ExtrudeOrigin::ProfilePlane) => 0.,
        Some(ExtrudeOrigin::Offset(own)) => values.length(own),
        other => panic!("unsupported start: {other:?}"),
    };
    let upright = extrude(&region, values.length(height), Tolerance::STANDARD).unwrap();
    let up = v3(0., 0., sketch.level + from);
    upright.moved(Affine::shift(up)).unwrap()
}

fn revolved(own: &Revolve, drawn: &BTreeMap<SketchId, Drawn>, values: &Values) -> Solid {
    let (sketch, region) = profile_of(&own.profile, drawn);
    let Some(Span::Between { start, end }) = &own.span else {
        panic!("unsupported extent: {:?}", own.span);
    };
    let turn = match (&**start, &**end) {
        (Limit::AtOrigin, Limit::ThroughAll) => 360.,
        (Limit::AtOrigin, Limit::Amount(turn)) => values.angle(turn).to_degrees(),
        other => panic!("unsupported extent: {other:?}"),
    };
    assert!((turn - 360.).abs() < 1e-6, "a turn of {turn} degrees");
    let [input] = &own.axis.as_ref().unwrap().inputs[..] else {
        panic!("a body turns around one line");
    };
    let line = match input.reference.as_ref() {
        Some(InputReference::Picks(own)) => only(&own.picks),
        other => panic!("unsupported axis: {other:?}"),
    };
    let PickTarget::SketchEntity(line) = &line.target else {
        panic!("unsupported axis: {line:?}");
    };
    let ends = sketch.ends(line);
    let [from, to] = ends.map(|own| v3(own.x, own.y, sketch.level));
    let axis = Axis {
        through: from,
        direction: Direction::new(to - from).unwrap(),
    };
    let plane = Plane::named(PlaneName::Xy, sketch.level).unwrap();
    let region = Drawing::from(region).on(plane);
    region.revolve(axis, 360., Tolerance::STANDARD).unwrap()
}

#[track_caller]
fn only<O: MemberOrder + Debug>(picks: &Picks<O>) -> &Picked {
    let all: Vec<_> = match picks {
        Picks::Unread => Vec::new(),
        Picks::Named(members) => members.as_slice().iter().collect(),
        Picks::Rule { terms, .. } => {
            let seeds = terms.iter().flat_map(|term| term.seeds.as_slice());
            seeds.collect()
        }
    };
    let [one] = all[..] else {
        panic!("a selection has other parts: {picks:?}");
    };
    one
}

#[track_caller]
fn only_body<O: MemberOrder + Debug>(picks: &Picks<O>) -> Option<BodyId> {
    match only(picks).resolved.as_deref()? {
        [EntityRef::Body(body)] => Some(body.clone()),
        _ => None,
    }
}
