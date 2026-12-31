//! The bodies after each step of a recipe, from the FerusCAD engine

mod spring;
mod thread;
mod worm;

use eyre::{OptionExt, Result, WrapErr, bail, ensure, eyre};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::trig::{self, hypot};
use feruscad_kernel::{
    Affine, Affine2, Axis, ChamferSize, Curve as Edge, Direction, Drawing, FaceName, FacePart,
    FaceSpot, Loop, Plane, PlaneName, Profile, RoundOptions, Solid, Surface, Tolerance, V3, cone,
    extrude, v2, v3,
};

use super::recipe::{BodyId, Curve, CurveId, PointId, Recipe, Sketch, SketchId, Stated, Step};
use super::tolerance::SPECK;
pub(super) use worm::{CHORD, FOOT, PRESSURE};

/// How far a corner may be off a face, in mm. A round face is drawn with facets, which its true
/// places can lie beside
const MEET: f64 = 0.02;

/// How far behind the end of a cut something counts as its cover, in mm
const CLOSE: f64 = 1e-3;

/// How far a tool goes out of the body that it cuts through, in mm, so that no skin stays
const BEYOND: f64 = 1.0;

/// The stage of the source whose solid could not be stored, counted from 0 for its first step
#[derive(Debug, thiserror::Error)]
#[error("solid stage {0}")]
pub(super) struct Stage(pub usize);

/// The number that a step gives each of its parts: the two ends, then the walls
const START: usize = 1;
const END: usize = 2;
pub const FIRST_WALL: usize = 3;
/// A sweep gives a number to its path before those of its walls
const FIRST_SWEPT_WALL: usize = 4;

/// The part of a step that made a face
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadeBy {
    /// A part of the step itself, by its number
    Own(usize),
    /// A part of the step before, which this one repeats
    Copy {
        /// The number of the part in that step
        number: usize,
        /// Which copy it is, counted from 0 for the first one after the original
        copy: usize,
    },
}

/// A face by the part of a step that made it, in the words of the engine and of the file
#[derive(Clone, Debug)]
struct Numbered {
    name: FaceName,
    by: MadeBy,
}

/// Something that a step uses on a body, and that a pattern can repeat
struct Tool {
    solid: Solid,
    op: Boolean,
    /// The curves that made its walls, in the order of their numbers
    walls: Vec<CurveId>,
    /// A level on which each curve touches its wall
    level: f64,
}

/// The bodies of a recipe through all of its steps. The engine keeps a name on each face that says
/// which part of which step made it, and passes it on through cuts, motions and combinations
#[derive(Clone, Debug)]
pub struct Built {
    states: Vec<Vec<Solid>>,
    /// The parts that each step made, in the order of the steps that change a body
    parts: Vec<Vec<Numbered>>,
}

impl Built {
    /// All bodies after the extrusions that make them, and then after each step that changes one,
    /// each at the place of its [`BodyId`]. A body that a step used up stays as it was
    pub fn states(&self) -> &[Vec<Solid>] {
        &self.states
    }

    /// The parts that a step made
    pub fn parts(&self, item: usize) -> impl Iterator<Item = (&FaceName, MadeBy)> {
        let parts = self.parts.get(item).into_iter().flatten();
        parts.map(|part| (&part.name, part.by))
    }
}

/// Builds all steps of a recipe. The faces are exact, and `facets` only says how the engine draws
/// and measures the round ones
pub fn states(recipe: &Recipe, facets: Tolerance) -> Result<Built> {
    let mut first = Vec::new();
    for (step, source) in recipe.base().zip(recipe.sources()) {
        let made = match step {
            Step::Extrude { body, .. } => block(recipe, *body, facets),
            Step::Revolve { body, sketch, axis } => lathed(recipe, *sketch, *axis, facets)
                .and_then(|made| Ok(made.named(&feature(*body))?)),
            _ => continue,
        };
        first.push(made.wrap_err(Stage(source.stage))?);
    }
    ensure!(!first.is_empty(), "no step makes a body");
    let mut built = Built {
        states: vec![first],
        parts: Vec::new(),
    };
    let mut seed = None;
    for (item, (step, source)) in recipe.items().enumerate() {
        let mut now = built.states[item].clone();
        let made =
            apply(recipe, item, step, &mut now, &mut seed, facets).wrap_err(Stage(source.stage))?;
        built.states.push(now);
        built.parts.push(made);
    }
    Ok(built)
}

