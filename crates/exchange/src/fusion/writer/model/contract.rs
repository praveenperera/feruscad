//! What the source guarantees about its sizes, as it refuses every edit that breaks it
//!
//! These are the requirements that compare formulas, such as the ends of the range of an input, and
//! the sizes that each step needs above 0. An equation of the file only relies on a side of 0
//! that follows from these

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    Check, Depth, FirstWork, Formula, FormulaExpr, Key, Limit, Operand, ParametricModel,
    PatternLayout, PatternOp, PlannedBody, PlannedDrillHead, PlannedGear, PlannedGearKind,
    PlannedLoop, PlannedMechanical, PlannedProfile2d, PlannedRule, PlannedShape, PlannedSketch,
    PlannedTrainMember, PlannedWorm, Work,
};

use super::super::range::Range;
use super::outline::loops;
use super::worm;

/// Bounds that every value of a formula stays in
#[derive(Clone)]
pub(super) struct Fact {
    pub of: Formula,
    pub bounds: Range,
    /// The parameters that the formula names
    pub needs: BTreeSet<Key>,
    /// The parameters that it follows in the end, which follow no others, until the recipe has them
    pub sources: Option<BTreeSet<Key>>,
}

/// The parameters that each one follows in the end, by name. One that follows no other is its own
struct Sources<'a> {
    model: &'a ParametricModel,
    found: BTreeMap<Key, BTreeSet<Key>>,
}

impl<'a> Sources<'a> {
    fn new(model: &'a ParametricModel) -> Self {
        Self {
            model,
            found: BTreeMap::new(),
        }
    }

    fn of(&mut self, needs: &BTreeSet<Key>) -> BTreeSet<Key> {
        needs.iter().flat_map(|name| self.of_one(name)).collect()
    }

    fn of_one(&mut self, name: &Key) -> BTreeSet<Key> {
        if let Some(known) = self.found.get(name) {
            return known.clone();
        }
        let needs = parameter(self.model, name).map(|own| own.parameters());
        let own = match needs {
            Some(needs) if !needs.is_empty() => self.of(&needs),
            _ => BTreeSet::from([name.clone()]),
        };
        self.found.insert(name.clone(), own.clone());
        own
    }
}

/// The formula of a parameter in the file, where a hole has the size that the printer needs
pub(super) fn parameter<'a>(model: &'a ParametricModel, name: &Key) -> Option<Cow<'a, Formula>> {
    let parameters = model.parameters();
    if let Some(hole) = crate::parametric::printer_hole(parameters, name) {
        return Some(Cow::Owned(hole));
    }
    let mut all = parameters.formulas().iter();
    all.find(|(own, _)| own == name)
        .map(|(_, formula)| Cow::Borrowed(formula))
}

/// The requirements that compare formulas, which hold for each part of a model
pub(super) fn required(model: &ParametricModel) -> Vec<Fact> {
    let mut all = Facts::new(model);
    all.requirements(model);
    all.found
}

/// The guarantees about the sizes of a body that follow parameters
pub(super) fn of_body(model: &ParametricModel, body: &PlannedBody) -> Vec<Fact> {
    let mut all = Facts::new(model);
    all.body(body);
    all.found
}

/// The guarantees about the sizes of a worm drive that follow parameters
pub(super) fn of_worm(model: &ParametricModel, drive: &PlannedWorm) -> Vec<Fact> {
    let mut all = Facts::new(model);
    for (size, _) in worm::guarantees(drive) {
        all.above(&size);
    }
    all.above(&drive.wheel_thickness.0);
    all.note(drive.backlash.0.clone(), Range::NOT_BELOW_ZERO);
    all.found
}

struct Facts<'a> {
    found: Vec<Fact>,
    sources: Sources<'a>,
}

impl<'a> Facts<'a> {
    fn new(model: &'a ParametricModel) -> Self {
        Self {
            found: Vec::new(),
            sources: Sources::new(model),
        }
    }

    fn note(&mut self, of: Formula, bounds: Range) {
        let needs = of.parameters();
        if !needs.is_empty() {
            let sources = Some(self.sources.of(&needs));
            self.found.push(Fact {
                of,
                bounds,
                needs,
                sources,
            });
        }
    }

    fn above(&mut self, of: &Formula) {
        self.note(of.clone(), Range::ABOVE_ZERO);
    }

    /// An extrusion can go to both sides of its plane unless the source asks for a length above 0
    fn height(&mut self, of: &Formula) {
        if matches!(of.view(), FormulaExpr::PositiveLength(_)) {
            self.above(of);
        }
    }

    fn requirements(&mut self, model: &ParametricModel) {
        for (own, _) in model.requirements() {
            let Check::Formula { left, limit, right } = &own.check else {
                continue;
            };
            let bounds = match limit {
                Limit::GreaterOrEqual => Range::NOT_BELOW_ZERO,
                Limit::Greater => Range::ABOVE_ZERO,
                Limit::LessOrEqual => -Range::NOT_BELOW_ZERO,
                Limit::Less => -Range::ABOVE_ZERO,
                Limit::NotEqual => Range::NOT_ZERO,
                // the first two allow for the error of a measurement
                Limit::AtLeast | Limit::AtMost | Limit::Equal => continue,
            };
            for (own, end, bounds) in [(left, right, bounds), (right, left, -bounds)] {
                let end = end.is_fixed().then(|| model.parameters().value_of(end));
                if let Some(Ok(end)) = end {
                    self.note(own.clone(), bounds + Range::point(end.value));
                }
            }
            // only the difference says that the limit itself is out of the range
            self.note(left.clone() - right.clone(), bounds);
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
                        self.note(count.clone(), Range::at_least(1.0));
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
                        self.note(angle.clone(), Range::BELOW_HALF_A_TURN);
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
                self.note(length.clone(), bounds);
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
                self.note(radius.clone(), Range::NOT_BELOW_ZERO);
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
                    self.note(radius.clone(), Range::NOT_BELOW_ZERO);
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
                self.note(clearance.clone(), Range::NOT_BELOW_ZERO);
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
        self.note(tooth.pressure_angle.clone(), Range::BELOW_A_RIGHT_ANGLE);
        for size in [&tooth.backlash, &tooth.clearance, &tooth.tip_cut] {
            self.note(size.clone(), Range::NOT_BELOW_ZERO);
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
            self.note(teeth.clone(), Range::at_least(LEAST_TEETH));
        }
        if let Some(length) = length {
            self.above(length);
        }
    }
}
