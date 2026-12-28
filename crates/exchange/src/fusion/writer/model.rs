//! Lower only the expressions reached from retained features

use std::collections::BTreeMap;
use std::fmt;

use feruscad_files::parametric::{
    Depth, EdgeName, FirstWork, Formula, FormulaExpr, FormulaOp as Op, Key, Origin,
    ParametricModel, PlannedFeature, PlannedLoop, PlannedPart, PlannedRule, PlannedSketch,
    RebuiltPart, StepOrigin, Support, Work,
};
use feruscad_kernel::{Direction, FaceName, PlaneName, Solid, Surface};

use super::formula::{Formula as Expr, Kind, Sign};
use super::recipe::{
    Along, BodyId, Curve, CurveId, From, Part, PointId, Recipe, Rule, SizeId, Sketch, SketchId,
};
use feruscad_units::Dimension;

/// What counts as nothing between two sizes, in mm or degrees
const SPECK: f64 = 1e-6;

const HALF: f64 = 180.0;

type Why = String;

#[derive(Clone, Copy)]
enum Tool {
    Profile(SketchId, From),
    Drill {
        sketch: SketchId,
        center: PointId,
        diameter: SizeId,
    },
}

fn told(why: impl fmt::Display) -> Why {
    format!("{why:#}")
}

pub(super) fn translate(
    model: &ParametricModel,
    part: &PlannedPart,
    built: &RebuiltPart,
    prefix: usize,
) -> Result<Recipe, Why> {
    let mut work = Translation {
        model,
        built,
        recipe: Recipe::default(),
    };
    work.steps(part, prefix)?;
    Ok(work.recipe)
}

