//! What the source guarantees about its sizes, as it refuses every edit that breaks it
//!
//! These are the requirements that compare formulas, such as the ends of the range of an input, and
//! the sizes that each step needs above 0. An equation of the file only relies on a side of 0
//! that follows from these

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    Check, Depth, FirstWork, Formula, FormulaExpr, FormulaOp, Key, Limit, Operand, ParametricModel,
    PatternLayout, PatternOp, PlannedBody, PlannedDrillHead, PlannedGear, PlannedGearKind,
    PlannedLoop, PlannedMateRule, PlannedMechanical, PlannedProfile2d, PlannedRule, PlannedShape,
    PlannedSketch, PlannedTrainMember, PlannedWorm, Work,
};

use super::super::range::Range;
use super::outline::loops;
use super::worm;

/// The most operations of a guarantee with the formulas of names that the file does not have
const MOST_PARTS: usize = 4096;

/// Bounds that every value of a formula stays in
pub(super) struct Fact {
    pub of: Formula,
    pub bounds: Range,
    /// The parameters that the formula names, all of which the file has in the end
    pub needs: BTreeSet<Key>,
}

/// The parameters of a model with their formulas in the file
struct Equations<'a> {
    model: &'a ParametricModel,
    own: BTreeMap<&'a Key, Cow<'a, Formula>>,
}

impl<'a> Equations<'a> {
    fn of(model: &'a ParametricModel) -> Self {
        let own = model.parameters().formulas().iter();
        let own = own.map(|(name, formula)| (name, in_file(model, name, formula)));
        Self {
            model,
            own: own.collect(),
        }
    }

    /// All of these parameters and what they follow
    fn all_behind(&self, names: BTreeSet<Key>) -> BTreeSet<Key> {
        let mut found = BTreeSet::new();
        let mut open: Vec<_> = names.into_iter().collect();
        while let Some(name) = open.pop() {
            if let Some(own) = self.own.get(&name) {
                open.extend(own.parameters());
                found.insert(name);
            }
        }
        found
    }

    /// Those of these parameters, and of what they follow, that follow no other
    fn ends_behind(&self, names: BTreeSet<Key>) -> BTreeSet<Key> {
        let mut all = self.all_behind(names);
        all.retain(|name| self.own[name].parameters().is_empty());
        all
    }

    /// Whether a formula follows nothing but parameters, and no text or drawing
    fn knows(&self, of: &Formula) -> bool {
        of.parameters()
            .iter()
            .all(|name| self.own.contains_key(name))
    }

    /// The value now of a formula
    fn now(&self, of: &Formula) -> Option<Formula> {
        let value = self.model.parameters().value_of(of).ok()?;
        Some(Formula::value(value))
    }
}

/// The formula of a parameter in the file, where a hole has the size that the printer needs
fn in_file<'a>(model: &ParametricModel, name: &Key, formula: &'a Formula) -> Cow<'a, Formula> {
    match crate::parametric::printer_hole(model.parameters(), name) {
        Some(hole) => Cow::Owned(hole),
        None => Cow::Borrowed(formula),
    }
}

/// The formula in the file of the parameter with a name
pub(super) fn parameter<'a>(model: &'a ParametricModel, name: &Key) -> Option<Cow<'a, Formula>> {
    let mut all = model.parameters().formulas().iter();
    all.find(|(own, _)| own == name)
        .map(|(name, formula)| in_file(model, name, formula))
}

/// The parameters that a file can have, with all that they follow. Every other one keeps the value
/// that it has now, as nobody can edit it in the file
#[derive(Clone, Debug)]
pub(in super::super) struct Names(BTreeSet<Key>);

impl Names {
    /// Those of a file whose steps read these and nothing else
    pub fn behind(model: &ParametricModel, read: BTreeSet<Key>) -> Self {
        Self(Equations::of(model).all_behind(read))
    }

    /// Those of a file with all parts of a model. It also has parameters that no step and no place
    /// reads, except for those that a requirement compares with something that is read: an edit of
    /// such a limit in the file would let the sizes go where the equations have no value
    pub fn of_assembly(model: &ParametricModel) -> Self {
        let equations = Equations::of(model);
        let parts = model.parts().iter().flat_map(|own| own.parameters());
        let mates = model.mates().iter().filter_map(|own| match &own.rule {
            PlannedMateRule::Distance(size) | PlannedMateRule::Angle(size) => Some(size),
            _ => None,
        });
        let read = parts.chain(mates.flat_map(Formula::parameters));
        let read = equations.all_behind(read.collect());
        let compared = comparisons(model).map(|(left, _, right)| {
            let both = &left.parameters() | &right.parameters();
            equations.ends_behind(both)
        });
        let compared = compared.filter(|ends| !ends.is_disjoint(&read));
        let limits: BTreeSet<_> = compared
            .flatten()
            .filter(|own| !read.contains(own))
            .collect();
        let all = equations.own.keys().filter(|name| {
            limits.is_empty() || {
                let ends = equations.ends_behind(BTreeSet::from([Key::clone(name)]));
                ends.is_disjoint(&limits)
            }
        });
        Self(all.map(|name| Key::clone(name)).collect())
    }

