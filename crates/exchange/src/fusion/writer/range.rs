//! All values that a formula can take while its sizes stay within bounds
//!
//! Bounds are what the source declares. A size that it says nothing about can have any value, so
//! nothing here depends on how large a size is now

use std::ops::{Add, Div, Mul, Neg, RangeInclusive, Sub};

use super::formula::{Extreme, Function};

/// Bounds that hold every value, though not every value between them has to occur
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    low: f64,
    high: f64,
    /// Whether 0 never occurs, also when a bound is 0
    is_never_zero: bool,
}

/// The side of 0 on which a value always is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Above 0
    Above,
    /// Below 0
    Below,
}

impl Range {
    /// Bounds of something that can have any value
    pub const ANY: Self = Self {
        low: f64::NEG_INFINITY,
        high: f64::INFINITY,
        is_never_zero: false,
    };

    /// Any value above 0
    pub const ABOVE_ZERO: Self = Self {
        low: 0.0,
        high: f64::INFINITY,
        is_never_zero: true,
    };

    /// Any value that is not below 0
    pub const NOT_BELOW_ZERO: Self = Self {
        low: 0.0,
        high: f64::INFINITY,
        is_never_zero: false,
    };

    /// Any value but 0
    pub const NOT_ZERO: Self = Self {
        is_never_zero: true,
        ..Self::ANY
    };

    /// An angle in degrees above 0 and below 90
    pub const BELOW_A_RIGHT_ANGLE: Self = Self {
        high: 90.0,
        ..Self::ABOVE_ZERO
    };

    /// An angle in degrees above 0 and below 180
    pub const BELOW_HALF_A_TURN: Self = Self {
        high: 180.0,
        ..Self::ABOVE_ZERO
    };

    /// Some value or any larger one
    pub fn at_least(value: f64) -> Self {
        Self::between([value, f64::INFINITY])
    }

    /// One value
    pub fn point(value: f64) -> Self {
        Self::between([value, value])
    }

    /// The least bounds around some values, or any value if one of them is no number
    pub fn between<const N: usize>(ends: [f64; N]) -> Self {
        if ends.iter().any(|end| end.is_nan()) {
            return Self::ANY;
        }
        let low = ends.into_iter().fold(f64::INFINITY, f64::min);
        let high = ends.into_iter().fold(f64::NEG_INFINITY, f64::max);
        Self {
            low,
            high,
            is_never_zero: low > 0.0 || high < 0.0,
        }
    }

    /// The same bounds for a value that is never 0
    fn without_zero_if(self, is_never_zero: bool) -> Self {
        Self {
            is_never_zero: self.is_never_zero || is_never_zero,
            ..self
        }
    }

    /// The side of 0 on which every value is, or nothing when some can be 0 or on both sides
    pub fn side(self) -> Option<Side> {
        if !self.is_never_zero {
            None
        } else if self.low >= 0.0 {
            Some(Side::Above)
        } else if self.high <= 0.0 {
            Some(Side::Below)
        } else {
            None
        }
    }

    /// Whether no value is 0
    pub fn is_never_zero(self) -> bool {
        self.is_never_zero
    }

    /// Whether every value is below a limit
    pub fn is_below(self, limit: f64) -> bool {
        self.high < limit
    }

    /// Whether no value is below 0
    pub fn is_never_below_zero(self) -> bool {
        self.low >= 0.0
    }

    /// The values that both allow
    pub fn and(self, other: Self) -> Self {
        let (low, high) = (self.low.max(other.low), self.high.min(other.high));
        if low > high {
            // no edit reaches this
            return self;
        }
        Self::between([low, high]).without_zero_if(self.is_never_zero || other.is_never_zero)
    }

    /// Whether a value can occur
    pub fn holds(self, value: f64) -> bool {
        self.low <= value && value <= self.high && !(self.is_never_zero && value == 0.0)
    }

    fn is_within(self, low: f64, high: f64) -> bool {
        low <= self.low && self.high <= high
    }

    fn ends(self, of: impl Fn(f64) -> f64) -> Self {
        Self::between([of(self.low), of(self.high)])
    }

    /// The smaller or larger one of two values
    pub fn or(self, which: Extreme, other: Self) -> Self {
        let (of, wins): (fn(f64, f64) -> f64, _) = match which {
            Extreme::Least => (f64::min, Side::Below),
            Extreme::Most => (f64::max, Side::Above),
        };
        let own = Self::between([of(self.low, other.low), of(self.high, other.high)]);
        // a value above 0 is enough for the larger one, and one below 0 for the smaller one
        let is_one = [self, other].iter().any(|own| own.side() == Some(wins));
        own.without_zero_if(is_one || (self.is_never_zero && other.is_never_zero))
    }

    /// A function of one value
    pub fn through(self, function: Function) -> Self {
        let own = match function {
            Function::Sin | Function::Cos | Function::Tan if self.low == self.high => {
                return Self::point(function.value(self.low));
            }
            // each of these goes one way there
            Function::Sin if self.is_within(-90.0, 90.0) => self.ends(|end| function.value(end)),
            Function::Tan if self.is_within(-90.0, 90.0) => self.ends(|end| {
                if end.abs() == 90.0 {
                    f64::INFINITY.copysign(end)
                } else {
                    function.value(end)
                }
            }),
            Function::Sin if self.is_within(0.0, 180.0) => {
                let ends = [self.low, self.high].map(|end| function.value(end).max(0.0));
                Self::between([ends[0], ends[1], 1.0])
            }
            Function::Cos if self.is_within(0.0, 180.0) => self.ends(|end| function.value(end)),
            Function::Sin | Function::Cos => return Self::between([-1.0, 1.0]),
            Function::Tan => return Self::ANY,
            Function::Abs if self.low <= 0.0 && self.high >= 0.0 => {
                Self::between([0.0, self.low.abs(), self.high.abs()])
            }
            Function::Sqrt if self.high < 0.0 => return Self::ANY,
            Function::Sqrt => self.ends(|end| function.value(end.max(0.0))),
            Function::Floor => return self.ends(|end| function.value(end)),
            Function::Abs | Function::Atan => self.ends(|end| function.value(end)),
        };
        // apart from 0, none of these is 0 anywhere in the bounds above but the cosine
        let keeps = !matches!(function, Function::Cos)
            && !(matches!(function, Function::Sin) && self.high >= 180.0);
        own.without_zero_if(keeps && self.is_never_zero)
    }

