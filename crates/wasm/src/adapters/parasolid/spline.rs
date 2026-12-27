//! Clamped splines in one or two parameters, and which curves of them go on smoothly all around

use crate::adapters::parasolid::{
    Fault, Vector,
    geometry::{cross, dot, far, minus, numbers},
};
use feruscad_kernel::trig::atan2;

/// Two sides of a knot whose directions differ by more than this many radians make a crease
pub(crate) const CREASE: f64 = 1e-6;

/// A control as `(wx, wy, wz, w)`, in which knots can be added without an error of the shape
type Heavy = [f64; 4];

fn mixed(a: Heavy, b: Heavy, share: f64) -> Heavy {
    std::array::from_fn(|i| a[i] + share * (b[i] - a[i]))
}

/// The angle between two ways, or none where one of them has no length
fn angle(a: Vector, b: Vector) -> Option<f64> {
    let across = cross(a, b);
    (dot(a, a) > 0.0 && dot(b, b) > 0.0).then(|| atan2(dot(across, across).sqrt(), dot(a, b)))
}

/// A clamped knot vector with the degree and control count it implies
#[derive(Clone, Debug, PartialEq)]
pub struct Basis {
    pub(crate) degree: u16,
    pub(crate) count: u32,
    pub(crate) knots: Vec<(f64, u16)>,
}

impl Basis {
    /// Groups repeated knots, rejecting empty spans, gaps and unsupported degrees
    pub fn new(degree: usize, expanded: &[f64]) -> Result<Self, Fault> {
        if !(1..=25).contains(&degree)
            || expanded.len() < 2 * (degree + 1)
            || expanded.len() > i32::MAX as usize
            || expanded
                .iter()
                .any(|&x| !x.is_finite() || x == crate::adapters::parasolid::records::UNSET)
            || expanded.windows(2).any(|w| w[0] > w[1])
        {
            return Err(Fault::Spline);
        }
        let count = expanded.len() - degree - 1;
        let mut knots = Vec::new();
        for group in expanded.chunk_by(|a, b| a == b) {
            let ends = group[0] == expanded[0] || group[0] == expanded[expanded.len() - 1];
            if (ends && group.len() != degree + 1) || (!ends && group.len() > degree) {
                return Err(Fault::Spline);
            }
            knots.push((group[0], group.len() as u16));
        }
        Ok(Self {
            degree: degree as u16,
            count: count as u32,
            knots,
        })
    }
}

/// A B-curve or B-surface with checked control dimensions and positive weights
#[derive(Clone, Debug, PartialEq)]
pub struct Spline<const D: usize> {
    pub(crate) axes: [Basis; D],
    pub(crate) controls: Vec<Vector>,
    pub(crate) weights: Option<Vec<f64>>,
}

impl<const D: usize> Spline<D> {
    /// Takes Cartesian controls in meters and one weight per point, v changing fastest
    pub fn new(axes: [Basis; D], controls: Vec<Vector>, weights: &[f64]) -> Result<Self, Fault> {
        let count = axes
            .iter()
            .try_fold(1usize, |n, b| n.checked_mul(b.count as usize));
        if !(1..=2).contains(&D)
            || count != Some(controls.len())
            || controls.len() != weights.len()
            || controls.len() > i32::MAX as usize / 4
        {
            return Err(Fault::Spline);
        }
        for (&point, &w) in controls.iter().zip(weights) {
            numbers(point)?;
            if w <= 0.0
                || !w.is_finite()
                || point.iter().any(|x| {
                    !(x * w).is_finite() || x * w == crate::adapters::parasolid::records::UNSET
                })
            {
                return Err(Fault::Spline);
            }
        }
        let rational = weights.iter().any(|&w| w != weights[0]);
        Ok(Self {
            axes,
            controls,
            weights: rational.then(|| weights.to_vec()),
        })
    }

