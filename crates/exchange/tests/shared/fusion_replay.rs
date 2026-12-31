//! Builds the solid of an editable file again from what an independent reader finds in it
//!
//! It evaluates the equations of the file, moves each sketch to where its dimensions want it, and
//! repeats the steps of the timeline. Nothing here comes from the writer or from the source model

use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::TAU;
use std::io::Cursor;

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_core::decode::DecodePolicy;
use cadmpeg_ir::design::construction::{InputReference, Relation, ScalarDimension};
use cadmpeg_ir::design::container::{Container, OrderedKind};
use cadmpeg_ir::design::dimension::{Dimension, ParameterRef};
use cadmpeg_ir::design::edit::{EvalError, Value, evaluate};
use cadmpeg_ir::design::expr::{
    AddOp, Expression, ExpressionToken, Function, MulOp, Neutral, Node, UnaryOp,
};
use cadmpeg_ir::design::feature::FeatureOperation;
use cadmpeg_ir::design::ids::{FeatureId, ParameterId, SketchEntityId, SketchId};
use cadmpeg_ir::design::ops::datum::{Datum, DatumElement};
use cadmpeg_ir::design::ops::shared::{Limit, RadialDimension, Span};
use cadmpeg_ir::design::ops::sketch::{
    AngleOperands, DefiningRole, DistanceAxis, EntityDefinition, Operand, Planar, PlanarCurve,
    RadialMeasure, SketchEntity, SketchPlane, SketchRelation,
};
use cadmpeg_ir::design::ops::swept::{
    ExtrudeOrigin, HelicalSection, HelixLaw, HelixShape, HelixStart, HelixTaper, SectionPlacement,
    SectionShape, SweepSection, Twist,
};
use cadmpeg_ir::design::options::{Boolean, BooleanOp, Hand, ProfileRef, SolidOutput, Targets};
use cadmpeg_ir::design::refs::{EntityRef, Evaluated, Member, Position};
use cadmpeg_ir::design::selection::{
    BoundaryUse, MemberOrder, PickTarget, Picked, Picks, PrincipalEntity,
};
use cadmpeg_ir::design::units::{Unit, UnitSymbol};
use cadmpeg_ir::ids::BodyId;
use cadmpeg_ir::scalar::{Angle, FiniteReal, Length};
use cadmpeg_ir::units::UnitVector3;
use cadmpeg_ir::validate::validate_neutral;
use cadmpeg_ir::{CadIr, Codec, DecodeOptions};
use feruscad_kernel::trig::{atan2, hypot, sin_cos};
use feruscad_kernel::{
    Affine, Axis, CompressionSpec, Direction, Drawing, ExtrudeOptions, Loop, Path, Pin, Plane,
    PlaneName, Profile, Sketch, SketchRule, Solid, SpringEnds, SpringRise, SpringShape, SpringWire,
    Tolerance, V2, compression_spring, extrude_shaped, v2, v3,
};

/// How far a place that the equations give may be from the one in the file, in mm
const SPECK: f64 = 1e-6;

type Values = BTreeMap<ParameterId, Value>;

/// An editable file with a single timeline
pub struct Archive {
    ir: CadIr,
}

/// A curve of a sketch after its dimensions have moved it, with its ends if it has any
#[derive(Clone, Copy, Debug)]
enum Drawn {
    Line([V2; 2]),
    /// Counterclockwise from the first end to the last one, with its center in between
    Arc([V2; 3]),
    Circle(V2, f64),
}

impl Drawn {
    /// The ends and a place between them
    fn chain(self) -> [V2; 3] {
        match self {
            Self::Line([a, b]) => [a, (a + b) * 0.5, b],
            Self::Arc([a, center, b]) => {
                let (from, to) = (a - center, b - center);
                let turn = atan2(from.cross(to), from.dot(to)).rem_euclid(TAU);
                let (sin, cos) = sin_cos(turn / 2.);
                let half = v2(from.x * cos - from.y * sin, from.x * sin + from.y * cos);
                [a, center + half, b]
            }
            Self::Circle(..) => panic!("a circle has no ends"),
        }
    }
}

/// A sketch after its dimensions have moved it
struct Shape {
    curves: BTreeMap<SketchEntityId, Drawn>,
    points: BTreeMap<SketchEntityId, V2>,
}

impl Shape {
    fn outline(&self, region: &[BoundaryUse]) -> Vec<Drawn> {
        region.iter().map(|own| self.curves[&own.entity]).collect()
    }
}

