//! Finer cells where they matter, until the answer is clear

use feruscad_kernel::{V3, v3};

use crate::answer::Weakness;
use crate::bend::aside::stiffness_to_stay;
use crate::bend::balance::{Force, least_stress};
use crate::bend::cut::Bits;
use crate::bend::equations::Factor;
use crate::bend::filling::ShellSamples;
use crate::bend::inner::ask_at_inner_corners;
use crate::bend::lattice::Lattice;
use crate::bend::space::place;
use crate::bend::stage::{Setup, Stage, Trouble};
use crate::bend::stress::Near;
use crate::bend::touch::{Dot, Patch};
use crate::bend::worst::{Asks, Most, Worst, judge};
use crate::decide::Range;

/// The first cells are cubes this wide at most, as a share of the longest side
const FIRST: f64 = 0.12;

/// The line behind a place has some thickness, over which the stress at the end of a slit is a little
/// less than at the end itself. Under a slit of 0.05 mm that came to 3% in fine cells
const SMOOTH: f64 = 1.05;

/// Lattices without a clear answer
const LEVELS: usize = 14;

/// A held place that moves by more than this share of the farthest movement is not held. In parts that
/// were computed right it was less than a tenth of that
const HELD: f64 = 0.003;

/// The worst line has to tell this share of what the balance of forces asks. It would tell all of it if the
/// stress in a cut were as even as in a long bar
const TOLD: f64 = 0.9;

/// Cells with this share of all that finer ones would help are halved in each round
const HELPED: f64 = 0.6;

/// How much work an answer may take
#[derive(Clone, Copy, Debug)]
pub(crate) struct Effort {
    /// The last lattice has more nodes than this
    pub(crate) nodes: usize,
}

/// How much something is asked at its worst place
#[derive(Clone, Copy, Debug)]
pub(crate) struct Peak {
    /// The most that any place may be asked, with its rise, in MPa
    pub(crate) most: f64,
    /// In MPa, for the loads as they are
    pub(crate) range: Range,
    /// In the coordinates of the solid
    pub(crate) at: V3,
    /// Where the balance of forces asks the most
    pub(crate) carries: V3,
    pub(crate) what: Weakness,
    /// Whether it is on a sharp inner edge
    pub(crate) is_edge: bool,
}

/// How a part bends under its loads. Movements are those for a stiffness of 1 MPa
#[derive(Clone, Debug)]
pub(crate) struct Bent {
    /// For each measure, in the same order
    pub(crate) peaks: Vec<Peak>,
    /// The cells tell as much stress as the balance of forces asks. They do not if they glue a slit
    pub(crate) is_told: bool,
    /// How far any place of the surface moves, in mm
    pub(crate) moves: Range,
    /// How far the loads move their own places, on average and along themselves, in N mm
    pub(crate) work: Range,
    /// The most that any small piece turns
    pub(crate) turns: Range,
    /// At what stiffness the part is about to jump aside
    pub(crate) stays_at: Range,
    /// What became of the part on its way into its bent shape
    pub(crate) bows: Bows,
    /// How many times the loads the part was seen to take, with the safety and with room to a jump
    pub(crate) takes: Option<f64>,
}

/// What became of a part that was followed through the shapes that it bends into
///
/// Only one that stands may hold or fail. An answer that nobody followed is none
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Bows {
    /// Nobody looked, as the linear answer decides nothing, or not yet
    NotFollowed,
    /// It stands under the loads with the safety, and with room to a jump where it may hold
    Stands(Shift),
    /// It finds no rest at this many times the loads with the safety
    Jumps(f64),
}

/// How the numbers of a bent shape compare with the linear ones, over all stiffnesses that count
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shift {
    /// For each measure, in the same order
    pub(crate) peaks: Vec<Shares>,
    /// How far the farthest place moves at most, as a share of the linear way
    pub(crate) moves: f64,
}

/// What the bent shape makes of one stress
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shares {
    /// The least that the pull and the bending of a line come to, as a share of the linear ones. At most 1
    pub(crate) leaves: f64,
    /// The most that comes on top of the peak, in MPa for the loads as they are
    pub(crate) adds: f64,
}

