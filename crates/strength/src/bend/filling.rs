//! The inside of a part that prints with hollows
//!
//! Walls, lids and floors are full plastic. The filling between them counts only by its stiffness,
//! as a share of that of full plastic, and nobody relies on it to carry anything

use feruscad_kernel::{V3, in_parallel};

use crate::bend::cut::{Bits, Moments, PAIRS};
use crate::bend::lattice::{Frame, Lattice};
use crate::bend::space::place;
use crate::bend::stage::size_of;
use crate::bend::stress::Near;

/// Where a part is full
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shell {
    /// The way in which layers are stacked. Without it, the thinner one of the two counts all around
    pub(crate) up: Option<V3>,
    /// How far the walls reach in from the outline of each layer, in mm
    pub(crate) walls: f64,
    /// How far the full layers reach in from above and below, in mm
    pub(crate) lids: f64,
}

/// Ways to look for a wall
const AROUND: u8 = 12;

/// The last stiffness that counts for hollow, so that the filling does not fly around
pub(crate) const HOLLOW: f64 = 1e-3;

/// Pieces left for one answer, shared by all lattices, turns and fillings
pub(crate) struct ShellBudget(usize);

impl Default for ShellBudget {
    fn default() -> Self {
        Self(16_000_000)
    }
}

impl ShellBudget {
    /// All children have the same volume, so the leaf count is known before splitting
    fn reserve(&mut self, mut volume: f64, least: f64, cut: bool) -> Option<usize> {
        let mut pieces = 1_usize;
        // two rounds at least where the surface runs through the cell
        while size_of(volume) > least || cut && pieces < 64 {
            pieces = pieces.checked_mul(8)?;
            if pieces > self.0 {
                return None;
            }
            volume /= 8.0;
        }
        self.0 = self.0.checked_sub(pieces)?;
        Some(pieces)
    }
}

impl Shell {
    /// Whether a place in the material is full plastic
    pub(crate) fn is_full(&self, near: &Near, at: V3) -> bool {
        let meets = |way: V3, most: f64| near.depth(at, way, most) < most;
        let Some(up) = self.up else {
            let least = self.walls.min(self.lids);
            return near
                .ways()
                .iter()
                .any(|&w| meets(w, least) || meets(-w, least));
        };
        if meets(up, self.lids) || meets(-up, self.lids) {
            return true;
        }
        let side = if up.x.abs() < 0.6 {
            feruscad_kernel::v3(1.0, 0.0, 0.0)
        } else {
            feruscad_kernel::v3(0.0, 1.0, 0.0)
        };
        let a = up.cross(side).unit();
        let b = up.cross(a);
        (0..AROUND).any(|k| {
            let angle = f64::from(k) * std::f64::consts::TAU / f64::from(AROUND);
            meets(
                a * feruscad_trig::cos(angle) + b * feruscad_trig::sin(angle),
                self.walls,
            )
        })
    }

    /// How far a line stays in full plastic
    pub(crate) fn full_along(&self, near: &Near, from: V3, way: V3, long: f64) -> f64 {
        let step = 0.25 * self.walls.min(self.lids);
        let mut far = 0.5 * step;
        while far < long && self.is_full(near, from + way * far) {
            far += step;
        }
        far.min(long)
    }

    /// Counts the filling in each bit with a share of the stiffness
    pub(crate) fn thin_out(
        &self,
        near: &Near,
        l: &Lattice,
        bits: &mut Bits,
        share: f64,
        budget: &mut ShellBudget,
    ) -> Option<()> {
        let least = self.walls.min(self.lids);
        // charge the entire lattice before parallel work so a partial shell never reaches the solver
        let mut plan = Vec::with_capacity(l.cells.len());
        for (cell, c) in l.cells.iter().enumerate() {
            if bits.of_cell[cell] == bits.of_cell[cell + 1] {
                continue;
            }
            let volume = Frame::new(l.places(c)).volume;
            let pieces = budget.reserve(volume, least, !c.triangles.is_empty())?;
            plan.push((cell, pieces));
        }
        let parts: Vec<_> = plan.chunks(64).collect();
        let each = in_parallel(&parts, |part| {
            let of = |&(cell, pieces)| self.full_parts(near, l, bits, cell, pieces);
            part.iter().map(of).collect::<Vec<_>>()
        });
        for (bit, full) in each.into_iter().flatten().flatten() {
            let own = &mut bits.all[bit as usize];
            let volume = |m: &Moments| PAIRS.iter().flatten().map(|&k| m[k]).sum::<f64>();
            let (part, all) = (volume(&full.0), volume(&full.1));
            // a sliver that no piece falls into lies at the surface, where all is full
            if part >= all * (1.0 - 1e-9) {
                continue;
            }
            // the pieces of a cut cell stand for its bit as a whole. Sums over places with weights
            // above zero always resist, which a mixture of these and the exact ones may not
            let much = volume(&own.moments) / all;
            for (own, (full, all)) in own.moments.iter_mut().zip(full.0.iter().zip(full.1)) {
                *own = much * (full + share * (all - full));
            }
        }
        Some(())
    }

    /// For each bit of a cell, the integrals over its full pieces and over all of them
    fn full_parts(
        &self,
        near: &Near,
        l: &Lattice,
        bits: &Bits,
        cell: usize,
        pieces: usize,
    ) -> Vec<(u32, (Moments, Moments))> {
        let own = bits.of_cell[cell]..bits.of_cell[cell + 1];
        let mut out: Vec<(u32, (Moments, Moments))> = own
            .map(|b| (b, (Moments::default(), Moments::default())))
            .collect();
        let corners = l.places(&l.cells[cell]);
        let is_whole = l.cells[cell].triangles.is_empty();
        let volume = Frame::new(corners).volume / pieces as f64;
        // nothing of the surface nearby, so all of it is filling
        let middle = (corners[0] + corners[1] + corners[2] + corners[3]) * 0.25;
        let wide = corners
            .iter()
            .map(|p| p.distance_to(middle))
            .fold(0.0, f64::max);
        let reach = self.walls.max(self.lids) + wide;
        if is_whole && !near.is_any_within(middle, reach) {
            if let Some((bit, (_, all))) = out.first_mut() {
                *all = bits.all[*bit as usize].moments;
            }
            return out;
        }
        let mut parts = vec![(UNIT, pieces)];
        while let Some((of, count)) = parts.pop() {
            if count > 1 {
                parts.extend(crate::bend::stress::eighths(of).map(|part| (part, count / 8)));
                continue;
            }
            let shares: [f64; 4] =
                std::array::from_fn(|k| of.iter().map(|s| s[k]).sum::<f64>() / 4.0);
            let at = place(&corners, shares);
            let bit = if is_whole {
                Some(bits.of_cell[cell])
            } else {
                bits.around(near.skin, l, cell, at)
            };
            let Some((_, (full, all))) = out.iter_mut().find(|o| Some(o.0) == bit) else {
                continue;
            };
            let is_full = self.is_full(near, at);
            for i in 0..4 {
                for j in i..4 {
                    // exact over the piece
                    let sum = |k: usize| of.iter().map(|s| s[k]).sum::<f64>();
                    let both: f64 = of.iter().map(|s| s[i] * s[j]).sum();
                    let much = volume / 20.0 * (both + sum(i) * sum(j));
                    all[PAIRS[i][j]] += much;
                    if is_full {
                        full[PAIRS[i][j]] += much;
                    }
                }
            }
        }
        out
    }
}

const UNIT: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];
