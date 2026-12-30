//! Writes a recipe as a file with every step in effect
//!
//! The format library writes sketches, dimensions and the first solid.
//! The record writer adds the later steps with their inputs and faces

use std::collections::BTreeSet;

use super::structure::design::{
    BodyIndex, Depth, Design, Drill, Form, Made, Picked, Sketch as Drawn,
};
use super::structure::item::{self, EdgeRecipe};
use super::structure::kernel::{Head, Stream};
use super::structure::names;
use super::structure::package::Package;
use super::structure::parameter::{self, Unit, set_equations};
use super::structure::plain;
use super::structure::segment::Segment;
use super::structure::solid::{FaceName, Solid, Surface, history};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_kernel::{Bounds, Solid as Shape, Tolerance, V3};

use super::archive;
use super::build::{Corner, Reach, Stage, pocket_loop, states};
use super::formula::{Formula, Sign};

use super::lower::{body_of, lower};
use super::recipe::{BodyId, Curve, CurveId, From, PointId, Recipe, SizeId, SketchId, Step};

/// How many mm a cm has
const CM: f64 = 10.0;

/// What counts as nothing, in cm
const SPECK: f64 = 1e-7;

/// How far a corner of a face may be off, in cm. The engine places corners between faces, so they
/// are less exact than the faces
const MEET: f64 = 1e-6;

/// The names of the two ends of an extrusion. Its walls follow from `3` on
const START: &str = "1";
const END: &str = "2";
const FIRST_WALL: usize = 3;

/// The angle at the tip of a drill, in degrees. A hole through everything shows no tip, but its
/// step has to state one
const TIP: f64 = 118.0;

/// The bytes of a file and an account of what they hold. Nothing has read them back yet
#[derive(Clone, Debug)]
pub struct Written {
    /// The file
    pub bytes: Vec<u8>,
    /// What the format library says about its own part of the file
    pub losses: Vec<archive::Loss>,
}

/// A recipe in two parts, by who writes them
struct Split<'a> {
    /// Sketches and the extrusions that make the bodies
    base: Vec<&'a Step>,
    /// The steps that change a body
    items: Vec<&'a Step>,
    /// The sizes that the items own
    own: BTreeSet<SizeId>,
}

impl<'a> Split<'a> {
    fn of(recipe: &'a Recipe) -> Result<Self> {
        let is_base = |step: &&Step| matches!(step, Step::Sketch(_) | Step::Extrude { .. });
        let mut base: Vec<_> = recipe.steps().collect();
        let first = base.iter().position(|step| !is_base(step));
        let items = base.split_off(first.unwrap_or(base.len()));
        ensure!(
            !items.iter().any(is_base),
            "a sketch or body after a step that changes a body cannot be stored in its place"
        );
        let sketches = base.iter().filter_map(|step| match step {
            Step::Sketch(id) => Some(recipe.sketch_of(*id)),
            _ => None,
        });
        // a size that something else needs first belongs to nobody
        let mut shared: BTreeSet<SizeId> = sketches
            .flat_map(|sketch| sketch.all_rules())
            .filter_map(|rule| rule.size())
            .collect();
        shared.extend(base.iter().filter_map(|step| step.size()));
        shared.extend(recipe.sizes().flat_map(|(_, size)| size.formula().sizes()));
        // the start of a pocket from the top is computed from its depth
        shared.extend(items.iter().filter_map(|step| match step {
            Step::Pocket {
                from: From::Top,
                depth,
                ..
            } => Some(*depth),
            _ => None,
        }));
        let own = items.iter().filter_map(|step| step.size());
        let own = own.filter(|id| !shared.contains(id)).collect();
        Ok(Self { base, items, own })
    }
}

/// Writes a recipe as a file
pub fn write(
    recipe: &Recipe,
    built: &feruscad_files::parametric::RebuiltBody,
    start: usize,
) -> Result<Written> {
    let shapes = states(recipe, Tolerance::STANDARD)?;
    ensure!(
        shapes.len() + start == built.stage_count(),
        "wrong number of steps"
    );
    for (index, state) in shapes.iter().enumerate() {
        let stage = built
            .stage_solid(index + start)
            .ok_or_eyre("missing stage")?;
        super::verify::same(stage, &state[0]).wrap_err(Stage(index))?;
    }
    encode(recipe, &shapes)
}

