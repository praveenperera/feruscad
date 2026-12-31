//! Rectangles on a bed, seen from above

use feruscad_kernel::{V2, v2};

/// A rectangle on the bed, seen from above. The middle of the bed is at x = y = 0
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Patch {
    pub(crate) low: V2,
    pub(crate) high: V2,
}

impl Patch {
    pub(crate) fn holds(self, b: Self) -> bool {
        self.low.x <= b.low.x
            && self.low.y <= b.low.y
            && self.high.x >= b.high.x
            && self.high.y >= b.high.y
    }

    pub(crate) fn meets(self, b: Self) -> bool {
        self.low.x < b.high.x
            && b.low.x < self.high.x
            && self.low.y < b.high.y
            && b.low.y < self.high.y
    }

    pub(crate) fn size(self) -> V2 {
        self.high - self.low
    }

    pub(crate) fn middle(self) -> V2 {
        (self.low + self.high) * 0.5
    }

    pub(crate) fn moved(self, by: V2) -> Self {
        Self {
            low: self.low + by,
            high: self.high + by,
        }
    }

    pub(crate) fn join(self, b: Self) -> Self {
        Self {
            low: v2(self.low.x.min(b.low.x), self.low.y.min(b.low.y)),
            high: v2(self.high.x.max(b.high.x), self.high.y.max(b.high.y)),
        }
    }
}

/// What has to stay free on both axes: nothing may reach past `from` and also begin before `to`
///
/// `from` may lie behind `to`. Then even what is thinner than the distance between them cannot be
/// there, since it would do both
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taken {
    pub(crate) from: V2,
    pub(crate) to: V2,
}

impl Taken {
    /// The largest rectangles in the `free` ones that keep clear of it, which overlap each other
    pub(crate) fn cut(self, free: &[Patch]) -> Vec<Patch> {
        let Self { from, to } = self;
        let mut next: Vec<Patch> = Vec::new();
        for &f in free {
            let is_clear =
                f.low.x >= to.x || f.high.x <= from.x || f.low.y >= to.y || f.high.y <= from.y;
            if is_clear {
                next.push(f);
                continue;
            }
            if from.x > f.low.x {
                let high = v2(from.x, f.high.y);
                next.push(Patch { high, ..f });
            }
            if to.x < f.high.x {
                let low = v2(to.x, f.low.y);
                next.push(Patch { low, ..f });
            }
            if from.y > f.low.y {
                let high = v2(f.high.x, from.y);
                next.push(Patch { high, ..f });
            }
            if to.y < f.high.y {
                let low = v2(f.low.x, to.y);
                next.push(Patch { low, ..f });
            }
        }
        let is_inside = |i: usize| {
            next.iter().enumerate().any(|(j, other)| {
                // of two equal ones, the first stays
                i != j && other.holds(next[i]) && (j < i || !next[i].holds(*other))
            })
        };
        let largest = (0..next.len()).filter(|&i| !is_inside(i));
        largest.map(|i| next[i]).collect()
    }
}
