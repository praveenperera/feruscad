//! Sketches whose points follow from rules, and whose sizes follow from formulas

use std::collections::{BTreeMap, BTreeSet};

use feruscad_kernel::{Affine2, Drawing, Loop, Pin, Sketch, SketchRule, V2, v2};
use feruscad_units::Dimension;
use thiserror::Error;

use super::formula::Parameters;
use super::profiles2d::{Boundary, drawing_with_holes};
use super::{Formula, FormulaError, Key, PlannedProfile2d};

/// A condition between the points of a sketch
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum PlannedRule {
    /// Constrain a point to this position, starting the search at its own guess
    At { point: Key, x: Formula, y: Formula },
    /// Define a point by its coordinates, which also give its initial position
    Coordinates { point: Key, x: Formula, y: Formula },
    /// Both points have the same y
    Horizontal { a: Key, b: Key },
    /// Both points have the same x
    Vertical { a: Key, b: Key },
    /// The points are this far apart
    Distance { a: Key, b: Key, length: Formula },
    /// The point lies on the endless line through `a` and `b`
    OnLine { point: Key, a: Key, b: Key },
    /// `a` is as far from `b` as `c` is from `d`
    EqualLength { a: Key, b: Key, c: Key, d: Key },
    /// The counterclockwise angle from the direction a-b to the direction c-d
    Angle {
        a: Key,
        b: Key,
        c: Key,
        d: Key,
        angle: Formula,
    },
    /// Signed horizontal offset from `a` to `b`
    DistanceX { a: Key, b: Key, offset: Formula },
    /// Signed vertical offset from `a` to `b`
    DistanceY { a: Key, b: Key, offset: Formula },
    /// The lines through `a,b` and `c,d` are parallel
    Parallel { a: Key, b: Key, c: Key, d: Key },
    /// The lines through `a,b` and `c,d` are perpendicular
    Perpendicular { a: Key, b: Key, c: Key, d: Key },
    /// The point halfway from `a` to `b`
    Midpoint { point: Key, a: Key, b: Key },
    /// The reflection of `a` across the axis through `axis_a,axis_b` is `b`
    Symmetric {
        a: Key,
        b: Key,
        axis_a: Key,
        axis_b: Key,
    },
    /// The point lies on the circle of positive radius around `center`
    PointOnCircle {
        point: Key,
        center: Key,
        radius: Formula,
    },
    /// The line through `a,b` touches the circle of positive radius around `center`
    TangentLineCircle {
        a: Key,
        b: Key,
        center: Key,
        radius: Formula,
    },
}

/// A closed line through points of a sketch
#[derive(Clone, Debug, PartialEq)]
#[expect(missing_docs, reason = "the variants explain their fields")]
pub enum PlannedLoop {
    /// A computed drawing, possibly with several separate areas
    Profile2d(Box<PlannedProfile2d>),
    /// Straight sides from point to point, counterclockwise, and back to the first one. Side 0 of
    /// the feature starts at the first point
    Polygon(Vec<Key>),
    /// Straight sides in either order, numbered after the profile sets the winding
    UnorientedPolygon(Vec<Key>),
    /// A circle around a point
    Circle { center: Key, radius: Formula },
    /// A centered rectangle with equal corner radii
    RoundedRectangle {
        center: Key,
        width: Formula,
        height: Formula,
        radius: Formula,
    },
}

/// A point of a sketch
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPoint {
    /// Its name in the sketch
    pub name: Key,
    /// Where the search for its place starts. With several solutions the sketch takes one near it
    pub near: V2,
}

/// A sketch that is solved again whenever a size changes
///
/// Every rule and every outline is about points that are there
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedSketch {
    points: Vec<PlannedPoint>,
    rules: Vec<PlannedRule>,
    outline: Box<PlannedLoop>,
    holes: Vec<PlannedLoop>,
}

/// Why something is no sketch
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SketchPlanError {
    /// Two points have one name
    #[error("there are two points {point}")]
    Twice {
        /// Their name
        point: Key,
    },
    /// A rule or an outline is about a point that is not there
    #[error("there is no point {point}")]
    NoPoint {
        /// The one that is missing
        point: Key,
    },
    /// An outline of fewer than three points
    #[error("an outline needs three points")]
    TooFewPoints,
    /// A path used as a profile must enclose an area
    #[error("a profile needs a closed path with at least one segment")]
    InvalidPath,
    /// Limit recursive evaluation of nested profiles
    #[error("too many nested profile operations")]
    ProfileNesting,
}

