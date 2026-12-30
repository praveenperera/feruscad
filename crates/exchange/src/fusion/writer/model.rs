//! Lower only the expressions reached from retained features

mod grow;
mod place;
mod preflight;

use crate::{Outcome, Transfer};
use eyre::{OptionExt, Result, WrapErr, bail, eyre};
use std::{borrow::Cow, collections::BTreeMap};

use feruscad_files::parametric::{
    Depth, EdgeName, Formula, FormulaExpr, FormulaOp as Op, Key, Origin, ParametricModel,
    PlannedBody, PlannedDrillHead, PlannedFeature, PlannedLoop, PlannedRule, RebuiltBody, Work,
};
use feruscad_kernel::{Direction, Solid, Surface, v3};

use super::formula::{Formula as Expr, Function, Kind, Sign};
use super::recipe::{Along, BodyId, Curve, CurveId, Part, PointId, Recipe, Rule, SizeId, Sketch};
use feruscad_units::Dimension;

use grow::{Chain, Drawn, Grown};
use place::{Frame, Laid, Shift, Way};

pub(super) use grow::Milestone;
pub(super) use preflight::preflight;

/// What counts as nothing between two sizes, in mm or degrees
const SPECK: f64 = 1e-6;

const HALF: f64 = 180.0;

/// What a step draws around the points of its sketch
enum Outline {
    /// The loops of the source
    AsPlanned,
    /// No curve, as the step only needs the center
    Center,
    /// A circle around the center with another radius
    Round(Expr),
}

/// A failure that can only be skipped by storing this step too
#[derive(Debug, thiserror::Error)]
#[error("{name}")]
pub(super) struct FailedStep {
    pub prefix: usize,
    name: Key,
}

impl FailedStep {
    fn at(index: usize, step: &PlannedFeature) -> Self {
        Self {
            prefix: index + 2,
            name: step.name.clone(),
        }
    }
}

/// An intermediate solid that cannot be represented as a constant block at the origin
#[derive(Debug, thiserror::Error)]
#[error("intermediate solid cannot be stored as a block")]
pub(super) struct NonBlockBase;

/// The plan with the plain drills of the source that go through everything
///
/// Such a drill cuts on both sides of its mouth. The plan that all writers share has a pocket from
/// the mouth instead when the stock lies below it now, but an edit can raise the stock above it
pub(super) fn with_through_drills<'a>(
    plan: &'a PlannedBody,
    source: &PlannedBody,
) -> Cow<'a, PlannedBody> {
    let mut plan = Cow::Borrowed(plan);
    for (index, step) in source.then.iter().enumerate() {
        if let Work::Pocket {
            depth:
                drill @ Depth::Drill {
                    depth: None,
                    head: PlannedDrillHead::Plain,
                },
            ..
        } = &step.work
            && matches!(&plan.then[index].work, Work::Pocket { depth, .. } if depth != drill)
            && let Work::Pocket { depth, .. } = &mut plan.to_mut().then[index].work
        {
            *depth = drill.clone();
        }
    }
    plan
}

/// A part as a recipe, with the solids that it has to give on the way
pub(super) struct Translated {
    pub recipe: Recipe,
    pub milestones: Vec<Milestone>,
    pub assumptions: Vec<Transfer>,
}

pub(super) fn translate(
    model: &ParametricModel,
    part: &PlannedBody,
    built: &RebuiltBody,
    prefix: usize,
) -> Result<Translated> {
    let mut work = Translation {
        model,
        recipe: Recipe::with_names(
            model
                .parameters()
                .formulas()
                .iter()
                .map(|(name, _)| name.as_str()),
        ),
        milestones: Vec::new(),
        assumptions: Vec::new(),
    };
    let chain = Chain {
        plan: part,
        built,
        prefix,
        stage: None,
    };
    let mut grown = work.grow(&chain, Frame::default())?;
    if !grown.frame().is_upright() {
        work.put_up(&mut grown)?;
        work.milestones.push(Milestone {
            after: work.recipe.item_count(),
            body: grown.body(),
            stage: part.then.len(),
            solid: Solid::clone(&built.solid),
        });
    }
    Ok(Translated {
        recipe: work.recipe,
        milestones: work.milestones,
        assumptions: work.assumptions,
    })
}

