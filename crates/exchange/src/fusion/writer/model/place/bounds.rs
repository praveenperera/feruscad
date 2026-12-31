//! Bounds for a formula, preserving correlations between repeated terms.

use super::{Extreme, Formula, Function, Shift, Sign, SizeId};
use std::{cell::RefCell, collections::BTreeMap, ops::RangeInclusive, rc::Rc};

/// All placements in a translation share the declarations as parameters are lowered.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Declarations(Rc<RefCell<BTreeMap<SizeId, RangeInclusive<f64>>>>);

impl Declarations {
    pub(in super::super) fn restrict(&self, id: SizeId, bounds: RangeInclusive<f64>) {
        self.0
            .borrow_mut()
            .entry(id)
            .and_modify(|old| {
                *old = old.start().max(*bounds.start())..=old.end().min(*bounds.end());
            })
            .or_insert(bounds);
    }

    pub(super) fn get(&self, id: SizeId) -> Option<RangeInclusive<f64>> {
        self.0.borrow().get(&id).cloned()
    }
}

impl Shift {
    /// Bounds enclose real arithmetic and this crate's `f64` evaluation in mm.
    /// Outward rounding can widen a bound by a few ulps, about 1e-13 mm at 1 m.
    /// Fusion's unit scaling and evaluation order may differ.
    ///
    /// Enclose the length over inclusive size ranges. Missing declarations allow
    /// any finite value. A singularity or an unsupported operation gives no proof.
    pub(super) fn bounds(
        &self,
        declared: impl Fn(SizeId) -> Option<RangeInclusive<f64>>,
    ) -> Option<[f64; 2]> {
        let Some(formula) = self.formula() else {
            return Some([0.0; 2]);
        };
        let Interval(lo, hi) = Linear::of(formula, &declared)?.range;
        Some([lo, hi])
    }

    // A rounded sum with a nonnegative increment cannot fall below its
    // finite base. This proves only the sign of the final difference, never
    // a finite interval or a strictly positive gap.
    pub(super) fn ordered_difference(
        &self,
        declared: &impl Fn(SizeId) -> Option<RangeInclusive<f64>>,
    ) -> bool {
        let Some(Formula::Both(left, Sign::Minus, right)) = self.formula() else {
            return false;
        };
        let raised = base_before_offset(left, Sign::Plus, declared);
        let lowered = base_before_offset(right, Sign::Minus, declared);
        if raised.is_none() && lowered.is_none() {
            return false;
        }
        let (a, b) = (raised.unwrap_or(left), lowered.unwrap_or(right));
        a == b && Linear::of(a, declared).is_some()
    }
}

fn base_before_offset<'a>(
    formula: &'a Formula,
    sign: Sign,
    declared: &impl Fn(SizeId) -> Option<RangeInclusive<f64>>,
) -> Option<&'a Formula> {
    let Formula::Both(base, op, by) = formula else {
        return None;
    };
    if *op != sign {
        return None;
    }
    let Formula::Size(id) = by.as_ref() else {
        return None;
    };
    let range = Interval::declared(declared(*id)?)?;
    (range.0 >= 0.0).then_some(base)
}

#[derive(Clone, Copy)]
struct Interval(f64, f64);

impl Interval {
    fn declared(limits: RangeInclusive<f64>) -> Option<Self> {
        let (lo, hi) = limits.into_inner();
        (lo <= hi && lo < f64::INFINITY && hi > f64::NEG_INFINITY).then_some(Self(lo, hi))
    }

