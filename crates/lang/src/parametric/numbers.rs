//! What is known about a formula before a rebuild
use super::{BTreeMap, Formula, Key, Lower, Node};
use feruscad_files::parametric::{FormulaExpr, FormulaOp, Parameters};

/// The formula of an expression
pub(super) fn formula(expr: &FormulaExpr) -> Formula {
    match expr {
        FormulaExpr::Value(q) => Formula::value(*q),
        FormulaExpr::Parameter(k) => Formula::of(k),
        FormulaExpr::Both(a, op, b) => {
            let (a, b) = (formula(a), formula(b));
            match op {
                FormulaOp::Plus => a + b,
                FormulaOp::Minus => a - b,
                FormulaOp::Times => a * b,
                FormulaOp::Over => a / b,
                FormulaOp::Minimum => a.min(b),
                FormulaOp::Maximum => a.max(b),
            }
        }
        FormulaExpr::Negative(x) => -formula(x),
        FormulaExpr::Squared(x) => formula(x).squared(),
        FormulaExpr::Absolute(x) => formula(x).abs(),
        FormulaExpr::Sin(x) => formula(x).sin(),
        FormulaExpr::Cos(x) => formula(x).cos(),
        FormulaExpr::Tan(x) => formula(x).tan(),
        FormulaExpr::PositiveLength(x) => formula(x).positive_length(),
        FormulaExpr::Sqrt(x) => formula(x).sqrt(),
        FormulaExpr::Floor(x) => formula(x).floor(),
    }
}

impl Lower<'_> {
    /// Whether no edit can stop this solid, so that a model may leave it unused
    pub(super) fn always_builds(&self, own: &Node) -> bool {
        let sizes = match own.call() {
            "box" => 3,
            "cylinder" => 2,
            _ => return false,
        };
        let fixed = self.constants();
        let value = |f: &Formula| fixed.value_of(f).ok().map(|q| q.value);
        let is_size = |i| {
            let size = own.arg(i).and_then(Node::length);
            size.and_then(|f| value(&f))
                .is_some_and(|v| (1e-3..1e4).contains(&v))
        };
        let is_place = own.arg(sizes).is_none_or(|at| {
            let at = at.coords::<3>();
            at.is_some_and(|at| at.iter().all(|f| value(f).is_some()))
        });
        !own.extra(sizes + 1) && is_place && (0..sizes).all(is_size)
    }

    /// Whether no error on the way to this number can change what `floor`, `ceil` or `round` gives
    pub(super) fn rounds_safely(&self, name: &str, own: &Formula) -> bool {
        self.constant(own).is_some_and(|value| {
            let step = if name == "round" { value + 0.5 } else { value };
            (step - step.round()).abs() > 1e-6 * value.abs().max(1.)
        })
    }

    /// Whether the parameters of a formula only cancel, which leaves a rounding error that changes
    /// with them
    pub(super) fn only_cancels(&self, own: &Formula) -> bool {
        self.constants().value_of(own).is_err() && self.constant(own).is_some()
    }

    /// The value of a formula whose parameters are fixed or cancel, as in `(a + 1mm - a) / 2mm`
    pub(super) fn constant(&self, own: &Formula) -> Option<f64> {
        let fixed = self.constants();
        if let Ok(q) = fixed.value_of(own) {
            return Some(q.value);
        }
        let (value, slopes) = straight(own.view(), &fixed)?;
        (value.is_finite() && slopes.values().all(|slope| *slope == 0.)).then_some(value)
    }
}

/// A sum of multiples of parameters, and the rest
fn straight(expr: &FormulaExpr, fixed: &Parameters) -> Option<(f64, BTreeMap<Key, f64>)> {
    if let Ok(q) = fixed.value_of(&formula(expr)) {
        return Some((q.value, BTreeMap::new()));
    }
    let scaled = |(value, slopes): (f64, BTreeMap<Key, f64>), by: &dyn Fn(f64) -> f64| {
        let slopes = slopes.into_iter().map(|(k, slope)| (k, by(slope)));
        (by(value), slopes.collect::<BTreeMap<_, _>>())
    };
    Some(match expr {
        FormulaExpr::Parameter(k) => (0., BTreeMap::from([(k.clone(), 1.)])),
        FormulaExpr::Negative(x) => scaled(straight(x, fixed)?, &|v| -v),
        FormulaExpr::Both(a, op @ (FormulaOp::Plus | FormulaOp::Minus), b) => {
            let sign = if *op == FormulaOp::Plus { 1. } else { -1. };
            let (mut value, mut slopes) = straight(a, fixed)?;
            let (other, more) = straight(b, fixed)?;
            value += sign * other;
            for (k, slope) in more {
                *slopes.entry(k).or_default() += sign * slope;
            }
            (value, slopes)
        }
        FormulaExpr::Both(a, FormulaOp::Over, b) => {
            let by = fixed.value_of(&formula(b)).ok()?.value;
            scaled(straight(a, fixed)?, &|v| v / by)
        }
        FormulaExpr::Both(a, FormulaOp::Times, b) => {
            let (own, by) = match (straight(a, fixed)?, straight(b, fixed)?) {
                (own, (by, none)) if none.is_empty() => (own, by),
                ((by, none), own) if none.is_empty() => (own, by),
                _ => return None,
            };
            scaled(own, &|v| v * by)
        }
        _ => return None,
    })
}
