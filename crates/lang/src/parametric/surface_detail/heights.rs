//! The numbers of a height map, worked out as a run of the model does.
//!
//! A picture has some hundred thousand heights, far beyond what formulas can hold. Where no input
//! changes them, only their values count, so this takes the steps of a run with plain numbers.
use super::super::{
    Binary, Block, Expr, ExprKind, Kind, Lower, Node, Series, Statement, Unary, bare,
};
use super::{Parameters, Target, fixed};
use crate::machine::{Limits, Real};
use crate::parametric::expand;
use crate::source::Span;
use crate::syntax::{For, Function};
use feruscad_trig::{acos, asin, atan, atan2, exp, hypot, ln, pow};
use feruscad_units::Angle;
use std::collections::BTreeMap;
use std::rc::Rc;

const MOST_STEPS: usize = 100_000;
const MOST_HELPERS: usize = 16;

/// The rows of a map
pub(super) struct Heights {
    pub rows: Vec<Vec<f64>>,
    /// Whether they come from a parameter that the model could change
    pub is_held: bool,
}

#[derive(Clone)]
enum Number {
    Real(Real),
    Whole(i64),
    Truth(bool),
    List(Rc<[Number]>),
    Record(Rc<[(Rc<str>, Number)]>),
}

impl Number {
    fn real(value: f64) -> Option<Self> {
        Real::finite(value).map(Self::Real)
    }

    fn whole(value: i64) -> Option<Self> {
        (value.unsigned_abs() <= crate::lexer::MOST_INT.unsigned_abs())
            .then_some(Self::Whole(value))
    }

    fn get(&self) -> Option<Real> {
        match self {
            Self::Real(value) => Some(*value),
            Self::Whole(value) => Some(Real::from(*value)),
            _ => None,
        }
    }

    fn list(&self) -> Option<&Rc<[Self]>> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    fn truth(&self) -> Option<bool> {
        match self {
            Self::Truth(is) => Some(*is),
            _ => None,
        }
    }

    fn count(&self) -> Option<i64> {
        match self {
            Self::Whole(count) => Some(*count),
            _ => None,
        }
    }
}

/// What a `let`, a parameter or a loop fills
enum Slots {
    One(usize),
    Parts(Vec<usize>),
}

enum Step {
    Fixed(Number),
    Slot(usize),
    One(fn(f64) -> f64, Box<Self>),
    Two(fn(f64, f64) -> f64, Box<[Self; 2]>),
    ToWhole(fn(f64) -> f64, Box<Self>),
    Magnitude(Box<Self>),
    Least(Box<[Self; 2]>),
    Most(Box<[Self; 2]>),
    Clamp(Box<[Self; 3]>),
    HowOften(Box<[Self; 2]>),
    Minus(Box<Self>),
    Not(Box<Self>),
    Both(Binary, Box<[Self; 2]>),
    If(Box<[Self; 3]>),
    Block(Vec<(Slots, Self)>, Box<Self>),
    Helper(Box<Self>),
    For(Box<Loop>),
    List(Vec<Self>),
    Record(Vec<(Rc<str>, Self)>),
    Index(Box<[Self; 2]>),
    Field(Box<Self>, Rc<str>),
    Count(Box<Self>),
    Reversed(Box<Self>),
    Concat(Box<[Self; 2]>),
    Flat(Box<Self>),
}

struct Loop {
    source: Source,
    target: Slots,
    guard: Option<Step>,
    state: Option<(usize, Step)>,
    body: Step,
}

enum Source {
    Range(Step, Step, bool),
    List(Step),
}

impl Heights {
    /// `None` where an input changes them, or where a run takes a step that is not one of a number
    pub fn of(lower: &Lower<'_>, rows: &Expr) -> Option<Self> {
        let mut plan = Plan {
            lower,
            constants: None,
            slots: BTreeMap::new(),
            taken: 0,
            steps: 0,
            helpers: vec![],
            is_held: false,
        };
        let step = plan.step(rows)?;
        let limits = Limits::default();
        let mut run = Run {
            slots: vec![Number::Truth(false); plan.taken],
            rounds: limits.steps,
            elements: limits.elements,
        };
        let made = run.value(&step)?;
        let rows = made
            .list()?
            .iter()
            .map(|row| {
                let heights = row.list()?.iter();
                heights.map(|height| Some(height.get()?.get())).collect()
            })
            .collect::<Option<_>>()?;
        Some(Self {
            rows,
            is_held: plan.is_held,
        })
    }
}