/// A closed outline that starts from the curve of a sketch, seen through a map of the sketch plane
fn outline(curves: &[Drawn], seen: impl Fn(V2) -> V2) -> Profile {
    let ring = match curves {
        [Drawn::Circle(center, radius)] => {
            let [right, left] = [v2(*radius, 0.), v2(-radius, 0.)].map(|by| *center + by);
            let [up, down] = [v2(0., *radius), v2(0., -radius)].map(|by| *center + by);
            let mut path = Path::start(seen(right)).unwrap();
            path.arc_through(seen(up), seen(left)).unwrap();
            path.arc_through(seen(down), seen(right)).unwrap();
            path.close()
        }
        _ => {
            let mut left: Vec<_> = curves.iter().map(|&own| (own, own.chain())).collect();
            let (_, [first, ..]) = left[0];
            let mut path = Path::start(seen(first)).unwrap();
            let mut pen = first;
            while !left.is_empty() {
                let is_next =
                    |own: &(Drawn, [V2; 3])| [own.1[0], own.1[2]].iter().any(|&at| near(at, pen));
                let next = left.iter().position(is_next);
                let (curve, [a, middle, b]) = left.remove(next.expect("the outline is open"));
                pen = if near(a, pen) { b } else { a };
                match curve {
                    Drawn::Line(_) => path.line_to(seen(pen)).unwrap(),
                    _ => path.arc_through(seen(middle), seen(pen)).unwrap(),
                };
            }
            assert!(near(first, pen), "the outline does not close");
            path.close()
        }
    };
    let ring: Loop = ring.unwrap();
    Profile::new(ring).unwrap()
}

fn near(a: V2, b: V2) -> bool {
    (a - b).len() < SPECK
}

/// The middle of the circle through three places
fn middle_of([a, b, c]: [V2; 3]) -> V2 {
    let (b, c) = (b - a, c - a);
    let twice = 2. * b.cross(c);
    let (far, wide) = (b.dot(b), c.dot(c));
    a + v2(
        (c.y * far - b.y * wide) / twice,
        (b.x * wide - c.x * far) / twice,
    )
}

/// A sketch of the file on its way to where the dimensions want it
struct Solving<'a> {
    archive: &'a Archive,
    values: &'a Values,
    id: &'a SketchId,
    solver: Sketch,
    pins: BTreeMap<SketchEntityId, (Pin, V2)>,
    origin: Pin,
}

impl<'a> Solving<'a> {
    fn new(
        archive: &'a Archive,
        values: &'a Values,
        id: &'a SketchId,
        guess: &BTreeMap<SketchEntityId, V2>,
    ) -> Self {
        let mut solver = Sketch::new();
        let origin = solver.pin(v2(0., 0.));
        solver.require(SketchRule::At {
            pin: origin,
            place: v2(0., 0.),
        });
        let mut pins = BTreeMap::new();
        for own in archive.entities(id) {
            if let EntityDefinition::Free(PlanarCurve::Point(at)) = &own.definition {
                let at = v2(at.get().u, at.get().v);
                let at = guess.get(&own.id).copied().unwrap_or(at);
                pins.insert(own.id.clone(), (solver.pin(at), at));
            }
        }
        Self {
            archive,
            values,
            id,
            solver,
            pins,
            origin,
        }
    }

    /// The point that has a role in a curve
    fn part(&self, curve: &SketchEntityId, role: &DefiningRole) -> Option<SketchEntityId> {
        self.archive.part(self.id, curve, role)
    }

    fn pin(&self, curve: &SketchEntityId, role: &DefiningRole) -> Pin {
        self.pins[&self.part(curve, role).expect("a curve has its points")].0
    }

    fn ends(&self, line: &Operand<Planar>) -> [(Pin, V2); 2] {
        let Operand::Entity(line) = line else {
            panic!("{line:?} is no line of the sketch");
        };
        [DefiningRole::Start, DefiningRole::End]
            .map(|role| self.pins[&self.part(line, &role).expect("a line has ends")])
    }

    fn point(&self, own: &Operand<Planar>) -> (Pin, V2) {
        match own {
            Operand::Frame(PrincipalEntity::Origin) => (self.origin, v2(0., 0.)),
            Operand::Entity(id) => self.pins[id],
            _ => panic!("{own:?} is no point of the sketch"),
        }
    }

    fn is_point(&self, own: &Operand<Planar>) -> bool {
        match own {
            Operand::Entity(id) => self.pins.contains_key(id),
            own => matches!(own, Operand::Frame(PrincipalEntity::Origin)),
        }
    }

