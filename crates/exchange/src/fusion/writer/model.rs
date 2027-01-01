//! Lower only the expressions reached from retained features

pub(super) mod assembly;
mod axial;
mod contract;
mod gear;
mod grow;
mod loft;
mod mechanical;
mod outline;
mod pattern;
mod place;
mod preflight;
mod short;
mod solids;
mod thread;
mod tilted;
mod turned;
mod worm;

use crate::{Outcome, Transfer};
use eyre::{OptionExt, Result, WrapErr, bail, ensure, eyre};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use feruscad_files::parametric::{
    Check, Depth, EdgeName, Formula, FormulaExpr, FormulaOp as Op, Key, Limit, Origin,
    ParametricModel, PlannedBody, PlannedDrillHead, PlannedFeature, PlannedLoop, PlannedRule,
    RebuiltBody, Support, Work,
};
use feruscad_kernel::{Direction, Solid, Surface, v3};

use super::Unsupported;
use super::formula::{Extreme, Formula as Expr, Function, Kind, Sign};
use super::range::{Range, Side};
use super::recipe::{
    Along, BodyId, Curve, CurveId, Part, PointId, Recipe, Rule, SizeId, Sketch, Stated,
};
use feruscad_units::Dimension;

use grow::{Chain, Drawn, Grown};
use outline::Sheet;
use place::{Frame, Laid, Shift, Way};

use super::tolerance::SPECK;

pub(super) use grow::{Fit, Milestone};
pub(super) use preflight::preflight;
pub(super) use solids::translate as translate_solids;

const HALF: f64 = 180.0;

/// The reason of a transfer for an equation of a length that the source needs above 0
const POSITIVE_LENGTH: &str = "positive_length";

/// The reason of a transfer for a parameter that Fusion does not keep whole and within its limits
const INTEGER_LIMITS: &str = "integer_limits";

/// The most characters of an equation. The format library reads no more than 256
const MOST_WORDS: usize = 240;

/// The most operations of a limit whose names are spelled out
const MOST_PARTS: usize = 4096;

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

/// Preserve the author's plane and the two-sided reach of plain drills.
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
            on: on @ Support::Plane(_),
            ..
        } = &step.work
            && matches!(
                plan.then[index].work,
                Work::Pocket {
                    on: Support::Face(_),
                    ..
                }
            )
            && let Work::Pocket { on: target, .. } = &mut plan.to_mut().then[index].work
        {
            *target = on.clone();
        }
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
    source: &PlannedBody,
    part: &PlannedBody,
    built: &RebuiltBody,
    prefix: usize,
) -> Result<Translated> {
    preflight::sketch_rules(source, prefix)?;
    let mut work = Translation::new(model, contract::facts(model, source))?;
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
            fit: grown.fit(),
        });
    }
    Ok(Translated {
        recipe: work.recipe,
        milestones: work.milestones,
        assumptions: work.assumptions,
    })
}

/// What becomes of a parameter that the recipe does not have yet
#[derive(Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// It gets a size in the file
    Added,
    /// Its own formula stands for it, and the file does not get its name
    SpelledOut,
}

type Declarations = BTreeMap<SizeId, RangeInclusive<f64>>;

struct Translation<'a> {
    model: &'a ParametricModel,
    recipe: Recipe,
    milestones: Vec<Milestone>,
    assumptions: Vec<Transfer>,
    /// The features that a sweep makes as a thread
    threads: BTreeSet<Key>,
    /// Coordinates shared by several driven endpoints.
    places: Vec<(Expr, SizeId)>,
    /// What the source guarantees about sizes that the recipe does not have yet
    promised: Vec<contract::Fact>,
    declared: Declarations,
}

