//! Choice tables and calibrated requirements.
use super::{
    BTreeMap, BTreeSet, Binary, Bounds, Check, Error, Expr, Formula, IntentKind, Key, Kind, Lower,
    Node, Outcome, Owner, PlannedDirection, Scope, Site, Span, Value, axis_step, expand::Trail,
    key, printer::Rule, provenance::Switches,
};
use crate::syntax::{Arm, Block, ExprKind, Pattern, PatternKind};
use feruscad_units::{Dimension, Quantity};

pub(super) struct Choice {
    pub span: Span,
    pub labels: Vec<String>,
    pub selected: String,
    pub fit: bool,
    pub pinned: bool,
}

impl Choice {
    pub(super) fn domain(&self) -> Vec<String> {
        if self.pinned {
            vec![self.selected.clone()]
        } else {
            self.labels.clone()
        }
    }
}

pub(super) struct Checkpoint {
    notes: usize,
    formulas: usize,
    rules: BTreeMap<Key, Rule>,
    parameter_names: BTreeSet<Key>,
    calls: BTreeMap<Site, (&'static str, Owner)>,
    pinned: Vec<bool>,
    rounds: usize,
    guards: usize,
    springs: BTreeMap<Site, Value>,
    trail: Trail,
}

impl Checkpoint {
    pub(super) fn formulas(&self) -> usize {
        self.formulas
    }
}

// Selection must keep inputs used only by inactive arms as well.
pub(super) fn dependencies(rules: &BTreeMap<Key, Rule>, name: &Key, f: &Formula) -> BTreeSet<Key> {
    match rules.get(name) {
        Some(Rule::Lookup(_, arms)) => arms.iter().flat_map(|(_, f)| f.parameters()).collect(),
        Some(Rule::Drawn(rule)) => rule.needs(),
        _ => f.parameters(),
    }
}

pub(super) fn accepts(pattern: &Pattern, label: &str) -> bool {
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
        if !matches!(e.kind, ExprKind::Match { .. } | ExprKind::If { .. })
            || e.span != value.span
            || name.is_nothing()
        {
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
        let table = Formula::of(&new);
        let kind = match &value.kind {
            Kind::Integer(_, bounds) => Kind::Integer(table, bounds.clone()),
            _ => Kind::Scalar(table),
        };
        Some(self.node(e.span, kind).with_switches(&value.chosen_by))
    }

    pub(super) fn lookup(&mut self, value: &Expr, arms: &[Arm], span: Span) -> Option<Value> {
        let input = self.expr(value);
        if let Some(arm) = super::fallible::known_arm(&input, arms) {
            let value = self.expr(arm);
            return Some(self.decided(value, &input.chosen_by));
        }
        if let Kind::Text(s) = &input.kind {
            for arm in arms {
                match &arm.pattern.kind {
                    PatternKind::Text(label) if label != s => continue,
                    PatternKind::Any | PatternKind::Text(_) => {
                        let value = self.while_chosen_by(&input.chosen_by, |s| s.expr(&arm.value));
                        return Some(self.decided(value, &input.chosen_by));
                    }
                    _ => return None,
                }
            }
            return None;
        }
        let Kind::Choice(choice) = &input.kind else {
            return None;
        };
        let labels = self.choices.get(choice)?.labels.clone();
        let guards = self.guards.len();
        let rows: Vec<_> = arms
            .iter()
            .map(|arm| {
                let selected = labels.iter().filter(|label| accepts(&arm.pattern, label));
                let selected = selected.cloned().collect();
                self.in_arm(choice, selected, |s| s.expr(&arm.value))
            })
            .collect();
        // a requirement of one arm cannot be asked of the others
        if self.guards.len() > guards {
            self.guards.truncate(guards);
            return None;
        }
        let values = labels
            .iter()
            .map(|label| {
                let index = arms.iter().position(|arm| accepts(&arm.pattern, label))?;
                Some(rows[index].clone())
            })
            .collect::<Option<Vec<_>>>()?;
        let table = self
            .alternatives(span, choice, &labels, &values)
            .or_else(|| self.columns(span, choice, &labels, &values))?;
        Some(self.decided(table, &input.chosen_by))
    }

    /// Lower an arm, whose equations have to stay solvable while another label is selected
    pub(super) fn in_arm<T>(
        &mut self,
        choice: &Key,
        labels: Vec<String>,
        lower: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.expansion.arms.push((choice.clone(), labels));
        let value = lower(self);
        self.expansion.arms.pop();
        value
    }

    pub(super) fn branch(
        &mut self,
        condition: &Expr,
        then: &Block,
        otherwise: Option<&Block>,
        span: Span,
    ) -> Option<Value> {
        let test = self.expr(condition);
        let value = self.while_chosen_by(&test.chosen_by, |s| match &test.kind {
            Kind::Truth(true) => s.scoped_branch(then, condition.span),
            Kind::Truth(false) => s.scoped_branch(otherwise?, condition.span),
            Kind::Switch(choice, on) => {
                s.switched(choice, *on, condition.span, [Some(then), otherwise], span)
            }
            Kind::Test(holds) => s.either(holds, then, otherwise?, condition.span),
            _ => None,
        })?;
        Some(self.decided(value, &test.chosen_by))
    }

    /// A comparison of sizes that an input drives, unless its result is known for all of them
    pub(super) fn driven_comparison(&mut self, a: &Node, op: Binary, b: &Node) -> Option<Kind> {
        let (a, b) = (a.scalar()?, b.scalar()?);
        // whether the first is at least the second, and whether the result is the opposite of that
        let (more, less, is_opposite) = match op {
            Binary::AtLeast => (a, b, false),
            Binary::Less => (a, b, true),
            Binary::AtMost => (b, a, false),
            Binary::More => (b, a, true),
            _ => return None,
        };
        let above = more - less;
        let unit = Formula::value(Quantity::new(1., self.dimension(&above)?));
        let one = || Formula::number(1.);
        let holds = ((above / unit).floor() + one())
            .max(Formula::number(0.))
            .min(one());
        let holds = if is_opposite { one() - holds } else { holds };
        let always = match self.whole_range(&holds) {
            Some([1, _]) => true,
            Some([_, 0]) => false,
            _ => return Some(Kind::Test(holds)),
        };
        self.lose_fixed(&holds);
        Some(Kind::Truth(always))
    }

    /// The value of the branch that a driven comparison takes. Both are worked out for every size,
    /// so none of them may stop where the other one is taken
    fn either(
        &mut self,
        holds: &Formula,
        then: &Block,
        otherwise: &Block,
        condition: Span,
    ) -> Option<Value> {
        let guards = self.guards.len();
        let then = self.scoped_branch(then, condition)?;
        let otherwise = self.scoped_branch(otherwise, condition)?;
        if self.guards.len() > guards {
            self.guards.truncate(guards);
            return None;
        }
        self.mixed(holds, &then, &otherwise)
    }

    fn mixed(&mut self, holds: &Formula, a: &Value, b: &Value) -> Option<Value> {
        if !self.expansion.visit() {
            return None;
        }
        let kind = match (&a.kind, &b.kind) {
            (Kind::Items(a), Kind::Items(b)) if a.len() == b.len() => Kind::Items(
                a.iter()
                    .zip(b)
                    .map(|(a, b)| self.mixed(holds, a, b))
                    .collect::<Option<_>>()?,
            ),
            (Kind::Record(a), Kind::Record(b)) => Kind::Record(
                a.iter()
                    .map(|(name, a)| Some((name.clone(), self.mixed(holds, a, b.get(name)?)?)))
                    .collect::<Option<_>>()?,
            ),
            _ => {
                let (one, other) = (a.scalar()?, b.scalar()?);
                let value = if one == other {
                    one
                } else {
                    if !self.is_total(&one, holds) || !self.is_total(&other, holds) {
                        return None;
                    }
                    one * holds.clone() + other * (Formula::number(1.) - holds.clone())
                };
                match (a.bounds(), b.bounds()) {
                    (Some(a), Some(b)) => {
                        let ([low, high], [least, most]) = (a.hull(), b.hull());
                        Kind::Integer(value, Bounds::new([low.min(least), high.max(most)]))
                    }
                    _ => Kind::Scalar(value),
                }
            }
        };
        let mut switches = a.chosen_by.clone();
        switches.extend(b.chosen_by.iter().cloned());
        Some(self.node(a.span, kind).with_switches(&switches))
    }

    /// Whether a formula has a value for every size at which the condition has one
    fn is_total(&self, formula: &Formula, condition: &Formula) -> bool {
        let mut asked = vec![];
        condition.with_operands(&mut |operand| {
            asked.push(operand.clone());
            operand
        });
        let mut is_total = true;
        formula.with_operands(&mut |operand| {
            is_total = is_total && (asked.contains(&operand) || self.is_never_zero(&operand));
            operand
        });
        is_total
    }

    fn is_never_zero(&self, formula: &Formula) -> bool {
        self.dimension(formula)
            .map(|dimension| Formula::value(Quantity::new(1., dimension)))
            .and_then(|unit| self.whole_range(&(formula.clone() / unit).floor()))
            .is_some_and(|[low, high]| low > 0 || high < 0)
    }

    /// Lower a branch, whose requirements hold only while these switches keep their selection
    pub(super) fn while_chosen_by<T>(
        &mut self,
        switches: &Switches,
        lower: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let guards = self.guards.len();
        let value = lower(self);
        for guard in &mut self.guards[guards..] {
            guard.chosen_by.extend(switches.iter().cloned());
        }
        value
    }

    fn switched(
        &mut self,
        choice: &Key,
        on: bool,
        condition: Span,
        [then, otherwise]: [Option<&Block>; 2],
        span: Span,
    ) -> Option<Value> {
        if let Some(known) = self.arm_bool(choice) {
            let branch = if known == on { then? } else { otherwise? };
            let switches = Switches::from([choice.clone()]);
            let value = self.while_chosen_by(&switches, |s| s.scoped_branch(branch, condition))?;
            return Some(self.decided(value, &switches));
        }
        if let Some(value) = self.optional_arms(choice, on, [then, otherwise], span) {
            return Some(value);
        }
        let selected = self.switched_on(choice)?;
        let (active, inactive) = if selected == on {
            (then, otherwise)
        } else {
            (otherwise, then)
        };
        let labels = [selected, !selected].map(|label| label.to_string());
        let switches = Switches::from([choice.clone()]);
        let guards = self.guards.len();
        let active = self.while_chosen_by(&switches, |s| {
            s.in_arm(choice, vec![labels[0].clone()], |s| {
                s.scoped_branch(active?, condition)
            })
        })?;
        let mut other = None;
        // a requirement of one arm cannot be asked of the other
        let is_tabular = (active.is_tabular() || active.is_joint()) && self.guards.len() == guards;
        if let Some(inactive) = inactive
            && (is_tabular || matches!(self.scope, Scope::Part { .. }))
        {
            let before = self.checkpoint();
            other = self.unselected(|s| {
                s.in_arm(choice, vec![labels[1].clone()], |s| {
                    s.scoped_branch(inactive, condition)
                })
            });
            let has_requirements = self.guards.len() > before.guards;
            if is_tabular
                && !has_requirements
                && let Some(other) = &other
            {
                let values = [active.clone(), other.clone()];
                if let Some(table) = self
                    .alternatives(span, choice, &labels, &values)
                    .or_else(|| self.columns(span, choice, &labels, &values))
                {
                    return Some(table);
                }
            }
            self.roll_back(before);
            if has_requirements {
                self.other_guards.push((span, switches.clone()));
            }
        }
        self.pin(choice, span);
        Some(self.decided_over(active, &switches, other.as_ref()))
    }

    pub(super) fn resolved_switch(&mut self, value: Value) -> Value {
        let Kind::Switch(choice, on) = &value.kind else {
            return value;
        };
        let Some(known) = self.arm_bool(choice) else {
            return value;
        };
        let mut switches = value.chosen_by.clone();
        switches.insert(choice.clone());
        let truth = self.node(value.span, Kind::Truth(known == *on));
        self.decided(truth, &switches)
    }

    fn arm_bool(&self, choice: &Key) -> Option<bool> {
        let (_, labels) = self
            .expansion
            .arms
            .iter()
            .rev()
            .find(|(k, _)| k == choice)?;
        let [label] = labels.as_slice() else {
            return None;
        };
        label.parse().ok()
    }

    fn switched_on(&self, choice: &Key) -> Option<bool> {
        self.choices.get(choice)?.selected.parse().ok()
    }

    /// Resolve a switch where the IR has no field that could follow it
    pub(super) fn settle(&mut self, value: Value, at: Span) -> Value {
        let value = self.resolved_switch(value);
        let Kind::Switch(choice, on) = &value.kind else {
            return value;
        };
        let Some(selected) = self.switched_on(choice) else {
            return value;
        };
        self.pin(choice, at);
        let mut switches = value.chosen_by.clone();
        switches.insert(choice.clone());
        let truth = self.node(value.span, Kind::Truth(selected == *on));
        self.decided(truth, &switches)
    }

    fn pin(&mut self, name: &Key, at: Span) {
        let Some(choice) = self.choices.get_mut(name) else {
            return;
        };
        if std::mem::replace(&mut choice.pinned, true) {
            return;
        }
        let why = format!(
            "line {}: only {name} = {} is captured because the model's structure depends on it",
            self.source.place(at.start).line,
            choice.selected
        );
        let owner = Owner::Binding(choice.span);
        self.transfer(owner, IntentKind::Choices, Outcome::Fixed, why);
    }

    pub(super) fn drop_unselectable_arms(&mut self) {
        for rule in self.rules.values_mut() {
            if let Rule::Lookup(choice, arms) = rule
                && let Some(choice) = self.choices.get(choice).filter(|c| c.pinned)
            {
                arms.retain(|(label, _)| *label == choice.selected);
            }
        }
    }

    pub(super) fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            notes: self.notes.len(),
            formulas: self.formulas.len(),
            rules: self.rules.clone(),
            parameter_names: self.parameter_names.clone(),
            calls: self.calls.clone(),
            pinned: self.choices.values().map(|c| c.pinned).collect(),
            rounds: self.expansion.rounds,
            guards: self.guards.len(),
            springs: self.springs.clone(),
            trail: self.expansion.trail.clone(),
        }
    }

    pub(super) fn roll_back(&mut self, before: Checkpoint) {
        self.notes.truncate(before.notes);
        self.formulas.truncate(before.formulas);
        self.forget_constants();
        self.guards.truncate(before.guards);
        self.springs = before.springs;
        self.rules = before.rules;
        self.parameter_names = before.parameter_names;
        self.calls = before.calls;
        self.expansion.rounds = before.rounds;
        self.expansion.trail = before.trail;
        for (choice, pinned) in self.choices.values_mut().zip(before.pinned) {
            choice.pinned = pinned;
        }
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
        if let Some(parts) = self.part_arms(span, choice, labels, values) {
            return Some(parts);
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
                let table = self.table(span, choice, arms)?;
                let bounds = values.iter().map(|v| v.bounds());
                match bounds.collect::<Option<Vec<_>>>() {
                    Some(arms) => {
                        Kind::Integer(table, Bounds::table(choice, labels.iter().zip(arms)))
                    }
                    None => Kind::Scalar(table),
                }
            }
        };
        let mut switches: Switches = values
            .iter()
            .flat_map(|v| v.chosen_by.iter().cloned())
            .collect();
        switches.remove(choice);
        Some(self.node(span, kind).with_switches(&switches))
    }

    pub(super) fn table(
        &mut self,
        span: Span,
        choice: &Key,
        arms: Vec<(String, Formula)>,
    ) -> Option<Formula> {
        self.choices.get(choice)?;
        let name = self.derived(span, "lookup", Rule::Lookup(choice.clone(), arms));
        Some(Formula::of(&name))
    }

    pub(super) fn derived(&mut self, span: Span, prefix: &str, rule: Rule) -> Key {
        let rule = self.solvable(span, rule);
        self.install(span, prefix, rule)
    }

    fn install(&mut self, span: Span, prefix: &str, rule: Rule) -> Key {
        let equation = self.equation(&rule);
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

    /// An equation of an arm is solved for every selection, so what could stop it, such as a
    /// divisor of zero, takes its value only while all arms around it are selected
    fn solvable(&mut self, span: Span, rule: Rule) -> Rule {
        if self.expansion.arms.is_empty() {
            return rule;
        }
        let mut in_arms = |formula: Formula| self.while_selected(span, formula);
        match rule {
            Rule::Hole(nominal) if !nominal.is_fixed() => {
                let nominal = nominal.with_operands(&mut in_arms);
                Rule::Hole(in_arms(nominal))
            }
            Rule::Lookup(choice, arms) => {
                let arms = arms
                    .into_iter()
                    .map(|(label, f)| (label, f.with_operands(&mut in_arms)))
                    .collect();
                Rule::Lookup(choice, arms)
            }
            other => other,
        }
    }

    pub(super) fn is_in_arm(&self) -> bool {
        !self.expansion.arms.is_empty()
    }

    pub(super) fn while_in_arms(&mut self, span: Span, formula: Formula) -> Formula {
        if self.is_in_arm() {
            self.while_selected(span, formula)
        } else {
            formula
        }
    }

    fn while_selected(&mut self, span: Span, formula: Formula) -> Formula {
        // any value that a divisor, a root, an angle and a hole all accept
        const IDLE: f64 = 2.;
        let Some(dimension) = self.dimension(&formula) else {
            return formula;
        };
        let idle = Formula::value(Quantity::new(IDLE, dimension));
        let mut value = formula;
        for (choice, selected) in self.expansion.arms.clone() {
            let Some(own) = self.choices.get(&choice) else {
                continue;
            };
            let arm = |label: &String| {
                let is_selected = selected.contains(label);
                let value = if is_selected { &value } else { &idle };
                (label.clone(), value.clone())
            };
            let arms = own.labels.iter().map(arm).collect();
            value = Formula::of(&self.install(span, "selected", Rule::Lookup(choice, arms)));
        }
        value
    }

    pub(super) fn dimension(&self, formula: &Formula) -> Option<Dimension> {
        let mut known: BTreeMap<&Key, Dimension> = BTreeMap::new();
        for (_, name, own) in &self.formulas {
            if let Ok(dimension) = own.dimension(&|k| known.get(k).copied()) {
                known.insert(name, dimension);
            }
        }
        formula.dimension(&|k| known.get(k).copied()).ok()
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

impl Clearance {
    pub(super) fn parameters(&self) -> BTreeSet<Key> {
        match self {
            Self::Fit(_, gap, pulled) => {
                let pulled = pulled.iter().flatten().flat_map(Formula::parameters);
                pulled.chain([gap.clone()]).collect()
            }
            Self::Slide(_, travel, gap) => {
                let sizes = travel.iter().chain([gap]);
                sizes.flat_map(Formula::parameters).collect()
            }
        }
    }
}

impl Node {
    fn is_tabular(&self) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = vec![self];
        while let Some(value) = pending.pop() {
            if !seen.insert(std::ptr::from_ref(value)) {
                continue;
            }
            match &value.kind {
                Kind::Items(items) => pending.extend(items.iter().map(AsRef::as_ref)),
                Kind::Record(fields) => pending.extend(fields.values().map(AsRef::as_ref)),
                _ if value.scalar().is_some() => {}
                _ => return false,
            }
        }
        true
    }

    pub(super) fn switch(&self, op: Binary, other: &Node) -> Option<Kind> {
        let ((Kind::Switch(choice, on), Kind::Truth(known))
        | (Kind::Truth(known), Kind::Switch(choice, on))) = (&self.kind, &other.kind)
        else {
            return None;
        };
        let same = |same| Kind::Switch(choice.clone(), *on == same);
        Some(match (op, known) {
            (Binary::Equal, _) => same(*known),
            (Binary::NotEqual, _) => same(!known),
            (Binary::And, true) | (Binary::Or, false) => same(true),
            (Binary::And, false) | (Binary::Or, true) => Kind::Truth(*known),
            _ => return None,
        })
    }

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
