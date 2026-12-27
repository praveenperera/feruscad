//! The free end of a stroke in one level cut, and how wide the stroke is behind it
//!
//! A disc close to a blunt or a round end touches the end before it touches both sides, so its size
//! says how far away the end is and not how wide the stroke is. The sides are measured across the
//! stroke instead, at each depth behind the farthest point of the end

use feruscad_kernel::trig::hypot;
use feruscad_kernel::{ShapeError, Triangle, V2, check_budget};

use super::ROUNDED;
use super::cut::{Seg, near};
use super::profile::{OPENS, SLIVER};

/// An edge that goes this far back toward the end, in mm, is no longer the side of a tip. Seams of
/// the mesh go back by less
const GOES_BACK: f64 = 2e-3;

/// An edge that gains less depth than this share of its length lies across the stroke, so it is a
/// part of the end and not a side
const ACROSS: f64 = 0.25;

/// The part of an outline that leads away from the end of a stroke
pub(super) struct Chain {
    pub(super) points: Vec<V2>,
    /// The faces whose edges these are
    pub(super) faces: Vec<Triangle>,
    /// Whether it goes on beyond the loaded faces
    pub(super) is_cut_off: bool,
}

/// A place behind the end of a stroke
#[derive(Clone, Copy, Debug)]
struct Place {
    /// How far it is behind the farthest point of the end
    depth: f64,
    /// How far it is to the left when looking toward the end
    aside: f64,
}

/// One side of a stroke from its end on, which never comes back toward the end
struct Flank(Vec<Place>);

impl Flank {
    fn new(places: impl Iterator<Item = Place>) -> Self {
        let mut out: Vec<Place> = Vec::new();
        for place in places {
            let deepest = out.last().map_or(0.0, |p| p.depth);
            if place.depth < deepest - GOES_BACK {
                break;
            }
            out.push(Place {
                depth: place.depth.max(deepest),
                ..place
            });
        }
        Self(out)
    }

    /// How deep the edges reach that lie across the stroke and belong to the end
    fn shoulder(&self) -> f64 {
        let mut deep = 0.0;
        for edge in self.0.windows(2) {
            let down = edge[1].depth - edge[0].depth;
            if down > ACROSS * hypot(down, edge[1].aside - edge[0].aside) {
                break;
            }
            deep = edge[1].depth;
        }
        deep
    }

    /// The place aside just before a depth, coming from the end. None behind the last edge
    fn until(&self, depth: f64) -> Option<f64> {
        let from = self.0.partition_point(|p| p.depth < depth);
        let after = self.0.get(from)?;
        let Some(before) = from.checked_sub(1).map(|i| self.0[i]) else {
            return (after.depth == depth).then_some(after.aside);
        };
        let part = (depth - before.depth) / (after.depth - before.depth);
        Some(before.aside + (after.aside - before.aside) * part)
    }

    /// The lowest and the highest place aside at one depth, which differ where an edge lies right
    /// across the stroke. None behind the last edge
    fn at(&self, depth: f64) -> Option<(f64, f64)> {
        let aside = self.until(depth)?;
        let from = self.0.partition_point(|p| p.depth < depth);
        let level = self.0[from..].iter().take_while(|p| p.depth == depth);
        Some(level.fold((aside, aside), |(low, high), p| {
            (low.min(p.aside), high.max(p.aside))
        }))
    }
}

/// The end of a stroke with both sides behind it, as far as they lead away from the end
pub(super) struct FreeEnd {
    /// The farthest point of the end
    apex: V2,
    toward_end: V2,
    /// The side whose edges lead to the end
    right: Flank,
    /// The side whose edges lead away from it
    left: Flank,
    /// Sorted
    faces: Vec<Triangle>,
}

impl FreeEnd {
    /// `right` and `left` are as seen when looking toward the end, and both start at the apex
    pub(super) fn new(apex: V2, toward_end: V2, right: Chain, left: Chain) -> Self {
        let mut end = Self {
            apex,
            toward_end,
            right: Flank(Vec::new()),
            left: Flank(Vec::new()),
            faces: Vec::new(),
        };
        let [right, left] = [right, left].map(|chain| {
            let flank = Flank::new(chain.points.iter().map(|&p| end.place(p)));
            // what comes back toward the end is no side, so it takes room
            let edges = flank.0.len().saturating_sub(1);
            end.faces.extend(chain.faces.into_iter().take(edges));
            flank
        });
        (end.right, end.left) = (right, left);
        end.faces.sort_unstable();
        end
    }

    fn place(&self, p: V2) -> Place {
        let from = p - self.apex;
        Place {
            depth: -from.dot(self.toward_end),
            aside: from.dot(self.toward_end.left()),
        }
    }

