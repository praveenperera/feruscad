//! Writes a recipe as a file with every step in effect
//!
//! The format library writes sketches, dimensions and the first solid.
//! The record writer adds the later steps with their inputs and faces

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use super::structure::design::loft::Section;
use super::structure::design::{
    Around, Axis, BodyIndex, Depth, Design, Drill, Form, Made, Picked, Repeated, Sketch as Drawn,
};
use super::structure::item::{self, EdgeRecipe, Joining};
use super::structure::kernel::{Head, Stream};
use super::structure::names;
use super::structure::package::Package;
use super::structure::parameter::{self, Unit, set_equations};
use super::structure::segment::Segment;
use super::structure::solid::{FaceName, Solid, has_ball_seam, history, open_balls};
use super::structure::{assets, plain, plane};
use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::Boolean;
use feruscad_kernel::{Affine, Placement, Solid as Shape, Tolerance, V3, v3};

use super::build::{Built, Corner, Cut, FIRST_WALL, MadeBy, Stage, pairs, pocket_loop, states};
use super::formula::{Formula, Kind};
use super::lower::{Faceted, bodies_of, lower};
use super::model::{Fit, Milestone};
use super::named::Names;
use super::recipe::{
    BodyId, Curve, CurveId, Part, PointId, Recipe, Rule, SizeId, Sketch, SketchId, Stated, Step,
};
use super::tolerance::{CM, SPECK, SPECK_CM};
use super::verify::Likeness;
use super::{Failure, Unsupported, archive};

/// How far a corner of a face may be off, in cm. The engine places corners between faces, so they
/// are less exact than the faces
const MEET: f64 = 1e-6;

/// The angle at the tip of a drill, in degrees. A hole through everything shows no tip, but its
/// step has to state one
pub const TIP: f64 = 118.0;

/// What the format library says when it puts a plane of its own below a sketch
const RAISED_SKETCH: &str = "writer.sketch-support-substituted";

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
    /// Sketches and the steps that make the bodies
    base: Vec<&'a Step>,
    /// The steps that change a body
    items: Vec<&'a Step>,
    /// The sizes that the items own
    own: BTreeSet<SizeId>,
}

impl<'a> Split<'a> {
    fn of(recipe: &'a Recipe) -> Self {
        let base: Vec<_> = recipe.base().collect();
        let items: Vec<_> = recipe.items().map(|(step, _)| step).collect();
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
        let stated = base.iter().chain(&items).flat_map(|step| step.stated());
        shared.extend(stated.flat_map(|amount| amount.formula().sizes()));
        let own = items.iter().filter_map(|step| step.size());
        let own = own.filter(|id| !shared.contains(id)).collect();
        Self { base, items, own }
    }
}

/// Writes a recipe as a file, after a look at the solids that it has to give on the way. Gives the
/// body that the file has to hold too, which is the one of the source if both are the same
pub fn write(recipe: &Recipe, milestones: &[Milestone]) -> Result<(Written, Shape), Failure> {
    let is_faceted = |written: &Result<_, Failure>| matches!(written, Err(Failure::Refused(why)) if why.downcast_ref::<Faceted>().is_some());
    let coarse = drawn(recipe, milestones, Tolerance::STANDARD);
    if !is_faceted(&coarse) {
        return coarse;
    }
    // the engine finds exact edges between facets. Where faces meet at a small angle, only finer
    // facets show which edges are there
    for [chord, degrees] in FINER {
        let facets = Tolerance::new(chord, degrees);
        let facets = facets.map_err(|error| Failure::of_records(error.into()))?;
        let written = drawn(recipe, milestones, facets);
        if !is_faceted(&written) {
            return written;
        }
    }
    coarse
}

/// The chords in mm and turns in degrees of the facets to try after the standard ones
pub(super) const FINER: [[f64; 2]; 2] = [[0.003, 4.0], [0.005, 5.0]];

