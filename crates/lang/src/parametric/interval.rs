//! Ranges of formulas over the declared inputs.
use super::{BTreeMap, Formula, Key, Kind, Lower};
use feruscad_files::parametric::{FormulaExpr, FormulaOp};

type Range = [f64; 2];

// Rounding to the nearest number keeps the order, so the corners computed in
// f64 also bound every value that a rebuild computes in f64.
fn corners(a: Range, b: Range, op: impl Fn(f64, f64) -> f64) -> Range {
    let all = [
        op(a[0], b[0]),
        op(a[0], b[1]),
        op(a[1], b[0]),
        op(a[1], b[1]),
    ];
    [
        all.into_iter().fold(f64::INFINITY, f64::min),
        all.into_iter().fold(f64::NEG_INFINITY, f64::max),
    ]
}

impl Lower<'_> {
    /// Whole numbers that this formula can reach while each input stays in its range
    pub(super) fn whole_range(&self, formula: &Formula) -> Option<[i64; 2]> {
        let range = self.range(formula.view(), &mut BTreeMap::new())?;
        let exact = |v: f64| {
            (v.fract() == 0. && v.abs() <= crate::lexer::MOST_INT as f64).then_some(v as i64)
        };
        Some([exact(range[0])?, exact(range[1])?])
    }

    fn range(&self, expr: &FormulaExpr, known: &mut BTreeMap<Key, Option<Range>>) -> Option<Range> {
        let range = match expr {
            FormulaExpr::Value(q) => [q.value; 2],
            FormulaExpr::Parameter(key) => {
                if let Some(range) = known.get(key) {
                    return *range;
                }
                let range = self.parameter_range(key, known);
                known.insert(key.clone(), range);
                range?
            }
            FormulaExpr::Negative(x) => {
                let [lo, hi] = self.range(x, known)?;
                [-hi, -lo]
            }
            FormulaExpr::Absolute(x) => {
                let [lo, hi] = self.range(x, known)?;
                [lo.max(-hi).max(0.), hi.max(-lo)]
            }
            FormulaExpr::Squared(x) => {
                let [lo, hi] = self.range(x, known)?;
                let (near, far) = (lo.max(-hi).max(0.), hi.max(-lo));
                [near * near, far * far]
            }
            FormulaExpr::Sqrt(x) => {
                let [lo, hi] = self.range(x, known)?;
                if lo < 0. {
                    return None;
                }
                [lo.sqrt(), hi.sqrt()]
            }
            FormulaExpr::Floor(x) => self.range(x, known)?.map(f64::floor),
            FormulaExpr::PositiveLength(x) => self.range(x, known)?,
            FormulaExpr::Sin(_) | FormulaExpr::Cos(_) => [-1., 1.],
            FormulaExpr::Tan(_) => return None,
            FormulaExpr::Both(a, op, b) => {
                let (a, b) = (self.range(a, known)?, self.range(b, known)?);
                match op {
                    FormulaOp::Plus => [a[0] + b[0], a[1] + b[1]],
                    FormulaOp::Minus => [a[0] - b[1], a[1] - b[0]],
                    FormulaOp::Times => corners(a, b, |x, y| x * y),
                    FormulaOp::Over if b[0] > 0. || b[1] < 0. => corners(a, b, |x, y| x / y),
                    FormulaOp::Over => return None,
                    FormulaOp::Minimum => [a[0].min(b[0]), a[1].min(b[1])],
                    FormulaOp::Maximum => [a[0].max(b[0]), a[1].max(b[1])],
                }
            }
        };
        range.iter().all(|v| v.is_finite()).then_some(range)
    }

    fn parameter_range(
        &self,
        key: &Key,
        known: &mut BTreeMap<Key, Option<Range>>,
    ) -> Option<Range> {
        // Another printer or choice replaces these values without an input edit.
        if self.rules.contains_key(key) {
            return None;
        }
        let (span, _, formula) = self.formulas.iter().find(|(_, own, _)| own == key)?;
        let Some((_, _, domain)) = self.syntax.inputs().find(|(_, own, _)| own == span) else {
            return self.range(formula.view(), known);
        };
        if let Some([_, lo, hi]) = domain {
            return Some([lo.value, hi.value]);
        }
        match &self.definitions.get(span)?.named.value.kind {
            Kind::Integer(_, bounds) => {
                let [lo, hi] = bounds.hull();
                Some([lo as f64, hi as f64])
            }
            _ => None,
        }
    }
}