fn block(recipe: &Recipe, body: BodyId, facets: Tolerance) -> Result<Solid> {
    let [low, high] = recipe.levels(body)?;
    let upright = extrude(&profile(recipe.sketch_of_body(body))?, high - low, facets)?;
    let named = upright.named(&feature(body))?;
    Ok(named.moved(Affine::shift(v3(0.0, 0.0, low)))?)
}

/// The region of a sketch turned all the way around one of its lines
fn lathed(recipe: &Recipe, id: SketchId, axis: CurveId, facets: Tolerance) -> Result<Solid> {
    let sketch = recipe.sketch_of(id);
    let level = recipe.plane_of(id).map_or(0.0, Stated::value);
    let Curve::Line { start, end } = sketch.curve_of(axis) else {
        bail!("a body turns around a line");
    };
    let [from, to] = [start, end].map(|point| {
        let [x, y] = sketch.place(point);
        v3(x, y, level)
    });
    let axis = Axis {
        through: from,
        direction: Direction::new(to - from)?,
    };
    let region = Drawing::from(profile(sketch)?).on(Plane::named(PlaneName::Xy, level)?);
    Ok(region.revolve(axis, 360.0, facets)?)
}

/// What the engine calls the step that made a body
fn feature(body: BodyId) -> String {
    format!("body {}", body.index())
}

