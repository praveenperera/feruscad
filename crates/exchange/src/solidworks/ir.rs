//! Constrained sketches, as the feature tree stores them
//!
//! Faces and edges are named by the features and curves that make them, so no geometry kernel is needed to select the
//! edges of a fillet

use eyre::{Result, bail};

use super::graph::{Outline, Shape};

/// A checked length in millimetres
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Millimetres(f64);

impl Millimetres {
    pub(crate) const ZERO: Self = Self(0.0);

    pub(crate) fn new(value: f64) -> Self {
        Self(value)
    }

    /// The value in metres, the unit of the file
    pub fn metres(self) -> f64 {
        self.0 / 1000.0
    }

    /// The value in millimetres
    pub fn value(self) -> f64 {
        self.0
    }
}

/// A point by its place in the sketch
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointId(pub usize);

/// A curve by its place in the sketch
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CurveId(pub usize);

/// A curve of a sketch
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Curve {
    /// A straight line
    Line(PointId, PointId),
    /// A full circle, by its centre and a point on it
    Circle {
        /// The centre
        centre: PointId,
        /// The point where the circle starts and ends
        start: PointId,
        /// Half of its diameter
        radius: Millimetres,
    },
}

/// A geometric relation of a sketch
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// The line runs along x
    Horizontal(CurveId),
    /// The line runs along y
    Vertical(CurveId),
    /// The lines run in the same direction
    Parallel(CurveId, CurveId),
    /// The lines meet at a right angle
    Perpendicular(CurveId, CurveId),
    /// The lines are equally long
    Equal(CurveId, CurveId),
    /// The point lies on the origin of the part
    AtOrigin(PointId),
}

/// The direction in which a distance is measured
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    /// The difference in x
    X,
    /// The difference in y
    Y,
}

/// What a driving dimension measures
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// A distance between two points
    Distance(PointId, PointId),
    /// The offset between two points along one axis
    Offset(PointId, PointId, Along),
    /// The diameter of a circle
    Diameter(CurveId),
}

/// A driving dimension
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dimension {
    /// What it measures
    pub measure: Measure,
    /// Its value
    pub value: Millimetres,
}

/// Where a full circle starts, on a circle of radius 1: 17 degrees from x
///
/// Real sketches have it there. A point straight beside the centre would share a coordinate with it, and a reader that
/// goes by coordinates could then take it for the end of a dimension
const SEAM: [f64; 2] = [0.956_304_755_963_035_4, 0.292_371_704_722_736_77];

/// A constrained sketch on the front plane, with its solved positions
#[derive(Debug, Clone, PartialEq)]
pub struct Sketch {
    /// The solved points
    pub points: Vec<[Millimetres; 2]>,
    /// The curves, in the order in which they close the profile
    pub curves: Vec<Curve>,
    /// The relations
    pub relations: Vec<Relation>,
    /// The driving dimensions
    pub dimensions: Vec<Dimension>,
}

impl Relation {
    /// The curves that it holds
    pub fn curves(self) -> [Option<CurveId>; 2] {
        match self {
            Self::Horizontal(curve) | Self::Vertical(curve) => [Some(curve), None],
            Self::Parallel(a, b) | Self::Perpendicular(a, b) | Self::Equal(a, b) => {
                [Some(a), Some(b)]
            }
            Self::AtOrigin(_) => [None; 2],
        }
    }
}

impl Sketch {
    /// The profile of the boss, with its first corner on the origin
    pub fn outline(outline: &Outline<Millimetres>) -> Self {
        let zero = Millimetres::ZERO;
        let distance = |from, to, value| Dimension {
            measure: Measure::Distance(PointId(from), PointId(to)),
            value,
        };
        let (points, dimensions) = match *outline {
            Outline::Rectangle { width, height } => (
                vec![[zero, zero], [width, zero], [width, height], [zero, height]],
                vec![distance(0, 1, width), distance(1, 2, height)],
            ),
        };
        let mut sketch = Self::polygon(points);
        sketch.relations.push(Relation::AtOrigin(PointId(0)));
        sketch.dimensions = dimensions;
        sketch
    }

