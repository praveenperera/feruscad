//! The inside of a part that prints with hollows
//!
//! Walls, lids and floors are full plastic. The filling between them counts only by its stiffness,
//! as a share of that of full plastic, and nobody relies on it to carry anything

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use feruscad_kernel::{V3, in_parallel};

use crate::bend::cut::{Bits, Moments, PAIRS, volume_of};
use crate::bend::lattice::{Frame, Lattice};
use crate::bend::space::place;
use crate::bend::stage::{Trouble, size_of};
use crate::bend::stress::{Near, eighths};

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

impl Shell {
    /// Four halvings suffice even with rounding in the volume of a mixed cell
    pub(super) fn first_cell_size(&self, size: f64) -> f64 {
        size.min(12.0 * self.walls.min(self.lids))
    }

    /// Whether a place in the material is full plastic
    pub(crate) fn is_full(&self, near: &Near, at: V3) -> bool {
        self.probes(near, |way, most| near.depth(at, way, most) < most)
    }

    fn probes(&self, near: &Near, mut meets: impl FnMut(V3, f64) -> bool) -> bool {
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
}

/// A triangle and the shell probe with the greatest reach normal to it
struct Face {
    triangle: u32,
    at: V3,
    normal: V3,
    way: V3,
    reach: f64,
}

impl Face {
    fn new(shell: Shell, near: &Near, triangle: u32) -> Self {
        let normal = near.skin.normal(triangle).unit();
        let mut reach = 0.0;
        let mut way = V3::default();
        shell.probes(near, |w, long| {
            let depth = w.dot(normal) * long;
            if depth > reach {
                reach = depth;
                way = w;
            }
            false
        });
        Self {
            triangle,
            at: near.skin.places(triangle)[0],
            normal,
            way,
            reach,
        }
    }
}

enum Region {
    Shell,
    Filling,
    Mixed,
}

/// A plane can separate the piece from every probe that could hit its triangle.
/// To count the entire piece as shell, one probe must reach the same triangle
/// from all four corners. Its swept prism is convex
fn region(near: &Near, faces: &[&Face], corners: [V3; 4]) -> Region {
    let mut region = Region::Filling;
    for face in faces {
        let distance = corners.map(|p| (face.at - p).dot(face.normal));
        let low = distance.into_iter().fold(f64::INFINITY, f64::min);
        let high = distance.into_iter().fold(f64::NEG_INFINITY, f64::max);
        if high < 0.0 || low > face.reach {
            continue;
        }
        // a surface cut can put the corners in different bits, or outside
        if low <= 0.0 {
            return Region::Mixed;
        }
        if matches!(region, Region::Shell) {
            continue;
        }
        region = Region::Mixed;
        if high < face.reach {
            let length = face.reach / face.way.dot(face.normal);
            if corners.iter().all(|&p| {
                near.first_beyond(p, face.way, length)
                    .is_some_and(|(_, t)| t == face.triangle)
            }) {
                region = Region::Shell;
            }
        }
    }
    region
}

/// A shared cap on pieces actually visited, including the confirmation turn
pub(crate) struct ShellBudget(AtomicUsize);

impl Default for ShellBudget {
    fn default() -> Self {
        Self(AtomicUsize::new(32_000_000))
    }
}

impl ShellBudget {
    fn reserve(&self, count: usize) -> Result<(), Trouble> {
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(count)
            })
            .map(|_| ())
            .map_err(|_| Trouble::WorkLimit)
    }
}

#[derive(Default)]
struct Sample {
    full: Moments,
    all: Moments,
}

/// Both fillings start on the same grid but may refine different cells.
/// Ordered grid coordinates identify a cell even when its number changes
pub(crate) struct ShellSamples<'a> {
    budget: &'a ShellBudget,
    shell: Shell,
    near: &'a Near<'a>,
    cells: HashMap<[[i32; 3]; 4], Vec<Sample>>,
    faces: Vec<Face>,
}

impl<'a> ShellSamples<'a> {
    pub(crate) fn new(budget: &'a ShellBudget, shell: Shell, near: &'a Near<'a>) -> Self {
        Self {
            budget,
            shell,
            near,
            cells: HashMap::new(),
            faces: (0..near.skin.triangles.len() as u32)
                .map(|t| Face::new(shell, near, t))
                .collect(),
        }
    }