    fn arc_of(&self, own: &Operand<Planar>) -> Option<&'a SketchEntityId> {
        let Operand::Entity(id) = own else {
            return None;
        };
        let own = self.archive.entity(id);
        matches!(
            own.definition,
            EntityDefinition::Free(PlanarCurve::Arc { .. })
        )
        .then_some(&own.id)
    }

    /// Both ends of an arc are as far from its center
    fn round(&mut self, arc: &SketchEntityId) {
        let [center, start, end] = [DefiningRole::Center, DefiningRole::Start, DefiningRole::End]
            .map(|role| self.pin(arc, &role));
        self.solver.require(SketchRule::EqualLength {
            a: center,
            b: start,
            c: center,
            d: end,
        });
    }

    fn size(&self, of: &Dimension<Length>) -> f64 {
        length(of, self.values)
    }

    fn require(&mut self, relation: &SketchRelation<Planar>) {
        match relation {
            SketchRelation::Coincident { a, b } => {
                let (point, other) = if self.is_point(a) { (a, b) } else { (b, a) };
                let (pin, _) = self.point(point);
                if self.is_point(other) {
                    let (b, _) = self.point(other);
                    self.solver.require(SketchRule::Horizontal { a: pin, b });
                    self.solver.require(SketchRule::Vertical { a: pin, b });
                } else if let Some(arc) = self.arc_of(other) {
                    let center = self.pin(arc, &DefiningRole::Center);
                    let start = self.pin(arc, &DefiningRole::Start);
                    self.solver.require(SketchRule::EqualLength {
                        a: center,
                        b: start,
                        c: center,
                        d: pin,
                    });
                } else {
                    let [(a, _), (b, _)] = self.ends(other);
                    self.solver.require(SketchRule::OnLine { pin, a, b });
                }
            }
            SketchRelation::Horizontal { a, b } => {
                let [a, b] = match b {
                    Some(b) => [a, b].map(|own| self.point(own)),
                    None => self.ends(a),
                };
                self.solver
                    .require(SketchRule::Horizontal { a: a.0, b: b.0 });
            }
            SketchRelation::Vertical { a, b } => {
                let [a, b] = match b {
                    Some(b) => [a, b].map(|own| self.point(own)),
                    None => self.ends(a),
                };
                self.solver.require(SketchRule::Vertical { a: a.0, b: b.0 });
            }
            SketchRelation::Distance {
                a,
                b,
                along,
                doubled: None,
                value,
            } => {
                let length = self.size(value);
                let (from, to) = (self.point(a), self.point(b));
                let corner = match along {
                    Some(DistanceAxis::Horizontal) => Some((from, to)),
                    Some(DistanceAxis::Vertical) => Some((to, from)),
                    Some(DistanceAxis::Aligned) => None,
                    _ => panic!("a distance along {along:?}"),
                };
                let [a, b] = match corner {
                    // level with one point and straight above or below the other
                    Some((level, above)) => {
                        let pin = self.solver.pin(v2(above.1.x, level.1.y));
                        let (a, b) = (level.0, above.0);
                        self.solver.require(SketchRule::Horizontal { a: pin, b: a });
                        self.solver.require(SketchRule::Vertical { a: pin, b });
                        let far = if along == &Some(DistanceAxis::Horizontal) {
                            a
                        } else {
                            b
                        };
                        [far, pin]
                    }
                    None => [from.0, to.0],
                };
                self.solver.require(SketchRule::Distance { a, b, length });
            }
            SketchRelation::Angle {
                between: AngleOperands::Between([from, to]),
                value,
                ..
            } => {
                let ([a, b], [c, d]) = (self.ends(from), self.ends(to));
                let own = angle(value, self.values).to_degrees();
                let turn = (b.1 - a.1).cross(d.1 - c.1);
                self.solver.require(SketchRule::Angle {
                    a: a.0,
                    b: b.0,
                    c: c.0,
                    d: d.0,
                    degrees: own.copysign(turn),
                });
            }
            SketchRelation::Radial {
                of,
                measure: RadialMeasure::Radius,
                value,
            } => {
                if let Some(start) = self.part(of, &DefiningRole::Start) {
                    let a = self.pin(of, &DefiningRole::Center);
                    let (b, length) = (self.pins[&start].0, self.size(value));
                    self.solver.require(SketchRule::Distance { a, b, length });
                }
            }
            other => panic!("the replay has no rule for {other:?}"),
        }
    }
}

fn number(of: &Value) -> f64 {
    match of {
        Value::Number { value, .. } => value.get(),
        other => panic!("{other:?} is no number"),
    }
}

/// An equation as a tree. The reader keeps those with a list of arguments as text
fn equation(of: &Expression) -> Node<ParameterRef> {
    match of {
        Expression::Neutral(Neutral(node)) => node.clone(),
        Expression::Source { tokens, .. } => {
            let mut words = Words::default();
            for token in tokens {
                match token {
                    ExpressionToken::Text(text) => words.text.extend(text.chars()),
                    ExpressionToken::Reference(own) => {
                        words.text.push_back(REFERENCE);
                        words.references.push_back(own.clone());
                    }
                }
            }
            let node = words.sum();
            assert_eq!(words.next(), None, "{tokens:?}");
            node
        }
    }
}

