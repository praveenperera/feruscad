//! Lower only the expressions reached from retained features

use crate::{Outcome, Transfer};
use eyre::{OptionExt, Result, WrapErr, bail, eyre};
use std::collections::BTreeMap;

use feruscad_files::parametric::{
    Depth, EdgeName, FirstWork, Formula, FormulaExpr, FormulaOp as Op, Key, Origin,
    ParametricModel, PlannedBody, PlannedFeature, PlannedLoop, PlannedPlane, PlannedRule,
    PlannedSketch, RebuiltBody, StepOrigin, Support, Work,
};
use feruscad_kernel::{
    Curve as Edge, Direction, FaceName, Loop, PlaneName, Profile, Solid, Surface, v2,
};

use super::formula::{Formula as Expr, Kind, Sign};
use super::recipe::{
    Along, BodyId, Curve, CurveId, From, Part, PointId, Recipe, Rule, SizeId, Sketch, SketchId,
};
use feruscad_units::Dimension;

/// What counts as nothing between two sizes, in mm or degrees
const SPECK: f64 = 1e-6;

const HALF: f64 = 180.0;

#[derive(Clone, Copy)]
enum Tool {
    Profile(SketchId, From),
    Drill {
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
    },
}

/// A failure that can only be skipped by storing this step too
#[derive(Debug, thiserror::Error)]
#[error("{name}")]
pub(super) struct FailedStep {
    pub prefix: usize,
    name: Key,
}

/// An intermediate solid that cannot be represented as a constant block at the origin
#[derive(Debug, thiserror::Error)]
#[error("intermediate solid cannot be stored as a block")]
pub(super) struct NonBlockBase;

struct Cut {
    index: usize,
    outline: Loop,
    low: f64,
    high: f64,
}

