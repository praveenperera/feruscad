//! Constraints use zero-based point indices local to one sketch.
use super::{Describe, List, Registry};
use feruscad::{Angle, Fault, FaultCode, Length, Loop, Point2, Result, Sketch, SketchRule};

/// A sketch equation before its point numbers are resolved.
#[derive(Clone, Copy, Debug)]
pub enum Equation {
    /// Pin a point to an absolute position.
    At(i64, Point2),
    /// Keep two points at the same height.
    Horizontal(i64, i64),
    /// Keep two points at the same x coordinate.
    Vertical(i64, i64),
    /// Set the distance between two points.
    Distance(i64, i64, Length),
    /// Give two segments equal length.
    Equal(i64, i64, i64, i64),
    /// Set the counterclockwise angle between two directed segments.
    Angle(i64, i64, i64, i64, Angle),
}

/// A rule supplied to a sketch polygon.
#[derive(Clone, Copy, Debug)]
pub enum SketchConstraint {
    /// A single solver equation.
    One(Equation),
    /// Both coordinates agree
    Coincident(i64, i64),
    /// The third point bisects the first two.
    Symmetric(i64, i64, i64),
}

impl Describe for SketchConstraint {
    fn describe(&self) -> String {
        format!("{self:?}")
    }
}

pub(super) fn register(all: &mut Registry) {
    use Equation::{At, Distance, Equal, Horizontal, Vertical};
    use SketchConstraint::One;
    all.function(
        "pin_at",
        "fix a sketch point at a position",
        ["point", "at"],
        |i: i64, p: Point2| One(At(i, p)),
    )
    .in_order();
    all.function(
        "horizontal",
        "both points have the same y",
        ["a", "b"],
        |a: i64, b: i64| One(Horizontal(a, b)),
    )
    .in_order();
    all.function(
        "vertical",
        "both points have the same x",
        ["a", "b"],
        |a: i64, b: i64| One(Vertical(a, b)),
    )
    .in_order();
    all.function(
        "coincident",
        "both sketch points have the same position",
        ["a", "b"],
        SketchConstraint::Coincident,
    )
    .in_order();
    all.function(
        "sketch_distance",
        "distance between two points",
        ["a", "b", "length"],
        |a: i64, b: i64, l: Length| One(Distance(a, b, l)),
    )
    .in_order();
    all.function(
        "equal_length",
        "segments ab and cd have equal length",
        ["a", "b", "c", "d"],
        |a: i64, b: i64, c: i64, d: i64| One(Equal(a, b, c, d)),
    )
    .in_order();
    all.function(
        "sketch_angle",
        "counterclockwise angle from ab to cd",
        ["a", "b", "c", "d", "angle"],
        |a: i64, b: i64, c: i64, d: i64, t: Angle| One(Equation::Angle(a, b, c, d, t)),
    )
    .in_order();
    all.function(
        "parallel",
        "ab and cd point in the same direction",
        ["a", "b", "c", "d"],
        |a: i64, b: i64, c: i64, d: i64| One(Equation::Angle(a, b, c, d, Angle::degrees(0.))),
    )
    .in_order();
    all.function(
        "perpendicular",
        "cd points a quarter turn counterclockwise from ab",
        ["a", "b", "c", "d"],
        |a: i64, b: i64, c: i64, d: i64| One(Equation::Angle(a, b, c, d, Angle::degrees(90.))),
    )
    .in_order();
    all.function(
        "tangent",
        "from the contact point follow the counterclockwise tangent to the radius",
        ["center", "contact", "to"],
        |a: i64, b: i64, c: i64| One(Equation::Angle(a, b, b, c, Angle::degrees(90.))),
    )
    .in_order();
    all.function(
        "symmetric",
        "the third point is halfway between the first two",
        ["a", "b", "center"],
        SketchConstraint::Symmetric,
    )
    .in_order();
    all.function(
        "sketch_polygon",
        "solve the rules on points near the guesses and connect the outline indices counterclockwise",
        ["near", "rules", "outline"],
        polygon,
    );
}

fn polygon(near: List<Point2>, rules: List<SketchConstraint>, outline: List<i64>) -> Result<Loop> {
    let mut sketch = Sketch::new();
    let pins: Vec<_> = near.0.into_iter().map(|p| sketch.pin(p)).collect();
    let pin = |i: i64| {
        usize::try_from(i)
            .ok()
            .and_then(|i| pins.get(i))
            .copied()
            .ok_or_else(|| {
                Fault::new(
                    FaultCode::WrongSketch,
                    "point",
                    format!("no point {i} in this sketch"),
                )
            })
    };
    for rule in rules.0 {
        let eq = match rule {
            SketchConstraint::One(eq) => eq,
            SketchConstraint::Coincident(a, b) => {
                let (a, b) = (pin(a)?, pin(b)?);
                sketch.require(SketchRule::Horizontal(a, b));
                sketch.require(SketchRule::Vertical(a, b));
                continue;
            }
            SketchConstraint::Symmetric(a, b, c) => {
                // the kernel compiles this SDK and replay pair into one linear midpoint
                let (a, b, c) = (pin(a)?, pin(b)?, pin(c)?);
                sketch.require(SketchRule::EqualLength([c, a], [c, b]));
                sketch.require(SketchRule::Angle([c, a], [c, b], Angle::degrees(180.)));
                continue;
            }
        };
        sketch.require(match eq {
            Equation::At(a, p) => SketchRule::At(pin(a)?, p),
            Equation::Horizontal(a, b) => SketchRule::Horizontal(pin(a)?, pin(b)?),
            Equation::Vertical(a, b) => SketchRule::Vertical(pin(a)?, pin(b)?),
            Equation::Distance(a, b, l) => SketchRule::Distance(pin(a)?, pin(b)?, l),
            Equation::Equal(a, b, c, d) => {
                SketchRule::EqualLength([pin(a)?, pin(b)?], [pin(c)?, pin(d)?])
            }
            Equation::Angle(a, b, c, d, t) => {
                SketchRule::Angle([pin(a)?, pin(b)?], [pin(c)?, pin(d)?], t)
            }
        });
    }
    let solved = sketch.solve()?;
    let points = outline
        .0
        .into_iter()
        .map(|i| solved.place(pin(i)?))
        .collect::<Result<Vec<_>>>()?;
    Loop::polygon(&points)
}
