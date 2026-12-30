//! Checks of finished assemblies: how parts hold each other and how far they go, screws, mass, gears
//! that run together, what solids measure, and details for a nozzle

use std::collections::BTreeMap;

use feruscad_files::parametric::{
    AssemblyCheck, BoxAxis, Check, Formula, GripRunOut, HeldFit, IntentKind, Key, Limit,
    Measurement, MeshMeasure, MotionCheck, MotionStock, NozzleTest, Parameters, PlannedGrip,
    PlannedGripPattern, PlannedInstall, PlannedMesh, PlannedNozzle, PlannedPrintedFace,
    PlannedScrew, PlannedTransform, PlayLimit, ScrewHold, ScrewKind, ScrewRules, ScrewSize,
    ScrewThread, ScrewTool, SolidCompare, SolidMeasure, SolidTerm, Travel,
};

use super::expand::{self, Frame};
use super::{
    Binary, Expr, ExprKind, Guard, Kind, Lower, Node, Owner, Resolved, Scope, Series, Site, Span,
    Statement, Value, bare, key,
};
use crate::syntax::For;

/// Without a wish of its own, a fit may be off by this many mm, and parts that touch must not pass
const GAP_WITHIN: f64 = 0.02;

/// How far a clearance has to be from the size where it would pass for contact, in mm. The SDK rounds
/// to the nearest 1e-6 mm
const ROUNDING: f64 = 0.5e-6;

/// Calls that check something without any value, or whose value is a requirement
const STATEMENTS: [&str; 11] = [
    "check_drawing",
    "check_relief",
    "check_grip",
    "check_fastener",
    "press",
    "seats",
    "rests_on",
    "slides_free",
    "stops_at",
    "part_play",
    "mass_at_most",
];

/// A comparison with a measure on at least one side
struct Compared<'a> {
    left: &'a Node,
    limit: Limit,
    right: &'a Node,
}

/// What a guard asks for as a requirement of the shared model
enum Wanted {
    Check(Check),
    Solids(SolidCompare),
}

fn seen_from_right(limit: Limit) -> Limit {
    match limit {
        Limit::Less => Limit::Greater,
        Limit::Greater => Limit::Less,
        Limit::LessOrEqual => Limit::GreaterOrEqual,
        Limit::GreaterOrEqual => Limit::LessOrEqual,
        Limit::AtLeast => Limit::AtMost,
        Limit::AtMost => Limit::AtLeast,
        own @ (Limit::Equal | Limit::NotEqual) => own,
    }
}

fn is_literal(own: &Formula, holds: impl Fn(f64) -> bool) -> bool {
    let value = Parameters::default().value_of(own);
    value.is_ok_and(|q| holds(q.value))
}

/// The value of a formula that no parameter drives
fn folded(own: Formula) -> Formula {
    match Parameters::default().value_of(&own) {
        Ok(value) if own.is_fixed() => Formula::fixed(value),
        _ => own,
    }
}

fn folded_motion(own: PlannedTransform) -> PlannedTransform {
    match own {
        PlannedTransform::Translate(by) => PlannedTransform::Translate(by.map(folded)),
        PlannedTransform::RotateAxis { axis, angle } => PlannedTransform::RotateAxis {
            axis,
            angle: folded(angle),
        },
        PlannedTransform::Compose(steps) => {
            PlannedTransform::Compose(steps.into_iter().map(folded_motion).collect())
        }
        other @ PlannedTransform::ShapeOp(_) => other,
    }
}

impl Node {
    /// How many teeth a gear has
    pub(super) fn tooth_count(&self) -> Option<Formula> {
        use feruscad_files::parametric::PlannedGearKind::{External, Internal, Planetary};
        match self.gear()?.0.kind {
            External { teeth, .. } | Internal { teeth, .. } => Some(teeth),
            Planetary { .. } => None,
        }
    }