pub(super) fn encode(recipe: &Recipe, shapes: &[Vec<Shape>]) -> Result<Written> {
    let split = Split::of(recipe)?;
    let bodies = recipe.bodies().len();
    let (base, later) = shapes.split_at(bodies);
    let first = base.last().ok_or_eyre("no step makes a body")?;
    let sizes: BTreeSet<SizeId> = recipe
        .sizes()
        .map(|(id, _)| id)
        .filter(|id| !split.own.contains(id))
        .collect();
    let passed_names: BTreeSet<String> = sizes
        .iter()
        .map(|&id| recipe.named(id).name().to_ascii_lowercase())
        .collect();
    for (now, start) in later.iter().flat_map(|state| state.iter().zip(first)) {
        check_room(start.bounds(), now.bounds())?;
    }
    let ir = lower(recipe, &split.base, &sizes, first)?;
    let (bytes, losses) = archive::library_file(&ir)?;

    let mut package = Package::read(&bytes)?;
    let (path, mut segment) = Segment::of(&package, "Design")?;
    repair(&mut segment)?;
    names::free_reserved(&mut segment, &passed_names, recipe.taken())?;
    let equation = |name: &str| {
        recipe
            .find(name)
            .filter(|id| sizes.contains(id))
            .map(|id| recipe.equation(id))
    };
    set_equations(&mut segment, equation)?;

    if !split.items.is_empty() {
        let mut work = Work::open(recipe, &split, segment, &package)?;
        for (index, (step, state)) in split.items.iter().zip(later).enumerate() {
            work.add(step, state).wrap_err(Stage(bodies + index))?;
        }
        segment = work.finish(&mut package)?;
    }
    names::fill(&mut segment)?;
    super::neutral_assets(&mut segment)?;
    plain::rewrite(&mut segment, "Design")?;
    segment.ensure_migrators(DESIGN_MIGRATORS)?;
    segment.put(&mut package, &path)?;
    let (path, mut browser) = Segment::of(&package, "Browser")?;
    plain::rewrite(&mut browser, "Browser")?;
    browser.ensure_migrators(BROWSER_MIGRATORS)?;
    browser.put(&mut package, &path)?;
    if let Ok((path, mut act)) = Segment::of(&package, "ACT") {
        act.ensure_migrators(ACT_MIGRATORS)?;
        act.put(&mut package, &path)?;
    }
    sign(&mut package)?;
    Ok(Written {
        bytes: package.write()?,
        losses,
    })
}

pub(super) const DESIGN_MIGRATORS: &[(&str, u32)] =
    &[("Application", 9), ("Server", 7), ("VolField", 7)];
pub(super) const BROWSER_MIGRATORS: &[(&str, u32)] = &[("Application", 2), ("Server", 2)];
pub(super) const ACT_MIGRATORS: &[(&str, u32)] = &[("Application", 1), ("Server", 1)];

/// Signs every stream of solids before packing
pub(super) fn sign(package: &mut Package) -> Result<()> {
    for ending in [".smb", ".smbh"] {
        let name = one(package, ending)?.to_owned();
        let mut stream = Stream::read(package.get(&name)?)?;
        plain::sign(&mut stream.head);
        package.set(&name, stream.write()?)?;
    }
    Ok(())
}

/// The format library gives the curves around a region the wrong ancestor. All 244 reference files
/// with such records have another one
fn repair(segment: &mut Segment) -> Result<()> {
    let ancestor = item::CURVES
        .inner()
        .ok_or_eyre("the curves have no ancestor")?;
    let all = segment.all_of(item::CURVES.guid()).into_iter();
    for id in all.map(|record| record.id).collect::<Vec<_>>() {
        segment.set_inner(id, &ancestor)?;
    }
    Ok(())
}

/// The file keeps a box around each body in many places, which were filled in for the first one
fn check_room(first: Bounds, now: Bounds) -> Result<()> {
    let is_same = |a: V3, b: V3| (a - b).len() < SPECK * CM;
    ensure!(
        is_same(first.low, now.low) && is_same(first.high, now.high),
        "a step that changes the room of a body cannot be stored"
    );
    Ok(())
}

