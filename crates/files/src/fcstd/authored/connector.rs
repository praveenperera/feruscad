//! Where a mated face is in the coordinates of its body, with the formulas that move it
//!
//! Nothing recomputes a frame that a joint only refers to by face number, once an edit changes the
//! numbers. So each frame is written out, and expressions move it along with the sketch and the
//! lengths that the face comes from. The rebuilt solid checks every formula at the sizes of now

use std::borrow::Cow;
use std::collections::HashMap;

use feruscad_kernel::{Axis, Direction, FaceName, MateGeometry, Placement, Plane, V2, V3, v3};

use super::{Bindings, Reason, bind};
use crate::fcstd::joint::Connector;
use crate::fcstd::object::Id;
use crate::parametric::{
    Depth, FirstWork, Formula, Key, Parameters, PlannedBody, PlannedLoop, PlannedPlane,
    PlannedProfile2d, PlannedRule, PlannedSketch, RebuiltBody, SketchState, Support, Work,
};

/// How far a formula may be from the face that it stands for, in mm
const NEAR: f64 = 1e-6;

const UNBOUND: Reason = "a parameter moves the face, and its place has no formula in FreeCAD";
const TWO_WAYS: Reason = "a parameter moves the face, and more than one formula fits it now";
const NO_FRAME: Reason = "the face has no frame within reach";

/// What became of the steps of a body in the document
pub(super) enum Steps<'a> {
    /// The whole body is a finished surface or has no sizes to change
    Still,
    /// Those from `first` on are features, and earlier ones are one finished surface
    Driven {
        plan: Box<Cow<'a, PlannedBody>>,
        first: usize,
    },
    /// Features that say nothing about where their faces go
    Opaque,
}

/// A body that mates can refer to
pub(super) struct Source<'a> {
    pub(super) built: &'a RebuiltBody,
    pub(super) steps: Steps<'a>,
}

/// Whether no size of a body can change
pub(super) fn is_still(plan: &PlannedBody) -> bool {
    let is_drawn = |own: &PlannedSketch| own.sizes().iter().all(|s| s.formula.is_fixed());
    plan.first.sizes().iter().all(|s| s.formula.is_fixed())
        && plan.first.sketch().is_none_or(is_drawn)
        && plan.then.iter().all(|step| {
            step.sizes().iter().all(|s| s.formula.is_fixed())
                && step.sketch().is_none_or(is_drawn)
                && step.construction().is_none_or(is_still)
        })
}

/// A frame on a face, before anything says which part it belongs to
pub(super) struct Frame {
    pub(super) origin: V3,
    /// The outward normal of a flat face or the axis of a round one
    pub(super) along: Direction,
    pub(super) is_round: bool,
    /// The coordinates of the origin that a size moves
    moves: [Option<Formula>; 3],
}

impl Frame {
    pub(super) fn flipped(self) -> Self {
        Self {
            along: self.along.reversed(),
            ..self
        }
    }

    pub(super) fn connector(&self, path: [Id; 2]) -> Result<Connector, Reason> {
        let plane = Plane::facing(self.origin, self.along).map_err(|_| NO_FRAME)?;
        Ok(Connector {
            path,
            place: Placement::onto(plane),
        })
    }

    /// The expressions for a connector whose placement has this name
    pub(super) fn bindings(&self, placement: &str) -> Result<Bindings, Reason> {
        let mut bindings = Bindings::new();
        for (axis, formula) in ["x", "y", "z"].into_iter().zip(&self.moves) {
            if let Some(formula) = formula {
                bind(&mut bindings, format!("{placement}.Base.{axis}"), formula)?;
            }
        }
        Ok(bindings)
    }

    fn flat(plane: Plane) -> Self {
        Self {
            origin: plane.origin(),
            along: plane.normal(),
            is_round: false,
            moves: [None, None, None],
        }
    }

    fn round(through: V3, along: Direction) -> Self {
        Self {
            origin: through,
            along,
            is_round: true,
            moves: [None, None, None],
        }
    }
}

/// What a mate can relate on a face
#[derive(Clone, Copy)]
enum Shape {
    Flat(Plane),
    Round(Axis),
}