    /// How far a place is behind the farthest point of the end
    pub(super) fn depth(&self, p: V2) -> f64 {
        self.place(p).depth
    }

    fn point(&self, at: Place) -> V2 {
        self.apex - self.toward_end * at.depth + self.toward_end.left() * at.aside
    }

    /// The two sides at a depth, where they are closest
    fn between(&self, depth: f64) -> Option<(f64, f64)> {
        let (right, left) = (self.right.at(depth)?.1, self.left.at(depth)?.0);
        (right < left).then_some((right, left))
    }

    /// How wide the stroke is at a depth, by its two sides alone
    pub(super) fn span(&self, depth: f64) -> Option<f64> {
        self.between(depth).map(|(right, left)| left - right)
    }

    /// The middle between the two sides
    pub(super) fn middle(&self, depth: f64) -> Option<V2> {
        self.between(depth).map(|(right, left)| {
            self.point(Place {
                depth,
                aside: 0.5 * (right + left),
            })
        })
    }

    /// Where the two sides begin. What is before that is the flat or the round end itself
    pub(super) fn shoulder(&self) -> f64 {
        // rounding puts one corner of a flat end behind the other
        self.right.shoulder().max(self.left.shoulder()) + ROUNDED
    }

    /// The place just past the farthest point of the end, in front of its middle
    pub(super) fn ahead(&self) -> Option<V2> {
        let (right, left) = self.between(self.shoulder())?;
        Some(self.point(Place {
            depth: -ROUNDED,
            aside: 0.5 * (right + left),
        }))
    }

    /// Whether a place is between the two sides and at most so deep
    pub(super) fn holds(&self, p: V2, deepest: f64) -> bool {
        let Place { depth, aside } = self.place(p);
        depth <= deepest
            && self
                .between(depth)
                .is_some_and(|(right, left)| right <= aside && aside <= left)
    }

    /// The width up to where the sides are `least` apart, at every corner of them, as depth behind
    /// the shoulder and width. None if they do not get that far apart
    ///
    /// The sides are straight between their corners, so no notch in them is left out
    pub(super) fn opening(&self, least: f64) -> Result<Option<Vec<(f64, f64)>>, ShapeError> {
        let start = self.shoulder();
        let limit = start + least / OPENS + SLIVER;
        let Some(width) = self.span(start).filter(|&w| w < least) else {
            return Ok(None);
        };
        let mut depths: Vec<f64> = [&self.right, &self.left]
            .into_iter()
            .flat_map(|side| side.0.iter().map(|p| p.depth))
            .filter(|&depth| depth > start && depth < limit)
            .collect();
        depths.push(limit);
        depths.sort_by(f64::total_cmp);
        depths.dedup();
        let mut curve = vec![(0.0, width)];
        let mut last = curve[0];
        for depth in depths {
            check_budget()?;
            let behind = depth - start;
            // the stroke can get wide right up to the edge across its other end
            let (Some(right), Some(left)) = (self.right.until(depth), self.left.until(depth))
            else {
                return Ok(None);
            };
            let width = left - right;
            if width >= least {
                let part = (least - last.1) / (width - last.1);
                curve.push((last.0 + (behind - last.0) * part, least));
                return Ok(Some(curve));
            }
            let Some(width) = self.span(depth) else {
                return Ok(None);
            };
            last = (behind, width);
            curve.push(last);
        }
        Ok(None)
    }

    /// Whether the sides are at least so far apart everywhere between two depths
    pub(super) fn stays_open(&self, from: f64, to: f64, width: f64) -> Result<bool, ShapeError> {
        check_budget()?;
        let corners = [&self.right, &self.left]
            .into_iter()
            .flat_map(|side| side.0.iter().map(|p| p.depth))
            .filter(|&depth| depth > from && depth < to);
        Ok([from, to]
            .into_iter()
            .chain(corners)
            .all(|depth| self.span(depth).is_some_and(|w| w >= width)))
    }

    /// The room around a place between the sides, up to `most`, that anything but the two sides and
    /// the end leaves, such as a hole or a slot behind the end
    ///
    /// Material in front of the end or beside the stroke is behind air, so it takes no room
    pub(super) fn room(&self, c: V2, segs: &[Seg], most: f64) -> f64 {
        let mut best = most * most;
        for seg in segs {
            let q = near(c, seg.a, seg.b);
            let far = (q - c).dot(q - c);
            if far < best && self.faces.binary_search(&seg.face).is_err() && !self.is_behind_air(q)
            {
                best = far;
            }
        }
        best.sqrt()
    }

    /// Whether the end or one of the sides separates a place from the stroke
    fn is_behind_air(&self, p: V2) -> bool {
        let Place { depth, aside } = self.place(p);
        depth < 0.0
            || self
                .between(depth)
                .is_some_and(|(right, left)| aside < right || left < aside)
    }
}
