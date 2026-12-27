//! Tracks that were judged, by the places that they went through

use std::collections::HashMap;

use feruscad_kernel::V2;

use super::profile::{Disc, Verdict};

/// How far a center may be from a track and be on it, as a share of the least width
const BESIDE: f64 = 0.02;

/// How much a width may differ on the same track, as a share of the least width
const WIDTH: f64 = 0.01;

/// A stretch normally crosses only a few cells. Following it again costs less than indexing a
/// large box around a jump
const MAX_CELLS_PER_STRETCH: u64 = 64;

/// Two discs that a track went through one after the other, and its verdict
#[derive(Clone, Copy)]
struct Stretch {
    low: Disc,
    high: Disc,
    verdict: Verdict,
}

impl Stretch {
    /// The center and the width that the track had at a height
    fn at(&self, s: f64) -> Option<(V2, f64)> {
        let share = (s - self.low.s) / (self.high.s - self.low.s);
        (0.0..=1.0).contains(&share).then(|| {
            (
                self.low.c + (self.high.c - self.low.c) * share,
                self.low.w + (self.high.w - self.low.w) * share,
            )
        })
    }
}

/// The verdicts of all tracks along one direction
///
/// A disc is known by its height, center and width. Which facets touch it does not matter, so the
/// facets beside each other of a round wall share a track that goes through all of them
pub(super) struct Seen {
    least: f64,
    /// The side of a cell, in mm
    cell: f64,
    stretches: Vec<Stretch>,
    /// The stretches that come into each cell or close to it
    cells: HashMap<[i64; 3], Vec<u32>>,
}

impl Seen {
    pub(super) fn new(least: f64) -> Self {
        Self {
            least,
            cell: least.clamp(0.5, 4.0),
            stretches: Vec::new(),
            cells: HashMap::new(),
        }
    }

    /// Keeps a judged track, from low to high
    pub(super) fn add(&mut self, track: &[Disc], verdict: Verdict) {
        for pair in track.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            if high.s <= low.s {
                continue;
            }
            // widths interpolate between the ends and the disc search covers the place search
            let grown = self.disc_reach(low.w.max(high.w));
            let from = self.cell_of(
                low.c.x.min(high.c.x) - grown,
                low.c.y.min(high.c.y) - grown,
                low.s,
            );
            let to = self.cell_of(
                low.c.x.max(high.c.x) + grown,
                low.c.y.max(high.c.y) + grown,
                high.s,
            );
            let count = (0..3).fold(1_u64, |n, i| {
                n.saturating_mul(to[i].abs_diff(from[i]).saturating_add(1))
            });
            if count > MAX_CELLS_PER_STRETCH {
                continue;
            }
            let id = u32::try_from(self.stretches.len()).expect("far fewer discs are settled");
            self.stretches.push(Stretch { low, high, verdict });
            for x in from[0]..=to[0] {
                for y in from[1]..=to[1] {
                    for s in from[2]..=to[2] {
                        self.cells.entry([x, y, s]).or_default().push(id);
                    }
                }
            }
        }
    }

    fn disc_reach(&self, width: f64) -> f64 {
        (BESIDE * self.least).min(0.25 * width)
    }

    /// The verdict of the track that a settled disc is on
    pub(super) fn of_disc(&self, d: &Disc) -> Option<Verdict> {
        self.near(d.c, d.s, |far, w| {
            // a center well inside of another disc is in the same material
            far < self.disc_reach(w) && (w - d.w).abs() < WIDTH * self.least
        })
    }

    /// The verdict of a track that goes right through a place which is not settled yet
    pub(super) fn of_place(&self, c: V2, s: f64) -> Option<Verdict> {
        self.near(c, s, |far, w| {
            w > 0.02 && far <= 0.1 * w.min(0.05 * self.least)
        })
    }

    fn near(&self, c: V2, s: f64, is_on: impl Fn(f64, f64) -> bool) -> Option<Verdict> {
        let ids = self.cells.get(&self.cell_of(c.x, c.y, s))?;
        ids.iter().find_map(|&id| {
            let stretch = &self.stretches[id as usize];
            let (center, w) = stretch.at(s)?;
            is_on(center.distance_to(c), w).then_some(stretch.verdict)
        })
    }

    fn cell_of(&self, x: f64, y: f64, s: f64) -> [i64; 3] {
        [x, y, s].map(|at| (at / self.cell).floor() as i64)
    }
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::v2;

    use super::*;

    #[test]
    fn a_large_limit_does_not_expand_a_small_track() {
        let mut seen = Seen::new(1_000_000.0);
        let low = Disc {
            s: 0.0,
            c: v2(0.0, 0.0),
            w: 0.4,
            along: v2(1.0, 0.0),
            contacts: [0, 1],
            enclosed: false,
        };
        let high = Disc { s: 1.0, ..low };
        seen.add(&[low, high], Verdict::Tip);
        assert_eq!(seen.cells.len(), 4);
        assert_eq!(seen.of_place(v2(-0.03, 0.0), 0.5), Some(Verdict::Tip));
        assert_eq!(
            seen.of_disc(&Disc {
                c: v2(-0.09, 0.0),
                ..high
            }),
            Some(Verdict::Tip)
        );
        assert_eq!(seen.of_place(v2(0.2, 0.0), 0.5), None);
        let huge = Disc {
            c: v2(1e6, 1e6),
            w: 1e6,
            ..low
        };
        seen.add(&[huge, Disc { s: 1.0, ..huge }], Verdict::Wide);
        assert_eq!(seen.stretches.len(), 1);
        assert_eq!(seen.of_disc(&huge), None);
    }
}
