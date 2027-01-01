//! Damped least squares for the rules of a sketch

use super::{Condition, MET, SPECK, has_angle};
use crate::budget::{Limit, step};
use crate::vector::{V2, v2};

/// All rules of a sketch
pub(super) struct Conditions<'a>(pub(super) &'a [Condition]);

/// A dense matrix as rows of the same length
type Matrix = Vec<Vec<f64>>;

fn square_sum(errors: &[f64]) -> f64 {
    errors.iter().fold(0.0, |sum, e| sum + e * e)
}

/// A derivative with respect to the vector from a to b contributes at both ends
fn leg(row: &mut [f64], a: usize, b: usize, slope: V2) {
    row[2 * a] -= slope.x;
    row[2 * a + 1] -= slope.y;
    row[2 * b] += slope.x;
    row[2 * b + 1] += slope.y;
}

/// A collapsed segment has no preferred direction in which to grow
pub(super) fn length_slope(v: V2) -> V2 {
    let length = v.len();
    if length > 0.0 {
        v2(v.x / length, v.y / length)
    } else {
        V2::default()
    }
}

impl Conditions<'_> {
    pub(super) fn errors(&self, at: &[V2]) -> Vec<f64> {
        self.0.iter().flat_map(|r| r.errors(at)).collect()
    }

    /// How fast each error changes with each coordinate, one row per error
    pub(super) fn slopes(&self, at: &[V2]) -> Result<Matrix, Limit> {
        let mut rows = Matrix::new();
        for rule in self.0 {
            step(2 * at.len())?;
            let first = rows.len();
            rows.push(vec![0.0; 2 * at.len()]);
            if matches!(
                rule,
                Condition::At(..) | Condition::Midpoint(..) | Condition::Symmetric(..)
            ) {
                rows.push(vec![0.0; 2 * at.len()]);
            }
            match *rule {
                Condition::At(pin, _) => {
                    rows[first][2 * pin] = 1.0;
                    rows[first + 1][2 * pin + 1] = 1.0;
                }
                Condition::DistanceY([a, b], _) | Condition::DistanceX([a, b], _) => {
                    let axis = usize::from(matches!(rule, Condition::DistanceY(..)));
                    rows[first][2 * a + axis] -= 1.0;
                    rows[first][2 * b + axis] += 1.0;
                }
                Condition::Midpoint(center, [a, b]) => {
                    for axis in 0..2 {
                        let row = &mut rows[first + axis];
                        row[2 * a + axis] += 1.0;
                        row[2 * b + axis] += 1.0;
                        row[2 * center + axis] -= 2.0;
                    }
                }
                Condition::Distance([a, b], _) => {
                    leg(&mut rows[first], a, b, length_slope(at[b] - at[a]));
                }
                Condition::EqualLength([a, b, c, d]) => {
                    leg(&mut rows[first], a, b, length_slope(at[b] - at[a]));
                    leg(&mut rows[first], c, d, length_slope(at[c] - at[d]));
                }
                Condition::Symmetric([a, b, c, d]) => {
                    let axis = at[d] - at[c];
                    let length = axis.len();
                    if length > 0.0 {
                        let unit = length_slope(axis);
                        let normal = unit.left();
                        // A pivot at the midpoint makes the opposite endpoint's
                        // derivative exactly zero, even for a very short axis.
                        let midpoint_from = |p: V2| ((at[a] - p) + (at[b] - p)) * 0.5;
                        let from_c = midpoint_from(at[c]);
                        let from_d = midpoint_from(at[d]);
                        let (pivot, mid) = if from_c.len() <= from_d.len() {
                            (c, from_c)
                        } else {
                            (d, from_d)
                        };
                        let row = &mut rows[first];
                        leg(row, pivot, a, normal * 0.5);
                        leg(row, pivot, b, normal * 0.5);
                        leg(row, c, d, normal * (-mid.dot(unit) / length));
                        let row = &mut rows[first + 1];
                        leg(row, a, b, unit);
                        leg(row, c, d, normal * ((at[b] - at[a]).dot(normal) / length));
                    }
                }
                Condition::OnLine(pin, [a, b]) | Condition::Tangent(pin, [a, b], _) => {
                    let line = at[b] - at[a];
                    let square = line.dot(line);
                    if square > 0.0 {
                        // the projected point moves with the ends in proportion to its share
                        let normal = length_slope(line).left();
                        let share = (at[pin] - at[a]).dot(line) / square;
                        leg(&mut rows[first], a, pin, normal);
                        leg(&mut rows[first], a, b, normal * -share);
                    }
                }
                Condition::Parallel([a, b, c, d], _)
                | Condition::Perpendicular([a, b, c, d], _)
                | Condition::Angle([a, b, c, d], _) => {
                    let scale = match *rule {
                        Condition::Parallel(_, scale) | Condition::Perpendicular(_, scale) => scale,
                        _ => 1.0,
                    };
                    let (u, v) = (at[b] - at[a], at[d] - at[c]);
                    if has_angle(u, v) {
                        // the signed angle is the direction of v minus the direction of u
                        leg(&mut rows[first], a, b, u.left() * (-scale / u.dot(u)));
                        leg(&mut rows[first], c, d, v.left() * (scale / v.dot(v)));
                    }
                }
            }
        }
        Ok(rows)
    }
}

