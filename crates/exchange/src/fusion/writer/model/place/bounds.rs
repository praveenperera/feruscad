//! Bounds for a formula, preserving correlations between repeated terms.

use super::{Extreme, Formula, Function, Shift, Sign, SizeId};
use std::ops::RangeInclusive;

impl Shift {
    /// Enclose the length over inclusive size ranges. Missing declarations allow
    /// any finite value. A singularity or an unsupported operation gives no proof.
    pub fn bounds(
        &self,
        declared: impl Fn(SizeId) -> Option<RangeInclusive<f64>>,
    ) -> Option<[f64; 2]> {
        let Some(formula) = self.formula() else {
            return Some([0.0; 2]);
        };
        let Interval(lo, hi) = Linear::of(formula, &declared)?.range;
        Some([lo, hi])
    }
}

#[derive(Clone, Copy)]
struct Interval(f64, f64);

impl Interval {
    fn new(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self(lo, hi))
    }

    fn negative(self) -> Self {
        Self(-self.1, -self.0)
    }

    fn both(self, sign: Sign, other: Self) -> Option<Self> {
        let Self(a, b) = self;
        let Self(c, d) = other;
        let corners = |values: [f64; 4]| {
            let lo = values.into_iter().fold(f64::INFINITY, f64::min);
            let hi = values.into_iter().fold(f64::NEG_INFINITY, f64::max);
            (lo, hi)
        };
        let (lo, hi) = match sign {
            Sign::Plus if a == b && c == d && a == -c => return Some(Self(0.0, 0.0)),
            Sign::Plus => (a + c, b + d),
            Sign::Minus => (a - d, b - c),
            Sign::Times => corners([a * c, a * d, b * c, b * d]),
            Sign::Over if c > 0.0 || d < 0.0 => corners([a / c, a / d, b / c, b / d]),
            Sign::Over => return None,
        };
        Self::new(lo.next_down(), hi.next_up())
    }
}

struct Term<'a> {
    formula: &'a Formula,
    range: Interval,
    coefficient: Interval,
}

/// The offset includes error from evaluating the original expression tree.
/// Coefficients are intervals too, so even cancellation after inexact scaling
/// never discards a small residual on the strength of a tolerance.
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
                coefficient: Interval(1.0, 1.0),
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
                let limits = declared(*id).unwrap_or(f64::MIN..=f64::MAX);
                let range = Interval::new(*limits.start(), *limits.end())?;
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
            term.coefficient = term.coefficient.negative();
        }
        self
    }

    fn plus(mut self, other: Self) -> Option<Self> {
        self.offset = self.offset.both(Sign::Plus, other.offset)?;
        for term in other.terms {
            if let Some(own) = self.terms.iter_mut().find(|t| t.formula == term.formula) {
                own.coefficient = own.coefficient.both(Sign::Plus, term.coefficient)?;
            } else {
                self.terms.push(term);
            }
        }
        Some(self)
    }

    fn scale(mut self, sign: Sign, factor: Interval) -> Option<Self> {
        self.offset = self.offset.both(sign, factor)?;
        for term in &mut self.terms {
            term.coefficient = term.coefficient.both(sign, factor)?;
        }
        Some(self)
    }

    fn rounded(mut self, natural: Interval) -> Option<Self> {
        // One ulp at the largest possible magnitude covers this operation's
        // rounding, including subnormal results. Keep it even if terms cancel.
        let peak = natural.0.abs().max(natural.1.abs());
        let error = peak.next_up() - peak;
        self.offset = self.offset.both(Sign::Plus, Interval(-error, error))?;
        let mut total = self.offset;
        for term in &self.terms {
            let part = term.coefficient.both(Sign::Times, term.range)?;
            total = total.both(Sign::Plus, part)?;
        }
        // Both enclosures must hold. The ordinary one can be tighter, e.g.
        // when dividing a small positive length by a wide positive range.
        self.range = Interval::new(total.0.max(natural.0), total.1.min(natural.1))?;
        Some(self)
    }
}
