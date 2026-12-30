//! The values that a design allows for its parameters
//!
//! Nothing here looks at how large a parameter is now. A bound is either stated as a requirement or
//! as limits of a whole number, or it belongs to a feature that a rebuild refuses without it, such as
//! a radius above 0. Fusion knows none of these, so whoever uses a proof from them has to say so

use std::collections::BTreeMap;

use feruscad_files::parametric::{
    Check, Depth, FirstWork, Formula, FormulaExpr, FormulaOp as Op, Limit, Operand,
    ParametricModel, PatternLayout, PatternOp, PlannedBody, PlannedDrillHead, PlannedGear,
    PlannedGearKind, PlannedLoop, PlannedMechanical, PlannedPattern, PlannedProfile2d,
    PlannedShape, PlannedSketch, PlannedTrainMember, Status, Work,
};

use super::super::range::{Bounds, Range, Relation};

/// The most that a limit of the design gives way for the rounding of a value
const SLACK: f64 = 1e-6;

/// The value of a formula that names no parameter
fn fixed(of: &FormulaExpr) -> Option<f64> {
    Some(match of {
        FormulaExpr::Value(own) => own.value,
        FormulaExpr::Parameter(_) => return None,
        FormulaExpr::Negative(own) => -fixed(own)?,
        FormulaExpr::PositiveLength(own) => fixed(own)?,
        FormulaExpr::Both(a, op, b) => {
            let (a, b) = (fixed(a)?, fixed(b)?);
            match op {
                Op::Plus => a + b,
                Op::Minus => a - b,
                Op::Times => a * b,
                Op::Over => a / b,
                Op::Minimum => a.min(b),
                Op::Maximum => a.max(b),
            }
        }
        _ => return None,
    })
}

/// How often a formula counts each parameter, and what it adds to that, or nothing for a formula that
/// is no such sum
fn sum(of: &FormulaExpr) -> Option<(BTreeMap<String, f64>, f64)> {
    let scaled = |own: &FormulaExpr, by: f64| {
        let (mut all, rest) = sum(own)?;
        all.values_mut().for_each(|times| *times *= by);
        Some((all, rest * by))
    };
    if let Some(own) = fixed(of) {
        return Some((BTreeMap::new(), own));
    }
    match of {
        FormulaExpr::Parameter(name) => Some(([(name.as_str().to_owned(), 1.0)].into(), 0.0)),
        FormulaExpr::PositiveLength(own) => sum(own),
        FormulaExpr::Negative(own) => scaled(own, -1.0),
        FormulaExpr::Both(a, op, b) => match (op, fixed(a), fixed(b)) {
            (Op::Plus | Op::Minus, _, _) => {
                let (mut all, rest) = sum(a)?;
                let by = if *op == Op::Plus { 1.0 } else { -1.0 };
                let (others, more) = scaled(b, by)?;
                for (name, times) in others {
                    *all.entry(name).or_insert(0.0) += times;
                }
                Some((all, rest + more))
            }
            (Op::Times, Some(by), _) => scaled(b, by),
            (Op::Times, _, Some(by)) => scaled(a, by),
            (Op::Over, _, Some(by)) if by != 0.0 => scaled(a, 1.0 / by),
            _ => None,
        },
        _ => None,
    }
}

/// All bounds of the design, by the names of its parameters
pub(super) fn bounds(model: &ParametricModel) -> Bounds {
    let mut all = Declared {
        model,
        bounds: Bounds::default(),
    };
    for (name, formula) in model.parameters().formulas() {
        if let Some(own) = model.parameters().integer_bounds(name) {
            let limits = [*own.start(), *own.end()].map(f64::from);
            all.parameter(name.as_str(), Range::between(limits));
        }
        all.marked(formula.view());
    }
    for (own, status) in model.requirements() {
        // one that does not hold now limits nothing
        if let (Check::Formula { left, limit, right }, Status::Measured) = (&own.check, status) {
            all.required(left, *limit, right);
        }
    }
    for body in model.parts().iter().flat_map(|part| part.bodies()) {
        all.body(body);
    }
    all.bounds
}

struct Declared<'a> {
    model: &'a ParametricModel,
    bounds: Bounds,
}

