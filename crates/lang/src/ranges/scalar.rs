//! Interval evaluation of conditions and dimensional requirements in the checked model

mod calls;
mod geometry;
pub(crate) use geometry::Boolean;

use calls::{Call, Part, Requirement};
use feruscad::Printer;
use geometry::{Bounds, Point, Profile, Shape, Transform};

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use feruscad::ranges::{GuardBound, GuardVerdict, InputDomain, Region};

use crate::lexer::MOST_INT;
use crate::machine::Real;
use crate::source::{Source, Span};
use crate::syntax::{Binary, Binding, Expr, ExprKind, Function, Statement, Target, Unary};
use crate::types::Type;

pub(crate) struct Builtin {
    pub name: &'static str,
    pub signature: &'static str,
    pub arguments: Vec<Span>,
}

pub(crate) struct ResolvedCall {
    pub signature: String,
    pub name: &'static str,
    pub slots: Vec<Option<usize>>,
}

#[derive(Default)]
pub(crate) struct ScalarSyntax {
    calls: BTreeMap<Span, Call>,
    // Capture uses the same overload and argument resolution as interval evaluation.
    pub capture: Option<BTreeMap<Span, ResolvedCall>>,
    pub records: BTreeMap<Span, Vec<Rc<str>>>,
    pub helpers: BTreeMap<Span, (Rc<Function>, Vec<usize>)>,
    pub builtins: BTreeMap<Span, Builtin>,
    pub reads: BTreeMap<u32, Span>,
    pub rules: Vec<Expr>,
    pub zeros: BTreeMap<Span, feruscad_units::Quantity>,
    pub build: Option<Rc<Function>>,
    pub globals: Vec<Rc<Binding>>,
    pub real_bindings: BTreeSet<Span>,
    pub divisor_checks: BTreeSet<Span>,
    pub guards: BTreeMap<Span, Expr>,
    /// The values of core functions that run whenever the call does
    pub always: BTreeSet<Span>,
    pub math: BTreeMap<Span, (Math, Expr)>,
}

#[derive(Clone, Copy)]
pub(crate) enum Math {
    Abs,
    Squared,
}

impl ScalarSyntax {
    pub(crate) fn read(&mut self, use_site: Span, declaration: Span) {
        if self.capture.is_some() {
            self.reads.insert(use_site.start, declaration);
        }
    }

    pub(crate) fn for_capture() -> Self {
        Self {
            capture: Some(Default::default()),
            ..Self::default()
        }
    }

    pub(crate) fn binding(&mut self, value: &Expr, ty: &Type) {
        if matches!(ty, Type::Quantity(_)) {
            self.real_bindings.insert(value.span);
        }
    }

    pub(super) fn bounds(
        &self,
        source: &Source,
        region: &Region,
        printer: &Printer,
        triangles: usize,
    ) -> Vec<GuardBound> {
        // a list or one of its items can be opaque even when other items have proofs
        let mut requirements: BTreeMap<_, _> = self
            .calls
            .iter()
            .filter(|(_, call)| call.is_requirement())
            .map(|(&span, _)| {
                (
                    span,
                    Err(Issue::Limit(
                        "only requirements in a directly returned design are supported",
                    )),
                )
            })
            .collect();
        if self.guards.is_empty() && self.divisor_checks.is_empty() && requirements.is_empty() {
            return Vec::new();
        }
        let mut env = Environment {
            syntax: self,
            printer,
            triangles,
            open_divisor: Cell::new(None),
            values: region
                .iter()
                .map(|(name, domain)| {
                    (
                        name.as_str(),
                        Value::of(domain).ok_or(Issue::Limit("the input has no numeric bounds")),
                    )
                })
                .collect(),
        };
        let mut open_divisors = BTreeSet::new();
        for binding in &self.globals {
            open_divisors.extend(env.bind(binding));
        }
        let mut answers = BTreeMap::new();
        if let Some(build) = &self.build {
            for statement in &build.body.statements {
                let value = match statement {
                    Statement::Let(binding) => &binding.value,
                    Statement::Do(value) => value,
                };
                // only a direct guard in build has its full environment here
                if let ExprKind::Try { value, .. } = &value.kind
                    && let Some(condition) = self.guards.get(&value.span)
                {
                    let result = env.eval(condition).and_then(Value::truth);
                    answers.insert(value.span, verdict(result, source));
                }
                if let Statement::Let(binding) = statement {
                    open_divisors.extend(env.bind(binding));
                }
            }
            if let Some(result) = &build.body.result
                && !requirements.is_empty()
            {
                env.resolve_requirements(result, &mut requirements);
            }
        }
        self.guards
            .iter()
            .map(|(span, condition)| GuardBound {
                line: source.place(condition.span.start).line,
                condition: source.slice(condition.span).to_string(),
                verdict: answers.remove(span).unwrap_or_else(|| {
                    GuardVerdict::Open("only direct guards in build are supported".into())
                }),
            })
            .chain(requirements.into_iter().map(|(span, result)| GuardBound {
                line: source.place(span.start).line,
                condition: source.slice(span).to_owned(),
                verdict: verdict(result, source),
            }))
            .chain(open_divisors.into_iter().map(|span| GuardBound {
                line: source.place(span.start).line,
                condition: source.slice(span).to_string(),
                verdict: GuardVerdict::Open(
                    "the divisor is unknown, can be zero, or the result may overflow".into(),
                ),
            }))
            .collect()
    }
}