    /// Whether both ends of an axis are in one place, within the linear precision of the format
    pub fn is_closed(&self, axis: usize) -> bool {
        let stride = self.axes[axis + 1..]
            .iter()
            .map(|b| b.count as usize)
            .product::<usize>();
        let span = stride * self.axes[axis].count as usize;
        (0..self.controls.len()).step_by(span).all(|start| {
            let end = start + span - stride;
            (0..stride).all(|i| {
                far(self.controls[start + i], self.controls[end + i]) <= 1e-8
                    && self.weights.as_ref().is_none_or(|w| {
                        D == 1 || (w[start + i] - w[end + i]).abs() <= 1e-9 * w[end + i]
                    })
            })
        })
    }

    /// Where the parameter of an axis starts and ends
    pub fn domain(&self, axis: usize) -> (f64, f64) {
        let knots = &self.axes[axis].knots;
        (knots[0].0, knots[knots.len() - 1].0)
    }

    fn stride(&self, axis: usize) -> usize {
        self.axes[axis + 1..]
            .iter()
            .map(|b| b.count as usize)
            .product()
    }

    /// The first control of each line of controls along an axis
    fn starts(&self, axis: usize) -> impl Iterator<Item = usize> {
        let stride = self.stride(axis);
        let span = stride * self.axes[axis].count as usize;
        (0..self.controls.len())
            .step_by(span)
            .flat_map(move |start| start..start + stride)
    }

    fn line(&self, axis: usize, start: usize) -> Vec<Heavy> {
        let stride = self.stride(axis);
        (0..self.axes[axis].count as usize)
            .map(|k| {
                let i = start + k * stride;
                let (p, w) = (
                    self.controls[i],
                    self.weights.as_ref().map_or(1.0, |all| all[i]),
                );
                [p[0] * w, p[1] * w, p[2] * w, w]
            })
            .collect()
    }

    /// The inner knots where the directions on both sides differ, as those of a polygon do
    ///
    /// Only a knot that repeats as often as the degree can have a corner. The net goes through its
    /// control there, so the two chords beside it are the directions
    pub fn creases(&self, axis: usize) -> Vec<f64> {
        let turns = self.turns(axis).into_iter();
        turns.filter(|t| t.1 > CREASE).map(|t| t.0).collect()
    }

    /// Every inner knot that repeats as often as the degree, with the largest turn there in radians
    pub fn turns(&self, axis: usize) -> Vec<(f64, f64)> {
        let basis = &self.axes[axis];
        let stride = self.stride(axis);
        let starts: Vec<usize> = self.starts(axis).collect();
        let along = |l: usize, k: usize| {
            // the lines beside this one give the way along the crease, which both sides share
            let (a, b) = (l.saturating_sub(1), (l + 1).min(starts.len() - 1));
            minus(
                self.controls[starts[b] + k * stride],
                self.controls[starts[a] + k * stride],
            )
        };
        let mut found = Vec::new();
        let mut before = 0;
        for (i, &(t, n)) in basis.knots.iter().enumerate() {
            if i > 0 && i + 1 < basis.knots.len() && n >= basis.degree {
                let k = before - 1;
                let turn = starts.iter().enumerate().filter_map(|(l, &start)| {
                    let at = |k: usize| self.controls[start + k * stride];
                    let (a, b) = (minus(at(k), at(k - 1)), minus(at(k + 1), at(k)));
                    if D == 1 {
                        angle(a, b)
                    } else {
                        angle(cross(along(l, k), a), cross(along(l, k), b))
                    }
                });
                found.push((t, turn.fold(0.0, f64::max)));
            }
            before += usize::from(n);
        }
        found
    }

