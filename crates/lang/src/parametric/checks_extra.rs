//! Checks of finished assemblies: how parts hold each other and how far they go, screws, mass, gears
//! that run together, what solids measure, and details for a nozzle

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{
    AssemblyCheck, BoxAxis, Check, Drive, DriverInstall, Engagement, FitClass, Formula, GAP_WITHIN,
    GripRunOut, HeldFit, Insertion, IntentKind, Key, Limit, Measurement, MeshMeasure, MotionCheck,
    MotionStock, MotionTest, NozzleTest, Parameters, PlannedBody, PlannedDirection, PlannedDriver,
    PlannedFeature, PlannedGrip, PlannedGripPattern, PlannedHandle, PlannedInstall, PlannedMesh,
    PlannedNozzle, PlannedPart, PlannedPrintedFace, PlannedProcedure, PlannedScrew,
    PlannedTransform, PlayLimit, ProcedureStep, ScrewHold, ScrewKind, ScrewRules, ScrewSize,
    ScrewThread, ScrewTool, SolidCompare, SolidMeasure, SolidTerm, StepOrigin, Travel, WallMeasure,
    WallTarget, Work,
};

use super::answers::Sure;
use super::choices::Clearance;
use super::expand::{self, Frame, Named};
use super::freeform_topo;
use super::printer::Rule;
use super::provenance::Switches;
use super::{
    Binary, Demand, Demanded, Expr, ExprKind, Guard, Kind, Lower, Node, Owner, Resolved, Scope,
    Series, Site, Span, Statement, Value, bare, key,
};
use crate::syntax::For;

/// Calls that check something and give no value
const STATEMENTS: [&str; 4] = [
    "check_drawing",
    "check_relief",
    "check_grip",
    "check_clearance",
];

/// Where a call that makes a part has the relief of its first layer
const RELIEF: usize = 16;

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

/// What a fit of a design says about two parts that go as one
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pressed {
    No,
    Yes,
    /// Another selection or a value that nobody knows here decides
    Maybe,
}

/// A part of an assembly that keeps a clearance
struct Member<'a> {
    name: &'a str,
    own: CheckedSolid,
    /// The outermost rigid group that it is in, by the row of the first part of that
    bound: Option<usize>,
}

enum CheckedSolid {
    /// A placed part of the model
    Placed(Key),
    /// One that the design does not have
    Tool(Box<PlannedBody>),
}