/// Changes the body of a step, and says which parts the step made
fn apply(
    recipe: &Recipe,
    item: usize,
    step: &Step,
    now: &mut [Solid],
    seed: &mut Option<Tool>,
    facets: Tolerance,
) -> Result<Vec<Numbered>> {
    let last = seed.take();
    let before = |body: BodyId| {
        let found = now.get(body.index());
        found.ok_or_eyre("a step changes a body that is not there yet")
    };
    let feature = format!("step {item}");
    let (body, after, parts) = match step {
        Step::Plane { .. } | Step::Sketch(_) | Step::Extrude { .. } | Step::Revolve { .. } => {
            bail!("{step:?} changes no body")
        }
        Step::Raised {
            body, sketch, op, ..
        } => {
            let solid = before(*body)?;
            let cut = Cut::of(recipe, step)?;
            let solid = cut.tool(solid, recipe.sketch_of(*sketch), facets)?;
            let bounds = solid.bounds();
            let tool = seed.insert(Tool {
                level: f64::midpoint(bounds.low.z, bounds.high.z),
                solid,
                op: *op,
                walls: pocket_loop(recipe.sketch_of(*sketch))?,
            });
            let drawn = recipe.sketch_of(*sketch);
            let (tool, parts) = tool.named(drawn, &feature, MadeBy::Own)?;
            (*body, combined(before(*body)?, &tool, *op)?, parts)
        }
        Step::Turned {
            body,
            sketch,
            axis,
            op,
        } => {
            let tool = seed.insert(Tool {
                solid: lathed(recipe, *sketch, *axis, facets)?,
                op: *op,
                walls: turned_walls(recipe.sketch_of(*sketch), *axis)?,
                level: recipe.plane_of(*sketch).map_or(0.0, Stated::value),
            });
            let drawn = recipe.sketch_of(*sketch);
            let (tool, parts) = tool.named(drawn, &feature, MadeBy::Own)?;
            (*body, combined(before(*body)?, &tool, *op)?, parts)
        }
        Step::Swept {
            body,
            sketch,
            corner,
            twist,
        } => {
            let drawn = recipe.sketch_of(*sketch);
            let way = Corner::of(recipe, *body, *corner)?.edge();
            let (thread, parts) = thread::swept(drawn, way, twist.value(), &feature, facets)?;
            (*body, before(*body)?.union(&thread)?, parts)
        }
        Step::Coil { body, sketch, coil } => {
            // the block has to be there, but its engine shape has no part in the coil
            before(*body)?;
            let (wound, parts) = spring::coiled(recipe, (*body, *sketch), coil, &feature, facets)?;
            (*body, wound, parts)
        }
        Step::Around {
            body,
            sketch,
            circle,
            count,
            turn,
        } => {
            let tool = last.ok_or_eyre("a pattern has nothing to repeat")?;
            let drawn = recipe.sketch_of(*sketch);
            let Curve::Circle { center, .. } = drawn.curve_of(*circle) else {
                bail!("a pattern goes around a circle");
            };
            let [x, y] = drawn.place(center);
            let axis = Axis {
                through: v3(x, y, 0.0),
                direction: Direction::new(v3(0.0, 0.0, 1.0))?,
            };
            let count = count.count()?.get();
            let gap = match turn {
                None => 360.0 / f64::from(count),
                Some(turn) => turn.value() / f64::from(count.saturating_sub(1).max(1)),
            };
            let mut copies = Vec::new();
            let mut parts = Vec::new();
            for (copy, turns) in (1..count).enumerate() {
                let feature = format!("{feature} copy {copy}");
                let by = |number| MadeBy::Copy { number, copy };
                let (copy, own) = tool.named(drawn, &feature, by)?;
                copies.push(copy.moved(Affine::turn(gap * f64::from(turns), axis))?);
                parts.extend(own);
            }
            let solid = before(*body)?;
            let copies: Vec<&Solid> = copies.iter().collect();
            let solid = match tool.op {
                Boolean::Cut => solid.cut_all(&copies)?,
                Boolean::Join => {
                    let all: Vec<_> = std::iter::once(solid).chain(copies).collect();
                    Solid::join_all(&all)?
                }
                Boolean::Common => bail!("a pattern cannot repeat an intersection"),
            };
            (*body, solid, parts)
        }
        Step::Hole {
            body,
            sketch,
            center,
            diameter,
        } => {
            let solid = before(*body)?;
            let bounds = solid.bounds();
            ensure!(
                bounds.low.z >= -SPECK,
                "a hole goes up from the ground and misses the material below it"
            );
            let [x, y] = recipe.sketch_of(*sketch).place(*center);
            let radius = recipe.length(*diameter)?.mm() / 2.0;
            let outline = Loop::from_curves(&[Edge::circle(v2(x, y), radius)?])?;
            let tool = [-BEYOND, bounds.high.z + BEYOND];
            let tool = prism(outline, tool, facets)?.named(&feature)?;
            let wall = Numbered {
                name: FaceName::feature(&feature).side(0, 1),
                by: MadeBy::Own(FIRST_WALL),
            };
            (*body, solid.cut(&tool)?, vec![wall])
        }
        Step::Fillet {
            body,
            corners,
            radius,
        } => {
            let solid = before(*body)?;
            let edges = solid.edges_at(&middles(recipe, *body, corners)?);
            let edges = edges.map_err(|e| eyre!("the edges to round: {e}"))?;
            let radius = recipe.length(*radius)?.mm();
            let after = solid.fillet(&edges, radius, facets)?;
            let ends = |corner: &Corner| Ok(corner.round(radius)?.0);
            let (after, parts) = finished(recipe, *body, corners, &after, &feature, ends)?;
            (*body, after, parts)
        }
        Step::Chamfer {
            body,
            corners,
            size,
        } => {
            let solid = before(*body)?;
            let edges = solid.edges_at(&middles(recipe, *body, corners)?);
            let edges = edges.map_err(|e| eyre!("the edges to cut off: {e}"))?;
            let size = recipe.length(*size)?.mm();
            let after = solid.chamfer(&edges, ChamferSize::Even(size), None)?;
            let ends = |corner: &Corner| corner.beside(size);
            let (after, parts) = finished(recipe, *body, corners, &after, &feature, ends)?;
            (*body, after, parts)
        }
        Step::Move { body, by } => (*body, before(*body)?.moved(by.map())?, Vec::new()),
        Step::Combine { body, tool, op } => {
            let (solid, tool) = (before(*body)?, before(*tool)?);
            (*body, combined(solid, tool, *op)?, Vec::new())
        }
    };
    let count = after.bodies()?.len();
    ensure!(
        count == 1,
        "a body falls into {count} pieces, and one is needed"
    );
    now[body.index()] = after;
    Ok(parts)
}

fn combined(solid: &Solid, tool: &Solid, op: Boolean) -> Result<Solid> {
    Ok(match op {
        Boolean::Join => solid.union(tool)?,
        Boolean::Cut => solid.cut(tool)?,
        Boolean::Common => solid.intersect(tool)?,
    })
}

