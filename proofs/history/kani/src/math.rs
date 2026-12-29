//! Binary operations, limit comparisons and counts with operands already evaluated
use feruscad_units::{Dimension, Quantity, QuantityError};
include!(concat!(env!("OUT_DIR"), "/math.rs"));

mod counts {
    use super::Dimension;
    use std::ops::RangeInclusive;

    include!(concat!(env!("OUT_DIR"), "/integer.rs"));

    struct Parameters;
    struct Formula(f64);
    impl Formula {
        fn to_string(&self) -> String {
            String::new()
        }
    }
    enum FormulaError {
        Integer {
            formula: String,
            min: i32,
            max: i32,
            value: f64,
        },
    }
    impl Parameters {
        fn as_kind(&self, formula: &Formula, kind: Dimension) -> Result<f64, FormulaError> {
            assert!(kind == Dimension::NONE);
            Ok(formula.0)
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn counts() {
        // Half steps include both endpoints, fractions and out-of-range integers.
        let twice: i16 = kani::any();
        let value = Formula(f64::from(twice) / 2.0);
        let actual = Parameters.integer(&value, 1..=256).ok();
        let expected =
            ((2..=512).contains(&twice) && twice % 2 == 0).then_some(i32::from(twice) / 2);
        assert!(actual == expected, "invalid count conversion");
    }
}

fn literal(value: f64, dimension: Dimension) -> Worked {
    Worked::new(Quantity::new(value, dimension), 0.0)
}

#[kani::proof]
#[kani::unwind(7)]
fn dimensions() {
    let unit = || match kani::any::<u8>() {
        0 => Dimension::LENGTH,
        1 => Dimension::ANGLE,
        2 => Dimension::MASS,
        3 => Dimension::TIME,
        4 => Dimension::TEMPERATURE,
        _ => Dimension::NONE,
    };
    let (x, y) = (unit(), unit());
    let a = literal(6.0, x);
    let b = literal(2.0, y);
    let sum = binary(a, FormulaOp::Plus, b);
    let difference = binary(a, FormulaOp::Minus, b);
    let maximum = binary(a, FormulaOp::Maximum, b);
    let reverse = binary(b, FormulaOp::Maximum, a);
    let minimum = binary(a, FormulaOp::Minimum, b);
    let smaller = binary(b, FormulaOp::Minimum, a);
    let right = if x == y {
        sum.map(|w| w.value) == Ok(Quantity::new(8.0, x))
            && difference.map(|w| w.value) == Ok(Quantity::new(4.0, x))
            && maximum == Ok(a)
            && reverse == Ok(a)
            && minimum == Ok(Worked { largest: 6.0, ..b })
            && smaller == minimum
    } else {
        matches!(sum, Err(QuantityError::Mismatch(_)))
            && matches!(difference, Err(QuantityError::Mismatch(_)))
            && matches!(maximum, Err(QuantityError::Mismatch(_)))
            && matches!(reverse, Err(QuantityError::Mismatch(_)))
            && matches!(minimum, Err(QuantityError::Mismatch(_)))
            && matches!(smaller, Err(QuantityError::Mismatch(_)))
    };
    assert!(
        right
            && binary(a, FormulaOp::Times, b).map(|w| w.value)
                == Ok(Quantity::new(12.0, x.times(y).unwrap()))
            && binary(a, FormulaOp::Over, b).map(|w| w.value)
                == Ok(Quantity::new(3.0, x.over(y).unwrap())),
        "wrong formula dimension"
    );
}

#[kani::proof]
#[kani::unwind(7)]
fn divisors() {
    let plain = |v| literal(v, Dimension::NONE);
    let zero = plain(if kani::any() { 0.0 } else { -0.0 });
    let one = plain(1.0);
    let rest = binary(
        binary(plain(0.3), FormulaOp::Minus, plain(0.1)).unwrap(),
        FormulaOp::Minus,
        plain(0.2),
    )
    .unwrap();
    let huge = binary(one, FormulaOp::Over, rest).unwrap();
    assert!(
        matches!(
            binary(one, FormulaOp::Over, zero),
            Err(QuantityError::NotFinite)
        ) && huge.value.value < 0.0
            && !is_allowed(huge.value.value, Limit::AtLeast, 1.0, slack_of(huge, one)),
        "bad divisor excused"
    );
}

#[kani::proof]
#[kani::unwind(7)]
fn cancellation() {
    let mass = |v| literal(v, Dimension::MASS);
    let a = mass(0.3);
    let rest = binary(
        binary(a, FormulaOp::Minus, mass(0.1)).unwrap(),
        FormulaOp::Minus,
        mass(0.2),
    )
    .unwrap();
    let zero = mass(0.0);
    let half = mass(0.5e-6);
    let tolerance = slack_of(rest, zero);
    assert!(
        rest.largest == 0.3
            && tolerance == 1e-12 * 0.3
            && is_allowed(rest.value.value, Limit::AtLeast, 0.0, tolerance)
            && !is_allowed(0.0, Limit::AtLeast, half.value.value, slack_of(zero, half))
            && !is_allowed(half.value.value, Limit::AtMost, 0.0, slack_of(half, zero)),
        "wrong cancellation allowance"
    );
}

#[kani::proof]
fn relative_slack() {
    let (x, y): (f64, f64) = kani::any();
    kani::assume(x.is_finite() && x >= 0.0 && y.is_finite() && y >= 0.0);
    let kind = match kani::any::<u8>() {
        0 => Dimension::MASS,
        1 => Dimension::LENGTH,
        2 => Dimension::ANGLE,
        _ => Dimension::NONE,
    };
    let a = Worked {
        value: Quantity::new(0.0, kind),
        largest: x,
    };
    let b = Worked { largest: y, ..a };
    let bound = 1e-12 * x.max(y);
    let expected = if matches!(kind, Dimension::LENGTH | Dimension::ANGLE) && bound < 1e-6 {
        1e-6
    } else {
        bound
    };
    assert!(slack_of(a, b) == expected, "wrong relative bound");
    let (left, right): (f64, f64) = kani::any();
    kani::assume(left.is_finite() && right.is_finite());
    let exact = |limit| is_allowed(left, limit, right, expected);
    assert!(
        exact(Limit::Greater) == (left > right)
            && exact(Limit::Less) == (left < right)
            && exact(Limit::Equal) == (left == right)
            && exact(Limit::NotEqual) == (left != right)
            && exact(Limit::GreaterOrEqual) == (left >= right)
            && exact(Limit::LessOrEqual) == (left <= right),
        "exact comparison used slack"
    );
}