    /// Whether the file can have a parameter
    pub fn has(&self, name: &Key) -> bool {
        self.0.contains(name)
    }
}

/// The requirements that compare formulas exactly, each with the bounds of the left side less the
/// right one
fn comparisons(model: &ParametricModel) -> impl Iterator<Item = (&Formula, Range, &Formula)> {
    model.requirements().filter_map(|(own, _)| {
        let Check::Formula { left, limit, right } = &own.check else {
            return None;
        };
        let bounds = match limit {
            Limit::GreaterOrEqual => Range::NOT_BELOW_ZERO,
            Limit::Greater => Range::ABOVE_ZERO,
            Limit::LessOrEqual => -Range::NOT_BELOW_ZERO,
            Limit::Less => -Range::ABOVE_ZERO,
            Limit::NotEqual => Range::NOT_ZERO,
            // the first two allow for the error of a measurement
            Limit::AtLeast | Limit::AtMost | Limit::Equal => return None,
        };
        Some((left, bounds, right))
    })
}

/// The names that a formula in terms of the file has
#[derive(Clone, Copy, PartialEq, Eq)]
enum Terms {
    /// All names that the file has
    Names,
    /// Only names that follow no other, so that the formula counts before the file has the others
    Ends,
}

/// Writes one formula of the source in terms of the file
struct Writer<'a> {
    equations: &'a Equations<'a>,
    names: &'a Names,
    terms: Terms,
    /// How many more operations the formula can have
    left: usize,
}

impl Writer<'_> {
    fn write(&mut self, of: &FormulaExpr) -> Option<Formula> {
        self.left = self.left.checked_sub(1)?;
        Some(match of {
            FormulaExpr::Value(own) => Formula::value(*own),
            FormulaExpr::Parameter(name) => self.parameter(name)?,
            FormulaExpr::Negative(of) => -self.write(of)?,
            FormulaExpr::Absolute(of) => self.write(of)?.abs(),
            FormulaExpr::Squared(of) => self.write(of)?.squared(),
            FormulaExpr::Sin(of) => self.write(of)?.sin(),
            FormulaExpr::Cos(of) => self.write(of)?.cos(),
            FormulaExpr::Tan(of) => self.write(of)?.tan(),
            FormulaExpr::Sqrt(of) => self.write(of)?.sqrt(),
            FormulaExpr::Floor(of) => self.write(of)?.floor(),
            FormulaExpr::PositiveLength(of) => match self.terms {
                Terms::Names => self.write(of)?.positive_length(),
                Terms::Ends => self.write(of)?,
            },
            FormulaExpr::Both(left, op, right) => {
                let (left, right) = (self.write(left)?, self.write(right)?);
                match op {
                    FormulaOp::Plus => left + right,
                    FormulaOp::Minus => left - right,
                    FormulaOp::Times => left * right,
                    FormulaOp::Over => left / right,
                    FormulaOp::Maximum => left.max(right),
                    FormulaOp::Minimum => left.min(right),
                }
            }
        })
    }

    fn parameter(&mut self, name: &Key) -> Option<Formula> {
        let own = self.equations.own.get(name)?;
        let is_end = own.parameters().is_empty();
        if self.names.has(name) && (is_end || self.terms == Terms::Names) {
            return Some(Formula::of(name));
        }
        if is_end {
            return self.equations.now(own);
        }
        self.equations.knows(own).then(|| self.write(own.view()))?
    }
}

/// The requirements that compare formulas, which hold for each part of a model
pub(super) fn required(model: &ParametricModel, names: &Names) -> Vec<Fact> {
    let equations = Equations::of(model);
    let mut all = Facts::new(&equations, names);
    all.requirements();
    all.found
}

/// The guarantees about the sizes of a body that follow parameters
pub(super) fn of_body(model: &ParametricModel, names: &Names, body: &PlannedBody) -> Vec<Fact> {
    let equations = Equations::of(model);
    let mut all = Facts::new(&equations, names);
    all.body(body);
    all.found
}