fn drawn(
    recipe: &Recipe,
    milestones: &[Milestone],
    facets: Tolerance,
) -> Result<(Written, Shape), Failure> {
    let built = states(recipe, facets).map_err(Failure::Refused)?;
    let body = body_of(&built, milestones, facets).map_err(Failure::of_records)?;
    let written = encode(recipe, &built).map_err(Failure::of_records)?;
    Ok((written, body))
}

/// The body that the steps leave, after a look at each state that the source has too
fn body_of(built: &Built, milestones: &[Milestone], facets: Tolerance) -> Result<Shape> {
    let mut last = None;
    for milestone in milestones {
        let state = built.states().get(milestone.after);
        let solid = state.and_then(|bodies| bodies.get(milestone.body.index()));
        let solid = solid.ok_or_eyre("missing stage")?;
        let source = &milestone.solid;
        let likeness = match milestone.fit {
            Fit::Exact => super::verify::likeness(source, solid),
            Fit::Within(mm) => super::verify::close(source, solid, mm).map(|()| Likeness::Facets),
        };
        last = Some(match likeness.wrap_err(Stage(milestone.stage))? {
            Likeness::Same if facets == Tolerance::STANDARD => source,
            Likeness::Same | Likeness::Facets => solid,
        });
    }
    Ok(last.ok_or_eyre("no body to compare")?.clone())
}

pub(super) fn encode(recipe: &Recipe, built: &Built) -> Result<Written> {
    recipe.check_is_for_file()?;
    let split = Split::of(recipe);
    let ground = on_ground(recipe, built)?;
    let sizes: BTreeSet<SizeId> = recipe
        .sizes()
        .map(|(id, _)| id)
        .filter(|id| !split.own.contains(id))
        .collect();
    let passed_names: BTreeSet<String> = sizes
        .iter()
        .map(|&id| recipe.named(id).name().to_ascii_lowercase())
        .collect();
    let ir = lower(recipe, &split.base, &sizes, &ground)?;
    let (bytes, mut losses) = archive::library_file(&ir)?;
    // the plane below a raised sketch is one of the recipe, and gets its equation here
    losses.retain(|loss| loss.code != RAISED_SKETCH);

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
    let levels = split.base.iter().filter_map(|step| match step {
        Step::Plane { level, .. } => Some(recipe.words(level.formula())),
        _ => None,
    });
    plane::set_distances(&mut segment, &levels.collect::<Vec<_>>())?;

    // the history of the format library has no start above the ground, and gives a whole ball a seam
    let mut is_own = split.base.iter().any(|step| step.start().is_some());
    for ending in [".smb", ".smbh"] {
        for path in package.find("Breps.BlobParts", ending) {
            is_own |= has_ball_seam(&Stream::read(package.get(path)?)?)?;
        }
    }
    if is_own || !split.items.is_empty() {
        let mut work = Work::open(recipe, &split, segment, &package, built, &ground)?;
        for (item, (step, source)) in recipe.items().enumerate() {
            work.add(item, step).wrap_err(Stage(source.stage))?;
        }
        segment = work.finish(&mut package)?;
    }
    names::fill(&mut segment)?;
    segment.put(&mut package, &path)?;
    finished(package, losses, |_| Ok(()))
}

/// Writes a design that has sizes and no step
pub(super) fn sizes_alone(recipe: &Recipe) -> Result<Written> {
    // the library writes a design in this form only when it has a body
    let mut disk = recipe.clone();
    let names = (0..).map(|number| format!("disk_{number}"));
    let mut names = names.filter(|name| !disk.taken().contains(name));
    let name = names.next().unwrap_or_default();
    drop(names);
    let radius = disk.add_size(&name, Formula::amount(CM, Kind::Length)?)?;
    let mut sketch = Sketch::default();
    let center = sketch.point(0.0, 0.0);
    let circle = sketch.curve(Curve::Circle {
        center,
        radius: disk.length(radius)?,
    });
    sketch.rules([
        Rule::Coincident(Part::Origin, Part::Point(center)),
        Rule::Radius(circle, radius),
    ]);
    let sketch = disk.sketch(sketch)?;
    disk.extrude(sketch, None, radius)?;
    encode(&disk, &states(&disk, Tolerance::STANDARD)?)
}

