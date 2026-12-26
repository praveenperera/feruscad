//! The feature graph that a native export starts from. Nothing in it is about Inventor
//!
//! Lengths are millimetres. A graph can only be made through [`Graph::new`], which refuses sketches whose stored
//! places contradict their own constraints

use color_eyre::eyre::{Result, ensure};

/// A number above zero in millimetres
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Length(f64);

impl Length {
    /// Takes a finite length above zero
    pub fn new(mm: f64) -> Result<Self> {
        ensure!(mm.is_finite() && mm > 0.0, "{mm} mm is no length");
        Ok(Self(mm))
    }

    /// The number of millimetres
    pub const fn mm(self) -> f64 {
        self.0
    }
}

/// A named size that dimensions and features refer to
#[derive(Clone, Debug, PartialEq)]
pub struct Parameter {
    /// Name that the user sees
    pub name: String,
    /// Its value
    pub value: Length,
}

/// Place of a parameter in its graph
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParameterId(pub usize);
/// Place of a point in its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointId(pub usize);
/// Place of a line in its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineId(pub usize);
/// Place of a sketch in its graph
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SketchId(pub usize);
/// Place of a feature in its graph
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureId(pub usize);

/// What holds between the parts of a sketch
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Relation {
    /// The point does not move
    Fixed(PointId),
    /// Both points are at the same place
    Coincident(PointId, PointId),
    /// The line runs along x
    Horizontal(LineId),
    /// The line runs along y
    Vertical(LineId),
    /// How far two points are from each other
    Distance(PointId, PointId, ParameterId),
    /// How far the second point is from the first along x
    Across(PointId, PointId, ParameterId),
    /// How far the second point is from the first along y
    Up(PointId, PointId, ParameterId),
}

/// A drawing on a plane that is parallel to xy
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    /// Name that the user sees
    pub name: String,
    /// Height of the plane
    pub z: f64,
    /// Solved places
    pub points: Vec<[f64; 2]>,
    /// Lines between two points
    pub lines: Vec<(PointId, PointId)>,
    /// Constraints and dimensions
    pub relations: Vec<Relation>,
}

/// An edge named by what made it, which stays right when sizes change: the one that an extrusion pulls out of a
/// point of its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SweptEdge {
    /// The extrusion
    pub feature: FeatureId,
    /// The corner in its sketch
    pub corner: PointId,
}

/// One step of the history
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    /// Fills the closed outline of a sketch upwards and makes a new body
    Extrude {
        /// The outline
        sketch: SketchId,
        /// How far
        length: ParameterId,
    },
    /// Drills a round hole down through everything
    Hole {
        /// Where the centre is drawn
        sketch: SketchId,
        /// The centre
        center: PointId,
        /// Its size
        diameter: ParameterId,
    },
    /// Rounds edges with one radius
    Fillet {
        /// Which edges
        edges: Vec<SweptEdge>,
        /// Its size
        radius: ParameterId,
    },
}

/// A step with its name
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    /// Name that the user sees
    pub name: String,
    /// What it does
    pub operation: Operation,
}

/// A part as parameters, sketches and an ordered history
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    parameters: Vec<Parameter>,
    sketches: Vec<Sketch>,
    features: Vec<Feature>,
}

impl Graph {
    /// Checks every sketch against its own constraints
    pub fn new(
        parameters: Vec<Parameter>,
        sketches: Vec<Sketch>,
        features: Vec<Feature>,
    ) -> Result<Self> {
        let graph = Self {
            parameters,
            sketches,
            features,
        };
        for sketch in &graph.sketches {
            for relation in &sketch.relations {
                let off = graph.residual(sketch, *relation);
                ensure!(
                    off.abs() < 1e-9,
                    "{relation:?} of {} is off by {off} mm",
                    sketch.name
                );
            }
        }
        Ok(graph)
    }

    fn residual(&self, sketch: &Sketch, relation: Relation) -> f64 {
        let at = |id: PointId| sketch.points[id.0];
        let apart = |a, b| {
            let ([ax, ay], [bx, by]): ([f64; 2], [f64; 2]) = (at(a), at(b));
            [bx - ax, by - ay]
        };
        let ends = |id: LineId| apart(sketch.lines[id.0].0, sketch.lines[id.0].1);
        let size = |id: ParameterId| self.parameter(id).value.mm();
        match relation {
            Relation::Fixed(_) => 0.0,
            Relation::Coincident(a, b) => apart(a, b)[0].hypot(apart(a, b)[1]),
            Relation::Horizontal(line) => ends(line)[1],
            Relation::Vertical(line) => ends(line)[0],
            Relation::Distance(a, b, by) => apart(a, b)[0].hypot(apart(a, b)[1]) - size(by),
            Relation::Across(a, b, by) => apart(a, b)[0] - size(by),
            Relation::Up(a, b, by) => apart(a, b)[1] - size(by),
        }
    }