impl Tool {
    /// The tool with a name on each face, and what made it
    fn named(
        &self,
        sketch: &Sketch,
        feature: &str,
        by: impl Fn(usize) -> MadeBy,
    ) -> Result<(Solid, Vec<Numbered>)> {
        let tool = self.solid.named(feature)?;
        let parts = numbered(&tool, sketch, (&self.walls, self.level), by)?;
        Ok((tool, parts))
    }
}

/// The parts of a tool that some curves of a sketch made at a level, with the numbers of the curves
fn numbered(
    tool: &Solid,
    sketch: &Sketch,
    (curves, middle): (&[CurveId], f64),
    by: impl Fn(usize) -> MadeBy,
) -> Result<Vec<Numbered>> {
    let topology = tool.topology()?;
    let mut parts = Vec::new();
    let mut walls = Vec::new();
    for face in topology.faces() {
        for name in topology.names_of(face)? {
            match name.selection() {
                FacePart::Start => parts.push(Numbered {
                    name,
                    by: by(START),
                }),
                FacePart::End => parts.push(Numbered { name, by: by(END) }),
                FacePart::Side { .. } => walls.push((face, name)),
                FacePart::All => bail!("a tool has a face of no part"),
            }
        }
    }
    for (place, &curve) in curves.iter().enumerate() {
        let mut found = Vec::new();
        for (face, name) in &walls {
            let is_on = match sketch.curve_of(curve) {
                // a circle is a loop of its own
                Curve::Circle { .. } => true,
                Curve::Arc { center, start, end } => {
                    let arc = sketch.arc([center, start, end]);
                    let [x, y] = arc.middle();
                    let near = (arc.radius * (arc.to - arc.from) / 4.0).min(MEET);
                    topology.spot_on(face, v3(x, y, middle), near)? != FaceSpot::Off
                }
                Curve::Line { start, end } => {
                    let [a, b] = [start, end].map(|point| sketch.place(point));
                    let at = v3((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, middle);
                    topology.spot_on(face, at, SPECK)? != FaceSpot::Off
                }
            };
            if is_on {
                found.push(name);
            }
        }
        let [name] = found[..] else {
            bail!("a curve of a pocket makes {} walls", found.len());
        };
        parts.push(Numbered {
            name: name.clone(),
            by: by(FIRST_WALL + place),
        });
    }
    Ok(parts)
}

/// Names the faces that took the place of upright edges, each by where it starts and ends beside
/// its corner
fn finished(
    recipe: &Recipe,
    body: BodyId,
    corners: &[PointId],
    after: &Solid,
    feature: &str,
    ends: impl Fn(&Corner) -> Result<[[f64; 2]; 2]>,
) -> Result<(Solid, Vec<Numbered>)> {
    let topology = after.topology()?;
    let mut fresh = Vec::new();
    for face in topology.faces() {
        if topology.names_of(face)?.is_empty() {
            fresh.push(face);
        }
    }
    ensure!(
        fresh.len() == corners.len(),
        "{} edges made {} faces",
        corners.len(),
        fresh.len()
    );
    let mut found = Vec::new();
    for (place, &corner) in corners.iter().enumerate() {
        let corner = Corner::of(recipe, body, corner)?;
        let middle = (corner.ends[0] + corner.ends[1]) / 2.0;
        let ends = ends(&corner)?.map(|[x, y]| v3(x, y, middle));
        let mut own = Vec::new();
        for &face in &fresh {
            let mut spots = ends.iter().map(|&at| topology.spot_on(face, at, MEET));
            let is_own = spots.try_fold(true, |all, spot| {
                Ok::<_, eyre::Report>(all && spot? != FaceSpot::Off)
            });
            if is_own? {
                own.push(face);
            }
        }
        let [face] = own[..] else {
            bail!("{} new faces are at one edge", own.len());
        };
        let name = FaceName::feature(feature).side(place, corners.len());
        found.push((name, face.triangles()));
    }
    let entries: Vec<_> = found.iter().map(|(name, own)| (name, *own)).collect();
    let named = after.with_named_parts(&entries)?;
    let parts = found.iter().enumerate().map(|(place, (name, _))| Numbered {
        name: name.clone(),
        by: MadeBy::Own(1 + place),
    });
    Ok((named, parts.collect()))
}

/// The levels between which an extrusion changes a body, in mm above the ground
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// Where it starts
    pub low: f64,
    /// Where it ends
    pub high: f64,
    /// How far the walls lean outward for each mm that they go up
    pub lean: f64,
    /// Whether it takes material away
    is_cut: bool,
}

