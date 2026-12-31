//! All values that a formula can take while its sizes stay within bounds

use std::ops::{Add, Div, Mul, Neg, Sub};

use std::collections::BTreeMap;

use super::formula::{Extreme, Function};

/// What rounding leaves of a sine that is 0
const ROUNDING: f64 = 1e-12;

/// The side of 0 that every value of something lies on, which is only known from bounds and never
/// from the value of now
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Above 0
    Above,
    /// Below 0
    Below,
}

/// What a design allows for its parameters, which go by their names in it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bounds {
    /// The values of one parameter
    pub single: BTreeMap<String, Range>,
    /// The values of sums of several ones
    pub related: Vec<Relation>,
}

/// The values of a sum of parameters
#[derive(Clone, Debug, PartialEq)]
pub struct Relation {
    /// How often each parameter counts
    pub times: BTreeMap<String, f64>,
    /// The values of the sum
    pub range: Range,
}

/// One end of a range
#[derive(Clone, Copy, Debug, PartialEq)]
struct End {
    at: f64,
    /// Whether the end itself can occur, and not only values close to it
    is_reached: bool,
}

impl End {
    fn new(at: f64, is_reached: bool) -> Self {
        Self {
            at,
            is_reached: is_reached && at.is_finite(),
        }
    }

    fn through(self, of: impl Fn(f64) -> f64) -> Self {
        Self::new(of(self.at), self.is_reached)
    }

    fn times(self, other: Self) -> Self {
        // nothing times something without a bound is still nothing
        if self.at == 0.0 || other.at == 0.0 {
            let is_reached =
                self.at == 0.0 && self.is_reached || other.at == 0.0 && other.is_reached;
            return Self::new(0.0, is_reached);
        }
        Self::new(self.at * other.at, self.is_reached && other.is_reached)
    }

    /// The outer one of two ends, given which of two places lies further out
    fn outer(self, other: Self, is_further: impl Fn(f64, f64) -> bool) -> Self {
        if self.at == other.at {
            Self::new(self.at, self.is_reached || other.is_reached)
        } else if is_further(self.at, other.at) {
            self
        } else {
            other
        }
    }

    /// The inner one of two ends
    fn inner(self, other: Self, is_further: impl Fn(f64, f64) -> bool) -> Self {
        if self.at == other.at {
            Self::new(self.at, self.is_reached && other.is_reached)
        } else if is_further(self.at, other.at) {
            other
        } else {
            self
        }
    }
}

fn is_lower(a: f64, b: f64) -> bool {
    a < b
}

fn is_higher(a: f64, b: f64) -> bool {
    a > b
}

/// Bounds that hold every value, though not every value between them has to occur
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    low: End,
    high: End,
    /// Whether 0 is known to be left out, also between the ends
    is_never_zero: bool,
}

impl Range {
    /// Bounds of something that can have any value
    pub const ANY: Self = Self {
        low: End {
            at: f64::NEG_INFINITY,
            is_reached: false,
        },
        high: End {
            at: f64::INFINITY,
            is_reached: false,
        },
        is_never_zero: false,
    };

    /// One value
    pub fn point(value: f64) -> Self {
        Self::between([value, value])
    }

    /// The least bounds around some values, or any value if one of them is no number
    pub fn between<const N: usize>(ends: [f64; N]) -> Self {
        Self::around(ends.map(|at| End::new(at, true)))
    }

    fn around<const N: usize>(ends: [End; N]) -> Self {
        if ends.iter().any(|end| end.at.is_nan()) {
            return Self::ANY;
        }
        let ends = ends.into_iter();
        let low = ends.clone().reduce(|a, b| a.outer(b, is_lower));
        let high = ends.reduce(|a, b| a.outer(b, is_higher));
        match (low, high) {
            (Some(low), Some(high)) => Self::of(low, high),
            _ => Self::ANY,
        }
    }

    fn of(low: End, high: End) -> Self {
        Self {
            low,
            high,
            is_never_zero: false,
        }
    }

    /// Everything above a value
    pub fn above(value: f64) -> Self {
        Self::of(End::new(value, false), Self::ANY.high)
    }

    /// A value and everything above it
    pub fn at_least(value: f64) -> Self {
        Self::of(End::new(value, true), Self::ANY.high)
    }

    /// Everything between two values without themselves
    pub fn within(low: f64, high: f64) -> Self {
        Self::of(End::new(low, false), End::new(high, false))
    }

    /// Everything but 0
    pub fn but_zero() -> Self {
        Self {
            is_never_zero: true,
            ..Self::ANY
        }
    }

    /// The values that both allow. Bounds without a common value prove nothing
    pub fn and(self, other: Self) -> Self {
        let both = Self::of(
            self.low.inner(other.low, is_lower),
            self.high.inner(other.high, is_higher),
        );
        if both.low.at > both.high.at {
            return Self::ANY;
        }
        both.unless_zero(self.is_never_zero || other.is_never_zero)
    }

    /// Whether a value is in it
    pub fn holds(self, value: f64) -> bool {
        let is_above = self.low.at < value || self.low.at == value && self.low.is_reached;
        let is_below = value < self.high.at || self.high.at == value && self.high.is_reached;
        is_above && is_below && !(self.is_never_zero && value == 0.0)
    }

