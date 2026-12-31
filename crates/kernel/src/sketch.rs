//! Points whose places follow from rules, such as distances and angles between them

mod solve;

use std::f64::consts::PI;
use std::fmt;

use crate::budget::Limit;
use crate::chosen::Mark;
use crate::error::ShapeError;
use crate::field::is_in_reach;
use crate::tolerance::SPECK;
use crate::trig::{atan2, sin_cos_degrees};
use crate::vector::{V2, v2};
use solve::{Conditions, moved_until_met, rank};

/// A point of a [`Sketch`]
///
/// It works in the sketch that made it and in one that began with the same guesses, where it means
/// the same point. Every other sketch refuses it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin {
    row: usize,
    mark: Mark,
}

/// A condition between points of a sketch. Lengths are in mm, angles in degrees
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SketchRule {
    /// The point lies there
    At {
        /// The point
        pin: Pin,
        /// Its place
        place: V2,
    },
    /// Both points have the same y
    #[expect(missing_docs, reason = "the two points")]
    Horizontal { a: Pin, b: Pin },
    /// Both points have the same x
    #[expect(missing_docs, reason = "the two points")]
    Vertical { a: Pin, b: Pin },
    /// The points are this far apart
    #[expect(missing_docs, reason = "the two points and the way between them")]
    Distance { a: Pin, b: Pin, length: f64 },
    /// `pin` lies on the endless line through distinct points `a` and `b`
    #[expect(missing_docs, reason = "the line above has them")]
    OnLine { pin: Pin, a: Pin, b: Pin },
    /// `a` is as far from `b` as `c` is from `d`
    #[expect(missing_docs, reason = "the line above has them")]
    EqualLength { a: Pin, b: Pin, c: Pin, d: Pin },
    /// The counterclockwise angle from the direction a-b to the direction c-d
    #[expect(missing_docs, reason = "the line above has them")]
    Angle {
        a: Pin,
        b: Pin,
        c: Pin,
        d: Pin,
        degrees: f64,
    },
    /// Signed horizontal offset from `a` to `b`
    #[expect(missing_docs, reason = "the variant explains its fields")]
    DistanceX { a: Pin, b: Pin, offset: f64 },
    /// Signed vertical offset from `a` to `b`
    #[expect(missing_docs, reason = "the variant explains its fields")]
    DistanceY { a: Pin, b: Pin, offset: f64 },
    /// The lines through `a,b` and `c,d` are parallel
    #[expect(missing_docs, reason = "the variant explains its fields")]
    Parallel { a: Pin, b: Pin, c: Pin, d: Pin },
    /// The lines through `a,b` and `c,d` are perpendicular
    #[expect(missing_docs, reason = "the variant explains its fields")]
    Perpendicular { a: Pin, b: Pin, c: Pin, d: Pin },
    /// The point halfway from `a` to `b`
    #[expect(missing_docs, reason = "the variant explains its fields")]
    Midpoint { pin: Pin, a: Pin, b: Pin },
    /// The reflection of `a` across the axis through `axis_a,axis_b` is `b`
    #[expect(missing_docs, reason = "the variant explains its fields")]
    Symmetric {
        a: Pin,
        b: Pin,
        axis_a: Pin,
        axis_b: Pin,
    },
    /// The point lies on the circle of positive radius around `center`
    #[expect(missing_docs, reason = "the variant explains its fields")]
    PointOnCircle { pin: Pin, center: Pin, radius: f64 },
    /// The line through `a,b` touches the circle of positive radius around `center`.
    /// The original pin guesses select the side of the directed line, defaulting to the left.
    #[expect(missing_docs, reason = "the variant explains its fields")]
    TangentLineCircle {
        a: Pin,
        b: Pin,
        center: Pin,
        radius: f64,
    },
}

/// Why a sketch has no solution
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SketchError {
    /// A number that is not finite or lies beyond [`REACH`](crate::REACH)
    OutOfReach,
    /// A circle requires a strictly positive radius
    NonPositiveRadius,
    /// A rule names a point of another sketch
    UnknownPin,
    /// No position near the starting guess meets all rules
    Conflict {
        /// The rule that is farthest from being met there
        rule: SketchRule,
        /// By how much, in mm, or in degrees for an angle
        off: f64,
    },
    /// The budget of the run is used up
    OverBudget(Limit),
}

