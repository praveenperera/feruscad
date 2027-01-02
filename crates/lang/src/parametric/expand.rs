use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use super::{
    Binary, Binding, Block, Expr, ExprKind, IntentKind, Key, Kind, Lower, Node, Series, Site, Span,
    Statement, Target, Value, bare, choices::dependencies, provenance::Switches,
};
use crate::syntax::{For, Function};
use feruscad_files::parametric::{Formula, FormulaExpr};

const MAX_SERIES: usize = 2048;
const MAX_ROUNDS: usize = 65_536;
const MAX_VISITS: usize = 2_400_000;
pub(super) const MAX_ITEMS: usize = 8192;
const MOST_TERMS: usize = 4096;
/// Beyond this many terms, a formula without an input is kept as its value
const MOST_FIXED_TERMS: usize = 64;

/// What went into a value that the value itself does not show
#[derive(Clone, Default)]
pub(super) struct Trail {
    /// An SDK call can round differently than its formula. A floor turns that into another whole
    /// number, so it must not follow from such a value
    measured: bool,
    /// The named sizes that only went in as the numbers they have now
    lost: BTreeSet<Key>,
}

impl Trail {
    pub(super) fn join(&mut self, other: &Self) {
        self.measured |= other.measured;
        self.lost.extend(other.lost.iter().cloned());
    }
}

/// What a name stands for. Each call of a helper binds its names again, so the trail belongs to the
/// value and not to the place of the name in the source
#[derive(Clone)]
pub(super) struct Named {
    pub(super) value: Value,
    pub(super) trail: Trail,
    /// What each item of a tuple that the source writes out lost on its own
    items: Option<Vec<Trail>>,
}

impl Named {
    pub(super) fn new(value: Value, trail: &Trail) -> Self {
        Self {
            value,
            trail: trail.clone(),
            items: None,
        }
    }

    /// The same name for another form of its value
    pub(super) fn with_value(self, value: Value) -> Self {
        Self { value, ..self }
    }

    pub(super) fn each_item(&self) -> Option<Vec<Self>> {
        let items = self.value.items()?.iter().cloned();
        Some(match &self.items {
            Some(own) => items.zip(own).map(|(x, own)| Self::new(x, own)).collect(),
            None => items.map(|x| Self::new(x, &self.trail)).collect(),
        })
    }
}

/// The parameters that no input or choice changes
pub(super) struct Constants {
    formulas: usize,
    parameters: Rc<super::Parameters>,
}

pub(super) struct Frame {
    expression: Span,
    condition: Option<Span>,
    locals: BTreeMap<Span, Named>,
}

impl Frame {
    pub(super) fn new(expression: Span) -> Self {
        Self {
            expression,
            condition: None,
            locals: BTreeMap::new(),
        }
    }

