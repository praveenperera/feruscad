//! The bodies after each step of a recipe, from the FerusCAD engine

use eyre::{OptionExt, Result, WrapErr, bail, ensure, eyre};
use feruscad_kernel::trig::hypot;
use feruscad_kernel::{
    Affine, ChamferSize, Curve as Edge, Loop, Profile, Solid, Tolerance, V3, extrude, v2, v3,
};

use super::recipe::{BodyId, Curve, CurveId, From, PointId, Recipe, Sketch, Step};

/// What counts as nothing between two sizes, in mm
const SPECK: f64 = 1e-6;

/// How far a tool goes out of the body that it cuts through, in mm, so that no skin stays
const BEYOND: f64 = 1.0;

/// Index of a failed solid in the retained history, including its base
#[derive(Debug, thiserror::Error)]
#[error("solid stage {0}")]
pub(super) struct Stage(pub usize);

/// The bodies after each step that makes or changes one, each at the place of its [`BodyId`]. The
/// faces are exact, and `facets` only says how the engine draws and measures the round ones
pub fn states(recipe: &Recipe, facets: Tolerance) -> Result<Vec<Vec<Solid>>> {
    let mut states: Vec<Vec<Solid>> = Vec::new();
    for step in recipe.steps().filter(|s| s.body().is_some()) {
        let mut now = states.last().cloned().unwrap_or_default();
        apply(recipe, step, &mut now, facets).wrap_err(Stage(states.len()))?;
        states.push(now);
    }
    ensure!(!states.is_empty(), "no step makes a body");
    Ok(states)
}

fn apply(recipe: &Recipe, step: &Step, now: &mut Vec<Solid>, facets: Tolerance) -> Result<()> {
    let before = |body: BodyId| {
        let found = now.get(body.index());
        found.ok_or_eyre("a step changes a body that is not there yet")
    };
    match step {
        Step::Sketch(_) => unreachable!("a sketch has no body"),
        Step::Extrude { sketch, height, .. } => {
            let region = profile(recipe.sketch_of(*sketch))?;
            let height = recipe.length(*height)?.mm();
            now.push(extrude(&region, height, facets)?);
        }
        Step::Pocket { body, sketch, .. } => {
            let sketch = recipe.sketch_of(*sketch);
            let outline = drawn(sketch, &pocket_loop(sketch)?)?;
            let reach = Reach::of(recipe, step)?;
            let after = without(before(*body)?, outline, reach.tool(), facets)?;
            now[body.index()] = after;
        }
        Step::Hole {
            body,
            sketch,
            center,
            diameter,
        } => {
            let center = recipe.sketch_of(*sketch).place(*center);
            let radius = recipe.length(*diameter)?.mm() / 2.0;
            let reach = Reach::of(recipe, step)?;
            let outline = circle(center, radius)?;
            let after = without(before(*body)?, outline, reach.tool(), facets)?;
            now[body.index()] = after;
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
            now[body.index()] = after;
        }
        Step::Chamfer {
            body,
            corners,
            size,
        } => {
            let solid = before(*body)?;
            let edges = solid.edges_at(&middles(recipe, *body, corners)?);
            let edges = edges.map_err(|e| eyre!("the edges to cut off: {e}"))?;
            let size = ChamferSize::Even(recipe.length(*size)?.mm());
            let after = solid.chamfer(&edges, size, None)?;
            now[body.index()] = after;
        }
    }
    Ok(())
}

/// Where a cut starts and ends above the plane of the sketches, in mm
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    /// From the plane to a floor inside the body
    Up(f64),
    /// From a floor inside the body to its top
    Down {
        /// The floor
        floor: f64,
        /// The top
        top: f64,
    },
    /// Through a body of this height
    Through(f64),
}

impl Reach {
    /// How far a pocket or hole goes with the sizes of now
    pub fn of(recipe: &Recipe, step: &Step) -> Result<Self> {
        let top_of = |body| Ok::<_, eyre::Report>(recipe.length(recipe.body(body).1)?.mm());
        match *step {
            Step::Hole { body, .. } => Ok(Self::Through(top_of(body)?)),
            Step::Pocket {
                body, from, depth, ..
            } => {
                let (top, deep) = (top_of(body)?, recipe.length(depth)?.mm());
                let is_through = deep >= top - SPECK;
                match from {
                    From::Sketch if is_through => Ok(Self::Through(top)),
                    From::Sketch => Ok(Self::Up(deep)),
                    From::Top => {
                        ensure!(
                            !is_through,
                            "a pocket of {deep} mm from the top leaves no floor in a body of {top} mm"
                        );
                        Ok(Self::Down {
                            floor: top - deep,
                            top,
                        })
                    }
                }
            }
            _ => bail!("{step:?} takes no region away"),
        }
    }