/// What the rules of a sketch give for the sizes of now
#[derive(Clone, Debug)]
pub(super) struct SolvedPlan {
    pub(super) drawing: Drawing,
    pub(super) places: Vec<(Key, V2)>,
    /// In how many ways its points can still move. The guesses decide about those
    pub(super) freedom: usize,
}

#[derive(Default)]
struct Group<'a> {
    points: Vec<&'a PlannedPoint>,
    rules: Vec<&'a PlannedRule>,
}

/// A formula with what it stands for in its place
pub(crate) struct Sized<'a> {
    pub(super) positive: bool,
    pub(crate) label: &'static str,
    pub(crate) formula: &'a Formula,
    pub(crate) dimension: Dimension,
}

impl<'a> Sized<'a> {
    pub(super) fn length(label: &'static str, formula: &'a Formula) -> Self {
        Self {
            positive: false,
            label,
            formula,
            dimension: Dimension::LENGTH,
        }
    }

    pub(super) fn positive(label: &'static str, formula: &'a Formula) -> Self {
        Self {
            positive: true,
            ..Self::length(label, formula)
        }
    }
    pub(super) fn angle(label: &'static str, formula: &'a Formula) -> Self {
        Self {
            positive: false,
            label,
            formula,
            dimension: Dimension::ANGLE,
        }
    }
}

impl PlannedRule {
    /// The points that it is about
    pub fn points(&self) -> Vec<&Key> {
        match self {
            Self::At { point, .. } | Self::Coordinates { point, .. } => vec![point],
            Self::Horizontal { a, b }
            | Self::Vertical { a, b }
            | Self::DistanceX { a, b, .. }
            | Self::DistanceY { a, b, .. }
            | Self::Distance { a, b, .. } => {
                vec![a, b]
            }
            Self::PointOnCircle { point, center, .. } => vec![point, center],
            Self::TangentLineCircle { a, b, center, .. } => vec![a, b, center],
            Self::Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            } => vec![a, b, axis_a, axis_b],
            Self::Midpoint { point, a, b } | Self::OnLine { point, a, b } => vec![point, a, b],
            Self::Parallel { a, b, c, d }
            | Self::Perpendicular { a, b, c, d }
            | Self::EqualLength { a, b, c, d }
            | Self::Angle { a, b, c, d, .. } => vec![a, b, c, d],
        }
    }

    /// Its name in a feature graph
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::At { .. } => "at",
            Self::Coordinates { .. } => "coordinates",
            Self::Horizontal { .. } => "horizontal",
            Self::Vertical { .. } => "vertical",
            Self::Distance { .. } => "distance",
            Self::OnLine { .. } => "on_line",
            Self::EqualLength { .. } => "equal_length",
            Self::Angle { .. } => "angle",
            Self::DistanceX { .. } => "distance_x",
            Self::DistanceY { .. } => "distance_y",
            Self::Parallel { .. } => "parallel",
            Self::Perpendicular { .. } => "perpendicular",
            Self::Midpoint { .. } => "midpoint",
            Self::Symmetric { .. } => "symmetric",
            Self::PointOnCircle { .. } => "point_on_circle",
            Self::TangentLineCircle { .. } => "tangent_line_circle",
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::At { x, y, .. } | Self::Coordinates { x, y, .. } => {
                vec![Sized::length("x", x), Sized::length("y", y)]
            }
            Self::DistanceX { offset, .. } | Self::DistanceY { offset, .. } => {
                vec![Sized::length("offset", offset)]
            }
            Self::PointOnCircle { radius, .. } | Self::TangentLineCircle { radius, .. } => {
                vec![Sized::positive("radius", radius)]
            }
            Self::Distance { length, .. } => vec![Sized::length("length", length)],
            Self::Angle { angle, .. } => vec![Sized::angle("angle", angle)],
            Self::Horizontal { .. }
            | Self::Vertical { .. }
            | Self::OnLine { .. }
            | Self::Midpoint { .. }
            | Self::Symmetric { .. }
            | Self::Parallel { .. }
            | Self::Perpendicular { .. }
            | Self::EqualLength { .. } => Vec::new(),
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::At { x, y, .. } | Self::Coordinates { x, y, .. } => vec![x, y],
            Self::DistanceX { offset: own, .. }
            | Self::DistanceY { offset: own, .. }
            | Self::PointOnCircle { radius: own, .. }
            | Self::TangentLineCircle { radius: own, .. }
            | Self::Distance { length: own, .. }
            | Self::Angle { angle: own, .. } => vec![own],
            Self::Horizontal { .. }
            | Self::Vertical { .. }
            | Self::OnLine { .. }
            | Self::Midpoint { .. }
            | Self::Symmetric { .. }
            | Self::Parallel { .. }
            | Self::Perpendicular { .. }
            | Self::EqualLength { .. } => Vec::new(),
        }
    }

    fn solvable(
        &self,
        pins: &BTreeMap<&Key, Pin>,
        parameters: &Parameters,
    ) -> Result<SketchRule, FormulaError> {
        let length = |own: &Formula| parameters.as_kind(own, Dimension::LENGTH);
        let pin = |name: &Key| pins[name];
        Ok(match self {
            Self::At { point, x, y } | Self::Coordinates { point, x, y } => SketchRule::At {
                pin: pin(point),
                place: v2(length(x)?, length(y)?),
            },
            Self::Horizontal { a, b } => SketchRule::Horizontal {
                a: pin(a),
                b: pin(b),
            },
            Self::Vertical { a, b } => SketchRule::Vertical {
                a: pin(a),
                b: pin(b),
            },
            Self::Distance { a, b, length: own } => SketchRule::Distance {
                a: pin(a),
                b: pin(b),
                length: length(own)?,
            },
            Self::OnLine { point, a, b } => SketchRule::OnLine {
                pin: pin(point),
                a: pin(a),
                b: pin(b),
            },
            Self::EqualLength { a, b, c, d } => SketchRule::EqualLength {
                a: pin(a),
                b: pin(b),
                c: pin(c),
                d: pin(d),
            },
            Self::DistanceX { a, b, offset } => SketchRule::DistanceX {
                a: pin(a),
                b: pin(b),
                offset: length(offset)?,
            },
            Self::DistanceY { a, b, offset } => SketchRule::DistanceY {
                a: pin(a),
                b: pin(b),
                offset: length(offset)?,
            },
            Self::Parallel { a, b, c, d } => SketchRule::Parallel {
                a: pin(a),
                b: pin(b),
                c: pin(c),
                d: pin(d),
            },
            Self::Perpendicular { a, b, c, d } => SketchRule::Perpendicular {
                a: pin(a),
                b: pin(b),
                c: pin(c),
                d: pin(d),
            },
            Self::Midpoint { point, a, b } => SketchRule::Midpoint {
                pin: pin(point),
                a: pin(a),
                b: pin(b),
            },
            Self::Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            } => SketchRule::Symmetric {
                a: pin(a),
                b: pin(b),
                axis_a: pin(axis_a),
                axis_b: pin(axis_b),
            },
            Self::PointOnCircle {
                point,
                center,
                radius,
            } => SketchRule::PointOnCircle {
                pin: pin(point),
                center: pin(center),
                radius: length(radius)?,
            },
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => SketchRule::TangentLineCircle {
                a: pin(a),
                b: pin(b),
                center: pin(center),
                radius: length(radius)?,
            },
            Self::Angle { a, b, c, d, angle } => SketchRule::Angle {
                a: pin(a),
                b: pin(b),
                c: pin(c),
                d: pin(d),
                degrees: parameters.as_kind(angle, Dimension::ANGLE)?,
            },
        })
    }
}