impl Member<'_> {
    fn key(&self) -> &Key {
        match &self.own {
            CheckedSolid::Placed(own) => own,
            CheckedSolid::Tool(own) => &own.name,
        }
    }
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
            "Wood" => return Some(ScrewHold::Wood),
            "Anchor" if !self.extra(2) => {
                return Some(ScrewHold::Anchor {
                    hole: self.arg(0)?.length()?,
                    depth: self.arg(1)?.length()?,
                });
            }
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
            "check_drawing" if !self.extra(2) => NozzleTest::Drawing(self.arg(1)?.outline()?),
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

    fn threaded_step(&self) -> Option<&Node> {
        let mut step = self.arg(0)?;
        if step.call() == "with_handle" {
            step = step.arg(0)?;
        }
        (step.call() == "insert_step_threaded").then_some(step)
    }

    /// Whether this fit holds its two parts together. Anything that nobody knows may do that
    fn pressed(&self) -> Pressed {
        match self.call() {
            "press" | "thread_fit" => Pressed::Yes,
            "seats" | "rests_on" | "line_to_line" => Pressed::No,
            "fit_of" | "clearance" => match self.arg(2) {
                Some(class) if class.call() == "Press" => Pressed::Yes,
                Some(class)
                    if matches!(class.call(), "Snug" | "Sliding" | "Loose" | "mesh_gap")
                        || class.length().is_some() =>
                {
                    Pressed::No
                }
                _ => Pressed::Maybe,
            },
            _ => Pressed::Maybe,
        }
    }

    /// The length in a slot that a call can leave out. None if it is no length of the shared model
    pub(super) fn optional_length(&self, at: usize) -> Option<Option<Formula>> {
        self.arg(at)
            .map_or(Some(None), |own| own.length().map(Some))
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
        let before = self.checkpoint();
        let notes = self.notes.len();
        let found = lower(self).filter(|_| self.notes.len() == notes);
        self.active = owner;
        if found.is_none() {
            self.roll_back(before);
        }
        let new = std::mem::replace(&mut self.calls, calls);
        for (site, call) in new {
            self.calls.entry(site).or_insert(call);
        }
        found
    }

    /// Keeps a condition that a helper, a loop or a name worked out
    pub(super) fn guard_value(&mut self, e: &Expr, reason: &str, sure: &Sure) -> Option<()> {
        self.whole_or_nothing(e.span, |all| {
            let left = all.expr(e);
            left.is_condition()
                .then(|| all.wants(sure.clone(), e.span, left, reason))
        })
    }

    /// A guard whose left side says everything
    fn wants(&mut self, sure: Sure, span: Span, left: Value, reason: &str) {
        let right = self.node(span, Kind::Truth(true));
        self.demands.push(Demand {
            sure,
            span,
            what: Demanded::Guard(Guard {
                reason: reason.into(),
                left,
                limit: Limit::Equal,
                right,
            }),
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
            let sure = self.sure(call.span)?;
            let message = self.guard_message(call);
            self.guard(guard, message.as_deref(), &sure);
            return Some(());
        }
        if let ExprKind::For(step) = &call.kind {
            return self.check_rounds(step, call.span);
        }
        let (name, _) = syntax.call(call)?;
        STATEMENTS.contains(&name).then_some(())?;
        let sure = self.sure(call.span)?;
        let left = self.expr(call);
        if matches!(name, "check_drawing" | "check_relief" | "check_grip")
            && left.nozzle_test().is_none()
        {
            return None;
        }
        let reason = self.source.slice(call.span).to_owned();
        self.wants(sure, call.span, left, &reason);
        Some(())
    }

    fn check_rounds(&mut self, step: &For, span: Span) -> Option<()> {
        if step.state.is_some() {
            return None;
        }
        let values = match &step.source {
            Series::Range { from, to, with_end } => {
                let ((from, to), trail) = self.with_trail(|own| (own.expr(from), own.expr(to)));
                let end = to.integer()?.checked_add(i64::from(*with_end))?;
                if from.is_decided || to.is_decided {
                    return None;
                }
                let start = from.integer()?;
                let count = usize::try_from(end.checked_sub(start)?.max(0)).ok()?;
                self.expansion.take_rounds(count)?;
                (start..end)
                    .map(|n| Named::new(self.node(span, Kind::Whole(n)), &trail))
                    .collect()
            }
            Series::List(list) => {
                let list = self.trailed(list);
                // another selection could take another number of rounds
                if list.value.is_decided {
                    return None;
                }
                list.value.calls(&mut self.calls, &self.active);
                let items = list.each_item()?;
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
        let always = Switches::new();
        if let Some(guard) = &step.guard {
            let test = self.taken(guard.span, &always, |s| s.expr(guard));
            if test.is_decided {
                return None;
            }
            if !test.truth()? {
                return Some(());
            }
        }
        self.taken(step.body.span, &always, |s| {
            for statement in &step.body.statements {
                match statement {
                    Statement::Let(own) => s.bind_local(own)?,
                    Statement::Do(own) => s.check_step(own)?,
                }
            }
            let result = step.body.result.as_deref();
            result.map_or(Some(()), |own| s.check_step(own))
        })
    }

    /// The requirements that a guard stands for
    pub(super) fn guard_checks(
        &self,
        guard: &Guard,
        design: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Vec<Check>> {
        if STATEMENTS.contains(&guard.left.call()) {
            let own = &guard.left;
            let check = own.nozzle_test();
            let check = check.or_else(|| self.clearance_of_all(own, design, captured))?;
            return Some(vec![check]);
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

    pub(super) fn procedure(&self, item: &Node, captured: &BTreeMap<Site, Key>) -> Option<Check> {
        if !self.has_every_part() {
            return None;
        }
        let target = |node| self.target(node, captured);
        let names = |list: &Node| {
            list.items()?
                .iter()
                .map(|p| self.target(p, captured))
                .collect::<Option<Vec<_>>>()
        };
        let (order, removal) = match item.call() {
            "assembly_order" => (item, None),
            "with_removal" if !item.extra(2) => (item.arg(0)?, Some(names(item.arg(1)?)?)),
            _ => return None,
        };
        if order.call() != "assembly_order" || order.extra(2) {
            return None;
        }
        let base = names(order.arg(0)?)?;
        let mut steps = Vec::new();
        for node in order.arg(1)?.items()? {
            let (step, handle) = if node.call() == "with_handle" && !node.extra(3) {
                (
                    node.arg(0)?,
                    Some(PlannedHandle {
                        shape: freeform_topo::nested(node.arg(1)?.body(key("handle"))?)?,
                        turn: node.arg(2)?.scalar()?,
                    }),
                )
            } else {
                (node.as_ref(), None)
            };
            let part = target(step.arg(0)?)?;
            let distance = step.arg(2)?.length()?;
            let insertion = match step.call() {
                "insert_step" if handle.is_none() && !step.extra(3) => Insertion::Slide {
                    way: step.arg(1)?.direction()?,
                    pressed: Vec::new(),
                },
                "insert_step_driven" | "insert_step_threaded" if !step.extra(11) => {
                    let screw = step.arg(1)?.planned_screw()?;
                    let mut stack = vec![target(step.arg(5)?)?];
                    if let Some(through) = step.arg(8) {
                        stack.extend(names(through)?);
                    }
                    let last = target(step.arg(6)?)?;
                    if stack != [last.clone()] {
                        stack.push(last);
                    }
                    if is_repeated(&stack) {
                        return None;
                    }
                    let install = DriverInstall {
                        at: step.arg(3)?.coords::<3>()?.map(folded),
                        into: step.arg(4)?.direction()?,
                        stack,
                        engagement: Engagement::Clear(step.arg(7)?.screw_hold(screw.size)?),
                        rules: ScrewRules {
                            tool: match step.arg(9) {
                                Some(tool) => Some(tool.screw_tool()?),
                                None => None,
                            },
                            access: match step.arg(10) {
                                Some(access) => Some(access.length()?),
                                None => None,
                            },
                            ..Default::default()
                        },
                        screw,
                    };
                    // Only the actual fit in design(fits: ...) grants a thread allowance.
                    Insertion::Driven(Box::new(PlannedDriver { install, handle }))
                }
                _ => return None,
            };
            steps.push(ProcedureStep {
                part,
                distance,
                insertion,
            });
        }
        Some(
            AssemblyCheck::Procedure(Box::new(PlannedProcedure {
                base,
                steps,
                removal,
            }))
            .into(),
        )
    }

    /// The requirements that an item of a design asks for beyond gaps, rests and motions
    pub(super) fn assembly_checks(
        &mut self,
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
        let own = match item.call() {
            "thread_fit" if !item.extra(1) => {
                let step = item.threaded_step()?;
                let size = step.arg(1)?.planned_screw()?.size;
                AssemblyCheck::Held {
                    between: self.fit_targets(item, captured)?,
                    fit: HeldFit::Press {
                        overlap: Formula::mm(size.pitch() / 2.),
                        within: Formula::mm(GAP_WITHIN),
                    },
                }
            }
            "seats" if !item.extra(2) => {
                let between = [target(0)?, target(1)?];
                // the SDK refuses a design with a seat between two parts that print
                if !between.iter().any(|name| self.is_reference(name)) {
                    return None;
                }
                AssemblyCheck::Held {
                    between,
                    fit: HeldFit::Seat,
                }
            }
            "line_to_line" => {
                let select = |slot| {
                    let node = item.arg(slot)?;
                    let target = match node.call() {
                        "body_at" => WallTarget::Body(Box::new(node.arg(1)?.coords()?)),
                        "piece" => WallTarget::Piece(node.arg(1)?.integer()?.try_into().ok()?),
                        "pin" => WallTarget::Pin(node.arg(1)?.integer()?.try_into().ok()?),
                        _ => return Some((target(slot)?, WallTarget::Whole, false)),
                    };
                    let part = node.arg(0)?;
                    Some((
                        self.target(part, captured)?,
                        target,
                        part.has_split_filament(),
                    ))
                };
                let (a, first, first_filament) = select(0)?;
                let (b, second, second_filament) = select(1)?;
                let measure = match (item.arg(4), item.arg(5)) {
                    (Some(axis), None) => WallMeasure::Along(axis.direction()?),
                    (None, Some(axis)) => WallMeasure::Around(axis.direction()?),
                    (None, None) => WallMeasure::Closest,
                    _ => return None,
                };
                let mut pin_fits = Vec::new();
                for (name, wall) in [(&a, &first), (&b, &second)] {
                    let split = self.placed_part(name)?.planned_split();
                    match wall {
                        WallTarget::Piece(_) | WallTarget::Pin(_) => {
                            for pin in split?.pin_fits()? {
                                if !pin_fits.contains(&pin) {
                                    pin_fits.push(pin);
                                }
                            }
                        }
                        _ if split.is_some() => return None,
                        _ => {}
                    }
                }
                if !pin_fits.is_empty() && (first_filament || second_filament) {
                    return None;
                }
                let round = match item.arg(3) {
                    Some(flag) => flag.truth()?,
                    None => false,
                };
                let allowance = if round || pin_fits.iter().any(|(_, up)| *up) {
                    let reference = Formula::mm(2.);
                    let hole = self.derived(item.span, "fit_hole", Rule::Hole(reference.clone()));
                    Some((Formula::of(&hole) - reference) / 2.)
                } else {
                    None
                };
                let mut joint_gaps = Vec::new();
                for (class, upright) in pin_fits {
                    let name = match class {
                        FitClass::Press => "press",
                        FitClass::Snug => "snug",
                        FitClass::Sliding => "sliding",
                        FitClass::Loose => "loose",
                    };
                    let key = self.derived(item.span, "joint_gap", Rule::Gap(name));
                    let mut gap = Formula::of(&key);
                    if upright {
                        gap = gap + allowance.clone()?;
                    }
                    joint_gaps.push((class, upright, gap));
                }
                AssemblyCheck::Held {
                    between: [a, b],
                    fit: HeldFit::LineToLine {
                        targets: [first, second],
                        measure,
                        joint_gaps,
                        allowance: allowance.filter(|_| round),
                        within: match item.arg(2) {
                            Some(own) => own.length()?,
                            None => Formula::mm(GAP_WITHIN),
                        },
                    },
                }
            }
            // without an overlap the printer decides, and in a round hole the SDK measures another way
            "press" if item.arg(4).is_none_or(|own| own.truth() == Some(false)) => {
                let overlap = item.arg(2)?.length()?;
                let within = match item.arg(3) {
                    Some(own) => own.length()?,
                    None => Formula::mm(GAP_WITHIN),
                };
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
                AssemblyCheck::MeshClearance {
                    between: [target(0)?, target(1)?],
                    mesh,
                    within,
                }
            }
            "slides_free" if !item.extra(4) => {
                let way = Travel::Along(item.arg(1)?.direction()?);
                self.play(
                    target(0)?,
                    way,
                    PlayLimit::Free,
                    [targets(2)?, targets(3)?],
                    None,
                )?
            }
            "part_play" if !item.extra(9) => {
                let limit = match (item.arg(3), item.arg(4), item.arg(5)) {
                    (None, None, None) => PlayLimit::Free,
                    (Some(most), None, None) => PlayLimit::AtMost(most.scalar()?),
                    (None, Some(least), None) => PlayLimit::AtLeast(least.scalar()?),
                    (None, None, Some(most)) => PlayLimit::Locked(most.scalar()?),
                    _ => return None,
                };
                let give = item.optional_length(8)?;
                let named = [targets(6)?, targets(7)?];
                self.play(target(0)?, item.way(1)?, limit, named, give)?
            }
            // the model has the solid before the relief of its first layer
            "mass_at_most" if !item.extra(3) && !self.is_relieved(item.arg(0)?) => {
                AssemblyCheck::MassAtMost {
                    part: target(0)?,
                    limit: item.arg(1)?.scalar()?,
                    density: item.arg(2)?.scalar()?,
                }
            }
            "check_fastener" if !item.extra(14) && self.has_every_part() => {
                let screw = item.arg(0)?.planned_screw()?;
                let mut stack = vec![target(3)?];
                stack.extend(targets(6)?);
                let last = target(4)?;
                if stack != [last.clone()] {
                    stack.push(last);
                }
                let without = targets(7)?;
                if is_repeated(stack.iter().chain(&without)) {
                    return None;
                }
                let limit = |slot| item.optional_length(slot);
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
            _ => return None,
        };
        Some(vec![own.into()])
    }

    /// The part itself, by the name of its place
    fn placed_part(&self, name: &Key) -> Option<&PlannedPart> {
        if self.parts.occurrences.is_empty() {
            return self.parts.parts.iter().find(|own| own.name == *name);
        }
        let mut places = self.parts.occurrences.iter();
        let part = places.find(|own| own.name == *name)?;
        self.parts.parts.iter().find(|own| own.name == part.part)
    }

    fn is_reference(&self, name: &Key) -> bool {
        self.placed_part(name).is_some_and(|own| own.reference)
    }

    /// Whether the first layer of a part gets narrower than its solid
    fn is_relieved(&self, part: &Node) -> bool {
        part.arg(RELIEF).is_some_and(|own| {
            let width = own.arg(0).and_then(Node::length);
            own.call() != "By" || !width.is_some_and(|own| is_literal(&own, |mm| mm == 0.))
        })
    }

    /// The parts of an assembly or a rigid group that has no place of its own
    fn members<'a>(
        &self,
        whole: &'a Node,
        captured: &BTreeMap<Site, Key>,
        bound: Option<usize>,
        all: &mut Vec<Member<'a>>,
    ) -> Option<()> {
        let bound = match whole.call() {
            // an assembly of nothing but one rigid group
            "assembly" if whole.arg(0)?.call() == "rigid_group" && !whole.extra(1) => {
                return self.members(whole.arg(0)?, captured, bound, all);
            }
            "assembly" => bound,
            "rigid_group" => Some(bound.unwrap_or(all.len())),
            _ => return None,
        };
        if whole.extra(3) {
            return None;
        }
        for part in whole.arg(1)?.items()? {
            let (name, _) = part.any_part_raw_and_key()?;
            let own = match self.target(part, captured) {
                Some(placed) => CheckedSolid::Placed(placed),
                None => CheckedSolid::Tool(Box::new(self.tool_of_check(part)?)),
            };
            all.push(Member { name, own, bound });
        }
        let groups = whole.arg(2).map_or(Some(&[][..]), Node::items)?;
        groups
            .iter()
            .try_for_each(|own| self.members(own, captured, bound, all))
    }

    /// What `check_clearance` asks of an assembly or a rigid group whose parts are where the design has
    /// them
    fn clearance_of_all(
        &self,
        item: &Node,
        design: &Node,
        captured: &BTreeMap<Site, Key>,
    ) -> Option<Check> {
        if item.call() != "check_clearance" || item.extra(3) {
            return None;
        }
        let mut whole = item.arg(0)?;
        if whole.call() == "assembly" && whole.arg(0)?.call() == "mated" && !whole.extra(1) {
            // the model knows no places but those that the mates of the design find
            let mated = whole.arg(0)?;
            let parts = design.arg(0)?;
            if parts.call() != "parts" || parts.arg(0)?.site() != mated.site() {
                return None;
            }
            whole = mated.arg(0)?;
        } else if !self.parts.mates.is_empty() {
            return None;
        }
        let mut members = Vec::new();
        self.members(whole, captured, None, &mut members)?;
        if is_repeated(members.iter().map(Member::key)) {
            return None;
        }
        let mut touching = Vec::new();
        for pair in item.arg(2).map_or(Some(&[][..]), Node::items)? {
            let named = |slot| {
                let own = pair.arg(slot)?;
                let name = match &own.kind {
                    Kind::Text(own) => own.as_str(),
                    _ => own.any_part_raw_and_key()?.0,
                };
                members.iter().find(|own| own.name == name)
            };
            if pair.call() != "pair" || pair.extra(2) {
                return None;
            }
            let (a, b) = (named(0)?, named(1)?);
            if a.key() != b.key() {
                touching.push([a.key().clone(), b.key().clone()]);
            }
        }
        // the check of a group is about how its own parts go together, and does not let them touch
        if whole.call() != "rigid_group" {
            for (row, a) in members.iter().enumerate() {
                let bound = members[row + 1..]
                    .iter()
                    .filter(|b| a.bound.is_some() && a.bound == b.bound);
                touching.extend(bound.map(|b| [a.key().clone(), b.key().clone()]));
            }
        }
        let (mut placed, mut tools) = (Vec::new(), Vec::new());
        for member in members {
            match member.own {
                CheckedSolid::Placed(own) => placed.push(own),
                CheckedSolid::Tool(own) => tools.push(*own),
            }
        }
        // a check of nothing but solids that no design has says nothing about the model
        if placed.is_empty() {
            return None;
        }
        let own = AssemblyCheck::ClearanceAll {
            least: item.arg(1)?.length()?,
            members: placed,
            tools,
            touching,
        };
        Some(own.into())
    }

    /// A part that a check looks at and the design leaves out, such as a key that has to reach a screw.
    /// One that the design has under the same name could be another version of it
    fn tool_of_check(&self, part: &Node) -> Option<PlannedBody> {
        let place = match part.call() {
            "part" => 4,
            "reference" => 2,
            _ => return None,
        };
        let name = part.part_name()?;
        let is_known = self.parts.parts.iter().any(|own| own.name == name)
            || self.parts.occurrences.iter().any(|own| own.name == name);
        if is_known
            || !self.has_every_part()
            || !self.parts.mates.is_empty()
            || !self.keeps_switches_of(part)
        {
            return None;
        }
        let mut body = freeform_topo::nested(part.arg(1)?.body(name)?)?;
        if let Some(by) = part.arg(place) {
            let is_free = |name: &Key| {
                *name != body.first.name && body.then.iter().all(|step| step.name != *name)
            };
            let name = (0..).map(|n| key(&format!("place_{n}"))).find(is_free)?;
            body.then.push(PlannedFeature {
                name,
                work: Work::Move(folded_motion(by.motion()?)),
                origin: StepOrigin::Authored,
            });
        }
        Some(body)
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
        [together, without]: [Vec<Key>; 2],
        deeper_than: Option<Formula>,
    ) -> Option<AssemblyCheck> {
        let mut moving = vec![first];
        moving.extend(together);
        // the SDK refuses a part that is named twice
        let is_clear = !is_repeated(moving.iter().chain(&without));
        (is_clear && self.has_every_part()).then(|| {
            let obstacles = self.others(|name| moving.contains(name) || without.contains(name));
            AssemblyCheck::Play {
                moving,
                obstacles,
                pressed: Vec::new(),
                way,
                limit,
                deeper_than,
            }
        })
    }

    /// Tells every play and motion which of its parts a press fit of the design holds together. They
    /// stay together however little they overlap
    pub(super) fn hold_pressed_parts(&mut self, design: &Node, captured: &BTreeMap<Site, Key>) {
        let Some(list) = design.arg(1) else {
            return;
        };
        let Some(fits) = list.items() else {
            // any two parts could be pressed into each other
            self.lose_held(None, true, list.span);
            return;
        };
        for fit in fits {
            let pressed = match fit.pressed() {
                Pressed::Yes if !self.keeps_switches_of(fit) => Pressed::Maybe,
                own => own,
            };
            if pressed == Pressed::No || self.is_about_others(fit) {
                continue;
            }
            match self.fit_targets(fit, captured) {
                Some(pair) if pressed == Pressed::Yes => self.hold(&pair, fit.span),
                // each class of a choice would need checks of its own, except for slides
                pair => {
                    let is_followed = pair
                        .as_ref()
                        .is_some_and(|pair| self.follow_choice(fit, pair));
                    self.lose_held(pair.as_ref(), !is_followed, fit.span);
                }
            }
        }
    }

    fn hold(&mut self, pair: &[Key; 2], span: Span) {
        let mut is_lost = false;
        for requirement in &mut self.parts.requirements {
            let lost = match &mut requirement.check {
                Check::Motion(motion) => press(motion, pair).is_err(),
                check => insertion_depends_on_fit(check, Some(pair)),
            };
            if lost {
                requirement.check = Check::Outside;
                is_lost = true;
            }
        }
        for (row, slide) in self.take_slides(Some(pair)) {
            let check = slide.and_then(|motion| joined(motion, pair));
            is_lost |= check.is_none();
            self.parts.requirements[row].check = check.unwrap_or(Check::Outside);
        }
        if is_lost {
            self.loss(IntentKind::Requirements, span);
        }
    }

    /// Lets every slide of a pair follow the choice behind the class of its fit. A rebuild looks at the
    /// fit, so the slide only has to say that the choice matters. False if the model has no such fit
    fn follow_choice(&mut self, fit: &Node, pair: &[Key; 2]) -> bool {
        let Some(Kind::Choice(choice)) = fit.arg(2).map(|own| &own.kind) else {
            return false;
        };
        let has_fit = self.clearances.iter().any(|(_, own)| match own {
            Clearance::Fit(between, gap, _) => {
                is_same(between, pair)
                    && matches!(self.rules.get(gap), Some(Rule::FitGap(own)) if own == choice)
            }
            Clearance::Slide(..) => false,
        });
        let known = self.choices.get(choice).filter(|_| has_fit);
        let Some(labels) = known.map(|own| own.labels.clone()) else {
            return false;
        };
        for row in 0..self.clearances.len() {
            let least = match &self.clearances[row].1 {
                Clearance::Slide(parts, _, least) if is_same(parts, pair) => least.clone(),
                _ => continue,
            };
            let arms = labels.iter().map(|own| (own.clone(), least.clone()));
            let Some(table) = self.table(fit.span, choice, arms.collect()) else {
                return false;
            };
            if let Clearance::Slide(_, _, least) = &mut self.clearances[row].1 {
                *least = table;
            }
        }
        true
    }

    /// Gives up on every check that depends on whether these two parts go as one, also on slides unless
    /// they follow the choice. Without a pair it can be any two
    fn lose_held(&mut self, pair: Option<&[Key; 2]>, slides: bool, span: Span) {
        let mut is_lost = false;
        for requirement in &mut self.parts.requirements {
            let depends = match &requirement.check {
                Check::Motion(motion) => match pair {
                    Some(pair) => press(&mut motion.clone(), pair).unwrap_or(true),
                    None => can_hold(motion),
                },
                check => insertion_depends_on_fit(check, pair),
            };
            if depends {
                requirement.check = Check::Outside;
                is_lost = true;
            }
        }
        // the requirement of a slide says already that the answer comes from outside
        is_lost |= slides && !self.take_slides(pair).is_empty();
        if is_lost {
            self.loss(IntentKind::Requirements, span);
        }
    }

    /// Takes the slides of a pair out of what a printer or a mode still has to finish, or those of all
    /// pairs, with the rows of their requirements. A motion that no formula can hold is None
    fn take_slides(&mut self, pair: Option<&[Key; 2]>) -> Vec<(usize, Option<MotionCheck>)> {
        let mut found = Vec::new();
        self.clearances.retain(|(row, own)| {
            let Clearance::Slide(parts, travel, gap) = own else {
                return true;
            };
            let is_wanted = pair.is_none_or(|pair| is_same(parts, pair));
            if is_wanted {
                found.push((*row, sweep_of(parts, travel, gap)));
            }
            !is_wanted
        });
        found
    }

    /// Whether a fit names a part that the shared model does not have, which moves in none of its checks
    fn is_about_others(&self, fit: &Node) -> bool {
        let is_absent = |slot| {
            let part = fit.arg(slot).and_then(Node::any_part_raw_and_key);
            let mut places = self.parts.occurrences.iter();
            part.is_some_and(|(_, name)| places.all(|own| own.part != name))
        };
        matches!(fit.call(), "press" | "fit_of" | "clearance") && (is_absent(0) || is_absent(1))
    }

    fn fit_targets(&self, fit: &Node, captured: &BTreeMap<Site, Key>) -> Option<[Key; 2]> {
        if fit.call() == "thread_fit" {
            let step = fit.threaded_step()?;
            return Some([
                self.target(step.arg(6)?, captured)?,
                self.target(step.arg(0)?, captured)?,
            ]);
        }
        Some([
            self.target(fit.arg(0)?, captured)?,
            self.target(fit.arg(1)?, captured)?,
        ])
    }
}

fn insertion_depends_on_fit(check: &Check, pair: Option<&[Key; 2]>) -> bool {
    let Check::AssemblyOrder { base, steps } = check else {
        return false;
    };
    pair.is_none_or(|pair| {
        let inserted = |part: &Key| steps.iter().any(|step| &step.part == part);
        pair.iter().any(inserted) && pair.iter().all(|p| base.contains(p) || inserted(p))
    })
}

fn is_repeated<'a>(names: impl IntoIterator<Item = &'a Key>) -> bool {
    let mut known = BTreeSet::new();
    !names.into_iter().all(|name| known.insert(name))
}

fn is_same(a: &[Key; 2], b: &[Key; 2]) -> bool {
    let [first, second] = b;
    a == b || a.each_ref() == [second, first]
}

/// The motion of a slide of the second part, from its place over the whole way
fn sweep_of(parts: &[Key; 2], travel: &[Formula; 3], gap: &Formula) -> Option<MotionCheck> {
    let [fixed, moving] = parts.clone().map(MotionStock::Placed);
    let [x, y, z] = travel.clone();
    let length = (x.squared() + y.squared() + z.squared()).sqrt();
    let way = Travel::Along(PlannedDirection::Vector(travel.clone()));
    expand::fits(&length).then(|| MotionCheck::Sweep {
        drive: Drive::Slide,
        range: [Formula::mm(0.), length],
        tracks: vec![
            (fixed, Vec::new()),
            (moving, vec![(way, Formula::number(1.))]),
        ],
        touching: Vec::new(),
        test: MotionTest::KeepsClear(gap.clone()),
    })
}

fn joined(mut motion: MotionCheck, pair: &[Key; 2]) -> Option<Check> {
    press(&mut motion, pair)
        .ok()?
        .then(|| Check::Motion(Box::new(motion)))
}

/// Whether two parts of a check could be held together at all
fn can_hold(motion: &MotionCheck) -> bool {
    match motion {
        MotionCheck::Sweep { tracks, .. } => {
            let placed = |(stock, _): &&(MotionStock, _)| matches!(stock, MotionStock::Placed(_));
            tracks.iter().filter(placed).count() > 1
        }
        MotionCheck::StopsAt { obstacles, .. } => !obstacles.is_empty(),
        MotionCheck::GearGap { .. } => false,
        MotionCheck::Assembly(own) => match own.as_ref() {
            AssemblyCheck::Play { obstacles, .. } => !obstacles.is_empty(),
            AssemblyCheck::Procedure(_) => true,
            AssemblyCheck::Joined { motion, .. } => can_hold(motion),
            _ => false,
        },
    }
}

/// Holds two parts together in a check, and tells whether that changes anything
fn press(motion: &mut MotionCheck, pair: &[Key; 2]) -> Result<bool, &'static str> {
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
            pair.iter().all(is_there) && !touching.iter().any(|(own, _)| is_same(own, pair))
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
            deeper_than,
        } => {
            let Some(own) = crossing(moving, obstacles) else {
                return Ok(false);
            };
            AssemblyCheck::Play {
                moving: moving.clone(),
                obstacles: obstacles.clone(),
                pressed: vec![own],
                way: way.clone(),
                limit: PlayLimit::AtMost(limit.clone()),
                deeper_than: deeper_than.clone(),
            }
        }
        MotionCheck::Assembly(own) => {
            if let AssemblyCheck::Procedure(order) = own.as_mut() {
                return order.press(pair);
            }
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
                _ => return Ok(false),
            };
            let new = new.filter(|_| !pressed.iter().any(|own| is_same(own, pair)));
            let is_new = new.is_some();
            pressed.extend(new);
            return Ok(is_new);
        }
        MotionCheck::Sweep { .. } | MotionCheck::GearGap { .. } => return Ok(false),
    };
    *motion = MotionCheck::Assembly(Box::new(new));
    Ok(true)
}