    /// The low and high end of the tool, which goes out of the body where the cut is open
    fn tool(self) -> [f64; 2] {
        match self {
            Self::Up(floor) => [-BEYOND, floor],
            Self::Down { floor, top } => [floor, top + BEYOND],
            Self::Through(top) => [-BEYOND, top + BEYOND],
        }
    }
}

/// A solid without a prism over a region
fn without(
    solid: &Solid,
    outline: Loop,
    [low, high]: [f64; 2],
    facets: Tolerance,
) -> Result<Solid> {
    let tool = extrude(&Profile::new(outline)?, high - low, facets)?;
    let tool = tool.moved(Affine::shift(v3(0.0, 0.0, low)))?;
    Ok(solid.cut(&tool)?)
}

/// A corner between two lines around a body, whose upright edge can be rounded or cut off
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    at: [f64; 2],
    /// The directions of the two lines, away from the corner
    away: [[f64; 2]; 2],
    /// How long the shorter line is
    room: f64,
    /// The height of the body
    top: f64,
}

impl Corner {
    /// A corner of the outer outline, including a reentrant bend
    pub fn of(recipe: &Recipe, body: BodyId, corner: PointId) -> Result<Self> {
        let (sketch, height) = recipe.body(body);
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
            Curve::Circle { .. } => false,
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
            top: recipe.length(height)?.mm(),
        })
    }

    /// The edge over the corner, from its start to its end
    pub fn edge(&self) -> [V3; 2] {
        let [x, y] = self.at;
        [v3(x, y, 0.0), v3(x, y, self.top)]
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

fn circle([x, y]: [f64; 2], radius: f64) -> Result<Loop> {
    Ok(Loop::from_curves(&[Edge::circle(v2(x, y), radius)?])?)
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

/// The curves around a pocket, each one going on where the last one ends
pub fn pocket_loop(sketch: &Sketch) -> Result<Vec<CurveId>> {
    let mut all = loops(sketch)?;
    ensure!(
        all.len() == 1,
        "a pocket needs a sketch of one loop, and this one has {}",
        all.len()
    );
    Ok(all.remove(0))
}

/// All curves of a sketch without its guides, loop by loop in the order in which they were drawn
fn loops(sketch: &Sketch) -> Result<Vec<Vec<CurveId>>> {
    let ends = |curve: Curve| match curve {
        Curve::Line { start, end } => Some((start, end)),
        Curve::Circle { .. } => None,
    };
    let mut left: Vec<(CurveId, Curve)> = sketch
        .curves()
        .filter(|(id, _)| !sketch.is_guide(*id))
        .collect();
    let mut loops = Vec::new();
    while !left.is_empty() {
        let (first, curve) = left.remove(0);
        let mut curves = vec![first];
        if let Some((home, mut at)) = ends(curve) {
            while at != home {
                let next = left
                    .iter()
                    .position(|(_, c)| ends(*c).is_some_and(|e| e.0 == at))
                    .ok_or_eyre("an outline has a gap")?;
                let (id, curve) = left.remove(next);
                (_, at) = ends(curve).ok_or_eyre("a circle is no part of an outline")?;
                curves.push(id);
            }
        }
        loops.push(curves);
    }
    Ok(loops)
}

fn drawn(sketch: &Sketch, curves: &[CurveId]) -> Result<Loop> {
    let place = |point| {
        let [x, y] = sketch.place(point);
        v2(x, y)
    };
    let edges = curves.iter().map(|&id| {
        Ok(match sketch.curve_of(id) {
            Curve::Line { start, end } => Edge::Line {
                from: place(start),
                to: place(end),
            },
            Curve::Circle { center, radius } => Edge::circle(place(center), radius.mm())?,
        })
    });
    Ok(Loop::from_curves(&edges.collect::<Result<Vec<_>>>()?)?)
}

/// The region of an extrusion
fn profile(sketch: &Sketch) -> Result<Profile> {
    let region = Region::of(sketch)?;
    let holes = region.holes.iter().map(|curves| drawn(sketch, curves));
    let outline = drawn(sketch, &region.outline)?;
    Ok(Profile::with_holes(outline, holes.collect::<Result<_>>()?)?)
}