impl PlannedLoop {
    /// Resolve a rounded rectangle that retains four straight sides.
    pub fn rounded_dimensions(
        parameters: &Parameters,
        width: &Formula,
        height: &Formula,
        radius: &Formula,
    ) -> Result<[f64; 3], NoDrawing> {
        let width = parameters.as_kind(width, Dimension::LENGTH)?;
        let height = parameters.as_kind(height, Dimension::LENGTH)?;
        let radius = parameters.as_kind(radius, Dimension::LENGTH)?;
        if radius < 0. || 2. * radius >= width.min(height) {
            return Err(NoDrawing::Shape(
                "a corner radius must be nonnegative and smaller than half of both sides".into(),
            ));
        }

        Ok([width, height, radius])
    }

    /// The points that it goes through or around
    pub fn points(&self) -> Vec<&Key> {
        match self {
            Self::Profile2d(profile) => profile.points(),
            Self::Polygon(points) | Self::UnorientedPolygon(points) => points.iter().collect(),
            Self::RoundedRectangle { center, .. } | Self::Circle { center, .. } => vec![center],
        }
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Profile2d(profile) => profile.sizes(),
            Self::Polygon(_) | Self::UnorientedPolygon(_) => Vec::new(),
            Self::RoundedRectangle {
                width,
                height,
                radius,
                ..
            } => vec![
                Sized::length("width", width),
                Sized::length("height", height),
                Sized::length("radius", radius),
            ],
            Self::Circle { radius, .. } => vec![Sized::length("radius", radius)],
        }
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Profile2d(profile) => profile.formulas_mut(),
            Self::Polygon(_) | Self::UnorientedPolygon(_) => vec![],
            Self::Circle { radius, .. } => vec![radius],
            Self::RoundedRectangle {
                width,
                height,
                radius,
                ..
            } => vec![width, height, radius],
        }
    }

    pub(super) fn drawn(
        &self,
        places: &BTreeMap<&Key, V2>,
        parameters: &Parameters,
    ) -> Result<Boundary, NoDrawing> {
        let outline = match self {
            Self::Profile2d(profile) => {
                return profile.drawn(places, parameters).map(Boundary::Computed);
            }
            Self::Polygon(points) | Self::UnorientedPolygon(points) => {
                let corners: Vec<V2> = points.iter().map(|name| places[name]).collect();
                // a fixed winding protects named sides from changing places after an edit
                if matches!(self, Self::Polygon(_)) {
                    let next = corners.iter().cycle().skip(1);
                    let doubled: f64 = corners.iter().zip(next).map(|(a, b)| a.cross(*b)).sum();
                    if doubled <= 0.0 {
                        return Err(NoDrawing::TurnedOver);
                    }
                }
                Loop::polygon(&corners)
            }
            Self::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => {
                let [width, height, radius] =
                    Self::rounded_dimensions(parameters, width, height, radius)?;
                Loop::rounded_rectangle(
                    width,
                    height,
                    radius,
                    feruscad_kernel::RectanglePosition::Center(places[center]),
                )
            }
            Self::Circle { center, radius } => {
                let radius = parameters.as_kind(radius, Dimension::LENGTH)?;
                let V2 { x, y } = places[center];
                Loop::circle(radius).and_then(|own| own.moved(Affine2::shift(x, y)))
            }
        }?;
        Ok(Boundary::Simple(outline))
    }
}