    /// All parameters
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    /// All sketches
    pub fn sketches(&self) -> &[Sketch] {
        &self.sketches
    }

    /// The history from first to last
    pub fn features(&self) -> &[Feature] {
        &self.features
    }

    /// One parameter
    pub fn parameter(&self, id: ParameterId) -> &Parameter {
        &self.parameters[id.0]
    }
}

impl Sketch {
    /// How many numbers of the sketch no constraint decides, provided that none repeats another
    pub fn freedom(&self) -> usize {
        let decided: usize = self
            .relations
            .iter()
            .map(|relation| match relation {
                Relation::Fixed(_) | Relation::Coincident(..) => 2,
                _ => 1,
            })
            .sum();
        (2 * self.points.len()).saturating_sub(decided)
    }
}

/// Sizes of the plate that all formats are tried with
#[derive(Clone, Copy, Debug)]
pub struct Plate {
    /// Along x
    pub width: f64,
    /// Along y
    pub depth: f64,
    /// Along z
    pub thickness: f64,
    /// Centre of the hole
    pub hole: [f64; 2],
    /// Size of the hole
    pub diameter: f64,
    /// Radius of the four upright edges
    pub round: f64,
}

impl Default for Plate {
    fn default() -> Self {
        Self {
            width: 60.0,
            depth: 40.0,
            thickness: 12.0,
            hole: [30.0, 20.0],
            diameter: 10.0,
            round: 3.0,
        }
    }
}

impl Plate {
    /// The plate as a feature graph
    pub fn graph(&self) -> Result<Graph> {
        let parameter = |name: &str, mm| {
            Ok(Parameter {
                name: name.into(),
                value: Length::new(mm)?,
            })
        };
        let parameters = [
            ("Width", self.width),
            ("Depth", self.depth),
            ("Thickness", self.thickness),
            ("HoleX", self.hole[0]),
            ("HoleY", self.hole[1]),
            ("HoleDiameter", self.diameter),
            ("FilletRadius", self.round),
        ];
        let parameters = parameters
            .into_iter()
            .map(|(name, mm)| parameter(name, mm))
            .collect::<Result<Vec<_>>>()?;
        let [width, depth, thickness, across, up, diameter, radius] =
            std::array::from_fn(ParameterId);
        let (w, d) = (self.width, self.depth);
        let [a, b, c, e, origin] = std::array::from_fn(PointId);
        let outline = Sketch {
            name: "Sketch1".into(),
            z: 0.0,
            points: vec![[0.0, 0.0], [w, 0.0], [w, d], [0.0, d], [0.0, 0.0]],
            lines: vec![(a, b), (b, c), (c, e), (e, a)],
            relations: vec![
                Relation::Fixed(origin),
                Relation::Coincident(a, origin),
                Relation::Horizontal(LineId(0)),
                Relation::Vertical(LineId(1)),
                Relation::Horizontal(LineId(2)),
                Relation::Vertical(LineId(3)),
                Relation::Distance(a, b, width),
                Relation::Distance(b, c, depth),
            ],
        };
        let [corner, center] = std::array::from_fn(PointId);
        let place = Sketch {
            name: "Sketch2".into(),
            z: self.thickness,
            points: vec![[0.0, 0.0], self.hole],
            lines: vec![],
            relations: vec![
                Relation::Fixed(corner),
                Relation::Across(corner, center, across),
                Relation::Up(corner, center, up),
            ],
        };
        let block = FeatureId(0);
        let features = [
            (
                "Extrusion1",
                Operation::Extrude {
                    sketch: SketchId(0),
                    length: thickness,
                },
            ),
            (
                "Hole1",
                Operation::Hole {
                    sketch: SketchId(1),
                    center,
                    diameter,
                },
            ),
            (
                "Fillet1",
                Operation::Fillet {
                    edges: [a, b, c, e]
                        .map(|corner| SweptEdge {
                            feature: block,
                            corner,
                        })
                        .to_vec(),
                    radius,
                },
            ),
        ];
        let features = features
            .map(|(name, operation)| Feature {
                name: name.into(),
                operation,
            })
            .to_vec();
        Graph::new(parameters, vec![outline, place], features)
    }
}