impl Shares {
    /// The linear stress as it is
    pub(crate) const NONE: Self = Self {
        leaves: 1.0,
        adds: 0.0,
    };

    fn hull(self, other: Self) -> Self {
        Self {
            leaves: self.leaves.min(other.leaves),
            adds: self.adds.max(other.adds),
        }
    }
}

impl Shift {
    /// The widest of both
    pub(crate) fn hull(&self, other: &Self) -> Self {
        let peaks = self.peaks.iter().zip(&other.peaks);
        Self {
            peaks: peaks.map(|(a, b)| a.hull(*b)).collect(),
            moves: self.moves.max(other.moves),
        }
    }
}

impl Bows {
    fn hull(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Jumps(a), Self::Jumps(b)) => Self::Jumps(a.min(*b)),
            (Self::Jumps(at), _) | (_, Self::Jumps(at)) => Self::Jumps(*at),
            (Self::NotFollowed, _) | (_, Self::NotFollowed) => Self::NotFollowed,
            (Self::Stands(a), Self::Stands(b)) => Self::Stands(a.hull(b)),
        }
    }
}

/// The last lattice of a part, and what came out of it
pub(crate) struct Settled {
    pub(crate) bent: Bent,
    pub(crate) stage: Stage,
    /// What tells the movements under any load there
    pub(crate) slope: Factor,
    /// The most that each measure asks in this lattice alone
    pub(crate) most: Vec<Most>,
}

impl Bent {
    /// The widest of both. The places are those of the higher ends
    pub(crate) fn hull(&self, other: &Self) -> Self {
        let peak = |(a, b): (&Peak, &Peak)| {
            let higher = if a.range.high() >= b.range.high() {
                a
            } else {
                b
            };
            let lower = if a.range.low() <= b.range.low() { a } else { b };
            Peak {
                most: a.most.max(b.most),
                range: a.range.hull(b.range),
                carries: lower.carries,
                ..*higher
            }
        };
        Self {
            peaks: self.peaks.iter().zip(&other.peaks).map(peak).collect(),
            is_told: self.is_told && other.is_told,
            moves: self.moves.hull(other.moves),
            work: self.work.hull(other.work),
            turns: self.turns.hull(other.turns),
            stays_at: self.stays_at.hull(other.stays_at),
            bows: self.bows.hull(&other.bows),
            takes: self.takes.zip(other.takes).map(|(a, b)| a.min(b)),
        }
    }
}

impl Bent {
    /// Widened by how much the worst places and global quantities changed since the lattice before
    fn after(&self, before: &Self) -> Option<Self> {
        // a moving maximum need not sample the same line twice. Keep the uncertainty and
        // witnesses of both meshes as well as the change in the unscaled estimates
        let mut out = self.hull(before);
        for ((peak, p), before) in out.peaks.iter_mut().zip(&self.peaks).zip(&before.peaks) {
            let change = (p.most - before.most).abs();
            let high = p.most + change;
            if high > peak.range.high() {
                peak.range = Range::new(peak.range.low(), high)?;
                peak.at = p.at;
                peak.is_edge = p.is_edge;
            }
        }
        let widen = |now: Range, before: Range| {
            let change = (now.low() - before.low()).abs();
            Range::new(
                now.low().min(before.low()),
                now.high().max(before.high()).max(now.low() + change),
            )
        };
        Some(Self {
            moves: widen(self.moves, before.moves)?,
            work: widen(self.work, before.work)?,
            turns: widen(self.turns, before.turns)?,
            stays_at: widen(self.stays_at, before.stays_at)?,
            ..out
        })
    }
}

/// What one lattice says
struct Found {
    bent: Bent,
    most: Vec<Most>,
    /// How much a finer cell would help, for each bit
    helps: Vec<f64>,
}

