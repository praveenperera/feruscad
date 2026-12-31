//! The free room on a bed

use feruscad_kernel::{V2, v2};

use super::pack::{SLACK, Shape};
pub(super) use crate::printer::Patch;
use crate::printer::{PrintArea, SPACING, Taken};

/// What every plate begins with: the room for parts, and what is left of it beside the blocked areas
#[derive(Clone)]
pub(super) struct Floor {
    pub(super) room: Patch,
    blocked: Vec<Patch>,
    /// The largest rectangles of the room without the blocked areas
    free: Vec<Patch>,
    pub(super) empty: Deck,
}

impl From<Patch> for Floor {
    fn from(room: Patch) -> Self {
        Self {
            room,
            blocked: Vec::new(),
            free: vec![room],
            empty: Deck::new(room, &[]),
        }
    }
}

impl From<PrintArea<'_>> for Floor {
    fn from(area: PrintArea<'_>) -> Self {
        let room = area.room();
        let blocked: Vec<Patch> = area.blocked().map(|(_, patch)| patch).collect();
        Self {
            room,
            free: area.free(),
            empty: Deck::new(room, &blocked),
            blocked,
        }
    }
}

impl Floor {
    /// How much room a part of this size gets on each side when it wants `around` of it. A part that
    /// takes nearly all of the bed gets less, and one without room anywhere what the whole bed leaves
    pub(super) fn reach(&self, size: V2, around: f64) -> V2 {
        if around == 0.0 {
            return v2(0.0, 0.0);
        }
        let share = |room: f64, size: f64| around.min(((room - size) / 2.0).max(0.0));
        let within = |f: Patch| v2(share(f.size().x, size.x), share(f.size().y, size.y));
        let has_room = |f: &Patch| {
            let room = f.size();
            size.x <= room.x + SLACK && size.y <= room.y + SLACK
        };
        let all = self.free.iter().copied().filter(has_room).map(within);
        // the first of two that are the same
        let widest = all.reduce(|best, next| {
            let rank = |r: V2| (r.x.min(r.y), r.x + r.y);
            if rank(next) > rank(best) { next } else { best }
        });
        widest.unwrap_or_else(|| within(self.room))
    }

    /// How to move the parts of a plate from where they went to the middle of the room. Next to a
    /// blocked area that would be in the way, they go to the middle of a rectangle beside it
    pub(super) fn to_middle(&self, parts: &[Patch]) -> V2 {
        let Some(all) = parts.iter().copied().reduce(Patch::join) else {
            return v2(0.0, 0.0);
        };
        let by = all.middle() - self.room.middle();
        let is_clear = |part: &Patch| {
            let there = part.moved(by * -1.0);
            !self.blocked.iter().any(|area| area.meets(there))
        };
        if parts.iter().all(is_clear) {
            return by;
        }
        let size = all.size();
        let beside = self.free.iter().filter(|f| {
            let room = f.size();
            size.x <= room.x && size.y <= room.y
        });
        let off = |f: &Patch| (f.middle() - self.room.middle()).len();
        let nearest = beside.min_by(|a, b| off(a).total_cmp(&off(b)));
        nearest.map_or(v2(0.0, 0.0), |f| all.middle() - f.middle())
    }
}

/// A bed that fills up. `free` are the largest empty rectangles, which overlap each other. They
/// reach `SPACING` over the right and back end of the room, since every part takes that much with it
#[derive(Clone)]
pub(super) struct Deck {
    free: Vec<Patch>,
}

impl Deck {
    /// A bed where parts may lie in the `room`, but not in the `blocked` areas
    fn new(room: Patch, blocked: &[Patch]) -> Self {
        let more = v2(SPACING + SLACK, SPACING + SLACK);
        let whole = Patch {
            low: room.low,
            high: room.high + more,
        };
        let mut deck = Self { free: vec![whole] };
        blocked.iter().for_each(|&area| deck.block(area));
        deck
    }

    /// Takes away a part of the bed that no part may reach into. It needs no `SPACING`, so a part may
    /// lie right beside it on every side
    fn block(&mut self, area: Patch) {
        // the free rectangles hold a part together with its `SPACING`, which may reach into the area
        let more = v2(SPACING + SLACK, SPACING + SLACK);
        let taken = Taken {
            from: area.low + more,
            to: area.high,
        };
        self.free = taken.cut(&self.free);
    }

    /// Takes away the room of a part and `SPACING` on its right and behind it
    pub(super) fn fill(&mut self, part: Patch) {
        let taken = Taken {
            from: part.low,
            to: part.high + v2(SPACING, SPACING),
        };
        self.free = taken.cut(&self.free);
    }

    /// Leaves no room at all
    pub(super) fn close(&mut self) {
        self.free.clear();
    }

    /// Whether a part has room there, with `SPACING` to all others
    pub(super) fn has_room(&self, at: Patch) -> bool {
        let need = Patch {
            low: at.low + v2(SLACK, SLACK),
            high: at.high + v2(SPACING - SLACK, SPACING - SLACK),
        };
        self.free.iter().any(|f| f.holds(need))
    }

    /// The place that keeps the parts closest to the front, and then to the left, preferring
    /// orientations that keep their full brim or support margin
    pub(super) fn find(&self, shapes: &[Shape]) -> Option<(Shape, V2)> {
        struct Spot {
            shape: Shape,
            at: V2,
            back: f64,
            left: f64,
        }
        let mut best: Option<Spot> = None;
        for &shape in shapes {
            let size = shape.patch.size();
            for f in &self.free {
                let room = f.size();
                if room.x < size.x + SPACING || room.y < size.y + SPACING {
                    continue;
                }
                let back = f.low.y + size.y;
                let left = f.low.x;
                let is_better = best.as_ref().is_none_or(|own| {
                    if shape.clipped != own.shape.clipped {
                        !shape.clipped
                    } else {
                        back < own.back - SLACK
                            || (back <= own.back + SLACK && left < own.left - SLACK)
                    }
                });
                if is_better {
                    best = Some(Spot {
                        shape,
                        at: f.low,
                        back,
                        left,
                    });
                }
            }
        }
        best.map(|found| (found.shape, found.at))
    }
}