/// Find the last step that must be stored before building any history solids
pub(super) fn preflight(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
) -> Result<(), (usize, eyre::Report)> {
    let solved = |name: &Key| {
        built
            .sketches
            .iter()
            .find(|s| &s.feature == name)
            .ok_or_eyre("missing solved sketch")
    };
    let outline = |name: &Key, path: &PlannedLoop| -> Result<Loop> {
        let state = solved(name)?;
        let point = |p: &Key| {
            let (_, local) = state
                .places
                .iter()
                .find(|(k, _)| k == p)
                .ok_or_eyre("missing solved point")?;
            let at = state.plane.to_world(*local);
            Ok::<_, eyre::Report>(v2(at.x, at.y))
        };
        Ok(match path {
            PlannedLoop::Profile2d(_) => bail!("computed profiles are unsupported"),
            PlannedLoop::RoundedRectangle { .. } => bail!("rounded rectangles are unsupported"),
            PlannedLoop::Circle { center, radius } => {
                let r = model.parameters().value_of(radius)?.value;
                Loop::from_curves(&[Edge::circle(point(center)?, r)?])?
            }
            PlannedLoop::Polygon(points) | PlannedLoop::UnorientedPolygon(points) => {
                Loop::polygon(&points.iter().map(point).collect::<Result<Vec<_>>>()?)?
            }
        })
    };
    // after an import or another pad only a checked block can support replay
    let last_pad = part
        .then
        .iter()
        .rposition(|s| matches!(s.work, Work::Pad { .. }));
    let base_outline = || -> Result<Loop> {
        if let (
            None,
            FirstWork::Pad {
                on:
                    PlannedPlane::Canonical {
                        plane: PlaneName::Xy,
                        offset: None,
                    },
                sketch,
                ..
            },
        ) = (last_pad, &part.first.work)
        {
            return outline(&part.first.name, sketch.outline());
        }
        let base = built
            .stage_solid(last_pad.map_or(0, |index| index + 1))
            .ok_or_eyre("missing intermediate body")?;
        let bounds = base.bounds();
        let (a, b) = (bounds.low, bounds.high);
        Ok(Loop::polygon(&[
            v2(a.x, a.y),
            v2(b.x, a.y),
            v2(b.x, b.y),
            v2(a.x, b.y),
        ])?)
    };
    let mut base = None;
    let mut later: Vec<Cut> = Vec::new();
    let check = |index, step: &PlannedFeature| -> Result<Option<Cut>> {
        let (on, sketch, depth) = match &step.work {
            Work::Move(feruscad_files::parametric::PlannedTransform::ShapeOp(_)) => {
                bail!("shape operations are unsupported")
            }
            Work::Move(_) => bail!("rigid motion is unsupported"),
            Work::Pattern(_) => bail!("pattern history is unsupported"),
            Work::Boolean { op, .. } => bail!("{}", op.extrusion_limit()),
            Work::Pad { .. } => bail!("additional pad requires stored geometry"),
            Work::Round { .. } | Work::Chamfer { .. } => return Ok(None),
            Work::Pocket { on, sketch, depth } => (on, sketch, depth),
        };
        match (on, depth) {
            (
                Support::Plane(PlannedPlane::Canonical {
                    plane: PlaneName::Xy,
                    offset: None,
                }),
                Depth::AlongNormal(_),
            )
            | (Support::Face(_), Depth::Through | Depth::Blind(_)) => {}
            _ => bail!("unsupported pocket support or direction"),
        }
        if !sketch.holes().is_empty() {
            bail!("pocket with islands requires stored geometry");
        }
        let cut = outline(&step.name, sketch.outline())?;
        let plane = solved(&step.name)?.plane;
        let start = plane.origin().z;
        let (low, high) = match depth {
            Depth::Drill { .. } => bail!("drill requires a matching pocket"),
            Depth::Through => (f64::NEG_INFINITY, f64::INFINITY),
            Depth::Blind(size) | Depth::AlongNormal(size) => {
                let distance = model.parameters().value_of(size)?.value * plane.normal().vector().z;
                let end = if matches!(depth, Depth::Blind(_)) {
                    start - distance
                } else {
                    start + distance
                };
                (start.min(end), start.max(end))
            }
        };
        Ok(Some(Cut {
            index,
            outline: cut,
            low,
            high,
        }))
    };
    for (i, step) in part.then.iter().enumerate().rev() {
        let cut = match check(i, step) {
            Ok(Some(cut)) => cut,
            Ok(None) => continue,
            Err(error) => return Err((i + 2, error.wrap_err(step.name.to_string()))),
        };
        let boundary = match &base {
            Some(outline) => outline,
            None => base.insert(base_outline().map_err(|e| (i + 2, e))?),
        };
        Profile::with_holes(boundary.clone(), vec![cut.outline.clone()])
            .wrap_err_with(|| format!("{}: cut outside the base outline", step.name))
            .map_err(|e| (i + 2, e))?;
        // crossing or touching tools can change the faces named by the later cut,
        // while strictly nested cuts (counterbores, stepped pockets, holes in pockets) work
        let bounds = cut.outline.bounds();
        for other in &later {
            if cut.low <= other.high
                && other.low <= cut.high
                && bounds.meets(other.outline.bounds())
            {
                let apart = Profile::with_holes(
                    boundary.clone(),
                    vec![cut.outline.clone(), other.outline.clone()],
                )
                .is_ok();
                let nested = !apart && {
                    let (a, b) = (cut.outline.area().abs(), other.outline.area().abs());
                    (a >= b
                        && Profile::with_holes(cut.outline.clone(), vec![other.outline.clone()])
                            .is_ok())
                        || (b >= a
                            && Profile::with_holes(
                                other.outline.clone(),
                                vec![cut.outline.clone()],
                            )
                            .is_ok())
                };
                if !apart && !nested {
                    let name = &part.then[other.index].name;
                    return Err((
                        other.index + 2,
                        eyre!("{name}: overlapping cuts with {}", step.name),
                    ));
                }
            }
        }
        later.push(cut);
    }
    Ok(())
}

pub(super) fn translate(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
    prefix: usize,
) -> Result<(Recipe, Vec<Transfer>)> {
    let mut work = Translation {
        model,
        built,
        recipe: Recipe::with_names(
            model
                .parameters()
                .formulas()
                .iter()
                .map(|(name, _)| name.as_str()),
        ),
        assumptions: Vec::new(),
    };
    work.steps(part, prefix)?;
    Ok((work.recipe, work.assumptions))
}