impl From<Limit> for SketchError {
    fn from(limit: Limit) -> Self {
        Self::OverBudget(limit)
    }
}

impl fmt::Display for SketchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfReach => {
                f.write_str("a number is not finite or lies farther than 1 km from the origin")
            }
            Self::NonPositiveRadius => f.write_str("a circle radius must be positive"),
            Self::UnknownPin => f.write_str("a rule names a point of another sketch"),
            Self::Conflict { rule, off } => {
                let unit = match rule {
                    SketchRule::Angle { .. } => "degrees",
                    _ => "mm",
                };
                write!(
                    f,
                    "no places near the guesses meet all rules, and one is off by {off} {unit}"
                )
            }
            Self::OverBudget(limit) => ShapeError::from(*limit).fmt(f),
        }
    }
}

impl std::error::Error for SketchError {}

/// Points at a starting guess, with rules for their final places
#[derive(Clone, Debug, Default)]
pub struct Sketch {
    pins: Pins,
    rules: Vec<SketchRule>,
}

/// Points that a [`Pin`] can name
#[derive(Clone, Debug, Default)]
struct Pins {
    places: Vec<V2>,
    /// For each point a digest of the guesses up to and including it
    marks: Vec<Mark>,
}

impl Pins {
    fn row_of(&self, pin: Pin) -> Result<usize, SketchError> {
        if self.marks.get(pin.row) == Some(&pin.mark) {
            Ok(pin.row)
        } else {
            Err(SketchError::UnknownPin)
        }
    }
}

/// Local degrees of freedom and dependent scalar equations at a solution
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstraintStatus {
    /// All coordinates are fixed by independent equations
    FullyConstrained,
    /// Independent equations leave some motion
    UnderConstrained {
        /// Number of free directions
        dof: usize,
    },
    /// All coordinates are fixed with some dependent equations
    Redundant {
        /// Local Jacobian rank deficiency, including dependent and locally singular (zero) rows
        redundant: usize,
    },
    /// Some motion remains despite dependent equations
    UnderConstrainedRedundant {
        /// Number of free directions
        dof: usize,
        /// Local Jacobian rank deficiency, including dependent and locally singular (zero) rows
        redundant: usize,
    },
}

impl ConstraintStatus {
    /// Classify the total free directions and dependent rows of independent groups.
    pub fn from_counts(dof: usize, redundant: usize) -> Self {
        match (dof, redundant) {
            (0, 0) => Self::FullyConstrained,
            (dof, 0) => Self::UnderConstrained { dof },
            (0, redundant) => Self::Redundant { redundant },
            (dof, redundant) => Self::UnderConstrainedRedundant { dof, redundant },
        }
    }

    /// Number of free directions
    pub fn freedom(self) -> usize {
        match self {
            Self::FullyConstrained | Self::Redundant { .. } => 0,
            Self::UnderConstrained { dof } | Self::UnderConstrainedRedundant { dof, .. } => dof,
        }
    }

    /// Number of dependent scalar equations
    pub fn redundant(self) -> usize {
        match self {
            Self::FullyConstrained | Self::UnderConstrained { .. } => 0,
            Self::Redundant { redundant } | Self::UnderConstrainedRedundant { redundant, .. } => {
                redundant
            }
        }
    }
}

/// Places that meet every rule
#[derive(Clone, Debug)]
pub struct Solved {
    pins: Pins,
    status: ConstraintStatus,
}

/// The largest error of a rule in a solved sketch, in mm or radians
const MET: f64 = 1e-9;

impl Sketch {
    /// An empty sketch
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a point near the place where it is expected
    pub fn pin(&mut self, guess: V2) -> Pin {
        let before = self.pins.marks.last().copied().unwrap_or(Mark::START);
        let mark = before.stirred(guess.x.to_bits()).stirred(guess.y.to_bits());
        let row = self.pins.places.len();
        self.pins.places.push(guess);
        self.pins.marks.push(mark);
        Pin { row, mark }
    }

    /// Adds a condition
    pub fn require(&mut self, rule: SketchRule) {
        self.rules.push(rule);
    }

