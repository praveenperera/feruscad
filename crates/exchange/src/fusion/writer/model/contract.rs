//! What the source guarantees about its sizes, as it refuses every edit that breaks it
//!
//! These are the requirements that compare formulas, such as the ends of the range of an input, and
//! the sizes that each step needs above 0. An equation of the file only relies on a side of 0
//! that follows from these

use std::collections::BTreeSet;

use feruscad_files::parametric::{
    Check, Depth, FirstWork, Formula, FormulaExpr, Key, Limit, Operand, ParametricModel,
    PatternLayout, PatternOp, PlannedBody, PlannedDrillHead, PlannedGear, PlannedGearKind,
    PlannedLoop, PlannedMechanical, PlannedProfile2d, PlannedRule, PlannedShape, PlannedSketch,
    PlannedTrainMember, Work,
};

use super::super::range::Range;
use super::outline::loops;

/// Bounds that every value of a formula stays in
pub(super) struct Fact {
    pub of: Formula,
    pub bounds: Range,
    /// The parameters that the formula names
    pub needs: BTreeSet<Key>,
}

/// The requirements that compare formulas, which hold for each part of a model
pub(super) fn required(model: &ParametricModel) -> Vec<Fact> {
    let mut all = Facts(Vec::new());
    all.requirements(model);
    all.0
}

/// All guarantees about the sizes of a body that follow parameters
pub(super) fn facts(model: &ParametricModel, body: &PlannedBody) -> Vec<Fact> {
    let mut all = Facts(required(model));
    all.body(body);
    all.0
}

struct Facts(Vec<Fact>);

impl Facts {
    fn note(&mut self, of: Formula, bounds: Range) {
        let needs = of.parameters();
        if !needs.is_empty() {
            self.0.push(Fact { of, bounds, needs });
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
            let end = right.is_fixed().then(|| model.parameters().value_of(right));
            if let Some(Ok(end)) = end {
                self.note(left.clone(), bounds + Range::point(end.value));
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
