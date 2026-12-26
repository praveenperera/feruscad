//! A small parametric model with what a feature-tree writer needs from its source
//!
//! Faces and edges are named by the features and curves that make them. This is what a native tree stores as well, so no
//! geometry kernel is needed to select the edges of a fillet

use eyre::{Result, bail, ensure};

/// A length or a coordinate in millimetres
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Millimetres(f64);

impl Millimetres {
    /// A finite value
    pub fn new(value: f64) -> Result<Self> {
        ensure!(value.is_finite(), "{value} is not a length");
        Ok(Self(value))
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurveId(pub usize);

/// A curve of a sketch
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    /// A straight line
    Line(PointId, PointId),
    /// A full circle, by its centre and a point on it
    Circle {
        /// The centre
        centre: PointId,
        /// The point where the circle starts and ends
        start: PointId,
    },
}

/// A geometric relation of a sketch
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// The line runs along x
    Horizontal(CurveId),
    /// The line runs along y
    Vertical(CurveId),
    /// The point lies on the origin of the part
    AtOrigin(PointId),
}

/// One end of a distance
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// The origin of the part
    Origin,
    /// A point of the sketch
    Point(PointId),
}

/// The direction in which a distance is measured
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    /// From point to point, which must differ in x only
    LineX,
    /// From point to point, which must differ in y only
    LineY,
    /// The difference in x
    X,
    /// The difference in y
    Y,
}

/// What a driving dimension measures
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// A distance between two points
    Distance(Anchor, PointId, Along),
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

impl Sketch {
    /// A rectangle with one corner on the origin, with four line relations and two dimensions
    pub fn rectangle(width: Millimetres, height: Millimetres) -> Self {
        let zero = Millimetres(0.0);
        let [a, b, c, d] = [0, 1, 2, 3].map(PointId);
        let distance = |to, along, value| Dimension {
            measure: Measure::Distance(Anchor::Point(a), to, along),
            value,
        };
        Self {
            points: vec![[zero, zero], [width, zero], [width, height], [zero, height]],
            curves: vec![
                Curve::Line(a, b),
                Curve::Line(b, c),
                Curve::Line(c, d),
                Curve::Line(d, a),
            ],
            relations: vec![
                Relation::Horizontal(CurveId(0)),
                Relation::Vertical(CurveId(1)),
                Relation::Horizontal(CurveId(2)),
                Relation::Vertical(CurveId(3)),
                Relation::AtOrigin(a),
            ],
            dimensions: vec![
                distance(b, Along::LineX, width),
                distance(d, Along::LineY, height),
            ],
        }
    }

    /// A circle with a diameter and the distances of its centre from the origin
    pub fn circle(centre: [Millimetres; 2], diameter: Millimetres) -> Self {
        let start = [Millimetres(centre[0].0 + diameter.0 / 2.0), centre[1]];
        let distance = |along, value| {
            let measure = Measure::Distance(Anchor::Origin, PointId(0), along);
            Dimension { measure, value }
        };
        Self {
            points: vec![centre, start],
            curves: vec![Curve::Circle {
                centre: PointId(0),
                start: PointId(1),
            }],
            relations: Vec::new(),
            dimensions: vec![
                Dimension {
                    measure: Measure::Diameter(CurveId(0)),
                    value: diameter,
                },
                distance(Along::X, centre[0]),
                distance(Along::Y, centre[1]),
            ],
        }
    }

    /// The position of `point`
    pub fn at(&self, point: PointId) -> Result<[Millimetres; 2]> {
        match self.points.get(point.0) {
            Some(at) => Ok(*at),
            None => bail!("the sketch has no point {}", point.0),
        }
    }
}

/// An upright edge of the boss, between the sides that two curves of its sketch make
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UprightEdge(pub CurveId, pub CurveId);

/// Rounded edges with one radius
#[derive(Debug, Clone, PartialEq)]
pub struct Fillet {
    /// The radius
    pub radius: Millimetres,
    /// The edges
    pub edges: Vec<UprightEdge>,
}

/// A plate: a boss, then a hole through all of it, then a fillet
///
/// The type fixes the order of the features, because the writer supports no other
#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    /// The profile of the boss
    pub profile: Sketch,
    /// The height of the boss
    pub depth: Millimetres,
    /// The profile of the hole
    pub hole: Sketch,
    /// The fillet, if any
    pub fillet: Option<Fillet>,
}

impl Plate {
    /// A rectangular plate with one corner on the origin and one round hole
    pub fn new(
        size: [Millimetres; 3],
        hole: [Millimetres; 2],
        diameter: Millimetres,
        fillet: Option<Fillet>,
    ) -> Self {
        let [width, height, depth] = size;
        Self {
            profile: Sketch::rectangle(width, height),
            depth,
            hole: Sketch::circle(hole, diameter),
            fillet,
        }
    }

    /// The shared benchmark: 60 by 40 by 12 mm, a 10 mm hole in the middle and a 3 mm fillet on the upright edges
    pub fn benchmark() -> Self {
        let edges =
            [(0, 1), (1, 2), (2, 3), (3, 0)].map(|(a, b)| UprightEdge(CurveId(a), CurveId(b)));
        let fillet = Fillet {
            radius: Millimetres(3.0),
            edges: edges.to_vec(),
        };
        let size = [60.0, 40.0, 12.0].map(Millimetres);
        Self::new(
            size,
            [30.0, 20.0].map(Millimetres),
            Millimetres(10.0),
            Some(fillet),
        )
    }

    /// A plate with other sizes everywhere and two rounded edges, to show that the sizes are not fixed
    pub fn second() -> Self {
        let edges = [(0, 1), (2, 3)].map(|(a, b)| UprightEdge(CurveId(a), CurveId(b)));
        let fillet = Fillet {
            radius: Millimetres(2.0),
            edges: edges.to_vec(),
        };
        let size = [80.0, 25.0, 7.0].map(Millimetres);
        Self::new(
            size,
            [15.0, 10.0].map(Millimetres),
            Millimetres(6.0),
            Some(fillet),
        )
    }
}
