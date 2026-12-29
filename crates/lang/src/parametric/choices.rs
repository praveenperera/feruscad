//! Choice tables and calibrated requirements.
use super::{
    BTreeMap, BTreeSet, Check, Error, Expr, Formula, Key, Kind, Lower, Node, PlannedDirection,
    Span, Value, axis_step, key, printer::Rule,
};
use crate::syntax::{Arm, ExprKind, Pattern, PatternKind};

pub(super) struct Choice {
    pub span: Span,
    pub labels: Vec<String>,
    pub selected: String,
    pub fit: bool,
}

// Selection must keep inputs used only by inactive arms as well.
pub(super) fn dependencies(rules: &BTreeMap<Key, Rule>, name: &Key, f: &Formula) -> BTreeSet<Key> {
    match rules.get(name) {
        Some(Rule::Lookup(_, arms)) => arms.iter().flat_map(|(_, f)| f.parameters()).collect(),
        _ => f.parameters(),
    }
}

fn accepts(pattern: &Pattern, label: &str) -> bool {
    match &pattern.kind {
        PatternKind::Any | PatternKind::Name(_) => true,
        PatternKind::Case { case, parts, .. } => parts.is_empty() && case.text.as_ref() == label,
        PatternKind::Either(options) => options.iter().any(|p| accepts(p, label)),
        _ => false,
    }
}

impl Lower<'_> {
    // Direct let bindings should expose their authored names as table keys.
    // Only rename a fresh result, never an alias that may already have readers.
    pub(super) fn named_lookup(
        &mut self,
        expr: &Expr,
        name: &crate::syntax::Name,
        value: &Node,
    ) -> Option<Value> {
        let e = super::bare(expr);
        if !matches!(e.kind, ExprKind::Match { .. }) || e.span != value.span || name.is_nothing() {
            return None;
        }
        let f = value.scalar()?;
        let feruscad_files::parametric::FormulaExpr::Parameter(old) = f.view() else {
            return None;
        };
        let new = name.text.parse::<Key>().ok()?;
        if self.parameter_names.contains(&new) {
            return None;
        }
        let (_, k, _) = self.formulas.iter_mut().rev().find(|(_, k, _)| k == old)?;
        let rule = self.rules.remove(old)?;
        *k = new.clone();
        self.rules.insert(new.clone(), rule);
        self.parameter_names.insert(new.clone());
        Some(self.node(e.span, Kind::Scalar(Formula::of(&new))))
    }

    pub(super) fn lookup(&mut self, value: &Expr, arms: &[Arm], span: Span) -> Option<Value> {
        let input = self.expr(value);
        if let Kind::Text(s) = &input.kind {
            for arm in arms {
                match &arm.pattern.kind {
                    PatternKind::Text(label) if label != s => continue,
                    PatternKind::Any | PatternKind::Text(_) => return Some(self.expr(&arm.value)),
                    _ => return None,
                }
            }
            return None;
        }
        let Kind::Choice(choice) = &input.kind else {
            return None;
        };
        let labels = self.choices.get(choice)?.labels.clone();
        let rows: Vec<_> = arms.iter().map(|arm| self.expr(&arm.value)).collect();
        let values = labels
            .iter()
            .map(|label| {
                let index = arms.iter().position(|arm| accepts(&arm.pattern, label))?;
                Some(rows[index].clone())
            })
            .collect::<Option<Vec<_>>>()?;
        self.columns(span, choice, &labels, &values)
    }

    fn columns(
        &mut self,
        span: Span,
        choice: &Key,
        labels: &[String],
        values: &[Value],
    ) -> Option<Value> {
        if !self.expansion.visit() {
            return None;
        }
        let kind = match &values.first()?.kind {
            Kind::Items(items) => {
                let mut result = vec![];
                if !values
                    .iter()
                    .all(|v| v.items().is_some_and(|a| a.len() == items.len()))
                {
                    return None;
                }
                for i in 0..items.len() {
                    let column = values
                        .iter()
                        .map(|v| v.items().unwrap()[i].clone())
                        .collect::<Vec<_>>();
                    result.push(self.columns(span, choice, labels, &column)?);
                }
                Kind::Items(result)
            }
            Kind::Record(fields) => {
                let mut result = BTreeMap::new();
                for field in fields.keys() {
                    let column = values
                        .iter()
                        .map(|v| {
                            let Kind::Record(row) = &v.kind else {
                                return None;
                            };
                            row.get(field).cloned()
                        })
                        .collect::<Option<Vec<_>>>()?;
                    result.insert(field.clone(), self.columns(span, choice, labels, &column)?);
                }
                Kind::Record(result)
            }
            _ => {
                let arms = labels
                    .iter()
                    .zip(values)
                    .map(|(label, v)| Some((label.clone(), v.scalar()?)))
                    .collect::<Option<Vec<_>>>()?;
                Kind::Scalar(self.table(span, choice, arms)?)
            }
        };
        Some(self.node(span, kind))
    }

    fn table(&mut self, span: Span, choice: &Key, arms: Vec<(String, Formula)>) -> Option<Formula> {
        let selected = &self.choices.get(choice)?.selected;
        let active = arms.iter().find(|(label, _)| label == selected)?.1.clone();
        let name = self.derived(span, "lookup", Rule::Lookup(choice.clone(), arms), active);
        Some(Formula::of(&name))
    }

    pub(super) fn derived(
        &mut self,
        span: Span,
        prefix: &str,
        rule: Rule,
        equation: Formula,
    ) -> Key {
        let mut n = self.rules.len();
        loop {
            let k = key(&format!("{prefix}_{n}"));
            if self.parameter_names.insert(k.clone()) {
                self.formulas.push((span, k.clone(), equation));
                self.rules.insert(k.clone(), rule);
                return k;
            }
            n += 1;
        }
    }

    pub(super) fn fit_requirement(&mut self, item: &Node, between: [Key; 2]) -> Option<()> {
        let fit = item.arg(2)?;
        let mut pulled = item.arg(3)?.coords::<3>()?;
        // The SDK measures interference in place, without pulling apart.
        if let Kind::Choice(choice) = &fit.kind {
            let labels = self.choices.get(choice)?.labels.clone();
            for f in &mut pulled {
                if !super::sketch::is_zero(f) {
                    let arms = labels
                        .iter()
                        .map(|label| {
                            (
                                label.clone(),
                                if label == "Press" {
                                    Formula::mm(0.)
                                } else {
                                    f.clone()
                                },
                            )
                        })
                        .collect();
                    *f = self.table(item.span, choice, arms)?;
                }
            }
        }
        let gap = self.gap_key(fit)?;
        let pulled = (fit.call() != "Press").then_some(pulled);
        self.defer(item, Clearance::Fit(between, gap, pulled));
        Some(())
    }

    pub(super) fn defer(&mut self, item: &Node, mode: Clearance) {
        self.clearances.push((self.parts.requirements.len(), mode));
        self.require(self.source.slice(item.span).into(), Check::Outside);
    }

    // The IR registers the mode on the final, solved Parameters.
    pub(super) fn finish_clearances(&mut self) -> Result<(), Error> {
        for (index, mode) in self.clearances.drain(..) {
            let req = &mut self.parts.requirements[index];
            let name = req.name.clone();
            let p = &mut self.parts.parameters;
            let built = match mode {
                Clearance::Fit(parts, gap, pulled) => p.fit_of(name, parts, gap, pulled),
                Clearance::Slide(parts, travel, gap) => p.keeps_clear(name, parts, travel, gap),
            }
            .map_err(|err| Error::Model(err, vec![]))?;
            req.check = built.check;
        }
        Ok(())
    }
}