/// A body of the recipe in the records of the file
struct Held {
    index: BodyIndex,
    /// The first lasting number of the extrusion that made it
    identity: u64,
}

/// The steps of a file while they are added
struct Work<'a> {
    recipe: &'a Recipe,
    own: &'a BTreeSet<SizeId>,
    stored: BTreeSet<SizeId>,
    design: Design,
    sketches: Vec<Drawn>,
    head: Head,
    bodies: Vec<Held>,
    states: Vec<Vec<Solid>>,
}

impl<'a> Work<'a> {
    fn open(
        recipe: &'a Recipe,
        split: &'a Split,
        segment: Segment,
        package: &Package,
    ) -> Result<Self> {
        let mut design = Design::open(segment, recipe.taken().clone())?;
        let sketches = design.sketches()?;
        let stream = Stream::read(package.get(one(package, ".smbh")?)?)?;
        let mut left = Solid::named(&stream)?;
        let mut bodies = Vec::new();
        let mut solids = Vec::new();
        for (index, identity, key) in design.bodies() {
            let mut solid = Solid::take(&mut left, identity)?;
            solid.key_body(identity, key)?;
            solids.push(solid);
            bodies.push(Held { index, identity });
        }
        ensure!(
            left.is_empty() && bodies.len() == recipe.bodies().len(),
            "the file has {} bodies for {} extrusions",
            left.len() + solids.len(),
            recipe.bodies().len()
        );
        Ok(Self {
            recipe,
            own: &split.own,
            stored: BTreeSet::new(),
            design,
            sketches,
            head: stream.head,
            bodies,
            // each extrusion adds one body to those before it
            states: (1..=solids.len()).map(|n| solids[..n].to_vec()).collect(),
        })
    }

    fn drawn(&self, sketch: SketchId) -> Result<Drawn> {
        let drawn = self.sketches.get(sketch.index());
        Ok(drawn.ok_or_eyre("the file lacks a sketch")?.clone())
    }

    /// A length with its name for the first step that uses it, and as a formula for the others
    fn size(&mut self, id: SizeId) -> Result<parameter::Formula> {
        let value = self.recipe.length(id)?.mm() / CM;
        let name = self.recipe.named(id).name().to_owned();
        let is_owner = self.own.contains(&id) && self.stored.insert(id);
        let (name, equation) = if is_owner {
            (Some(name), self.recipe.equation(id))
        } else {
            (None, name)
        };
        Ok(parameter::Formula {
            name,
            equation,
            value,
            unit: Unit::Length,
        })
    }

    /// Where a pocket starts and how far it goes
    fn depth(&mut self, step: &Step) -> Result<Depth> {
        let Step::Pocket {
            body, from, depth, ..
        } = *step
        else {
            bail!("{step:?} is no pocket");
        };
        let from = match from {
            From::Sketch => None,
            From::Top => {
                let height = self.recipe.body(body).1;
                let start = Formula::Size(height).both(Sign::Minus, Formula::Size(depth));
                let value = self.recipe.length(height)?.mm() - self.recipe.length(depth)?.mm();
                Some(parameter::Formula {
                    name: None,
                    equation: self.recipe.words(&start),
                    value: value / CM,
                    unit: Unit::Length,
                })
            }
        };
        Ok(Depth {
            from,
            along: self.size(depth)?,
        })
    }