    /// The profile of a cut
    ///
    /// Its offsets start at a sketch point that lies on the origin, so both ends of each dimension are in the sketch
    pub fn cut(shape: &Shape<Millimetres>) -> Self {
        let distance = |from, to, value| Dimension {
            measure: Measure::Distance(PointId(from), PointId(to)),
            value,
        };
        let square = |[x, y]: [Millimetres; 2], sides: [Millimetres; 2]| {
            let (right, top) = (Millimetres(x.0 + sides[0].0), Millimetres(y.0 + sides[1].0));
            Self::polygon(vec![[x, y], [right, y], [right, top], [x, top]])
        };
        let (mut sketch, corner) = match shape {
            Shape::Circle { diameter, centre } => {
                let radius = diameter.0 / 2.0;
                let start = [0, 1].map(|axis| Millimetres(centre[axis].0 + radius * SEAM[axis]));
                let sketch = Self {
                    points: vec![*centre, start],
                    curves: vec![Curve::Circle {
                        centre: PointId(0),
                        start: PointId(1),
                        radius: Millimetres(radius),
                    }],
                    relations: Vec::new(),
                    dimensions: vec![Dimension {
                        measure: Measure::Diameter(CurveId(0)),
                        value: *diameter,
                    }],
                };
                (sketch, centre)
            }
            Shape::Rectangle { sides, corner } => {
                let mut sketch = square(*corner, *sides);
                sketch.dimensions = vec![distance(0, 1, sides[0]), distance(1, 2, sides[1])];
                (sketch, corner)
            }
            Shape::Square { side, corner } => {
                let mut sketch = square(*corner, [*side; 2]);
                // one side fixes the direction and the length of all four
                let [bottom, right, top, left] = [0, 1, 2, 3].map(CurveId);
                sketch.relations = vec![
                    Relation::Horizontal(bottom),
                    Relation::Perpendicular(bottom, right),
                    Relation::Parallel(bottom, top),
                    Relation::Parallel(right, left),
                    Relation::Equal(bottom, right),
                ];
                sketch.dimensions = vec![distance(0, 1, *side)];
                (sketch, corner)
            }
        };
        let origin = PointId(sketch.points.len());
        sketch.points.push([Millimetres::ZERO; 2]);
        sketch.relations.push(Relation::AtOrigin(origin));
        for (along, value) in [Along::X, Along::Y].into_iter().zip(corner) {
            sketch.dimensions.push(Dimension {
                measure: Measure::Offset(origin, PointId(0), along),
                value: *value,
            });
        }
        sketch
    }

    /// Lines around corners, each along the axis that it runs on
    fn polygon(points: Vec<[Millimetres; 2]>) -> Self {
        let count = points.len();
        let next = |at: usize| (at + 1) % count;
        let curves = (0..count).map(|at| Curve::Line(PointId(at), PointId(next(at))));
        let relations = (0..count).map(|at| {
            if points[at][1] == points[next(at)][1] {
                Relation::Horizontal(CurveId(at))
            } else {
                Relation::Vertical(CurveId(at))
            }
        });
        Self {
            curves: curves.collect(),
            relations: relations.collect(),
            dimensions: Vec::new(),
            points,
        }
    }

    /// The start of each line, in millimetres
    pub fn corners(&self) -> Vec<[f64; 2]> {
        let curves = self.curves.iter();
        let starts = curves.filter_map(|curve| match curve {
            Curve::Line(from, _) => Some(self.points[from.0].map(Millimetres::value)),
            Curve::Circle { .. } => None,
        });
        starts.collect()
    }

    /// The position of `point`
    pub fn at(&self, point: PointId) -> Result<[Millimetres; 2]> {
        match self.points.get(point.0) {
            Some(at) => Ok(*at),
            None => bail!("the sketch has no point {}", point.0),
        }
    }
}

/// How far two points are apart, with the same last bit on every system, unlike `hypot`
pub fn distance(from: [f64; 2], to: [f64; 2]) -> f64 {
    let [x, y] = [to[0] - from[0], to[1] - from[1]];
    (x * x + y * y).sqrt()
}