    /// Moves the points until every rule holds, starting from the guesses
    ///
    /// Damped least squares. With several solutions it finds one near the guess. Built for sketches
    /// of up to a few dozen points, as each step solves a dense system
    pub fn solve(&self) -> Result<Solved, SketchError> {
        self.solve_from([])
    }

    /// Start selected points at new coordinates while retaining the tangent sides
    /// defined by the original pin guesses.
    pub fn solve_from(
        &self,
        starts: impl IntoIterator<Item = (Pin, V2)>,
    ) -> Result<Solved, SketchError> {
        let mut initial = std::borrow::Cow::Borrowed(self.pins.places.as_slice());
        for (pin, start) in starts {
            if !start.is_in_reach() {
                return Err(SketchError::OutOfReach);
            }
            initial.to_mut()[self.pins.row_of(pin)?] = start;
        }
        let guesses = initial.as_ref();
        if !guesses.iter().all(|p| p.is_in_reach()) {
            return Err(SketchError::OutOfReach);
        }
        let rules = self
            .rules
            .iter()
            .map(|r| r.checked(&self.pins, guesses))
            .collect::<Result<Vec<_>, _>>()?;
        let equations = Condition::equations(&rules);
        let conditions = Conditions(&equations);
        let errors = conditions.errors(guesses);
        if !errors.iter().map(|e| e * e).sum::<f64>().is_finite() {
            return Err(SketchError::OutOfReach);
        }
        let mut fixed = vec![None; guesses.len()];
        for rule in &rules {
            if let Condition::At(pin, place) = *rule {
                fixed[pin] = Some(place);
            }
        }
        let places = moved_until_met(&conditions, &rules, guesses, &fixed)?;
        if !places.iter().all(|p| p.is_in_reach()) {
            return Err(SketchError::OutOfReach);
        }
        let off = |rule: &Condition| rule.off(&places);
        let farthest = self
            .rules
            .iter()
            .zip(rules.iter().map(off))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((&rule, off)) = farthest
            && (off > MET || off.is_nan())
        {
            let off = match rule {
                SketchRule::Angle { .. } => off.to_degrees(),
                _ => off,
            };
            return Err(SketchError::Conflict { rule, off });
        }
        let slopes = conditions.slopes(&places)?;
        let rows = slopes.len();
        let independent = rank(slopes, &fixed)?;
        let status = ConstraintStatus::from_counts(
            (2 * places.len()).saturating_sub(independent),
            rows.saturating_sub(independent),
        );
        Ok(Solved {
            pins: Pins {
                places,
                marks: self.pins.marks.clone(),
            },
            status,
        })
    }
}

impl Solved {
    /// Where a point ended up
    pub fn place(&self, pin: Pin) -> Result<V2, SketchError> {
        self.pins.row_of(pin).map(|row| self.pins.places[row])
    }

    /// How many directions the rules leave open. 0 means that they fix every point
    pub fn freedom(&self) -> usize {
        self.status.freedom()
    }

    /// Local constraint status from the rank of the solved Jacobian
    pub fn status(&self) -> ConstraintStatus {
        self.status
    }
}

/// The larger one, or no number if one of them is none
fn larger(a: f64, b: f64) -> f64 {
    if a >= b || a.is_nan() { a } else { b }
}

/// A rule whose points are known to belong to the sketch, by their rows
#[derive(Clone, Copy)]
enum Condition {
    At(usize, V2),
    DistanceX([usize; 2], f64),
    DistanceY([usize; 2], f64),
    Parallel([usize; 4], f64),
    Perpendicular([usize; 4], f64),
    Symmetric([usize; 4]),
    Tangent(usize, [usize; 2], f64),
    Midpoint(usize, [usize; 2]),
    Distance([usize; 2], f64),
    OnLine(usize, [usize; 2]),
    EqualLength([usize; 4]),
    Angle([usize; 4], f64),
}