/// Brings the segments and the solids of a package of the format library into the form that Fusion
/// opens
pub(super) fn finished(
    mut package: Package,
    losses: Vec<archive::Loss>,
    prepare: impl Fn(&mut Stream) -> Result<()>,
) -> Result<Written> {
    let (path, mut design) = Segment::of(&package, "Design")?;
    assets::neutralize(&mut design)?;
    plain::rewrite(&mut design, "Design")?;
    design.state_migrators(&[("Application", 9), ("Server", 7), ("VolField", 7)])?;
    design.put(&mut package, &path)?;
    let (path, mut browser) = Segment::of(&package, "Browser")?;
    plain::rewrite(&mut browser, "Browser")?;
    browser.state_migrators(&[("Application", 2), ("Server", 2)])?;
    browser.put(&mut package, &path)?;
    if let Some((path, mut act)) = Segment::find(&package, "ACT")? {
        act.state_migrators(&[("Application", 1), ("Server", 1)])?;
        act.put(&mut package, &path)?;
    }
    sign(&mut package, prepare)?;
    Ok(Written {
        bytes: package.write()?,
        losses,
    })
}

/// The new bodies as if each extrusion started on its sketch, the way that the format library
/// writes them
fn on_ground(recipe: &Recipe, built: &Built) -> Result<Vec<Shape>> {
    let new = built.states().first().ok_or_eyre("no step makes a body")?;
    let makers = recipe.base().filter(|step| step.made().is_some());
    let bodies = makers.zip(new).map(|(step, solid)| {
        let low = step.start().map_or(0.0, Stated::value);
        Ok(if low == 0.0 {
            solid.clone()
        } else {
            solid.moved(Affine::shift(v3(0.0, 0.0, -low)))?
        })
    });
    bodies.collect()
}