struct Translation<'a> {
    model: &'a ParametricModel,
    built: &'a RebuiltBody,
    recipe: Recipe,
    assumptions: Vec<Transfer>,
}

struct Block<'a> {
    name: &'a Key,
    body: BodyId,
    height: SizeId,
    /// The corners of its outline, with the wall `n` between the corners `n` and `n + 1`
    corners: Vec<PointId>,
}

/// A drawn sketch with its points by their names
struct Drawing {
    sketch: Sketch,
    points: BTreeMap<Key, PointId>,
    lines: Vec<([PointId; 2], CurveId)>,
}

impl Drawing {
    fn point(&self, name: &Key) -> Result<PointId> {
        let found = self.points.get(name).copied();
        found.ok_or_else(|| eyre!("there is no point {name}"))
    }

    /// The line between two points and whether it runs the other way. Points without a line between
    /// them get one that only helps
    fn line(&mut self, from: &Key, to: &Key) -> Result<(CurveId, bool)> {
        let [start, end] = [self.point(from)?, self.point(to)?];
        for (ends, line) in &self.lines {
            if *ends == [start, end] || *ends == [end, start] {
                return Ok((*line, ends[0] == end));
            }
        }
        let line = self.sketch.guide(Curve::Line { start, end });
        self.lines.push(([start, end], line));
        Ok((line, false))
    }

    fn known_line(&self, a: PointId, b: PointId) -> Option<CurveId> {
        let mut lines = self.lines.iter();
        let found = lines.find(|(ends, _)| *ends == [a, b] || *ends == [b, a]);
        found.map(|(_, line)| *line)
    }
}

impl<'a> Translation<'a> {
    fn value(&self, formula: &Formula) -> Result<f64> {
        Ok(self.model.parameters().value_of(formula)?.value)
    }

    /// The size for a formula. One that is more than the name of a parameter gets a name of its own
    fn size(&mut self, formula: &Formula, name: &str) -> Result<SizeId> {
        let expr = self.expr(formula)?;
        self.generated(expr, name)
    }

    fn generated(&mut self, expr: Expr, name: &str) -> Result<SizeId> {
        if let Expr::Size(id) = expr {
            return Ok(id);
        }
        let mut free = name.to_owned();
        let mut number = 2;
        while self.recipe.taken().contains(&free.to_ascii_lowercase()) {
            free = format!("{name}_{number}");
            number += 1;
        }
        let made = self.recipe.add_size(&free, expr)?;
        self.recipe.last_size_is(Origin::Generated)?;
        Ok(made)
    }

    fn steps(&mut self, part: &'a PlannedBody, prefix: usize) -> Result<()> {
        let first = &part.first;
        let block = if prefix > 0 {
            let base = self
                .built
                .stage_solid(prefix - 1)
                .ok_or_eyre("missing intermediate body")?;
            self.stored(&first.name, base)?
        } else {
            let FirstWork::Pad {
                on:
                    PlannedPlane::Canonical {
                        plane: PlaneName::Xy,
                        offset,
                    },
                sketch,
                height,
                origin,
            } = &first.work
            else {
                bail!("{} needs a pad on an XY datum plane", first.name);
            };
            if offset.is_some() {
                bail!("offset base");
            }
            self.block(&first.name, sketch, height, *origin)
                .wrap_err_with(|| first.name.to_string())?
        };
        // Fusion needs all sketches before the first operation on the base
        let later = part.then.iter().enumerate().skip(prefix.saturating_sub(1));
        let mut sketches = BTreeMap::new();
        for (index, step) in later.clone() {
            if let Work::Pocket { on, sketch, .. } = &step.work {
                let tool = self
                    .pocket_sketch(&block, step, on, sketch, index, prefix > 0)
                    .wrap_err_with(|| FailedStep {
                        prefix: index + 2,
                        name: step.name.clone(),
                    })?;
                sketches.insert(&step.name, tool);
            }
        }
        for (index, step) in later {
            let sketch = sketches.get(&step.name).copied();
            self.step(&block, step, sketch, index)
                .wrap_err_with(|| FailedStep {
                    prefix: index + 2,
                    name: step.name.clone(),
                })?;
        }
        Ok(())
    }