    fn new(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self(lo, hi))
    }

    fn negative(self) -> Self {
        Self(-self.1, -self.0)
    }

    // Infinities denote open ends, never input values. Check for overflow at
    // the largest finite inputs separately from rounding the real endpoints.
    fn corner(a: f64, sign: Sign, b: f64) -> Option<Self> {
        let apply = |x: f64, y: f64| match sign {
            Sign::Plus => x + y,
            Sign::Minus => x - y,
            Sign::Times => x * y,
            Sign::Over => x / y,
        };
        // Zero times an arbitrarily large finite value is still exactly zero.
        if sign == Sign::Times && (a == 0.0 || b == 0.0) {
            return Some(Self(0.0, 0.0));
        }
        let value = apply(a, b);
        if value.is_nan() {
            return None;
        }
        if value.is_infinite() {
            let finite = |x: f64| x.clamp(f64::MIN, f64::MAX);
            return apply(finite(a), finite(b))
                .is_finite()
                .then_some(Self(value, value));
        }
        let exact = match sign {
            Sign::Plus | Sign::Minus => a == 0.0 || b == 0.0 || value == 0.0,
            Sign::Times => a.abs() == 1.0 || b.abs() == 1.0,
            Sign::Over => a == 0.0 || b.abs() == 1.0 || b.is_infinite(),
        };
        if exact {
            return Some(Self(value, value));
        }
        // Underflow can round a nonzero product or quotient to signed zero.
        // Round outward only on the side that can contain the real result.
        if value == 0.0 {
            return Some(if value.is_sign_negative() {
                Self(value.next_down(), 0.0)
            } else {
                Self(0.0, value.next_up())
            });
        }
        Some(Self(value.next_down(), value.next_up()))
    }

    fn both(self, sign: Sign, other: Self) -> Option<Self> {
        let Self(a, b) = self;
        let Self(c, d) = other;
        let endpoints = |x, y, u, v| {
            Some(Self(
                Self::corner(x, sign, y)?.0,
                Self::corner(u, sign, v)?.1,
            ))
        };
        match sign {
            Sign::Plus => endpoints(a, c, b, d),
            Sign::Minus => endpoints(a, d, b, c),
            Sign::Times => {
                let mut range = Self::corner(a, sign, c)?;
                for (x, y) in [(a, d), (b, c), (b, d)] {
                    let Self(lo, hi) = Self::corner(x, sign, y)?;
                    range = Self(range.0.min(lo), range.1.max(hi));
                }
                Some(range)
            }
            // Choose the extremal denominators directly to avoid infinity / infinity.
            Sign::Over if c > 0.0 => endpoints(
                a,
                if a < 0.0 { c } else { d },
                b,
                if b > 0.0 { c } else { d },
            ),
            Sign::Over if d < 0.0 => self.negative().both(sign, other.negative()),
            Sign::Over => None,
        }
    }
}

struct Term<'a> {
    formula: &'a Formula,
    range: Interval,
    coefficient: f64,
}

impl Term<'_> {
    // Keep a single symbolic coefficient. Enclose any discrepancy from
    // inexact scaling or addition in the offset before combining terms.
    fn update(&mut self, sign: Sign, factor: Interval, offset: &mut Interval) -> Option<()> {
        let current = Interval(self.coefficient, self.coefficient);
        let next = current.both(sign, factor)?;
        if !next.0.is_finite() || !next.1.is_finite() {
            return None;
        }
        self.coefficient = next.0.midpoint(next.1);
        if next.0 != next.1 {
            let residual = next.both(Sign::Minus, Interval(self.coefficient, self.coefficient))?;
            *offset = offset.both(Sign::Plus, residual.both(Sign::Times, self.range)?)?;
        }
        Some(())
    }
}

/// The offset includes error from evaluating the original expression tree.
struct Linear<'a> {
    offset: Interval,
    terms: Vec<Term<'a>>,
    range: Interval,
}

impl<'a> Linear<'a> {
    fn constant(value: f64) -> Self {
        let range = Interval(value, value);
        Self {
            offset: range,
            terms: Vec::new(),
            range,
        }
    }

    fn atom(formula: &'a Formula, range: Interval) -> Self {
        Self {
            offset: Interval(0.0, 0.0),
            terms: vec![Term {
                formula,
                range,
                coefficient: 1.0,
            }],
            range,
        }
    }