struct Plan<'a, 'b> {
    lower: &'a Lower<'b>,
    constants: Option<Rc<Parameters>>,
    slots: BTreeMap<Span, usize>,
    taken: usize,
    steps: usize,
    helpers: Vec<Span>,
    is_held: bool,
}

impl Plan<'_, '_> {
    fn slot(&mut self, declaration: Span) -> usize {
        let slot = self.taken;
        self.slots.insert(declaration, slot);
        self.taken += 1;
        slot
    }

    fn target(&mut self, target: &Target) -> Slots {
        match target {
            Target::Name(name) => Slots::One(self.slot(name.span)),
            Target::Parts(names, _) => {
                Slots::Parts(names.iter().map(|name| self.slot(name.span)).collect())
            }
        }
    }

    fn boxed(&mut self, e: &Expr) -> Option<Box<Step>> {
        self.step(e).map(Box::new)
    }

    fn all<const N: usize>(&mut self, all: [&Expr; N]) -> Option<Box<[Step; N]>> {
        let steps: Vec<_> = all
            .into_iter()
            .map(|e| self.step(e))
            .collect::<Option<_>>()?;
        steps.try_into().ok().map(Box::new)
    }

    /// A value from outside of the map
    fn known(&mut self, value: &Node) -> Option<Number> {
        if value.is_decided {
            return None;
        }
        Some(match &value.kind {
            Kind::Whole(n) => Number::Whole(*n),
            Kind::Truth(is) => Number::Truth(*is),
            Kind::Scalar(formula) => Number::real(match fixed(formula) {
                Some(value) => value,
                None => {
                    let lower = self.lower;
                    let constants = self.constants.get_or_insert_with(|| lower.constants());
                    let value = constants.value_of(formula).ok()?.value;
                    self.is_held = true;
                    value
                }
            })?,
            Kind::Items(items) => {
                let items: Option<Vec<_>> = items.iter().map(|item| self.known(item)).collect();
                Number::List(items?.into())
            }
            Kind::Record(fields) => {
                let fields: Option<Vec<_>> = fields
                    .iter()
                    .map(|(name, value)| Some((name.clone(), self.known(value)?)))
                    .collect();
                Number::Record(fields?.into())
            }
            Kind::Heights(rows) => {
                let rows: Option<Vec<_>> = rows
                    .iter()
                    .map(|row| {
                        let row: Option<Vec<_>> = row.iter().copied().map(Number::real).collect();
                        Some(Number::List(row?.into()))
                    })
                    .collect();
                Number::List(rows?.into())
            }
            _ => return None,
        })
    }