/// A drawn sketch with its points by their names
struct Drawing {
    sketch: Sketch,
    points: BTreeMap<Key, PointId>,
    lines: Vec<([PointId; 2], CurveId)>,
    /// The guide along x of the source, in a sketch that sizes turn
    heading: Option<CurveId>,
    /// The corners between two lines of the outline, whose upright edges can be finished
    corners: Vec<PointId>,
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
        Ok((self.helper([start, end]), false))
    }

    /// The rule that puts one point straight beside or above another in the source
    fn aligned(&mut self, [a, b]: [PointId; 2], is_along_x: bool) -> Rule {
        let known = self.known_line(a, b);
        let Some(heading) = self.heading else {
            let ends = [a, b].map(Part::Point);
            return match (known, is_along_x) {
                (Some(line), true) => Rule::Horizontal(line),
                (Some(line), false) => Rule::Vertical(line),
                (None, true) => Rule::Level(ends[0], ends[1]),
                (None, false) => Rule::Plumb(ends[0], ends[1]),
            };
        };
        let line = known.unwrap_or_else(|| self.helper([a, b]));
        if is_along_x {
            Rule::Parallel(heading, line)
        } else {
            Rule::Perpendicular(heading, line)
        }
    }

    /// A line that only helps
    fn helper(&mut self, [start, end]: [PointId; 2]) -> CurveId {
        let line = self.sketch.guide(Curve::Line { start, end });
        self.lines.push(([start, end], line));
        line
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
        let expr = self.shortened(expr, name)?;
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

    /// The formula with sizes of their own for parts of one that is too long for a file
    fn shortened(&mut self, mut expr: Expr, name: &str) -> Result<Expr> {
        loop {
            let words = |own: &Expr| self.recipe.words(own);
            if !short::is_longer(&expr, MOST_WORDS, words) {
                return Ok(expr);
            }
            let can_be_size = |own: &Expr| !own.is_fixed() && self.recipe.kind_of(own).is_ok();
            let part = short::longest_part(&expr, MOST_WORDS, words, can_be_size);
            let part =
                part.ok_or_else(|| Unsupported("an equation is too long for a file".into()))?;
            let part = part.clone();
            let size = self.generated(part.clone(), &format!("{name}_part"))?;
            expr = expr.with_size(&part, size);
        }
    }

    /// An amount of a step without a name of its own
    fn stated(&mut self, expr: Expr, kind: Kind, name: &str) -> Result<Stated> {
        let expr = self.shortened(expr, name)?;
        self.recipe.stated(expr, kind)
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
            FormulaExpr::PositiveLength(own) => {
                let own = self.lower_expr(own)?;
                self.declare(&own, Range::ABOVE_ZERO)?;
                Shift::of(own)
            }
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
        let level = level.map(|level| self.stated(level, Kind::Length, "level"));
        let mut sketch = Sketch::default();
        let [left, front] = [at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?];
        let [a, b, c, d] = [[0., 0.], [size.x, 0.], [size.x, size.y], [0., size.y]]
            .map(|[x, y]| sketch.point(left + x, front + y));
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        let width = self.size(&Formula::mm(size.x), "stored_width")?;
        let depth = self.size(&Formula::mm(size.y), "stored_depth")?;
        let height = self.size(&Formula::mm(size.z), "stored_height")?;
        self.pinned(&mut sketch, Part::Origin, a, [&at[0], &at[1]], "stored")?;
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
        let mut sketch = Sketch::default();
        let mut points = BTreeMap::new();
        for (name, at) in &state.places {
            let [x, y] = laid.solved(*at, &self.recipe)?;
            points.insert(name.clone(), sketch.point(x, y));
        }
        let mut drawing = Drawing {
            sketch,
            points,
            lines: Vec::new(),
            heading: None,
            corners: Vec::new(),
        };
        let turns = |rule: &PlannedRule| {
            matches!(
                rule,
                PlannedRule::Horizontal { .. } | PlannedRule::Vertical { .. }
            )
        };
        if let Some(angle) = &laid.spin
            && (planned.rules().iter().any(turns)
                || outline::loops(planned)
                    .any(|own| matches!(own, PlannedLoop::RoundedRectangle { .. })))
        {
            drawing.heading = Some(self.heading(&mut drawing.sketch, angle, step)?);
        }
        match (outline, outline::plain(planned.outline())) {
            (Outline::AsPlanned, _) => {
                let sheet = Sheet { laid, step };
                let corners = self.draw(&mut drawing, sheet, planned.outline())?;
                let is_between_lines = |corner: &PointId| drawing.sketch.corner(*corner).is_ok();
                drawing.corners = corners.into_iter().filter(is_between_lines).collect();
                for own in planned.holes() {
                    self.draw(&mut drawing, sheet, own)?;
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
            self.rule(&mut drawing, drawn, rule, laid)?;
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

    /// A guide from the origin in the direction that x of the source has for any angle
    fn heading(&mut self, sketch: &mut Sketch, angle: &Expr, step: &Key) -> Result<CurveId> {
        const LONG: f64 = 10.0;
        let along = |function| {
            let long = Expr::amount(LONG, Kind::Length)?;
            Shift::of(long.both(Sign::Times, angle.clone().through(function)))
        };
        let [x, y] = [along(Function::Cos)?, along(Function::Sin)?];
        let start = sketch.point(0.0, 0.0);
        let end = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
        sketch.rules([Rule::Coincident(Part::Origin, Part::Point(start))]);
        let name = format!("{step}_heading");
        self.pinned(sketch, Part::Origin, end, [&x, &y], &name)?;
        Ok(sketch.guide(Curve::Line { start, end }))
    }

    /// Holds a point at a way along x and y of the file from another one
    ///
    /// A dimension of a sketch has no sign. Fusion mirrors a point without a word when its dimension
    /// reaches 0, and a formula below 0 leaves it on the side that it had. So only a way that never
    /// changes sides gets a dimension of its own, and any other one goes on from a datum
    fn pinned(
        &mut self,
        sketch: &mut Sketch,
        from: Part,
        point: PointId,
        way: [&Shift; 2],
        name: &str,
    ) -> Result<()> {
        let [x, y] = way;
        let at = Part::Point(point);
        if x.formula().is_none() && y.formula().is_none() {
            sketch.rules([Rule::Coincident(from, at)]);
            return Ok(());
        }
        for (own, along) in [(x, Along::X), (y, Along::Y)] {
            let (axis, aligned): (_, fn(Part, Part) -> Rule) = match along {
                Along::X => ("x", Rule::Plumb),
                _ => ("y", Rule::Level),
            };
            let name = format!("{name}_{axis}");
            let Some(own) = own.formula() else {
                sketch.rules([aligned(from, at)]);
                continue;
            };
            self.way_along(sketch, [from, at], along, own, &name)?;
        }
        Ok(())
    }

    /// The rules for the way along an axis from one point to another one
    fn way_along(
        &mut self,
        sketch: &mut Sketch,
        ends: [Part; 2],
        along: Along,
        way: &Expr,
        name: &str,
    ) -> Result<()> {
        if let Some(own) = self.recipe.sided(way)
            && self
                .recipe
                .stated(own.size().clone(), Kind::Length)?
                .value()
                > SPECK
        {
            let size = self.generated(own.into_size(), name)?;
            sketch.rules([Rule::Distance(ends[0], ends[1], along, size)]);
            return Ok(());
        }
        self.signed_distance(sketch, ends, along, way, name)
    }

    /// A distance that can go to both sides of a point
    ///
    /// A helping point lies on the negative side by 1 mm more
    /// than the distance is long, and the dimension goes on from there, which is above 0 for any
    /// distance
    fn signed_distance(
        &mut self,
        sketch: &mut Sketch,
        [from, to]: [Part; 2],
        along: Along,
        way: &Expr,
        name: &str,
    ) -> Result<()> {
        let one = Expr::amount(1.0, Kind::Length)?;
        let size = match way {
            Expr::Negative(own) => (**own).clone(),
            own => own.clone(),
        };
        let back = size.through(Function::Abs).both(Sign::Plus, one);
        // the same distance to both sides goes on from one point
        let known = sketch.all_rules().iter().find_map(|rule| match *rule {
            Rule::Distance(a, b, own, size)
                if a == from && own == along && *self.recipe.named(size).formula() == back =>
            {
                Some((b, size))
            }
            _ => None,
        });
        if let Some((datum, back)) = known {
            let ahead = Expr::Size(back).both(Sign::Plus, way.clone());
            let ahead = self.generated(ahead, name)?;
            sketch.rules([Rule::Distance(datum, to, along, ahead)]);
            return Ok(());
        }
        let back = self.generated(back, &format!("{name}_datum"))?;
        let ahead = Expr::Size(back).both(Sign::Plus, way.clone());
        let ahead = self.generated(ahead, name)?;
        let [x, y] = match from {
            Part::Origin => [0.0, 0.0],
            Part::Point(point) => sketch.place(point),
            Part::Curve(_) => bail!("a signed distance starts at a point"),
        };
        let far = self.recipe.length(back)?.mm();
        let (datum, aligned) = match along {
            Along::X => (
                sketch.point(x - far, y),
                Rule::Level as fn(Part, Part) -> Rule,
            ),
            Along::Y => (sketch.point(x, y - far), Rule::Plumb as _),
            Along::Shortest => bail!("a signed distance goes along an axis"),
        };
        let datum = Part::Point(datum);
        sketch.rules([
            aligned(from, datum),
            Rule::Distance(from, datum, along, back),
            Rule::Distance(datum, to, along, ahead),
        ]);
        Ok(())
    }

    fn rule(
        &mut self,
        drawing: &mut Drawing,
        drawn: Drawn<'_>,
        rule: &PlannedRule,
        laid: &Laid,
    ) -> Result<()> {
        let step = drawn.step;
        let rules = match rule {
            PlannedRule::DistanceX { .. }
            | PlannedRule::DistanceY { .. }
            | PlannedRule::Parallel { .. }
            | PlannedRule::Perpendicular { .. }
            | PlannedRule::Midpoint { .. }
            | PlannedRule::Symmetric { .. }
            | PlannedRule::PointOnCircle { .. }
            | PlannedRule::TangentLineCircle { .. } => bail!(preflight::unsupported_rule(rule)),
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let [x, y] = self.in_file(laid, [x, y])?;
                let at = drawing.point(point)?;
                let name = format!("{step}_{point}");
                let sketch = &mut drawing.sketch;
                return self.pinned(sketch, Part::Origin, at, [&x, &y], &name);
            }
            PlannedRule::Horizontal { a, b } | PlannedRule::Vertical { a, b } => {
                let is_along_x =
                    matches!(rule, PlannedRule::Horizontal { .. }) != laid.axes.is_swapped;
                let ends = [drawing.point(a)?, drawing.point(b)?];
                vec![drawing.aligned(ends, is_along_x)]
            }
            PlannedRule::Distance { a, b, length } => {
                let ends = [drawing.point(a)?, drawing.point(b)?].map(Part::Point);
                let name = format!("{step}_{a}_{b}");
                let way = self.expr(length)?;
                if laid.flip.is_some() {
                    return self.loose_distance(drawing, drawn, [a, b], (&way, laid), &name);
                }
                let Some(own) = self.recipe.sided(&way) else {
                    return self.loose_distance(drawing, drawn, [a, b], (&way, laid), &name);
                };
                ensure!(
                    own.side() == Side::Above,
                    "the distance {length} is below 0"
                );
                let size = self.generated(own.into_size(), &name)?;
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

    /// A distance that can change sign in the file needs an axis and a datum.
    fn loose_distance(
        &mut self,
        drawing: &mut Drawing,
        drawn: Drawn<'_>,
        [a, b]: [&Key; 2],
        (way, laid): (&Expr, &Laid),
        name: &str,
    ) -> Result<()> {
        let is_along = |rule: &PlannedRule| match rule {
            PlannedRule::Horizontal { a: c, b: d } if [c, d] == [a, b] || [d, c] == [a, b] => {
                Some(laid.axes.is_swapped)
            }
            PlannedRule::Vertical { a: c, b: d } if [c, d] == [a, b] || [d, c] == [a, b] => {
                Some(!laid.axes.is_swapped)
            }
            _ => None,
        };
        let is_upright = drawn.sketch.rules().iter().find_map(is_along);
        let is_upright = match (&laid.flip, &laid.spin, is_upright) {
            (_, None, Some(axis)) => axis,
            (Some(_), Some(_), _) => bail!(
                "a rotated reversible face cannot use a distance dimension between {a} and {b}"
            ),
            (Some(_), None, None) => bail!(
                "the distance between {a} and {b} on a reversible face needs a horizontal or vertical constraint"
            ),
            (None, Some(_), _) => bail!(
                "a rotated sketch can use a distance dimension between {a} and {b} only if the source keeps it above 0"
            ),
            (None, None, None) => bail!(
                "nothing in the source keeps the distance between {a} and {b} above 0, and it does not run along an axis"
            ),
        };
        let ends = [drawing.point(a)?, drawing.point(b)?];
        let [from, to] = ends.map(|own| drawing.sketch.place(own));
        let (along, far) = if is_upright {
            (Along::Y, to[1] - from[1])
        } else {
            (Along::X, to[0] - from[0])
        };
        let way = if far < 0.0 {
            way.clone().negated()
        } else {
            way.clone()
        };
        let way = match &laid.flip {
            Some(flip) if is_upright != laid.axes.is_swapped => way.both(Sign::Times, flip.clone()),
            _ => way,
        };
        let ends = ends.map(Part::Point);
        self.signed_distance(&mut drawing.sketch, ends, along, &way, name)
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
        let is_turned = is_from_turned != is_to_turned;
        let expr = self.expr(formula)?;
        // the angle of a sketch has no sign, and no helping line keeps one that turns over
        let positive = self.recipe.sided(&expr);
        let positive = positive.filter(|own| self.recipe.range(own.size()).is_below(HALF));
        let positive = positive.ok_or_else(|| {
            eyre!(
                "nothing in the source keeps the angle {formula} between two lines on one side of 0 and of half a turn"
            )
        })?;
        let positive = positive.into_size();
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

impl<'a> Translation<'a> {
    fn new(model: &'a ParametricModel, promised: Vec<contract::Fact>) -> Result<Self> {
        let names = model.parameters().formulas().iter();
        Ok(Self {
            model,
            recipe: Recipe::with_names(names.map(|(name, _)| name.as_str()))?,
            milestones: Vec::new(),
            assumptions: Vec::new(),
            threads: BTreeSet::new(),
            places: Vec::new(),
            promised,
            declared: Declarations::default(),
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
        let sketch = self.recipe.sketch_of_body(grown.body());
        let levels = self.recipe.levels(grown.body())?;
        let map = grown.frame().map(&self.recipe)?;
        edges
            .iter()
            .map(|EdgeName([a, b])| {
                self.refuse_thread_wall(a)?;
                self.refuse_thread_wall(b)?;
                let a = topology.named_face(a)?;
                let b = topology.named_face(b)?;
                let mut found = topology.edges().iter().filter(|edge| {
                    let sides = edge.face_ids();
                    sides.contains(&a.id()) && sides.contains(&b.id())
                });
                let (Some(edge), None) = (found.next(), found.next()) else {
                    bail!(Unsupported("ambiguous edge".into()));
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
                    _ => bail!(Unsupported(
                        "finish needs a unique upright corner of the base".into()
                    )),
                }
            })
            .collect()
    }

    fn expr(&mut self, f: &Formula) -> Result<Expr> {
        self.lower_expr(f.view())
    }

    fn lower_expr(&mut self, expr: &FormulaExpr) -> Result<Expr> {
        self.lower_with(expr, Missing::Added)
    }

    fn lower_with(&mut self, expr: &FormulaExpr, missing: Missing) -> Result<Expr> {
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
                if let Some(id) = self.recipe.parameter(k.as_str()) {
                    return Ok(Expr::Size(id));
                }
                let formula = contract::parameter(self.model, k)
                    .ok_or_else(|| eyre!("missing parameter {k}"))?;
                let expr = self
                    .lower_with(formula.view(), missing)
                    .wrap_err_with(|| k.to_string())?;
                if missing == Missing::SpelledOut {
                    ensure!(!formula.is_fixed(), "the file does not have {k}");
                    ensure!(expr.parts().len() < MOST_PARTS, "{k} is too long");
                    return Ok(expr);
                }
                let expr = self.shortened(expr, k.as_str())?;
                let id = self.recipe.add_parameter(k.as_str(), expr)?;
                let own = Expr::Size(id);
                self.parameter_limits(k, id);
                if let Some(bounds) = self.model.parameters().integer_bounds(k) {
                    let bounds = bounds.clone();
                    if self.recipe.declare(own.clone(), Range::from(&bounds))? {
                        self.restrict(id, f64::from(*bounds.start())..=f64::from(*bounds.end()));
                    }
                    self.assumed_count(k, &bounds);
                }
                self.keep_promises()?;
                own
            }
            FormulaExpr::Negative(a) => Expr::Negative(Box::new(self.lower_with(a, missing)?)),
            FormulaExpr::PositiveLength(of) => {
                let own = self.lower_with(of, missing)?;
                if missing == Missing::Added {
                    self.declare(&own, Range::ABOVE_ZERO)?;
                    self.assumed_positive(&own);
                }
                own
            }
            FormulaExpr::Sin(of) => self.lower_with(of, missing)?.through(Function::Sin),
            FormulaExpr::Cos(of) => self.lower_with(of, missing)?.through(Function::Cos),
            FormulaExpr::Tan(of) => self.lower_with(of, missing)?.through(Function::Tan),
            FormulaExpr::Sqrt(of) => {
                let own = self.lower_with(of, missing)?;
                self.recipe.root(own)?
            }
            FormulaExpr::Floor(of) => self.lower_with(of, missing)?.through(Function::Floor),
            FormulaExpr::Absolute(of) => self.lower_with(of, missing)?.through(Function::Abs),
            FormulaExpr::Squared(of) => {
                let own = self.lower_with(of, missing)?;
                own.clone().both(Sign::Times, own)
            }
            FormulaExpr::Both(left, op, right) => {
                let (left, right) = (
                    self.lower_with(left, missing)?,
                    self.lower_with(right, missing)?,
                );
                match op {
                    Op::Minimum => left.or(Extreme::Least, right),
                    Op::Maximum => left.or(Extreme::Most, right),
                    Op::Plus => left.both(Sign::Plus, right),
                    Op::Minus => left.both(Sign::Minus, right),
                    Op::Times => left.both(Sign::Times, right),
                    Op::Over => left.both(Sign::Over, right),
                }
            }
        })
    }

    fn restrict(&mut self, id: SizeId, bounds: RangeInclusive<f64>) {
        self.declared
            .entry(id)
            .and_modify(|old| {
                *old = old.start().max(*bounds.start())..=old.end().min(*bounds.end());
            })
            .or_insert(bounds);
    }

    fn declare(&mut self, of: &Expr, bounds: Range) -> Result<bool> {
        let accepted = self.recipe.declare(of.clone(), bounds)?;
        if accepted
            && let Expr::Size(id) = of
            && bounds.is_never_below_zero()
        {
            self.restrict(*id, 0.0..=f64::INFINITY);
        }
        Ok(accepted)
    }

    /// Exact comparisons against constants, excluding limits with measurement slack.
    fn parameter_limits(&mut self, key: &Key, id: SizeId) {
        let model = self.model;
        for (requirement, _) in model.requirements() {
            let Check::Formula { left, limit, right } = &requirement.check else {
                continue;
            };
            let (end, reversed) = match (left.view(), right.view()) {
                (FormulaExpr::Parameter(k), _) if k == key && right.is_fixed() => (right, false),
                (_, FormulaExpr::Parameter(k)) if k == key && left.is_fixed() => (left, true),
                _ => continue,
            };
            let lower = match limit {
                Limit::Greater | Limit::GreaterOrEqual => !reversed,
                Limit::Less | Limit::LessOrEqual => reversed,
                Limit::Equal | Limit::NotEqual | Limit::AtLeast | Limit::AtMost => continue,
            };
            let Ok(value) = self.value(end) else { continue };
            let bounds = if lower {
                value..=f64::INFINITY
            } else {
                f64::NEG_INFINITY..=value
            };
            if bounds.contains(&self.recipe.named(id).value()) {
                self.restrict(id, bounds);
            }
        }
    }

    /// Takes in what the source guarantees about sizes that the recipe now has
    ///
    /// A limit can name something that the file never has, such as a name that only the requirement
    /// reads. It counts as soon as the recipe has all that the name follows
    fn keep_promises(&mut self) -> Result<()> {
        let recipe = &self.recipe;
        let has = |names: &BTreeSet<Key>| {
            let mut names = names.iter();
            names.all(|name| recipe.parameter(name.as_str()).is_some())
        };
        let ready = self.promised.extract_if(.., |own| has(&own.needs));
        let ready: Vec<_> = ready.map(|own| (own, Missing::Added)).collect();
        // one that gets its names later counts once more, as then it also bounds the sizes themselves
        let early = self.promised.iter_mut().filter_map(|own| {
            own.sources.take_if(|names| has(names))?;
            Some((own.clone(), Missing::SpelledOut))
        });
        let early: Vec<_> = early.collect();
        for (contract::Fact { of, bounds, .. }, missing) in ready.into_iter().chain(early) {
            // one that Fusion has no formula for proves nothing about the formulas of the file
            let Ok(of) = self.lower_with(of.view(), missing) else {
                continue;
            };
            if self.recipe.has_value(&of) {
                self.declare(&of, bounds)?;
            }
        }
        Ok(())
    }

    /// States that a formula stays within bounds, as the source refuses anything else
    fn holds(&mut self, own: &Expr, bounds: Range, item: &str, why: &str) -> Result<()> {
        if own.is_fixed() {
            return Ok(());
        }
        let words = self.recipe.words(own);
        ensure!(self.declare(own, bounds)?, "{words} is out of its bounds");
        self.source_limit(item, why);
        Ok(())
    }

    fn hole_limit(&mut self, id: SizeId) {
        let size = self.recipe.named(id);
        let name = size.name().to_owned();
        let unit = match size.kind() {
            Kind::Length => " mm",
            Kind::Angle => " deg",
            Kind::Number => "",
        };
        let range = &self.declared[&id];
        let (lo, hi) = (range.start(), range.end());
        let limit = if !hi.is_finite() {
            format!("{name} >= {lo}{unit}")
        } else if !lo.is_finite() {
            format!("{name} <= {hi}{unit}")
        } else {
            format!("{lo}{unit} <= {name} <= {hi}{unit}")
        };
        self.source_limit(
            &name,
            &format!("stock at or above ground for the Hole was established using the declared range {limit}"),
        );
    }

    fn source_limit(&mut self, item: &str, why: &str) {
        let note = super::evidence(
            item,
            "equation",
            crate::Origin::Inferred,
            Outcome::Translated,
            "source_limits",
        )
        .detail(format!(
            "The equations rely on a limit of the source: {why}"
        ));
        let is_noted =
            |own: &Transfer| own.item == note.item && own.consequence == note.consequence;
        if !self.assumptions.iter().any(is_noted) {
            self.assumptions.push(note);
        }
    }

    /// Notes that no equation of Fusion refuses a number that is not whole or out of its limits
    fn assumed_count(&mut self, name: &Key, bounds: &RangeInclusive<i32>) {
        let (low, high) = (bounds.start(), bounds.end());
        self.assumptions.push(
            super::evidence(
                name.as_str(),
                "parameter",
                crate::Origin::Authored,
                Outcome::Unsupported,
                INTEGER_LIMITS,
            )
            .detail(format!(
                "The source only takes whole numbers from {low} to {high}. Fusion takes any number for this parameter"
            )),
        );
    }

    /// Notes that the source refuses a length that is not above 0, which no equation of Fusion does
    fn assumed_positive(&mut self, own: &Expr) {
        if own.is_fixed() {
            return;
        }
        let words = self.recipe.words(own);
        let is_noted = |note: &Transfer| note.reason == POSITIVE_LENGTH && note.item == words;
        if self.assumptions.iter().any(is_noted) {
            return;
        }
        self.assumptions.push(
            super::evidence(
                &words,
                "equation",
                crate::Origin::Inferred,
                Outcome::Translated,
                POSITIVE_LENGTH,
            )
            .detail(format!("The equation assumes that {words} stays above 0")),
        );
    }
}

#[cfg(test)]
mod recomputed;