impl Cut {
    /// The levels of a step with the sizes of now
    pub fn of(recipe: &Recipe, step: &Step) -> Result<Self> {
        let Step::Raised {
            start,
            depth,
            lean,
            op,
            ..
        } = step
        else {
            bail!("{step:?} is no extrusion on a body");
        };
        let low = start.as_ref().map_or(0.0, Stated::value);
        Ok(Self {
            low,
            high: low + recipe.length(*depth)?.mm(),
            lean: lean
                .as_ref()
                .map_or(0.0, |lean| trig::tan(lean.value().to_radians())),
            is_cut: *op == Boolean::Cut,
        })
    }

    /// The material of the tool. A cut sticks out of the solid where nothing covers its end
    fn tool(self, solid: &Solid, sketch: &Sketch, facets: Tolerance) -> Result<Solid> {
        let around = pocket_loop(sketch)?;
        if self.lean == 0.0 {
            let mut ends = [self.low, self.high];
            let rim = rim(sketch, &around);
            for (end, is_up) in ends.iter_mut().zip([false, true]) {
                if self.is_cut && is_open(solid, *end, is_up, &rim)? {
                    *end += if is_up { BEYOND } else { -BEYOND };
                }
            }
            return prism(drawn(sketch, &around)?, ends, facets);
        }
        let [Curve::Circle { center, radius }] = around
            .iter()
            .map(|&id| sketch.curve_of(id))
            .collect::<Vec<_>>()[..]
        else {
            bail!("only a round region can have walls that lean");
        };
        let [x, y] = sketch.place(center);
        let wide = |level: f64| self.lean.mul_add(level - self.low, radius.mm());
        // the wide end of a cut is the mouth, and the narrow one lies in the hole that was drilled
        // before
        let ends = match (self.is_cut, self.lean > 0.0) {
            (false, _) => [self.low, self.high],
            (true, true) => [self.low, self.high + BEYOND],
            (true, false) => [self.low - BEYOND, self.high],
        };
        let options = RoundOptions {
            at: v3(x, y, ends[0]),
            tolerance: facets,
            ..RoundOptions::default()
        };
        Ok(cone(
            wide(ends[0]),
            wide(ends[1]),
            ends[1] - ends[0],
            options,
        )?)
    }
}

/// Some places on the curves around a pocket
fn rim(sketch: &Sketch, around: &[CurveId]) -> Vec<[f64; 2]> {
    let places = around.iter().flat_map(|&id| match sketch.curve_of(id) {
        Curve::Line { start, end } => {
            let [a, b] = [start, end].map(|point| sketch.place(point));
            vec![a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]]
        }
        Curve::Arc { center, start, end } => {
            vec![
                sketch.place(start),
                sketch.arc([center, start, end]).middle(),
            ]
        }
        Curve::Circle { center, radius } => {
            let ([x, y], r) = (sketch.place(center), radius.mm());
            vec![[x + r, y], [x, y + r], [x - r, y], [x, y - r]]
        }
    });
    places.collect()
}

/// Whether the end of a cut lies on the skin of a solid, and nothing covers any of it
fn is_open(solid: &Solid, level: f64, is_up: bool, rim: &[[f64; 2]]) -> Result<bool> {
    let topology = solid.topology()?;
    let past = if is_up { CLOSE } else { -CLOSE };
    let is_covered = |&[x, y]: &[f64; 2]| solid.contains(v3(x, y, level + past));
    for face in topology.faces() {
        let Surface::Flat { through, outward } = face.surface() else {
            continue;
        };
        let way = if is_up { 1.0 } else { -1.0 };
        if outward.vector().z * way < 1.0 - SPECK || (through.z - level).abs() > SPECK {
            continue;
        }
        for &[x, y] in rim {
            if topology.spot_on(face, v3(x, y, level), SPECK)? != FaceSpot::Off {
                return Ok(!rim.iter().any(is_covered));
            }
        }
    }
    Ok(false)
}

