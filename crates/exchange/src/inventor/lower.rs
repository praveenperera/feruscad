//! Bind shared model formulas and solved sketches to Inventor records
use super::{
    graph::{Circle, CircleId, LineId, PointId, Region, Relation, Ring, Side, Sketch},
    parameters::{Expression, Operator, ParameterId, Parameters},
};
use eyre::{Result, bail, ensure, eyre};
use feruscad_files::parametric::{
    Formula, FormulaExpr, FormulaOp, Key, Parameters as SharedParameters, PlannedLoop, PlannedRule,
    PlannedSketch, SketchState,
};
use std::collections::BTreeMap;

/// Known unit symbols and constants in Inventor expressions
const TAKEN: &[&str] = &[
    "mm", "cm", "m", "um", "nm", "km", "in", "ft", "yd", "mi", "mil", "deg", "rad", "grad", "ul",
    "PI", "E", "g", "kg", "mg", "lb", "lbm", "oz", "s", "ms", "min", "hr", "Hz", "rpm", "N", "kN",
    "lbf", "J", "W", "kW", "hp", "Pa", "kPa", "MPa", "GPa", "psi", "ksi", "bar", "V", "A", "K",
    "C", "F", "T", "H", "S", "Wb", "Ohm", "cd", "mol", "lm", "lx", "l", "L",
];

#[derive(Debug, thiserror::Error)]
#[error("unsupported equation for {0}")]
pub struct UnsupportedParameter(pub Key);

pub struct Sizes<'a> {
    pub source: &'a SharedParameters,
    pub own: Parameters,
    // reserve all source names even when their equations are never needed
    formulas: BTreeMap<&'a str, &'a Formula>,
    links: BTreeMap<Key, ParameterId>,
}

impl<'a> Sizes<'a> {
    pub fn new(source: &'a SharedParameters) -> Self {
        Self {
            source,
            own: Parameters::default(),
            formulas: source
                .formulas()
                .iter()
                .map(|(key, f)| (key.as_str(), f))
                .collect(),
            links: BTreeMap::new(),
        }
    }
    pub fn translated(&self, key: &Key) -> Option<ParameterId> {
        self.links.get(key).copied()
    }

    fn take(&mut self, key: &Key) -> Result<ParameterId> {
        if let Some(id) = self.links.get(key) {
            return Ok(*id);
        }
        let name = key.as_str();
        let formula = self
            .formulas
            .get(name)
            .copied()
            .ok_or_else(|| eyre!("missing {key}"))?;
        let hole = crate::parametric::printer_hole(self.source, key);
        let id = self
            .expression(hole.as_ref().unwrap_or(formula).view())
            .and_then(|term| {
                if TAKEN.contains(&name) {
                    self.add(name, term)
                } else {
                    self.own.add(name, term)
                }
            })
            .map_err(|error| {
                if error.is::<UnsupportedParameter>() {
                    error
                } else {
                    error.wrap_err(UnsupportedParameter(key.clone()))
                }
            })?;
        self.links.insert(key.clone(), id);
        Ok(id)
    }

    fn expression(&mut self, node: &FormulaExpr) -> Result<Expression> {
        Ok(match node {
            FormulaExpr::Value(q) => {
                let same = |unit: Formula| matches!(unit.view(), FormulaExpr::Value(v) if v.dimension == q.dimension);
                let n = q.value.abs();
                let term = if same(Formula::mm(1.)) {
                    Expression::Length(n)
                } else if same(Formula::degrees(1.)) {
                    Expression::Degrees(n)
                } else if same(Formula::number(1.)) {
                    Expression::Number(n)
                } else {
                    bail!("unsupported parameter unit")
                };
                if q.value < 0. { term.negative() } else { term }
            }
            FormulaExpr::Parameter(name) => Expression::Parameter(self.take(name)?),
            FormulaExpr::Negative(v) => self.expression(v)?.negative(),
            FormulaExpr::Both(a, op, b) => {
                let op = match op {
                    FormulaOp::Plus => Operator::Plus,
                    FormulaOp::Minus => Operator::Minus,
                    FormulaOp::Times => Operator::Times,
                    FormulaOp::Over => Operator::Over,
                    FormulaOp::Minimum => bail!("minimum is unsupported"),
                    FormulaOp::Maximum => bail!("maximum has no Inventor binding"),
                };
                Expression::pair(op, self.expression(a)?, self.expression(b)?)
            }
            FormulaExpr::Squared(_) => bail!("square has no Inventor binding"),
            FormulaExpr::PositiveLength(_) => bail!("unsupported positive length constraint"),
            FormulaExpr::Sin(_)
            | FormulaExpr::Cos(_)
            | FormulaExpr::Tan(_)
            | FormulaExpr::Sqrt(_) => bail!("trigonometry and square roots are unsupported"),
            FormulaExpr::Absolute(_) => bail!("absolute value has no Inventor binding"),
            FormulaExpr::Floor(_) => bail!("floor has no Inventor binding"),
        })
    }

