//! Numbers and units between the two systems
//!
//! FerusCAD stores millimetres, tonnes, degrees and seconds. A CADIR literal keeps the unit that it
//! is written in, and a stored CADIR value is in millimetres, kilograms, radians and seconds.
use cadmpeg_ir::design::{
    expr::{MulOp, Node},
    names::CodecName,
    units::{Quantity, Unit, UnitFactor, UnitSymbol},
};
use feruscad_files::parametric::{Formula, FormulaExpr};
use std::num::NonZeroI8;

/// Names the degrees of a joint angle that no radian value gives back exactly
pub(super) fn degrees_name() -> CodecName {
    cadmpeg_ir::codec_name!("feruscad:degrees")
}

/// The stored CADIR value of one FerusCAD unit
pub(super) fn scale(kind: Quantity) -> f64 {
    kind.factor(1., 1e3, std::f64::consts::PI / 180., 1.)
}

/// The FerusCAD value of a stored CADIR value
///
/// Neighboring values can share one stored value. The shortest decimal among them is the one that a
/// person wrote, such as 120 degrees.
pub(super) fn recovered(stored: f64, kind: Quantity) -> f64 {
    let factor = scale(kind);
    let near = stored / factor;
    (0..17)
        .filter_map(|places| format!("{near:.places$e}").parse().ok())
        .find(|value: &f64| value * factor == stored)
        .unwrap_or(near)
}

/// The unit that a literal of these exponents is written in, and what it measures
pub(super) fn unit(exponents: [i8; 5]) -> Option<(Unit, Quantity)> {
    let [length, mass, time, 0, angle] = exponents else {
        return None;
    };
    let factors = [
        (UnitSymbol::Mm, length),
        (UnitSymbol::Kg, mass),
        (UnitSymbol::Deg, angle),
        (UnitSymbol::S, time),
    ]
    .into_iter()
    .filter_map(|(symbol, power)| {
        Some(UnitFactor {
            symbol,
            power: NonZeroI8::new(power)?,
        })
    });
    Some((
        Unit(factors.collect()),
        Quantity::of(length, mass, angle, time),
    ))
}

fn mass_of(kind: Quantity) -> Quantity {
    Quantity::of(0, kind.mass, 0, 0)
}

/// A literal that [`constant`] reads as the same number
pub(super) fn literal<R>(value: f64, exponents: [i8; 5]) -> Option<Node<R>> {
    let (unit, kind) = unit(exponents)?;
    if kind.mass == 0 {
        return Node::literal(value, unit);
    }
    let mass = mass_of(kind);
    let kilograms = value * scale(mass);
    if recovered(kilograms, mass) == value {
        return Node::literal(kilograms, unit);
    }
    // no number of kilograms gives these tonnes back
    Some(Node::mul(
        Node::literal(value, Unit(Vec::new()))?,
        MulOp::Multiply,
        Node::literal(scale(mass), unit)?,
    ))
}

/// The constant that a literal states
pub(super) fn constant(value: f64, unit: &Unit) -> Option<Formula> {
    let (factor, kind) = unit.canonical()?;
    let is_own = unit.0.iter().all(|f| {
        matches!(
            f.symbol,
            UnitSymbol::Mm | UnitSymbol::Kg | UnitSymbol::Deg | UnitSymbol::S
        )
    });
    if !is_own {
        return stored(value * factor, kind);
    }
    let value = if kind.mass == 0 {
        value
    } else {
        recovered(value, mass_of(kind))
    };
    amount(value, kind)
}

/// The constant of a stored CADIR value
pub(super) fn stored(value: f64, kind: Quantity) -> Option<Formula> {
    amount(recovered(value, kind), kind)
}

/// A product as written, except that a plain number of one whole unit is the constant itself
pub(super) fn product(left: Formula, right: Formula) -> Formula {
    if let (FormulaExpr::Value(number), FormulaExpr::Value(one)) = (left.view(), right.view())
        && number.dimension.exponents() == [0; 5]
        && one.dimension.exponents()[1] != 0
        && one.value == 1.
    {
        let mut whole = *one;
        whole.value = number.value;
        return Formula::value(whole);
    }
    left * right
}

fn amount(value: f64, kind: Quantity) -> Option<Formula> {
    if !value.is_finite() {
        return None;
    }
    let FormulaExpr::Value(mut amount) = *Formula::number(value).view() else {
        return None;
    };
    for (base, exponent) in [
        (Formula::mm(1.), kind.length),
        (Formula::degrees(1.), kind.angle),
        (Formula::value("1t".parse().ok()?), kind.mass),
        (Formula::value("1s".parse().ok()?), kind.time),
    ] {
        let FormulaExpr::Value(base) = base.view() else {
            return None;
        };
        amount.dimension = amount
            .dimension
            .times(base.dimension.power(exponent).ok()?)
            .ok()?;
    }
    Some(Formula::value(amount))
}