/// What a lattice says, if that is a range
fn bent(
    stage: &Stage,
    slope: &Factor,
    near: &Near,
    setup: &Setup,
    measures: &[Asks],
) -> Option<Found> {
    let judged = judge(stage, slope, near, setup, measures);
    // what the part lacks in energy hides in what pushes at the holds, twice as below for the movements
    let least = |w: &Worst| w.least.much * (1.0 - 2.0 * judged.lacks).max(0.0);
    let peaks = judged.worst.iter().map(|w| {
        // what the whole part lacks shifts all of its places, and the jumps near one do not tell
        let high = w.most * (1.0 + judged.lacks) * SMOOTH;
        let low = least(w).min(high);
        Some(Peak {
            most: w.most,
            range: Range::new(low.max(0.0), high)?,
            at: setup.skin.turn.back(w.peak.at),
            what: w.peak.what,
            is_edge: w.is_edge,
            carries: setup.skin.turn.back(w.least.at),
        })
    });
    let peaks = peaks.collect::<Option<Vec<Peak>>>()?;
    // a part in cells is never softer than it is, and what it lacks in energy it lacks in movement.
    // Twice that, as the jumps of the stress may not show all
    let slack = 1.0 / (1.0 - 2.0 * judged.lacks);
    if slack <= 0.0 {
        return None;
    }
    let (far, work) = (stage.farthest(), stage.work(&stage.moves));
    let turns = stage.most_turn(setup.piece);
    // the rise at a corner is in a piece that is too small to jump aside
    let line = judged.worst[0].line;
    let most = (line.much + line.off) * (1.0 + judged.lacks) * SMOOTH;
    let stays = stiffness_to_stay(stage, slope, setup.elastic, most);
    let bent = Bent {
        peaks,
        is_told: most >= TOLD * least(&judged.worst[0]),
        moves: Range::new(far, far * slack)?,
        work: Range::new(work, work * slack)?,
        turns: Range::new(turns, turns * slack)?,
        stays_at: Range::new(stays, stays * slack)?,
        bows: Bows::NotFollowed,
        takes: None,
    };
    let most = |w: &Worst| Most {
        peak: w.most,
        line: w.line.much,
    };
    Some(Found {
        bent,
        most: judged.worst.iter().map(most).collect(),
        helps: judged.helps,
    })
}

/// The least that the balance of forces asks of the part
fn least_of(setup: &Setup, stage: &Stage) -> f64 {
    let s = &setup.skin;
    let at = |d: &Dot| {
        let cell = stage.bits.all[d.bit as usize].cell as usize;
        place(&stage.lattice.places(&stage.lattice.cells[cell]), d.shares)
    };
    let dots = |patches: &[Patch]| -> Vec<Dot> {
        let each = patches.iter();
        each.flat_map(|p| p.dots(s, &stage.lattice, &stage.bits))
            .collect()
    };
    let stops = [&setup.held, &setup.against].map(|patches| dots(patches));
    let stops: Vec<V3> = stops.iter().flatten().map(at).collect();
    let of = |(force, patches): &(V3, Vec<Patch>)| {
        let dots = dots(patches);
        let area: f64 = dots.iter().map(|d| d.area).sum();
        let middle = dots.iter();
        let middle = middle.fold(V3::default(), |sum, d| sum + at(d) * (d.area / area));
        Force {
            force: *force,
            at: middle,
            places: dots.iter().map(at).collect(),
        }
    };
    let loads: Vec<Force> = setup.loads.iter().map(of).collect();
    let axes = [v3(1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0)];
    least_stress(s, &loads, &stops, &axes.map(|way| s.turn.there(way)))
}

