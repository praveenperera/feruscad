//! What a native file needs to know about a part: sketches with rules, named sizes with formulas,
//! and a timeline
//!
//! Ids are only made by the lists that hold what they name, and a curve or rule is added to the
//! sketch that made its points, so a recipe cannot name something that is missing. A sketch is only
//! added when its rules leave nothing open, and a step with sizes that fit it. An edit checks all of
//! them again

use std::collections::BTreeSet;

use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::Origin;

use super::formula::{Formula, Kind, NameError, ParameterName};
use super::solve::solved;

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

/// A size that a person changes by its name, or that follows others
#[derive(Clone, Debug, PartialEq)]
pub struct NamedSize {
    name: ParameterName,
    value: f64,
    kind: Kind,
    formula: Formula,
    origin: Origin,
}

impl NamedSize {
    /// The name that the parameter list shows
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// The value now, in mm or degrees
    pub fn value(&self) -> f64 {
        self.value
    }

    /// What it counts
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Where its value comes from
    pub fn formula(&self) -> &Formula {
        &self.formula
    }

    /// Where the knowledge about it comes from
    pub fn origin(&self) -> Origin {
        self.origin
    }
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    /// A body of a [`Recipe`], which one extrusion made
    BodyId,
}

/// A curve between points of the same sketch
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// A straight line
    Line {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The origin of the sketch
    Origin,
    /// A point
    Point(PointId),
    /// A curve
    Curve(CurveId),
}

/// How a distance is measured
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    /// The shortest way
    Shortest,
    /// Along x
    X,
    /// Along y
    Y,
}

/// Something that stays true when a size changes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Two points in one place, or a point on a line
    Coincident(Part, Part),
    /// A line along x
    Horizontal(CurveId),
    /// A line along y
    Vertical(CurveId),
    /// Two points as high as each other
    Level(Part, Part),
    /// Two points of which one is straight above the other
    Plumb(Part, Part),
    /// Two lines with one direction
    Parallel(CurveId, CurveId),
    /// Two lines at a right angle
    Perpendicular(CurveId, CurveId),
    /// Two lines with one length
    SameLength(CurveId, CurveId),
    /// A driving distance
    Distance(Part, Part, Along, SizeId),
    /// The driving radius of an arc or circle
    Radius(CurveId, SizeId),
    /// The driving angle from the direction of one line to that of another, counterclockwise and
    /// below half a turn. A line points from its start to its end
    Angle(CurveId, CurveId, SizeId),
}

impl Rule {
    /// The size that drives the rule
    pub fn size(&self) -> Option<SizeId> {
        match *self {
            Self::Distance(_, _, _, size) | Self::Radius(_, size) | Self::Angle(_, _, size) => {
                Some(size)
            }
            Self::Coincident(..)
            | Self::Horizontal(_)
            | Self::Vertical(_)
            | Self::Level(..)
            | Self::Plumb(..)
            | Self::Parallel(..)
            | Self::Perpendicular(..)
            | Self::SameLength(..) => None,
        }
    }
}

/// Points, curves and rules on the XY plane
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch {
    points: Vec<[f64; 2]>,
    curves: Vec<Curve>,
    /// The curves that only rules use
    guides: BTreeSet<CurveId>,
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

    /// Adds a curve that helps to place others and is no part of a region
    pub fn guide(&mut self, curve: Curve) -> CurveId {
        let id = self.curve(curve);
        self.guides.insert(id);
        id
    }

    /// Whether a curve only helps to place others
    pub fn is_guide(&self, curve: CurveId) -> bool {
        self.guides.contains(&curve)
    }

    /// Adds the lines from each point to the next, and from the last to the first
    pub fn polygon<const N: usize>(&mut self, corners: [PointId; N]) -> [CurveId; N] {
        std::array::from_fn(|i| {
            self.curve(Curve::Line {
                start: corners[i],
                end: corners[(i + 1) % N],
            })
        })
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

    /// The same curves and rules with the points and circles in other places
    pub fn moved(
        &self,
        place: impl Fn(PointId) -> Result<[f64; 2]>,
        radius: impl Fn(CurveId) -> Result<Size>,
    ) -> Result<Self> {
        let points = (0..self.points.len()).map(|i| place(PointId(i)));
        let curves = self.curves().map(|(id, curve)| {
            Ok(match curve {
                Curve::Circle { center, .. } => Curve::Circle {
                    center,
                    radius: radius(id)?,
                },
                Curve::Line { .. } => curve,
            })
        });
        Ok(Self {
            points: points.collect::<Result<_>>()?,
            curves: curves.collect::<Result<_>>()?,
            guides: self.guides.clone(),
            rules: self.rules.clone(),
        })
    }

    /// The curve with an id
    pub fn curve_of(&self, id: CurveId) -> Curve {
        self.curves[id.0]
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

    /// The point before a corner between two lines, the corner, and the point after it
    pub fn corner(&self, corner: PointId) -> Result<[[f64; 2]; 3]> {
        let mut around = [None; 2];
        for (_, curve) in self.curves().filter(|(id, _)| !self.is_guide(*id)) {
            match curve {
                Curve::Line { start, end } if end == corner => around[0] = Some(start),
                Curve::Line { start, end } if start == corner => around[1] = Some(end),
                _ => {}
            }
        }
        let [Some(before), Some(after)] = around else {
            bail!("point {} is no corner between two lines", corner.0);
        };
        Ok([before, corner, after].map(|point| self.place(point)))
    }
}

/// Where a pocket starts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// At the sketch, upward
    Sketch,
    /// At the top of the body, downward
    Top,
}

/// One entry of the timeline
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Draws a sketch
    Sketch(SketchId),
    /// Extrudes the filled region of a sketch upward to a new body
    Extrude {
        /// The body that it makes
        body: BodyId,
        /// What is extruded
        sketch: SketchId,
        /// How far
        height: SizeId,
    },
    /// Takes the region of a sketch away from a body
    Pocket {
        /// The body
        body: BodyId,
        /// The region
        sketch: SketchId,
        /// Where it starts
        from: From,
        /// How deep it is
        depth: SizeId,
    },
    /// Drills upward through everything
    Hole {
        /// The body
        body: BodyId,
        /// The sketch with the point
        sketch: SketchId,
        /// The middle of the hole
        center: PointId,
        /// How wide
        diameter: SizeId,
    },
    /// Rounds the upright edges that a body has from corners of its sketch
    Fillet {
        /// The body
        body: BodyId,
        /// The corners whose edges are rounded
        corners: Vec<PointId>,
        /// The radius
        radius: SizeId,
    },
    /// Cuts the upright edges off that a body has from corners of its sketch
    Chamfer {
        /// The body
        body: BodyId,
        /// The corners whose edges are cut off
        corners: Vec<PointId>,
        /// How far the flat goes on both faces
        size: SizeId,
    },
}