/// Stands for a parameter in the text of an equation
const REFERENCE: char = '#';

/// What is left to read of an equation
#[derive(Default)]
struct Words {
    text: VecDeque<char>,
    references: VecDeque<ParameterRef>,
}

impl Words {
    fn next(&mut self) -> Option<char> {
        while self.text.front() == Some(&' ') {
            self.text.pop_front();
        }
        self.text.front().copied()
    }

    fn takes(&mut self, sign: char) -> bool {
        let is_next = self.next() == Some(sign);
        if is_next {
            self.text.pop_front();
        }
        is_next
    }

    fn run(&mut self, belongs: fn(char) -> bool) -> String {
        self.next();
        let count = self.text.iter().take_while(|&&own| belongs(own)).count();
        self.text.drain(..count).collect()
    }

    fn sum(&mut self) -> Node<ParameterRef> {
        let first = Box::new(self.product());
        let mut rest = Vec::new();
        loop {
            let op = match self.next() {
                Some('+') => AddOp::Add,
                Some('-') => AddOp::Subtract,
                _ => return Node::Sum { first, rest },
            };
            self.text.pop_front();
            rest.push((op, self.product()));
        }
    }

    fn product(&mut self) -> Node<ParameterRef> {
        let first = Box::new(self.factor());
        let mut rest = Vec::new();
        loop {
            let op = match self.next() {
                Some('*') => MulOp::Multiply,
                Some('/') => MulOp::Divide,
                _ => return Node::Product { first, rest },
            };
            self.text.pop_front();
            rest.push((op, self.factor()));
        }
    }

    fn factor(&mut self) -> Node<ParameterRef> {
        if self.takes('-') {
            return Node::Unary {
                op: UnaryOp::Negate,
                operand: Box::new(self.factor()),
            };
        }
        if self.takes('(') {
            let inside = self.sum();
            assert!(self.takes(')'), "a bracket stays open");
            return inside;
        }
        if self.takes(REFERENCE) {
            return Node::Reference(self.references.pop_front().unwrap());
        }
        let amount = self.run(|own| own.is_ascii_digit() || own == '.');
        let word = self.run(|own| own.is_ascii_alphabetic());
        if !amount.is_empty() {
            let unit = match word.as_str() {
                "" => Unit::default(),
                "mm" => UnitSymbol::Mm.into(),
                "deg" => UnitSymbol::Deg.into(),
                other => panic!("{other} is no unit"),
            };
            return Node::literal(amount.parse().unwrap(), unit).unwrap();
        }
        let function = match word.as_str() {
            "sin" => Function::Sin,
            "cos" => Function::Cos,
            "atan" => Function::Atan,
            "sqrt" => Function::Sqrt,
            "abs" => Function::Abs,
            "min" => Function::Min,
            "max" => Function::Max,
            other => panic!("{other:?} is no function"),
        };
        assert!(self.takes('('), "a function has arguments");
        let mut args = vec![self.sum()];
        while self.takes(';') {
            args.push(self.sum());
        }
        assert!(self.takes(')'), "a function stays open");
        Node::Call { function, args }
    }
}

fn length(of: &Dimension<Length>, values: &Values) -> f64 {
    match of {
        Dimension::Literal(own) => own.get(),
        Dimension::Parameter(id) => number(&values[id]),
        Dimension::Negated(id) => -number(&values[id]),
    }
}

fn angle(of: &Dimension<Angle>, values: &Values) -> f64 {
    match of {
        Dimension::Literal(own) => own.get(),
        Dimension::Parameter(id) => number(&values[id]),
        Dimension::Negated(id) => -number(&values[id]),
    }
}

impl Archive {
    pub fn read(bytes: &[u8]) -> Self {
        let options = DecodeOptions {
            policy: DecodePolicy::service(),
            ..DecodeOptions::default()
        };
        let read = F3dCodec.decode(&mut Cursor::new(bytes), &options).unwrap();
        let ir = read.ir().clone();
        let report = validate_neutral(&ir).unwrap();
        assert_eq!(report.error_count(), 0);
        Self { ir }
    }

    /// The equations of the file with other values for some parameters, in mm or radians
    pub fn values(&self, edits: &[(&str, f64)]) -> Result<Values, EvalError> {
        let mut values = Values::new();
        for (name, _) in edits {
            let mut all = self.ir.design.parameters.iter();
            let is_there =
                all.any(|own| own.name.as_ref().is_some_and(|own| own.as_str() == *name));
            assert!(is_there, "the file has no parameter {name}");
        }
        loop {
            let before = values.len();
            for own in &self.ir.design.parameters {
                if values.contains_key(&own.id) {
                    continue;
                }
                let node = equation(own.definition.expression().expect("an equation"));
                let mut known = |of: &ParameterRef| values.get(of.local()?).cloned();
                let mut now = match evaluate(&node, &mut known) {
                    Ok(now) => now,
                    Err(EvalError::Unbound(_)) => continue,
                    Err(why) => return Err(why),
                };
                let name = own.name.as_ref().map(|own| own.as_str());
                let edit = edits.iter().find(|edit| Some(edit.0) == name);
                if let (Some((_, edit)), Value::Number { value, .. }) = (edit, &mut now) {
                    *value = FiniteReal::new(*edit).unwrap();
                }
                values.insert(own.id.clone(), now);
            }
            if values.len() == self.ir.design.parameters.len() {
                return Ok(values);
            }
            assert!(values.len() > before, "some equations have no value");
        }
    }