/// A collapsed reflection axis has neither a residual nor a derivative. Start a free
/// endpoint along the perpendicular bisector before taking the first step.
fn start_axes(rules: &[Condition], at: &mut [V2]) {
    if !rules.iter().any(|r| matches!(r, Condition::Symmetric(_))) {
        return;
    }
    let mut fixed = vec![None; at.len()];
    for &rule in rules {
        if let Condition::At(pin, place) = rule {
            fixed[pin] = Some(place);
        }
    }
    for &rule in rules {
        let Condition::Symmetric([a, b, c, d]) = rule else {
            continue;
        };
        let point = |i: usize| fixed[i].unwrap_or(at[i]);
        if c == d || ((at[d] - at[c]).len() >= SPECK && (point(d) - point(c)).len() >= SPECK) {
            continue;
        }
        let (base, free) = if fixed[d].is_none() {
            (c, d)
        } else if fixed[c].is_none() {
            (d, c)
        } else {
            continue;
        };
        let normal = point(b) - point(a);
        let along = if normal.len() > 0. {
            normal.left()
        } else {
            point(a) - point(base)
        };
        let direction = if along.len() > 0. {
            length_slope(along)
        } else {
            v2(1., 0.)
        };
        let origin = point(base);
        at[base] = origin;
        at[free] = origin + direction * (2. * SPECK);
    }
}

/// The places after steps that each make the errors smaller, until they are met or nothing helps
pub(super) fn moved_until_met(
    rules: &Conditions<'_>,
    original: &[Condition],
    guesses: &[V2],
) -> Result<Vec<V2>, Limit> {
    let mut at = guesses.to_vec();
    start_axes(original, &mut at);
    let mut errors = rules.errors(&at);
    // a square linear sketch can be solved directly, unless dependent rules leave it singular
    let direct = errors.len() == 2 * at.len()
        && rules.0.iter().all(|r| {
            matches!(
                r,
                Condition::At(..)
                    | Condition::DistanceY(..)
                    | Condition::DistanceX(..)
                    | Condition::Midpoint(..)
            )
        });
    let mut damping = 1e-3;
    for iteration in 0..200 {
        // on short legs a small midpoint error in mm can still miss the angle in radians
        let cost = square_sum(&errors);
        if cost == 0.0 || (cost <= MET * MET * 1e-4 && original.iter().all(|r| r.off(&at) <= MET)) {
            break;
        }
        let mut slopes = rules.slopes(&at)?;
        let system = if direct && iteration == 0 {
            for (row, error) in slopes.iter_mut().zip(&errors) {
                row.push(-error);
            }
            slopes
        } else {
            normal_equations(&slopes, &errors, 2 * at.len(), damping)?
        };
        if let Some(by) = solved(system)? {
            let tried: Vec<V2> = at
                .iter()
                .zip(by.as_chunks().0)
                .map(|(&p, &[x, y])| p + v2(x, y))
                .collect();
            let next = rules.errors(&tried);
            if square_sum(&next) < cost {
                at = tried;
                errors = next;
                damping = (damping / 10.0).max(1e-14);
                continue;
            }
        }
        damping *= 10.0;
        if damping > 1e12 {
            break;
        }
    }
    Ok(at)
}