    /// The same shape in two pieces that meet at a parameter inside an axis
    ///
    /// Repeats the knot there as often as the degree, which changes no point of the shape. A knot
    /// that already does so gives exactly the controls of the whole
    pub fn cut(&self, axis: usize, t: f64) -> Result<[Self; 2], Fault> {
        let (low, high) = self.domain(axis);
        if !(t > low && t < high) {
            return Err(Fault::Spline);
        }
        let basis = &self.axes[axis];
        let degree = usize::from(basis.degree);
        let mut knots: Vec<f64> = basis
            .knots
            .iter()
            .flat_map(|&(k, n)| std::iter::repeat_n(k, usize::from(n)))
            .collect();
        let mut lines: Vec<Vec<Heavy>> = self.starts(axis).map(|s| self.line(axis, s)).collect();
        while knots.iter().filter(|&&k| k == t).count() < degree {
            let end = knots.partition_point(|&k| k <= t);
            let many = knots[..end].iter().rev().take_while(|&&k| k == t).count();
            for line in &mut lines {
                let old = line.clone();
                line.insert(end - many, old[end - many - 1]);
                for i in end - degree..end - many {
                    let share = (t - knots[i]) / (knots[i + degree] - knots[i]);
                    line[i] = mixed(old[i - 1], old[i], share);
                }
            }
            knots.insert(end, t);
        }
        let first = knots.partition_point(|&k| k < t);
        let mut head = knots[..first + degree].to_vec();
        head.push(t);
        let mut tail = vec![t];
        tail.extend(&knots[first..]);
        let piece = |knots: &[f64], range: std::ops::Range<usize>| {
            let mut axes = self.axes.clone();
            axes[axis] = Basis::new(degree, knots)?;
            let long = range.len();
            let stride = self.stride(axis);
            let mut controls = vec![[0.0; 3]; lines.len() * long];
            let mut weights = vec![1.0; lines.len() * long];
            for (l, line) in lines.iter().enumerate() {
                let start = l / stride * stride * long + l % stride;
                for (k, &[x, y, z, w]) in line[range.clone()].iter().enumerate() {
                    controls[start + k * stride] = [x / w, y / w, z / w];
                    weights[start + k * stride] = w;
                }
            }
            Self::new(axes, controls, &weights)
        };
        let count = lines[0].len();
        Ok([piece(&head, 0..first)?, piece(&tail, first - 1..count)?])
    }

    /// The pieces between some parameters inside an axis, which rise
    pub fn cut_all(&self, axis: usize, at: &[f64]) -> Result<Vec<Self>, Fault> {
        let mut rest = self.clone();
        let mut pieces = Vec::with_capacity(at.len() + 1);
        for &t in at {
            let [own, next] = rest.cut(axis, t)?;
            pieces.push(own);
            rest = next;
        }
        pieces.push(rest);
        Ok(pieces)
    }

    /// The point at one parameter for each axis
    pub fn at(&self, at: [f64; D]) -> Vector {
        let mut net: Vec<Heavy> = (0..self.controls.len())
            .map(|i| {
                let (p, w) = (
                    self.controls[i],
                    self.weights.as_ref().map_or(1.0, |all| all[i]),
                );
                [p[0] * w, p[1] * w, p[2] * w, w]
            })
            .collect();
        for (basis, &t) in self.axes.iter().zip(&at).rev() {
            net = net
                .chunks(basis.count as usize)
                .map(|line| basis.blend(line, t))
                .collect();
        }
        let [x, y, z, w] = net[0];
        [x / w, y / w, z / w]
    }
}

impl Basis {
    /// The knots of the same curve as a periodic one, as files of Parasolid write it
    ///
    /// The two ends repeat as often as the degree and not once more. The next knot over each end
    /// follows, one period away from the inner one that it stands for. The controls stay as they are
    pub(crate) fn around(&self) -> Vec<(f64, u16)> {
        let last = self.knots.len() - 1;
        let period = self.knots[last].0 - self.knots[0].0;
        let mut all = Vec::with_capacity(self.knots.len() + 2);
        all.push((self.knots[last - 1].0 - period, 1));
        all.push((self.knots[0].0, self.degree));
        all.extend(&self.knots[1..last]);
        all.push((self.knots[last].0, self.degree));
        all.push((self.knots[1].0 + period, 1));
        all
    }

    /// The algorithm of de Boor for one line of controls
    fn blend(&self, line: &[Heavy], t: f64) -> Heavy {
        let knots: Vec<f64> = self
            .knots
            .iter()
            .flat_map(|&(k, n)| std::iter::repeat_n(k, usize::from(n)))
            .collect();
        let degree = usize::from(self.degree);
        let span = knots
            .partition_point(|&k| k <= t)
            .clamp(degree + 1, line.len())
            - 1;
        let mut own = line[span - degree..=span].to_vec();
        for step in 1..=degree {
            for j in (step..=degree).rev() {
                let i = span - degree + j;
                let share = (t - knots[i]) / (knots[i + degree + 1 - step] - knots[i]);
                own[j] = mixed(own[j - 1], own[j], share);
            }
        }
        own[degree]
    }
}