impl SketchRule {
    fn checked(self, pins: &Pins, guesses: &[V2]) -> Result<Condition, SketchError> {
        let row = |pin| pins.row_of(pin);
        let value = |x: f64| is_in_reach(x).then_some(x).ok_or(SketchError::OutOfReach);
        let positive = |radius: f64| {
            if radius <= 0.0 {
                Err(SketchError::NonPositiveRadius)
            } else {
                value(radius)
            }
        };
        Ok(match self {
            Self::At { pin, place } => {
                if !place.is_in_reach() {
                    return Err(SketchError::OutOfReach);
                }
                Condition::At(row(pin)?, place)
            }
            Self::Horizontal { a, b } => Condition::DistanceY([row(a)?, row(b)?], 0.0),
            Self::Vertical { a, b } => Condition::DistanceX([row(a)?, row(b)?], 0.0),
            Self::DistanceX { a, b, offset } => {
                Condition::DistanceX([row(a)?, row(b)?], value(offset)?)
            }
            Self::DistanceY { a, b, offset } => {
                Condition::DistanceY([row(a)?, row(b)?], value(offset)?)
            }
            Self::Parallel { a, b, c, d } | Self::Perpendicular { a, b, c, d } => {
                let legs = [row(a)?, row(b)?, row(c)?, row(d)?];
                let [a, b, c, d] = legs.map(|i| guesses[i]);
                // A fixed scale keeps the angular derivatives perpendicular to the legs.
                let scale = (b - a).len().min((d - c).len()).max(1.0);
                if matches!(self, Self::Parallel { .. }) {
                    Condition::Parallel(legs, scale)
                } else {
                    Condition::Perpendicular(legs, scale)
                }
            }
            Self::Midpoint { pin, a, b } => Condition::Midpoint(row(pin)?, [row(a)?, row(b)?]),
            Self::Symmetric {
                a,
                b,
                axis_a,
                axis_b,
            } => Condition::Symmetric([row(a)?, row(b)?, row(axis_a)?, row(axis_b)?]),
            Self::PointOnCircle {
                pin,
                center,
                radius,
            } => Condition::Distance([row(center)?, row(pin)?], positive(radius)?),
            Self::TangentLineCircle {
                a,
                b,
                center,
                radius,
            } => {
                let (a, b, center) = (row(a)?, row(b)?, row(center)?);
                let radius = positive(radius)?;
                let [a0, b0, center0] = [a, b, center].map(|i| pins.places[i]);
                if ![a0, b0, center0].iter().all(|p| p.is_in_reach()) {
                    return Err(SketchError::OutOfReach);
                }
                let signed_radius = if (b0 - a0).cross(center0 - a0) < 0.0 {
                    -radius
                } else {
                    radius
                };
                Condition::Tangent(center, [a, b], signed_radius)
            }
            Self::Distance { a, b, length } => {
                Condition::Distance([row(a)?, row(b)?], value(length)?)
            }
            Self::OnLine { pin, a, b } => Condition::OnLine(row(pin)?, [row(a)?, row(b)?]),
            Self::EqualLength { a, b, c, d } => {
                Condition::EqualLength([row(a)?, row(b)?, row(c)?, row(d)?])
            }
            Self::Angle {
                a,
                b,
                c,
                d,
                degrees,
            } => Condition::Angle([row(a)?, row(b)?, row(c)?, row(d)?], value(degrees)?),
        })
    }
}

impl Condition {
    /// Reduce SDK and saved sketch rules to regular equations, keeping the originals for diagnostics
    fn equations(mut rules: &[Self]) -> Vec<Self> {
        let mut equations = Vec::with_capacity(rules.len());
        while let Some((&rule, rest)) = rules.split_first() {
            rules = rest;
            match rule {
                Self::Distance(ends, 0.0) => {
                    equations.extend([Self::DistanceY(ends, 0.0), Self::DistanceX(ends, 0.0)]);
                }
                Self::EqualLength(legs @ [center, a, other, b])
                    if center == other
                        && matches!(rest.first(), Some(Self::Angle(pair, 180.0)) if *pair == legs) =>
                {
                    equations.push(Self::Midpoint(center, [a, b]));
                    rules = &rest[1..];
                }
                _ => equations.push(rule),
            }
        }
        equations
    }

    /// Signed deviation in (-π/2, π/2] for unoriented lines
    fn line_angle(&self, u: V2, v: V2) -> f64 {
        if !has_angle(u, v) {
            return PI / 2.0;
        }
        let target = if matches!(self, Self::Perpendicular(..)) {
            u.left()
        } else {
            u
        };
        let (sin, cos) = (target.cross(v), target.dot(v));
        if cos < 0.0 || (cos == 0.0 && sin < 0.0) {
            atan2(-sin, -cos)
        } else {
            atan2(sin, cos)
        }
    }