/// The equations for the step that lowers all errors the most. The last column holds the right side
fn normal_equations(
    slopes: &Matrix,
    errors: &[f64],
    unknowns: usize,
    damping: f64,
) -> Result<Matrix, Limit> {
    (0..unknowns)
        .map(|i| {
            step(slopes.len())?;
            let mut row = vec![0.0; unknowns + 1];
            for (slope, error) in slopes.iter().zip(errors) {
                if slope[i] == 0.0 {
                    continue;
                }
                step(unknowns)?;
                for (sum, other) in row.iter_mut().zip(slope) {
                    *sum += slope[i] * other;
                }
                row[unknowns] -= slope[i] * error;
            }
            row[i] += damping;
            Ok(row)
        })
        .collect()
}

/// Takes `factor` times one row from another, from a column on
fn take_from(row: &mut [f64], factor: f64, other: &[f64], from: usize) {
    for (x, y) in row[from..].iter_mut().zip(&other[from..]) {
        *x -= factor * y;
    }
}

/// First row with the largest magnitude in the remaining column
fn pivot_row(m: &Matrix, first: usize, column: usize) -> usize {
    (first + 1..m.len()).fold(first, |best, i| {
        if m[i][column].abs() > m[best][column].abs() {
            i
        } else {
            best
        }
    })
}

/// A finite step, or none when rounding has erased the damping
fn solved(mut m: Matrix) -> Result<Option<Vec<f64>>, Limit> {
    let n = m.len();
    for i in 0..n {
        step(n - i)?;
        let best = pivot_row(&m, i, i);
        m.swap(i, best);
        let (above, below) = m.split_at_mut(i + 1);
        let pivot = &above[i];
        if pivot[i] == 0.0 || !pivot[i].is_finite() {
            return Ok(None);
        }
        for row in below {
            let factor = row[i] / pivot[i];
            if factor == 0.0 {
                continue;
            }
            step(n)?;
            take_from(row, factor, pivot, i);
        }
    }
    let mut found = vec![0.0; n];
    for i in (0..n).rev() {
        let sum = (i + 1..n).fold(m[i][n], |sum, j| sum - m[i][j] * found[j]);
        found[i] = sum / m[i][i];
        if !found[i].is_finite() {
            return Ok(None);
        }
    }
    Ok(Some(found))
}

struct RankRow {
    slopes: Vec<f64>,
    uncertainty: Vec<f64>,
}

impl RankRow {
    fn new(mut slopes: Vec<f64>) -> Result<Self, Limit> {
        step(slopes.len())?;
        let scale = slopes.iter().map(|x| x.abs()).fold(0.0, f64::max);
        if scale > 0.0 {
            for x in &mut slopes {
                *x /= scale;
            }
        }
        // A direction solved to MET radians can leak up to MET times its
        // magnitude into either component. Each pin has its own lever arm.
        let uncertainty = slopes
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[x, y]| [MET * (x.abs() + y.abs()); 2])
            .collect();
        Ok(Self {
            slopes,
            uncertainty,
        })
    }

    fn eliminate(&mut self, pivot: &Self, column: usize) -> Result<(), Limit> {
        let divisor = pivot.slopes[column];
        let factor = self.slopes[column] / divisor;
        // The multiplier itself inherits error from both pivot-column entries,
        // including when the eliminated component happens to be zero.
        let factor_error =
            (self.uncertainty[column] + factor.abs() * pivot.uncertainty[column]) / divisor.abs();
        if factor != 0. || factor_error != 0. {
            step(self.slopes.len() - column)?;
            take_from(&mut self.slopes, factor, &pivot.slopes, column);
            for j in column + 1..self.slopes.len() {
                self.uncertainty[j] +=
                    factor.abs() * pivot.uncertainty[j] + factor_error * pivot.slopes[j].abs();
            }
        }
        Ok(())
    }
}