/// Why a sketch gives no drawing for the sizes of now
#[derive(Clone, Debug, PartialEq, Error)]
pub enum NoDrawing {
    /// A solution was requested for a different set or order of points
    #[error("the rebuilt points do not match the sketch")]
    MismatchedPoints,
    /// A size without a value
    #[error(transparent)]
    Formula(#[from] FormulaError),
    /// Rules that contradict each other for these sizes
    #[error("{0}")]
    Rules(String),
    /// An outline that runs clockwise or has no area for these sizes, so its sides would change
    /// places
    #[error("the outline turns over or has no area")]
    TurnedOver,
    /// An outline that crosses itself, a hole outside of it, or another drawing that is none
    #[error("{0}")]
    Shape(String),
}

impl PlannedSketch {
    /// A sketch with material inside of `outline` and none inside of the holes
    pub fn new(
        points: Vec<PlannedPoint>,
        rules: Vec<PlannedRule>,
        outline: PlannedLoop,
        holes: Vec<PlannedLoop>,
    ) -> Result<Self, SketchPlanError> {
        let mut known = BTreeSet::new();
        for own in &points {
            if !known.insert(&own.name) {
                let point = own.name.clone();
                return Err(SketchPlanError::Twice { point });
            }
        }
        let loops = || [&outline].into_iter().chain(&holes);
        for own in loops() {
            own.validate(0)?;
        }
        let named = rules
            .iter()
            .flat_map(PlannedRule::points)
            .chain(loops().flat_map(PlannedLoop::points));
        for point in named {
            if !known.contains(point) {
                let point = point.clone();
                return Err(SketchPlanError::NoPoint { point });
            }
        }
        Ok(Self {
            points,
            rules,
            outline: Box::new(outline),
            holes,
        })
    }

    /// Its points
    pub fn points(&self) -> &[PlannedPoint] {
        &self.points
    }

    /// The conditions between them
    pub fn rules(&self) -> &[PlannedRule] {
        &self.rules
    }

    /// The line around the material
    pub fn outline(&self) -> &PlannedLoop {
        &self.outline
    }

    /// The lines around its holes
    pub fn holes(&self) -> &[PlannedLoop] {
        &self.holes
    }

    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        let loops = [self.outline.as_ref()].into_iter().chain(&self.holes);
        let rules = self.rules.iter().flat_map(PlannedRule::sizes);
        rules.chain(loops.flat_map(PlannedLoop::sizes)).collect()
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let dimensions = std::iter::once(self.outline.as_mut())
            .chain(&mut self.holes)
            .flat_map(PlannedLoop::formulas_mut);
        let rules = self.rules.iter_mut().flat_map(PlannedRule::formulas_mut);
        rules.chain(dimensions).collect()
    }