/// The closed hull is used even at an excluded edge, which can only weaken a bound.
#[derive(Clone, Copy, Debug)]
struct Interval {
    low: f64,
    high: f64,
}

impl Interval {
    const fn point(value: f64) -> Self {
        Self {
            low: value,
            high: value,
        }
    }

    fn rounded(low: f64, high: f64) -> Option<Self> {
        let (low, high) = (low.next_down(), high.next_up());
        (low.is_finite() && high.is_finite()).then_some(Self { low, high })
    }

    fn contains_zero(self) -> bool {
        self.low <= 0.0 && self.high >= 0.0
    }

    fn valid_divisor(self) -> bool {
        self.low.is_finite() && self.high.is_finite() && !self.contains_zero()
    }

    fn arithmetic(self, op: Binary, other: Self) -> Option<Self> {
        match op {
            Binary::Add => Self::rounded(self.low + other.low, self.high + other.high),
            Binary::Subtract => Self::rounded(self.low - other.high, self.high - other.low),
            Binary::Multiply => self.corners(other, |a, b| a * b),
            Binary::Divide if other.valid_divisor() => self.corners(other, |a, b| a / b),
            _ => None,
        }
    }

    fn corners(self, other: Self, apply: impl Fn(f64, f64) -> f64) -> Option<Self> {
        let corners = [
            apply(self.low, other.low),
            apply(self.low, other.high),
            apply(self.high, other.low),
            apply(self.high, other.high),
        ];
        if corners.iter().any(|value| !value.is_finite()) {
            return None;
        }
        let low = corners.into_iter().fold(f64::INFINITY, f64::min);
        let high = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
        Self::rounded(low, high)
    }

    fn abs(self) -> Self {
        let a = self.low.abs();
        let b = self.high.abs();
        Self {
            low: if self.contains_zero() { 0.0 } else { a.min(b) },
            high: a.max(b),
        }
    }
}

#[derive(Clone, Copy)]
enum Truth {
    Yes,
    No,
    Either,
}

impl From<bool> for Truth {
    fn from(value: bool) -> Self {
        if value { Self::Yes } else { Self::No }
    }
}