    fn of(
        formula: &'a Formula,
        declared: &impl Fn(SizeId) -> Option<RangeInclusive<f64>>,
    ) -> Option<Self> {
        match formula {
            Formula::Amount(_) => {
                let (value, _) = formula.value(&|_| unreachable!()).ok()?;
                Some(Self::constant(value))
            }
            Formula::Size(id) => {
                let range = match declared(*id) {
                    Some(limits) => Interval::declared(limits)?,
                    None => Interval(f64::NEG_INFINITY, f64::INFINITY),
                };
                Some(Self::atom(formula, range))
            }
            Formula::Negative(part) => Some(Self::of(part, declared)?.negative()),
            Formula::Of(Function::Abs, part) => {
                let Interval(lo, hi) = Self::of(part, declared)?.range;
                let range = Interval(lo.max(-hi).max(0.0), hi.max(-lo));
                Some(Self::atom(formula, range))
            }
            Formula::Of(..) => None,
            Formula::One(which, a, b) => {
                let Interval(al, ah) = Self::of(a, declared)?.range;
                let Interval(bl, bh) = Self::of(b, declared)?.range;
                let range = match which {
                    Extreme::Least => Interval(al.min(bl), ah.min(bh)),
                    Extreme::Most => Interval(al.max(bl), ah.max(bh)),
                };
                Some(Self::atom(formula, range))
            }
            Formula::Both(a, Sign::Minus, b) if a == b => {
                // Equal finite operands subtract exactly, even if independent
                // endpoint subtraction would overflow. Check the domain first.
                Self::of(a, declared)?;
                Some(Self::constant(0.0))
            }
            Formula::Both(a, sign, b) => {
                let a = Self::of(a, declared)?;
                let b = Self::of(b, declared)?;
                let range = a.range.both(*sign, b.range)?;
                let linear = match sign {
                    Sign::Plus => a.plus(b),
                    Sign::Minus => a.plus(b.negative()),
                    Sign::Times | Sign::Over if b.terms.is_empty() => a.scale(*sign, b.range),
                    Sign::Times if a.terms.is_empty() => b.scale(*sign, a.range),
                    _ => None,
                };
                // Nonlinear subexpressions still have ordinary interval bounds.
                Some(
                    linear
                        .and_then(|own| own.rounded(range))
                        .unwrap_or_else(|| Self::atom(formula, range)),
                )
            }
        }
    }

    fn negative(mut self) -> Self {
        self.range = self.range.negative();
        self.offset = self.offset.negative();
        for term in &mut self.terms {
            term.coefficient = -term.coefficient;
        }
        self
    }

    fn plus(mut self, other: Self) -> Option<Self> {
        self.offset = self.offset.both(Sign::Plus, other.offset)?;
        for term in other.terms {
            if let Some(own) = self.terms.iter_mut().find(|t| t.formula == term.formula) {
                let factor = Interval(term.coefficient, term.coefficient);
                own.update(Sign::Plus, factor, &mut self.offset)?;
            } else {
                self.terms.push(term);
            }
        }
        Some(self)
    }

    fn scale(mut self, sign: Sign, factor: Interval) -> Option<Self> {
        self.offset = self.offset.both(sign, factor)?;
        for term in &mut self.terms {
            term.update(sign, factor, &mut self.offset)?;
        }
        Some(self)
    }

    fn rounded(mut self, natural: Interval) -> Option<Self> {
        // One ulp at the largest possible magnitude covers this operation's
        // rounding, including subnormal results. Keep it even if terms cancel.
        let peak = natural.0.abs().max(natural.1.abs());
        if !peak.next_up().is_finite() {
            // There is no finite error budget. Keep the ordinary interval.
            return None;
        }
        let error = peak.next_up() - peak;
        self.offset = self.offset.both(Sign::Plus, Interval(-error, error))?;
        let mut total = self.offset;
        for term in &self.terms {
            if term.coefficient == 0.0 {
                continue;
            }
            let coefficient = Interval(term.coefficient, term.coefficient);
            let part = coefficient.both(Sign::Times, term.range)?;
            total = total.both(Sign::Plus, part)?;
        }
        // Both enclosures must hold. The ordinary one can be tighter, e.g.
        // when dividing a small positive length by a wide positive range.
        self.range = Interval::new(total.0.max(natural.0), total.1.min(natural.1))?;
        Some(self)
    }
}