    /// Whether no value is 0
    pub fn is_never_zero(self) -> bool {
        !self.holds(0.0)
    }

    /// Whether every value lies between two others and is none of them
    pub fn is_inside(self, low: f64, high: f64) -> bool {
        (low < self.low.at || low == self.low.at && !self.low.is_reached)
            && (self.high.at < high || self.high.at == high && !self.high.is_reached)
    }

    /// The side of 0 that every value lies on, if that is so
    pub fn side(self) -> Option<Side> {
        if !self.is_never_zero() {
            return None;
        }
        self.weak_side()
    }

    /// The side of 0 that every value but 0 itself lies on
    pub fn weak_side(self) -> Option<Side> {
        if self.low.at >= 0.0 {
            Some(Side::Above)
        } else if self.high.at <= 0.0 {
            Some(Side::Below)
        } else {
            None
        }
    }

    fn ends(self, of: impl Fn(f64) -> f64) -> Self {
        Self::around([self.low.through(&of), self.high.through(&of)])
    }

    /// The same without 0 if that is known to be left out
    fn unless_zero(mut self, is_never_zero: bool) -> Self {
        for end in [&mut self.low, &mut self.high] {
            end.is_reached &= !(is_never_zero && end.at == 0.0);
        }
        self.is_never_zero = is_never_zero && self.low.at < 0.0 && self.high.at > 0.0;
        self
    }

    /// The smaller or larger one of two values
    pub fn or(self, which: Extreme, other: Self) -> Self {
        let is_never_zero = self.is_never_zero() && other.is_never_zero();
        let own = match which {
            Extreme::Least => Self::of(
                self.low.outer(other.low, is_lower),
                self.high.inner(other.high, is_higher),
            ),
            Extreme::Most => Self::of(
                self.low.inner(other.low, is_lower),
                self.high.outer(other.high, is_higher),
            ),
        };
        own.unless_zero(is_never_zero)
    }

    /// The product of something with itself
    pub fn squared(self) -> Self {
        let own = self.through(Function::Abs);
        own * own
    }

    /// The opposite power
    fn inverse(self) -> Self {
        if self.holds(0.0) {
            return Self::ANY;
        }
        let of = |end: End, near: f64| {
            // only values next to 0 occur at such an end, so its inverse has no bound
            let at = if end.at == 0.0 { near } else { 1.0 / end.at };
            End::new(at, end.is_reached)
        };
        match self.weak_side() {
            Some(_) => {
                let low = of(self.high, f64::NEG_INFINITY);
                Self::of(low, of(self.low, f64::INFINITY)).unless_zero(true)
            }
            None => Self::but_zero(),
        }
    }

    /// A function of one value
    pub fn through(self, function: Function) -> Self {
        let is_never_zero = self.is_never_zero();
        match function {
            Function::Sin => self.sine(),
            Function::Cos => (self + Self::point(90.0)).sine(),
            Function::Tan => self.tangent(),
            Function::Abs if self.weak_side().is_none() => {
                let far = self.low.through(f64::abs);
                let high = far.outer(self.high, is_higher);
                Self::of(End::new(0.0, true), high).unless_zero(is_never_zero)
            }
            Function::Sqrt if self.high.at < 0.0 => Self::ANY,
            Function::Sqrt => {
                let own = self.ends(|end| function.value(end.max(0.0)));
                own.unless_zero(is_never_zero)
            }
            Function::Abs | Function::Atan => {
                let own = self.ends(|end| function.value(end));
                own.unless_zero(is_never_zero)
            }
            Function::Floor => {
                let [low, high] = [self.low, self.high].map(|end| End::new(end.at.floor(), true));
                Self::of(low, high)
            }
        }
    }

    /// The sine of an angle in degrees
    fn sine(self) -> Self {
        const TURN: f64 = 360.0;
        let [low, high] = [self.low, self.high];
        // two ends without a limit have no distance, which is no number
        if (high.at - low.at).is_nan() || high.at - low.at >= TURN {
            return Self::between([-1.0, 1.0]);
        }
        let value = |at: f64| {
            let own = Function::Sin.value(at);
            if own.abs() < ROUNDING { 0.0 } else { own }
        };
        let own = self.ends(value);
        // the top or the bottom of the wave, if it lies between the ends
        let peak = |first: f64| {
            let turns = ((low.at - first) / TURN).ceil();
            first + turns * TURN <= high.at
        };
        let top = if peak(90.0) {
            End::new(1.0, true)
        } else {
            own.high
        };
        let bottom = if peak(-90.0) {
            End::new(-1.0, true)
        } else {
            own.low
        };
        Self::of(bottom, top)
    }