    fn entities(&self, sketch: &SketchId) -> impl Iterator<Item = &SketchEntity<Planar>> {
        let all = self.ir.design.sketch_entities.iter();
        all.filter(move |own| own.sketch == *sketch)
    }

    fn entity(&self, id: &SketchEntityId) -> &SketchEntity<Planar> {
        let mut all = self.ir.design.sketch_entities.iter();
        all.find(|own| own.id == *id)
            .expect("the sketch has the entity")
    }

    fn part(
        &self,
        sketch: &SketchId,
        curve: &SketchEntityId,
        role: &DefiningRole,
    ) -> Option<SketchEntityId> {
        let mut all = self.entities(sketch);
        let own = all.find(|own| {
            let mut roles = own.roles.iter();
            roles.any(|own| own.of == *curve && own.role == *role)
        });
        own.map(|own| own.id.clone())
    }

    /// Every curve of a sketch for some values, and the outline without its guides
    fn drawn(&self, sketch: &SketchId, values: &Values) -> Shape {
        let rules = self.ir.design.sketch_constraints.iter();
        let rules: Vec<_> = rules
            .filter(|own| own.sketch == *sketch)
            .map(|own| &own.relation)
            .collect();
        let arcs: Vec<_> = self
            .entities(sketch)
            .filter(|own| {
                let own = &own.definition;
                matches!(own, EntityDefinition::Free(PlanarCurve::Arc { .. }))
            })
            .map(|own| own.id.clone())
            .collect();

        // an arc through three places has its center far away, so these places come first
        let mut first = Solving::new(self, values, sketch, &BTreeMap::new());
        let mut through = Vec::new();
        for rule in &rules {
            if let SketchRelation::Coincident { a, b } = rule
                && let Some((point, arc)) = first
                    .arc_of(a)
                    .map(|arc| (b, arc))
                    .or_else(|| first.arc_of(b).map(|arc| (a, arc)))
            {
                let Operand::Entity(point) = point else {
                    panic!("an arc goes through a point");
                };
                through.push((arc.clone(), point.clone()));
            } else {
                first.require(rule);
            }
        }
        for arc in &arcs {
            if through.iter().all(|(own, _)| own != arc) {
                first.round(arc);
            }
        }
        let places = first.solver.solve().unwrap();
        let place = |id: &SketchEntityId| places.place(first.pins[id].0).unwrap();
        let mut guess: BTreeMap<_, _> = first
            .pins
            .keys()
            .map(|id| (id.clone(), place(id)))
            .collect();
        for (arc, middle) in &through {
            let part = |role| self.part(sketch, arc, &role).unwrap();
            let [start, end] = [DefiningRole::Start, DefiningRole::End].map(part);
            let center = middle_of([&start, middle, &end].map(place));
            guess.insert(part(DefiningRole::Center), center);
        }

        let mut last = Solving::new(self, values, sketch, &guess);
        for rule in &rules {
            last.require(rule);
        }
        for arc in &arcs {
            last.round(arc);
        }
        let places = last.solver.solve().unwrap();
        assert_eq!(places.freedom(), 0, "the sketch is not fully held");
        let curves = self.entities(sketch).filter_map(|own| {
            let at = |role| {
                let id = self.part(sketch, &own.id, &role).unwrap();
                places.place(last.pins[&id].0).unwrap()
            };
            let EntityDefinition::Free(curve) = &own.definition else {
                panic!("{:?} follows from other curves", own.definition);
            };
            let drawn = match curve {
                PlanarCurve::Point(_) => return None,
                PlanarCurve::Line { .. } => {
                    Drawn::Line([DefiningRole::Start, DefiningRole::End].map(at))
                }
                PlanarCurve::Arc { .. } => Drawn::Arc(
                    [DefiningRole::Start, DefiningRole::Center, DefiningRole::End].map(at),
                ),
                PlanarCurve::Circle { .. } => {
                    let radius = rules.iter().find_map(|rule| match rule {
                        SketchRelation::Radial { of, value, .. } if *of == own.id => {
                            Some(length(value, values))
                        }
                        _ => None,
                    });
                    Drawn::Circle(at(DefiningRole::Center), radius.unwrap())
                }
                other => panic!("the replay does not draw {other:?}"),
            };
            Some((own.id.clone(), drawn))
        });
        let points = last.pins.iter().map(|(id, own)| {
            let place = places.place(own.0).unwrap();
            (id.clone(), place)
        });
        Shape {
            curves: curves.collect(),
            points: points.collect(),
        }
    }

