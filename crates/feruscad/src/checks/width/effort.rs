//! How much work the walls of one piece may take

use std::cell::Cell;

/// Explicit caps on tracking, so tests can force any limit to run out
#[derive(Clone, Copy, Debug)]
pub(in crate::checks) struct TrackLimits {
    /// Height steps in one direction along a single track
    pub(in crate::checks) max_steps: usize,
    /// Tracks that are followed for one piece of a body, over all of its cuts and starts
    pub(in crate::checks) max_tracks: usize,
    /// Discs that are settled for one piece of a body, over all of its cuts and starts
    pub(in crate::checks) max_settles: usize,
}

impl Default for TrackLimits {
    fn default() -> Self {
        Self {
            max_steps: 4_000,
            max_tracks: 20_000,
            // the slotted dome of the sensor housing takes about 100,000 discs
            max_settles: 250_000,
        }
    }
}

/// The work that one piece of a body has taken so far. Everything that follows discs in it shares
/// this
pub(super) struct Effort {
    limits: TrackLimits,
    tracks: Cell<usize>,
    settles: Cell<usize>,
}

impl Effort {
    pub(super) fn new(limits: TrackLimits) -> Self {
        Self {
            limits,
            tracks: Cell::new(0),
            settles: Cell::new(0),
        }
    }

    pub(super) fn max_steps(&self) -> usize {
        self.limits.max_steps
    }

    /// Counts a track, and says whether it may be followed
    pub(super) fn track(&self) -> bool {
        spend(&self.tracks, self.limits.max_tracks)
    }

    /// Counts a disc, and says whether it may be settled
    pub(super) fn settle(&self) -> bool {
        spend(&self.settles, self.limits.max_settles)
    }

    /// Whether any further start can be measured
    pub(super) fn can_settle(&self) -> bool {
        self.settles.get() < self.limits.max_settles
    }
}

fn spend(used: &Cell<usize>, most: usize) -> bool {
    let is_left = used.get() < most;
    if is_left {
        used.set(used.get() + 1);
    }
    is_left
}
