//! Seams that split a part, the joints that hold its pieces, and piece counts
use super::{
    Block, Expr, ExprKind, Formula, Key, Kind, Lower, Node, PlannedDirection, Resolved, Span,
    Value, bare,
    expand::{Named, Trail},
    key,
    numbers::formula,
    printer::Rule,
    provenance::Switches,
};
use crate::syntax::{For, Target};
use feruscad::{Dovetails, Length, Pins};
use feruscad_files::parametric::{
    FitClass, FormulaExpr, FormulaOp, Parameters, Picked, PlannedJoint, PlannedPart, PlannedSeam,
    PlannedSeams, PlannedSplit, SeamJoint, SeamSpan,
};

/// Slots that a split part has before the ones it shares with other parts
const SPLIT_SHIFT: usize = 2;
const MOST_REACH: usize = 10;

pub(super) fn arg(value: Value) -> Option<Resolved> {
    Some(Resolved {
        written: value.span,
        value,
    })
}

impl Node {
    pub(super) fn is_joint(&self) -> bool {
        matches!(self.call(), "Pins" | "Dovetails") || self.call() == "Flat" && !self.extra(0)
    }

    fn joint(&self) -> Option<PlannedJoint> {
        let gap = |i, usual| {
            let Some(gap) = self.arg(i) else {
                return Some(usual);
            };
            Some(match gap.call() {
                "Press" => FitClass::Press,
                "Snug" => FitClass::Snug,
                "Sliding" => FitClass::Sliding,
                "Loose" => FitClass::Loose,
                _ => return None,
            })
        };
        let size = |i, usual: Length| match self.arg(i) {
            Some(size) => size.length(),
            None => Some(Formula::mm(usual.in_mm())),
        };
        let count = |i, usual: usize| match self.arg(i) {
            Some(count) => count.scalar(),
            None => Some(Formula::number(usual as f64)),
        };
        let is_on = |i| match self.arg(i) {
            Some(own) => own.truth(),
            None => Some(false),
        };
        Some(match self.call() {
            "Flat" if !self.extra(0) => SeamJoint::Flat,
            "Pins" if !self.extra(7) => {
                let usual = Pins::default();
                SeamJoint::Pins {
                    diameter: size(0, usual.diameter)?,
                    depth: size(1, usual.depth)?,
                    count: count(2, usual.count)?,
                    wall: size(3, usual.wall)?,
                    gap: gap(4, FitClass::Snug)?,
                    upright_holes: is_on(5)?,
                    fixed: is_on(6)?,
                }
            }
            "Dovetails" if !self.extra(6) => {
                let usual = Dovetails::along(feruscad::Direction::Z);
                SeamJoint::Dovetails {
                    slide: self.arg(0)?.direction()?,
                    width: size(1, usual.width)?,
                    depth: size(2, usual.depth)?,
                    count: count(3, usual.count)?,
                    wall: size(4, usual.wall)?,
                    gap: gap(5, FitClass::Snug)?,
                }
            }
            _ => return None,
        })
    }

    fn picked<T>(&self, read: impl Fn(Option<&Node>) -> Option<T>) -> Option<Picked<T>> {
        let Kind::Call("chosen", args) = &self.kind else {
            return Some(Picked::always(read(Some(self))?));
        };
        let options = 1..args.len();
        let options = options.map(|i| read(self.arg(i))).collect::<Option<_>>()?;
        Picked::new(self.arg(0)?.scalar()?, options).ok()
    }

    fn planned_seams(&self) -> Option<PlannedSeams> {
        let joint = |node: &Node| node.picked(|own| own?.joint());
        let even = |span| {
            Some(PlannedSeams::Even {
                pieces: self.arg(0)?.arg(3)?.scalar()?,
                seam: Box::new(PlannedSeam {
                    plane: self.arg(1)?.plane()?,
                    joint: joint(self.arg(2)?)?,
                }),
                span: Box::new(span),
            })
        };
        match self.call() {
            "seams_turned" => {
                let PlannedDirection::Cardinal(axis) = self.arg(5)?.direction()? else {
                    return None;
                };
                even(SeamSpan::Turned {
                    axis,
                    angles: [self.arg(3)?.scalar()?, self.arg(4)?.scalar()?],
                })
            }
            "seams_shifted" => even(SeamSpan::Shifted([
                self.arg(3)?.coords()?,
                self.arg(4)?.coords()?,
            ])),
            _ => {
                let all = self.items()?.iter();
                let all = all.map(|seam| {
                    if seam.call() != "seam" {
                        return None;
                    }
                    Some(PlannedSeam {
                        plane: seam.arg(0)?.plane()?,
                        joint: joint(seam.arg(1)?)?,
                    })
                });
                Some(PlannedSeams::Listed(all.collect::<Option<_>>()?))
            }
        }
    }