impl Truth {
    fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Either => Self::Either,
        }
    }

    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::No, _) | (_, Self::No) => Self::No,
            (Self::Yes, own) | (own, Self::Yes) => own,
            _ => Self::Either,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Issue {
    Unsupported(Span),
    Limit(&'static str),
}

type Estimate<T> = Result<T, Issue>;

fn verdict(result: Estimate<Truth>, source: &Source) -> GuardVerdict {
    match result {
        Ok(Truth::Yes) => GuardVerdict::Holds,
        Ok(Truth::No) => GuardVerdict::Violates,
        Ok(Truth::Either) => GuardVerdict::Mixed,
        Err(Issue::Unsupported(span)) => {
            GuardVerdict::Open(format!("no interval rule for `{}`", source.slice(span)))
        }
        Err(Issue::Limit(why)) => GuardVerdict::Open(why.into()),
    }
}

#[derive(Clone)]
enum Value {
    Point(Point),
    Bounds(Rc<Bounds>),
    Shape(Rc<Shape>),
    Profile(Profile),
    Transform(Transform),
    Direction(usize),
    Plane(usize),
    Printer,
    Part(Rc<Part>),
    Requirement(Requirement),
    List(Rc<[Estimate<Value>]>),
    Real(Interval),
    Whole(i64),
    Truth(Truth),
}

impl Value {
    fn of(domain: &InputDomain) -> Option<Self> {
        match domain {
            InputDomain::Continuous { low, high, .. } => Some(Self::Real(Interval {
                low: low.value,
                high: high.value,
            })),
            InputDomain::Whole { low, high } if low == high => Some(Self::Whole(*low)),
            InputDomain::Truth(values) if values.len() == 1 => Some(Self::Truth(values[0].into())),
            _ => None,
        }
    }

    fn real(self) -> Option<Interval> {
        match self {
            Self::Real(bounds) => Some(bounds),
            Self::Whole(value) => Some(Interval::point(Real::from(value).get())),
            _ => None,
        }
    }

    fn truth(self) -> Estimate<Truth> {
        match self {
            Self::Truth(value) => Ok(value),
            _ => Err(Issue::Limit("expected a bounded condition")),
        }
    }

    fn whole(value: i64) -> Option<Self> {
        (-MOST_INT..=MOST_INT)
            .contains(&value)
            .then_some(Self::Whole(value))
    }

    fn unary(self, op: Unary) -> Option<Self> {
        match (op, self) {
            (Unary::Minus, Self::Point(p)) => Some(Self::Point(p.map(|v| -v))),
            (Unary::Minus, Self::Whole(value)) => Self::whole(-value),
            (Unary::Minus, Self::Real(Interval { low, high })) => Some(Self::Real(Interval {
                low: -high,
                high: -low,
            })),
            (Unary::Not, Self::Truth(value)) => Some(Self::Truth(value.not())),
            _ => None,
        }
    }

    fn math(self, op: Math) -> Option<Self> {
        match (op, self) {
            (Math::Abs, Self::Whole(value)) => Self::whole(value.abs()),
            (Math::Abs, own) => Some(Self::Real(own.real()?.abs())),
            (Math::Squared, own) => {
                let Interval { low, high } = own.real()?.abs();
                Some(Self::Real(Interval::rounded(low * low, high * high)?))
            }
        }
    }

    fn binary(self, op: Binary, other: Self) -> Option<Self> {
        let truth = match (self, other) {
            (Self::Direction(axis), length) | (length, Self::Direction(axis))
                if op == Binary::Multiply =>
            {
                let mut p = [Interval::point(0.0); 3];
                p[axis] = length.real()?.geometric().ok()?;
                return Some(Self::Point(p));
            }
            (Self::Point(a), Self::Point(b)) => {
                let [x, y, z] = [0, 1, 2].map(|i| a[i].arithmetic(op, b[i])?.geometric().ok());
                return Some(Self::Point([x?, y?, z?]));
            }
            (Self::Point(p), factor) | (factor, Self::Point(p))
                if matches!(op, Binary::Multiply | Binary::Divide) =>
            {
                let by = factor.real()?;
                let [x, y, z] = p.map(|v| v.arithmetic(op, by)?.geometric().ok());
                return Some(Self::Point([x?, y?, z?]));
            }
            (Self::Truth(a), Self::Truth(b)) => match (a, b) {
                (Truth::Yes | Truth::No, Truth::Yes | Truth::No) => compare(
                    op,
                    matches!(a, Truth::Yes),
                    matches!(a, Truth::Yes),
                    matches!(b, Truth::Yes),
                    matches!(b, Truth::Yes),
                )?,
                _ => Truth::Either,
            },
            (Self::Whole(a), Self::Whole(b)) if op != Binary::Divide => match op {
                Binary::Add => return Self::whole(a.checked_add(b)?),
                Binary::Subtract => return Self::whole(a.checked_sub(b)?),
                Binary::Multiply => return Self::whole(a.checked_mul(b)?),
                Binary::Remainder => return Self::whole(a.checked_rem_euclid(b)?),
                _ => compare(op, a, a, b, b)?,
            },
            (left, right) => {
                let (a, b) = (left.real()?, right.real()?);
                if matches!(
                    op,
                    Binary::Add | Binary::Subtract | Binary::Multiply | Binary::Divide
                ) {
                    return Some(Self::Real(a.arithmetic(op, b)?));
                }
                compare(op, a.low, a.high, b.low, b.high)?
            }
        };
        Some(Self::Truth(truth))
    }
}

fn compare<T: PartialOrd>(
    op: Binary,
    low: T,
    high: T,
    other_low: T,
    other_high: T,
) -> Option<Truth> {
    let (yes, no) = match op {
        Binary::Less => (high < other_low, low >= other_high),
        Binary::AtMost => (high <= other_low, low > other_high),
        Binary::More => (low > other_high, high <= other_low),
        Binary::AtLeast => (low >= other_high, high < other_low),
        Binary::Equal | Binary::NotEqual => {
            let same = low == high && other_low == other_high && low == other_low;
            let apart = high < other_low || low > other_high;
            if op == Binary::Equal {
                (same, apart)
            } else {
                (apart, same)
            }
        }
        _ => return None,
    };
    Some(if yes {
        Truth::Yes
    } else if no {
        Truth::No
    } else {
        Truth::Either
    })
}

struct Environment<'a> {
    syntax: &'a ScalarSyntax,
    printer: &'a Printer,
    triangles: usize,
    values: BTreeMap<&'a str, Estimate<Value>>,
    open_divisor: Cell<Option<Span>>,
}