    // a constant extrusion represents the stored block. No source equation may drive it
    fn stored(&mut self, name: &'a Key, base: &Solid) -> Result<Block<'a>> {
        let bounds = base.bounds();
        let size = bounds.size();
        let topology = base.topology()?;
        if bounds.low.len() > 1e-8
            || topology.faces().len() != 6
            || base.euler() != 2
            || (base.volume() - size.x * size.y * size.z).abs() > 1e-9 * base.volume()
        {
            return Err(eyre!("intermediate solid is not a block at the origin"))
                .wrap_err(NonBlockBase);
        }
        for axis in [Direction::X, Direction::Y, Direction::Z] {
            for sign in [-1., 1.] {
                let normal = axis.vector() * sign;
                if topology
                    .faces()
                    .iter()
                    .filter(|f| {
                        f.is_exact()
                            && matches!(
                                f.surface(),
                                Surface::Flat { outward, .. } if (outward.vector() - normal).len() < 1e-10
                            )
                    })
                    .count()
                    != 1
                {
                    return Err(eyre!("ambiguous intermediate face")).wrap_err(NonBlockBase);
                }
            }
        }
        let mut sketch = Sketch::default();
        let [a, b, c, d] = [[0., 0.], [size.x, 0.], [size.x, size.y], [0., size.y]]
            .map(|[x, y]| sketch.point(x, y));
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        let width = self.size(&Formula::mm(size.x), "stored_width")?;
        let depth = self.size(&Formula::mm(size.y), "stored_depth")?;
        let height = self.size(&Formula::mm(size.z), "stored_height")?;
        sketch.rules([
            Rule::Coincident(Part::Origin, Part::Point(a)),
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, width),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, depth),
        ]);
        let drawn = self.recipe.sketch(sketch)?;
        self.recipe.last_step_is(Origin::Generated)?;
        let body = self.recipe.extrude(drawn, height)?;
        self.recipe.last_step_is(Origin::Generated)?;
        Ok(Block {
            name,
            body,
            height,
            corners: vec![a, b, c, d],
        })
    }

    fn block(
        &mut self,
        name: &'a Key,
        sketch: &PlannedSketch,
        height: &Formula,
        origin: StepOrigin,
    ) -> Result<Block<'a>> {
        if self.model.parameters().value_of(height)?.value < 0. {
            bail!("negative pad height is unsupported");
        }
        let drawing = self.drawing(name, sketch, false)?;
        let corners = match sketch.outline() {
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let corners = names.iter().map(|name| drawing.point(name));
                corners.collect::<Result<_, _>>()?
            }
            PlannedLoop::Profile2d(_) => bail!("computed profiles are unsupported"),
            PlannedLoop::RoundedRectangle { .. } => bail!("rounded rectangles are unsupported"),
            PlannedLoop::Circle { .. } => Vec::new(),
        };
        let drawn = self.recipe.sketch(drawing.sketch)?;
        self.recipe.last_step_is(origin.into())?;
        let height = self.size(height, &format!("{name}_height"))?;
        let body = self.recipe.extrude(drawn, height)?;
        self.recipe.last_step_is(origin.into())?;
        Ok(Block {
            name,
            body,
            height,
            corners,
        })
    }

    fn pocket_sketch(
        &mut self,
        block: &Block<'_>,
        step: &PlannedFeature,
        on: &Support,
        sketch: &PlannedSketch,
        index: usize,
        replay: bool,
    ) -> Result<Tool> {
        let from = match on {
            Support::Face(face) => {
                let pad = FaceName::feature(block.name.as_str());
                if *face != pad.end() && *face != pad.start() && !replay {
                    bail!("only base cap pockets are supported");
                }
                let before = self
                    .built
                    .stage_solid(index)
                    .ok_or_eyre("missing support body")?;
                let topology = before.topology()?;
                let support = topology.named_face(face)?;
                let Surface::Flat { through, outward } = support.surface() else {
                    bail!("nonplanar support");
                };
                let top = outward.vector().z > 0.;
                let level = if top {
                    self.recipe.length(block.height)?.mm()
                } else {
                    0.
                };
                if outward.vector().z.abs() != 1.
                    || (through.z - level).abs() > SPECK
                    || !support.is_exact()
                    || topology
                        .faces()
                        .iter()
                        .filter(|f| f.surface().is_flush_with(support.surface()))
                        .count()
                        != 1
                {
                    bail!("support must be a unique horizontal cap");
                }

                if top { From::Top } else { From::Sketch }
            }
            Support::Plane(PlannedPlane::Canonical {
                plane: PlaneName::Xy,
                offset: None,
            }) if matches!(
                step.work,
                Work::Pocket {
                    depth: Depth::AlongNormal(_),
                    ..
                }
            ) =>
            {
                From::Sketch
            }
            Support::Plane(PlannedPlane::Canonical {
                plane: PlaneName::Xy,
                offset: Some(_),
            })
            | Support::FaceOffset { .. } => bail!("offset pocket support"),
            Support::Plane(_) => bail!("unsupported pocket plane or direction"),
        };
        if !sketch.holes().is_empty() {
            bail!("a pocket with an island is not written");
        }
        let drill = match (sketch.outline(), &step.work) {
            (
                PlannedLoop::Circle { center, radius },
                Work::Pocket {
                    depth: Depth::Through,
                    ..
                },
            ) => {
                let diameter = self
                    .expr(radius)?
                    .both(Sign::Times, Expr::amount(2., Kind::Number)?);
                Some((
                    center,
                    self.generated(diameter, &format!("{}_diameter", step.name))?,
                ))
            }
            _ => None,
        };
        let drawing = self.drawing(&step.name, sketch, drill.is_some())?;
        let point = drill
            .map(|(center, diameter)| drawing.point(center).map(|p| (p, diameter)))
            .transpose()?;
        let made = self.recipe.sketch(drawing.sketch)?;
        let origin = step.origin.into();
        self.recipe.last_step_is(origin)?;
        Ok(match point {
            Some((center, diameter)) => Tool::Drill {
                sketch: made,
                center,
                diameter,
            },
            None => Tool::Profile(made, from),
        })
    }

    fn step(
        &mut self,
        block: &Block<'_>,
        step: &PlannedFeature,
        sketch: Option<Tool>,
        index: usize,
    ) -> Result<()> {
        match &step.work {
            Work::Move(feruscad_files::parametric::PlannedTransform::ShapeOp(_)) => {
                bail!("shape operations are unsupported")
            }
            Work::Move(_) => bail!("rigid motion is unsupported"),
            Work::Pattern(_) => bail!("pattern history is unsupported"),
            Work::Boolean { op, .. } => bail!("{}", op.extrusion_limit()),
            Work::Pad { .. } => {
                bail!("a later pad is not written, as no reference shows one");
            }
            Work::Pocket { on, depth, .. } => {
                let (sketch, cap) = match sketch {
                    Some(Tool::Profile(id, cap)) => (id, cap),
                    Some(Tool::Drill {
                        sketch,
                        center,
                        diameter,
                    }) => {
                        self.recipe.hole(block.body, sketch, center, diameter)?;
                        return self.recipe.last_step_is(step.origin.into());
                    }
                    None => bail!("missing pocket sketch"),
                };
                let (from, depth) = match depth {
                    Depth::Drill { .. } => bail!("drill requires a matching pocket"),
                    Depth::Through => (From::Sketch, block.height),
                    Depth::AlongNormal(_) if matches!(on, Support::Face(_)) => {
                        bail!("outward cut on a cap");
                    }
                    Depth::Blind(depth) | Depth::AlongNormal(depth) => {
                        let top = self.recipe.named(block.height).value();
                        if self.value(depth)? >= top - SPECK {
                            bail!("a blind pocket reaches or passes the opposite face");
                        }
                        let name = format!("{}_depth", step.name);
                        (cap, self.size(depth, &name)?)
                    }
                };
                self.recipe.pocket(block.body, sketch, from, depth)?;
            }
            Work::Round { edges, radius } => {
                let corners = self.corners(block, edges, index)?;
                let radius = self.size(radius, &format!("{}_radius", step.name))?;
                self.recipe.fillet(block.body, corners, radius)?;
            }
            Work::Chamfer { edges, size } => {
                let corners = self.corners(block, edges, index)?;
                let size = self.size(size, &format!("{}_size", step.name))?;
                self.recipe.chamfer(block.body, corners, size)?;
            }
        }
        self.recipe.last_step_is(step.origin.into())
    }

    /// A sketch with its points where the model has them now
    fn drawing(
        &mut self,
        step: &Key,
        planned: &PlannedSketch,
        point_only: bool,
    ) -> Result<Drawing> {
        let mut sketches = self.built.sketches.iter();
        let state = sketches.find(|own| own.feature == *step);
        let state = state.ok_or_eyre("its sketch was not solved")?;
        if state.freedom > 0 {
            bail!(
                "its points can still move in {} ways, so an edit has no single result",
                state.freedom
            );
        }
        let mut sketch = Sketch::default();
        let places = state.places.iter();
        let points = places.map(|(name, at)| {
            let world = state.plane.to_world(*at);
            (name.clone(), sketch.point(world.x, world.y))
        });
        let points = points.collect();
        let mut drawing = Drawing {
            sketch,
            points,
            lines: Vec::new(),
        };
        if !point_only {
            for own in [planned.outline()].into_iter().chain(planned.holes()) {
                self.draw(&mut drawing, step, own)?;
            }
        }
        for rule in planned.rules() {
            // the bottom cap reverses the sketch Y axis and the sense of directed angles
            if state.plane.normal().vector().z < 0. {
                let mut reflected = rule.clone();
                match &mut reflected {
                    PlannedRule::At { y, .. } | PlannedRule::Coordinates { y, .. } => {
                        *y = -y.clone()
                    }
                    PlannedRule::Angle { angle, .. } => *angle = -angle.clone(),
                    _ => {}
                }
                self.rule(&mut drawing, step, &reflected)?;
            } else {
                self.rule(&mut drawing, step, rule)?;
            }
        }
        Ok(drawing)
    }

    fn draw(&mut self, drawing: &mut Drawing, step: &Key, own: &PlannedLoop) -> Result<()> {
        match own {
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let corners = names.iter().map(|name| drawing.point(name));
                let corners = corners.collect::<Result<Vec<_>, _>>()?;
                let next = corners.iter().cycle().skip(1);
                for (&start, &end) in corners.iter().zip(next) {
                    let line = drawing.sketch.curve(Curve::Line { start, end });
                    drawing.lines.push(([start, end], line));
                }
            }
            PlannedLoop::Profile2d(_) => bail!("computed profiles are unsupported"),
            PlannedLoop::RoundedRectangle { .. } => bail!("rounded rectangles are unsupported"),
            PlannedLoop::Circle { center, radius } => {
                let center = drawing.point(center)?;
                let size = self.size(radius, &format!("{step}_radius"))?;
                let radius = self.recipe.length(size)?;
                let circle = drawing.sketch.curve(Curve::Circle { center, radius });
                drawing.sketch.rules([Rule::Radius(circle, size)]);
            }
        }
        Ok(())
    }

    fn rule(&mut self, drawing: &mut Drawing, step: &Key, rule: &PlannedRule) -> Result<()> {
        let along = |drawing: &Drawing, a: &Key, b: &Key| {
            let ends = [drawing.point(a)?, drawing.point(b)?];
            let line = drawing.known_line(ends[0], ends[1]);
            Ok::<_, eyre::Report>((line, ends.map(Part::Point)))
        };
        let rules = match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let at = Part::Point(drawing.point(point)?);
                let on_axis = [x, y].map(|own| self.model.parameters().is_zero(own));
                if on_axis == [true; 2] {
                    vec![Rule::Coincident(Part::Origin, at)]
                } else {
                    let ways = [
                        (x, Along::X, Rule::Plumb(Part::Origin, at)),
                        (y, Along::Y, Rule::Level(Part::Origin, at)),
                    ];
                    let mut rules = Vec::new();
                    for ((own, along, aligned), is_on) in ways.into_iter().zip(on_axis) {
                        rules.push(if is_on {
                            aligned
                        } else {
                            let axis = if along == Along::X { "x" } else { "y" };
                            let size = self.distance(own, &format!("{step}_{point}_{axis}"))?;
                            Rule::Distance(Part::Origin, at, along, size)
                        });
                    }
                    rules
                }
            }
            PlannedRule::Horizontal { a, b } => vec![match along(drawing, a, b)? {
                (Some(line), _) => Rule::Horizontal(line),
                (None, [a, b]) => Rule::Level(a, b),
            }],
            PlannedRule::Vertical { a, b } => vec![match along(drawing, a, b)? {
                (Some(line), _) => Rule::Vertical(line),
                (None, [a, b]) => Rule::Plumb(a, b),
            }],
            PlannedRule::Distance { a, b, length } => {
                let (_, ends) = along(drawing, a, b)?;
                let size = self.size(length, &format!("{step}_{a}_{b}"))?;
                vec![Rule::Distance(ends[0], ends[1], Along::Shortest, size)]
            }
            PlannedRule::OnLine { point, a, b } => {
                let line = drawing.line(a, b)?.0;
                let point = Part::Point(drawing.point(point)?);
                vec![Rule::Coincident(point, Part::Curve(line))]
            }
            PlannedRule::EqualLength { a, b, c, d } => {
                vec![Rule::SameLength(
                    drawing.line(a, b)?.0,
                    drawing.line(c, d)?.0,
                )]
            }
            PlannedRule::Angle { a, b, c, d, angle } => {
                let sides = [drawing.line(a, b)?, drawing.line(c, d)?];
                vec![self.angle(sides, angle, &format!("{step}_{a}{b}_{c}{d}"))?]
            }
        };
        drawing.sketch.rules(rules);
        Ok(())
    }

    /// The size for a length that may count the other way. A sketch keeps the side by itself
    fn distance(&mut self, formula: &Formula, name: &str) -> Result<SizeId> {
        let value = self.value(formula)?;
        if value.abs() < SPECK {
            bail!("{formula} is 0 now, so its side is not known");
        }
        if !formula.is_fixed() {
            let side = if value > 0. { "positive" } else { "negative" };
            self.assumptions.push(
                super::evidence(
                    name,
                    "position",
                    crate::Origin::Inferred,
                    Outcome::Translated,
                    "signed_distance_side",
                )
                .detail(format!(
                    "The unsigned distance assumes {formula} stays on the {side} side of zero"
                )),
            );
        }
        if value > 0.0 {
            self.size(formula, name)
        } else {
            let expr = self.expr(formula)?;
            self.generated(Expr::Negative(Box::new(expr)), name)
        }
    }

    /// The rule for the angle from one line to another, each with whether it runs the other way
    fn angle(
        &mut self,
        [(from, is_from_turned), (to, is_to_turned)]: [(CurveId, bool); 2],
        formula: &Formula,
        name: &str,
    ) -> Result<Rule> {
        let stated = self.value(formula)?;
        // the same angle between minus and plus half a turn
        let value = stated - (stated / (2.0 * HALF)).round() * 2.0 * HALF;
        let is_near = |angle: f64| (value.abs() - angle).abs() < SPECK;
        if formula.is_fixed() && (is_near(0.0) || is_near(HALF)) {
            return Ok(Rule::Parallel(from, to));
        }
        if formula.is_fixed() && is_near(HALF / 2.0) {
            return Ok(Rule::Perpendicular(from, to));
        }
        if (stated - value).abs() > SPECK || is_near(0.0) || is_near(HALF) {
            bail!("{formula} is no angle between two lines");
        }
        if !formula.is_fixed() {
            let range = if value > 0.0 {
                "between 0 and 180 degrees"
            } else {
                "between -180 and 0 degrees"
            };
            self.assumptions.push(
                super::evidence(
                    name,
                    "angle",
                    crate::Origin::Inferred,
                    Outcome::Translated,
                    "signed_angle_side",
                )
                .detail(format!(
                    "The unsigned minor angle assumes {formula} stays strictly {range}"
                )),
            );
        }
        let is_turned = is_from_turned != is_to_turned;
        let expr = self.expr(formula)?;
        let positive = if value > 0. {
            expr
        } else {
            Expr::Negative(Box::new(expr))
        };
        let transformed = if is_turned {
            Expr::amount(HALF, Kind::Angle)?.both(Sign::Minus, positive)
        } else {
            positive
        };
        let size = self.generated(transformed, name)?;
        // a turned line looks the other way, which swaps the lines around the angle
        Ok(if is_turned == (value > 0.0) {
            Rule::Angle(to, from, size)
        } else {
            Rule::Angle(from, to, size)
        })
    }
}