impl Spline<1> {
    /// Whether the curve closes and goes through its closing point with the same speed, so that the
    /// format has it as one periodic curve
    ///
    /// The first and the last control have to be the same, as no other curve is the same with the
    /// knots of a periodic one
    pub fn is_periodic(&self) -> bool {
        let (line, basis) = (self.line(0, 0), &self.axes[0]);
        let [first, second, .., before, last] = line[..] else {
            return false;
        };
        let knots = &basis.knots;
        let k = knots.len() - 1;
        // both speeds lack the factor of the degree
        let speed = |a: Heavy, b: Heavy, span: f64| -> Heavy {
            std::array::from_fn(|i| (b[i] - a[i]) / span)
        };
        let start = speed(first, second, knots[1].0 - knots[0].0);
        let end = speed(before, last, knots[k].0 - knots[k - 1].0);
        let way = |[x, y, z, _]: Heavy| [x, y, z];
        let long = far(way(start), [0.0; 3]);
        // the weight has no unit, so it has a measure of its own
        basis.degree > 1
            && first == last
            && long > 0.0
            && far(way(start), way(end)) <= CREASE * long
            && (start[3] - end[3]).abs() <= CREASE * start[3].abs().max(first[3])
    }

    /// Whether the curve closes without a smooth run through its closing point
    pub(crate) fn is_cornered(&self) -> bool {
        self.is_closed(0) && !self.is_periodic()
    }
}