/// The number of independent rows
pub(super) fn rank(slopes: Matrix) -> Result<usize, Limit> {
    let columns = slopes.first().map_or(0, Vec::len);
    let roundoff = f64::EPSILON * slopes.len().max(columns) as f64;
    let mut m = slopes
        .into_iter()
        .map(RankRow::new)
        .collect::<Result<Vec<_>, _>>()?;
    let limit = columns.min(m.len());
    for found in 0..limit {
        let (mut best, mut column, mut largest) = (found, found, 0.);
        for (i, row) in m.iter().enumerate().skip(found) {
            step(columns - found)?;
            for (j, entry) in row.slopes.iter().enumerate().skip(found) {
                if entry.abs() > largest && entry.abs() > row.uncertainty[j] {
                    (best, column, largest) = (i, j, entry.abs());
                }
            }
        }
        if largest <= roundoff {
            return Ok(found);
        }
        m.swap(found, best);
        for row in &mut m[found..] {
            row.slopes.swap(found, column);
            row.uncertainty.swap(found, column);
        }
        let (above, below) = m.split_at_mut(found + 1);
        let pivot = &above[found];
        for row in below {
            row.eliminate(pivot, found)?;
        }
    }
    Ok(limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_constraint_derivatives_match_central_differences() {
        use crate::{Sketch, SketchRule::*};
        let at = [v2(1.2, -0.7), v2(4.1, 2.5), v2(-1.4, 3.2), v2(2.7, -3.1)];
        let mut sketch = Sketch::new();
        let [a, b, c, d] = at.map(|p| sketch.pin(p));
        for rule in [
            DistanceX { a, b, offset: -2.0 },
            DistanceY { a, b, offset: 1.0 },
            Parallel { a, b, c, d },
            Perpendicular { a, b, c, d },
            Midpoint { pin: c, a, b },
            Symmetric {
                a,
                b,
                axis_a: c,
                axis_b: d,
            },
            PointOnCircle {
                pin: a,
                center: b,
                radius: 3.0,
            },
            TangentLineCircle {
                a,
                b,
                center: c,
                radius: 1.0,
            },
            TangentLineCircle {
                a: b,
                b: a,
                center: c,
                radius: 1.0,
            },
            Perpendicular { a, b, c: a, d },
        ] {
            let checked = [rule.checked(&sketch.pins, &at).unwrap()];
            let conditions = Conditions(&checked);
            let slopes = conditions.slopes(&at).unwrap();
            assert_eq!(slopes.len(), conditions.errors(&at).len());
            for col in 0..2 * at.len() {
                let sample = |step: f64| {
                    let mut points = at;
                    let p = &mut points[col / 2];
                    if col % 2 == 0 {
                        p.x += step;
                    } else {
                        p.y += step;
                    }
                    conditions.errors(&points)
                };
                let h = 1e-5;
                for (row, (plus, minus)) in slopes.iter().zip(sample(h).into_iter().zip(sample(-h)))
                {
                    let numeric = (plus - minus) / (2.0 * h);
                    assert!(
                        (row[col] - numeric).abs() < 1e-6,
                        "{rule:?} column {col}: {} vs {numeric}",
                        row[col]
                    );
                }
            }
        }
    }

    #[test]
    fn opposite_equal_legs_keep_the_original_midpoint_weight() {
        let legs = [0, 1, 0, 2];
        let rules =
            Condition::equations(&[Condition::EqualLength(legs), Condition::Angle(legs, 180.)]);
        let conditions = Conditions(&rules);
        let at = [v2(1., 2.), v2(-3., 0.), v2(7., 1.)];
        assert_eq!(conditions.errors(&at), [2., -3.]);
        assert_eq!(
            conditions.slopes(&at).unwrap(),
            [[-2., 0., 1., 0., 1., 0.], [0., -2., 0., 1., 0., 1.],]
        );
    }

    #[test]
    fn line_angle_derivatives_across_quarter_turns() {
        use crate::{Sketch, SketchRule::*};
        use std::f64::consts::PI;
        for degrees in [0., 1., 37., 89., 90., 91., 179., 180.] {
            let (sin, cos) = crate::trig::sin_cos_degrees(degrees);
            let at = [v2(0., 0.), v2(4., 0.), v2(0., 0.), v2(7. * cos, 7. * sin)];
            let mut sketch = Sketch::new();
            let [a, b, c, d] = at.map(|p| sketch.pin(p));
            for rule in [Parallel { a, b, c, d }, Perpendicular { a, b, c, d }] {
                let checked = [rule.checked(&sketch.pins, &at).unwrap()];
                let conditions = Conditions(&checked);
                let slopes = conditions.slopes(&at).unwrap();
                for (col, &analytic) in slopes[0].iter().enumerate() {
                    let sample = |step| {
                        let mut points = at;
                        points[col / 2] = points[col / 2]
                            + if col % 2 == 0 {
                                v2(step, 0.)
                            } else {
                                v2(0., step)
                            };
                        conditions.errors(&points)[0]
                    };
                    let h = 1e-5;
                    // At the cut the two samples represent adjacent branches of the same angle.
                    let period = 4. * PI;
                    let delta = sample(h) - sample(-h);
                    let numeric = (delta - period * (delta / period).round()) / (2. * h);
                    assert!(
                        (analytic - numeric).abs() < 1e-6,
                        "{rule:?} {degrees}° column {col}: {analytic} vs {numeric}"
                    );
                }
            }
        }
    }

    #[test]
    fn coincident_pairs_remove_two_directions_each_at_every_scale() {
        use crate::{Sketch, SketchRule};
        for scale in [1. / 1024., 1., 65536.] {
            let mut sketch = Sketch::new();
            let place = v2(-3., 5.) * scale;
            let a = sketch.pin(place);
            let b = sketch.pin(v2(2., -1.) * scale);
            let c = sketch.pin(v2(-4., -4.) * scale);
            for (pin, freedom) in [(b, 4), (c, 2)] {
                sketch.require(SketchRule::Distance {
                    a,
                    b: pin,
                    length: 0.,
                });
                assert_eq!(sketch.solve().unwrap().freedom(), freedom);
            }
            sketch.require(SketchRule::At { pin: a, place });
            let solved = sketch.solve().unwrap();
            assert_eq!(solved.freedom(), 0);
            for pin in [a, b, c] {
                assert_eq!(solved.place(pin).unwrap(), place);
            }
        }
    }

    #[test]
    fn nonlinear_slopes_accumulate_at_shared_pins() {
        let rules = [
            Condition::Distance([0, 1], 5.0),
            Condition::EqualLength([0, 1, 0, 2]),
            Condition::OnLine(3, [0, 1]),
            Condition::Angle([0, 1, 0, 2], 90.0),
        ];
        let at = [v2(0.0, 0.0), v2(3.0, 4.0), v2(-4.0, 3.0), v2(2.0, 11.0)];
        let slopes = Conditions(&rules).slopes(&at).unwrap();
        let expected = [
            [-0.6, -0.8, 0.6, 0.8, 0.0, 0.0, 0.0, 0.0],
            [-1.4, -0.2, 0.6, 0.8, 0.8, -0.6, 0.0, 0.0],
            [-0.8, 0.6, 1.6, -1.2, 0.0, 0.0, -0.8, 0.6],
            [-0.04, 0.28, 0.16, -0.12, -0.12, -0.16, 0.0, 0.0],
        ];
        assert_eq!(slopes.len(), expected.len());
        for (row, want) in slopes.iter().zip(expected) {
            assert_eq!(row.len(), want.len());
            for (got, slope) in row.iter().zip(want) {
                assert!((got - slope).abs() < 1e-14, "{row:?}");
            }
        }
        let collapsed = [v2(1024.0, 0.0); 4];
        assert_eq!(
            Conditions(&rules).slopes(&collapsed).unwrap(),
            vec![vec![0.0; 8]; 4]
        );
    }

    #[test]
    fn a_tiny_leading_entry_needs_a_row_swap() {
        let system = vec![vec![1e-30, 1.0, 2.0], vec![1.0, 1.0, 5.0]];
        assert_eq!(solved(system).unwrap(), Some(vec![3.0, 2.0]));
    }

    #[test]
    fn a_singular_step_can_be_retried_with_more_damping() {
        let system =
            |damping| normal_equations(&vec![vec![1e6, 1e6]], &[-2e6], 2, damping).unwrap();
        assert_eq!(solved(system(1e-14)).unwrap(), None);
        let by = solved(system(1.0)).unwrap().unwrap();
        assert!((by[0] + by[1] - 2.0).abs() < 1e-9);
    }
}