impl Translation<'_> {
    // resolve each named edge on the stage that owns it. A stored base can have
    // different wall numbers and a different first corner from the source
    fn corners(&self, block: &Block<'_>, edges: &[EdgeName], index: usize) -> Result<Vec<PointId>> {
        let before = self
            .built
            .stage_solid(index)
            .ok_or_eyre("missing edge support")?;
        let topology = before.topology()?;
        let (sketch, height) = self.recipe.body(block.body);
        let height = self.recipe.length(height)?.mm();
        edges
            .iter()
            .map(|EdgeName([a, b])| {
                let a = topology.named_face(a)?;
                let b = topology.named_face(b)?;
                let mut found = topology.edges().iter().filter(|edge| {
                    let sides = edge.face_ids();
                    sides.contains(&a.id()) && sides.contains(&b.id())
                });
                let (Some(edge), None) = (found.next(), found.next()) else {
                    bail!("ambiguous edge");
                };
                let mut ends = [edge.start(), edge.end()];
                ends.sort_by(|a, b| a.z.total_cmp(&b.z));
                let mut found = block.corners.iter().filter(|&&corner| {
                    let [x, y] = sketch.place(corner);
                    [0., height]
                        .into_iter()
                        .zip(ends)
                        .all(|(z, p)| p.distance_to(feruscad_kernel::v3(x, y, z)) < SPECK)
                });
                match (found.next(), found.next()) {
                    (Some(&id), None) => Ok(id),
                    _ => bail!("finish needs a unique upright corner of the base"),
                }
            })
            .collect()
    }

    fn expr(&mut self, f: &Formula) -> Result<Expr> {
        self.lower_expr(f.view())
    }

    fn lower_expr(&mut self, expr: &FormulaExpr) -> Result<Expr> {
        Ok(match expr {
            FormulaExpr::Value(v) => {
                let kind = match v.dimension {
                    Dimension::LENGTH => Kind::Length,
                    Dimension::ANGLE => Kind::Angle,
                    Dimension::NONE => Kind::Number,
                    _ => bail!("unsupported literal dimension"),
                };
                let amount = Expr::amount(v.value.abs(), kind)?;
                if v.value < 0. {
                    Expr::Negative(Box::new(amount))
                } else {
                    amount
                }
            }
            FormulaExpr::Parameter(k) => {
                if let Some(id) = self.recipe.find(k.as_str()) {
                    return Ok(Expr::Size(id));
                }
                let (_, formula) = self
                    .model
                    .parameters()
                    .formulas()
                    .iter()
                    .find(|(key, _)| key == k)
                    .ok_or_else(|| eyre!("missing parameter {k}"))?;
                let hole = crate::parametric::printer_hole(self.model.parameters(), k);
                let expr = self
                    .expr(hole.as_ref().unwrap_or(formula))
                    .wrap_err_with(|| k.to_string())?;
                Expr::Size(self.recipe.add_size(k.as_str(), expr)?)
            }
            FormulaExpr::Negative(a) => Expr::Negative(Box::new(self.lower_expr(a)?)),
            FormulaExpr::PositiveLength(_) => bail!("unsupported positive length constraint"),
            FormulaExpr::Sin(_)
            | FormulaExpr::Cos(_)
            | FormulaExpr::Tan(_)
            | FormulaExpr::Sqrt(_) => bail!("trigonometry and square roots are unsupported"),
            FormulaExpr::Absolute(_) | FormulaExpr::Squared(_) => {
                bail!("unsupported absolute value or square");
            }
            FormulaExpr::Both(left, op, right) => self.lower_expr(left)?.both(
                match op {
                    Op::Minimum => bail!("minimum is unsupported"),
                    Op::Maximum => bail!("unsupported maximum"),
                    Op::Plus => Sign::Plus,
                    Op::Minus => Sign::Minus,
                    Op::Times => Sign::Times,
                    Op::Over => Sign::Over,
                },
                self.lower_expr(right)?,
            ),
        })
    }
}
