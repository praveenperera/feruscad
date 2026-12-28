//! Drawings as sketches with rules, so that a person changes a size and the rest follows

mod freedom;
mod rules;

use std::f64::consts::{FRAC_PI_2, TAU};
use std::ops::Range;

use feruscad_kernel::trig::{atan2, cos, sin_cos};
use feruscad_kernel::{Curve, Drawing, Loop, V2};

use super::Origin;
pub(crate) use rules::{Rule, Ruled, SketchAxis, Subject, independent};

/// How far two places of a drawing may be apart and still be one, in mm
const SAME: f64 = 1e-9;

/// The sine of the most that two directions may differ and still go on smoothly
const SMOOTH: f64 = 1e-7;

/// Most numbers that the lines, arcs and circles of a sketch may have together. FreeCAD solves all
/// of them at once, which takes it minutes beyond this
const MOST_NUMBERS: usize = 1200;

/// A place on an element of a sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Start,
    End,
    Middle,
}

/// A line, a circle, an arc or a fixed curve of a sketch
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Element {
    Line {
        from: V2,
        to: V2,
    },
    Circle {
        center: V2,
        radius: f64,
    },
    /// It runs counterclockwise from one angle to a larger one, in radians
    Arc {
        center: V2,
        radius: f64,
        from: f64,
        to: f64,
    },
    /// A curve without a size of its own. It keeps its shape
    Spline(Spline),
}

/// A B-spline with weights
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spline {
    pub(crate) degree: usize,
    pub(crate) poles: Vec<(V2, f64)>,
    /// Each knot with how often it counts
    pub(crate) knots: Vec<(f64, usize)>,
}

/// An element with the way that an outline runs through it
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) element: Element,
    /// The outline runs from the end to the start, as along an arc that goes clockwise
    is_backward: bool,
}

/// A drawing as elements and the rules between them
#[derive(Clone, Debug)]
pub(crate) struct Sketched {
    pub(crate) elements: Vec<Drawn>,
    pub(crate) rules: Vec<Ruled>,
    /// In how many ways the elements can still move. FreeCAD calls these degrees of freedom
    pub(crate) freedom: usize,
    /// The elements of each outline, one after the other around it
    pub(crate) loops: Vec<Range<usize>>,
}

/// A drawing with more elements than FreeCAD can solve in a usable time
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TooManyElements;

impl Element {
    pub(crate) fn place(&self, spot: Spot) -> V2 {
        match (self, spot) {
            (Self::Line { from, .. }, Spot::Start) => *from,
            (Self::Line { to, .. }, Spot::End) => *to,
            (Self::Line { from, to }, Spot::Middle) => (*from + *to) * 0.5,
            (Self::Circle { center, .. }, _) | (Self::Arc { center, .. }, Spot::Middle) => *center,
            (Self::Arc { from, .. }, Spot::Start) => self.on_circle(*from),
            (Self::Arc { to, .. }, Spot::End) => self.on_circle(*to),
            (Self::Spline(own), Spot::Start | Spot::Middle) => own.poles[0].0,
            (Self::Spline(own), Spot::End) => own.poles[own.poles.len() - 1].0,
        }
    }

    fn on_circle(&self, angle: f64) -> V2 {
        match self {
            Self::Arc { center, radius, .. } | Self::Circle { center, radius } => {
                let (s, c) = sin_cos(angle);
                *center + V2 { x: c, y: s } * *radius
            }
            Self::Line { from, .. } => *from,
            Self::Spline(own) => own.poles[0].0,
        }
    }

    /// The way that it runs at one of its ends, of length one
    pub(crate) fn heading(&self, spot: Spot) -> V2 {
        let unit = |v: V2| v * (1.0 / v.len());
        match self {
            Self::Line { from, to } => unit(*to - *from),
            Self::Arc { center, .. } | Self::Circle { center, .. } => {
                unit((self.place(spot) - *center).left())
            }
            Self::Spline(own) => {
                let last = own.poles.len() - 1;
                match spot {
                    Spot::Start | Spot::Middle => unit(own.poles[1].0 - own.poles[0].0),
                    Spot::End => unit(own.poles[last].0 - own.poles[last - 1].0),
                }
            }
        }
    }

    /// How many numbers say where it is
    pub(crate) fn numbers(&self) -> usize {
        match self {
            Self::Line { .. } => 4,
            Self::Circle { .. } => 3,
            Self::Arc { .. } => 5,
            Self::Spline(_) => 0,
        }
    }

    pub(crate) fn is_spline(&self) -> bool {
        matches!(self, Self::Spline(_))
    }