struct Translation<'a> {
    model: &'a ParametricModel,
    recipe: Recipe,
    milestones: Vec<Milestone>,
    assumptions: Vec<Transfer>,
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
        // two steps of one source step can need the same amount
        if let Some(id) = self.recipe.find(name)
            && *self.recipe.named(id).formula() == expr
            && self.recipe.named(id).origin() == Origin::Generated
        {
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

    /// A length of the source that may be 0
    fn shift(&mut self, formula: &Formula) -> Result<Shift> {
        if self.model.parameters().is_zero(formula) {
            return Ok(Shift::default());
        }
        Shift::of(self.expr(formula)?)
    }

    /// The place in the file of coordinates that a sketch states
    fn in_file(&mut self, laid: &Laid, [x, y]: [&Formula; 2]) -> Result<[Shift; 2]> {
        laid.placed([self.shift(x)?, self.shift(y)?])
    }

    /// How far a pad or pocket goes. The source checks its sign, which the file cannot
    fn travel(&mut self, far: &Formula) -> Result<Shift> {
        match far.view() {
            FormulaExpr::PositiveLength(own) => Shift::of(self.lower_expr(own)?),
            _ => self.shift(far),
        }
    }

    // a constant extrusion represents the stored block. No source equation may drive it
    fn block(&mut self, base: &Solid, at: &Way) -> Result<(BodyId, SizeId, Vec<PointId>)> {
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
        let level = at[2].formula().cloned();
        let level = level.map(|level| self.recipe.stated(level, Kind::Length));
        let mut sketch = Sketch::default();
        let [left, front] = [at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?];
        let [a, b, c, d] = [[0., 0.], [size.x, 0.], [size.x, size.y], [0., size.y]]
            .map(|[x, y]| sketch.point(left + x, front + y));
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        let width = self.size(&Formula::mm(size.x), "stored_width")?;
        let depth = self.size(&Formula::mm(size.y), "stored_depth")?;
        let height = self.size(&Formula::mm(size.z), "stored_height")?;
        sketch.rules(self.pinned(a, &at[0], &at[1], "stored")?);
        sketch.rules([
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(Part::Point(a), Part::Point(b), Along::Shortest, width),
            Rule::Distance(Part::Point(a), Part::Point(d), Along::Shortest, depth),
        ]);
        let drawn = self.recipe.sketch(sketch)?;
        let body = self.recipe.extrude(drawn, level.transpose()?, height)?;
        Ok((body, height, vec![a, b, c, d]))
    }

    /// A sketch with its points where the model has them now
    fn drawing(&mut self, drawn: Drawn<'_>, laid: &Laid, outline: &Outline) -> Result<Drawing> {
        let Drawn {
            step,
            state,
            sketch: planned,
        } = drawn;
        if state.freedom > 0 {
            bail!(
                "its points can still move in {} ways, so an edit has no single result",
                state.freedom
            );
        }
        let origin = [laid.at[0].mm(&self.recipe)?, laid.at[1].mm(&self.recipe)?];
        let mut sketch = Sketch::default();
        let mut points = BTreeMap::new();
        for (name, at) in &state.places {
            let [x, y] = laid.axes.turned([at.x, at.y], |a: f64| Ok(-a))?;
            points.insert(name.clone(), sketch.point(origin[0] + x, origin[1] + y));
        }
        let mut drawing = Drawing {
            sketch,
            points,
            lines: Vec::new(),
        };
        match (outline, planned.outline()) {
            (Outline::AsPlanned, _) => {
                for own in [planned.outline()].into_iter().chain(planned.holes()) {
                    self.draw(&mut drawing, step, own)?;
                }
            }
            (Outline::Center, _) => {}
            (Outline::Round(radius), PlannedLoop::Circle { center, .. }) => {
                let size = self.generated(radius.clone(), &format!("{step}_head_radius"))?;
                self.circle(&mut drawing, center, size)?;
            }
            (Outline::Round(_), _) => bail!("only a round hole has a head"),
        }
        for rule in planned.rules() {
            self.rule(&mut drawing, step, rule, laid)?;
        }
        Ok(drawing)
    }

    fn circle(&self, drawing: &mut Drawing, center: &Key, size: SizeId) -> Result<()> {
        let center = drawing.point(center)?;
        let radius = self.recipe.length(size)?;
        let circle = drawing.sketch.curve(Curve::Circle { center, radius });
        drawing.sketch.rules([Rule::Radius(circle, size)]);
        Ok(())
    }

    /// Holds a point at a place along x and y of the file
    fn pinned(&mut self, point: PointId, x: &Shift, y: &Shift, name: &str) -> Result<Vec<Rule>> {
        let at = Part::Point(point);
        if x.formula().is_none() && y.formula().is_none() {
            return Ok(vec![Rule::Coincident(Part::Origin, at)]);
        }
        let ways = [
            (x, Along::X, "x", Rule::Plumb(Part::Origin, at)),
            (y, Along::Y, "y", Rule::Level(Part::Origin, at)),
        ];
        let mut rules = Vec::new();
        for (own, along, axis, aligned) in ways {
            rules.push(match own.formula() {
                None => aligned,
                Some(own) => {
                    let size = self.distance(own.clone(), &format!("{name}_{axis}"))?;
                    Rule::Distance(Part::Origin, at, along, size)
                }
            });
        }
        Ok(rules)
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
                let size = self.size(radius, &format!("{step}_radius"))?;
                self.circle(drawing, center, size)?;
            }
        }
        Ok(())
    }

    fn rule(
        &mut self,
        drawing: &mut Drawing,
        step: &Key,
        rule: &PlannedRule,
        laid: &Laid,
    ) -> Result<()> {
        let along = |drawing: &Drawing, a: &Key, b: &Key| {
            let ends = [drawing.point(a)?, drawing.point(b)?];
            let line = drawing.known_line(ends[0], ends[1]);
            Ok::<_, eyre::Report>((line, ends.map(Part::Point)))
        };
        let rules = match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let [x, y] = self.in_file(laid, [x, y])?;
                let at = drawing.point(point)?;
                self.pinned(at, &x, &y, &format!("{step}_{point}"))?
            }
            PlannedRule::Horizontal { a, b } | PlannedRule::Vertical { a, b } => {
                let is_along_x =
                    matches!(rule, PlannedRule::Horizontal { .. }) != laid.axes.is_swapped;
                vec![match (along(drawing, a, b)?, is_along_x) {
                    ((Some(line), _), true) => Rule::Horizontal(line),
                    ((Some(line), _), false) => Rule::Vertical(line),
                    ((None, [a, b]), true) => Rule::Level(a, b),
                    ((None, [a, b]), false) => Rule::Plumb(a, b),
                }]
            }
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
                let name = format!("{step}_{a}{b}_{c}{d}");
                if laid.axes.is_mirrored() {
                    vec![self.angle(sides, &-angle.clone(), &name)?]
                } else {
                    vec![self.angle(sides, angle, &name)?]
                }
            }
        };
        drawing.sketch.rules(rules);
        Ok(())
    }

    /// The size for a length that may count the other way. A sketch keeps the side by itself
    fn distance(&mut self, expr: Expr, name: &str) -> Result<SizeId> {
        let value = self.recipe.stated(expr.clone(), Kind::Length)?.value();
        let words = self.recipe.words(&expr);
        if value.abs() < SPECK {
            bail!("{words} is 0 now, so its side is not known");
        }
        if !expr.is_fixed() {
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
                    "The unsigned distance assumes {words} stays on the {side} side of zero"
                )),
            );
        }
        self.generated(if value > 0.0 { expr } else { expr.negated() }, name)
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
    fn corners(
        &self,
        chain: &Chain<'_>,
        grown: &Grown,
        edges: &[EdgeName],
        index: usize,
    ) -> Result<Vec<PointId>> {
        let before = chain
            .built
            .stage_solid(index)
            .ok_or_eyre("missing edge support")?;
        let topology = before.topology()?;
        let (sketch, _) = self.recipe.body(grown.body());
        let levels = self.recipe.levels(grown.body())?;
        let map = grown.frame().map(&self.recipe)?;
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
                let mut ends = [edge.start(), edge.end()].map(|end| map.point(end));
                ends.sort_by(|a, b| a.z.total_cmp(&b.z));
                let mut found = grown.corners().iter().filter(|&&corner| {
                    let [x, y] = sketch.place(corner);
                    levels
                        .into_iter()
                        .zip(ends)
                        .all(|(z, p)| p.distance_to(v3(x, y, z)) < SPECK)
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
            FormulaExpr::Sin(of) => self.lower_expr(of)?.through(Function::Sin),
            FormulaExpr::Cos(of) => self.lower_expr(of)?.through(Function::Cos),
            FormulaExpr::Tan(of) => self.lower_expr(of)?.through(Function::Tan),
            FormulaExpr::Sqrt(_) => bail!("square roots are unsupported"),
            FormulaExpr::Floor(_) => bail!("floor is unsupported"),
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

#[cfg(test)]
mod recomputed;