    pub fn size(
        &mut self,
        wish: &str,
        formula: &Formula,
        shape: impl FnOnce(Expression) -> Expression,
    ) -> Result<ParameterId> {
        let term = shape(self.expression(formula.view())?);
        self.add(wish, term)
    }

    pub fn add(&mut self, wish: &str, term: Expression) -> Result<ParameterId> {
        let mut name = wish.to_owned();
        let mut number = 1;
        while self.formulas.contains_key(name.as_str())
            || TAKEN.contains(&name.as_str())
            || self.own.find(&name).is_ok()
        {
            number += 1;
            name = format!("{wish}_{number}");
        }
        self.own.add(&name, term)
    }

    fn mm(&self, formula: &Formula) -> Result<f64> {
        Ok(self.source.value_of(formula)?.value)
    }

    pub fn draw(
        &mut self,
        step: &Key,
        plan: &PlannedSketch,
        state: &SketchState,
    ) -> Result<(Sketch, Region)> {
        let plane = state.plane;
        ensure!(
            plane.x().vector().x == 1.
                && plane.y().vector().y.abs() == 1.
                && plane.x().vector().z == 0.
                && plane.y().vector().z == 0.
                && plane.origin().x == 0.
                && plane.origin().y == 0.,
            "only XY sketches are supported"
        );
        let mirrored = plane.y().vector().y < 0.;
        let mut drawing = Drawing {
            sizes: self,
            step,
            mirrored,
            places: BTreeMap::new(),
            sketch: Sketch {
                name: format!("{step}_sketch"),
                z: 0.,
                points: vec![[0., 0.]],
                lines: vec![],
                circles: vec![],
                relations: vec![Relation::Fixed(ORIGIN)],
            },
        };
        for (key, place) in &state.places {
            drawing
                .places
                .insert(key.clone(), PointId(drawing.sketch.points.len()));
            drawing
                .sketch
                .points
                .push([place.x, if mirrored { -place.y } else { place.y }]);
        }
        let outer = drawing.ring(plan.outline())?;
        let inner = plan
            .holes()
            .iter()
            .map(|r| drawing.ring(r))
            .collect::<Result<_>>()?;
        for (index, rule) in plan.rules().iter().enumerate() {
            drawing.rule(index, rule)?;
        }
        for &(a, b) in &drawing.sketch.lines {
            ensure!(
                drawing.sketch.points[a.0] != drawing.sketch.points[b.0],
                "collapsed sketch line"
            );
        }
        Ok((drawing.sketch, Region { outer, inner }))
    }
}
/// The first point of every sketch
const ORIGIN: PointId = PointId(0);

/// A sketch while its rules are translated
struct Drawing<'s, 'a> {
    sizes: &'s mut Sizes<'a>,
    step: &'s Key,
    mirrored: bool,
    places: BTreeMap<Key, PointId>,
    sketch: Sketch,
}

impl Drawing<'_, '_> {
    fn point(&self, key: &Key) -> Result<PointId> {
        let found = self.places.get(key).copied();
        found.ok_or_else(|| eyre!("the rebuild has no place for {key}"))
    }

    fn size(
        &mut self,
        wish: &str,
        formula: &Formula,
        shape: impl Fn(Expression) -> Expression,
    ) -> Result<ParameterId> {
        self.sizes
            .size(&format!("{}_{wish}", self.step), formula, shape)
    }

    fn ring(&mut self, ring: &PlannedLoop) -> Result<Ring> {
        match ring {
            PlannedLoop::Profile2d(_) => bail!("computed profiles are unsupported"),
            PlannedLoop::RoundedRectangle { .. } => bail!("rounded rectangles are unsupported"),
            PlannedLoop::Circle { center, radius } => {
                let radius = self.size(&format!("{center}_radius"), radius, |it| it)?;
                let center = self.point(center)?;
                self.sketch.circles.push(Circle { center, radius });
                let circle = CircleId(self.sketch.circles.len() - 1);
                Ok(Ring::Circle(circle))
            }
            PlannedLoop::UnorientedPolygon(_) => bail!("unresolved polygon winding"),
            PlannedLoop::Polygon(keys) => {
                let points = keys
                    .iter()
                    .map(|key| self.point(key))
                    .collect::<Result<Vec<_>>>()?;
                let mut lines = vec![];
                for (at, from) in points.iter().enumerate() {
                    let to = points[(at + 1) % points.len()];
                    // seen from the other side, a line runs the other way
                    let line = if self.mirrored {
                        (to, *from)
                    } else {
                        (*from, to)
                    };
                    self.sketch.lines.push(line);
                    lines.push(Side {
                        index: at,
                        line: LineId(self.sketch.lines.len() - 1),
                    });
                }
                if self.mirrored {
                    lines.reverse();
                }
                Ok(Ring::Lines(lines))
            }
        }
    }

    /// The line between two points with whether it runs the other way
    fn drawn(&self, a: PointId, b: PointId) -> Option<(LineId, bool)> {
        let lines = self.sketch.lines.iter().enumerate();
        let mut found = lines.filter_map(|(at, line)| {
            let turned = *line == (b, a);
            (turned || *line == (a, b)).then_some((LineId(at), turned))
        });
        found.next()
    }

