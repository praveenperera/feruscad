//! All values that a formula can take while its sizes stay within bounds

use std::ops::{Add, Div, Mul, Neg, Sub};

use super::formula::{Extreme, Function};

/// Bounds that hold every value, though not every value between them has to occur
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    low: f64,
    high: f64,
}

impl Range {
    /// Bounds of something that can have any value
    pub const ANY: Self = Self {
        low: f64::NEG_INFINITY,
        high: f64::INFINITY,
    };

    /// One value
    pub fn point(value: f64) -> Self {
        Self::between([value, value])
    }

    /// The least bounds around some values, or any value if one of them is no number
    pub fn between<const N: usize>(ends: [f64; N]) -> Self {
        if ends.iter().any(|end| end.is_nan()) {
            return Self::ANY;
        }
        Self {
            low: ends.into_iter().fold(f64::INFINITY, f64::min),
            high: ends.into_iter().fold(f64::NEG_INFINITY, f64::max),
        }
    }

    /// A value and all that an edit by up to a part of it leads to
    pub fn around(value: f64, part: f64) -> Self {
        Self::between([value * (1.0 - part), value * (1.0 + part)])
    }

    /// Whether some value is at most this far above 0 when seen from the side of `now`
    pub fn leaves_side_of(self, now: f64, speck: f64) -> bool {
        if now < 0.0 {
            self.high >= -speck
        } else {
            self.low <= speck
        }
    }

    fn holds(self, value: f64) -> bool {
        self.low <= value && value <= self.high
    }

    fn ends(self, of: impl Fn(f64) -> f64) -> Self {
        Self::between([of(self.low), of(self.high)])
    }

    /// The smaller or larger one of two values
    pub fn or(self, which: Extreme, other: Self) -> Self {
        let of = match which {
            Extreme::Least => f64::min,
            Extreme::Most => f64::max,
        };
        Self {
            low: of(self.low, other.low),
            high: of(self.high, other.high),
        }
    }

    /// A function of one value
    pub fn through(self, function: Function) -> Self {
        let is_point = self.low == self.high;
        match function {
            Function::Sin | Function::Cos | Function::Tan if is_point => {
                Self::point(function.value(self.low))
            }
            Function::Sin | Function::Cos => Self::between([-1.0, 1.0]),
            Function::Tan => Self::ANY,
            Function::Abs if self.holds(0.0) => {
                Self::between([0.0, self.low.abs(), self.high.abs()])
            }
            Function::Sqrt if self.high < 0.0 => Self::ANY,
            Function::Sqrt => self.ends(|end| function.value(end.max(0.0))),
            Function::Abs | Function::Atan | Function::Floor => {
                self.ends(|end| function.value(end))
            }
        }
    }
}

impl Neg for Range {
    type Output = Self;

    fn neg(self) -> Self {
        self.ends(f64::neg)
    }
}

impl Add for Range {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let [low, high] = [self.low + other.low, self.high + other.high];
        Self::between([low, high])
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
        Self::between([
            self.low * other.low,
            self.low * other.high,
            self.high * other.low,
            self.high * other.high,
        ])
    }
}

impl Div for Range {
    type Output = Self;

    fn div(self, other: Self) -> Self {
        if other.holds(0.0) {
            return Self::ANY;
        }
        Self::between([
            self.low / other.low,
            self.low / other.high,
            self.high / other.low,
            self.high / other.high,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::{Extreme, Function, Range};

    #[test]
    fn bounds_hold_every_value_between() {
        let own = Range::between([-2., 3.]);
        assert_eq!(own.through(Function::Abs), Range::between([0., 3.]));
        assert_eq!(own * own, Range::between([-6., 9.]));
        assert_eq!(own - own, Range::between([-5., 5.]));
        assert_eq!(Range::point(1.) / own, Range::ANY);
        assert_eq!(
            Range::point(6.) / Range::between([-3., -2.]),
            Range::between([-3., -2.])
        );
        let most = own.or(Extreme::Most, Range::point(1.));
        assert_eq!(most, Range::between([1., 3.]));
        assert_eq!(own.through(Function::Cos), Range::between([-1., 1.]));
        assert_eq!(own.through(Function::Tan), Range::ANY);
        assert_eq!(
            Range::between([4., 9.]).through(Function::Sqrt),
            Range::between([2., 3.])
        );
        assert_eq!(Range::ANY * Range::point(0.), Range::ANY);
    }

    #[test]
    fn a_side_is_left_through_zero() {
        let own = Range::around(-4., 0.25);
        assert_eq!(own, Range::between([-5., -3.]));
        assert!(!own.leaves_side_of(-4., 0.1));
        assert!((own + Range::point(3.)).leaves_side_of(-1., 0.1));
        assert!(Range::between([0., 7.]).leaves_side_of(5., 0.1));
    }
}