/// The plane of a sketch, with formulas for its origin
struct Datum<'a> {
    plane: Plane,
    origin: [Formula; 3],
    sketch: &'a PlannedSketch,
    state: &'a SketchState,
    /// How far the end of the sweep is from the sketch along its normal
    travel: Option<Formula>,
}

fn dot(point: &[Formula; 3], along: V3) -> Formula {
    let terms = point.iter().zip(coordinates(along));
    sum(terms.map(|(own, by)| scaled(own, by)))
}

/// Rounding in a direction is no factor of its own, or each rebuild would write another formula
fn scaled(own: &Formula, by: f64) -> Formula {
    let whole = by.round();
    let by = if (by - whole).abs() < 1e-12 {
        whole
    } else {
        by
    };
    if by == 0.0 {
        Formula::mm(0.0)
    } else if by == 1.0 {
        own.clone()
    } else {
        own.clone() * by
    }
}

fn sum(terms: impl IntoIterator<Item = Formula>) -> Formula {
    let nothing = Formula::mm(0.0);
    let terms = terms.into_iter().filter(|own| *own != nothing);
    terms.reduce(|a, b| a + b).unwrap_or(nothing)
}

impl Source<'_> {
    /// The frame on a named face in the coordinates of a body object at `place`
    pub(super) fn frame(
        &self,
        face: &FaceName,
        place: Placement,
        parameters: &Parameters,
    ) -> Result<Frame, Reason> {
        let lost: Reason = "the face is not on the finished solid";
        let solid = &self.built.solid;
        let chosen = solid.choose_named(face).map_err(|_| lost)?;
        let back = place.inverse();
        let geometry = match solid.mate_faces(&chosen).map_err(|_| lost)? {
            MateGeometry::Flat(plane) => {
                Shape::Flat(plane.moved(back.map()).map_err(|_| NO_FRAME)?)
            }
            MateGeometry::Line(axis) => Shape::Round(Axis {
                through: back.point(axis.through),
                direction: back.direction(axis.direction),
            }),
            MateGeometry::Point(_) => return Err("a corner has no direction for a joint"),
        };
        let still = || match geometry {
            Shape::Flat(plane) => Frame::flat(plane),
            Shape::Round(axis) => Frame::round(axis.through, axis.direction),
        };
        let driven = match &self.steps {
            Steps::Still => return Ok(still()),
            Steps::Opaque => return Err(UNBOUND),
            Steps::Driven { plan, .. } => Driven {
                plan,
                built: self.built,
                parameters,
            },
        };
        let row = driven.row_of(face).ok_or(UNBOUND)?;
        if matches!(self.steps, Steps::Driven { first, .. } if row < first) {
            return Ok(still());
        }
        let datum = driven.datum(row)?;
        match geometry {
            Shape::Flat(plane) => driven.flat(&datum, plane),
            Shape::Round(axis) => driven.round(&datum, axis),
        }
    }
}

struct Driven<'a> {
    plan: &'a PlannedBody,
    built: &'a RebuiltBody,
    parameters: &'a Parameters,
}

impl<'a> Driven<'a> {
    fn row_of(&self, face: &FaceName) -> Option<usize> {
        (0..=self.plan.then.len()).find(|&row| {
            let step = self.plan.step(row);
            step.is_some_and(|(name, _)| name.as_str() == face.feature_name())
        })
    }

    fn value(&self, formula: &Formula) -> Result<f64, Reason> {
        let value = self.parameters.value_of(formula);
        value.map(|own| own.value).map_err(|_| UNBOUND)
    }

    /// The only formula with this value now. Two that differ would lead apart after a change
    fn only(&self, wanted: f64, all: impl IntoIterator<Item = Formula>) -> Result<Formula, Reason> {
        let mut found: Option<Formula> = None;
        for own in all {
            if (self.value(&own)? - wanted).abs() > NEAR {
                continue;
            }
            match &found {
                Some(other) if *other != own => return Err(TWO_WAYS),
                _ => found = Some(own),
            }
        }
        found.ok_or(UNBOUND)
    }