/// Bends a part in finer and finer cells
///
/// It ends when `is_clear` says the same of two lattices in a row, or when the effort is spent.
/// The answer spans the last two ranges and the change in their estimates. Nothing if there are
/// fewer than two ranges
pub(crate) fn bend(
    setup: &Setup,
    near: &Near,
    measures: &[Asks],
    effort: Effort,
    mut samples: Option<&mut ShellSamples>,
    filling: f64,
    is_clear: impl Fn(&Bent) -> bool,
) -> Result<Option<Settled>, Trouble> {
    let skin = &setup.skin;
    let bounds = skin.bounds();
    let long = bounds.high - bounds.low;
    let size = FIRST * long.x.max(long.y).max(long.z);
    let size = setup
        .shell
        .map_or(size, |shell| shell.first_cell_size(size));
    let mut lattice = Lattice::new(skin, size)?;
    let mut last: Option<Bent> = None;
    let mut was_clear = false;
    let mut presses = Vec::new();
    let mut least = None;
    for level in 0..LEVELS {
        let mut bits = Bits::new(skin, &lattice, setup.mistakes.is_glued)?;
        while !setup.mistakes.is_glued && ask_at_inner_corners(near, &mut lattice, &bits) {
            lattice.refine(skin);
            if bits.all.len() > 8 * effort.nodes {
                return Ok(None);
            }
            bits = Bits::new(skin, &lattice, false)?;
        }
        if let Some(samples) = &mut samples {
            samples.thin_out(&lattice, &mut bits, filling)?;
        }
        let (stage, slope) = Stage::new(setup, lattice, bits, &presses)?;
        presses.clone_from(&stage.presses);
        // two nets that do not hang on how well the cells tell the stress
        let least = *least.get_or_insert_with(|| least_of(setup, &stage));
        let is_held = setup.mistakes.trusts_held_faces || stage.held_share(setup) <= HELD;
        let nodes = stage.space.places.len();
        let Some(Found {
            bent: found,
            most,
            helps,
        }) = bent(&stage, &slope, near, setup, measures)
        else {
            // too coarse to tell where it matters
            if nodes > effort.nodes || level + 1 == LEVELS {
                return Ok(None);
            }
            lattice = stage.lattice;
            lattice.refine_all(skin, 1);
            continue;
        };
        // a lattice that fails a net asks for a finer one, as one without a clear answer does
        let is_enough = |f: &Bent| {
            is_held && (setup.mistakes.trusts_sums || f.is_told && f.peaks[0].range.high() >= least)
        };
        let is_sure = |f: &Bent| is_enough(f) && is_clear(f);
        let is_now = is_sure(&found);
        // the change since the lattice before can make a clear answer unclear, so it counts too
        let told = last.as_ref().and_then(|before| found.after(before));
        let is_done = is_now && was_clear && told.as_ref().is_some_and(is_sure);
        // resolving an inner corner can spend the budget before the first solve. A newly
        // clear estimate needs one confirmation, even then. If it changes back we stop
        let needs_confirmation = is_now && !was_clear;
        let is_spent =
            nodes > effort.nodes && last.is_some() && !needs_confirmation || level + 1 == LEVELS;
        was_clear = is_now;
        if is_done || is_spent {
            let bent = told.filter(is_enough);
            return Ok(bent.map(|bent| Settled {
                bent,
                stage,
                slope,
                most,
            }));
        }
        last = Some(found);
        let mut of_cell = vec![0.0; stage.lattice.cells.len()];
        for (bit, helps) in stage.bits.all.iter().zip(&helps) {
            of_cell[bit.cell as usize] += helps;
        }
        lattice = stage.lattice;
        let mut order: Vec<usize> = (0..of_cell.len()).collect();
        order.sort_by(|&a, &b| of_cell[b].total_cmp(&of_cell[a]).then(a.cmp(&b)));
        let all: f64 = of_cell.iter().sum();
        let mut sum = 0.0;
        for n in order {
            if sum >= HELPED * all {
                break;
            }
            sum += of_cell[n];
            lattice.cells[n].wanted = 2;
        }
        lattice.refine(skin);
    }
    Ok(None)
}

/// How far the spots of a held place move in one coarse lattice, as a share of the farthest
/// movement of the part
#[cfg(test)]
pub(crate) fn held_moves(setup: &Setup) -> f64 {
    let lattice = Lattice::new(&setup.skin, 4.0).unwrap();
    let bits = Bits::new(&setup.skin, &lattice, false).unwrap();
    let (stage, _) = Stage::new(setup, lattice, bits, &[]).unwrap();
    let pushes = stage.pushes(setup);
    let force = pushes.iter().fold(V3::default(), |s, p| s + p.force);
    let moment = pushes
        .iter()
        .fold(V3::default(), |s, p| s + p.at.cross(p.force));
    assert!(force.len() < 1e-6, "{force:?}");
    assert!(moment.len() < 1e-5, "{moment:?}");
    stage.held_share(setup)
}