    /// The level of the plane that a sketch is on
    fn level(&self, sketch: &SketchId, planes: &[(f64, f64)]) -> f64 {
        let mut all = self.ir.design.sketches.iter();
        let own = all.find(|own| own.id == *sketch).unwrap();
        let SketchPlane::Placed(plane) = &own.plane else {
            panic!("a sketch lies on a plane");
        };
        let at = plane.resolved.as_ref().unwrap().origin.get();
        assert!(hypot(at.x, at.y) < SPECK);
        if at.z.abs() < SPECK {
            return 0.;
        }
        let found = planes.iter().find(|(was, _)| (was - at.z).abs() < SPECK);
        found.expect("a plane at the level of the sketch").1
    }

    /// The one solid that is left after all steps, with other values for some parameters
    pub fn solid(&self, edits: &[(&str, f64)]) -> Solid {
        let values = self.values(edits).unwrap();
        let own = |of: &Dimension<Length>| length(of, &values);
        let mut solids: BTreeMap<BodyId, Solid> = BTreeMap::new();
        // the levels of each body that an extrusion made, and the points of its sketch
        let mut blocks = BTreeMap::new();
        let mut created = std::collections::BTreeSet::new();
        let mut planes = Vec::new();
        for (id, operation) in self.steps() {
            match operation {
                FeatureOperation::Datum(datum) => planes.push(plane(datum, &values)),
                FeatureOperation::Sketch(_) => {}
                FeatureOperation::Extrude(extrude) => {
                    assert_eq!(extrude.output.boolean, Some(Boolean::NewBody));
                    let Some(Span::Between { start, end }) = &extrude.span else {
                        panic!("{:?}", extrude.span);
                    };
                    let (Limit::AtOrigin, Limit::Amount(height)) = (&**start, &**end) else {
                        panic!("{:?}", extrude.span);
                    };
                    let (sketch, region) = region(&extrude.profile);
                    let low = match &extrude.origin {
                        Some(ExtrudeOrigin::Offset(by)) => own(by),
                        _ => 0.,
                    };
                    let low = low + self.level(sketch, &planes);
                    let levels = [low, low + own(height)];
                    let shape = self.drawn(sketch, &values);
                    let block = raised(&shape.outline(region), v2(0., 0.), levels, 0.);
                    let made = self
                        .bodies_after(id)
                        .into_iter()
                        .find(|own| created.insert(own.clone()))
                        .expect("the step makes a body");
                    solids.insert(made.clone(), block);
                    blocks.insert(made.clone(), (levels, shape.points));
                }
                FeatureOperation::HelicalSweep(coil) => {
                    let HelicalSection::Generated {
                        shape:
                            SectionShape::Circle {
                                diameter: Some(Dimension::Parameter(wire)),
                                inner_diameter: None,
                            },
                        placement: Some(SectionPlacement::Center),
                    } = &coil.section
                    else {
                        panic!("expected centered round wire")
                    };
                    let Some(HelixStart::Radius {
                        radius: Some(RadialDimension::Diameter(Dimension::Parameter(diameter))),
                        angle: None,
                    }) = &coil.helix.start
                    else {
                        panic!("expected coil diameter")
                    };
                    let HelixShape::Helix {
                        law:
                            Some(HelixLaw::HeightTurns {
                                height: Some(Dimension::Parameter(height)),
                                turns: Some(Dimension::Parameter(turns)),
                            }),
                        taper: Some(HelixTaper::Angle(taper)),
                    } = &coil.helix.shape
                    else {
                        panic!("expected height and turns")
                    };
                    assert_eq!(angle(taper, &values), 0.);
                    assert_eq!(coil.helix.hand, Some(Dimension::Literal(Hand::Right)));
                    let frame = coil.helix.placement.resolved.as_ref().unwrap();
                    assert_eq!(frame.z_axis, UnitVector3::Z_AXIS);
                    assert_eq!(frame.x_axis, UnitVector3::X_AXIS);
                    let at = frame.origin.get();
                    // Match the stored frame to its unique sketch before moving the datum.
                    let mut supports = self.ir.design.sketches.iter().filter(|sketch| {
                        matches!(&sketch.plane, SketchPlane::Placed(p)
                            if (p.resolved.as_ref().unwrap().origin.get().z - at.z).abs() < SPECK)
                    });
                    let support = supports.next().unwrap();
                    assert!(supports.next().is_none());
                    let level = self.level(&support.id, &planes);
                    let turns = number(&values[turns]);
                    // Wind untrimmed wire. Only the decoded extrusion and intersection
                    // determine which parts of its end sections survive.
                    let spring = compression_spring(&CompressionSpec {
                        wire: SpringWire::Round(number(&values[wire])),
                        coil: number(&values[diameter]),
                        turns,
                        rise: SpringRise::Pitch(number(&values[height]) / turns),
                        shape: SpringShape::Even,
                        hand: feruscad_kernel::Hand::Right,
                        ends: SpringEnds::Open,
                        tolerance: Tolerance::STANDARD,
                    })
                    .unwrap();
                    let shift = v3(at.x, at.y, level - spring.path().at(0.).unwrap().z);
                    let wire = spring.solid().unwrap().moved(Affine::shift(shift)).unwrap();
                    let (op, target) = applied(&coil.output);
                    assert_eq!(*op, BooleanOp::Intersect);
                    let whole = combined(&solids[target], op, &wire);
                    solids.insert(target.clone(), whole);
                }
                FeatureOperation::Sweep(sweep) => {
                    let Some(Twist::Angle(twist)) = &sweep.controls.twist else {
                        panic!("the sweep does not turn");
                    };
                    let SweepSection::Profile(profile) = &sweep.section else {
                        panic!("{:?}", sweep.section);
                    };
                    let (sketch, region) = region(profile);
                    let (op, body) = applied(&sweep.output);
                    let (levels, points) = &blocks[body];
                    assert!((self.level(sketch, &planes) - levels[0]).abs() < SPECK);
                    let edge = only(&sweep.path.picks).witness.as_ref().unwrap();
                    let end = edge.endpoints.as_ref().unwrap()[0].get();
                    let axis = points.iter().find(|(id, _)| {
                        let own = &self.entity(id).definition;
                        let EntityDefinition::Free(PlanarCurve::Point(at)) = own else {
                            return false;
                        };
                        near(v2(at.get().u, at.get().v), v2(end.x, end.y))
                    });
                    let axis = *axis.expect("the path is an edge of the core").1;
                    let shape = self.drawn(sketch, &values);
                    let twist = angle(twist, &values).to_degrees();
                    let thread = raised(&shape.outline(region), axis, *levels, twist);
                    let whole = combined(&solids[body], op, &thread);
                    solids.insert(body.clone(), whole);
                }
                FeatureOperation::Revolve(turned) => {
                    let Some(Span::Between { start, end }) = &turned.span else {
                        panic!("{:?}", turned.span);
                    };
                    match (&**start, &**end) {
                        (Limit::AtOrigin, Limit::ThroughAll) => {}
                        (Limit::AtOrigin, Limit::Amount(whole)) => {
                            assert!((angle(whole, &values) - TAU).abs() < SPECK)
                        }
                        _ => panic!("{:?}", turned.span),
                    }
                    let (sketch, region) = region(&turned.profile);
                    let shape = self.drawn(sketch, &values);
                    let axis = &turned.axis.as_ref().unwrap().inputs[0].reference;
                    let Some(InputReference::Picks(axis)) = axis else {
                        panic!("{axis:?}");
                    };
                    let PickTarget::SketchEntity(axis) = &only(&axis.picks).target else {
                        panic!("{axis:?}");
                    };
                    let Drawn::Line(axis) = shape.curves[axis] else {
                        panic!("{axis:?}");
                    };
                    let level = self.level(sketch, &planes);

                    let tool = turned_around(&shape.outline(region), axis, level);
                    if turned.output.boolean == Some(Boolean::NewBody) {
                        let made = self
                            .bodies_after(id)
                            .into_iter()
                            .find(|own| created.insert(own.clone()))
                            .expect("the step makes a body");
                        solids.insert(made, tool);
                    } else {
                        let (op, body) = applied(&turned.output);
                        let whole = combined(&solids[body], op, &tool);
                        solids.insert(body.clone(), whole);
                    }
                }
                FeatureOperation::TransformBodies(motion) => {
                    let rows = motion.transformation.resolved.unwrap().affine_rows();
                    let [x, y, z, origin] =
                        [0, 1, 2, 3].map(|own| v3(rows[0][own], rows[1][own], rows[2][own]));
                    let by = Affine::from_columns(x, y, z, origin).unwrap();
                    let body = body(&motion.bodies.picks);
                    let moved = solids[body].moved(by).unwrap();
                    solids.insert(body.clone(), moved);
                }
                FeatureOperation::Combine(combine) => {
                    let target = body(&combine.target.as_ref().unwrap().picks);
                    let tool = solids.remove(body(&combine.tools.picks)).unwrap();
                    let whole = combined(&solids[target], combine.op.as_ref().unwrap(), &tool);
                    solids.insert(target.clone(), whole);
                }
                other => panic!("the replay has no step for {other:?}"),
            }
        }
        assert_eq!(solids.len(), 1);
        solids.into_values().next().unwrap()
    }