impl<'a> Environment<'a> {
    fn bind(&mut self, binding: &'a Binding) -> Option<Span> {
        self.open_divisor.set(None);
        let mut value = self.eval(&binding.value);
        match &binding.target {
            Target::Name(name) => {
                if self.syntax.real_bindings.contains(&binding.value.span) {
                    value = value.and_then(|v| {
                        v.real()
                            .map(Value::Real)
                            .ok_or(Issue::Unsupported(binding.value.span))
                    });
                }
                self.values.insert(&name.text, value);
            }
            Target::Parts(names, _) => {
                for name in names {
                    self.values
                        .insert(&name.text, Err(Issue::Unsupported(binding.value.span)));
                }
            }
        }
        self.open_divisor.take()
    }

    fn eval(&self, expr: &Expr) -> Estimate<Value> {
        let unknown = Issue::Unsupported(expr.span);
        if let Some((op, input)) = self.syntax.math.get(&expr.span) {
            return self.eval(input)?.math(*op).ok_or(unknown);
        }
        if let Some(call) = self.syntax.calls.get(&expr.span) {
            return self.geometry(expr, call);
        }
        match &expr.kind {
            ExprKind::Real(value) => Ok(Value::Real(Interval::point(value.value))),
            ExprKind::Whole(value) => Value::whole(*value).ok_or(unknown),
            ExprKind::Bool(value) => Ok(Value::Truth((*value).into())),
            ExprKind::Name(name) => self
                .values
                .get(&*name.text)
                .cloned()
                .unwrap_or_else(|| Value::constant(&name.text).ok_or(unknown)),
            ExprKind::Try { value, .. } => self.eval(value),
            ExprKind::Tuple(values) => {
                let mut point = [Interval::point(0.0); 3];
                if !(2..=3).contains(&values.len()) {
                    return Err(unknown);
                }
                for (v, slot) in values.iter().zip(&mut point) {
                    *slot = self.eval(v)?.real().ok_or(unknown)?.geometric()?;
                }
                Ok(Value::Point(point))
            }
            ExprKind::List(values) => {
                Ok(Value::List(values.iter().map(|v| self.eval(v)).collect()))
            }
            ExprKind::Field { target, name } => {
                let Value::Point(p) = self.eval(target)? else {
                    return Err(unknown);
                };
                let i = match &*name.text {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    _ => return Err(unknown),
                };
                Ok(Value::Real(p[i]))
            }
            ExprKind::Unary(op, value) => self.eval(value)?.unary(*op).ok_or(unknown),
            ExprKind::Binary {
                operator,
                left,
                right,
                ..
            } => {
                let a = self.eval(left);
                match operator {
                    Binary::And | Binary::Or => {
                        let is_or = *operator == Binary::Or;
                        let a = a.and_then(Value::truth);
                        let a = if is_or { a.map(Truth::not) } else { a };
                        let answer = if matches!(a, Ok(Truth::No)) {
                            Truth::No
                        } else {
                            // the right side may still run when the left is unknown
                            let b = self.eval(right)?.truth()?;
                            a?.and(if is_or { b.not() } else { b })
                        };
                        Ok(Value::Truth(if is_or { answer.not() } else { answer }))
                    }
                    _ => {
                        let b = self.eval(right);
                        let valid = b
                            .clone()
                            .ok()
                            .and_then(Value::real)
                            .is_some_and(Interval::valid_divisor);
                        let known = a.is_ok();
                        let result = a.and_then(|a| a.binary(*operator, b?).ok_or(unknown));
                        if self.open_divisor.get().is_none()
                            && self.syntax.divisor_checks.contains(&expr.span)
                            && (!valid || (*operator == Binary::Divide && known && result.is_err()))
                        {
                            self.open_divisor.set(Some(expr.span));
                        }
                        result
                    }
                }
            }
            _ => Err(unknown),
        }
    }
}