    /// A field of a mesh that only its teeth tell
    pub(super) fn mesh_field(&self, name: &str) -> Option<&'static str> {
        (self.call() == "mesh").then_some(())?;
        match name {
            "gap" => Some("mesh_gap"),
            "contact" => Some("mesh_contact"),
            _ => None,
        }
    }

    /// The name of one coordinate of a corner of the box around a solid
    pub(super) fn corner(&self, axis: usize) -> Option<&'static str> {
        let names = match self.call() {
            "low" => ["low_x", "low_y", "low_z"],
            "high" => ["high_x", "high_y", "high_z"],
            _ => return None,
        };
        let is_of_box = self.arg(0)?.call() == "bounds" && !self.extra(1);
        is_of_box.then(|| names.get(axis).copied())?
    }

    /// Whether only a finished solid or a pair of gears tells the value
    pub(super) fn is_measure(&self) -> bool {
        match self.call() {
            "volume" => self.scalar().is_none(),
            "low_x"
            | "low_y"
            | "low_z"
            | "high_x"
            | "high_y"
            | "high_z"
            | "mesh_gap"
            | "mesh_contact"
            | "measured_sum"
            | "measured_difference" => true,
            _ => matches!(self.kind, Kind::Extent(..)),
        }
    }

    fn compared(&self) -> Option<Compared<'_>> {
        let limit = match self.call() {
            "is_less" => Limit::Less,
            "is_more" => Limit::Greater,
            "is_at_least" => Limit::GreaterOrEqual,
            "is_at_most" => Limit::LessOrEqual,
            "is_equal" => Limit::Equal,
            "is_not_equal" => Limit::NotEqual,
            _ => return None,
        };
        Some(Compared {
            left: self.arg(0)?,
            limit,
            right: self.arg(1)?,
        })
    }

    fn is_condition(&self) -> bool {
        self.call() == "all_hold" || self.compared().is_some()
    }

    /// Every comparison that has to hold. A loop chains one after the other, so this follows them
    /// without a call for each
    fn conditions(&self) -> Option<Vec<Compared<'_>>> {
        let mut found = Vec::new();
        let mut pending = vec![self];
        while let Some(own) = pending.pop() {
            if own.call() == "all_hold" {
                pending.extend([own.arg(1)?, own.arg(0)?]);
            } else {
                found.push(own.compared()?);
            }
        }
        Some(found)
    }

    fn mesh(&self) -> Option<PlannedMesh> {
        if self.call() != "mesh" || self.extra(2) {
            return None;
        }
        PlannedMesh::new([self.arg(0)?.gear()?.0, self.arg(1)?.gear()?.0])
    }

    fn screw_size(&self) -> Option<ScrewSize> {
        Some(match self.call() {
            "M2" => ScrewSize::M2,
            "M2_5" => ScrewSize::M2_5,
            "M3" => ScrewSize::M3,
            "M4" => ScrewSize::M4,
            "M5" => ScrewSize::M5,
            "M6" => ScrewSize::M6,
            "M8" => ScrewSize::M8,
            "M10" => ScrewSize::M10,
            _ => return None,
        })
    }

    fn planned_screw(&self) -> Option<PlannedScrew> {
        let (kind, own) = match self.call() {
            "screw" if !self.extra(4) => {
                let kind = match self.arg(0)?.call() {
                    "SocketHeadCap" => ScrewKind::SocketHeadCap,
                    "ButtonHead" => ScrewKind::ButtonHead,
                    "Countersunk" => ScrewKind::Countersunk,
                    "HexBolt" => ScrewKind::HexBolt,
                    _ => return None,
                };
                (kind, 1)
            }
            "bolt" if !self.extra(3) => (ScrewKind::HexBolt, 0),
            _ => return None,
        };
        Some(PlannedScrew {
            kind,
            size: self.arg(own)?.screw_size()?,
            length: self.arg(own + 1)?.length()?,
            thread: match self.arg(own + 2) {
                Some(thread) => ScrewThread::Length(thread.length()?),
                None => ScrewThread::Usual,
            },
        })
    }

    /// What holds the thread of a screw. The SDK refuses a nut and an insert for another size
    fn screw_hold(&self, size: ScrewSize) -> Option<ScrewHold> {
        let own = match self.call() {
            "Plastic" => return Some(ScrewHold::Plastic),
            "Metal" => return Some(ScrewHold::Metal),
            "HeatSetInsert" => "heat_set_insert",
            "Nut" => "nut",
            _ => return None,
        };
        let made = self.arg(0)?;
        if made.call() != own || made.extra(1) || made.arg(0)?.screw_size()? != size {
            return None;
        }
        let grip = self.arg(1)?.length()?;
        Some(if own == "nut" {
            ScrewHold::Nut { grip }
        } else {
            ScrewHold::Insert { grip }
        })
    }

    fn screw_tool(&self) -> Option<ScrewTool> {
        Some(match self.call() {
            "HexKey" => ScrewTool::HexKey,
            "Socket" => ScrewTool::Socket,
            "Round" => ScrewTool::Round(self.arg(0)?.length()?),
            _ => return None,
        })
    }

    fn planned_nozzle(&self) -> Option<PlannedNozzle> {
        match self.call() {
            "STANDARD_NOZZLE" => Some(PlannedNozzle::standard()),
            "nozzle" if !self.extra(2) => Some(PlannedNozzle {
                line: self.arg(0)?.length()?,
                layer: self.arg(1)?.length()?,
            }),
            _ => None,
        }
    }

    fn planned_grip(&self) -> Option<PlannedGrip> {
        if self.call() != "gripped" || self.extra(8) {
            return None;
        }
        let (blank, skin) = (self.arg(0)?, self.arg(1)?);
        if skin.call() != "skin_at" || skin.extra(3) || skin.arg(0)?.site() != blank.site() {
            return None;
        }
        let length_or = |slot, usual| match self.arg(slot) {
            Some(own) => own.length(),
            None => Some(Formula::mm(usual)),
        };
        let end = |slot| match self.arg(slot) {
            None => Some(GripRunOut::Over(Formula::mm(1.))),
            Some(own) => match own.call() {
                "RunOut" => Some(GripRunOut::Over(own.arg(0)?.length()?)),
                "Open" => Some(GripRunOut::Open),
                _ => None,
            },
        };
        Some(PlannedGrip {
            blank: blank.body(key("blank"))?,
            at: skin.arg(1)?.coords::<3>()?,
            up: skin.arg(2)?.direction()?,
            pattern: match self.arg(3) {
                None => PlannedGripPattern::Diamond(Formula::degrees(30.)),
                Some(own) => match own.call() {
                    "Straight" => PlannedGripPattern::Straight,
                    "Diagonal" => PlannedGripPattern::Diagonal(own.arg(0)?.scalar()?),
                    "Diamond" => PlannedGripPattern::Diamond(own.arg(0)?.scalar()?),
                    _ => return None,
                },
            },
            pitch: length_or(4, 2.)?,
            depth: length_or(5, 0.6)?,
            length: self.arg(2)?.length()?,
            low: end(6)?,
            high: end(7)?,
        })
    }

    fn nozzle_test(&self) -> Option<Check> {
        let test = match self.call() {
            "check_drawing" if !self.extra(2) => {
                NozzleTest::Drawing(self.arg(1)?.profile_sketch()?)
            }
            "check_relief" if !self.extra(3) => NozzleTest::Relief {
                depth: self.arg(1)?.length()?,
                face: match self.arg(2)?.call() {
                    "Up" => PlannedPrintedFace::Up,
                    "Upright" => PlannedPrintedFace::Upright,
                    _ => return None,
                },
            },
            "check_grip" if !self.extra(2) => {
                NozzleTest::Grip(Box::new(self.arg(1)?.planned_grip()?))
            }
            _ => return None,
        };
        let nozzle = self.arg(0)?.planned_nozzle()?;
        Some(AssemblyCheck::Nozzle { nozzle, test }.into())
    }

    /// Which way a part goes, along slot `at` or around the one after it
    fn way(&self, at: usize) -> Option<Travel> {
        match (self.arg(at), self.arg(at + 1)) {
            (Some(way), None) => Some(Travel::Along(way.direction()?)),
            (None, Some(axis)) => axis.around(),
            _ => None,
        }
    }
}