    fn add(&mut self, step: &Step, state: &[Shape]) -> Result<()> {
        let mut now = self.states.last().ok_or_eyre("no body is there")?.clone();
        let body = step.body().ok_or_eyre("a sketch changes no body")?;
        let place = body.index();
        let (Some(before), Some(shape), Some(held)) =
            (now.get(place), state.get(place), self.bodies.get(place))
        else {
            bail!("a step changes a body that is not there");
        };
        let target = held.index;
        let mut next = Solid::bare(&stream_of(shape)?)?;
        let mut left = next.inherit(before)?;
        match step {
            Step::Pocket { sketch, .. } => {
                let (drawn, depth) = (self.drawn(*sketch)?, self.depth(step)?);
                let around = pocket_loop(self.recipe.sketch_of(*sketch))?;
                let ids = self.curves(*sketch, &drawn, &around)?;
                let made = self.design.cut(target, &drawn, &ids, &depth)?;
                self.pocket(&mut next, &mut left, step, &ids, made)?;
            }
            Step::Hole {
                sketch,
                center,
                diameter,
                ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let point = self.point(*sketch, &drawn, *center)?;
                let tip = parameter::Formula {
                    name: None,
                    equation: format!("{TIP} deg"),
                    value: TIP.to_radians(),
                    unit: Unit::Angle,
                };
                let drill = Drill {
                    diameter: self.size(*diameter)?,
                    tip,
                };
                let made = self.design.hole(target, &drawn, point, &drill)?;
                let place = self.recipe.sketch_of(*sketch).place(*center);
                let wall = Wall::Round {
                    at: place.map(|mm| mm / CM),
                    radius: drill.diameter.value / 2.0,
                };
                name_wall(&mut next, &mut left, &wall, FIRST_WALL, made)?;
            }
            Step::Fillet {
                corners, radius, ..
            } => {
                let size = self.size(*radius)?;
                let (picked, corners) = self.edges(body, corners)?;
                let made = self.design.fillet(target, &picked, &size)?;
                for (number, corner) in corners.iter().enumerate() {
                    let (ends, _) = corner.round(size.value * CM)?;
                    let wall = Wall::Between(ends.map(|end| end.map(|mm| mm / CM)));
                    name_wall(&mut next, &mut left, &wall, number + 1, made)?;
                }
            }
            Step::Chamfer { corners, size, .. } => {
                let size = self.size(*size)?;
                let far = size.value * CM;
                let (picked, corners) = self.edges(body, corners)?;

                let made = self.design.chamfer(target, &picked, &size)?;
                for (number, corner) in corners.iter().enumerate() {
                    let wall = Wall::Between(corner.beside(far)?.map(|end| end.map(|mm| mm / CM)));
                    name_wall(&mut next, &mut left, &wall, number + 1, made)?;
                }
            }
            Step::Sketch(_) | Step::Extrude { .. } => bail!("{step:?} changes no body"),
        }
        ensure!(
            left.is_empty(),
            "a step made {} faces that nothing explains",
            left.len()
        );
        now[place] = next;
        self.states.push(now);
        Ok(())
    }

    /// Names the faces of a pocket, and links the edges on the plane that it starts from to their
    /// curves
    fn pocket(
        &self,
        next: &mut Solid,
        left: &mut Vec<usize>,
        step: &Step,
        ids: &[u64],
        made: Made,
    ) -> Result<()> {
        let sketch = step.sketch().ok_or_eyre("a pocket has no sketch")?;
        let sketch = self.recipe.sketch_of(sketch);
        let around = pocket_loop(sketch)?;
        let mut walls = Vec::new();
        for (number, &curve) in around.iter().enumerate() {
            let wall = Wall::of(sketch, curve);
            let name = name_wall(next, left, &wall, FIRST_WALL + number, made)?;
            walls.push(name);
        }
        let name_level = |next: &mut Solid, left: &mut Vec<usize>, token, high: f64, up| {
            let face = level(next, left, high / CM, up)?;
            let name = FaceName::new(token, made.identity)?;
            next.name_face(face, &name)?;
            left.retain(|&other| other != face);
            Ok::<_, eyre::Report>(name)
        };
        // the start of a pocket lies on the plane of its sketch, or on its own floor
        let start = match Reach::of(self.recipe, step)? {
            Reach::Down { floor, .. } => name_level(next, left, START, floor, true)?,
            Reach::Up(floor) => {
                name_level(next, left, END, floor, false)?;
                bottom(next)?
            }
            Reach::Through(_) => bottom(next)?,
        };
        for (wall, &id) in walls.iter().zip(ids) {
            next.link_edges([wall, &start], id, false)?;
        }
        Ok(())
    }