    /// The bodies in the file after a step
    fn bodies_after(&self, step: &FeatureId) -> Vec<BodyId> {
        let limits = DecodePolicy::service().limits;
        let after = Evaluated::State(Position::After(Member::Feature(step.clone())));
        let mut states = self.ir.state_bodies();
        let evaluations = self.ir.design.evaluations.iter().enumerate();
        let own = evaluations.filter(|(_, own)| own.of == after && own.content.is_some());
        let mut found = Vec::new();
        for (index, _) in own {
            let bodies = states.at(index, &limits).unwrap().iter();
            found.extend(bodies.map(|own| BodyId::mint(*own).unwrap()));
        }
        found
    }

    fn steps(&self) -> impl Iterator<Item = (&FeatureId, &FeatureOperation)> {
        let containers = self.ir.design.containers.iter();
        let members = containers.filter_map(|own| match own {
            Container::Ordered {
                kind: OrderedKind::Timeline,
                members,
                ..
            } => Some(members),
            _ => None,
        });
        members.flatten().filter_map(|member| {
            let Member::Feature(id) = member else {
                return None;
            };
            let mut features = self.ir.design.features.iter();
            let own = features.find(|own| own.id == *id);
            own.map(|own| (&own.id, &own.definition.operation))
        })
    }
}