impl Step {
    /// The size that sets how far or how wide the step goes
    pub fn size(&self) -> Option<SizeId> {
        match *self {
            Self::Sketch(_) => None,
            Self::Extrude { height: size, .. }
            | Self::Pocket { depth: size, .. }
            | Self::Hole { diameter: size, .. }
            | Self::Fillet { radius: size, .. }
            | Self::Chamfer { size, .. } => Some(size),
        }
    }

    /// The body that the step makes or changes
    pub fn body(&self) -> Option<BodyId> {
        match *self {
            Self::Sketch(_) => None,
            Self::Extrude { body, .. }
            | Self::Pocket { body, .. }
            | Self::Hole { body, .. }
            | Self::Fillet { body, .. }
            | Self::Chamfer { body, .. } => Some(body),
        }
    }

    /// The sketch that the step draws with
    pub fn sketch(&self) -> Option<SketchId> {
        match *self {
            Self::Extrude { sketch, .. }
            | Self::Pocket { sketch, .. }
            | Self::Hole { sketch, .. } => Some(sketch),
            Self::Sketch(_) | Self::Fillet { .. } | Self::Chamfer { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    step: Step,
    origin: Origin,
}

/// Named sizes, sketches and the steps that use them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recipe {
    // keep unreferenced names free without evaluating their formulas
    taken: BTreeSet<String>,
    sizes: Vec<NamedSize>,
    sketches: Vec<Sketch>,
    /// The sketch and height of each body
    bodies: Vec<(SketchId, SizeId)>,
    entries: Vec<Entry>,
}

impl Recipe {
    /// Reserve source names before allocating any local dimensions
    pub fn with_names<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        Self {
            taken: names.map(str::to_ascii_lowercase).collect(),
            ..Self::default()
        }
    }

    /// Source names and generated names already assigned, folded for comparison
    pub fn taken(&self) -> &BTreeSet<String> {
        &self.taken
    }

    /// Adds a size with a formula of sizes that this recipe has
    pub fn add_size(&mut self, name: &str, formula: Formula) -> Result<SizeId> {
        let name = name.parse::<ParameterName>()?;
        if let Some(s) = self
            .sizes
            .iter()
            .find(|s| s.name().eq_ignore_ascii_case(name.as_str()))
        {
            return Err(NameError::Conflict(s.name().into(), name.as_str().into()).into());
        }
        let (value, kind) = self.value(name.as_str(), &formula)?;
        self.taken.insert(name.as_str().to_ascii_lowercase());
        self.sizes.push(NamedSize {
            name,
            value,
            kind,
            formula,
            origin: Origin::Authored,
        });
        Ok(SizeId(self.sizes.len() - 1))
    }

    /// States that the last size was not written by a person but comes from somewhere else
    pub fn last_size_is(&mut self, origin: Origin) -> Result<()> {
        let last = self.sizes.last_mut();
        last.ok_or_eyre("the recipe has no size")?.origin = origin;
        Ok(())
    }

    fn value(&self, name: &str, formula: &Formula) -> Result<(f64, Kind)> {
        let of = |id: SizeId| (self.sizes[id.0].value, self.sizes[id.0].kind);
        let (value, kind) = formula.value(&of).wrap_err(format!("the size {name}"))?;

        Ok((value, kind))
    }

    /// Adds a sketch as the next step, with its points moved to where its rules want them. Fails when
    /// the rules contradict each other or leave anything open
    pub fn sketch(&mut self, sketch: Sketch) -> Result<SketchId> {
        self.check_rules(&sketch)?;
        let sketch = solved(&sketch, self)?;
        let id = SketchId(self.sketches.len());
        self.sketches.push(sketch);
        self.add(Step::Sketch(id));
        Ok(id)
    }

    /// Adds an extrusion to a new body as the next step
    pub fn extrude(&mut self, sketch: SketchId, height: SizeId) -> Result<BodyId> {
        self.length(height)?;
        let body = BodyId(self.bodies.len());
        self.bodies.push((sketch, height));
        self.add(Step::Extrude {
            body,
            sketch,
            height,
        });
        Ok(body)
    }

    /// Adds a pocket as the next step
    pub fn pocket(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        from: From,
        depth: SizeId,
    ) -> Result<()> {
        self.length(depth)?;
        self.add(Step::Pocket {
            body,
            sketch,
            from,
            depth,
        });
        Ok(())
    }

    /// Adds a hole through everything as the next step
    pub fn hole(
        &mut self,
        body: BodyId,
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
    ) -> Result<()> {
        self.length(diameter)?;
        self.add(Step::Hole {
            body,
            sketch,
            center,
            diameter,
        });
        Ok(())
    }

    /// Adds a fillet as the next step
    pub fn fillet(&mut self, body: BodyId, corners: Vec<PointId>, radius: SizeId) -> Result<()> {
        self.length(radius)?;
        self.add(Step::Fillet {
            body,
            corners,
            radius,
        });
        Ok(())
    }

    /// Adds a chamfer as the next step
    pub fn chamfer(&mut self, body: BodyId, corners: Vec<PointId>, size: SizeId) -> Result<()> {
        self.length(size)?;
        self.add(Step::Chamfer {
            body,
            corners,
            size,
        });
        Ok(())
    }

    fn add(&mut self, step: Step) {
        self.entries.push(Entry {
            step,
            origin: Origin::Authored,
        });
    }

    /// States that the last step was not written by a person but comes from somewhere else
    pub fn last_step_is(&mut self, origin: Origin) -> Result<()> {
        let last = self.entries.last_mut();
        last.ok_or_eyre("the recipe has no step")?.origin = origin;
        Ok(())
    }

    /// All sizes
    pub fn sizes(&self) -> impl Iterator<Item = (SizeId, &NamedSize)> {
        self.sizes.iter().enumerate().map(|(i, s)| (SizeId(i), s))
    }

    /// The size with a name
    pub fn find(&self, name: &str) -> Option<SizeId> {
        self.sizes()
            .find(|(_, s)| s.name() == name)
            .map(|(id, _)| id)
    }

    /// The named size with an id
    pub fn named(&self, id: SizeId) -> &NamedSize {
        &self.sizes[id.0]
    }

    /// A size as a length above 0
    pub fn length(&self, id: SizeId) -> Result<Size> {
        let NamedSize {
            name, value, kind, ..
        } = self.named(id);
        ensure!(*kind == Kind::Length, "{name} is no length");
        ensure!(*value > 0.0, "{name} is 0, and a length is needed");
        Size::new(*value)
    }

    /// A size as an angle in degrees between 0 and half a turn
    pub fn angle(&self, id: SizeId) -> Result<f64> {
        let NamedSize {
            name, value, kind, ..
        } = self.named(id);
        ensure!(*kind == Kind::Angle, "{name} is no angle");
        ensure!(
            *value > 0.0 && *value < 180.0,
            "{name} is no angle between two lines"
        );
        Ok(*value)
    }

    /// How a size is computed, in the words that a person would type
    pub fn equation(&self, id: SizeId) -> String {
        self.words(&self.named(id).formula)
    }

    /// A formula in the words that a person would type
    pub fn words(&self, formula: &Formula) -> String {
        formula.text(&|id| self.sizes[id.0].name().to_owned())
    }

    /// The sketch with an id
    pub fn sketch_of(&self, id: SketchId) -> &Sketch {
        &self.sketches[id.0]
    }

    /// The sketch and height of a body
    pub fn body(&self, id: BodyId) -> (&Sketch, SizeId) {
        let (sketch, height) = self.bodies[id.0];
        (self.sketch_of(sketch), height)
    }

    /// All bodies
    pub fn bodies(&self) -> impl ExactSizeIterator<Item = BodyId> {
        (0..self.bodies.len()).map(BodyId)
    }

    /// The timeline
    pub fn steps(&self) -> impl ExactSizeIterator<Item = &Step> + Clone {
        self.entries.iter().map(|entry| &entry.step)
    }

    /// Where the knowledge about each step comes from
    pub fn origins(&self) -> impl Iterator<Item = Origin> {
        self.entries.iter().map(|entry| entry.origin)
    }

    fn check_rules(&self, sketch: &Sketch) -> Result<()> {
        for rule in &sketch.rules {
            match (rule, rule.size()) {
                (Rule::Angle(..), Some(size)) => drop(self.angle(size)?),
                (_, Some(size)) => drop(self.length(size)?),
                (_, None) => {}
            }
        }
        Ok(())
    }
}