    /// The lasting numbers of some curves in the file, which draws them in the order of the recipe
    fn curves(&self, sketch: SketchId, drawn: &Drawn, wanted: &[CurveId]) -> Result<Vec<u64>> {
        let own = self.recipe.sketch_of(sketch);
        ensure!(
            own.curves().count() == drawn.curves.len(),
            "the file has {} curves in a sketch",
            drawn.curves.len()
        );
        let ids = wanted.iter().map(|id| {
            let found = &drawn.curves[id.index()];
            let is_near = |a: [f64; 2], point: PointId| {
                let b = own.place(point);
                (0..2).all(|i| (a[i] - b[i] / CM).abs() < MEET)
            };
            let is_same = match (own.curve_of(*id), found.form) {
                (Curve::Line { start, end }, Form::Line([a, b])) => {
                    is_near(a.at, start) && is_near(b.at, end)
                }
                (Curve::Circle { center, .. }, Form::Circle(middle)) => is_near(middle.at, center),
                _ => false,
            };
            ensure!(is_same, "curve {} is another one in the file", id.index());
            Ok(found.id)
        });
        ids.collect()
    }

    fn point(&self, sketch: SketchId, drawn: &Drawn, point: PointId) -> Result<u64> {
        let place = self.recipe.sketch_of(sketch).place(point).map(|mm| mm / CM);
        let is_there =
            |p: &&super::structure::design::Point| is_near([p.at[0], p.at[1]], place, SPECK);
        let found: Vec<_> = drawn.points.iter().filter(is_there).collect();
        match found.as_slice() {
            [one] => Ok(one.tag),
            _ => bail!("the file has {} points at {place:?}", found.len()),
        }
    }

    /// Edges by the names of the faces around them, which stay the same when a size changes
    fn edges(&self, body: BodyId, corners: &[PointId]) -> Result<(Vec<Picked>, Vec<Corner>)> {
        let mut picked = Vec::new();
        let mut found = Vec::new();
        // the state after the extrusion that made the body
        let block = self.states.get(body.index()).and_then(|all| all.last());
        let block = block.ok_or_eyre("the body is not there")?;
        let identity = self.bodies[body.index()].identity;
        for &corner in corners {
            let corner = Corner::of(self.recipe, body, corner)?;
            let [from, to] = corner.edge().map(|p| [p.x / CM, p.y / CM, p.z / CM]);
            let edge = block.edge_between(from, to)?;
            let step = i64::try_from(identity)?;
            ensure!(
                edge.sides.iter().chain(&edge.ends).all(|f| f.step == step),
                "an edge lies between two steps"
            );
            picked.push(Picked {
                recipe: EdgeRecipe {
                    made_by: identity,
                    sides: edge.sides.map(|f| f.token),
                    ends: edge.ends.map(|f| f.token),
                },
                from,
                along: [to[0] - from[0], to[1] - from[1], to[2] - from[2]],
            });
            found.push(corner);
        }
        Ok((picked, found))
    }

    fn finish(self, package: &mut Package) -> Result<Segment> {
        let last = self.states.last().ok_or_eyre("no body is left")?;
        let sizes = last.iter().map(Solid::size);
        let parts = sizes.map(|(faces, edges)| faces + edges).sum();
        let stream = history(&self.head, &self.states)?;
        let plain = one(package, ".smb")?.to_owned();
        let head = Stream::read(package.get(&plain)?)?.head;
        package.set(&plain, Solid::plain(last, &head)?.write()?)?;
        let steps = one(package, ".smbh")?.to_owned();
        package.set(&steps, stream.write()?)?;
        self.design.close(parts)
    }
}

fn one<'a>(package: &'a Package, ending: &str) -> Result<&'a str> {
    match package.find("Breps.BlobParts", ending)[..] {
        [one] => Ok(one),
        ref all => bail!("{} streams end with {ending}", all.len()),
    }
}

/// The stream of a finished solid, from the format library
fn stream_of(shape: &Shape) -> Result<Stream> {
    let package = Package::read(&archive::library_file(&body_of(shape)?)?.0)?;
    Stream::read(package.get(one(&package, ".smbh")?)?)
}

fn is_near(a: [f64; 2], b: [f64; 2], speck: f64) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() < speck)
}

/// An upright face by where it has to be, in cm
enum Wall {
    /// All around an axis
    Round { at: [f64; 2], radius: f64 },
    /// From one upright edge to another
    Between([[f64; 2]; 2]),
}

impl Wall {
    /// The wall that a curve of a sketch makes
    fn of(sketch: &super::recipe::Sketch, curve: CurveId) -> Self {
        let place = |point| sketch.place(point).map(|mm| mm / CM);
        match sketch.curve_of(curve) {
            Curve::Circle { center, radius } => Self::Round {
                at: place(center),
                radius: radius.mm() / CM,
            },
            Curve::Line { start, end } => Self::Between([start, end].map(place)),
        }
    }