    /// A part that seams cut into pieces
    pub(super) fn split_part(&self, name: &Key) -> Option<PlannedPart> {
        let mut split = PlannedSplit::new(self.arg(2)?.planned_seams()?).ok()?;
        if let Some(reach) = self.chosen_reach() {
            split.most_reach = Some(reach.picked(|own| match own {
                Some(reach) => Some(Some(reach.length()?)),
                None => Some(None),
            })?);
        }
        Some(self.arg(1)?.part_body(name)?.with_split(split))
    }

    fn chosen_reach(&self) -> Option<&Node> {
        self.arg(MOST_REACH + SPLIT_SHIFT)
            .filter(|reach| reach.call() == "chosen")
    }

    pub(super) fn has_split_filament(&self) -> bool {
        const FILAMENT: usize = 17;
        self.call() == "split_part" && self.arg(FILAMENT + SPLIT_SHIFT).is_some()
    }

    /// The call of an ordinary part with the same settings, except those that the split has
    pub(super) fn split_settings(&self) -> Option<Node> {
        let Kind::Call("split_part", args) = &self.kind else {
            return None;
        };
        let mut plain = args[..SPLIT_SHIFT].to_vec();
        plain.extend(args[2 * SPLIT_SHIFT..].iter().cloned());
        if self.chosen_reach().is_some() {
            plain[MOST_REACH] = None;
        }
        // turns for single pieces have no field, and this slot makes the settings report them
        const BED: usize = 3;
        if let Some(prints) = &args[BED] {
            plain[BED] = Some(prints.clone());
        }
        Some(self.with_kind(Kind::Call("part", plain)))
    }

    fn mentions(&self, own: &[Key; 2]) -> bool {
        let has = |f: &Formula| own.iter().any(|key| f.parameters().contains(key));
        match &self.kind {
            Kind::Scalar(f) | Kind::Integer(f, _) => has(f),
            Kind::Direction(PlannedDirection::Vector(v)) => v.iter().any(has),
            Kind::Items(items) => items.iter().any(|item| item.mentions(own)),
            Kind::Call(_, args) => args.iter().flatten().any(|arg| arg.value.mentions(own)),
            _ => false,
        }
    }
}

/// A round number and the number of rounds, as parameters that never leave this module
struct Rounds([Key; 2]);

impl Rounds {
    fn is_free(&self, expr: &FormulaExpr) -> bool {
        let used = formula(expr).parameters();
        !self.0.iter().any(|key| used.contains(key))
    }

    /// The factor of an expression that is a multiple of the round number
    fn multiple(&self, expr: &FormulaExpr) -> Option<Formula> {
        match expr {
            FormulaExpr::Parameter(k) if *k == self.0[0] => Some(Formula::number(1.)),
            FormulaExpr::Negative(x) => Some(-self.multiple(x)?),
            FormulaExpr::Both(a, FormulaOp::Times, b) if self.is_free(a) => {
                Some(formula(a) * self.multiple(b)?)
            }
            FormulaExpr::Both(a, FormulaOp::Times, b) if self.is_free(b) => {
                Some(self.multiple(a)? * formula(b))
            }
            _ => None,
        }
    }

    /// The start and the slope over the share of the rounds, if it is a straight line
    fn line(&self, expr: &FormulaExpr) -> Option<[Option<Formula>; 2]> {
        use FormulaOp::{Minus, Over, Plus, Times};
        if self.is_free(expr) {
            return Some([Some(formula(expr)), None]);
        }
        let join = |a: Option<Formula>, b: Option<Formula>| match (a, b) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        Some(match expr {
            FormulaExpr::Both(a, Over, b) if matches!(b.as_ref(), FormulaExpr::Parameter(k) if *k == self.0[1]) => {
                [None, Some(self.multiple(a)?)]
            }
            FormulaExpr::Both(a, Over, b) if self.is_free(b) => {
                self.line(a)?.map(|part| Some(part? / formula(b)))
            }
            FormulaExpr::Both(a, Times, b) if self.is_free(b) => {
                self.line(a)?.map(|part| Some(part? * formula(b)))
            }
            FormulaExpr::Both(a, Times, b) if self.is_free(a) => {
                self.line(b)?.map(|part| Some(formula(a) * part?))
            }
            FormulaExpr::Both(a, Plus, b) => {
                let ([a0, a1], [b0, b1]) = (self.line(a)?, self.line(b)?);
                [join(a0, b0), join(a1, b1)]
            }
            FormulaExpr::Both(a, Minus, b) => {
                let ([a0, a1], b) = (self.line(a)?, self.line(b)?);
                let [b0, b1] = b.map(|part| Some(-part?));
                [join(a0, b0), join(a1, b1)]
            }
            FormulaExpr::Negative(x) => self.line(x)?.map(|part| Some(-part?)),
            _ => return None,
        })
    }