/// Joins two values that need a finished solid, and conditions about them. None for anything that the
/// shared model cannot ask for
pub(super) fn measured_binary(op: Binary, sides: [Resolved; 2]) -> Option<Kind> {
    let [a, b] = sides.each_ref().map(|own| own.value.as_ref());
    if op == Binary::And {
        return match (a.truth(), b.truth()) {
            (Some(false), _) => Some(Kind::Truth(false)),
            (Some(true), _) if b.is_condition() => Some(b.kind.clone()),
            (_, Some(true)) if a.is_condition() => Some(a.kind.clone()),
            (None, None) if a.is_condition() && b.is_condition() => {
                Some(Kind::Call("all_hold", sides.map(Some).into()))
            }
            _ => None,
        };
    }
    let is_value = |own: &Node| own.is_measure() || own.scalar().is_some();
    if !(a.is_measure() || b.is_measure()) || !is_value(a) || !is_value(b) {
        return None;
    }
    let name = match op {
        Binary::Add => "measured_sum",
        Binary::Subtract => "measured_difference",
        Binary::Less => "is_less",
        Binary::More => "is_more",
        Binary::AtLeast => "is_at_least",
        Binary::AtMost => "is_at_most",
        Binary::Equal => "is_equal",
        Binary::NotEqual => "is_not_equal",
        _ => return None,
    };
    Some(Kind::Call(name, sides.map(Some).into()))
}