    fn is_at(&self, solid: &Solid, face: usize, surface: &Surface) -> Result<bool> {
        Ok(match (self, surface) {
            (
                Self::Round { at, radius },
                Surface::Cylinder {
                    at: b, radius: r, ..
                },
            ) => is_near(*at, [b[0], b[1]], SPECK) && (radius - r).abs() < SPECK,
            (Self::Between(ends), Surface::Plane { .. } | Surface::Cylinder { .. }) => {
                let corners = solid.corners(face)?;
                let is_at =
                    |corner: &[f64; 3], end: &[f64; 2]| is_near([corner[0], corner[1]], *end, MEET);
                // both ends have a corner, and no corner is anywhere else
                ends.iter()
                    .all(|end| corners.iter().any(|corner| is_at(corner, end)))
                    && corners
                        .iter()
                        .all(|corner| ends.iter().any(|end| is_at(corner, end)))
            }
            _ => false,
        })
    }
}

/// Names the only new face at a place after its number in the step
fn name_wall(
    solid: &mut Solid,
    left: &mut Vec<usize>,
    wall: &Wall,
    number: usize,
    made: Made,
) -> Result<FaceName> {
    let mut found = Vec::new();
    for (face, surface) in solid.faces()? {
        if left.contains(&face) && wall.is_at(solid, face, &surface)? {
            found.push(face);
        }
    }
    let &[face] = found.as_slice() else {
        bail!("{} new faces are at one place of a step", found.len());
    };
    left.retain(|&other| other != face);
    let name = FaceName::new(number, made.identity)?;
    solid.name_face(face, &name)?;
    Ok(name)
}

/// The only new flat face at a height in cm that looks up or down
fn level(solid: &Solid, left: &[usize], high: f64, is_up: bool) -> Result<usize> {
    let mut found = Vec::new();
    for (face, surface) in solid.faces()? {
        if left.contains(&face) && is_level(&surface, high, is_up) {
            found.push(face);
        }
    }
    match found[..] {
        [one] => Ok(one),
        _ => bail!("a pocket has {} floors", found.len()),
    }
}

fn is_level(surface: &Surface, high: f64, is_up: bool) -> bool {
    matches!(surface, Surface::Plane { at, normal }
        if (at[2] - high).abs() < SPECK && if is_up { normal[2] > 0.5 } else { normal[2] < -0.5 })
}

/// The face on the plane of the sketches that looks down
fn bottom(solid: &Solid) -> Result<FaceName> {
    for (face, surface) in solid.faces()? {
        if is_level(&surface, 0.0, false) {
            return solid.face_name(face)?.ok_or_eyre("the bottom has no name");
        }
    }
    bail!("the solid has no bottom")
}