impl Declared<'_> {
    fn parameter(&mut self, name: &str, range: Range) {
        let own = self
            .bounds
            .single
            .entry(name.to_owned())
            .or_insert(Range::ANY);
        *own = own.and(range);
    }

    /// Notes the bounds of a formula
    fn limited(&mut self, of: &FormulaExpr, range: Range) {
        if let Some((times, rest)) = sum(of).filter(|(times, _)| times.len() > 1) {
            let range = range - Range::point(rest);
            self.bounds.related.push(Relation { times, range });
        }
        self.follow(of, range);
    }

    /// Follows a bound of a formula back to the one parameter that it depends on
    fn follow(&mut self, of: &FormulaExpr, range: Range) {
        match of {
            FormulaExpr::Parameter(name) => {
                self.parameter(name.as_str(), range);
                let formulas = self.model.parameters().formulas();
                if let Some((_, own)) = formulas.iter().find(|(own, _)| own == name) {
                    self.follow(own.view(), range);
                }
            }
            FormulaExpr::PositiveLength(own) => self.follow(own, range.and(Range::above(0.0))),
            FormulaExpr::Negative(own) => self.follow(own, -range),
            FormulaExpr::Both(a, op, b) => {
                let ends = [fixed(a), fixed(b)];
                match (op, ends) {
                    (Op::Plus, [None, Some(b)]) => self.follow(a, range - Range::point(b)),
                    (Op::Plus, [Some(a), None]) => self.follow(b, range - Range::point(a)),
                    (Op::Minus, [None, Some(b)]) => self.follow(a, range + Range::point(b)),
                    (Op::Minus, [Some(a), None]) => self.follow(b, Range::point(a) - range),
                    (Op::Times, [None, Some(b)]) if b != 0.0 => {
                        self.follow(a, range / Range::point(b));
                    }
                    (Op::Times, [Some(a), None]) if a != 0.0 => {
                        self.follow(b, range / Range::point(a));
                    }
                    (Op::Over, [None, Some(b)]) => self.follow(a, range * Range::point(b)),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn positive(&mut self, of: &Formula) {
        self.marked(of.view());
        self.limited(of.view(), Range::above(0.0));
    }

    fn never_negative(&mut self, of: &Formula) {
        self.marked(of.view());
        self.limited(of.view(), Range::at_least(0.0));
    }

    /// The lengths within a formula that a rebuild refuses unless they are above 0
    fn marked(&mut self, of: &FormulaExpr) {
        match of {
            FormulaExpr::Value(_) | FormulaExpr::Parameter(_) => {}
            FormulaExpr::PositiveLength(own) => {
                self.limited(own, Range::above(0.0));
                self.marked(own);
            }
            FormulaExpr::Negative(own)
            | FormulaExpr::Absolute(own)
            | FormulaExpr::Squared(own)
            | FormulaExpr::Sin(own)
            | FormulaExpr::Cos(own)
            | FormulaExpr::Tan(own)
            | FormulaExpr::Sqrt(own)
            | FormulaExpr::Floor(own) => self.marked(own),
            FormulaExpr::Both(a, _, b) => {
                self.marked(a);
                self.marked(b);
            }
        }
    }

    fn required(&mut self, left: &Formula, limit: Limit, right: &Formula) {
        // the difference tells the same also when both sides follow parameters
        let side = match limit {
            Limit::Greater => Range::above(0.0),
            Limit::Less => -Range::above(0.0),
            // these two allow for the rounding of a measurement
            Limit::AtLeast | Limit::AtMost => return self.loosely(left, limit, right),
            Limit::GreaterOrEqual => Range::at_least(0.0),
            Limit::LessOrEqual => -Range::at_least(0.0),
            Limit::Equal => Range::point(0.0),
            Limit::NotEqual => Range::but_zero(),
        };
        let apart = left.clone() - right.clone();
        self.limited(apart.view(), side);
    }

    /// A limit with some slack still gives a side when it is far enough from 0
    fn loosely(&mut self, left: &Formula, limit: Limit, right: &Formula) {
        let slack = Range::at_least(-SLACK);
        let side = if limit == Limit::AtLeast {
            slack
        } else {
            -slack
        };
        let apart = left.clone() - right.clone();
        self.limited(apart.view(), side);
    }

    fn body(&mut self, body: &PlannedBody) {
        match &body.first.work {
            FirstWork::Mechanical(own) => self.mechanical(own),
            FirstWork::Shape(own) => self.shape(own),
            FirstWork::Pad { sketch, height, .. } => self.prism(sketch, height),
            FirstWork::Imported(_) => {}
        }
        for step in &body.then {
            match &step.work {
                Work::Pattern(own) => self.pattern(own),
                Work::Boolean { tool, .. } => self.tool(tool),
                Work::Pad { sketch, height, .. } => self.prism(sketch, height),
                Work::Pocket { sketch, depth, .. } => {
                    self.sketch(sketch);
                    self.depth(depth);
                }
                Work::Round { radius: size, .. } | Work::Chamfer { size, .. } => {
                    self.positive(size);
                }
                Work::Move(_) => {}
            }
        }
    }

    /// The height can go both ways, unless it is marked
    fn prism(&mut self, sketch: &PlannedSketch, height: &Formula) {
        self.sketch(sketch);
        self.marked(height.view());
    }

    fn tool(&mut self, tool: &Operand) {
        match tool {
            Operand::Mechanical(own) => self.mechanical(own),
            Operand::Shape(own) => self.shape(own),
            Operand::Prism { sketch, height, .. } => self.prism(sketch, height),
            Operand::Construction(own) => self.body(own),
        }
    }

    fn depth(&mut self, depth: &Depth) {
        match depth {
            Depth::Through => {}
            Depth::Blind(own) | Depth::AlongNormal(own) => self.positive(own),
            Depth::Drill { depth, head } => {
                if let Some(own) = depth {
                    self.positive(own);
                }
                match head {
                    PlannedDrillHead::Plain => {}
                    PlannedDrillHead::Counterbore { radius, depth } => {
                        self.positive(radius);
                        self.positive(depth);
                    }
                    PlannedDrillHead::Countersink { radius, angle } => {
                        self.positive(radius);
                        self.limited(angle.view(), Range::within(0.0, 180.0));
                    }
                }
            }
        }
    }

    fn sketch(&mut self, sketch: &PlannedSketch) {
        for own in std::iter::once(sketch.outline()).chain(sketch.holes()) {
            self.outline(own);
        }
    }

    fn outline(&mut self, own: &PlannedLoop) {
        match own {
            PlannedLoop::Polygon(_) | PlannedLoop::UnorientedPolygon(_) => {}
            PlannedLoop::Circle { radius, .. } => self.positive(radius),
            PlannedLoop::RoundedRectangle {
                width,
                height,
                radius,
                ..
            } => {
                self.positive(width);
                self.positive(height);
                self.never_negative(radius);
            }
            PlannedLoop::Profile2d(own) => match &**own {
                PlannedProfile2d::Slot { width, .. } => self.positive(width),
                PlannedProfile2d::RegularPolygon { radius, .. } => self.positive(radius),
                PlannedProfile2d::Loop(own) => self.outline(own),
                _ => {}
            },
        }
    }

    fn shape(&mut self, own: &PlannedShape) {
        match own {
            PlannedShape::Cone {
                bottom_radius,
                top_radius,
                height,
                ..
            } => {
                self.never_negative(bottom_radius);
                self.never_negative(top_radius);
                self.positive(height);
            }
            PlannedShape::Sphere { radius, .. } => self.positive(radius),
            PlannedShape::Revolve { sketch, angle, .. } => {
                self.sketch(sketch);
                let turn = Range::above(0.0).and(-Range::at_least(-360.0));
                self.limited(angle.view(), turn);
            }
            _ => {}
        }
    }

    fn pattern(&mut self, own: &PlannedPattern) {
        if let PatternOp::Cut(tool) | PatternOp::Join(tool) = &own.op {
            self.tool(tool);
        }
        let counts = match &*own.layout {
            PatternLayout::Linear { count, .. }
            | PatternLayout::Circular { count, .. }
            | PatternLayout::Ring { count, .. } => vec![count],
            PatternLayout::Grid { cols, rows, .. } => vec![cols, rows],
        };
        for count in counts {
            self.limited(count.view(), Range::at_least(1.0));
        }
    }

    fn mechanical(&mut self, own: &PlannedMechanical) {
        match own {
            PlannedMechanical::ThreadedRod {
                diameter,
                pitch,
                length,
                clearance,
                ..
            }
            | PlannedMechanical::ThreadCutter {
                diameter,
                pitch,
                length,
                clearance,
                ..
            } => {
                for own in [diameter, pitch, length] {
                    self.positive(own);
                }
                self.never_negative(clearance);
            }
            PlannedMechanical::Gear(own) => self.gear(own),
            PlannedMechanical::Spring { .. } => {}
        }
    }

    fn gear(&mut self, own: &PlannedGear) {
        let tooth = &own.tooth;
        self.positive(&own.thickness);
        self.positive(&tooth.module);
        self.limited(tooth.pressure_angle.view(), Range::within(0.0, 90.0));
        for own in [&tooth.backlash, &tooth.clearance, &tooth.tip_cut] {
            self.never_negative(own);
        }
        let count = |all: &mut Self, own: &Formula, least| {
            all.limited(own.view(), Range::at_least(least));
        };
        match &own.kind {
            PlannedGearKind::External { teeth, .. } => count(self, teeth, 4.0),
            PlannedGearKind::Internal { teeth, rim, .. } => {
                count(self, teeth, 4.0);
                self.positive(rim);
            }
            PlannedGearKind::Planetary { train, member } => {
                count(self, &train.sun_teeth, 4.0);
                count(self, &train.planet_teeth, 4.0);
                count(self, &train.planets, 2.0);
                if let PlannedTrainMember::Ring { rim } = member {
                    self.positive(rim);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_files::parametric::{
        FirstFeature, Key, ModelParts, Parameters, PlannedPart, PlannedRequirement, Purpose,
    };

    fn key(name: &str) -> Key {
        name.parse().unwrap()
    }

    fn of(name: &str) -> Formula {
        Formula::of(&key(name))
    }

    /// The bounds of a design with a ball of a fixed size and one requirement
    fn required(left: Formula, limit: Limit, right: Formula) -> Bounds {
        let sizes = [("a", 25.), ("b", 20.)].map(|(name, own)| (key(name), Formula::mm(own)));
        let requirement = PlannedRequirement {
            name: key("own"),
            purpose: Purpose::Functional,
            reason: "a test".into(),
            check: Check::Formula { left, limit, right },
        };
        let ball = FirstFeature {
            name: key("ball"),
            work: FirstWork::Shape(PlannedShape::Sphere {
                center: [0., 0., 0.].map(Formula::mm),
                radius: Formula::mm(5.),
            }),
        };
        let model = ParametricModel::new(
            key("design"),
            ModelParts {
                parameters: Parameters::new(sizes.to_vec()).unwrap(),
                parts: vec![PlannedPart::single(key("part"), ball, vec![])],
                requirements: vec![requirement],
                ..Default::default()
            },
        );
        bounds(model.unwrap().rebuild().unwrap().model())
    }

    #[test]
    fn a_requirement_limits_its_only_parameter() {
        let own = required(of("a") * 2., Limit::Greater, Formula::mm(6.));
        assert_eq!(own.single["a"], Range::above(3.));
        assert!(own.related.is_empty());
        let own = required(
            Formula::mm(50.) - of("a"),
            Limit::GreaterOrEqual,
            Formula::mm(0.),
        );
        assert_eq!(own.single["a"], -Range::at_least(-50.));
    }

    #[test]
    fn a_requirement_limits_the_difference_of_two_parameters() {
        let own = required(of("a"), Limit::Greater, of("b") + Formula::mm(1.));
        assert!(own.single.is_empty());
        let [relation] = &own.related[..] else {
            panic!("one difference")
        };
        assert_eq!(relation.times, [("a".into(), 1.), ("b".into(), -1.)].into());
        assert_eq!(relation.range, Range::above(1.));
    }

    #[test]
    fn a_requirement_that_fails_limits_nothing() {
        let own = required(of("a"), Limit::Less, of("b"));
        assert_eq!(own, Bounds::default());
    }
}