pub(super) enum Clearance {
    Fit([Key; 2], Key, Option<[Formula; 3]>),
    Slide([Key; 2], [Formula; 3], Formula),
}

impl Node {
    // Only two placed parts and one straight move from the assembled position.
    pub(super) fn slide(&self) -> Option<([&Node; 2], [Formula; 3])> {
        let mut motion = self.arg(0)?;
        let mut fixed = None;
        let mut moving = None;
        for _ in 0..2 {
            if !matches!(motion.call(), "with_fixed" | "with_part" | "with_moving") {
                return None;
            }
            let part = motion.arg(1)?;
            match motion.arg(2).map_or(Some(&[][..]), Node::items)? {
                [] => fixed = Some(part),
                [step] if step.call() == "pushed_slide" => moving = Some((part, step)),
                _ => return None,
            }
            motion = motion.arg(0)?;
        }
        if motion.call() != "motion" {
            return None;
        }
        let (part, step) = moving?;
        let direction = step.arg(0)?.direction()?;
        let from = motion.arg(0)?.length()?;
        let to = motion.arg(1)?.length()?;
        let mut travel = if super::sketch::is_zero(&from) {
            to
        } else if super::sketch::is_zero(&to) {
            from
        } else {
            return None;
        };
        if let Some(ratio) = step.arg(1) {
            travel = travel * ratio.scalar()?;
        }
        let displacement = match direction {
            PlannedDirection::Cardinal(axis) => axis_step(axis, travel),
            PlannedDirection::Vector(v) => {
                let [x, y, z] = v.clone();
                let length = (x.squared() + y.squared() + z.squared())
                    .sqrt()
                    .positive_length();
                v.map(|component| component / length.clone() * travel.clone())
            }
        };
        displacement
            .iter()
            .all(super::expand::fits)
            .then_some(([fixed?, part], displacement))
    }
}