    fn datum(&self, row: usize) -> Result<Datum<'a>, Reason> {
        let (on, sketch, travel) = match row.checked_sub(1) {
            None => match &self.plan.first.work {
                FirstWork::Pad {
                    on, sketch, height, ..
                } => (On::Plane(on), sketch, Some(height.clone())),
                _ => return Err(UNBOUND),
            },
            Some(later) => {
                let (on, sketch, travel) = match &self.plan.then[later].work {
                    Work::Pad { on, sketch, height } => (on, sketch, Some(height.clone())),
                    Work::Pocket { on, sketch, depth } => {
                        let travel = match depth {
                            Depth::Blind(depth) => Some(-depth.clone()),
                            Depth::AlongNormal(depth) => Some(depth.clone()),
                            Depth::Through | Depth::Drill { .. } => None,
                        };
                        (on, sketch, travel)
                    }
                    _ => return Err(UNBOUND),
                };
                let on = match on {
                    Support::Plane(plane) => On::Plane(plane),
                    Support::Face(face) => On::Face(face, None),
                    Support::FaceOffset { face, offset } => On::Face(face, Some(offset)),
                };
                (on, sketch, travel)
            }
        };
        let (name, _) = self.plan.step(row).ok_or(UNBOUND)?;
        let state = self.built.sketches.iter().find(|own| own.feature == *name);
        let state = state.ok_or(UNBOUND)?;
        let plane = state.plane;
        let normal = plane.normal().vector();
        let along = |distance: &Formula| coordinates(normal).map(|by| scaled(distance, by));
        let origin = match on {
            On::Plane(PlannedPlane::Canonical { offset, .. }) => match offset {
                Some(offset) => along(offset),
                None => [(); 3].map(|()| Formula::mm(0.0)),
            },
            On::Plane(PlannedPlane::Facing(facing))
                if facing.normal.is_fixed()
                    && facing.x.as_ref().is_none_or(|own| own.is_fixed()) =>
            {
                facing.origin.clone()
            }
            On::Plane(_) => return Err(UNBOUND),
            On::Face(face, offset) => {
                let below = self.row_of(face).filter(|&below| below < row);
                let below = self.datum(below.ok_or(UNBOUND)?)?;
                let gap = offset.map_or(Ok(0.0), |own| self.value(own))?;
                let distance = self.distance(&below, normal, plane.origin().dot(normal) - gap)?;
                let offset = offset.cloned().into_iter();
                along(&sum([distance].into_iter().chain(offset)))
            }
        };
        for (own, now) in origin.iter().zip(coordinates(plane.origin())) {
            if (self.value(own)? - now).abs() > NEAR {
                return Err(UNBOUND);
            }
        }
        Ok(Datum {
            plane,
            origin,
            sketch,
            state,
            travel,
        })
    }

    /// How far a flat face of the step is along its normal, which is `wanted` now
    fn distance(&self, datum: &Datum, normal: V3, wanted: f64) -> Result<Formula, Reason> {
        let base = dot(&datum.origin, normal);
        let lean = datum.plane.normal().vector().dot(normal);
        if lean.abs() > 1.0 - 1e-12 {
            let end = datum.travel.as_ref();
            let end = end.map(|own| sum([base.clone(), scaled(own, lean.signum())]));
            return self.only(wanted, [Some(base), end].into_iter().flatten());
        }
        if lean.abs() > 1e-12 {
            return Err(UNBOUND);
        }
        let (x, y) = (datum.plane.x().vector(), datum.plane.y().vector());
        let across = V2 {
            x: x.dot(normal),
            y: y.dot(normal),
        };
        let start = datum.plane.origin().dot(normal);
        let sides = self.sides(datum, across, wanted - start)?;
        self.only(
            wanted,
            sides.into_iter().map(|side| sum([base.clone(), side])),
        )
    }

    /// The formulas of the straight sides across a direction of the sketch, `wanted` from its origin
    fn sides(&self, datum: &Datum, across: V2, wanted: f64) -> Result<Vec<Formula>, Reason> {
        let points = Points::of(datum);
        let mut found = Vec::new();
        for outline in loops(datum.sketch) {
            match outline {
                PlannedLoop::Polygon(keys) | PlannedLoop::UnorientedPolygon(keys) => {
                    for (a, b) in keys.iter().zip(keys.iter().cycle().skip(1)) {
                        let ends = [points.now(a)?, points.now(b)?];
                        let is_on = |p: &V2| (p.dot(across) - wanted).abs() <= NEAR;
                        if !ends.iter().all(is_on) {
                            continue;
                        }
                        let [first, second] = [a, b].map(|key| points.along(key, across));
                        // a side that a size can turn has no fixed normal
                        match (first, second) {
                            (Some(first), Some(second)) if first == second => found.push(first),
                            (Some(first), Some(second))
                                if first.is_fixed() && second.is_fixed() =>
                            {
                                found.push(Formula::mm(wanted));
                            }
                            _ => return Err(UNBOUND),
                        }
                    }
                }
                PlannedLoop::RoundedRectangle {
                    center,
                    width,
                    height,
                    ..
                } => {
                    let size = if is_unit(across.x) {
                        width
                    } else if is_unit(across.y) {
                        height
                    } else {
                        continue;
                    };
                    let Some(middle) = points.along(center, across) else {
                        continue;
                    };
                    let half = size.clone() / 2.0;
                    found.extend([sum([middle.clone(), half.clone()]), sum([middle, -half])]);
                }
                PlannedLoop::Circle { .. } | PlannedLoop::Profile2d(_) => {}
            }
        }
        Ok(found)
    }

    fn flat(&self, datum: &Datum, plane: Plane) -> Result<Frame, Reason> {
        let normal = plane.normal().vector();
        let now = plane.origin().dot(normal);
        let distance = self.distance(datum, normal, now)?;
        let mut frame = Frame::flat(plane);
        if distance.is_fixed() {
            return Ok(frame);
        }
        let foot = plane.origin() - normal * now;
        for ((own, base), by) in (frame.moves.iter_mut())
            .zip(coordinates(foot))
            .zip(coordinates(normal))
        {
            if by.abs() > 1e-12 {
                *own = Some(sum([Formula::mm(base), scaled(&distance, by)]));
            }
        }
        Ok(frame)
    }

    fn round(&self, datum: &Datum, axis: Axis) -> Result<Frame, Reason> {
        let along = axis.direction.vector();
        if datum.plane.normal().vector().dot(along).abs() < 1.0 - 1e-9 {
            return Err(UNBOUND);
        }
        let points = Points::of(datum);
        let (x, y) = (datum.plane.x().vector(), datum.plane.y().vector());
        let mut found: Option<[Formula; 3]> = None;
        for outline in loops(datum.sketch) {
            let PlannedLoop::Circle { center, .. } = outline else {
                continue;
            };
            let off = datum.plane.to_world(points.now(center)?) - axis.through;
            if off.cross(along).len() > NEAR {
                continue;
            }
            let ([Some(a), Some(b)], origin) = (points.get(center), &datum.origin) else {
                return Err(UNBOUND);
            };
            let mut rows = origin.iter().zip(coordinates(x)).zip(coordinates(y));
            let center = [(); 3].map(|()| {
                let ((origin, x), y) = rows.next()?;
                Some(sum([origin.clone(), scaled(a, x), scaled(b, y)]))
            });
            let [Some(px), Some(py), Some(pz)] = center else {
                return Err(UNBOUND);
            };
            let center = [px, py, pz];
            if found.as_ref().is_some_and(|other| *other != center) {
                return Err(TWO_WAYS);
            }
            found = Some(center);
        }
        let center = found.ok_or(UNBOUND)?;
        let [px, py, pz] = [&center[0], &center[1], &center[2]].map(|own| self.value(own));
        let mut frame = Frame::round(v3(px?, py?, pz?), axis.direction);
        frame.moves = center.map(|own| (!own.is_fixed()).then_some(own));
        Ok(frame)
    }
}