/// The four borders of a patch, by the axis that stays and the end of it
impl Spline<2> {
    /// The curve along one border, which runs the way that the other axis rises
    pub fn border(&self, fixed: usize, high: bool) -> Result<Spline<1>, Fault> {
        let [rows, columns] = [0, 1].map(|a| self.axes[a].count as usize);
        let index: Vec<usize> = if fixed == 0 {
            let row = if high { rows - 1 } else { 0 };
            (0..columns).map(|c| row * columns + c).collect()
        } else {
            let column = if high { columns - 1 } else { 0 };
            (0..rows).map(|r| r * columns + column).collect()
        };
        let weights: Vec<f64> = index
            .iter()
            .map(|&i| self.weights.as_ref().map_or(1.0, |w| w[i]))
            .collect();
        Spline::new(
            [self.axes[1 - fixed].clone()],
            index.iter().map(|&i| self.controls[i]).collect(),
            &weights,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use feruscad_kernel::trig::{hypot, sin_cos};

    /// A semicircle of radius 2 with a double knot at its midpoint
    fn arc() -> Spline<1> {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let controls =
            [[2., 0.], [2., 2.], [0., 2.], [-2., 2.], [-2., 0.]].map(|[x, y]| [x, y, 1.]);
        let basis = Basis::new(2, &[0., 0., 0., 1., 1., 2., 2., 2.]).unwrap();
        Spline::new([basis], controls.to_vec(), &[1., w, 1., w, 1.]).unwrap()
    }

    #[test]
    fn a_cut_keeps_every_point() {
        let whole = arc();
        for t in [0.3, 1.0, 1.7] {
            let pieces = whole.cut(0, t).unwrap();
            for i in 0..=20 {
                let at = f64::from(i) / 10.0;
                let own = pieces[usize::from(at > t)].at([at]);
                let p = whole.at([at]);
                assert!(own.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-14));
                assert!((hypot(p[0], p[1]) - 2.0).abs() < 1e-14);
            }
        }
    }

    #[test]
    fn an_even_double_knot_is_no_crease_and_a_polygon_has_one() {
        assert_eq!(arc().creases(0), [0.0; 0]);
        let basis = Basis::new(1, &[0., 0., 0.5, 1., 1.]).unwrap();
        let bent = Spline::new([basis], vec![[0.; 3], [1., 0., 0.], [1., 1., 0.]], &[1.; 3]);
        assert_eq!(bent.unwrap().creases(0), [0.5]);
    }

    /// A closed cubic through eight places around a circle, with the same speed at both ends
    fn round() -> Spline<1> {
        let [mut p, mut q] = [Vec::new(), Vec::new()];
        for i in 0..8 {
            let t = std::f64::consts::TAU * f64::from(i) / 8.0;
            let (sin, cos) = sin_cos(t);
            // Hermite pieces as Bezier controls
            let step = std::f64::consts::TAU / 24.0;
            p.push([cos, sin, 0.0]);
            q.push([-sin * step, cos * step, 0.0]);
        }
        let mut controls = Vec::new();
        for i in 0..8 {
            let j = (i + 1) % 8;
            controls.push(p[i]);
            controls.push([p[i][0] + q[i][0], p[i][1] + q[i][1], 0.0]);
            controls.push([p[j][0] - q[j][0], p[j][1] - q[j][1], 0.0]);
        }
        controls.push(p[0]);
        let mut knots = vec![0.0];
        for i in 0..=8 {
            knots.extend([f64::from(i); 3]);
        }
        knots.push(8.0);
        let weights = vec![1.0; controls.len()];
        Spline::new([Basis::new(3, &knots).unwrap()], controls, &weights).unwrap()
    }

    #[test]
    fn a_smooth_closed_curve_is_periodic_and_keeps_every_point() {
        let clamped = round();
        assert!(clamped.is_periodic() && !clamped.is_cornered());
        let around = clamped.axes[0].around();
        assert_eq!(around[..3], [(-1.0, 1), (0.0, 3), (1.0, 3)]);
        assert_eq!(around[8..], [(7.0, 3), (8.0, 3), (9.0, 1)]);
        let mut periodic = clamped.clone();
        periodic.axes[0].knots = around;
        for i in 0..=80 {
            let t = [f64::from(i) / 10.0];
            assert!(far(periodic.at(t), clamped.at(t)) < 1e-15, "{t:?}");
        }
    }

    #[test]
    fn a_closed_curve_with_a_corner_or_a_change_of_speed_is_not_periodic() {
        let mut drop = round();
        drop.controls[1][0] += 0.01;
        assert!(drop.is_closed(0) && drop.is_cornered());
        // the same way, but faster
        let mut fast = round();
        let [a, b] = [fast.controls[0], fast.controls[1]];
        fast.controls[1] = std::array::from_fn(|i| a[i] + 1.01 * (b[i] - a[i]));
        assert!(fast.is_cornered());
        // an open one has no period, and is no corner
        assert!(!arc().is_periodic() && !arc().is_cornered());
    }

    #[test]
    fn a_surface_comes_apart_along_either_axis() {
        let axes = [
            Basis::new(1, &[0., 0., 0.5, 1., 1.]).unwrap(),
            Basis::new(2, &[0., 0., 0., 1., 1., 1.]).unwrap(),
        ];
        let net = |r: f64, c: f64| [r, c, (r - 1.0).abs() * (1.0 + c * c)];
        let controls = (0..9)
            .map(|i| net(f64::from(i / 3), f64::from(i % 3)))
            .collect();
        let whole = Spline::new(axes, controls, &[1.0; 9]).unwrap();
        assert_eq!(whole.creases(0), [0.5]);
        assert_eq!(whole.creases(1), [0.0; 0]);
        for axis in 0..2 {
            let pieces = whole.cut(axis, 0.5).unwrap();
            for i in 0..=10 {
                for j in 0..=10 {
                    let at = [f64::from(i) / 10.0, f64::from(j) / 10.0];
                    let own = pieces[usize::from(at[axis] > 0.5)].at(at);
                    let p = whole.at(at);
                    assert!(own.iter().zip(p).all(|(a, b)| (a - b).abs() < 1e-14));
                }
            }
        }
        let side = whole.border(1, true).unwrap();
        assert_eq!(side.at([0.25]), whole.at([0.25, 1.0]));
    }
}