struct Translation<'a> {
    model: &'a ParametricModel,
    built: &'a RebuiltPart,
    recipe: Recipe,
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
    fn point(&self, name: &Key) -> Result<PointId, Why> {
        let found = self.points.get(name).copied();
        found.ok_or_else(|| format!("there is no point {name}"))
    }

    /// The line between two points and whether it runs the other way. Points without a line between
    /// them get one that only helps
    fn line(&mut self, from: &Key, to: &Key) -> Result<(CurveId, bool), Why> {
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
    fn value(&self, formula: &Formula) -> Result<f64, Why> {
        let value = self.model.parameters().value_of(formula);
        value.map(|own| own.value).map_err(told)
    }

    /// The size for a formula. One that is more than the name of a parameter gets a name of its own
    fn size(&mut self, formula: &Formula, name: &str) -> Result<SizeId, Why> {
        let expr = self.expr(formula)?;
        self.generated(expr, name)
    }

    fn generated(&mut self, expr: Expr, name: &str) -> Result<SizeId, Why> {
        if let Expr::Size(id) = expr {
            return Ok(id);
        }
        let mut free = name.to_owned();
        let mut number = 2;
        while self.recipe.find(&free).is_some()
            || self
                .model
                .parameters()
                .formulas()
                .iter()
                .any(|(k, _)| k.as_str().eq_ignore_ascii_case(&free))
        {
            free = format!("{name}_{number}");
            number += 1;
        }
        let made = self.recipe.add_size(&free, expr).map_err(told)?;
        self.recipe.last_size_is(Origin::Generated).map_err(told)?;
        Ok(made)
    }

    fn steps(&mut self, part: &'a PlannedPart, prefix: usize) -> Result<(), Why> {
        let first = &part.first;
        let block = if prefix > 0 {
            let base = self
                .built
                .stage_solid(prefix - 1)
                .ok_or("missing intermediate body")?;
            self.stored(&first.name, base)?
        } else {
            let FirstWork::Pad {
                on: PlaneName::Xy,
                sketch,
                height,
                origin,
            } = &first.work
            else {
                return Err(format!("{} needs a pad on XY", first.name));
            };
            self.block(&first.name, sketch, height, *origin)
                .map_err(|e| format!("{}: {e}", first.name))?
        };
        // Fusion needs all sketches before the first operation on the base
        let later = part.then.iter().enumerate().skip(prefix.saturating_sub(1));
        let mut sketches = BTreeMap::new();
        for (index, step) in later.clone() {
            if let Work::Pocket { on, sketch, .. } = &step.work {
                let tool = self
                    .pocket_sketch(&block, step, on, sketch, index, prefix > 0)
                    .map_err(|e| format!("{}: {e}", step.name))?;
                sketches.insert(&step.name, tool);
            }
        }
        for (index, step) in later {
            let sketch = sketches.get(&step.name).copied();
            self.step(&block, step, sketch, index)
                .map_err(|e| format!("{}: {e}", step.name))?;
        }
        Ok(())
    }

    // a constant extrusion represents the stored block. No source equation may drive it
    fn stored(&mut self, name: &'a Key, base: &Solid) -> Result<Block<'a>, Why> {
        let bounds = base.bounds();
        let size = bounds.size();
        let topology = base.topology().map_err(told)?;
        if bounds.low.len() > 1e-8
            || topology.faces().len() != 6
            || base.euler() != 2
            || (base.volume() - size.x * size.y * size.z).abs() > 1e-9 * base.volume()
        {
            return Err("intermediate solid is not a block at the origin".into());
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
                    return Err("ambiguous intermediate face".into());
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
        let drawn = self.recipe.sketch(sketch).map_err(told)?;
        self.recipe.last_step_is(Origin::Generated).map_err(told)?;
        let body = self.recipe.extrude(drawn, height).map_err(told)?;
        self.recipe.last_step_is(Origin::Generated).map_err(told)?;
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
    ) -> Result<Block<'a>, Why> {
        if sketch.offset().is_some() {
            return Err("offset base".into());
        }
        let drawing = self.drawing(name, sketch, false)?;
        let corners = match sketch.outline() {
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let corners = names.iter().map(|name| drawing.point(name));
                corners.collect::<Result<_, _>>()?
            }
            PlannedLoop::Circle { .. } => Vec::new(),
        };
        let drawn = self.recipe.sketch(drawing.sketch).map_err(told)?;
        self.recipe.last_step_is(origin.into()).map_err(told)?;
        let height = self.size(height, &format!("{name}_height"))?;
        let body = self.recipe.extrude(drawn, height).map_err(told)?;
        self.recipe.last_step_is(origin.into()).map_err(told)?;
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
    ) -> Result<Tool, Why> {
        if sketch.offset().is_some() {
            return Err("offset pocket support".into());
        }
        let from = match on {
            Support::Face(face) => {
                let pad = FaceName::feature(block.name.as_str());
                if *face != pad.end() && *face != pad.start() && !replay {
                    return Err("only base cap pockets are supported".into());
                }
                let before = self
                    .built
                    .stage_solid(index)
                    .ok_or("missing support body")?;
                let topology = before.topology().map_err(told)?;
                let support = topology.named_face(face).map_err(told)?;
                let Surface::Flat { through, outward } = support.surface() else {
                    return Err("nonplanar support".into());
                };
                let top = outward.vector().z > 0.;
                let level = if top {
                    self.recipe.length(block.height).map_err(told)?.mm()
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
                    return Err("support must be a unique horizontal cap".into());
                }

                if top { From::Top } else { From::Sketch }
            }
            Support::Plane(PlaneName::Xy)
                if matches!(
                    step.work,
                    Work::Pocket {
                        depth: Depth::AlongNormal(_),
                        ..
                    }
                ) =>
            {
                From::Sketch
            }
            Support::Plane(_) => return Err("unsupported pocket plane or direction".into()),
        };
        if !sketch.holes().is_empty() {
            return Err("a pocket with an island is not written".to_owned());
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
                    .both(Sign::Times, Expr::amount(2., Kind::Number).map_err(told)?);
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
        let made = self.recipe.sketch(drawing.sketch).map_err(told)?;
        let origin = step.origin.into();
        self.recipe.last_step_is(origin).map_err(told)?;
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
    ) -> Result<(), Why> {
        match &step.work {
            Work::Pad { .. } => {
                return Err("a later pad is not written, as no reference shows one".to_owned());
            }
            Work::Pocket { on, depth, .. } => {
                let (sketch, cap) = match sketch {
                    Some(Tool::Profile(id, cap)) => (id, cap),
                    Some(Tool::Drill {
                        sketch,
                        center,
                        diameter,
                    }) => {
                        self.recipe
                            .hole(block.body, sketch, center, diameter)
                            .map_err(told)?;
                        return self.recipe.last_step_is(step.origin.into()).map_err(told);
                    }
                    None => return Err("missing pocket sketch".into()),
                };
                let (from, depth) = match depth {
                    Depth::Through => (From::Sketch, block.height),
                    Depth::AlongNormal(_) if matches!(on, Support::Face(_)) => {
                        return Err("outward cut on a cap".into());
                    }
                    Depth::Blind(depth) | Depth::AlongNormal(depth) => {
                        let top = self.recipe.named(block.height).value();
                        if self.value(depth)? >= top - SPECK {
                            return Err("a blind pocket reaches or passes the opposite face".into());
                        }
                        let name = format!("{}_depth", step.name);
                        (cap, self.size(depth, &name)?)
                    }
                };
                let done = self.recipe.pocket(block.body, sketch, from, depth);
                done.map_err(told)?;
            }
            Work::Round { edges, radius } => {
                let corners = self.corners(block, edges, index)?;
                let radius = self.size(radius, &format!("{}_radius", step.name))?;
                let done = self.recipe.fillet(block.body, corners, radius);
                done.map_err(told)?;
            }
            Work::Chamfer { edges, size } => {
                let corners = self.corners(block, edges, index)?;
                let size = self.size(size, &format!("{}_size", step.name))?;
                let done = self.recipe.chamfer(block.body, corners, size);
                done.map_err(told)?;
            }
        }
        self.recipe.last_step_is(step.origin.into()).map_err(told)
    }

    /// A sketch with its points where the model has them now
    fn drawing(
        &mut self,
        step: &Key,
        planned: &PlannedSketch,
        point_only: bool,
    ) -> Result<Drawing, Why> {
        let mut sketches = self.built.sketches.iter();
        let state = sketches.find(|own| own.feature == *step);
        let state = state.ok_or("its sketch was not solved")?;
        if state.freedom > 0 {
            return Err(format!(
                "its points can still move in {} ways, so an edit has no single result",
                state.freedom
            ));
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

    fn draw(&mut self, drawing: &mut Drawing, step: &Key, own: &PlannedLoop) -> Result<(), Why> {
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
            PlannedLoop::Circle { center, radius } => {
                let center = drawing.point(center)?;
                let size = self.size(radius, &format!("{step}_radius"))?;
                let radius = self.recipe.length(size).map_err(told)?;
                let circle = drawing.sketch.curve(Curve::Circle { center, radius });
                drawing.sketch.rules([Rule::Radius(circle, size)]);
            }
        }
        Ok(())
    }

    fn rule(&mut self, drawing: &mut Drawing, step: &Key, rule: &PlannedRule) -> Result<(), Why> {
        let along = |drawing: &Drawing, a: &Key, b: &Key| {
            let ends = [drawing.point(a)?, drawing.point(b)?];
            let line = drawing.known_line(ends[0], ends[1]);
            Ok::<_, Why>((line, ends.map(Part::Point)))
        };
        let rules = match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let at = Part::Point(drawing.point(point)?);
                let on_axis = [x, y].map(|own| own.is_fixed() && self.value(own) == Ok(0.0));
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
                let size = self.distance(length, &format!("{step}_{a}_{b}"))?;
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
    fn distance(&mut self, formula: &Formula, name: &str) -> Result<SizeId, Why> {
        let value = self.value(formula)?;
        if value.abs() < SPECK {
            return Err(format!("{formula} is 0 now, so its side is not known"));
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
    ) -> Result<Rule, Why> {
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
            return Err(format!("{formula} is no angle between two lines"));
        }
        let is_turned = is_from_turned != is_to_turned;
        let expr = self.expr(formula)?;
        let positive = if value > 0. {
            expr
        } else {
            Expr::Negative(Box::new(expr))
        };
        let transformed = if is_turned {
            Expr::amount(HALF, Kind::Angle)
                .map_err(told)?
                .both(Sign::Minus, positive)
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
    fn corners(
        &self,
        block: &Block<'_>,
        edges: &[EdgeName],
        index: usize,
    ) -> Result<Vec<PointId>, Why> {
        let before = self
            .built
            .stage_solid(index)
            .ok_or("missing edge support")?;
        let topology = before.topology().map_err(told)?;
        let (sketch, height) = self.recipe.body(block.body);
        let height = self.recipe.length(height).map_err(told)?.mm();
        edges
            .iter()
            .map(|EdgeName([a, b])| {
                let a = topology.named_face(a).map_err(told)?;
                let b = topology.named_face(b).map_err(told)?;
                let mut found = topology.edges().iter().filter(|edge| {
                    let sides = edge.face_ids();
                    sides.contains(&a.id()) && sides.contains(&b.id())
                });
                let (Some(edge), None) = (found.next(), found.next()) else {
                    return Err("ambiguous edge".into());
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
                    _ => Err("finish needs a unique upright corner of the base".into()),
                }
            })
            .collect()
    }

    fn expr(&mut self, f: &Formula) -> Result<Expr, Why> {
        self.lower_expr(f.view())
    }

    fn lower_expr(&mut self, expr: &FormulaExpr) -> Result<Expr, Why> {
        Ok(match expr {
            FormulaExpr::Value(v) => {
                let kind = match v.dimension {
                    Dimension::LENGTH => Kind::Length,
                    Dimension::ANGLE => Kind::Angle,
                    Dimension::NONE => Kind::Number,
                    _ => return Err("unsupported literal dimension".into()),
                };
                let amount = Expr::amount(v.value.abs(), kind).map_err(told)?;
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
                    .ok_or_else(|| format!("missing parameter {k}"))?;
                let expr = self.expr(formula).map_err(|e| format!("{k}: {e}"))?;
                Expr::Size(self.recipe.add_size(k.as_str(), expr).map_err(told)?)
            }
            FormulaExpr::Negative(a) => Expr::Negative(Box::new(self.lower_expr(a)?)),
            FormulaExpr::Absolute(_) | FormulaExpr::Squared(_) => {
                return Err("unsupported absolute value or square".into());
            }
            FormulaExpr::Both(left, op, right) => self.lower_expr(left)?.both(
                match op {
                    Op::Maximum => return Err("unsupported maximum".into()),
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