/// The guarantees about the sizes of a worm drive that follow parameters
pub(super) fn of_worm(model: &ParametricModel, names: &Names, drive: &PlannedWorm) -> Vec<Fact> {
    let equations = Equations::of(model);
    let mut all = Facts::new(&equations, names);
    for (size, _) in worm::guarantees(drive) {
        all.above(&size);
    }
    all.above(&drive.wheel_thickness.0);
    all.note(&drive.backlash.0, Range::NOT_BELOW_ZERO);
    all.found
}

struct Facts<'a> {
    found: Vec<Fact>,
    equations: &'a Equations<'a>,
    names: &'a Names,
}

impl<'a> Facts<'a> {
    fn new(equations: &'a Equations<'a>, names: &'a Names) -> Self {
        Self {
            found: Vec::new(),
            equations,
            names,
        }
    }

    /// A formula in terms of the file, unless it follows something that no file has as a size
    fn in_file(&self, of: &Formula, terms: Terms) -> Option<Formula> {
        let mut writer = Writer {
            equations: self.equations,
            names: self.names,
            terms,
            left: MOST_PARTS,
        };
        self.equations.knows(of).then(|| writer.write(of.view()))?
    }

    /// A limit counts as soon as the file has the ends that it follows. The names between them bound
    /// the sizes themselves, so it also counts with these
    fn note(&mut self, of: &Formula, bounds: Range) {
        let mut all: Vec<Formula> = Vec::new();
        for terms in [Terms::Names, Terms::Ends] {
            let own = self.in_file(of, terms);
            all.extend(own.filter(|own| !all.contains(own)));
        }
        for of in all {
            let needs = of.parameters();
            if !needs.is_empty() {
                self.found.push(Fact { of, bounds, needs });
            }
        }
    }

    fn above(&mut self, of: &Formula) {
        self.note(of, Range::ABOVE_ZERO);
    }

    /// An extrusion can go to both sides of its plane unless the source asks for a length above 0
    fn height(&mut self, of: &Formula) {
        if matches!(of.view(), FormulaExpr::PositiveLength(_)) {
            self.above(of);
        }
    }

    fn requirements(&mut self) {
        let equations = self.equations;
        for (left, bounds, right) in comparisons(equations.model) {
            let both = [left, right].map(|own| self.in_file(own, Terms::Names));
            let [Some(left), Some(right)] = both else {
                continue;
            };
            for (own, end, bounds) in [(&left, &right, bounds), (&right, &left, -bounds)] {
                let end = end
                    .is_fixed()
                    .then(|| equations.model.parameters().value_of(end));
                if let Some(Ok(end)) = end {
                    self.note(own, bounds + Range::point(end.value));
                }
            }
            // only the difference says that the limit itself is out of the range
            self.note(&(left - right), bounds);
        }
    }

    fn body(&mut self, body: &PlannedBody) {
        match &body.first.work {
            FirstWork::Pad { sketch, height, .. } => {
                self.sketch(sketch);
                self.height(height);
            }
            FirstWork::Shape(shape) => self.shape(shape),
            FirstWork::Mechanical(own) => self.mechanical(own),
            FirstWork::Imported(_) => {}
        }
        for step in &body.then {
            match &step.work {
                Work::Move(_) => {}
                Work::Pattern(own) => {
                    match &own.op {
                        PatternOp::Cut(tool) | PatternOp::Join(tool) => self.operand(tool),
                        PatternOp::Body => {}
                    }
                    if let PatternLayout::Ring { count, .. } = &*own.layout {
                        self.note(count, Range::at_least(1.0));
                    }
                }
                Work::Boolean { tool, .. } => self.operand(tool),
                Work::Pad { sketch, height, .. } => {
                    self.sketch(sketch);
                    self.height(height);
                }
                Work::Pocket { sketch, depth, .. } => {
                    self.sketch(sketch);
                    self.depth(sketch, depth);
                }
                Work::Round { radius: size, .. } | Work::Chamfer { size, .. } => self.above(size),
            }
        }
    }

    fn operand(&mut self, tool: &Operand) {
        match tool {
            Operand::Mechanical(own) => self.mechanical(own),
            Operand::Shape(own) => self.shape(own),
            Operand::Prism { sketch, height, .. } => {
                self.sketch(sketch);
                self.height(height);
            }
            Operand::Construction(own) => self.body(own),
        }
    }

    fn depth(&mut self, sketch: &PlannedSketch, depth: &Depth) {
        match depth {
            Depth::Through => {}
            Depth::Blind(far) | Depth::AlongNormal(far) => self.above(far),
            Depth::Drill { depth, head } => {
                if let Some(depth) = depth {
                    self.above(depth);
                }
                match head {
                    PlannedDrillHead::Plain => {}
                    PlannedDrillHead::Counterbore { depth, .. } => self.above(depth),
                    PlannedDrillHead::Countersink { radius, angle } => {
                        self.note(angle, Range::BELOW_HALF_A_TURN);
                        // the drill refuses a head that is no wider than its hole
                        if let PlannedLoop::Circle { radius: shank, .. } = sketch.outline() {
                            self.above(&(radius.clone() - shank.clone()));
                            self.above(&(radius.clone() - shank.clone() / 2.0));
                        }
                    }
                }
            }
        }
    }

