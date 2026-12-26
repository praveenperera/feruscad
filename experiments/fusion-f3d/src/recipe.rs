//! What a native file needs to know about a part: sketches with rules, named sizes and a timeline
//!
//! Ids are only made by the lists that hold what they name, and a curve or rule is added to the
//! sketch that made its points, so a recipe cannot name something that is missing

use color_eyre::eyre::{Result, bail};

/// A size in mm above 0 and finite
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Size(f64);

impl Size {
    /// Fails for 0, a negative number or one that is not finite
    pub fn new(mm: f64) -> Result<Self> {
        if !(mm.is_finite() && mm > 0.0) {
            bail!("{mm} is no size");
        }
        Ok(Self(mm))
    }

    /// The number of mm
    pub fn mm(self) -> f64 {
        self.0
    }
}

/// A size that a person changes by its name
#[derive(Clone, Debug)]
pub struct NamedSize {
    /// The name that the parameter list shows
    pub name: &'static str,
    /// The size now
    pub size: Size,
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub struct $name(usize);

        impl $name {
            /// Its place in the list that holds it
            pub fn index(self) -> usize {
                self.0
            }
        }
    )*};
}

ids! {
    /// A [`NamedSize`] of a [`Recipe`]
    SizeId,
    /// A point of a [`Sketch`]
    PointId,
    /// A [`Curve`] of a [`Sketch`]
    CurveId,
    /// A [`Sketch`] of a [`Recipe`]
    SketchId,
    /// An extrusion of a [`Recipe`]
    ExtrudeId,
}

/// A curve between points of the same sketch
#[derive(Clone, Copy, Debug)]
pub enum Curve {
    /// A straight line
    Line {
        /// Where it starts
        start: PointId,
        /// Where it ends
        end: PointId,
    },
    /// Counterclockwise from its start to its end
    Arc {
        /// The middle of its circle
        center: PointId,
        /// Where it starts
        start: PointId,
        /// Where it ends
        end: PointId,
    },
    /// A whole circle
    Circle {
        /// Its middle
        center: PointId,
        /// Its radius in mm now
        radius: Size,
    },
}

/// Something that a rule holds in place
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// The origin of the sketch
    Origin,
    /// A point
    Point(PointId),
    /// A curve
    Curve(CurveId),
}

/// How a distance is measured
#[derive(Clone, Copy, Debug)]
pub enum Along {
    /// The shortest way
    Shortest,
    /// Along x
    X,
    /// Along y
    Y,
}

/// Something that stays true when a size changes
#[derive(Clone, Copy, Debug)]
pub enum Rule {
    /// Two points in one place, or a point on a line
    Coincident(Part, Part),
    /// A line along x
    Horizontal(CurveId),
    /// A line along y
    Vertical(CurveId),
    /// A line that runs smoothly into an arc
    Tangent {
        /// The line
        line: CurveId,
        /// The arc
        arc: CurveId,
        /// The point where they meet
        at: PointId,
    },
    /// Two arcs with one radius
    SameRadius(CurveId, CurveId),
    /// A driving distance
    Distance(Part, Part, Along, SizeId),
    /// The driving radius of an arc
    Radius(CurveId, SizeId),
    /// The driving diameter of a circle
    Diameter(CurveId, SizeId),
}

/// Points, curves and rules on the XY plane
#[derive(Clone, Debug, Default)]
pub struct Sketch {
    points: Vec<[f64; 2]>,
    curves: Vec<Curve>,
    rules: Vec<Rule>,
}

impl Sketch {
    /// Adds a point at its place now
    pub fn point(&mut self, x: f64, y: f64) -> PointId {
        self.points.push([x, y]);
        PointId(self.points.len() - 1)
    }

    /// Adds a curve
    pub fn curve(&mut self, curve: Curve) -> CurveId {
        self.curves.push(curve);
        CurveId(self.curves.len() - 1)
    }

    /// Adds rules
    pub fn rules(&mut self, rules: impl IntoIterator<Item = Rule>) {
        self.rules.extend(rules);
    }

    /// Where all points are now
    pub fn points(&self) -> impl Iterator<Item = (PointId, [f64; 2])> {
        self.points
            .iter()
            .enumerate()
            .map(|(i, &p)| (PointId(i), p))
    }

    /// Where a point is now
    pub fn place(&self, point: PointId) -> [f64; 2] {
        self.points[point.0]
    }