/// The kind of a step in the words of the timeline
pub fn kind(step: &Step) -> &'static str {
    match step {
        Step::Sketch(_) => "Sketch",
        Step::Extrude { .. } | Step::Pocket { .. } => "Extrude",
        Step::Hole { .. } => "Hole",
        Step::Fillet { .. } => "Fillet",
        Step::Chamfer { .. } => "Chamfer",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        formula::Kind,
        recipe::{Along, Part, Rule, Sketch},
        structure::kernel::{Entity, Token, name, values},
    };
    use super::*;

    fn slab() -> Result<Recipe> {
        let mut recipe = Recipe::default();
        let mut size = |name, mm| recipe.add_size(name, Formula::amount(mm, Kind::Length)?);
        let [width, tall, height] = [size("width", 60.)?, size("tall", 40.)?, size("high", 6.)?];
        let mut base = Sketch::default();
        let [a, b, c, d] =
            [[0., 0.], [60., 0.], [60., 40.], [0., 40.]].map(|[x, y]| base.point(x, y));
        let [ab, bc, cd, da] = base.polygon([a, b, c, d]);
        base.rules([
            Rule::Coincident(Part::Origin, Part::Point(a)),
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, width),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, tall),
        ]);
        let base = recipe.sketch(base)?;
        recipe.extrude(base, height)?;
        Ok(recipe)
    }

    /// Stores the first straight edge as a spline between the same ends that runs from 0 to 1, the
    /// way the format library does, so both the curve and the edge differ from the straight one
    fn bend_first_edge(stream: &mut Stream) -> Result<()> {
        let edge = stream.entities.iter_mut().find(|e| name(e) == "edge");
        let [.., Token::Real(edge_end), _, Token::Ref(line), _, _] =
            edge.ok_or_eyre("no edge")?.as_mut_slice()
        else {
            bail!("another form of edge");
        };
        let (end, line) = (std::mem::replace(edge_end, 1.0), usize::try_from(*line)?);
        let edge = &mut stream.entities[line];
        let [
            _,
            _,
            owner,
            id,
            next,
            Token::Place(from),
            Token::Way(way),
            ..,
        ] = edge.as_slice()
        else {
            bail!("another straight edge: {edge:?}");
        };
        let to = [0, 1, 2].map(|i| from[i] + end * way[i]);
        let mut curve = vec![
            Token::Base("intcurve".into()),
            Token::Name("curve".into()),
            owner.clone(),
            id.clone(),
            next.clone(),
            Token::Is(false),
            Token::Name("nubs".into()),
            Token::Int(1),
            Token::Choice(0),
            Token::Int(2),
            Token::Real(0.0),
            Token::Int(1),
            Token::Real(1.0),
            Token::Int(1),
        ];
        curve.extend(from.iter().chain(&to).map(|&at| Token::Real(at)));
        *edge = curve;
        Ok(())
    }

    #[test]
    fn editable_history_wraps_the_bare_splines_of_all_states() -> Result<()> {
        let recipe = slab()?;
        let shapes = states(&recipe, Tolerance::STANDARD)?;
        let split = Split::of(&recipe)?;
        let sizes = recipe.sizes().map(|(id, _)| id).collect();
        let ir = lower(&recipe, &split.base, &sizes, &shapes[0])?;
        let (bytes, _) = archive::library_file(&ir)?;
        for is_bent_first in [true, false] {
            let mut package = Package::read(&bytes)?;
            let (_, segment) = Segment::of(&package, "Design")?;
            let mut work = Work::open(&recipe, &split, segment, &package)?;
            let straight = Stream::read(package.get(one(&package, ".smbh")?)?)?;
            let mut bent = straight.clone();
            bend_first_edge(&mut bent)?;
            work.states = [&bent, &straight]
                .map(Solid::named)
                .into_iter()
                .collect::<Result<_>>()?;
            if !is_bent_first {
                work.states.reverse();
            }
            work.finish(&mut package)?;

            let read = |package: &Package, ending| -> Result<Vec<Entity>> {
                Ok(Stream::read(package.get(one(package, ending)?)?)?.entities)
            };
            let finished = [".smb", ".smbh"].map(|ending| read(&package, ending));
            let expected = [(!is_bent_first, 12), (true, 13)];
            for (entities, (is_bent, edge_count)) in finished.iter().zip(expected) {
                let entities = entities.as_ref().map_err(|e| eyre::eyre!("{e:#}"))?;
                let edges = entities.iter().filter(|e| name(e) == "edge");
                let uses: Vec<_> = edges.map(|e| values(e)[7].clone()).collect();
                assert_eq!(uses.len(), edge_count, "twelve edges and one older version");
                assert!(
                    uses.iter().all(|u| matches!(u, Token::Ref(0..))),
                    "{uses:?}"
                );
                let curves = entities
                    .iter()
                    .filter(|e| name(e).ends_with("intcurve-curve"));
                let curves: Vec<_> = curves.collect();
                assert_eq!(curves.len(), usize::from(is_bent));
                for curve in curves {
                    let wrapper = [Token::Open, Token::Name("exact_int_cur".into())];
                    assert!(curve.windows(2).any(|pair| pair == wrapper), "{curve:?}");
                    assert!(curve.ends_with(&[Token::Close, Token::Is(false), Token::Is(false)]));
                }
            }
            sign(&mut package)?;
            for (ending, before) in [".smb", ".smbh"].into_iter().zip(finished) {
                assert_eq!(
                    read(&package, ending)?,
                    before?,
                    "signing changed the records"
                );
            }
        }
        Ok(())
    }
}