    // each outline has its own solver history unless points or constraints link it to another
    fn groups(&self) -> Vec<Group<'_>> {
        let mut links: BTreeMap<&Key, Vec<&Key>> = BTreeMap::new();
        let loops = [self.outline.as_ref()].into_iter().chain(&self.holes);
        for points in loops
            .map(PlannedLoop::points)
            .chain(self.rules.iter().map(PlannedRule::points))
        {
            for pair in points.windows(2) {
                links.entry(pair[0]).or_default().push(pair[1]);
                links.entry(pair[1]).or_default().push(pair[0]);
            }
        }
        let mut membership = BTreeMap::new();
        let mut groups = Vec::new();
        for point in &self.points {
            if !membership.contains_key(&point.name) {
                let mut pending = vec![&point.name];
                while let Some(name) = pending.pop() {
                    membership.insert(name, groups.len());
                    pending.extend(links.remove(name).unwrap_or_default());
                }
                groups.push(Group::default());
            }
            // keep the original order of points and equations within each solve
            groups[membership[&point.name]].points.push(point);
        }
        for rule in &self.rules {
            groups[membership[rule.points()[0]]].rules.push(rule);
        }
        groups
    }

    pub(super) fn solved(&self, parameters: &Parameters) -> Result<SolvedPlan, NoDrawing> {
        let mut places = BTreeMap::new();
        let mut freedom = 0;
        for group in self.groups() {
            freedom += group.solve(parameters, &mut places)?;
        }
        let drawing = drawing_with_holes(&self.outline, &self.holes, &places, parameters)?;
        let named = |own: &PlannedPoint| (own.name.clone(), places[&own.name]);
        Ok(SolvedPlan {
            drawing,
            places: self.points.iter().map(named).collect(),
            freedom,
        })
    }
}

fn constrained<'a>(
    points: impl Iterator<Item = (&'a Key, V2)>,
    rules: impl Iterator<Item = &'a PlannedRule>,
    parameters: &Parameters,
) -> Result<(Sketch, BTreeMap<&'a Key, Pin>), FormulaError> {
    let mut sketch = Sketch::new();
    let pins = points
        .map(|(name, place)| (name, sketch.pin(place)))
        .collect();
    for rule in rules {
        sketch.require(rule.solvable(&pins, parameters)?);
    }
    Ok((sketch, pins))
}

impl<'a> Group<'a> {
    fn solve(
        &self,
        parameters: &Parameters,
        places: &mut BTreeMap<&'a Key, V2>,
    ) -> Result<usize, NoDrawing> {
        // primitive corners must not start collapsed, but a pin constraint
        // must leave the author's guess intact to select the same solution
        let mut fixed = BTreeMap::new();
        for rule in &self.rules {
            if let PlannedRule::Coordinates { point, x, y } = rule {
                fixed.insert(
                    point,
                    v2(
                        parameters.as_kind(x, Dimension::LENGTH)?,
                        parameters.as_kind(y, Dimension::LENGTH)?,
                    ),
                );
            }
        }
        let initial = self
            .points
            .iter()
            .map(|own| (&own.name, fixed.get(&own.name).copied().unwrap_or(own.near)));
        let (sketch, pins) = constrained(initial, self.rules.iter().copied(), parameters)?;
        let refused = |e: feruscad_kernel::SketchError| NoDrawing::Rules(e.to_string());
        let solved = sketch.solve().map_err(refused)?;
        for (name, pin) in &pins {
            places.insert(*name, solved.place(*pin).map_err(refused)?);
        }
        Ok(solved.freedom())
    }
}

impl super::SketchState {
    /// Recover the kernel solution and its status at the rebuilt positions, without iterating.
    /// Supply the sketch and parameter values used for this rebuild.
    pub fn solution(
        &self,
        plan: &PlannedSketch,
        parameters: &Parameters,
    ) -> Result<feruscad_kernel::Solved, NoDrawing> {
        if !self
            .places
            .iter()
            .map(|(name, _)| name)
            .eq(plan.points().iter().map(|point| &point.name))
        {
            return Err(NoDrawing::MismatchedPoints);
        }
        let places = self.places.iter().map(|(name, place)| (name, *place));
        let (sketch, _) = constrained(places, plan.rules().iter(), parameters)?;
        sketch
            .checked_solution()
            .map_err(|e| NoDrawing::Rules(e.to_string()))
    }
}