    /// All curves
    pub fn curves(&self) -> impl Iterator<Item = (CurveId, Curve)> {
        self.curves
            .iter()
            .enumerate()
            .map(|(i, &c)| (CurveId(i), c))
    }

    /// All rules
    pub fn all_rules(&self) -> &[Rule] {
        &self.rules
    }
}

/// What an extrusion does with the solid before it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Makes the first solid
    NewBody,
    /// Takes its shape away
    Cut,
}

/// One entry of the timeline
#[derive(Clone, Copy, Debug)]
pub enum Step {
    /// Draws a sketch
    Sketch(SketchId),
    /// Extrudes the filled region of a sketch upward
    Extrude {
        /// Its own id
        id: ExtrudeId,
        /// What is extruded
        sketch: SketchId,
        /// How far
        height: SizeId,
        /// What happens to the solid before
        outcome: Outcome,
    },
    /// Drills upward through everything
    Hole {
        /// The sketch with the point
        sketch: SketchId,
        /// The middle of the hole
        center: PointId,
        /// How wide
        diameter: SizeId,
    },
    /// Rounds the edges that an extrusion made from corners of its sketch
    Fillet {
        /// The extrusion
        extrude: ExtrudeId,
        /// The sketch of the extrusion
        sketch: SketchId,
        /// The corners whose edges are rounded
        corners: [PointId; 4],
        /// The radius
        radius: SizeId,
    },
}

/// Where the timeline marker is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    /// After the last step
    End,
    /// Before the step with this number, so that it and all later ones are rolled back
    Before(usize),
}

/// Named sizes, sketches and the steps that use them
#[derive(Clone, Debug)]
pub struct Recipe {
    sizes: Vec<NamedSize>,
    sketches: Vec<Sketch>,
    extrudes: usize,
    steps: Vec<Step>,
    marker: Marker,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            sizes: Vec::new(),
            sketches: Vec::new(),
            extrudes: 0,
            steps: Vec::new(),
            marker: Marker::End,
        }
    }
}

impl Recipe {
    /// Adds a named size
    pub fn size(&mut self, name: &'static str, size: Size) -> SizeId {
        self.sizes.push(NamedSize { name, size });
        SizeId(self.sizes.len() - 1)
    }

    /// Adds a sketch as the next step
    pub fn sketch(&mut self, sketch: Sketch) -> SketchId {
        let id = SketchId(self.sketches.len());
        self.sketches.push(sketch);
        self.steps.push(Step::Sketch(id));
        id
    }

    /// Adds an extrusion as the next step
    pub fn extrude(&mut self, sketch: SketchId, height: SizeId, outcome: Outcome) -> ExtrudeId {
        let id = ExtrudeId(self.extrudes);
        self.extrudes += 1;
        self.steps.push(Step::Extrude {
            id,
            sketch,
            height,
            outcome,
        });
        id
    }

    /// Adds a hole as the next step
    pub fn hole(&mut self, sketch: SketchId, center: PointId, diameter: SizeId) {
        self.steps.push(Step::Hole {
            sketch,
            center,
            diameter,
        });
    }

    /// Adds a fillet as the next step
    pub fn fillet(
        &mut self,
        extrude: ExtrudeId,
        sketch: SketchId,
        corners: [PointId; 4],
        radius: SizeId,
    ) {
        self.steps.push(Step::Fillet {
            extrude,
            sketch,
            corners,
            radius,
        });
    }

    /// Rolls back every step that is added from now on
    pub fn roll_back_the_rest(&mut self) {
        self.marker = Marker::Before(self.steps.len());
    }

    /// All sizes
    pub fn sizes(&self) -> impl Iterator<Item = (SizeId, &NamedSize)> {
        self.sizes.iter().enumerate().map(|(i, s)| (SizeId(i), s))
    }

    /// The size with an id
    pub fn size_of(&self, id: SizeId) -> Size {
        self.sizes[id.0].size
    }

    /// The sketch with an id
    pub fn sketch_of(&self, id: SketchId) -> &Sketch {
        &self.sketches[id.0]
    }

    /// The timeline
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Where the timeline marker is
    pub fn marker(&self) -> Marker {
        match self.marker {
            Marker::Before(step) if step < self.steps.len() => self.marker,
            Marker::Before(_) | Marker::End => Marker::End,
        }
    }
}