    /// Three places along it, for a comparison with an edge of a solid
    pub(crate) fn inner_places(&self) -> Option<[V2; 3]> {
        [0.25, 0.5, 0.75]
            .map(|t| match self {
                Self::Line { from, to } => Some(*from + (*to - *from) * t),
                Self::Arc { from, to, .. } => Some(self.on_circle(from + (to - from) * t)),
                Self::Circle { .. } => Some(self.on_circle(TAU * t)),
                Self::Spline(_) => None,
            })
            .into_iter()
            .collect::<Option<Vec<V2>>>()?
            .try_into()
            .ok()
    }

    /// How long it is. None for a spline
    pub(crate) fn length(&self) -> Option<f64> {
        match self {
            Self::Line { from, to } => Some(from.distance_to(*to)),
            Self::Arc {
                radius, from, to, ..
            } => Some(radius * (to - from)),
            Self::Circle { radius, .. } => Some(TAU * radius),
            Self::Spline(_) => None,
        }
    }
}

impl Drawn {
    /// The spots where an outline enters and leaves it
    fn ends(&self) -> [Spot; 2] {
        if self.is_backward {
            [Spot::End, Spot::Start]
        } else {
            [Spot::Start, Spot::End]
        }
    }

    /// Where the outline enters it
    pub(crate) fn corner(&self) -> V2 {
        self.element.place(self.ends()[0])
    }

    /// The way of the outline at the spot where it enters or leaves
    fn heading(&self, spot: Spot) -> V2 {
        let way = self.element.heading(spot);
        if self.is_backward { way * -1.0 } else { way }
    }

    /// How far the outline turns from its end to the start of the next element, from 0 for one that
    /// goes on smoothly up to 180 degrees, as the tangent of half the angle
    pub(crate) fn bend(&self, next: &Self) -> f64 {
        let (out, on) = (self.heading(self.ends()[1]), next.heading(next.ends()[0]));
        let (cross, dot) = (out.cross(on).abs(), out.dot(on));
        if cross <= SMOOTH && dot > 0.0 {
            0.0
        } else {
            cross / (1.0 + dot).max(f64::MIN_POSITIVE)
        }
    }

    fn of(curve: Curve) -> Self {
        let forward = |element| Self {
            element,
            is_backward: false,
        };
        match curve {
            Curve::Line { from, to } => forward(Element::Line { from, to }),
            Curve::Bezier { from, a, b, to } => forward(Element::Spline(Spline {
                degree: 3,
                poles: [from, a, b, to].map(|p| (p, 1.0)).into(),
                knots: vec![(0.0, 4), (1.0, 4)],
            })),
            Curve::Arc {
                from,
                to,
                center,
                u,
                v,
                start,
                sweep,
            } => {
                let radius = u.len();
                let is_round = (v.len() - radius).abs() <= SAME * radius
                    && u.dot(v).abs() <= SAME * radius * radius;
                if is_round {
                    // a mirrored arc has its v on the other side of u
                    let turn = if u.cross(v) < 0.0 { -sweep } else { sweep };
                    Self::of_round(center, radius, [from, to], turn)
                } else {
                    forward(Element::Spline(Spline::of_ellipse(
                        [from, to],
                        center,
                        [u, v],
                        start,
                        sweep,
                    )))
                }
            }
        }
    }

    fn of_round(center: V2, radius: f64, ends: [V2; 2], turn: f64) -> Self {
        let is_backward = turn < 0.0;
        let first = if is_backward { ends[1] } else { ends[0] };
        let out = first - center;
        let from = atan2(out.y, out.x);
        Self {
            element: Element::Arc {
                center,
                radius,
                from,
                to: from + turn.abs(),
            },
            is_backward,
        }
    }

    /// Both as one element, where the second one goes on along the same line or circle
    fn joined(&self, next: &Self) -> Option<Self> {
        match (&self.element, &next.element) {
            (&Element::Line { from, to }, &Element::Line { to: end, .. }) => {
                let (a, b) = (
                    self.element.heading(Spot::End),
                    next.element.heading(Spot::Start),
                );
                let goes_on = a.cross(b).abs() <= SAME && a.dot(b) > 0.0;
                // so that a small bend at the end of a long line is not lost
                let off = (to - from).cross(end - from).abs() / from.distance_to(end);
                (goes_on && off <= SAME).then_some(Self {
                    element: Element::Line { from, to: end },
                    is_backward: false,
                })
            }
            (
                &Element::Arc {
                    center,
                    radius,
                    from,
                    to,
                },
                &Element::Arc {
                    center: other,
                    radius: wide,
                    from: next_from,
                    to: next_to,
                },
            ) => {
                let is_same = center.distance_to(other) <= SAME
                    && (radius - wide).abs() <= SAME
                    && self.is_backward == next.is_backward;
                let turn = (to - from) + (next_to - next_from);
                let first = if self.is_backward { next_from } else { from };
                (is_same && turn <= TAU + SAME).then_some(Self {
                    element: Element::Arc {
                        center,
                        radius,
                        from: first,
                        to: first + turn,
                    },
                    is_backward: self.is_backward,
                })
            }
            _ => None,
        }
    }
}