    /// The same. A line that no outline has is added, which makes it one that only helps
    fn line(&mut self, a: PointId, b: PointId) -> LineId {
        self.drawn(a, b)
            .map_or_else(|| self.helper(a, b), |it| it.0)
    }

    fn helper(&mut self, a: PointId, b: PointId) -> LineId {
        self.sketch.lines.push((a, b));
        LineId(self.sketch.lines.len() - 1)
    }

    /// A line that runs from the first point to the second
    fn directed(&mut self, a: PointId, b: PointId) -> LineId {
        match self.drawn(a, b) {
            Some((line, false)) => line,
            _ => self.helper(a, b),
        }
    }

    /// Ties a point to the origin along one axis. A dimension has no sign, so its order says on which side the point is
    fn place(&mut self, key: &Key, at: PointId, axis: usize, formula: &Formula) -> Result<()> {
        let value = self.sizes.mm(formula)?;
        let turned = axis == 1 && self.mirrored;
        if value == 0. {
            // a dimension of zero has no side, so a formula that only comes to zero now is lost
            ensure!(
                self.sizes.source.is_zero(formula),
                "zero dimension loses its parameter"
            );
            self.sketch.relations.push(match axis {
                0 => Relation::Plumb(ORIGIN, at),
                _ => Relation::Level(ORIGIN, at),
            });
            return Ok(());
        }
        let is_ahead = (value > 0.0) != turned;
        let shape = |it: Expression| if value > 0.0 { it } else { it.negative() };
        let wish = format!("{key}_{}", ["x", "y"][axis]);
        let by = self.size(&wish, formula, shape)?;
        let (from, to) = if is_ahead { (ORIGIN, at) } else { (at, ORIGIN) };
        self.sketch.relations.push(match axis {
            0 => Relation::Across(from, to, by),
            _ => Relation::Up(from, to, by),
        });
        Ok(())
    }

    fn rule(&mut self, index: usize, rule: &PlannedRule) -> Result<()> {
        let number = index + 1;
        let relation = match rule {
            PlannedRule::DistanceX { .. }
            | PlannedRule::DistanceY { .. }
            | PlannedRule::Parallel { .. }
            | PlannedRule::Perpendicular { .. }
            | PlannedRule::Midpoint { .. }
            | PlannedRule::Symmetric { .. }
            | PlannedRule::PointOnCircle { .. }
            | PlannedRule::TangentLineCircle { .. } => {
                bail!("unsupported Inventor sketch constraint {number}: {rule:?}")
            }
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                let at = self.point(point)?;
                if self.sizes.source.is_zero(x) && self.sizes.source.is_zero(y) {
                    Relation::Coincident(ORIGIN, at)
                } else {
                    self.place(point, at, 0, x)?;
                    return self.place(point, at, 1, y);
                }
            }
            PlannedRule::Horizontal { a, b } => {
                let (a, b) = (self.point(a)?, self.point(b)?);
                match self.drawn(a, b) {
                    Some((line, _)) => Relation::Horizontal(line),
                    None => Relation::Level(a, b),
                }
            }
            PlannedRule::Vertical { a, b } => {
                let (a, b) = (self.point(a)?, self.point(b)?);
                match self.drawn(a, b) {
                    Some((line, _)) => Relation::Vertical(line),
                    None => Relation::Plumb(a, b),
                }
            }
            PlannedRule::Distance { a, b, length } => {
                let by = self.size(&format!("{a}_{b}"), length, |it| it)?;
                Relation::Distance(self.point(a)?, self.point(b)?, by)
            }
            PlannedRule::OnLine { point, a, b } => {
                let (a, b) = (self.point(a)?, self.point(b)?);
                Relation::On(self.point(point)?, self.line(a, b))
            }
            PlannedRule::EqualLength { a, b, c, d } => {
                let [a, b, c, d] = [
                    self.point(a)?,
                    self.point(b)?,
                    self.point(c)?,
                    self.point(d)?,
                ];
                Relation::Equal(self.line(a, b), self.line(c, d))
            }
            PlannedRule::Angle { a, b, c, d, angle } => {
                let [a, b, c, d] = [
                    self.point(a)?,
                    self.point(b)?,
                    self.point(c)?,
                    self.point(d)?,
                ];
                let value = self.sizes.source.value_of(angle)?.value;
                let shape = |it: Expression| if value < 0.0 { it.negative() } else { it };
                let by = self.size(&format!("angle_{number}"), angle, shape)?;
                let (first, second) = (self.directed(a, b), self.directed(c, d));
                // the angle counts counter-clockwise, so another side of the paper or another sign swaps both lines
                if self.mirrored == (value < 0.0) {
                    Relation::Angle(first, second, by)
                } else {
                    Relation::Angle(second, first, by)
                }
            }
        };
        self.sketch.relations.push(relation);
        Ok(())
    }
}