/// How much pieces of these sizes turn at most, in cells that get finer where they turn the most,
/// from this size on and for as long as there are at most this many bits of them
#[cfg(test)]
pub(crate) fn turns_in_finer_cells<const N: usize>(
    setup: &Setup,
    pieces: [f64; N],
    size: f64,
    most_bits: usize,
) -> Vec<[f64; N]> {
    let mut lattice = Lattice::new(&setup.skin, size).unwrap();
    let mut found = Vec::new();
    loop {
        let bits = Bits::new(&setup.skin, &lattice, false).unwrap();
        if bits.all.len() > most_bits {
            return found;
        }
        let (stage, _) = Stage::new(setup, lattice, bits, &[]).unwrap();
        found.push(pieces.map(|piece| stage.most_turn(piece)));
        let turns: Vec<f64> = (0..stage.bits.all.len())
            .map(|b| stage.turned(b).turn.len())
            .collect();
        let most = turns.iter().fold(0.0, |a: f64, x| a.max(*x));
        lattice = stage.lattice;
        for (bit, turn) in stage.bits.all.iter().zip(&turns) {
            if *turn > 0.8 * most {
                lattice.cells[bit.cell as usize].wanted = 2;
            }
        }
        lattice.refine(&setup.skin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_widens_rise_multiplied_peak_and_global_ranges() {
        let make = |most: f64, moves: f64, work: f64, turns: f64, stays: f64| Bent {
            peaks: vec![Peak {
                most,
                range: Range::new(10.0, most * 1.05).unwrap(),
                at: V3::default(),
                carries: V3::default(),
                what: Weakness::Layers,
                is_edge: true,
            }],
            is_told: true,
            moves: Range::new(moves, moves * 1.02).unwrap(),
            work: Range::new(work, work * 1.02).unwrap(),
            turns: Range::new(turns, turns * 1.02).unwrap(),
            stays_at: Range::new(stays, stays * 1.02).unwrap(),
            bows: Bows::NotFollowed,
            takes: None,
        };
        let coarse = make(100.0, 1.0, 2.0, 0.05, 100.0);
        let fine = make(150.0, 1.2, 2.4, 0.07, 130.0);
        let widened = fine.after(&coarse).unwrap();
        // peak jumped by 50 -> high must reach at least 150 + 50 = 200 (not 150 * 1.05 = 157.5)
        assert!((widened.peaks[0].range.high() - 200.0).abs() < 1e-12);
        assert!((widened.moves.low() - 1.0).abs() < 1e-12);
        assert!((widened.moves.high() - 1.4).abs() < 1e-12);
        assert!((widened.work.low() - 2.0).abs() < 1e-12);
        assert!((widened.work.high() - 2.8).abs() < 1e-12);
        assert!((widened.turns.low() - 0.05).abs() < 1e-12);
        assert!((widened.turns.high() - 0.09).abs() < 1e-12);
        assert!((widened.stays_at.low() - 100.0).abs() < 1e-12);
        assert!((widened.stays_at.high() - 160.0).abs() < 1e-12);
        // the old peak moves and drops. Its uncertainty still belongs to the comparison
        let mut earlier = fine;
        earlier.peaks[0].at = v3(1.0, 0.0, 0.0);
        earlier.peaks[0].carries = v3(2.0, 0.0, 0.0);
        earlier.peaks[0].range = Range::new(9.0, 157.5).unwrap();
        let changed = coarse.after(&earlier).unwrap();
        assert_eq!(changed.peaks[0].range, earlier.peaks[0].range);
        assert_eq!(changed.peaks[0].at, earlier.peaks[0].at);
        assert_eq!(changed.peaks[0].carries, earlier.peaks[0].carries);
    }
}