/// A prism over a region between two levels
fn prism(outline: Loop, [low, high]: [f64; 2], facets: Tolerance) -> Result<Solid> {
    let tool = extrude(&Profile::new(outline)?, high - low, facets)?;
    Ok(tool.moved(Affine::shift(v3(0.0, 0.0, low)))?)
}

/// A corner between two lines around a body, whose upright edge can be rounded or cut off
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    at: [f64; 2],
    /// The directions of the two lines, away from the corner
    away: [[f64; 2]; 2],
    /// How long the shorter line is
    room: f64,
    /// Whether the material takes up less than half of the turn around the corner
    is_outward: bool,
    /// The levels of the start and end of the body
    ends: [f64; 2],
}

impl Corner {
    /// A corner of the outer outline, including a reentrant bend
    pub fn of(recipe: &Recipe, body: BodyId, corner: PointId) -> Result<Self> {
        let sketch = recipe.sketch_of_body(body);
        let [before, at, after] = sketch.corner(corner)?;
        let mut away = [[0.0; 2]; 2];
        let mut room = f64::INFINITY;
        for (way, to) in away.iter_mut().zip([before, after]) {
            let [x, y] = [to[0] - at[0], to[1] - at[1]];
            let long = hypot(x, y);
            ensure!(long > SPECK, "a line of the sketch has no length");
            room = room.min(long);
            *way = [x / long, y / long];
        }
        let region = Region::of(sketch)?;
        let is_outer = region.outline.iter().any(|&id| match sketch.curve_of(id) {
            Curve::Line { start, .. } => start == corner,
            Curve::Arc { .. } | Curve::Circle { .. } => false,
        });
        ensure!(is_outer, "a corner of a hole cannot be rounded or cut off");
        let [[a, b], [c, d]] = away;
        // either bend has tangent points on the adjacent lines. The kernel
        // determines the material side from the selected upright edge
        let bend = c * b - d * a;
        ensure!(
            (bend * region.turn).abs() > SPECK,
            "a straight edge has no corner"
        );
        Ok(Self {
            at,
            away,
            room,
            is_outward: bend * region.turn > 0.0,
            ends: recipe.levels(body)?,
        })
    }

    /// Whether the material takes up less than half of the turn around the corner
    pub fn is_outward(&self) -> bool {
        self.is_outward
    }

    /// The edge over the corner, from its start to its end
    pub fn edge(&self) -> [V3; 2] {
        let [x, y] = self.at;
        self.ends.map(|level| v3(x, y, level))
    }

    /// The places on both lines that are this far from the corner
    pub fn beside(&self, far: f64) -> Result<[[f64; 2]; 2]> {
        ensure!(
            far < self.room - SPECK,
            "{far} mm from a corner is no place on a line of {} mm",
            self.room
        );
        Ok(self
            .away
            .map(|way| [0, 1].map(|i| far.mul_add(way[i], self.at[i]))))
    }

    /// The places where a round starts and ends, and the middle of its circle
    pub fn round(&self, radius: f64) -> Result<([[f64; 2]; 2], [f64; 2])> {
        let [[a, b], [c, d]] = self.away;
        // half the angle between the lines has this tangent
        let half = (a * d - b * c).abs() / (a * c + b * d + 1.0);
        let ends = self.beside(radius / half)?;
        // the middle is square to a line at the end of the round, on the side of the other line
        let side = if a * d - b * c > 0.0 { 1.0 } else { -1.0 };
        let middle = [
            ends[0][0] - side * radius * b,
            ends[0][1] + side * radius * a,
        ];
        Ok((ends, middle))
    }
}

/// The middles of the edges over some corners
fn middles(recipe: &Recipe, body: BodyId, corners: &[PointId]) -> Result<Vec<V3>> {
    ensure!(!corners.is_empty(), "the step needs a corner");
    let edges = corners.iter().map(|&corner| {
        let [from, to] = Corner::of(recipe, body, corner)?.edge();
        Ok((from + to) * 0.5)
    });
    edges.collect()
}

/// The closed loops of a sketch, by what they are for an extrusion
pub struct Region {
    /// The curves around the material
    pub outline: Vec<CurveId>,
    /// The curves around each hole
    pub holes: Vec<Vec<CurveId>>,
    /// Above 0 when the outline runs counterclockwise
    turn: f64,
}

