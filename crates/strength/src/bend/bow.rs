//! A bit in its bent shape: what it stores, how it pushes back, and how much more it would for a little
//! more movement
//!
//! The strain is that of Green and St. Venant, `sym(g) + gᵀg / 2` for the gradient `g` of the movement.
//! A turn of the whole bit makes none of it. The gradient runs evenly through a cell, so `gᵀg` has a part
//! that is square in place. Cells cannot follow that part, and a thin arm would lock in them. Only its
//! mean over the material of the bit counts, which goes to the whole with finer cells. What is left is
//! even in place, so the second moments of a bit sum it up exactly

use feruscad_kernel::V3;

use crate::bend::cut::{Bit, PAIRS, volume_of};
use crate::bend::lattice::Frame;
use crate::bend::stiff::{EMPTY, Elastic, Stress, Table, slopes};

/// A gradient of a movement: row by axis of the movement, column by axis of the place
type Gradient = [[f64; 3]; 3];

/// How the strain at one corner grows with each movement of each node, sheared parts counted twice
type Growth = [[f64; 30]; 6];

/// The two axes of each part of a strain or stress, as in [`Stress`]
const AXES: [(usize, usize); 6] = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (2, 0)];

fn list(v: V3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

/// The stress of a strain whose sheared parts count twice
fn stress_of(strain: [f64; 6], e: Elastic) -> Stress {
    let swell = e.swell * (strain[0] + strain[1] + strain[2]);
    std::array::from_fn(|n| {
        let own = e.shear * strain[n];
        if n < 3 { swell + 2.0 * own } else { own }
    })
}

/// One bit after its nodes have moved
pub(crate) struct Bow {
    /// The slope of each node at the corners, and its mean over the material
    slopes: [[[f64; 3]; 4]; 10],
    mean_slopes: [[f64; 3]; 10],
    /// How the gradient at each corner differs from the mean one
    apart: [Gradient; 4],
    mean: Gradient,
    /// Integrals of the product of two shares
    moments: [[f64; 4]; 4],
    volume: f64,
    /// The stress at the corners of the cell, along the axes that turn with the material
    pub(crate) stress: [Stress; 4],
}

impl Bow {
    pub(crate) fn new(bit: &Bit, frame: &Frame, moves: &[V3; 10], e: Elastic) -> Self {
        let volume = volume_of(&bit.moments);
        let moments = PAIRS.map(|row| row.map(|at| bit.moments[at]));
        let shares = moments.map(|row| row.iter().sum::<f64>() / volume);
        let slopes = slopes(frame).map(|of| of.map(list));
        let mean_slopes =
            slopes.map(|of| std::array::from_fn(|c| (0..4).map(|k| shares[k] * of[k][c]).sum()));
        let moves = moves.map(list);
        let gradient = |slope: &dyn Fn(usize) -> [f64; 3]| -> Gradient {
            let mut g = [[0.0; 3]; 3];
            for (n, u) in moves.iter().enumerate() {
                let s = slope(n);
                for a in 0..3 {
                    for c in 0..3 {
                        g[a][c] += u[a] * s[c];
                    }
                }
            }
            g
        };
        let mean = gradient(&|n| mean_slopes[n]);
        let apart: [Gradient; 4] = std::array::from_fn(|k| {
            let own = gradient(&|n| slopes[n][k]);
            std::array::from_fn(|a| std::array::from_fn(|c| own[a][c] - mean[a][c]))
        });
        // the mean over the material of what is square in place
        let mut square = [[0.0; 3]; 3];
        for i in 0..4 {
            for j in 0..4 {
                let much = moments[i][j] / volume;
                for (b, row) in square.iter_mut().enumerate() {
                    for (c, to) in row.iter_mut().enumerate() {
                        *to += much * (0..3).map(|a| apart[i][a][b] * apart[j][a][c]).sum::<f64>();
                    }
                }
            }
        }
        let stress = apart.map(|d| {
            let strain = AXES.map(|(b, c)| {
                let square_of_mean = (0..3)
                    .map(|a| mean[a][b] * mean[a][c] + mean[a][b] * d[a][c] + d[a][b] * mean[a][c])
                    .sum::<f64>();
                let twice =
                    mean[b][c] + d[b][c] + mean[c][b] + d[c][b] + square_of_mean + square[b][c];
                if b == c { twice / 2.0 } else { twice }
            });
            stress_of(strain, e)
        });
        Self {
            slopes,
            mean_slopes,
            apart,
            mean,
            moments,
            volume,
            stress,
        }
    }

    /// The same with the stress that a slope foretold for this last movement, which leaves out what is square
    /// in it. A straight step lengthens a thin arm that turns. The pull of that is no stress of the arm, and
    /// would make it look far stiffer than it is
    pub(crate) fn foretold(mut self, bit: &Bit, frame: &Frame, by: &[V3; 10], e: Elastic) -> Self {
        // what is not square cancels in the mean of a movement and its opposite
        let [there, back] = [*by, by.map(|v| -v)].map(|by| Self::new(bit, frame, &by, e));
        for (k, stress) in self.stress.iter_mut().enumerate() {
            for (n, s) in stress.iter_mut().enumerate() {
                *s -= 0.5 * (there.stress[k][n] + back.stress[k][n]);
            }
        }
        self
    }

    /// The stress around each corner, weighed with the volume that lies near it
    fn weighed(&self) -> [Stress; 4] {
        self.moments
            .map(|row| std::array::from_fn(|n| (0..4).map(|l| row[l] * self.stress[l][n]).sum()))
    }

    /// How the strain at each corner grows with the movement of each node
    fn growth(&self) -> [Growth; 4] {
        // the gradient beside each corner, weighed as in the mean of its square
        let near: [Gradient; 4] = std::array::from_fn(|i| {
            std::array::from_fn(|a| {
                std::array::from_fn(|c| {
                    let all = (0..4).map(|j| self.moments[i][j] * self.apart[j][a][c]);
                    all.sum::<f64>() / self.volume
                })
            })
        });
        let mut out = [[[0.0; 30]; 6]; 4];
        for n in 0..10 {
            let mean = self.mean_slopes[n];
            for a in 0..3 {
                let turned: [f64; 3] =
                    std::array::from_fn(|b| self.mean[a][b] + if a == b { 1.0 } else { 0.0 });
                let shared = AXES.map(|(b, c)| {
                    let each = (0..4).map(|i| {
                        let own = &self.slopes[n][i];
                        (own[b] - mean[b]) * near[i][a][c] + (own[c] - mean[c]) * near[i][a][b]
                    });
                    each.sum::<f64>()
                });
                for (k, out) in out.iter_mut().enumerate() {
                    let (own, apart) = (&self.slopes[n][k], &self.apart[k][a]);
                    for (part, &(b, c)) in AXES.iter().enumerate() {
                        let twice = turned[b] * own[c]
                            + turned[c] * own[b]
                            + mean[b] * apart[c]
                            + mean[c] * apart[b]
                            + shared[part];
                        out[part][3 * n + a] = if b == c { twice / 2.0 } else { twice };
                    }
                }
            }
        }
        out
    }

    /// How hard it pushes back at each node along each axis
    pub(crate) fn force(&self) -> [f64; 30] {
        let (growth, stress) = (self.growth(), self.weighed());
        std::array::from_fn(|i| {
            let corners = growth.iter().zip(&stress);
            let each = corners.map(|(g, s)| (0..6).map(|n| g[n][i] * s[n]).sum::<f64>());
            each.sum()
        })
    }

    /// How much more it pushes back for a little more movement
    pub(crate) fn resistance(&self, e: Elastic) -> Table {
        let growth = self.growth();
        let mut out = EMPTY;
        for (k, own) in growth.iter().enumerate() {
            // what the material around this corner answers to each movement
            let mut answer = [[0.0; 30]; 6];
            for (l, other) in growth.iter().enumerate() {
                let much = self.moments[k][l];
                for (to, from) in answer.iter_mut().zip(other) {
                    for (to, x) in to.iter_mut().zip(from) {
                        *to += much * x;
                    }
                }
            }
            for i in 0..30 {
                let of = stress_of(std::array::from_fn(|n| answer[n][i]), e);
                for (n, much) in of.into_iter().enumerate() {
                    for (to, x) in out[i].iter_mut().zip(&own[n]) {
                        *to += much * x;
                    }
                }
            }
        }
        // the stress that is there makes a turn easier or harder
        let on = |s: &Stress, v: [f64; 3]| {
            [
                s[0] * v[0] + s[3] * v[1] + s[5] * v[2],
                s[3] * v[0] + s[1] * v[1] + s[4] * v[2],
                s[5] * v[0] + s[4] * v[1] + s[2] * v[2],
            ]
        };
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let weighed = self.weighed();
        let whole: Stress = std::array::from_fn(|n| weighed.iter().map(|s| s[n]).sum());
        // the pull of the stress along the slopes of a node, summed up over the material
        let pulled: [[f64; 3]; 10] = std::array::from_fn(|n| {
            let mut sum = [0.0; 3];
            for (s, own) in weighed.iter().zip(&self.slopes[n]) {
                let one = on(s, *own);
                (0..3).for_each(|c| sum[c] += one[c]);
            }
            sum
        });
        for n in 0..10 {
            let mean = self.mean_slopes[n];
            let whole_on_mean = on(&whole, mean);
            let beside: [[f64; 3]; 4] = std::array::from_fn(|j| {
                let mut sum = [0.0; 3];
                for i in 0..4 {
                    let much = self.moments[i][j] / self.volume;
                    (0..3).for_each(|c| sum[c] += much * (self.slopes[n][i][c] - mean[c]));
                }
                on(&whole, sum)
            });
            for m in 0..10 {
                let other = self.mean_slopes[m];
                let mut much =
                    dot(pulled[n], other) + dot(pulled[m], mean) - dot(whole_on_mean, other);
                for (j, one) in beside.iter().enumerate() {
                    let own = self.slopes[m][j];
                    much += dot(*one, std::array::from_fn(|c| own[c] - other[c]));
                }
                for a in 0..3 {
                    out[3 * n + a][3 * m + a] += much;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::v3;

    use super::*;
    use crate::bend::space::{node_shares, place};
    use crate::bend::stiff::resistance;

    fn corners() -> [V3; 4] {
        [
            v3(0.0, 0.0, 0.0),
            v3(2.0, 0.1, 0.0),
            v3(0.3, 1.5, 0.2),
            v3(0.1, 0.4, 1.2),
        ]
    }

    /// A bit that fills half of its cell unevenly, as one that the surface cuts does
    fn bit() -> Bit {
        let full = Frame::new(corners()).volume;
        // material around the middle of four places in the cell
        let spots = [
            [0.6, 0.2, 0.1, 0.1],
            [0.3, 0.5, 0.1, 0.1],
            [0.4, 0.1, 0.4, 0.1],
            [0.5, 0.1, 0.1, 0.3],
            [0.2, 0.3, 0.2, 0.3],
        ];
        let mut moments = [0.0; 10];
        for s in spots {
            for i in 0..4 {
                for j in i..4 {
                    moments[PAIRS[i][j]] += s[i] * s[j] * full / 10.0;
                }
            }
        }
        Bit {
            cell: 0,
            volume: full / 2.0,
            moments,
        }
    }

    fn near(a: f64, b: f64, scale: f64) -> bool {
        (a - b).abs() <= 1e-6 * scale
    }

    const PLASTIC: f64 = 0.35;

    #[test]
    fn a_turned_bit_stores_nothing_and_a_still_one_answers_as_the_linear_one() {
        let e = Elastic::new(PLASTIC);
        let frame = Frame::new(corners());
        let (sin, cos) = feruscad_trig::sin_cos(0.7);
        let moves = std::array::from_fn(|n| {
            let p = place(&corners(), node_shares(n));
            v3(
                cos * p.x - sin * p.y - p.x + 3.0,
                sin * p.x + cos * p.y - p.y,
                1.0,
            )
        });
        let turned = Bow::new(&bit(), &frame, &moves, e);
        assert!(turned.stress.iter().flatten().all(|s| s.abs() < 1e-12));
        assert!(turned.force().iter().all(|f| f.abs() < 1e-12));

        let still = Bow::new(&bit(), &frame, &[V3::default(); 10], e).resistance(e);
        let linear = resistance(&bit(), &frame, e);
        let scale = linear[0][0];
        for (a, b) in still.iter().flatten().zip(linear.iter().flatten()) {
            assert!(near(*a, *b, scale), "{a} {b}");
        }
    }

    #[test]
    fn the_foretold_stress_grows_evenly_with_the_last_movement() {
        let e = Elastic::new(PLASTIC);
        let frame = Frame::new(corners());
        let wave = |much: f64, shift: f64| -> [V3; 10] {
            std::array::from_fn(|n| {
                let x = n as f64 + shift;
                let [a, b, c] = [1.3 * x, 2.1 * x + 0.4, 0.7 * x + 1.1].map(feruscad_trig::sin);
                v3(much * a, much * b, much * c)
            })
        };
        let from = wave(0.2, 0.0);
        let foretold = |much: f64| {
            let by = wave(much, 5.0);
            let to = std::array::from_fn(|n| from[n] + by[n]);
            let bow = Bow::new(&bit(), &frame, &to, e);
            bow.foretold(&bit(), &frame, &by, e).stress
        };
        let start = Bow::new(&bit(), &frame, &from, e).stress;
        let (little, much) = (foretold(1e-4), foretold(0.3));
        for k in 0..4 {
            for n in 0..6 {
                let grown = (little[k][n] - start[k][n]) * 3000.0;
                let told = much[k][n] - start[k][n];
                assert!(near(grown, told, 1.0) && told != 0.0, "{grown} {told}");
            }
        }
    }

    /// The forces are the slope of one energy, and the resistance is the slope of the forces
    #[test]
    fn forces_and_resistance_follow_from_the_energy() {
        let e = Elastic::new(PLASTIC);
        let frame = Frame::new(corners());
        let start: [V3; 10] = std::array::from_fn(|n| {
            let x = n as f64;
            v3(
                0.2 * feruscad_trig::sin(1.3 * x),
                0.15 * feruscad_trig::sin(2.1 * x + 0.4),
                0.25 * feruscad_trig::sin(0.7 * x + 1.1),
            )
        });
        let of = |i: usize, by: f64| {
            let mut moves = start;
            match i % 3 {
                0 => moves[i / 3].x += by,
                1 => moves[i / 3].y += by,
                _ => moves[i / 3].z += by,
            }
            Bow::new(&bit(), &frame, &moves, e)
        };
        let energy = |b: &Bow| {
            // half of the stress times its strain, which a plastic of this kind gives back
            let shear = 0.5 / e.shear;
            let less = e.swell / (3.0 * e.swell + 2.0 * e.shear);
            let mut sum = 0.0;
            for k in 0..4 {
                for l in 0..4 {
                    let (s, t) = (b.stress[k], b.stress[l]);
                    let straight = s[0] * t[0] + s[1] * t[1] + s[2] * t[2];
                    let slanted = s[3] * t[3] + s[4] * t[4] + s[5] * t[5];
                    let traces = (s[0] + s[1] + s[2]) * (t[0] + t[1] + t[2]);
                    let much = straight + 2.0 * slanted - less * traces;
                    sum += 0.5 * b.moments[k][l] * shear * much;
                }
            }
            sum
        };
        let here = of(0, 0.0);
        let (force, table) = (here.force(), here.resistance(e));
        let scale = force.iter().fold(0.0, |a: f64, x| a.max(x.abs()));
        let stiff = table.iter().flatten().fold(0.0, |a: f64, x| a.max(x.abs()));
        let step = 1e-5;
        for i in 0..30 {
            let (more, less) = (of(i, step), of(i, -step));
            let slope = (energy(&more) - energy(&less)) / (2.0 * step);
            assert!(near(slope, force[i], scale), "{i}: {slope} {}", force[i]);
            let (more, less) = (more.force(), less.force());
            for j in 0..30 {
                let slope = (more[j] - less[j]) / (2.0 * step);
                assert!(
                    near(slope, table[i][j], stiff),
                    "{i} {j}: {slope} {}",
                    table[i][j]
                );
            }
        }
    }
}