    pub(super) fn thin_out(
        &mut self,
        l: &Lattice,
        bits: &mut Bits,
        share: f64,
    ) -> Result<(), Trouble> {
        let key = |cell: usize| l.cells[cell].corners.map(|n| l.corners[n as usize].key);
        let active =
            (0..l.cells.len()).filter(|&cell| bits.of_cell[cell] != bits.of_cell[cell + 1]);
        let plan: Vec<_> = active
            .clone()
            .filter(|&cell| !self.cells.contains_key(&key(cell)))
            .collect();
        self.budget.reserve(plan.len())?;
        let parts: Vec<_> = plan.chunks(32).collect();
        let each = in_parallel(&parts, |part| {
            part.iter()
                .map(|&cell| self.full_parts(l, bits, cell))
                .collect::<Result<Vec<_>, _>>()
        });
        for (part, samples) in parts.into_iter().zip(each) {
            for (&cell, sample) in part.iter().zip(samples?) {
                self.cells.insert(key(cell), sample);
            }
        }
        for cell in active {
            let own = bits.of_cell[cell] as usize..bits.of_cell[cell + 1] as usize;
            let samples = &self.cells[&key(cell)];
            assert_eq!(own.len(), samples.len());
            for (bit, sample) in bits.all[own].iter_mut().zip(samples) {
                let all = volume_of(&sample.all);
                // a sliver missed by every sample lies at the surface
                if volume_of(&sample.full) >= all * (1.0 - 1e-9) {
                    continue;
                }
                // use positive samples for the whole bit to preserve stiffness
                let much = volume_of(&bit.moments) / all;
                for (own, (full, all)) in bit
                    .moments
                    .iter_mut()
                    .zip(sample.full.iter().zip(sample.all))
                {
                    *own = much * (full + share * (all - full));
                }
            }
        }
        Ok(())
    }

    fn full_parts(&self, l: &Lattice, bits: &Bits, cell: usize) -> Result<Vec<Sample>, Trouble> {
        let (shell, near) = (self.shell, self.near);
        let first = bits.of_cell[cell];
        let mut out: Vec<_> = (first..bits.of_cell[cell + 1])
            .map(|_| Sample::default())
            .collect();
        let corners = l.places(&l.cells[cell]);
        let cut = !l.cells[cell].triangles.is_empty();
        let volume = Frame::new(corners).volume;
        let least = shell.walls.min(shell.lids);
        let faces: Vec<_> = near
            .nearby(corners, shell.walls.max(shell.lids))
            .into_iter()
            .map(|t| &self.faces[t as usize])
            .collect();
        let mut parts = vec![(UNIT, volume, 0)];
        let size = size_of(volume);
        while let Some((of, volume, level)) = parts.pop() {
            let coarse = size > least * f64::from(1 << level) || cut && level < 2;
            let known = if coarse {
                let points = of.map(|s| place(&corners, s));
                match region(near, &faces, points) {
                    Region::Shell => Some(true),
                    Region::Filling => Some(false),
                    Region::Mixed => {
                        self.budget.reserve(8)?;
                        parts.extend(eighths(of).map(|part| (part, volume / 8.0, level + 1)));
                        continue;
                    }
                }
            } else {
                None
            };
            let sum: [f64; 4] = std::array::from_fn(|k| of.iter().map(|s| s[k]).sum());
            let at = place(&corners, sum.map(|s| s / 4.0));
            let bit = if cut {
                let Some(bit) = bits.around(near.skin, l, cell, at) else {
                    continue;
                };
                bit
            } else {
                first
            };
            let sample = &mut out[(bit - first) as usize];
            let is_full = known.unwrap_or_else(|| shell.is_full(near, at));
            for i in 0..4 {
                for j in i..4 {
                    let both: f64 = of.iter().map(|s| s[i] * s[j]).sum();
                    let much = volume / 20.0 * (both + sum[i] * sum[j]);
                    sample.all[PAIRS[i][j]] += much;
                    if is_full {
                        sample.full[PAIRS[i][j]] += much;
                    }
                }
            }
        }
        Ok(out)
    }
}

const UNIT: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

#[cfg(test)]
mod tests {
    use feruscad_kernel::{BoxPosition, block, v3};

    use super::*;
    use crate::bend::{Skin, Turn};

    #[test]
    fn only_new_cells_spend_the_shared_budget() {
        let part = block(v3(8.0, 8.0, 8.0), BoxPosition::Center(V3::default())).unwrap();
        let skin = Skin::new(&part, Turn::number(0));
        let near = Near::new(&skin);
        let grid = Lattice::new(&skin, 2.0).unwrap();
        let mut filled = Bits::new(&skin, &grid, false).unwrap();
        let mut hollow = filled.clone();
        let shell = Shell {
            up: None,
            walls: 0.8,
            lids: 0.8,
        };
        let budget = ShellBudget::default();
        let mut samples = ShellSamples::new(&budget, shell, &near);
        samples.thin_out(&grid, &mut hollow, HOLLOW).unwrap();
        budget.0.store(0, Ordering::Relaxed);
        samples.thin_out(&grid, &mut filled, 0.2).unwrap();
        let volume = |bits: &Bits| bits.all.iter().map(|b| volume_of(&b.moments)).sum::<f64>();
        assert!(volume(&filled) > volume(&hollow) + 30.0);
        // enough for every starting cell, one short of dividing the first mixed one
        budget.0.store(samples.cells.len() + 7, Ordering::Relaxed);
        let mut fresh = ShellSamples::new(&budget, shell, &near);
        let mut bits = Bits::new(&skin, &grid, false).unwrap();
        assert_eq!(
            fresh.thin_out(&grid, &mut bits, 0.2),
            Err(Trouble::WorkLimit)
        );
        assert_eq!(budget.0.load(Ordering::Relaxed), 7);
        assert!((volume(&bits) - 512.0).abs() < 1e-8);
    }
}