    /// How far the places are from meeting it
    fn errors(&self, at: &[V2]) -> impl Iterator<Item = f64> + use<> {
        let way = |a: usize, b: usize| at[b] - at[a];
        let (first, second) = match *self {
            Self::At(pin, place) => (at[pin].x - place.x, Some(at[pin].y - place.y)),
            Self::DistanceX([a, b], offset) => (way(a, b).x - offset, None),
            Self::DistanceY([a, b], offset) => (way(a, b).y - offset, None),
            Self::Parallel([a, b, c, d], scale) | Self::Perpendicular([a, b, c, d], scale) => {
                (scale * self.line_angle(way(a, b), way(c, d)), None)
            }
            Self::Symmetric([a, b, c, d]) => {
                let unit = solve::length_slope(way(c, d));
                let mid = (way(c, a) + way(c, b)) * 0.5;
                (unit.cross(mid), Some(unit.dot(way(a, b))))
            }
            Self::Midpoint(center, [a, b]) => {
                let delta = way(center, a) + way(center, b);
                (delta.x, Some(delta.y))
            }
            Self::Distance([a, b], length) => (way(a, b).len() - length, None),
            Self::OnLine(pin, [a, b]) | Self::Tangent(pin, [a, b], _) => {
                let along = way(a, b);
                let long = along.len();
                // other rules may separate the ends before the final check
                let left = if long > 0.0 {
                    along.cross(at[pin] - at[a]) / long
                } else {
                    0.0
                };
                if let Self::Tangent(_, _, radius) = *self {
                    (left - radius, None)
                } else {
                    (left, None)
                }
            }
            Self::EqualLength([a, b, c, d]) => (way(a, b).len() - way(c, d).len(), None),
            Self::Angle([a, b, c, d], degrees) => {
                let (u, v) = (way(a, b), way(c, d));
                // other rules can separate collapsed legs during the solve
                let err = if !has_angle(u, v) {
                    PI
                } else {
                    let (sin, cos) = sin_cos_degrees(degrees);
                    let turned = v2(u.x * cos - u.y * sin, u.x * sin + u.y * cos);
                    atan2(turned.cross(v), turned.dot(v))
                };
                (err, None)
            }
        };
        std::iter::once(first).chain(second)
    }

    /// How far the places are from meeting this rule, refusing collapsed directions
    fn off(&self, at: &[V2]) -> f64 {
        let collapsed = |a: usize, b: usize| (at[b] - at[a]).len() < SPECK;
        match *self {
            Self::Tangent(_, [a, b], radius) if (at[b] - at[a]).len() <= SPECK => {
                return radius.abs().max(SPECK);
            }
            Self::OnLine(_, [a, b]) | Self::Symmetric([_, _, a, b]) if collapsed(a, b) => {
                return SPECK;
            }
            Self::Parallel([a, b, c, d], _) | Self::Perpendicular([a, b, c, d], _) => {
                let (u, v) = (at[b] - at[a], at[d] - at[c]);
                let length = u.len().min(v.len());
                if length < SPECK {
                    return SPECK;
                }
                return length * self.line_angle(u, v).abs();
            }
            Self::Angle([a, b, c, d], _) if collapsed(a, b) || collapsed(c, d) => return PI,
            _ => {}
        }
        let off = self.errors(at).map(f64::abs).fold(0.0, larger);
        if matches!(self, Self::Midpoint(..)) {
            off * 0.5
        } else {
            off
        }
    }
}

/// Short legs can guide a step before they reach the final minimum length
fn has_angle(u: V2, v: V2) -> bool {
    u.len() > SPECK / 10.0 && v.len() > SPECK / 10.0
}

#[cfg(test)]
mod tests {
    use super::ConstraintStatus::*;

    #[test]
    fn rank_deficits_classify_all_four_states() {
        let classify = super::ConstraintStatus::from_counts;
        assert_eq!(classify(0, 0), FullyConstrained);
        assert_eq!(classify(1, 0), UnderConstrained { dof: 1 });
        assert_eq!(classify(0, 2), Redundant { redundant: 2 });
        assert_eq!(
            classify(1, 2),
            UnderConstrainedRedundant {
                dof: 1,
                redundant: 2
            }
        );
    }
}