    fn sketch(&mut self, sketch: &PlannedSketch) {
        for rule in sketch.rules() {
            if let PlannedRule::Distance { a, b, length } = rule {
                // no outline goes through one place twice
                let is_on_both = |own: &PlannedLoop| {
                    let corners = own.points();
                    a != b && corners.contains(&a) && corners.contains(&b)
                };
                let is_apart = loops(sketch).any(is_on_both);
                let bounds = if is_apart {
                    Range::ABOVE_ZERO
                } else {
                    Range::NOT_BELOW_ZERO
                };
                self.note(length, bounds);
            }
        }
        for own in loops(sketch) {
            self.outline(own);
        }
    }

    fn outline(&mut self, own: &PlannedLoop) {
        match own {
            PlannedLoop::Circle { radius, .. } => self.above(radius),
            PlannedLoop::RoundedRectangle {
                width,
                height,
                radius,
                ..
            } => {
                self.note(radius, Range::NOT_BELOW_ZERO);
                for side in [width, height] {
                    self.above(side);
                    self.above(&(side.clone() - radius.clone() * 2.0));
                }
            }
            PlannedLoop::Polygon(_) | PlannedLoop::UnorientedPolygon(_) => {}
            PlannedLoop::Profile2d(own) => match &**own {
                PlannedProfile2d::Slot { width, .. } => self.above(width),
                PlannedProfile2d::RegularPolygon { radius, .. } => self.above(radius),
                PlannedProfile2d::Loop(own) => self.outline(own),
                PlannedProfile2d::Ellipse { .. }
                | PlannedProfile2d::Path { .. }
                | PlannedProfile2d::Boolean { .. }
                | PlannedProfile2d::Offset { .. } => {}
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
                self.above(height);
                for radius in [bottom_radius, top_radius] {
                    self.note(radius, Range::NOT_BELOW_ZERO);
                }
            }
            PlannedShape::Sphere { radius, .. } => self.above(radius),
            PlannedShape::Revolve { sketch, angle, .. } => {
                self.sketch(sketch);
                self.above(angle);
            }
            PlannedShape::Torus { .. }
            | PlannedShape::Loft { .. }
            | PlannedShape::Pipe { .. }
            | PlannedShape::Hull(_)
            | PlannedShape::Advanced(_) => {}
        }
    }

    fn mechanical(&mut self, own: &PlannedMechanical) {
        match own {
            PlannedMechanical::ThreadedRod {
                diameter,
                pitch,
                length,
                clearance,
                profile,
                ..
            }
            | PlannedMechanical::ThreadCutter {
                diameter,
                pitch,
                length,
                clearance,
                profile,
                ..
            } => {
                for size in [diameter, pitch, length, &profile.crest, &profile.root] {
                    self.above(size);
                }
                if let Some(depth) = &profile.depth {
                    self.above(depth);
                }
                self.note(clearance, Range::NOT_BELOW_ZERO);
            }
            PlannedMechanical::Gear(gear) => self.gear(gear),
            PlannedMechanical::Spring { .. } => {}
        }
    }

    fn gear(&mut self, gear: &PlannedGear) {
        const LEAST_TEETH: f64 = 4.0;
        let tooth = &gear.tooth;
        self.above(&tooth.module);
        self.above(&gear.thickness);
        self.note(&tooth.pressure_angle, Range::BELOW_A_RIGHT_ANGLE);
        for size in [&tooth.backlash, &tooth.clearance, &tooth.tip_cut] {
            self.note(size, Range::NOT_BELOW_ZERO);
        }
        let (counts, length) = match &gear.kind {
            PlannedGearKind::External { teeth, .. } => (vec![teeth], None),
            PlannedGearKind::Internal { teeth, rim, .. } => (vec![teeth], Some(rim)),
            PlannedGearKind::Planetary { train, member } => (
                vec![&train.sun_teeth, &train.planet_teeth],
                match member {
                    PlannedTrainMember::Sun { bore } | PlannedTrainMember::Planet { bore } => {
                        bore.as_ref()
                    }
                    PlannedTrainMember::Ring { rim } => Some(rim),
                },
            ),
        };
        for teeth in counts {
            self.note(teeth, Range::at_least(LEAST_TEETH));
        }
        if let Some(length) = length {
            self.above(length);
        }
    }
}