    /// The value times itself
    pub fn squared(self) -> Self {
        let size = self.through(Function::Abs);
        size * size
    }

    /// What 1 divided by the value is
    fn inverse(self) -> Self {
        match self.side() {
            // the bound that is 0 itself never occurs
            Some(Side::Above) => {
                let most = if self.low > 0.0 {
                    1.0 / self.low
                } else {
                    f64::INFINITY
                };
                Self {
                    low: 1.0 / self.high,
                    high: most,
                    is_never_zero: true,
                }
            }
            Some(Side::Below) => -(-self).inverse(),
            None => Self::ANY.without_zero_if(self.is_never_zero),
        }
    }
}

impl From<&RangeInclusive<i32>> for Range {
    fn from(bounds: &RangeInclusive<i32>) -> Self {
        Self::between([f64::from(*bounds.start()), f64::from(*bounds.end())])
    }
}

impl Neg for Range {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            low: -self.high,
            high: -self.low,
            is_never_zero: self.is_never_zero,
        }
    }
}

impl Add for Range {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let sum = Self::between([self.low + other.low, self.high + other.high]);
        // two values on one side stay there together, even when only one of them is never 0
        let above = self.low >= 0.0 && other.low >= 0.0;
        let below = self.high <= 0.0 && other.high <= 0.0;
        sum.without_zero_if((above || below) && (self.is_never_zero || other.is_never_zero))
    }
}

impl Sub for Range {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        self + -other
    }
}

impl Mul for Range {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        // an infinite bound stands for values without a limit, and 0 times each of these is 0
        let times = |a: f64, b: f64| if a == 0.0 || b == 0.0 { 0.0 } else { a * b };
        Self::between([
            times(self.low, other.low),
            times(self.low, other.high),
            times(self.high, other.low),
            times(self.high, other.high),
        ])
        .without_zero_if(self.is_never_zero && other.is_never_zero)
    }
}

impl Div for Range {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        if !other.is_never_zero {
            return Self::ANY;
        }
        self * other.inverse()
    }
}

#[cfg(test)]
mod tests {
    use super::{Extreme, Function, Range, Side};

    #[test]
    fn bounds_hold_every_value_between() {
        let own = Range::between([-2., 3.]);
        assert_eq!(own.through(Function::Abs), Range::between([0., 3.]));
        assert_eq!(own * own, Range::between([-6., 9.]));
        assert_eq!(own.squared(), Range::between([0., 9.]));
        assert_eq!(own - own, Range::between([-5., 5.]));
        assert_eq!(Range::point(1.) / own, Range::ANY);
        assert_eq!(
            Range::point(6.) / Range::between([-3., -2.]),
            Range::between([-3., -2.])
        );
        let most = own.or(Extreme::Most, Range::point(1.));
        assert_eq!(most, Range::between([1., 3.]));
        assert_eq!(own.through(Function::Tan).side(), None);
        assert_eq!(
            Range::between([4., 9.]).through(Function::Sqrt),
            Range::between([2., 3.])
        );
        assert_eq!(Range::ANY * Range::point(0.), Range::point(0.));
        assert_eq!(
            Range::between([100., 300.]).through(Function::Cos),
            Range::between([-1., 1.])
        );
    }

    #[test]
    fn a_side_is_only_known_without_zero() {
        let (any, above) = (Range::ANY, Range::ABOVE_ZERO);
        let one = Range::point(1.);
        for (own, side) in [
            (any, None),
            (above, Some(Side::Above)),
            (-above, Some(Side::Below)),
            (Range::NOT_BELOW_ZERO, None),
            (Range::NOT_BELOW_ZERO + one, Some(Side::Above)),
            (above + Range::NOT_BELOW_ZERO, Some(Side::Above)),
            (above - above, None),
            (above - one, None),
            (above * -above, Some(Side::Below)),
            (above / above, Some(Side::Above)),
            (one / -above, Some(Side::Below)),
            (above / any, None),
            (any.squared(), None),
            (any.squared() + one, Some(Side::Above)),
            (any.or(Extreme::Most, one), Some(Side::Above)),
            (any.or(Extreme::Least, one), None),
            (above.or(Extreme::Least, above), Some(Side::Above)),
            (above.through(Function::Sqrt), Some(Side::Above)),
            (above.through(Function::Floor), None),
            (above.through(Function::Cos), None),
            (
                Range::BELOW_A_RIGHT_ANGLE.through(Function::Tan),
                Some(Side::Above),
            ),
            (Range::between([-91., -1.]).through(Function::Tan), None),
            (
                Range::between([100., 170.]).through(Function::Cos),
                Some(Side::Below),
            ),
            (
                Range::between([10., 170.]).through(Function::Sin),
                Some(Side::Above),
            ),
            (Range::between([10., 190.]).through(Function::Sin), None),
            (Range::from(&(0..=5)), None),
            (Range::from(&(1..=5)), Some(Side::Above)),
        ] {
            assert_eq!(own.side(), side, "{own:?}");
        }
    }
}