/// Signs every stream of solids before packing
fn sign(package: &mut Package, prepare: impl Fn(&mut Stream) -> Result<()>) -> Result<()> {
    let names = [".smb", ".smbh"].map(|ending| package.find("Breps.BlobParts", ending));
    let names: Vec<_> = names.concat().into_iter().map(str::to_owned).collect();
    for name in names {
        let mut stream = Stream::read(package.get(&name)?)?;
        plain::sign(&mut stream.head)?;
        prepare(&mut stream)?;
        open_balls(&mut stream).wrap_err_with(|| name.clone())?;
        let written = stream.write().wrap_err_with(|| name.clone())?;
        package.set(&name, written)?;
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

/// A body of the recipe in the records of the file
struct Held {
    index: BodyIndex,
    /// The first lasting number of the extrusion that made it
    identity: u64,
}

/// The steps of a file while they are added
struct Work<'a> {
    recipe: &'a Recipe,
    built: &'a Built,
    /// The new bodies before those above the ground went up
    ground: &'a [Shape],
    own: &'a BTreeSet<SizeId>,
    stored: BTreeSet<SizeId>,
    design: Design,
    sketches: Vec<Drawn>,
    head: Head,
    bodies: Vec<Held>,
    names: Names,
    /// What each item so far made
    items: Vec<Made>,
    states: Vec<Vec<Solid>>,
}

impl<'a> Work<'a> {
    fn open(
        recipe: &'a Recipe,
        split: &'a Split,
        segment: Segment,
        package: &Package,
        built: &'a Built,
        ground: &'a [Shape],
    ) -> Result<Self> {
        let mut design = Design::open(segment, recipe.taken().clone())?;
        let sketches = design.sketches()?;
        let stream = Stream::read(package.get(one(package, ".smbh")?)?)?;
        let mut left = Solid::named(&stream)?;
        let (mut bodies, mut solids, mut names) = (Vec::new(), Vec::new(), Names::default());
        let made: Vec<_> = design.bodies().collect();
        ensure!(
            made.len() == recipe.bodies().len() && left.len() == made.len(),
            "the file has {} bodies for {} steps that make one",
            left.len(),
            recipe.bodies().len()
        );
        let new = built.states().first().ok_or_eyre("no step makes a body")?;
        let makers = split.base.iter().filter(|step| step.made().is_some());
        for ((((index, identity, key), step), low), high) in
            made.into_iter().zip(makers).zip(ground).zip(new)
        {
            let mut solid = Solid::take(&mut left, identity)?;
            solid.key_body(identity, key)?;
            names.learn_all(&solid, low)?;
            if let Some(start) = step.start() {
                design.raise(index, &stated(recipe, start, Kind::Length))?;
                let mut raised = Solid::bare(&stream_of(high)?)?;
                names.give(&mut raised, high)?;
                raised.inherit(&solid)?;
                solid = raised;
            }
            solids.push(solid);
            bodies.push(Held { index, identity });
        }
        Ok(Self {
            recipe,
            built,
            ground,
            own: &split.own,
            stored: BTreeSet::new(),
            design,
            sketches,
            head: stream.head,
            bodies,
            names,
            items: Vec::new(),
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

    fn held(&self, body: BodyId) -> Result<&Held> {
        let held = self.bodies.get(body.index());
        held.ok_or_eyre("a step changes a body that is not there")
    }

    fn add(&mut self, item: usize, step: &Step) -> Result<()> {
        let mut now = self.states.last().ok_or_eyre("no body is there")?.clone();
        let body = step.body().ok_or_eyre("a sketch changes no body")?;
        let target = self.held(body)?.index;
        let mut copies = Vec::new();
        let made = match step {
            Step::Raised {
                sketch,
                start,
                depth,
                lean,
                op,
                ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let around = pocket_loop(self.recipe.sketch_of(*sketch))?;
                let ids = curve_numbers(self.recipe, *sketch, &drawn, &around)?;
                let start = start.as_ref();
                let lean = lean.as_ref();
                let depth = Depth {
                    from: start.map(|start| stated(self.recipe, start, Kind::Length)),
                    along: self.size(*depth)?,
                    lean: lean.map(|lean| stated(self.recipe, lean, Kind::Angle)),
                };
                self.design
                    .raised(target, &drawn, &ids, &depth, joining(*op))?
            }
            Step::Turned {
                sketch, axis, op, ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let around = pocket_loop(self.recipe.sketch_of(*sketch))?;
                let ids = curve_numbers(self.recipe, *sketch, &drawn, &around)?;
                let axis = Axis {
                    line: curve_numbers(self.recipe, *sketch, &drawn, &[*axis])?[0],
                    level: self.level(*sketch),
                };
                let op = joining(*op);
                self.design.turned(target, &drawn, &ids, axis, op)?
            }
            Step::Swept {
                sketch,
                corner,
                twist,
                ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let around = pocket_loop(self.recipe.sketch_of(*sketch))?;
                let ids = curve_numbers(self.recipe, *sketch, &drawn, &around)?;
                let path = self.edges(body, &[*corner])?.remove(0);
                let twist = stated(self.recipe, twist, Kind::Angle);
                self.design.swept(target, &drawn, &ids, &path, &twist)?
            }
            Step::Around {
                sketch,
                circle,
                count,
                turn,
                ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let own = self.recipe.sketch_of(*sketch);
                let Curve::Circle { center, radius } = own.curve_of(*circle) else {
                    bail!("a pattern goes around a circle");
                };
                let [x, y] = own.place(center).map(|mm| mm / CM);
                let around = Around {
                    circle: curve_numbers(self.recipe, *sketch, &drawn, &[*circle])?[0],
                    at: [x, y, self.level(*sketch)],
                    radius: radius.mm() / CM,
                };
                let repeated = Repeated {
                    count: count.count()?,
                    equation: stated(self.recipe, count, Kind::Number),
                    turn: turn
                        .as_ref()
                        .map_or_else(whole_turn, |turn| stated(self.recipe, turn, Kind::Angle)),
                };
                let seed = *self.items.last().ok_or_eyre("nothing to repeat")?;
                let pattern = self
                    .design
                    .around(target, seed, &drawn, around, &repeated)?;
                copies = pattern.copies;
                pattern.made
            }
            Step::Hole {
                sketch,
                center,
                diameter,
                ..
            } => {
                let drawn = self.drawn(*sketch)?;
                let point = point_tag(self.recipe, *sketch, &drawn, *center)?;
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
                self.design.hole(target, &drawn, point, &drill)?
            }
            Step::Fillet {
                corners, radius, ..
            } => {
                let size = self.size(*radius)?;
                let picked = self.edges(body, corners)?;
                self.design.fillet(target, &picked, &size)?
            }
            Step::Chamfer { corners, size, .. } => {
                let size = self.size(*size)?;
                let picked = self.edges(body, corners)?;
                self.design.chamfer(target, &picked, &size)?
            }
            Step::Loft { sections, op, .. } => {
                let pairs = pairs(self.recipe, *sections, Tolerance::STANDARD)?;
                let [low, high] = *sections;
                let drawn = [self.drawn(low)?, self.drawn(high)?];
                let around = |end: usize, id| {
                    let curves: Vec<_> = pairs.iter().map(|pair| pair[end]).collect();
                    curve_numbers(self.recipe, id, &drawn[end], &curves)
                };
                let sections = [
                    Section {
                        sketch: &drawn[0],
                        around: around(0, low)?,
                    },
                    Section {
                        sketch: &drawn[1],
                        around: around(1, high)?,
                    },
                ];
                self.design.lofted(target, sections, joining(*op))?
            }
            Step::Move { by, .. } => self.design.motion(target, rows(*by))?,
            Step::Combine { tool, op, .. } => {
                let used = self.held(*tool)?.index;
                let made = self.design.combine(target, used, joining(*op))?;
                self.names
                    .take_over(self.shape(item, *tool)?, made.identity)?;
                made
            }
            Step::Plane { .. } | Step::Sketch(_) | Step::Extrude { .. } | Step::Revolve { .. } => {
                bail!("{step:?} changes no body")
            }
        };
        for (part, by) in self.built.parts(item) {
            let name = match by {
                MadeBy::Own(number) => FaceName::new(number, made.identity)?,
                MadeBy::Copy { number, copy } => {
                    let seed = self.items.last().ok_or_eyre("nothing to repeat")?;
                    let copy = *copies.get(copy).ok_or_eyre("a copy has no number")?;
                    FaceName::new(number, seed.identity)?
                        .taken_over(made.identity)?
                        .taken_over(copy)?
                }
            };
            self.names.learn(part.clone(), name)?;
        }
        self.items.push(made);

        let shape = self.shape(item + 1, body)?;
        let mut next = Solid::bare(&stream_of(shape)?)?;
        self.names.give(&mut next, shape)?;
        next.inherit(&now[body.index()])?;
        match step {
            Step::Combine { tool, .. } => next.absorb(&now[tool.index()], made.identity)?,
            Step::Raised { sketch, .. } => self.link_walls(&mut next, step, *sketch, made)?,
            _ => {}
        }
        now[body.index()] = next;
        self.states.push(now);
        Ok(())
    }

    /// A body before the step with a number that changes one
    fn shape(&self, item: usize, body: BodyId) -> Result<&'a Shape> {
        let state = self.built.states().get(item);
        let shape = state.and_then(|bodies| bodies.get(body.index()));
        shape.ok_or_eyre("a body was not built")
    }

    /// Links the edges on the level where an extrusion starts to their curves
    fn link_walls(
        &self,
        next: &mut Solid,
        step: &Step,
        sketch: SketchId,
        made: Made,
    ) -> Result<()> {
        let around = pocket_loop(self.recipe.sketch_of(sketch))?;
        let ids = curve_numbers(self.recipe, sketch, &self.drawn(sketch)?, &around)?;
        let low = Cut::of(self.recipe, step)?.low;
        for (place, id) in ids.into_iter().enumerate() {
            let wall = FaceName::new(FIRST_WALL + place, made.identity)?;
            next.link_edges(&wall, low / CM, id)?;
        }
        Ok(())
    }

    /// How far a sketch is above the ground, in cm
    fn level(&self, sketch: SketchId) -> f64 {
        self.recipe.plane_of(sketch).map_or(0.0, Stated::value) / CM
    }

    /// Edges by the names of the faces around them, which stay the same when a size changes
    fn edges(&self, body: BodyId, corners: &[PointId]) -> Result<Vec<Picked>> {
        // the state after the extrusion that made the body
        let block = self.states.get(body.index()).and_then(|all| all.last());
        let block = block.ok_or_eyre("the body is not there")?;
        let identity = self.held(body)?.identity;
        let token = |name: FaceName| {
            let token = name.part_of(identity).map(str::to_owned);
            token.ok_or_eyre("an edge lies between two steps")
        };
        let picked = corners.iter().map(|&corner| {
            let corner = Corner::of(self.recipe, body, corner)?;
            let [from, to] = corner.edge().map(cm);
            ensure!(
                corner.is_outward(),
                Unsupported("Fusion has no known record for the edge of an inward corner".into())
            );
            let edge = block.edge_between(from, to)?;
            let ([a, b], [start, end]) = (edge.sides, edge.ends);
            let sides = [token(a)?, token(b)?];
            let ends = [token(start)?, token(end)?];
            Ok(Picked {
                recipe: EdgeRecipe::new(identity, sides, ends)?,
                from,
                along: [to[0] - from[0], to[1] - from[1], to[2] - from[2]],
            })
        });
        picked.collect()
    }

    fn finish(mut self, package: &mut Package) -> Result<Segment> {
        let last = self.states.last().ok_or_eyre("no body is left")?;
        let left = self.recipe.bodies().zip(last);
        let left = left.filter(|(body, _)| !self.recipe.is_used_up(*body));
        let left: Vec<_> = left.map(|(body, solid)| (body.index(), solid)).collect();
        let sizes = left.iter().map(|(_, solid)| solid.size());
        let parts = sizes.map(|(faces, edges)| faces + edges).sum();
        let stream = history(&self.head, &self.states)?;
        let plain = one(package, ".smb")?.to_owned();
        let head = Stream::read(package.get(&plain)?)?.head;
        package.set(
            &plain,
            Solid::plain(left.iter().map(|(_, solid)| *solid), &head)?.write()?,
        )?;
        let steps = one(package, ".smbh")?.to_owned();
        package.set(&steps, stream.write()?)?;

        // the format library boxed the bodies as they were on the ground
        let shapes = self.built.states().last().ok_or_eyre("no body is left")?;
        for (body, _) in left {
            let (before, now) = (self.ground[body].bounds(), shapes[body].bounds());
            let is_same = |a: V3, b: V3| (a - b).len() < SPECK;
            if !is_same(before.low, now.low) || !is_same(before.high, now.high) {
                let room = [now.low, now.high].map(cm);
                self.design.fit(self.bodies[body].index, room)?;
            }
        }
        self.design.close(parts)
    }
}

fn cm(at: V3) -> [f64; 3] {
    [at.x / CM, at.y / CM, at.z / CM]
}

/// A motion as the rows of a matrix with lengths in cm
fn rows(by: Placement) -> [[f64; 4]; 3] {
    let [x, y, z, at] = by.map().columns();
    [
        [x.x, y.x, z.x, at.x / CM],
        [x.y, y.y, z.y, at.y / CM],
        [x.z, y.z, z.z, at.z / CM],
    ]
}

pub(super) fn joining(op: Boolean) -> Joining {
    match op {
        Boolean::Join => Joining::Join,
        Boolean::Cut => Joining::Cut,
        Boolean::Common => Joining::Intersect,
    }
}

/// An amount of a step without a name of its own
pub(super) fn stated(recipe: &Recipe, amount: &Stated, kind: Kind) -> parameter::Formula {
    let (value, unit) = match kind {
        Kind::Length => (amount.value() / CM, Unit::Length),
        Kind::Angle => (amount.value().to_radians(), Unit::Angle),
        Kind::Number => (amount.value(), Unit::Number),
    };
    parameter::Formula {
        name: None,
        equation: recipe.words(amount.formula()),
        value,
        unit,
    }
}

/// A full turn, over which a pattern has as many gaps as copies
fn whole_turn() -> parameter::Formula {
    parameter::Formula {
        name: None,
        equation: "360.0 deg".to_owned(),
        value: TAU,
        unit: Unit::Angle,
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
    let package =
        Package::read(&archive::library_file(&bodies_of(std::slice::from_ref(shape))?)?.0)?;
    Stream::read(package.get(one(&package, ".smbh")?)?)
}

/// The lasting numbers of some curves in the file, which draws them in the order of the recipe
pub fn curve_numbers(
    recipe: &Recipe,
    sketch: SketchId,
    drawn: &Drawn,
    wanted: &[CurveId],
) -> Result<Vec<u64>> {
    let own = recipe.sketch_of(sketch);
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
            (Curve::Arc { start, end, .. }, Form::Arc([a, b])) => {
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

/// The lasting tag of a point in the file, by its place
pub fn point_tag(recipe: &Recipe, sketch: SketchId, drawn: &Drawn, point: PointId) -> Result<u64> {
    let place = recipe.sketch_of(sketch).place(point).map(|mm| mm / CM);
    let is_there =
        |p: &&super::structure::design::Point| is_near([p.at[0], p.at[1]], place, SPECK_CM);
    let found: Vec<_> = drawn.points.iter().filter(is_there).collect();
    match found.as_slice() {
        [one] => Ok(one.tag),
        _ => bail!("the file has {} points at {place:?}", found.len()),
    }
}

fn is_near(a: [f64; 2], b: [f64; 2], speck: f64) -> bool {
    (0..2).all(|i| (a[i] - b[i]).abs() < speck)
}

/// The kind of a step in the words of the timeline
pub fn kind(step: &Step) -> &'static str {
    match step {
        Step::Plane { .. } => "Plane",
        Step::Sketch(_) => "Sketch",
        Step::Extrude { .. } | Step::Raised { .. } => "Extrude",
        Step::Revolve { .. } | Step::Turned { .. } => "Revolve",
        Step::Swept { .. } => "Sweep",
        Step::Around { .. } => "Circular Pattern",
        Step::Hole { .. } => "Hole",
        Step::Fillet { .. } => "Fillet",
        Step::Chamfer { .. } => "Chamfer",
        Step::Move { .. } => "Move",
        Step::Loft { .. } => "Loft",
        Step::Combine { .. } => "Combine",
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        formula::Formula,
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
        recipe.extrude(base, None, height)?;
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
        let built = states(&recipe, Tolerance::STANDARD)?;
        let split = Split::of(&recipe);
        let sizes = recipe.sizes().map(|(id, _)| id).collect();
        let ground = on_ground(&recipe, &built)?;
        let ir = lower(&recipe, &split.base, &sizes, &ground)?;
        let (bytes, _) = archive::library_file(&ir)?;
        for is_bent_first in [true, false] {
            let mut package = Package::read(&bytes)?;
            let (_, segment) = Segment::of(&package, "Design")?;
            let mut work = Work::open(&recipe, &split, segment, &package, &built, &ground)?;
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
            sign(&mut package, |_| Ok(()))?;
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