impl Spline {
    /// Part of an ellipse, without any error, as the weights make up for the missing sine
    fn of_ellipse(ends: [V2; 2], center: V2, [u, v]: [V2; 2], start: f64, sweep: f64) -> Self {
        let mut count = 1;
        while sweep.abs() / f64::from(count) > FRAC_PI_2 + SMOOTH {
            count += 1;
        }
        let half = sweep / f64::from(2 * count);
        let at = |angle: f64, out: f64| {
            let (s, c) = sin_cos(angle);
            center + (u * c + v * s) * out
        };
        let mut poles = vec![(ends[0], 1.0)];
        let mut knots = vec![(0.0, 3)];
        for i in 0..count {
            let middle = start + half * f64::from(2 * i + 1);
            poles.push((at(middle, 1.0 / cos(half)), cos(half)));
            let is_last = i + 1 == count;
            let end = if is_last {
                ends[1]
            } else {
                at(middle + half, 1.0)
            };
            poles.push((end, 1.0));
            knots.push((f64::from(i + 1), if is_last { 3 } else { 2 }));
        }
        Self {
            degree: 2,
            poles,
            knots,
        }
    }
}

/// The elements around one outline. Pieces of one line or circle are one element
fn drawn(outline: &Loop) -> Vec<Drawn> {
    let mut all: Vec<Drawn> = Vec::new();
    for &curve in outline.curves() {
        let next = Drawn::of(curve);
        match all.last().and_then(|last| last.joined(&next)) {
            Some(both) => {
                all.pop();
                all.push(both);
            }
            None => all.push(next),
        }
    }
    // an outline may start in the middle of a side
    if let [first, .., last] = all.as_slice()
        && let Some(both) = last.joined(first)
    {
        all[0] = both;
        all.pop();
    }
    if let [
        Drawn {
            element: Element::Arc { center, radius, .. },
            ..
        },
    ] = all.as_slice()
    {
        let element = Element::Circle {
            center: *center,
            radius: *radius,
        };
        all[0] = Drawn {
            element,
            is_backward: false,
        };
    }
    all
}

impl Sketched {
    /// How many of its rules are guesses
    pub(crate) fn inferred_rules(&self) -> usize {
        let is_guess = |own: &&Ruled| own.origin == Origin::Inferred;
        self.rules.iter().filter(is_guess).count()
    }

    /// The elements of a drawing with the rules that a person would give them
    ///
    /// The corners come first, then what is level, upright or smooth, and sizes for all that can
    /// still move. No rule repeats what others say already, which FreeCAD would refuse
    pub(crate) fn of(drawing: &Drawing) -> Result<Self, TooManyElements> {
        let mut sketch = Self::geometry(drawing)?;
        (sketch.rules, sketch.freedom) = rules::rules_of(&sketch.elements, &sketch.loops);
        Ok(sketch)
    }

    pub(crate) fn geometry(drawing: &Drawing) -> Result<Self, TooManyElements> {
        let profiles = drawing.profiles();
        // all that hold material first, so that the first outline is never a hole
        let outlines = profiles.iter().map(|own| &own.loops()[0]);
        let holes = profiles.iter().flat_map(|own| &own.loops()[1..]);
        let loops: Vec<Vec<Drawn>> = outlines.chain(holes).map(drawn).collect();
        let numbers: usize = loops
            .iter()
            .flatten()
            .map(|own| own.element.numbers())
            .sum();
        if numbers > MOST_NUMBERS {
            return Err(TooManyElements);
        }
        let mut ranges = Vec::with_capacity(loops.len());
        let mut count = 0;
        for own in &loops {
            ranges.push(count..count + own.len());
            count += own.len();
        }
        let all: Vec<Drawn> = loops.into_iter().flatten().collect();

        Ok(Self {
            elements: all,
            rules: Vec::new(),
            freedom: numbers,
            loops: ranges,
        })
    }
}