    fn ends(&self, own: &Formula) -> Option<[Formula; 2]> {
        Some(match self.line(own.view())? {
            [Some(start), None] => [start.clone(), start],
            [Some(start), Some(slope)] => [start.clone(), start + slope],
            [None, Some(slope)] => [slope.clone() * 0., slope],
            [None, None] => return None,
        })
    }
}

impl Lower<'_> {
    /// Joints that a selection chooses between, which columns of numbers cannot hold
    pub(super) fn alternatives(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        values: &[Value],
    ) -> Option<Value> {
        if !values.iter().all(|value| value.joint().is_some()) {
            return None;
        }
        let options = values.iter().cloned().map(arg).collect();
        let made = self.chosen(span, choice, labels, options);
        let mut switches: Switches = values
            .iter()
            .flat_map(|value| value.chosen_by.iter().cloned())
            .collect();
        switches.remove(choice);
        Some(made.with_switches(&switches))
    }

    fn chosen(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        options: Vec<Option<Resolved>>,
    ) -> Value {
        let arms = labels.iter().enumerate();
        let arms = arms
            .map(|(i, label)| (label.clone(), Formula::number(i as f64)))
            .collect();
        let index = self.derived(span, "option", Rule::Lookup(choice.clone(), arms));
        let index = self.node(span, Kind::Scalar(Formula::of(&index)));
        let mut args = vec![arg(index)];
        args.extend(options);
        self.node(span, Kind::Call("chosen", args))
    }

    /// `if switch { None } else { Some(value) }`, where both sides stay in the model
    pub(super) fn optional_arms(
        &mut self,
        choice: &Key,
        on: bool,
        [then, otherwise]: [Option<&Block>; 2],
        span: Span,
    ) -> Option<Value> {
        let content = |block: &Block| -> Option<Option<Expr>> {
            if !block.statements.is_empty() {
                return None;
            }
            match &bare(block.result.as_deref()?).kind {
                ExprKind::Name(name)
                    if name.text.as_ref() == "None"
                        && self.syntax.declaration(name.span).is_none() =>
                {
                    Some(None)
                }
                ExprKind::Call { name, arguments }
                    if name.text.as_ref() == "Some" && arguments.len() == 1 =>
                {
                    Some(Some(arguments[0].value.clone()))
                }
                _ => None,
            }
        };
        let sides = [content(then?)?, content(otherwise?)?];
        let labels = [on, !on].map(|label| label.to_string());
        let before = self.checkpoint();
        let mut options = vec![];
        for (label, side) in labels.iter().zip(sides) {
            let Some(side) = side else {
                options.push(None);
                continue;
            };
            let value = self.in_arm(choice, vec![label.clone()], |s| s.expr(&side));
            if value.scalar().is_none() {
                self.roll_back(before);
                return None;
            }
            options.push(arg(value));
        }
        Some(self.chosen(span, choice, &labels, options))
    }

    /// How many pieces fit on the bed, as a formula over the bed and the joint
    pub(super) fn pieces_for(&mut self, node: &Node) -> Option<Value> {
        let length = node.arg(1)?.length()?;
        let joint = node.arg(2)?;
        let zero = || Formula::mm(0.);
        let reach = |own: &Node| Some(own.joint()?.reach().cloned().unwrap_or_else(zero));
        let reach = if let Kind::Call("chosen", options) = &joint.kind {
            let index = joint.arg(0)?.scalar()?;
            let FormulaExpr::Parameter(index) = index.view() else {
                return None;
            };
            let Some(Rule::Lookup(choice, arms)) = self.rules.get(index).cloned() else {
                return None;
            };
            let options = options[1..].iter().zip(arms);
            let arms = options
                .map(|(option, (label, _))| Some((label, reach(&option.as_ref()?.value)?)))
                .collect::<Option<_>>()?;
            Formula::of(&self.derived(node.span, "reach", Rule::Lookup(choice, arms)))
        } else {
            reach(joint)?
        };
        let room = Formula::of(&self.derived(node.span, "bed_room", Rule::BedRoom));
        let count = self.node(
            node.span,
            Kind::Scalar(Parameters::pieces(length, room, reach)),
        );
        let args = [node.argument(0), node.argument(1), node.argument(2)];
        let mut args: Vec<_> = args.into_iter().map(Option::<&Resolved>::cloned).collect();
        args.push(arg(count));
        Some(self.node(node.span, Kind::Call("pieces_for", args)))
    }

    /// Seams that a loop spreads evenly over a number of pieces that is only known on a rebuild
    pub(super) fn even_seams(
        &mut self,
        step: &For,
        span: Span,
        [from, pieces]: [&Value; 2],
        to: &Expr,
        trail: &Trail,
    ) -> Option<Value> {
        let (Target::Name(index), ExprKind::Name(count)) = (&step.target, &bare(to).kind) else {
            return None;
        };
        if from.integer() != Some(1) || step.guard.is_some() || step.state.is_some() {
            return None;
        }
        let count = self.syntax.declaration(count.span)?;
        let rounds = Rounds(["seam_round", "seam_rounds"].map(|name| {
            let mut own = key(name);
            while self.parameter_names.contains(&own) {
                own = key(&format!("{own}_"));
            }
            own
        }));
        let [at, all] = [(index.span, 0), (count, 1)].map(|(span, i)| {
            let value = self.node(span, Kind::Scalar(Formula::of(&rounds.0[i])));
            Named::new(value, trail)
        });
        // the steps of the pattern round leave no trace in the model
        let before = self.checkpoint();
        let calls = self.calls.clone();
        // one piece has no seam, so the body may not run at all
        let seam = self.supposing(|s| {
            s.with_local(count, all, |s| {
                s.with_local(index.span, at, |s| s.scoped(&step.body))
            })
        });
        let mut own = self.formulas[before.formulas()..].iter();
        let is_left_over = own.any(|(_, _, f)| !rounds.is_free(f.view()));
        let Some(seam) = seam.filter(|seam| seam.call() == "seam" && !is_left_over) else {
            self.roll_back(before);
            return None;
        };
        self.calls = calls;
        let (plane, joint) = (seam.argument(0)?, seam.argument(1)?);
        let pieces = arg(pieces.clone());
        let by = plane.value.arg(1);
        let turn = by.filter(|by| plane.value.call() == "moved" && by.call() == "turn");
        let args = if let Some(turn) = turn {
            let base = plane.value.argument(0)?;
            let around = turn.argument(1)?;
            around.value.direction()?;
            let ends = rounds.ends(&turn.arg(0)?.scalar()?)?;
            let [low, high] = ends.map(|end| arg(self.node(span, Kind::Scalar(end))));
            vec![
                pieces,
                Some(base.clone()),
                Some(joint.clone()),
                low,
                high,
                Some(around.clone()),
            ]
        } else {
            let (origin, normal, x) = super::sketch::plane_parts(plane.value.plane()?);
            let ends: Vec<_> = origin
                .iter()
                .map(|f| rounds.ends(f))
                .collect::<Option<_>>()?;
            let mut point = |of: &dyn Fn(&[Formula; 2]) -> Formula| {
                let items = ends
                    .iter()
                    .map(|end| self.node(span, Kind::Scalar(of(end))))
                    .collect();
                self.node(span, Kind::Items(items))
            };
            let still = point(&|_| Formula::mm(0.));
            let (low, high) = (point(&|end| end[0].clone()), point(&|end| end[1].clone()));
            let normal = self.node(span, Kind::Direction(normal));
            let mut base = self.node(span, Kind::Call("plane", vec![arg(still), arg(normal)]));
            if let Some(x) = x {
                let x = self.node(span, Kind::Direction(x));
                base = self.node(span, Kind::Call("with_x", vec![arg(base), arg(x)]));
            }
            vec![pieces, arg(base), Some(joint.clone()), arg(low), arg(high)]
        };
        let name = if turn.is_some() {
            "seams_turned"
        } else {
            "seams_shifted"
        };
        let made = self.node(span, Kind::Call(name, args));
        (!made.mentions(&rounds.0)).then_some(made)
    }

    /// The longest piece for the bed of the current printer, in mm
    pub(super) fn bed_room(&self) -> f64 {
        // half a gap to the next part on each side, as `Printer::pieces_for` keeps
        const SPACING: f64 = 5.;
        let (bed, margin) = (self.printer.bed(), self.printer.bed_margin());
        let across = |size: Length, low: Length, high: Length| {
            (size.in_mm() / 2. - high.in_mm()) - (size.in_mm() / -2. + low.in_mm())
        };
        let width = across(bed.width, margin.left(), margin.right());
        let depth = across(bed.depth, margin.front(), margin.back());
        width.min(depth) - 2. * SPACING
    }
}