enum On<'a> {
    Plane(&'a PlannedPlane),
    Face(&'a FaceName, Option<&'a Formula>),
}

fn coordinates(p: V3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn is_unit(own: f64) -> bool {
    own.abs() > 1.0 - 1e-12
}

fn loops(sketch: &PlannedSketch) -> impl Iterator<Item = &PlannedLoop> {
    std::iter::once(sketch.outline())
        .chain(sketch.holes())
        .map(|own| {
            let mut own = own;
            while let PlannedLoop::Profile2d(profile) = own
                && let PlannedProfile2d::Loop(inner) = profile.as_ref()
            {
                own = inner;
            }
            own
        })
}

/// The points of a sketch, with a formula for each coordinate that has one
struct Points<'a> {
    now: HashMap<&'a Key, V2>,
    formulas: HashMap<&'a Key, [Option<Formula>; 2]>,
}

impl<'a> Points<'a> {
    fn of(datum: &Datum<'a>) -> Self {
        let sketch = datum.sketch;
        let now: HashMap<&Key, V2> =
            (datum.state.places.iter().map(|(key, at)| (key, *at))).collect();
        let is_still = sketch.sizes().iter().all(|own| own.formula.is_fixed());
        let mut formulas: HashMap<&Key, [Option<Formula>; 2]> = HashMap::new();
        for own in sketch.points() {
            let at = now.get(&own.name).filter(|_| is_still);
            let known = at.map_or([None, None], |at| {
                [at.x, at.y].map(|own| Some(Formula::mm(own)))
            });
            formulas.insert(&own.name, known);
        }
        let mut points = Self { now, formulas };
        for rule in sketch.rules() {
            if let PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } = rule
            {
                points.learn(point, 0, x.clone());
                points.learn(point, 1, y.clone());
            }
        }
        // each pass can only add coordinates, so there are at most two passes per point
        while sketch
            .rules()
            .iter()
            .any(|rule| points.follow(sketch, rule))
        {}
        points
    }

    fn learn(&mut self, key: &'a Key, axis: usize, formula: Formula) -> bool {
        let Some(own) = self.formulas.get_mut(key) else {
            return false;
        };
        let is_new = own[axis].is_none();
        if is_new {
            own[axis] = Some(formula);
        }
        is_new
    }

    /// Carries a coordinate over to the other point of a rule. Returns whether it was unknown
    fn follow(&mut self, sketch: &'a PlannedSketch, rule: &'a PlannedRule) -> bool {
        let known = |own: &Self, key: &Key, axis: usize| own.formulas.get(key)?[axis].clone();
        match rule {
            PlannedRule::Horizontal { a, b } | PlannedRule::Vertical { a, b } => {
                let axis = usize::from(matches!(rule, PlannedRule::Horizontal { .. }));
                match (known(self, a, axis), known(self, b, axis)) {
                    (Some(own), None) => self.learn(b, axis, own),
                    (None, Some(own)) => self.learn(a, axis, own),
                    _ => false,
                }
            }
            PlannedRule::Distance { a, b, length } => {
                let is_level = |axis: usize| {
                    sketch.rules().iter().any(|other| match other {
                        PlannedRule::Horizontal { a: c, b: d } => {
                            axis == 0 && [[c, d], [d, c]].contains(&[a, b])
                        }
                        PlannedRule::Vertical { a: c, b: d } => {
                            axis == 1 && [[c, d], [d, c]].contains(&[a, b])
                        }
                        _ => false,
                    })
                };
                let Some(axis) = (0..2).find(|&axis| is_level(axis)) else {
                    return false;
                };
                let (Some(from), Some(to)) = (self.now.get(a), self.now.get(b)) else {
                    return false;
                };
                let ahead = [to.x - from.x, to.y - from.y][axis] > 0.0;
                let by = |own: Formula, is_ahead: bool| {
                    if is_ahead {
                        sum([own, length.clone()])
                    } else {
                        sum([own, -length.clone()])
                    }
                };
                match (known(self, a, axis), known(self, b, axis)) {
                    (Some(own), None) => self.learn(b, axis, by(own, ahead)),
                    (None, Some(own)) => self.learn(a, axis, by(own, !ahead)),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn now(&self, key: &Key) -> Result<V2, Reason> {
        self.now.get(key).copied().ok_or(UNBOUND)
    }

    fn get(&self, key: &Key) -> &[Option<Formula>; 2] {
        self.formulas.get(key).unwrap_or(&[None, None])
    }

    /// How far the point is along a direction of the sketch
    fn along(&self, key: &Key, across: V2) -> Option<Formula> {
        let terms = self.get(key).iter().zip([across.x, across.y]);
        let terms = terms.filter(|(_, by)| by.abs() > 1e-12);
        let terms: Option<Vec<Formula>> = terms
            .map(|(own, by)| Some(scaled(own.as_ref()?, by)))
            .collect();
        Some(sum(terms?))
    }
}