impl Region {
    /// The largest loop is the outline, and all others are holes in it
    pub fn of(sketch: &Sketch) -> Result<Self> {
        let areas = loops(sketch)?.into_iter().map(|curves| {
            let area = drawn(sketch, &curves)?.area();
            Ok((area, curves))
        });
        let mut areas = areas.collect::<Result<Vec<_>>>()?;
        areas.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
        let mut areas = areas.into_iter();
        let (turn, outline) = areas.next().ok_or_eyre("the sketch has no curve")?;
        Ok(Self {
            outline,
            holes: areas.map(|(_, curves)| curves).collect(),
            turn,
        })
    }
}

/// The curves around a pocket, each one going on where the last one ends. A sketch with several loops
/// makes a tool of its own instead
pub fn pocket_loop(sketch: &Sketch) -> Result<Vec<CurveId>> {
    let mut all = loops(sketch)?;
    ensure!(
        all.len() == 1,
        "a pocket needs a sketch of one loop, and this one has {}",
        all.len()
    );
    Ok(all.remove(0))
}

/// The curves of a loop that make walls when it turns around one of them, which are all but the axis
pub fn turned_walls(sketch: &Sketch, axis: CurveId) -> Result<Vec<CurveId>> {
    let mut around = pocket_loop(sketch)?;
    around.retain(|&curve| curve != axis);
    Ok(around)
}

/// All curves of a sketch without its guides, loop by loop. A loop starts with a line if it has one
/// and follows its direction, as arcs run counterclockwise whatever the loop does
fn loops(sketch: &Sketch) -> Result<Vec<Vec<CurveId>>> {
    let mut left: Vec<(CurveId, Curve)> = sketch
        .curves()
        .filter(|(id, _)| !sketch.is_guide(*id))
        .collect();
    let mut loops = Vec::new();
    while !left.is_empty() {
        let line = left
            .iter()
            .position(|(_, curve)| !matches!(curve, Curve::Arc { .. }));
        let (first, curve) = left.remove(line.unwrap_or(0));
        let mut curves = vec![first];
        if let Some([home, mut at]) = curve.ends() {
            while at != home {
                let next = left
                    .iter()
                    .position(|(_, curve)| match curve {
                        Curve::Line { start, .. } => *start == at,
                        Curve::Arc { start, end, .. } => [start, end].contains(&&at),
                        Curve::Circle { .. } => false,
                    })
                    .ok_or_eyre("an outline has a gap")?;
                let (id, curve) = left.remove(next);
                let [start, end] = curve
                    .ends()
                    .ok_or_eyre("a circle is no part of an outline")?;
                at = if start == at { end } else { start };
                curves.push(id);
            }
        }
        loops.push(curves);
    }
    Ok(loops)
}

fn drawn(sketch: &Sketch, curves: &[CurveId]) -> Result<Loop> {
    let to = |[x, y]: [f64; 2]| v2(x, y);
    if let [only] = curves
        && let Curve::Circle { center, radius } = sketch.curve_of(*only)
    {
        // the engine draws its cylinders this way, so both have the same facets
        let [x, y] = sketch.place(center);
        return Ok(Loop::circle(radius.mm())?.moved(Affine2::shift(x, y))?);
    }
    let mut edges: Vec<Edge> = Vec::new();
    for &id in curves {
        let edge = match sketch.curve_of(id) {
            Curve::Line { start, end } => Edge::Line {
                from: to(sketch.place(start)),
                to: to(sketch.place(end)),
            },
            Curve::Arc { center, start, end } => {
                let middle = sketch.arc([center, start, end]).middle();
                let [from, last] = [start, end].map(|point| to(sketch.place(point)));
                let own = Edge::arc_through(from, to(middle), last)?;
                let is_against = edges.last().is_some_and(|before| before.to_point() != from);
                if is_against { own.reversed() } else { own }
            }
            Curve::Circle { .. } => bail!("a circle is an outline of its own"),
        };
        edges.push(edge);
    }
    Ok(Loop::from_curves(&edges)?)
}

/// The region of an extrusion
fn profile(sketch: &Sketch) -> Result<Profile> {
    let region = Region::of(sketch)?;
    let holes = region.holes.iter().map(|curves| drawn(sketch, curves));
    let outline = drawn(sketch, &region.outline)?;
    Ok(Profile::with_holes(outline, holes.collect::<Result<_>>()?)?)
}
