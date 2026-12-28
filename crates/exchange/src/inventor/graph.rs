//! The native design records for one part, in history order
use super::parameters::{ParameterId, Parameters};
/// Place of a point in its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PointId(pub usize);
/// Place of a line in its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LineId(pub usize);
/// Place of a circle in its sketch
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CircleId(pub usize);
/// Place of a sketch in its graph
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SketchId(pub usize);
/// Place of a feature in its graph
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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
    /// Both points have the same y
    Level(PointId, PointId),
    /// Both points have the same x
    Plumb(PointId, PointId),
    /// How far two points are from each other
    Distance(PointId, PointId, ParameterId),
    /// How far the second point is from the first along x
    Across(PointId, PointId, ParameterId),
    /// How far the second point is from the first along y
    Up(PointId, PointId, ParameterId),
    /// The point lies on the endless line
    On(PointId, LineId),
    /// Both lines have the same length
    Equal(LineId, LineId),
    /// How far the first line has to turn counter-clockwise to run like the second
    Angle(LineId, LineId, ParameterId),
}

/// A circle, whose size always comes from a parameter
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Circle {
    /// Its middle
    pub center: PointId,
    /// From the middle to the line
    pub radius: ParameterId,
}

/// A drawing on a plane across z, with x and y of the part
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch {
    /// Name that the user sees
    pub name: String,
    /// What it lies on
    pub z: f64,
    /// Solved coordinates in millimetres
    pub points: Vec<[f64; 2]>,
    /// Lines between two points
    pub lines: Vec<(PointId, PointId)>,
    /// Circles around points
    pub circles: Vec<Circle>,
    /// Constraints and dimensions
    pub relations: Vec<Relation>,
}

impl Sketch {
    /// Number of a point that survives edits. Points come before lines, and lines before circles
    pub const fn point_name(&self, point: PointId) -> u32 {
        point.0 as u32 + 1
    }

    /// Number of a line that survives edits
    pub const fn line_name(&self, line: LineId) -> u32 {
        (self.points.len() + line.0) as u32 + 1
    }

    /// Number of a circle that survives edits
    pub const fn circle_name(&self, circle: CircleId) -> u32 {
        (self.points.len() + self.lines.len() + circle.0) as u32 + 1
    }
}
/// An upright edge identified by its extrusion and its two sides
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SweptEdge {
    /// The extrusion
    pub feature: FeatureId,
    /// The corner in its sketch
    pub corner: PointId,
    /// Outgoing and incoming sides at this corner
    pub lines: [LineId; 2],
}

/// A polygon side retains its source index when the wire runs backwards
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub index: usize,
    pub line: LineId,
}

/// A closed curve of a sketch
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ring {
    /// Lines that follow each other counter-clockwise
    Lines(Vec<Side>),
    /// A whole circle
    Circle(CircleId),
}

/// The part of a sketch that an extrusion fills
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// What bounds it from outside
    pub outer: Ring,
    /// What is left out of it
    pub inner: Vec<Ring>,
}

impl Region {
    /// Its curves, the outer one first
    pub fn rings(&self) -> impl Iterator<Item = &Ring> {
        [&self.outer].into_iter().chain(&self.inner)
    }
}

/// Which way an extrusion goes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Travel {
    /// Along z
    Up,
    /// Against z
    Down,
}

/// How far a cut goes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// This far from its sketch
    Length(ParameterId),
    /// Out of the other side, however thick the part is
    Through,
}

/// What an extrusion does with the solid that is there. Only a cut can go through everything
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// It is the first solid, and this long
    New(ParameterId),
    /// It adds to the solid, and ends this far from its sketch
    Join(ParameterId),
    /// It takes away from the solid
    Cut(Reach),
}

impl Body {
    /// Its length, if it has one of its own
    pub const fn length(self) -> Option<ParameterId> {
        match self {
            Self::New(length) | Self::Join(length) | Self::Cut(Reach::Length(length)) => {
                Some(length)
            }
            Self::Cut(Reach::Through) => None,
        }
    }
}

/// One step of the history
#[derive(Clone, Debug, PartialEq)]
pub enum Operation {
    /// Pushes a region of a sketch along z
    Extrude {
        /// The sketch
        sketch: SketchId,
        /// The part of it
        region: Region,
        /// Which way
        travel: Travel,
        /// What becomes of it, and how far it goes
        body: Body,
    },
    /// Drills a round hole up through everything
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
    /// Takes edges off with a flat that is as far from the edge on both sides
    Chamfer {
        /// Which edges
        edges: Vec<SweptEdge>,
        /// How far
        size: ParameterId,
    },
}

impl Operation {
    /// The sketch that it consumes
    pub const fn sketch(&self) -> Option<SketchId> {
        match self {
            Self::Extrude { sketch, .. } | Self::Hole { sketch, .. } => Some(*sketch),
            Self::Fillet { .. } | Self::Chamfer { .. } => None,
        }
    }

    /// The edges that it changes
    pub fn edges(&self) -> &[SweptEdge] {
        match self {
            Self::Fillet { edges, .. } | Self::Chamfer { edges, .. } => edges,
            Self::Extrude { .. } | Self::Hole { .. } => &[],
        }
    }
}
/// A step with its name
#[derive(Clone, Debug, PartialEq)]
pub struct Feature {
    /// Name that the user sees
    pub name: String,
    /// What it does
    pub operation: Operation,
}

#[derive(Default)]
pub struct Graph {
    /// Steps already included in the initial fixed solid
    pub fixed_steps: usize,
    pub sizes: Parameters,
    /// Source parameter names reserved even when unused in the exported suffix
    pub reserved: Vec<String>,
    pub sketches: Vec<Sketch>,
    pub features: Vec<Feature>,
}
impl Graph {
    pub fn has_base(&self) -> bool {
        self.fixed_steps > 0
    }
    pub fn parameters(&self) -> &Parameters {
        &self.sizes
    }
    pub fn features(&self) -> &[Feature] {
        &self.features
    }
    pub fn sketches(&self) -> &[Sketch] {
        &self.sketches
    }
    pub fn level(&self, id: SketchId) -> f64 {
        self.sketches[id.0].z
    }
    pub fn mm(&self, id: ParameterId) -> f64 {
        self.sizes.values()[id.0].value
    }
    pub fn outlines(&self, id: SketchId, line: LineId) -> bool {
        self.features.iter().any(|feature| {
            let Operation::Extrude { sketch, region, .. } = &feature.operation else {
                return false;
            };
            *sketch == id
                && region.rings().any(|ring| match ring {
                    Ring::Circle(_) => false,
                    Ring::Lines(lines) => lines.iter().any(|side| side.line == line),
                })
        })
    }
}