/// The level of a plane over the ground in the file, and with other values
fn plane(datum: &Datum, values: &Values) -> (f64, f64) {
    let DatumElement::Plane(own) = &datum.element else {
        panic!("{datum:?}");
    };
    let [input] = &own.inputs[..] else {
        panic!("{own:?}");
    };
    let relation = input.role.as_ref().map(|own| &own.relation);
    assert_eq!(relation, Some(&Relation::Offset));
    let Some(ScalarDimension::Length(by)) = &input.value else {
        panic!("{input:?}");
    };
    let was = own.resolved.as_ref().unwrap().origin.get().z;
    (was, length(by, values))
}

/// The one member of a selection
fn only<O: MemberOrder>(picks: &Picks<O>) -> &Picked {
    let Picks::Named(members) = picks else {
        panic!("the members of a selection are not known");
    };
    let [one] = members.as_slice() else {
        panic!("a selection has {} members", members.as_slice().len());
    };
    one
}

fn body<O: MemberOrder>(picks: &Picks<O>) -> &BodyId {
    let own = only(picks);
    let Some([EntityRef::Body(body)]) = own.resolved.as_deref() else {
        panic!("{own:?}");
    };
    body
}

/// The sketch of a profile, and the curves around its one region
fn region(profile: &ProfileRef) -> (&SketchId, &[BoundaryUse]) {
    let PickTarget::SketchRegion { sketch, region } = &only(&profile.picks).target else {
        panic!("{profile:?}");
    };
    assert!(region.holes.is_empty());
    (sketch, &region.outer)
}

/// What a step does with which body
fn applied(output: &SolidOutput) -> (&BooleanOp, &BodyId) {
    let Some(Boolean::Apply {
        op,
        targets: Some(Targets::Selected(targets)),
    }) = &output.boolean
    else {
        panic!("{output:?}");
    };
    (op, body(&targets.picks))
}

fn combined(own: &Solid, op: &BooleanOp, tool: &Solid) -> Solid {
    match op {
        BooleanOp::Join => own.union(tool).unwrap(),
        BooleanOp::Cut => own.cut(tool).unwrap(),
        BooleanOp::Intersect => own.intersect(tool).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// An outline that goes up between two levels while it turns around a place
fn raised(curves: &[Drawn], axis: V2, [low, high]: [f64; 2], twist: f64) -> Solid {
    let options = ExtrudeOptions {
        twist,
        ..ExtrudeOptions::default()
    };
    let profile = outline(curves, |at| at - axis);
    let solid = extrude_shaped(&profile, high - low, &options).unwrap();
    solid.moved(Affine::shift(v3(axis.x, axis.y, low))).unwrap()
}

/// An outline that goes around a line of its sketch
fn turned_around(curves: &[Drawn], [from, to]: [V2; 2], level: f64) -> Solid {
    let plane = Plane::named(PlaneName::Xy, level).unwrap();
    let axis = Axis {
        through: v3(from.x, from.y, level),
        direction: Direction::new(v3(to.x - from.x, to.y - from.y, 0.)).unwrap(),
    };
    Drawing::from(outline(curves, |point| point))
        .on(plane)
        .revolve(axis, 360., Tolerance::STANDARD)
        .unwrap()
}