impl Lower<'_> {
    /// The message of an `ensure`, if it is known before the build
    pub(super) fn guard_message(&mut self, call: &Expr) -> Option<String> {
        let (ExprKind::Call { arguments, .. } | ExprKind::Method { arguments, .. }) = &call.kind
        else {
            return None;
        };
        match &self.expr(&arguments.last()?.value).kind {
            Kind::Text(own) => Some(own.clone()),
            _ => None,
        }
    }

    /// Lowers something as a whole. If that is not possible nothing is left of it, and the caller
    /// reports one loss for everything in it
    fn whole_or_nothing<T>(
        &mut self,
        span: Span,
        lower: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let owner = std::mem::replace(&mut self.active, Owner::Binding(span));
        let calls = std::mem::take(&mut self.calls);
        let (notes, guards) = (self.notes.len(), self.guards.len());
        let requirements = self.parts.requirements.len();
        let found = lower(self).filter(|_| self.notes.len() == notes);
        self.active = owner;
        let new = std::mem::replace(&mut self.calls, calls);
        if found.is_some() {
            for (site, call) in new {
                self.calls.entry(site).or_insert(call);
            }
        } else {
            self.notes.truncate(notes);
            self.guards.truncate(guards);
            self.parts.requirements.truncate(requirements);
        }
        found
    }

    /// Keeps a condition that a helper, a loop or a name worked out
    pub(super) fn guard_value(&mut self, e: &Expr, reason: &str) -> Option<()> {
        self.whole_or_nothing(e.span, |all| {
            let left = all.expr(e);
            left.is_condition().then(|| all.wants(e.span, left, reason))
        })
    }

    /// A guard whose left side says everything
    fn wants(&mut self, span: Span, left: Value, reason: &str) {
        let right = self.node(span, Kind::Truth(true));
        self.guards.push(Guard {
            span,
            reason: reason.into(),
            left,
            limit: Limit::Equal,
            right,
        });
    }

    /// Keeps a statement that only checks something, or a loop over such statements
    pub(super) fn check_statement(&mut self, e: &Expr) -> Option<()> {
        self.whole_or_nothing(e.span, |all| all.check_step(e))
    }

    fn check_step(&mut self, e: &Expr) -> Option<()> {
        let call = bare(e);
        let syntax = self.syntax;
        if let Some(guard) = syntax.guard(call.span) {
            let message = self.guard_message(call);
            self.guard(guard, message.as_deref());
            return Some(());
        }
        if let ExprKind::For(step) = &call.kind {
            return self.check_rounds(step, call.span);
        }
        let (name, _) = syntax.call(call)?;
        STATEMENTS.contains(&name).then_some(())?;
        let left = self.expr(call);
        let reason = self.source.slice(call.span).to_owned();
        self.wants(call.span, left, &reason);
        Some(())
    }

    fn check_rounds(&mut self, step: &For, span: Span) -> Option<()> {
        if step.state.is_some() {
            return None;
        }
        let values = match &step.source {
            Series::Range { from, to, with_end } => {
                let (from, to) = (self.expr(from), self.expr(to));
                let end = to.integer()?.checked_add(i64::from(*with_end))?;
                if from.is_decided || to.is_decided {
                    return None;
                }
                let start = from.integer()?;
                let count = usize::try_from(end.checked_sub(start)?.max(0)).ok()?;
                self.expansion.take_rounds(count)?;
                (start..end)
                    .map(|n| self.node(span, Kind::Whole(n)))
                    .collect()
            }
            Series::List(list) => {
                let (list, measured) = self.measured(list);
                // another selection could take another number of rounds
                if list.is_decided {
                    return None;
                }
                self.expansion.record_target(&step.target, measured);
                list.calls(&mut self.calls, &self.active);
                let items = list.items()?.to_vec();
                self.expansion.take_rounds(items.len())?;
                items
            }
        };
        for value in values {
            let mut frame = Frame::new(span);
            expand::bind(&mut frame, &step.target, value)?;
            self.expansion.frames.push(frame);
            let done = self.check_round(step);
            self.expansion.frames.pop();
            done?;
        }
        Some(())
    }

    fn check_round(&mut self, step: &For) -> Option<()> {
        if let Some(guard) = &step.guard {
            let test = self.expr(guard);
            if test.is_decided {
                return None;
            }
            if !test.truth()? {
                return Some(());
            }
        }
        for statement in &step.body.statements {
            match statement {
                Statement::Let(own) => self.bind_local(own)?,
                Statement::Do(own) => self.check_step(own)?,
            }
        }
        step.body
            .result
            .as_deref()
            .map_or(Some(()), |own| self.check_step(own))
    }

    /// The requirements that a guard stands for
    pub(super) fn guard_checks(
        &self,
        guard: &Guard,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Vec<Check>> {
        if STATEMENTS.contains(&guard.left.call()) {
            return self.statement_checks(&guard.left, captured);
        }
        if let Some(own) = guard.check(captured) {
            return Some(vec![own]);
        }
        let all = if guard.left.is_condition() {
            guard.left.conditions()?
        } else {
            vec![Compared {
                left: &guard.left,
                limit: guard.limit,
                right: &guard.right,
            }]
        };
        let mut checks = Vec::new();
        let mut solids = Vec::new();
        for own in all {
            match self.compared_check(&own, captured)? {
                Wanted::Check(own) => checks.push(own),
                Wanted::Solids(own) => solids.push(own),
            }
        }
        if !solids.is_empty() {
            // a selected part comes with its own checks, and not with those of tools alone
            let is_own = solids.iter().any(|own| own.parts().next().is_some());
            if matches!(self.scope, Scope::Part { .. }) && !is_own {
                return None;
            }
            checks.push(AssemblyCheck::Solids(solids).into());
        }
        Some(checks)
    }

    fn statement_checks(&self, own: &Node, captured: &BTreeMap<Site, Key>) -> Option<Vec<Check>> {
        let check = self
            .placed_check(own, captured)
            .or_else(|| self.motion_requirement(own, captured));
        match check {
            Some(check) => Some(vec![check]),
            None => self.assembly_checks(own, captured),
        }
    }

    fn compared_check(&self, own: &Compared<'_>, captured: &BTreeMap<Site, Key>) -> Option<Wanted> {
        let (left, limit, right) = (own.left, own.limit, own.right);
        for (gears, limit, size) in [(left, limit, right), (right, seen_from_right(limit), left)] {
            let measure = match gears.call() {
                "mesh_gap" => MeshMeasure::Gap,
                "mesh_contact" => MeshMeasure::Contact,
                _ => continue,
            };
            let own = AssemblyCheck::Mesh {
                mesh: gears.arg(0)?.mesh()?,
                measure,
                limit,
                size: match measure {
                    MeshMeasure::Gap => size.length()?,
                    MeshMeasure::Contact => size.scalar()?,
                },
            };
            return Some(Wanted::Check(own.into()));
        }
        let own = SolidCompare {
            left: self.solid_measure(left, captured)?,
            limit,
            right: self.solid_measure(right, captured)?,
        };
        own.is_flat_enough().then_some(Wanted::Solids(own))
    }

    fn solid_measure(&self, own: &Node, captured: &BTreeMap<Site, Key>) -> Option<SolidMeasure> {
        let both = || {
            Some(Box::new([
                self.solid_measure(own.arg(0)?, captured)?,
                self.solid_measure(own.arg(1)?, captured)?,
            ]))
        };
        let boxed = || self.solid_term(own.arg(0)?.arg(0)?.arg(0)?, captured);
        Some(match own.call() {
            "volume" if own.scalar().is_none() => {
                SolidMeasure::Volume(self.solid_term(own.arg(0)?, captured)?)
            }
            "low_x" => SolidMeasure::Low(boxed()?, BoxAxis::X),
            "low_y" => SolidMeasure::Low(boxed()?, BoxAxis::Y),
            "low_z" => SolidMeasure::Low(boxed()?, BoxAxis::Z),
            "high_x" => SolidMeasure::High(boxed()?, BoxAxis::X),
            "high_y" => SolidMeasure::High(boxed()?, BoxAxis::Y),
            "high_z" => SolidMeasure::High(boxed()?, BoxAxis::Z),
            "measured_sum" => SolidMeasure::Sum(both()?),
            "measured_difference" => SolidMeasure::Difference(both()?),
            _ => match &own.kind {
                Kind::Extent(of, axis) => {
                    let axis = match axis {
                        Measurement::SizeX => BoxAxis::X,
                        Measurement::SizeY => BoxAxis::Y,
                        Measurement::SizeZ => BoxAxis::Z,
                        _ => return None,
                    };
                    let part = SolidTerm::Part(captured.get(of)?.clone());
                    SolidMeasure::Difference(Box::new([
                        SolidMeasure::High(part.clone(), axis),
                        SolidMeasure::Low(part, axis),
                    ]))
                }
                _ => SolidMeasure::Size(folded(own.length()?)),
            },
        })
    }

    /// A part of the design where it was made, or a solid that is only there to measure
    fn solid_term(&self, own: &Node, captured: &BTreeMap<Site, Key>) -> Option<SolidTerm> {
        if let Some(part) = captured.get(&own.site()) {
            return Some(SolidTerm::Part(part.clone()));
        }
        Some(match own.call() {
            "common" if !own.extra(2) => SolidTerm::Common(Box::new([
                self.solid_term(own.arg(0)?, captured)?,
                self.solid_term(own.arg(1)?, captured)?,
            ])),
            "moved" if !own.extra(2) && own.arg(1)?.motion().is_some() => SolidTerm::Moved(
                Box::new(self.solid_term(own.arg(0)?, captured)?),
                folded_motion(own.arg(1)?.motion()?),
            ),
            _ => SolidTerm::Tool(Box::new(own.body(key("tool"))?)),
        })
    }

    /// The requirements that an item of a design asks for beyond gaps, rests and motions
    pub(super) fn assembly_checks(
        &self,
        item: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Vec<Check>> {
        let target = |slot| self.target(item.arg(slot)?, captured);
        let targets = |slot| match item.arg(slot) {
            Some(list) => list
                .items()?
                .iter()
                .map(|own| self.target(own, captured))
                .collect::<Option<Vec<_>>>(),
            None => Some(Vec::new()),
        };
        let mut checks = Vec::new();
        let own = match item.call() {
            "seats" if !item.extra(2) => AssemblyCheck::Held {
                between: [target(0)?, target(1)?],
                fit: HeldFit::Seat,
            },
            // without an overlap the printer decides, and in a round hole the SDK measures another way
            "press" if item.arg(4).is_none_or(|own| own.truth() == Some(false)) => {
                let overlap = item.arg(2)?.length()?;
                let within = match item.arg(3) {
                    Some(own) => own.length()?,
                    None => Formula::mm(GAP_WITHIN),
                };
                if !is_literal(&within, |mm| mm >= GAP_WITHIN) {
                    checks.push(Check::Formula {
                        left: overlap.clone() - Formula::mm(GAP_WITHIN),
                        limit: Limit::GreaterOrEqual,
                        right: Formula::mm(ROUNDING),
                    });
                }
                AssemblyCheck::Held {
                    between: [target(0)?, target(1)?],
                    fit: HeldFit::Press { overlap, within },
                }
            }
            "clearance"
                if item.arg(2)?.call() == "mesh_gap"
                    && item.arg(3).is_none()
                    && item.arg(5).is_none_or(|own| own.truth() == Some(false))
                    && !item.extra(6) =>
            {
                let mesh = item.arg(2)?.arg(0)?.mesh()?;
                let within = match item.arg(4) {
                    Some(own) => own.length()?,
                    None => Formula::mm(GAP_WITHIN),
                };
                if !is_literal(&within, |mm| mm >= GAP_WITHIN) {
                    let least = AssemblyCheck::Mesh {
                        mesh: mesh.clone(),
                        measure: MeshMeasure::Gap,
                        limit: Limit::GreaterOrEqual,
                        size: Formula::mm(GAP_WITHIN + ROUNDING),
                    };
                    checks.push(least.into());
                }
                AssemblyCheck::MeshClearance {
                    between: [target(0)?, target(1)?],
                    mesh,
                    within,
                }
            }
            "slides_free" if !item.extra(4) => {
                let way = Travel::Along(item.arg(1)?.direction()?);
                self.play(target(0)?, way, PlayLimit::Free, targets(2)?, targets(3)?)?
            }
            "part_play" if !item.extra(8) => {
                let limit = match (item.arg(3), item.arg(4), item.arg(5)) {
                    (None, None, None) => PlayLimit::Free,
                    (Some(most), None, None) => PlayLimit::AtMost(most.scalar()?),
                    (None, Some(least), None) => PlayLimit::AtLeast(least.scalar()?),
                    (None, None, Some(most)) => PlayLimit::Locked(most.scalar()?),
                    _ => return None,
                };
                self.play(target(0)?, item.way(1)?, limit, targets(6)?, targets(7)?)?
            }
            "mass_at_most" if !item.extra(3) => AssemblyCheck::MassAtMost {
                part: target(0)?,
                limit: item.arg(1)?.scalar()?,
                density: item.arg(2)?.scalar()?,
            },
            "check_fastener" if !item.extra(14) && self.has_every_part() => {
                let screw = item.arg(0)?.planned_screw()?;
                let mut stack = vec![target(3)?];
                stack.extend(targets(6)?);
                let last = target(4)?;
                if stack != [last.clone()] {
                    stack.push(last);
                }
                let without = targets(7)?;
                let limit = |slot| match item.arg(slot) {
                    Some(own) => own.length().map(Some),
                    None => Some(None),
                };
                AssemblyCheck::Fastener(Box::new(PlannedInstall {
                    at: item.arg(1)?.coords::<3>()?.map(folded),
                    into: item.arg(2)?.direction()?,
                    around: self.others(|name| stack.contains(name) || without.contains(name)),
                    stack,
                    hold: item.arg(5)?.screw_hold(screw.size)?,
                    rules: ScrewRules {
                        thread: limit(8)?,
                        wall: limit(9)?,
                        tip_room: limit(10)?,
                        tool: match item.arg(11) {
                            Some(own) => Some(own.screw_tool()?),
                            None => None,
                        },
                        access: limit(12)?,
                        may_stand_out: match item.arg(13) {
                            Some(own) => own.truth()?,
                            None => false,
                        },
                    },
                    screw,
                }))
            }
            _ => return Some(vec![item.nozzle_test()?]),
        };
        checks.push(own.into());
        Some(checks)
    }

    /// How far a part goes among all others needs every one of them
    fn has_every_part(&self) -> bool {
        matches!(self.scope, Scope::Design)
            && !self
                .notes
                .iter()
                .any(|(_, note)| note.what == IntentKind::Features)
    }

    fn others(&self, is_named: impl Fn(&Key) -> bool) -> Vec<Key> {
        let all = self.parts.occurrences.iter().map(|own| &own.name);
        all.filter(|name| !is_named(name)).cloned().collect()
    }

    fn play(
        &self,
        first: Key,
        way: Travel,
        limit: PlayLimit,
        together: Vec<Key>,
        without: Vec<Key>,
    ) -> Option<AssemblyCheck> {
        self.has_every_part().then(|| {
            let mut moving = vec![first];
            moving.extend(together);
            let obstacles = self.others(|name| moving.contains(name) || without.contains(name));
            AssemblyCheck::Play {
                moving,
                obstacles,
                pressed: Vec::new(),
                way,
                limit,
            }
        })
    }

    /// Tells every play and motion which of its parts a press fit of the design holds together. They
    /// stay together however little they overlap
    pub(super) fn hold_pressed_parts(&mut self, design: &Node, captured: &BTreeMap<Site, Key>) {
        let fits = design.arg(1).and_then(Node::items).unwrap_or_default();
        for fit in fits {
            let class = fit.arg(2);
            // each class of a choice would need checks of its own
            let is_open = class.is_some_and(|own| matches!(own.kind, Kind::Choice(_)));
            let is_pressed = match fit.call() {
                "press" => true,
                "fit_of" | "clearance" => is_open || class.is_some_and(|own| own.call() == "Press"),
                _ => false,
            };
            let Some(pair) = is_pressed
                .then(|| self.fit_targets(fit, captured))
                .flatten()
            else {
                continue;
            };
            let mut is_lost = false;
            for requirement in &mut self.parts.requirements {
                let Check::Motion(motion) = &mut requirement.check else {
                    continue;
                };
                if is_open {
                    if press(&mut motion.clone(), &pair) {
                        requirement.check = Check::Outside;
                        is_lost = true;
                    }
                } else {
                    press(motion, &pair);
                }
            }
            if is_lost {
                self.loss(IntentKind::Requirements, fit.span);
            }
        }
    }

    fn fit_targets(&self, fit: &Node, captured: &BTreeMap<Site, Key>) -> Option<[Key; 2]> {
        Some([
            self.target(fit.arg(0)?, captured)?,
            self.target(fit.arg(1)?, captured)?,
        ])
    }
}

/// Holds two parts together in a check, and tells whether that changes anything
fn press(motion: &mut MotionCheck, pair: &[Key; 2]) -> bool {
    let is_same = |own: &[Key; 2]| {
        let [a, b] = own;
        own == pair || [b, a] == pair.each_ref()
    };
    let crossing = |moving: &[Key], obstacles: &[Key]| {
        let [a, b] = pair;
        [[a, b], [b, a]]
            .into_iter()
            .find(|[goes, stays]| moving.contains(goes) && obstacles.contains(stays))
            .map(|pair| pair.map(Key::clone))
    };
    let all_placed = |sweep: &MotionCheck| match sweep {
        MotionCheck::Sweep {
            tracks, touching, ..
        } => {
            let is_there = |name: &Key| {
                let mut stocks = tracks.iter().map(|(stock, _)| stock);
                stocks.any(|own| matches!(own, MotionStock::Placed(own) if own == name))
            };
            pair.iter().all(is_there) && !touching.iter().any(|(own, _)| is_same(own))
        }
        _ => false,
    };
    let new = match motion {
        MotionCheck::Sweep { .. } if all_placed(motion) => AssemblyCheck::Joined {
            motion: Box::new(motion.clone()),
            pressed: vec![pair.clone()],
        },
        MotionCheck::StopsAt {
            moving,
            obstacles,
            way,
            limit,
        } => {
            let Some(own) = crossing(moving, obstacles) else {
                return false;
            };
            AssemblyCheck::Play {
                moving: moving.clone(),
                obstacles: obstacles.clone(),
                pressed: vec![own],
                way: way.clone(),
                limit: PlayLimit::AtMost(limit.clone()),
            }
        }
        MotionCheck::Assembly(own) => {
            let (pressed, new) = match own.as_mut() {
                AssemblyCheck::Play {
                    moving,
                    obstacles,
                    pressed,
                    ..
                } => (pressed, crossing(moving, obstacles)),
                AssemblyCheck::Joined { motion, pressed } => {
                    (pressed, all_placed(motion).then(|| pair.clone()))
                }
                _ => return false,
            };
            let new = new.filter(|_| !pressed.iter().any(is_same));
            let is_new = new.is_some();
            pressed.extend(new);
            return is_new;
        }
        MotionCheck::Sweep { .. } | MotionCheck::GearGap { .. } => return false,
    };
    *motion = MotionCheck::Assembly(Box::new(new));
    true
}