    fn branch(expression: Span, condition: Span) -> Self {
        Self {
            expression,
            condition: Some(condition),
            locals: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub(super) struct Expansion {
    pub(super) frames: Vec<Frame>,
    helpers: Vec<Span>,
    origins: BTreeMap<Site, PartOrigin>,
    pub(super) rounds: usize,
    visits: Visits,
    instance: usize,
    /// The labels that the arms around the current expression need, from the outside in
    pub(super) arms: Vec<(Key, Vec<String>)>,
    /// What the current expression read that a switch decided
    pub(super) operands: Vec<Value>,
    pub(super) trail: Trail,
}

/// The work for the selected values, and for the others that they are compared with. A selection
/// that is too large to follow then leaves the captured one alone
#[derive(Clone, Copy, Default)]
struct Visits {
    selected: usize,
    others: usize,
    is_other: bool,
}

struct PartOrigin {
    binding: Option<Span>,
    enclosing: Span,
    conditions: Vec<Span>,
}

impl Expansion {
    pub(super) fn record_part(&mut self, site: Site, owner: &super::Owner) {
        let binding = match owner {
            super::Owner::Binding(span) => Some(*span),
            _ => None,
        };
        let enclosing = self.frames.first().map_or(site.span, |f| f.expression);
        let conditions = self.frames.iter().filter_map(|f| f.condition).collect();
        self.origins.insert(
            site,
            PartOrigin {
                binding,
                enclosing,
                conditions,
            },
        );
    }

    pub(super) fn measure(&mut self) {
        self.trail.measured = true;
    }

    /// Notes that only the present numbers of these sizes go on
    pub(super) fn lose_all(&mut self, sizes: BTreeSet<Key>) {
        self.trail.lost.extend(sizes);
    }

    pub(super) fn visit(&mut self) -> bool {
        let visits = &mut self.visits;
        let used = if visits.is_other {
            &mut visits.others
        } else {
            &mut visits.selected
        };
        *used += 1;
        *used <= MAX_VISITS
    }

    /// Counts rounds of a loop, unless they are too many
    pub(super) fn take_rounds(&mut self, count: usize) -> Option<()> {
        (count <= MAX_SERIES.min(MAX_ROUNDS - self.rounds)).then_some(())?;
        self.rounds += count;
        Some(())
    }

    fn local(&self, name: Span) -> Option<&Named> {
        let mut frames = self.frames.iter().rev();
        frames.find_map(|frame| frame.locals.get(&name))
    }
}

pub(super) fn compare<T: PartialOrd>(a: &T, op: Binary, b: &T) -> Option<bool> {
    Some(match op {
        Binary::Equal => a == b,
        Binary::NotEqual => a != b,
        Binary::More => a > b,
        Binary::Less => a < b,
        Binary::AtMost => a <= b,
        Binary::AtLeast => a >= b,
        _ => return None,
    })
}

impl Node {
    pub(super) fn truth(&self) -> Option<bool> {
        if let Kind::Truth(b) = self.kind {
            Some(b)
        } else {
            None
        }
    }

    /// Whether this is a solid with nothing but other solids joined to it
    fn only_joins_onto(&self, solid: &Node) -> bool {
        let mut own = self;
        while own.site() != solid.site() {
            match own.arg(0) {
                Some(base) if own.call() == "join" && !own.extra(2) => own = base,
                _ => return false,
            }
        }
        self.site() != solid.site()
    }

    pub(super) fn integer(&self) -> Option<i64> {
        if let Kind::Whole(n) = self.kind {
            Some(n)
        } else {
            None
        }
    }
}

struct DrivenRounds {
    indices: Vec<Named>,
    /// Whether the rounds behind the end of the loop repeat its last one
    repeats: bool,
}

pub(super) fn bind(frame: &mut Frame, target: &Target, own: Named) -> Option<()> {
    match target {
        Target::Name(n) => {
            frame.locals.insert(n.span, own);
        }
        Target::Parts(names, _) => {
            let items = own.each_item()?;
            if names.len() != items.len() {
                return None;
            }
            frame
                .locals
                .extend(names.iter().map(|name| name.span).zip(items));
        }
    }
    Some(())
}

pub(super) fn fits(formula: &Formula) -> bool {
    within(formula, MOST_TERMS)
}

fn within(formula: &Formula, mut terms: usize) -> bool {
    fn visit(expr: &FormulaExpr, remaining: &mut usize, depth: usize) -> bool {
        if *remaining == 0 || depth == 0 {
            return false;
        }
        *remaining -= 1;
        match expr {
            FormulaExpr::Value(_) | FormulaExpr::Parameter(_) => true,
            FormulaExpr::Both(a, _, b) => {
                visit(a, remaining, depth - 1) && visit(b, remaining, depth - 1)
            }
            FormulaExpr::Negative(x)
            | FormulaExpr::Squared(x)
            | FormulaExpr::Absolute(x)
            | FormulaExpr::Sin(x)
            | FormulaExpr::Cos(x)
            | FormulaExpr::Tan(x)
            | FormulaExpr::PositiveLength(x)
            | FormulaExpr::Sqrt(x)
            | FormulaExpr::Floor(x) => visit(x, remaining, depth - 1),
        }
    }
    visit(formula.view(), &mut terms, 128)
}

// Helpers are resolved first. The capture table records only a subset of
// core calls, so recover the remaining checked argument order from CORE.
pub(super) fn additional_builtin(e: &Expr) -> Option<(&str, Vec<&Expr>)> {
    let (name, receiver, args) = match &e.kind {
        ExprKind::Method {
            target,
            name,
            arguments,
        } => (name, Some(target.as_ref()), arguments),
        ExprKind::Call { name, arguments } => (name, None, arguments),
        _ => return None,
    };
    let name = name.text.as_ref();
    if !matches!(
        name,
        "asin"
            | "acos"
            | "atan"
            | "atan2"
            | "exp"
            | "ln"
            | "pow"
            | "floor"
            | "ceil"
            | "round"
            | "clamp"
            | "hypot"
            | "radians"
            | "cubed"
            | "len"
            | "ok_or"
            | "is_empty"
            | "chars"
            | "div"
    ) {
        return None;
    }
    let names: Vec<_> = crate::check::CORE
        .iter()
        .find(|f| f.name == name)?
        .names()
        .collect();
    // SDK overloads such as solid.round(edges, radius) share core names.
    if args.len() + usize::from(receiver.is_some()) != names.len() {
        return None;
    }
    let mut slots = vec![None; names.len()];
    slots[0] = receiver;
    let mut positional = Vec::new();
    for arg in args {
        if let Some(n) = &arg.name {
            slots[names.iter().position(|&s| s == n.text.as_ref())?] = Some(&arg.value);
        }
    }
    for arg in args.iter().filter(|a| a.name.is_none()) {
        if let ExprKind::Name(n) = &arg.value.kind
            && let Some(i) = names.iter().position(|&s| s == n.text.as_ref())
            && slots[i].is_none()
        {
            slots[i] = Some(&arg.value);
        } else {
            positional.push(&arg.value);
        }
    }
    let mut rest = positional.into_iter();
    Some((
        name,
        slots
            .into_iter()
            .map(|s| s.or_else(|| rest.next()))
            .collect::<Option<_>>()?,
    ))
}

impl Lower<'_> {
    /// What a name stands for, in the innermost call that binds it
    pub(super) fn named(&self, declaration: Span) -> Option<&Named> {
        let global = || self.definitions.get(&declaration).map(|own| &own.named);
        self.expansion.local(declaration).or_else(global)
    }

    /// The value of a name, whose trail goes on with all that is made of it
    pub(super) fn read(&mut self, declaration: Span) -> Option<Value> {
        let Named { value, trail, .. } = self.named(declaration)?.clone();
        self.expansion.trail.join(&trail);
        Some(value)
    }

    // The sign of e.g. +/-reach can select a helper branch when the
    // comparison holds throughout the declared input domain.
    pub(super) fn bounded_comparison(
        &mut self,
        left: &Node,
        op: Binary,
        right: &Node,
    ) -> Option<Kind> {
        let interval = |node: &Node| {
            let f = node.scalar()?;
            if let Ok(q) = self.constants().value_of(&f) {
                return Some([q.value; 2]);
            }
            let (expr, negated) = match f.view() {
                FormulaExpr::Negative(inner) => (inner.as_ref(), true),
                e => (e, false),
            };
            let FormulaExpr::Parameter(key) = expr else {
                return None;
            };
            let [_, lo, hi] = self
                .syntax
                .inputs()
                .find(|(name, _, _)| *name == key.as_str())?
                .2?;
            Some(if negated {
                [-hi.value, -lo.value]
            } else {
                [lo.value, hi.value]
            })
        };
        let [a, b] = interval(left)?;
        let [c, d] = interval(right)?;
        let first = compare(&a, op, &d)?;
        if first != compare(&b, op, &c)? {
            return None;
        }
        for side in [left, right].into_iter().filter_map(Node::scalar) {
            self.lose(&side);
        }
        Some(Kind::Truth(first))
    }

    // Include fixed let aliases, but never substitute an input default.
    pub(super) fn constants(&self) -> Rc<super::Parameters> {
        let mut known = self.constants.borrow_mut();
        let own = known
            .take()
            .filter(|own| own.formulas == self.formulas.len())
            .unwrap_or_else(|| Constants {
                formulas: self.formulas.len(),
                parameters: Rc::new(self.fixed_parameters()),
            });
        known.insert(own).parameters.clone()
    }

    /// Formulas are only added, so their count tells whether the constants are still the same.
    /// Whoever takes some back has to call this
    pub(super) fn forget_constants(&mut self) {
        self.constants.take();
    }

    fn fixed_parameters(&self) -> super::Parameters {
        let mut fixed = std::collections::BTreeSet::new();
        let inputs: std::collections::BTreeSet<_> =
            self.syntax.inputs().map(|(_, span, _)| span).collect();
        let mut formulas = Vec::new();
        for (span, name, f) in &self.formulas {
            if !self.rules.contains_key(name)
                && !inputs.contains(span)
                && f.parameters().is_subset(&fixed)
            {
                fixed.insert(name.clone());
                formulas.push((name.clone(), f.clone()));
            }
        }
        super::Parameters::new(formulas).unwrap_or_default()
    }

    pub(super) fn reach_origin(&mut self, part: &Node) {
        let super::Scope::Part { evaluated, .. } = &mut self.scope else {
            return;
        };
        let switches = part.chosen_by.iter().filter_map(|k| self.choices.get(k));
        evaluated.extend(switches.map(|choice| choice.span));
        if let Some(origin) = self.expansion.origins.get(&part.site()) {
            evaluated.extend(origin.binding);
            let mut roots = Vec::with_capacity(1 + origin.conditions.len());
            roots.push(origin.enclosing);
            roots.extend(origin.conditions.iter().copied());
            super::trace(self.syntax, &self.definitions, evaluated, roots);
        }
    }

    pub(super) fn node(&mut self, span: Span, kind: Kind) -> Value {
        self.expansion.instance += 1;
        let kind = match kind {
            Kind::Scalar(f) => {
                let f = self.folded(f);
                if fits(&f) {
                    Kind::Scalar(f)
                } else {
                    Kind::Unknown
                }
            }
            Kind::Integer(ref f, _) if !fits(f) => Kind::Unknown,
            Kind::Items(ref items) if items.len() > MAX_ITEMS => Kind::Unknown,
            other => other,
        };
        Rc::new(Node {
            instance: self.expansion.instance,
            ..Node::synthetic(span, kind)
        })
    }

    /// A long formula that no input reaches, as its value
    ///
    /// A helper that works out a tooth from fixed sizes multiplies its terms at each point, although
    /// an edit can never change them
    fn folded(&mut self, formula: Formula) -> Formula {
        if within(&formula, MOST_FIXED_TERMS) {
            return formula;
        }
        let known = self.constants();
        if !formula
            .parameters()
            .iter()
            .all(|name| known.value(name).is_ok())
        {
            return formula;
        }
        let Ok(value) = known.value_of(&formula) else {
            return formula;
        };
        self.lose(&formula);
        Formula::value(value)
    }

    /// Notes that only the present numbers of the sizes in a formula go on
    pub(super) fn lose(&mut self, formula: &Formula) {
        self.expansion.lose_all(formula.parameters());
    }

    /// Notes that a number holds for all values of the inputs in a formula, but only for the present
    /// ones of the fixed sizes that it follows, also through names that an input drives
    pub(super) fn lose_fixed(&mut self, formula: &Formula) {
        let mut reached = formula.parameters();
        for (_, name, own) in self.formulas.iter().rev() {
            if reached.contains(name) {
                reached.extend(dependencies(&self.rules, name, own));
            }
        }
        self.expansion.lose_all(reached);
    }

    /// The named sizes that do not reach a value as names, in the order of the source, with those
    /// that they follow themselves
    pub(super) fn lost_sizes(&self, trail: &Trail) -> Vec<&Key> {
        let known = self.constants();
        let mut lost = trail.lost.clone();
        let mut names = Vec::new();
        for (_, name, formula) in self.formulas.iter().rev() {
            if lost.contains(name) && known.value(name).is_ok() {
                lost.extend(formula.parameters());
                names.push(name);
            }
        }
        names.reverse();
        names
    }

    pub(super) fn polar(&mut self, node: &Node) -> Option<Value> {
        let r = node.arg(0)?.length()?;
        if let Kind::Affine(angle) = &node.arg(1)?.kind {
            let point = [false, true]
                .map(|sin| self.node(node.span, Kind::Wave(sin, angle.clone(), Some(r.clone()))));
            return Some(self.node(node.span, Kind::Items(point.into())));
        }
        let a = node.arg(1)?.scalar()?;
        let x = self.node(node.span, Kind::Scalar(r.clone() * a.clone().cos()));
        let y = self.node(node.span, Kind::Scalar(r * a.sin()));
        Some(self.node(node.span, Kind::Items(vec![x, y])))
    }

    /// The value of an expression with the trail of all that it evaluates
    pub(super) fn trailed(&mut self, expr: &Expr) -> Named {
        let (value, trail) = self.with_trail(|own| own.expr(expr));
        Named::new(value, &trail)
    }

    /// What a step gives with the trail of all that it evaluates
    pub(super) fn with_trail<T>(&mut self, step: impl FnOnce(&mut Self) -> T) -> (T, Trail) {
        let (value, own) = self.apart(step);
        self.expansion.trail.join(&own);
        (value, own)
    }

    /// What a step gives with its trail, which goes on only where somebody takes it up
    pub(super) fn apart<T>(&mut self, step: impl FnOnce(&mut Self) -> T) -> (T, Trail) {
        let before = std::mem::take(&mut self.expansion.trail);
        let value = step(self);
        (value, std::mem::replace(&mut self.expansion.trail, before))
    }

    /// One of several ways to lower something. One that fails leaves no trail
    fn attempted<T>(&mut self, way: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let (found, own) = self.apart(way);
        if found.is_some() {
            self.expansion.trail.join(&own);
        }
        found
    }

    /// The items of a list or a tuple that the source writes out
    pub(super) fn items(&mut self, all: &[Expr]) -> Vec<Named> {
        let mut items = Vec::with_capacity(all.len());
        for element in all {
            let own = self.trailed(element);
            if matches!(own.value.kind, Kind::Unknown) {
                self.omitted(self.active.clone(), IntentKind::Features, element.span);
            }
            items.push(own);
        }
        items
    }

    /// What a name for this expression stands for, whose trail goes on where the name is read
    pub(super) fn bound(&mut self, expr: &Expr) -> Named {
        let (value, trail) = self.apart(|own| own.expr(expr));
        Named::new(value, &trail)
    }

    /// The value of a `let`. One that a height map reads has more numbers than formulas can hold
    pub(super) fn bound_value(&mut self, binding: &Binding) -> Named {
        let expr = bare(&binding.value);
        match (&binding.target, &expr.kind) {
            (Target::Name(name), _) if self.maps.contains(&name.span) => {
                let (value, trail) = self.apart(|own| own.map_rows(&binding.value));
                Named::new(value, &trail)
            }
            (Target::Parts(..), ExprKind::Tuple(all)) => {
                let (items, trail) = self.apart(|own| own.items(all));
                let (values, trails) = items.into_iter().map(|own| (own.value, own.trail)).unzip();
                Named {
                    value: self.node(expr.span, Kind::Items(values)),
                    trail,
                    items: Some(trails),
                }
            }
            _ => self.bound(&binding.value),
        }
    }

    /// A check decides no value, so the sizes that it compares are not lost
    pub(super) fn without_losing<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.expansion.trail.lost.clone();
        let value = check(self);
        self.expansion.trail.lost = before;
        value
    }

    /// The value of an expression that can be too large. If it is, its work does not count, so that
    /// the rest of the design still fits
    pub(super) fn attempt(&mut self, expr: &Expr) -> Value {
        let before = &self.expansion;
        let (rounds, visits) = (before.rounds, before.visits);
        let value = self.expr(expr);
        if matches!(value.kind, Kind::Unknown) {
            (self.expansion.rounds, self.expansion.visits) = (rounds, visits);
        }
        value
    }

    fn whole(&self, formula: Formula) -> Kind {
        match self.whole_range(&formula) {
            Some(range) => Kind::Integer(formula, super::Bounds::new(range)),
            None => Kind::Scalar(formula),
        }
    }

    pub(super) fn builtin(&mut self, name: &str, args: &[&Expr]) -> Option<Kind> {
        let Named {
            value: a, trail, ..
        } = self.trailed(args.first()?);
        if let Some(kind) = super::pattern::builtin(name, &a) {
            return Some(kind);
        }
        Some(match name {
            "ok_or"
                if matches!(a.call(), "front" | "back")
                    && matches!(self.expr(args.get(1)?).kind, Kind::Text(_)) =>
            {
                let halves = a.arg(0)?;
                let Kind::Call("halved", args) = &halves.kind else {
                    return None;
                };
                Kind::Call(
                    if a.call() == "front" {
                        "split_front"
                    } else {
                        "split_back"
                    },
                    args.iter()
                        .cloned()
                        .chain([Some(super::Resolved {
                            written: a.span,
                            value: a.clone(),
                        })])
                        .collect(),
                )
            }
            "ok_or" if matches!(a.kind, Kind::Direction(_) | Kind::Scalar(_)) => a.kind.clone(),
            "sin" => Kind::Scalar(a.scalar()?.sin()),
            "cos" => Kind::Scalar(a.scalar()?.cos()),
            "tan" => Kind::Scalar(a.scalar()?.tan()),
            "sqrt" => Kind::Scalar(a.scalar()?.sqrt()),
            "min" | "max" => {
                let b = self.expr(args.get(1)?);
                match (a.integer(), b.integer(), name) {
                    (Some(x), Some(y), "min") => Kind::Whole(x.min(y)),
                    (Some(x), Some(y), _) => Kind::Whole(x.max(y)),
                    (_, _, "min") => Kind::Scalar(a.scalar()?.min(b.scalar()?)),
                    _ => Kind::Scalar(a.scalar()?.max(b.scalar()?)),
                }
            }
            "div" => Kind::Whole(
                a.integer()?
                    .checked_div_euclid(self.expr(args.get(1)?).integer()?)?,
            ),
            "chars" => {
                let Kind::Text(value) = &a.kind else {
                    return None;
                };
                if value.chars().count() > MAX_ITEMS {
                    return None;
                }
                Kind::Items(
                    value
                        .chars()
                        .map(|ch| self.node(a.span, Kind::Text(ch.to_string())))
                        .collect(),
                )
            }
            "len" => Kind::Whole(a.items()?.len() as i64),
            "is_empty" => Kind::Truth(a.items()?.is_empty()),
            "radians" => {
                Kind::Scalar(a.scalar()? / Formula::degrees(1.) * (std::f64::consts::PI / 180.))
            }
            "cubed" => Kind::Scalar(a.scalar()?.squared() * a.scalar()?),
            "hypot" => {
                self.expansion.measure();
                Kind::Scalar(
                    (a.scalar()?.squared() + self.expr(args.get(1)?).scalar()?.squared()).sqrt(),
                )
            }
            "clamp" => {
                let low = self.expr(args.get(1)?);
                let high = self.expr(args.get(2)?);
                let (lo, hi) = (low.scalar()?, high.scalar()?);
                let p = self.constants();
                if p.value_of(&lo).ok()?.value > p.value_of(&hi).ok()?.value {
                    return None;
                }
                match (a.integer(), low.integer(), high.integer()) {
                    (Some(x), Some(l), Some(h)) => Kind::Whole(x.clamp(l, h)),
                    _ => Kind::Scalar(a.scalar()?.max(lo).min(hi)),
                }
            }
            "floor" | "ceil" | "round" if matches!(a.kind, Kind::Whole(_) | Kind::Integer(..)) => {
                return Some(match &a.kind {
                    Kind::Whole(n) => Kind::Whole(*n),
                    Kind::Integer(f, bounds) => Kind::Integer(f.clone(), bounds.clone()),
                    _ => unreachable!(),
                });
            }
            "floor" | "ceil" | "round"
                if (trail.measured || self.only_cancels(&a.scalar()?))
                    && !self.rounds_safely(name, &a.scalar()?) =>
            {
                return None;
            }
            "floor" | "ceil" if self.constant(&a.scalar()?).is_none() => {
                let number = a.scalar()?;
                self.whole(if name == "floor" {
                    number.floor()
                } else {
                    number.ceil()
                })
            }
            "asin" | "acos" | "atan" | "atan2" | "exp" | "ln" | "pow" | "floor" | "ceil"
            | "round" => {
                use feruscad_trig::{acos, asin, atan, atan2, exp, ln, pow};
                let p = self.constants();
                let own = a.scalar()?;
                if self.only_cancels(&own) {
                    self.expansion.measure();
                }
                let x = self.constant(&own)?;
                self.lose(&own);
                let mut other = || {
                    let other = self.expr(args.get(1)?).scalar()?;
                    self.lose(&other);
                    Some(p.value_of(&other).ok()?.value)
                };
                let value = match name {
                    "asin" => asin(x).to_degrees(),
                    "acos" => acos(x).to_degrees(),
                    "atan" => atan(x).to_degrees(),
                    "atan2" => atan2(x, other()?).to_degrees(),
                    "exp" => exp(x),
                    "ln" => ln(x),
                    "pow" => pow(x, other()?),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    _ => x.round(),
                };
                if !value.is_finite() {
                    return None;
                }
                match name {
                    "floor" | "ceil" | "round" if value.abs() <= crate::lexer::MOST_INT as f64 => {
                        Kind::Whole(value as i64)
                    }
                    "floor" | "ceil" | "round" => return None,
                    "exp" | "ln" | "pow" => Kind::Scalar(Formula::number(value)),
                    _ => Kind::Scalar(Formula::degrees(value)),
                }
            }
            "reversed" => match &a.kind {
                Kind::Lists(rows) => Kind::Lists(super::lists::Lists {
                    driver: rows.driver.clone(),
                    low: rows.low,
                    cases: rows
                        .cases
                        .iter()
                        .map(|row| row.iter().rev().cloned().collect())
                        .collect(),
                }),
                _ => Kind::Items(a.items()?.iter().rev().cloned().collect()),
            },
            "concat" => super::lists::combine(&a, Some(&self.expr(args.get(1)?)))?,
            "flat" => super::lists::combine(&a, None)?,
            _ => return None,
        })
    }

    pub(super) fn inline(
        &mut self,
        helper: &Function,
        args: Vec<&Expr>,
        caller: Span,
    ) -> Option<Value> {
        if self.expansion.helpers.len() >= 16 || self.expansion.helpers.contains(&helper.name.span)
        {
            return None;
        }
        let mut frame = Frame::new(caller);
        for (param, expr) in helper.parameters.iter().zip(args) {
            let own = self.bound(expr);
            if matches!(own.value.kind, Kind::Unknown) {
                return None;
            }
            own.value.calls(&mut self.calls, &self.active);
            frame.locals.insert(param.name.span, own);
        }
        self.expansion.helpers.push(helper.name.span);
        self.expansion.frames.push(frame);
        let result = self.scoped(&helper.body);
        self.expansion.frames.pop();
        self.expansion.helpers.pop();
        result
    }

    pub(super) fn scoped(&mut self, block: &Block) -> Option<Value> {
        self.expansion.frames.push(Frame::new(block.span));
        let result = self.block_value(block);
        self.expansion.frames.pop();
        result
    }

    pub(super) fn scoped_branch(&mut self, block: &Block, condition: Span) -> Option<Value> {
        self.expansion
            .frames
            .push(Frame::branch(block.span, condition));
        let result = self.block_value(block);
        self.expansion.frames.pop();
        result
    }

    fn block_value(&mut self, block: &Block) -> Option<Value> {
        self.bind_locals(block)?;
        Some(self.expr(block.result.as_ref()?))
    }

    pub(super) fn bind_locals(&mut self, block: &Block) -> Option<()> {
        for stmt in &block.statements {
            let binding = match stmt {
                Statement::Let(binding) => binding,
                Statement::Do(e) if super::may_return_design(e) => return None,
                Statement::Do(e) => {
                    self.without_losing(|own| own.statement(e));
                    continue;
                }
            };
            self.bind_local(binding)?;
        }
        Some(())
    }

    pub(super) fn bind_local(&mut self, binding: &Binding) -> Option<()> {
        let own = self.bound_value(binding);
        if matches!(own.value.kind, Kind::Unknown) {
            return None;
        }
        if !self.always_builds(&own.value) {
            own.value.calls(&mut self.calls, &self.active);
        }
        let own = self.spread(&binding.target, own)?;
        bind(self.expansion.frames.last_mut()?, &binding.target, own)
    }

    /// The value that names take apart, with the switches of the list on each item
    fn spread(&mut self, target: &Target, own: Named) -> Option<Named> {
        let value = &own.value;
        if value.chosen_by.is_empty() || !matches!(target, Target::Parts(..)) {
            return Some(own);
        }
        let switches = value.chosen_by.clone();
        let items = value.items()?.to_vec();
        let items = items
            .into_iter()
            .map(|item| self.decided(item, &switches))
            .collect();
        let value = Rc::new(value.with_kind(Kind::Items(items)));
        Some(own.with_value(value))
    }

    pub(super) fn with_local<T>(
        &mut self,
        name: Span,
        own: Named,
        f: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let mut frame = Frame::new(name);
        frame.locals.insert(name, own);
        self.expansion.frames.push(frame);
        let result = f(self);
        self.expansion.frames.pop();
        result
    }

    /// Lower what another selection takes, on its own budget
    pub(super) fn unselected<T>(&mut self, lower: impl FnOnce(&mut Self) -> T) -> T {
        let is_other = std::mem::replace(&mut self.expansion.visits.is_other, true);
        let value = lower(self);
        self.expansion.visits.is_other = is_other;
        value
    }

    /// The rounds of a loop whose range an input drives
    ///
    /// A fold that only joins solids may run too often, as long as the rounds behind its end repeat
    /// the last one: a solid stays the same with a second copy of what is already in it
    fn driven_rounds(
        &mut self,
        step: &For,
        span: Span,
        [start, end]: [&Node; 2],
        with_end: bool,
        trail: &Trail,
    ) -> Option<DrivenRounds> {
        let (from, to) = (start.bounds()?, end.bounds()?);
        let first = start.scalar()?;
        let last = if with_end {
            end.scalar()?
        } else {
            end.scalar()? - Formula::number(1.)
        };
        let behind = last.clone() - first.clone();
        let fixed = self
            .linear_min(behind.clone())
            .zip(self.linear_min(-behind))
            .filter(|(least, most)| *least == -most && least.fract() == 0.)
            .map(|(least, _)| least as i64 + 1);
        let (_, counted) = self.with_trail(|own| {
            if fixed.is_none() {
                own.lose_fixed(&first);
                own.lose_fixed(&last);
            }
        });
        let mut trail = trail.clone();
        trail.join(&counted);
        let [least, most] = match fixed {
            Some(count) => [count.max(0); 2],
            None => {
                let [low, high] = to.combine(Binary::Subtract, &from)?.hull();
                let extra = i64::from(with_end);
                [low + extra, high + extra]
            }
        };
        let repeats = least != most;
        if usize::try_from(most).ok()? > MAX_SERIES.min(MAX_ROUNDS - self.expansion.rounds) {
            return None;
        }
        if repeats {
            let (state, _) = step.state.as_ref()?;
            let reads = self.syntax.reads(step.body.span);
            if least < 1
                || step.guard.is_some()
                || reads.filter(|&read| read == state.span).count() != 1
            {
                return None;
            }
        }
        let [low, high] = from.hull();
        let indices = (0..most)
            .map(|round| {
                let index = first.clone() + Formula::number(round as f64);
                let index = if round < least {
                    index
                } else {
                    index.min(last.clone())
                };
                let bounds = super::Bounds::new([low + round.min(least - 1), high + round]);
                Named::new(self.node(span, Kind::Integer(index, bounds)), &trail)
            })
            .collect();
        Some(DrivenRounds { indices, repeats })
    }

    pub(super) fn unroll(&mut self, step: &For, span: Span) -> Option<Value> {
        // the switches that decide how often the loop runs
        let mut rounds = Switches::new();
        let mut repeats = false;
        let values = match &step.source {
            Series::Range { from, to, with_end } => {
                let ((start, end), trail) = self.with_trail(|own| (own.expr(from), own.expr(to)));
                rounds.extend(start.chosen_by.iter().chain(&end.chosen_by).cloned());
                if end.call() == "pieces_for" && !with_end {
                    let result = self.even_seams(step, span, [&start, &end], to, &trail)?;
                    return Some(self.decided(result, &rounds));
                }
                if matches!(start.kind, Kind::Integer(..)) || matches!(end.kind, Kind::Integer(..))
                {
                    let guards = self.guards.len();
                    let ends = [&*start, &*end];
                    let result = self
                        .attempted(|own| own.lift(step, span, ends, *with_end, &trail))
                        .or_else(|| {
                            self.attempted(|own| own.list_cases(step, span, to, &end, &trail))
                        });
                    // a requirement in the body is asked only as often as the loop runs
                    if self.guards.len() > guards {
                        self.guards.truncate(guards);
                        return None;
                    }
                    if let Some(result) = result {
                        return Some(self.decided(result, &rounds));
                    }
                    let driven =
                        self.driven_rounds(step, span, [&start, &end], *with_end, &trail)?;
                    repeats = driven.repeats;
                    driven.indices
                } else {
                    let start = start.integer()?;
                    let end = end.integer()?.checked_add(i64::from(*with_end))?;
                    let count = usize::try_from(end.checked_sub(start)?.max(0)).ok()?;
                    if count > MAX_SERIES.min(MAX_ROUNDS - self.expansion.rounds) {
                        return None;
                    }
                    (start..end)
                        .map(|n| self.node(span, Kind::Whole(n)).with_switches(&rounds))
                        .map(|n| Named::new(n, &trail))
                        .collect()
                }
            }
            Series::List(expr) => {
                let list = self.trailed(expr);
                list.value.calls(&mut self.calls, &self.active);
                rounds.extend(list.value.chosen_by.iter().cloned());
                list.each_item()?
            }
        };
        if values.len() > MAX_SERIES.min(MAX_ROUNDS - self.expansion.rounds) {
            return None;
        }
        self.expansion.rounds += values.len();
        let mut state = step.state.as_ref().map(|(_, init)| self.trailed(init));
        if let Some(Named { value: initial, .. }) = &state {
            if matches!(initial.kind, Kind::Unknown) {
                return None;
            }
            initial.calls(&mut self.calls, &self.active);
        }
        let mut items = Vec::new();
        for own in values {
            // an item that a switch leaves out leaves out its round as well
            let round = own.value.chosen_by.clone();
            let own = self.spread(&step.target, own)?;
            let mut frame = Frame::new(span);
            bind(&mut frame, &step.target, own)?;
            if let (Some((name, _)), Some(previous)) = (&step.state, &state) {
                frame.locals.insert(name.span, previous.clone());
            }
            self.expansion.frames.push(frame);
            let ((guard, is_taken, result), trail) = self.with_trail(|own| {
                let guard = step.guard.as_ref().map(|expr| {
                    let test = own.expr(expr);
                    own.settle(test, expr.span)
                });
                let is_taken = guard.as_ref().map_or(Some(true), |test| test.truth());
                let result = if is_taken == Some(true) {
                    let mut switches = rounds.clone();
                    switches.extend(round.iter().cloned());
                    switches.extend(guard.iter().flat_map(|test| test.chosen_by.iter().cloned()));
                    own.while_chosen_by(&switches, |s| s.block_value(&step.body))
                } else {
                    None
                };
                (guard, is_taken, result)
            });
            self.expansion.frames.pop();
            let guard = guard.map(|test| test.chosen_by.clone()).unwrap_or_default();
            rounds.extend(guard.iter().cloned());
            if !is_taken? {
                state = state.map(|mut kept| {
                    kept.value = self.decided(kept.value, &guard);
                    kept.trail.join(&trail);
                    kept
                });
                continue;
            }
            let result = result?;
            if matches!(result.kind, Kind::Unknown) {
                return None;
            }
            if repeats
                && !state
                    .as_ref()
                    .is_some_and(|previous| result.only_joins_onto(&previous.value))
            {
                return None;
            }
            let previous = state.as_ref().map(|own| &own.value);
            let result = self.decided_over(result, &guard, previous);
            let result = self.decided(result, &round);
            if state.is_some() {
                result.calls(&mut self.calls, &self.active);
                state = Some(Named::new(result, &trail));
            } else {
                items.push(result);
            }
        }
        Some(match state {
            Some(last) => self.decided(last.value, &rounds),
            None => {
                let list = self.node(span, Kind::Items(items));
                list.with_switches(&rounds)
            }
        })
    }
}

impl Lower<'_> {
    pub(super) fn linear_min(&self, size: Formula) -> Option<f64> {
        use feruscad_files::parametric::FormulaOp::*;
        fn terms(
            e: &FormulaExpr,
            scale: f64,
            coefficients: &mut BTreeMap<Key, f64>,
        ) -> Option<f64> {
            use FormulaExpr::*;
            Some(match e {
                Value(q) => scale * q.value,
                Parameter(k) => {
                    *coefficients.entry(k.clone()).or_default() += scale;
                    0.
                }
                Negative(a) => terms(a, -scale, coefficients)?,
                Both(a, Plus, b) => terms(a, scale, coefficients)? + terms(b, scale, coefficients)?,
                Both(a, Minus, b) => {
                    terms(a, scale, coefficients)? + terms(b, -scale, coefficients)?
                }
                Both(a, Times, b) => match (a.as_ref(), b.as_ref()) {
                    (Value(k), other) | (other, Value(k)) => {
                        terms(other, k.value * scale, coefficients)?
                    }
                    _ => return None,
                },
                Both(a, Over, b) => {
                    let Value(k) = b.as_ref() else { return None };
                    terms(a, scale / k.value, coefficients)?
                }
                _ => return None,
            })
        }
        let mut coefficients = BTreeMap::new();
        let mut min = terms(size.view(), 1., &mut coefficients)?;
        for (span, key, formula) in self.formulas.iter().rev() {
            let Some(k) = coefficients.remove(key).filter(|k| *k != 0.) else {
                continue;
            };
            if self.rules.contains_key(key) || self.choices.contains_key(key) {
                return None;
            }
            if let Some((_, _, domain)) = self.syntax.inputs().find(|(_, s, _)| s == span) {
                let [_, lo, hi] = domain?;
                min += k * if k < 0. { hi.value } else { lo.value };
            } else {
                min += terms(formula.view(), k, &mut coefficients)?;
            }
        }
        (coefficients.is_empty() && min.is_finite()).then_some(min)
    }
}