    /// The tangent of an angle in degrees, which only rises between two of its poles
    fn tangent(self) -> Self {
        const HALF: f64 = 180.0;
        const POLE: f64 = 90.0;
        let [low, high] = [self.low, self.high];
        if (high.at - low.at).is_nan() || high.at - low.at > HALF {
            return Self::ANY;
        }
        let from = ((low.at + POLE) / HALF).floor() * HALF - POLE;
        if high.at > from + HALF {
            return Self::ANY;
        }
        let value = |end: End| {
            let own = Function::Tan.value(end.at);
            let at = if end.at == from {
                f64::NEG_INFINITY
            } else if end.at == from + HALF {
                f64::INFINITY
            } else if own.abs() < ROUNDING {
                0.0
            } else {
                own
            };
            End::new(at, end.is_reached)
        };
        Self::of(value(low), value(high))
    }
}

impl Neg for Range {
    type Output = Self;

    fn neg(self) -> Self {
        let turned = |end: End| End::new(0.0 - end.at, end.is_reached);
        Self::of(turned(self.high), turned(self.low)).unless_zero(self.is_never_zero)
    }
}

impl Add for Range {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        // keeps what is known about 0 between the ends
        for (own, rest) in [(self, other), (other, self)] {
            if own == Self::point(0.0) {
                return rest;
            }
        }
        let sum = |a: End, b: End| End::new(a.at + b.at, a.is_reached && b.is_reached);
        Self::of(sum(self.low, other.low), sum(self.high, other.high))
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
        let own = Self::around([
            self.low.times(other.low),
            self.low.times(other.high),
            self.high.times(other.low),
            self.high.times(other.high),
        ]);
        own.unless_zero(self.is_never_zero() && other.is_never_zero())
    }
}

impl Div for Range {
    type Output = Self;

    #[expect(
        clippy::suspicious_arithmetic_impl,
        reason = "a share is the product with the inverse"
    )]
    fn div(self, other: Self) -> Self {
        if other.holds(0.0) {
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
        assert_eq!(Range::ANY.through(Function::Cos), Range::between([-1., 1.]));
        assert_eq!(Range::ANY.through(Function::Tan), Range::ANY);
        assert_eq!(
            Range::between([4., 9.]).through(Function::Sqrt),
            Range::between([2., 3.])
        );
        assert_eq!(Range::ANY * Range::point(0.), Range::point(0.));
    }

    #[test]
    fn a_side_needs_a_bound_and_not_a_value() {
        let above = Range::above(0.);
        assert_eq!(above.side(), Some(Side::Above));
        assert_eq!((-above).side(), Some(Side::Below));
        for own in [
            above + above,
            above * above,
            above / above,
            above + Range::at_least(0.),
            above.through(Function::Sqrt),
            above.or(Extreme::Least, Range::point(4.)),
            Range::point(180.) / above,
            (-above).through(Function::Abs),
        ] {
            assert_eq!(own.side(), Some(Side::Above), "{own:?}");
        }
        for own in [
            above - above,
            above - Range::point(1.),
            above * Range::ANY,
            Range::ANY,
            Range::but_zero(),
            Range::between([-1., 7.]),
        ] {
            assert_eq!(own.side(), None, "{own:?}");
        }
        // 0 itself has no side, but nothing lies beyond it
        let least = Range::at_least(0.);
        assert_eq!((least.side(), least.weak_side()), (None, Some(Side::Above)));
        assert_eq!(Range::ANY.squared().weak_side(), Some(Side::Above));
    }

    #[test]
    fn a_divisor_has_to_leave_out_zero() {
        for own in [
            Range::above(0.),
            Range::but_zero(),
            -Range::but_zero() * Range::above(1.),
            Range::within(0., 90.).through(Function::Tan),
            Range::within(-90., 90.).through(Function::Cos),
            Range::but_zero().through(Function::Abs),
            Range::between([1., 12.]),
        ] {
            assert!(own.is_never_zero(), "{own:?}");
        }
        for own in [
            Range::ANY,
            Range::at_least(0.),
            Range::but_zero() + Range::point(1.),
            Range::between([0., 90.]).through(Function::Sin),
            Range::within(0., 181.).through(Function::Sin),
            Range::within(0., 1.).through(Function::Floor),
        ] {
            assert!(!own.is_never_zero(), "{own:?}");
        }
    }

    #[test]
    fn waves_have_a_side_within_half_a_turn() {
        let half = Range::within(0., 180.);
        assert_eq!(half.through(Function::Sin).side(), Some(Side::Above));
        assert_eq!((-half).through(Function::Sin).side(), Some(Side::Below));
        assert_eq!(half.through(Function::Cos).side(), None);
        let steep = Range::within(90., 180.);
        assert_eq!(steep.through(Function::Tan).side(), Some(Side::Below));
        assert_eq!(steep.through(Function::Cos).side(), Some(Side::Below));
        let wide = Range::between([30., 400.]);
        assert_eq!(wide.through(Function::Sin), Range::between([-1., 1.]));
        let most = Range::between([30., 100.]).through(Function::Sin);
        assert!(most.holds(1.) && !most.holds(0.4));
    }

    #[test]
    fn bounds_that_contradict_each_other_prove_nothing() {
        let both = Range::at_least(2.).and(Range::within(0., 5.));
        assert!(both.holds(2.) && !both.holds(5.) && !both.holds(1.));
        assert_eq!(Range::above(5.).and(Range::between([0., 4.])), Range::ANY);
    }
}