    fn step(&mut self, e: &Expr) -> Option<Step> {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return None;
        }
        let e = bare(e);
        let syntax = self.lower.syntax;
        if let Some((helper, arguments)) = syntax.helper(e) {
            return self.helper(helper, &arguments);
        }
        if let Some((name, arguments)) = syntax.builtin(e).or_else(|| expand::additional_builtin(e))
        {
            return self.builtin(name, &arguments);
        }
        if let Some(of) = syntax.absolute(e.span) {
            return Some(Step::Magnitude(self.boxed(of)?));
        }
        if let Some(of) = syntax.squared(e.span) {
            return Some(Step::One(|x| x * x, self.boxed(of)?));
        }
        Some(match &e.kind {
            ExprKind::Real(own) => Step::Fixed(Number::real(own.value)?),
            ExprKind::Whole(own) => Step::Fixed(Number::Whole(*own)),
            ExprKind::Bool(own) => Step::Fixed(Number::Truth(*own)),
            ExprKind::Name(name) => {
                let declaration = syntax.declaration(name.span)?;
                if let Some(slot) = self.slots.get(&declaration) {
                    return Some(Step::Slot(*slot));
                }
                let lower = self.lower;
                let value = lower.expansion.local(declaration).or_else(|| {
                    let definition = lower.definitions.get(&declaration);
                    definition.map(|own| own.value.clone())
                })?;
                Step::Fixed(self.known(&value)?)
            }
            ExprKind::Unary(Unary::Minus, of) => Step::Minus(self.boxed(of)?),
            ExprKind::Unary(Unary::Not, of) => Step::Not(self.boxed(of)?),
            ExprKind::Binary {
                operator,
                left,
                right,
                ..
            } => Step::Both(*operator, self.all([left, right])?),
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => Step::If(Box::new([
                self.step(condition)?,
                self.block(then)?,
                self.block(otherwise.as_ref()?)?,
            ])),
            ExprKind::Block(block) => self.block(block)?,
            ExprKind::For(step) => self.unrolled(step)?,
            ExprKind::List(all) | ExprKind::Tuple(all) => {
                Step::List(all.iter().map(|e| self.step(e)).collect::<Option<_>>()?)
            }
            ExprKind::Index { target, index } => Step::Index(self.all([target, index])?),
            ExprKind::Field { target, name } => {
                if syntax.signature(e).is_some() {
                    return None;
                }
                Step::Field(self.boxed(target)?, name.text.clone())
            }
            ExprKind::Call { arguments, name } => {
                if let Some(fields) = syntax.record_fields(e.span) {
                    let fields = fields.iter().cloned().zip(arguments);
                    let fields = fields.map(|(name, own)| Some((name, self.step(&own.value)?)));
                    return Some(Step::Record(fields.collect::<Option<_>>()?));
                }
                match (&*name.text, &arguments[..]) {
                    ("Ok", [own]) => self.step(&own.value)?,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    fn helper(&mut self, helper: &Function, arguments: &[&Expr]) -> Option<Step> {
        if self.helpers.len() >= MOST_HELPERS || self.helpers.contains(&helper.name.span) {
            return None;
        }
        let values: Vec<_> = arguments
            .iter()
            .map(|e| self.step(e))
            .collect::<Option<_>>()?;
        let given = helper
            .parameters
            .iter()
            .zip(values)
            .map(|(own, value)| (Slots::One(self.slot(own.name.span)), value))
            .collect();
        self.helpers.push(helper.name.span);
        let body = self.block(&helper.body);
        self.helpers.pop();
        Some(Step::Helper(Box::new(Step::Block(given, Box::new(body?)))))
    }

    fn block(&mut self, block: &Block) -> Option<Step> {
        let mut steps = Vec::with_capacity(block.statements.len());
        for statement in &block.statements {
            let Statement::Let(binding) = statement else {
                return None;
            };
            let value = self.step(&binding.value)?;
            steps.push((self.target(&binding.target), value));
        }
        let result = self.boxed(block.result.as_ref()?)?;
        Some(Step::Block(steps, result))
    }

    fn unrolled(&mut self, step: &For) -> Option<Step> {
        let source = match &step.source {
            Series::Range { from, to, with_end } => {
                Source::Range(self.step(from)?, self.step(to)?, *with_end)
            }
            Series::List(list) => Source::List(self.step(list)?),
        };
        let start = match &step.state {
            Some((name, start)) => Some((name.span, self.step(start)?)),
            None => None,
        };
        let target = self.target(&step.target);
        let state = start.map(|(name, start)| (self.slot(name), start));
        Some(Step::For(Box::new(Loop {
            source,
            target,
            guard: match &step.guard {
                Some(guard) => Some(self.step(guard)?),
                None => None,
            },
            state,
            body: self.block(&step.body)?,
        })))
    }

    fn builtin(&mut self, name: &str, arguments: &[&Expr]) -> Option<Step> {
        let one: Option<fn(f64) -> f64> = match name {
            "sin" => Some(|x| Angle::degrees(x).sin()),
            "cos" => Some(|x| Angle::degrees(x).cos()),
            "tan" => Some(|x| Angle::degrees(x).tan()),
            "radians" => Some(|x| Angle::degrees(x).radians()),
            "asin" => Some(|x| asin(x).to_degrees()),
            "acos" => Some(|x| acos(x).to_degrees()),
            "atan" => Some(|x| atan(x).to_degrees()),
            "sqrt" => Some(f64::sqrt),
            "squared" => Some(|x| x * x),
            "cubed" => Some(|x| x * x * x),
            "exp" => Some(exp),
            "ln" => Some(ln),
            _ => None,
        };
        let two: Option<fn(f64, f64) -> f64> = match name {
            "hypot" => Some(hypot),
            "atan2" => Some(|y, x| atan2(y, x).to_degrees()),
            "pow" => Some(pow),
            _ => None,
        };
        let to_whole: Option<fn(f64) -> f64> = match name {
            "floor" => Some(f64::floor),
            "ceil" => Some(f64::ceil),
            "round" => Some(f64::round),
            _ => None,
        };
        Some(match *arguments {
            [of] => {
                let of = self.boxed(of)?;
                match name {
                    "abs" => Step::Magnitude(of),
                    "len" => Step::Count(of),
                    "reversed" => Step::Reversed(of),
                    "flat" => Step::Flat(of),
                    _ => match (one, to_whole) {
                        (Some(step), _) => Step::One(step, of),
                        (_, Some(step)) => Step::ToWhole(step, of),
                        _ => return None,
                    },
                }
            }
            [a, b] => {
                let both = self.all([a, b])?;
                match name {
                    "min" => Step::Least(both),
                    "max" => Step::Most(both),
                    "div" => Step::HowOften(both),
                    "concat" => Step::Concat(both),
                    _ => Step::Two(two?, both),
                }
            }
            [a, b, c] if name == "clamp" => Step::Clamp(self.all([a, b, c])?),
            _ => return None,
        })
    }
}

struct Run {
    slots: Vec<Number>,
    /// Calls and rounds of loops, as in a run of the model
    rounds: u64,
    elements: u64,
}

fn both(op: Binary, a: &Number, b: &Number) -> Option<Number> {
    if let (Number::Truth(a), Number::Truth(b)) = (a, b) {
        return expand::compare(a, op, b).map(Number::Truth);
    }
    if let (Number::Whole(a), Number::Whole(b)) = (a, b)
        && op != Binary::Divide
    {
        return match op {
            Binary::Add => Number::whole(a.checked_add(*b)?),
            Binary::Subtract => Number::whole(a.checked_sub(*b)?),
            Binary::Multiply => Number::whole(a.checked_mul(*b)?),
            Binary::Remainder => Number::whole(a.checked_rem_euclid(*b)?),
            _ => expand::compare(a, op, b).map(Number::Truth),
        };
    }
    let (a, b) = (a.get()?, b.get()?);
    match op {
        Binary::Add => Number::real(a.get() + b.get()),
        Binary::Subtract => Number::real(a.get() - b.get()),
        Binary::Multiply => Number::real(a.get() * b.get()),
        Binary::Divide => Number::real(a.get() / b.get()),
        Binary::Remainder => Some(Number::Real(a.remainder(b, Span::default()).ok()?)),
        _ => expand::compare(&a, op, &b).map(Number::Truth),
    }
}

fn is_less(a: &Number, b: &Number) -> Option<bool> {
    both(Binary::Less, a, b)?.truth()
}

impl Run {
    fn round(&mut self) -> Option<()> {
        self.rounds = self.rounds.checked_sub(1)?;
        Some(())
    }

    fn made(&mut self, items: Vec<Number>) -> Option<Number> {
        self.elements = self.elements.checked_sub(items.len() as u64)?;
        Some(Number::List(items.into()))
    }

    fn fill(&mut self, slots: &Slots, value: Number) -> Option<()> {
        match slots {
            Slots::One(slot) => self.slots[*slot] = value,
            Slots::Parts(all) => {
                let parts = value.list()?;
                if parts.len() != all.len() {
                    return None;
                }
                for (slot, part) in all.iter().zip(parts.iter()) {
                    self.slots[*slot] = part.clone();
                }
            }
        }
        Some(())
    }

    fn all<const N: usize>(&mut self, steps: &[Step; N]) -> Option<[Number; N]> {
        let mut values = [const { Number::Whole(0) }; N];
        for (value, step) in values.iter_mut().zip(steps) {
            *value = self.value(step)?;
        }
        Some(values)
    }

    fn value(&mut self, step: &Step) -> Option<Number> {
        match step {
            Step::Fixed(own) => Some(own.clone()),
            Step::Slot(slot) => Some(self.slots[*slot].clone()),
            Step::One(step, of) => Number::real(step(self.value(of)?.get()?.get())),
            Step::Two(step, both) => {
                let [a, b] = self.all(both)?;
                Number::real(step(a.get()?.get(), b.get()?.get()))
            }
            Step::ToWhole(step, of) => match self.value(of)? {
                Number::Whole(own) => Some(Number::Whole(own)),
                own => {
                    let value = step(own.get()?.get());
                    let is_small = value.abs() <= crate::lexer::MOST_INT as f64;
                    is_small.then_some(Number::Whole(value as i64))
                }
            },
            Step::Magnitude(of) => match self.value(of)? {
                Number::Whole(own) => Number::whole(own.checked_abs()?),
                own => Some(Number::Real(own.get()?.abs())),
            },
            Step::Least(both) => {
                let [a, b] = self.all(both)?;
                Some(if is_less(&b, &a)? { b } else { a })
            }
            Step::Most(both) => {
                let [a, b] = self.all(both)?;
                Some(if is_less(&a, &b)? { b } else { a })
            }
            Step::Clamp(all) => {
                let [own, low, high] = self.all(all)?;
                if is_less(&high, &low)? {
                    return None;
                }
                Some(if is_less(&own, &low)? {
                    low
                } else if is_less(&high, &own)? {
                    high
                } else {
                    own
                })
            }
            Step::HowOften(both) => {
                let [a, b] = self.all(both)?;
                Number::whole(a.count()?.checked_div_euclid(b.count()?)?)
            }
            Step::Minus(of) => match self.value(of)? {
                Number::Whole(own) => Number::whole(own.checked_neg()?),
                own => Some(Number::Real(-own.get()?)),
            },
            Step::Not(of) => Some(Number::Truth(!self.value(of)?.truth()?)),
            Step::Both(op @ (Binary::And | Binary::Or), sides) => {
                let [left, right] = &**sides;
                let decides = *op == Binary::Or;
                if self.value(left)?.truth()? == decides {
                    return Some(Number::Truth(decides));
                }
                Some(Number::Truth(self.value(right)?.truth()?))
            }
            Step::Both(op, sides) => {
                let [a, b] = self.all(sides)?;
                both(*op, &a, &b)
            }
            Step::If(all) => {
                let [condition, then, otherwise] = &**all;
                let is_taken = self.value(condition)?.truth()?;
                self.value(if is_taken { then } else { otherwise })
            }
            Step::Block(steps, result) => {
                for (slots, step) in steps {
                    let value = self.value(step)?;
                    self.fill(slots, value)?;
                }
                self.value(result)
            }
            Step::Helper(body) => {
                self.round()?;
                self.value(body)
            }
            Step::For(own) => self.unrolled(own),
            Step::List(all) => {
                let items = all.iter().map(|step| self.value(step));
                let items = items.collect::<Option<_>>()?;
                self.made(items)
            }
            Step::Record(fields) => {
                let fields: Option<Vec<_>> = fields
                    .iter()
                    .map(|(name, step)| Some((name.clone(), self.value(step)?)))
                    .collect();
                Some(Number::Record(fields?.into()))
            }
            Step::Index(both) => {
                let [list, index] = self.all(both)?;
                let index = usize::try_from(index.count()?).ok()?;
                list.list()?.get(index).cloned()
            }
            Step::Field(of, name) => match self.value(of)? {
                Number::Record(fields) => {
                    let field = fields.iter().find(|(own, _)| own == name);
                    field.map(|(_, value)| value.clone())
                }
                Number::List(parts) => {
                    let axis = ["x", "y", "z"].iter().position(|own| *own == &**name)?;
                    parts.get(axis).cloned()
                }
                _ => None,
            },
            Step::Count(of) => Some(Number::Whole(self.value(of)?.list()?.len() as i64)),
            Step::Reversed(of) => {
                let items = self.value(of)?.list()?.iter().rev().cloned().collect();
                self.made(items)
            }
            Step::Concat(both) => {
                let [a, b] = self.all(both)?;
                self.made(a.list()?.iter().chain(b.list()?.iter()).cloned().collect())
            }
            Step::Flat(of) => {
                let mut items = vec![];
                for list in self.value(of)?.list()?.iter() {
                    items.extend(list.list()?.iter().cloned());
                }
                self.made(items)
            }
        }
    }

    fn unrolled(&mut self, own: &Loop) -> Option<Number> {
        let values: Box<dyn Iterator<Item = Number>> = match &own.source {
            Source::Range(from, to, with_end) => {
                let (from, to) = (self.value(from)?.count()?, self.value(to)?.count()?);
                let end = to.checked_add(i64::from(*with_end))?;
                Box::new((from..end).map(Number::Whole))
            }
            Source::List(list) => {
                let items = self.value(list)?.list()?.clone();
                Box::new((0..items.len()).map(move |i| items[i].clone()))
            }
        };
        if let Some((slot, start)) = &own.state {
            self.slots[*slot] = self.value(start)?;
        }
        let mut items = vec![];
        for value in values {
            self.round()?;
            self.fill(&own.target, value)?;
            if let Some(guard) = &own.guard
                && !self.value(guard)?.truth()?
            {
                continue;
            }
            let made = self.value(&own.body)?;
            match &own.state {
                Some((slot, _)) => self.slots[*slot] = made,
                None => items.push(made),
            }
        }
        match &own.state {
            Some((slot, _)) => Some(self.slots[*slot].clone()),
            None => self.made(items),
        }
    }
}
