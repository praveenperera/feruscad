//! How far what stops a part reaches into its way
//!
//! Seen along the way, a face of the part that points forward and a face of the other one that points
//! back at it cover the same place where they meet. Each goes on around that place for some distance
//! before it ends. Those two distances together are the depth there. As long as no place of either face
//! goes that far across the way against the other one, however both move, bend or turn, the two still
//! cover each other somewhere, and so the part cannot get past. So every place gives a lower end for how
//! far the two have to move apart, and the best place counts
//!
//! For a turn, "across the way" is the distance to the axis and the height along it

use std::collections::BinaryHeap;
use std::fmt;
use std::time::Duration;

use super::moves::PartMove;
use crate::bounds::Bounds;
use crate::budget::{Limit, is_short_of, limit_now};
use crate::error::{ShapeError, ShapeErrorKind};
use crate::ids::{Id, Side, Table, Triangle};
use crate::nearest::closest_on_triangle;
use crate::plane::{Axis, Direction, Plane};
use crate::region::segment_gap;
use crate::solid::Solid;
use crate::tree::{BoxTree, TreeKind, rank_of};
use crate::vector::{ORIGIN, V2, V3, v2, v3};

/// Faces that meet within this of a stop, in mm of the way, belong to it
const TOGETHER: f64 = 0.05;

/// The search for the depth of a stop ends here, in mm
pub const DEEPEST_STOP: f64 = 10.0;

/// What the calculation of a depth may be off by, in mm
const SAME: f64 = 5e-6;

/// A face that leans less than this against the way, as a part of its length, is beside the way
const LEANS: f64 = 1e-9;

/// How far a place on a plane and the nearest one of a triangle in it may be apart, in mm
const ROUNDING: f64 = 1e-9;

/// The search ends when no other place can be deeper by more than this part of the best one, or by so
/// many mm
const NO_BETTER: f64 = 0.005;
const NO_BETTER_MM: f64 = 0.001;

/// Triangles are not cut below this length in mm
const SHORTEST: f64 = 2e-3;

/// What all steps of a search may cost together, for all parts of an answer. Each step counts about as
/// many units as it takes time, and a count does not depend on the machine
const MOST_WORK: u64 = 20_000_000;

/// The units of a triangle that is looked at once, of a piece of one, of a piece against a triangle, and of
/// a chord of a line in a turn
const LOOK: u64 = 4;
const PIECE: u64 = 16;
const MEETING: u64 = 16;
const CHORD: u64 = 4;

/// After so many units, the search asks for the time and whether it has to stop
const ASKS: u64 = 1 << 18;

/// The search ends when the checks have no more time than this left, which the others need
const RESERVE: Duration = Duration::from_secs(1);

/// An edge in a turn is divided until its parts lie beside their chords by no more than this, in mm
const BESIDE: f64 = 0.02;

/// How exact the distance to an edge is in a turn, in mm
const RING_STEP: f64 = 1e-6;

/// How deep the contact is that stops a part
#[derive(Clone, Debug, PartialEq)]
pub struct StopDepth {
    /// The name of the other part that reaches the farthest into the way
    pub part: String,
    /// The part cannot get past while no place of the two moves aside by this much, in mm, across the way.
    /// 10 mm stand for anything deeper
    pub depth: f64,
}

/// What a search found out about a stop
#[derive(Clone, Debug, PartialEq)]
pub struct DepthSearch {
    /// The deepest contact. None if no place was found where faces meet
    pub deepest: Option<StopDepth>,
    /// Whether it used up its work before it was through, so that there may be a deeper place
    pub is_cut_short: bool,
}

impl DepthSearch {
    /// Shows that the stop is deeper than so many mm. Just as deep is not enough
    pub fn prove_deeper_than(&self, length: f64) -> Result<(), TooShallow> {
        match &self.deepest {
            Some(own) if own.depth > length + SAME => Ok(()),
            _ if self.is_cut_short => Err(TooShallow::CutShort),
            Some(_) => Err(TooShallow::Measured),
            None => Err(TooShallow::NoFaces),
        }
    }
}

/// Why a search does not show that a stop is deep enough
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooShallow {
    /// It looked everywhere, and no place is deeper
    Measured,
    /// It looked everywhere, and no faces meet
    NoFaces,
    /// It used up its work before it found a place that is deeper
    CutShort,
}

impl fmt::Display for TooShallow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Measured => "the search found no deeper contact",
            Self::NoFaces => "the search found no faces that meet there",
            Self::CutShort => {
                "the search used up its work before it found more, so the depth may be larger"
            }
        })
    }
}

/// Why a search tells no depth. None of it says anything about the stop
#[derive(Clone, Debug, PartialEq)]
pub enum DepthError {
    /// Another thread asked to stop
    Stopped,
    /// The budget has too little time left to spend some of it on this
    NoTime,
    /// A part cannot stand where it stops
    Shape(ShapeError),
}

impl fmt::Display for DepthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => Limit::Stopped.fmt(f),
            Self::NoTime => f.write_str("too little time is left to search for the depth"),
            Self::Shape(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for DepthError {}

impl From<ShapeError> for DepthError {
    fn from(e: ShapeError) -> Self {
        match e.kind {
            ShapeErrorKind::OverBudget(limit) => limit.into(),
            _ => Self::Shape(e),
        }
    }
}

impl From<Limit> for DepthError {
    fn from(limit: Limit) -> Self {
        match limit {
            Limit::Stopped => Self::Stopped,
            Limit::Time | Limit::Triangles => Self::NoTime,
        }
    }
}

/// How deep the contact is that stops parts which go together after `travel`, which
/// [`play_of`](super::play_of) gives for the same solids and the same way
///
/// Of several contacts, the deepest counts. It is never more than there is, but for the facets of round
/// faces. It says nothing about strength
///
/// The search ends after a fixed amount of work, and then the deepest place so far counts
pub fn stop_depth(
    parts: &[&Solid],
    others: &[(&str, &Solid)],
    going: PartMove,
    travel: f64,
) -> Result<DepthSearch, DepthError> {
    depth_within(parts, others, going, travel, MOST_WORK)
}

fn depth_within(
    parts: &[&Solid],
    others: &[(&str, &Solid)],
    going: PartMove,
    travel: f64,
    most_work: u64,
) -> Result<DepthSearch, DepthError> {
    let going = going.with_ratio(if going.ratio() < 0.0 { -1.0 } else { 1.0 });
    let view = View::of(going)?;
    let there = parts
        .iter()
        .map(|part| part.moved(going.at(travel)))
        .collect::<Result<Vec<_>, _>>()?;
    let others: Vec<_> = others
        .iter()
        .filter(|(_, other)| {
            let room = other.bounds().grown(TOGETHER);
            there.iter().any(|part| room.touches(part.bounds()))
        })
        .collect();
    let solids: Vec<&Solid> = others.iter().map(|(_, other)| *other).collect();
    let mut search = Search::new(&there, &solids, view, most_work);
    let is_cut_short = match search.run() {
        Ok(()) => false,
        Err(Ended::UsedUp) => true,
        Err(Ended::Failed(e)) => return Err(e),
    };
    Ok(DepthSearch {
        deepest: search.by.map(|other| StopDepth {
            part: others[other].0.into(),
            depth: search.best.min(DEEPEST_STOP),
        }),
        is_cut_short,
    })
}

/// Why a search ends early
enum Ended {
    /// It used up its work, so the best place so far counts
    UsedUp,
    Failed(DepthError),
}

/// The units of work that a search has left
struct Work {
    left: u64,
    until_asked: u64,
}

impl Work {
    fn new(units: u64) -> Self {
        Self {
            left: units,
            until_asked: 0,
        }
    }

    fn spend(&mut self, units: u64) -> Result<(), Ended> {
        if units > self.left {
            self.left = 0;
            return Err(Ended::UsedUp);
        }
        self.left -= units;
        if units < self.until_asked {
            self.until_asked -= units;
            return Ok(());
        }
        self.until_asked = ASKS;
        if let Some(limit) = limit_now() {
            return Err(Ended::Failed(limit.into()));
        }
        if is_short_of(RESERVE) {
            return Err(Ended::Failed(DepthError::NoTime));
        }
        Ok(())
    }
}

/// What is across the way, and what is ahead
#[derive(Clone, Copy)]
enum View {
    Slide { along: Direction, across: Plane },
    Turn { around: Axis, sense: f64 },
}

impl View {
    fn of(going: PartMove) -> Result<Self, ShapeError> {
        Ok(match going {
            PartMove::Slide { along, ratio } => {
                let along = if ratio < 0.0 { along.reversed() } else { along };
                let across = Plane::facing(ORIGIN, along)?;
                Self::Slide { along, across }
            }
            PartMove::Turn { around, ratio } => Self::Turn {
                around,
                sense: ratio,
            },
        })
    }

    /// Where a place goes. Its length is 1 for a slide, and the distance to the axis for a turn
    fn ahead(self, p: V3) -> V3 {
        match self {
            Self::Slide { along, .. } => along.vector(),
            Self::Turn { around, sense } => {
                around.direction.vector().cross(p - around.through) * sense
            }
        }
    }

    /// Where a place is across the way
    fn flat(self, p: V3) -> V2 {
        match self {
            Self::Slide { across, .. } => across.to_local(p),
            Self::Turn { around, .. } => {
                let (way, from) = (around.direction.vector(), p - around.through);
                v2(way.cross(from).len(), way.dot(from))
            }
        }
    }

    /// The distance across the way from a place to a line, or a little less. For one that is farther than
    /// `within`, any distance beyond that
    fn gap(self, from: V2, [a, b]: [V3; 2], within: f64) -> Gap {
        match self {
            Self::Slide { .. } => Gap {
                size: segment_gap(from, self.flat(a), self.flat(b)),
                share: 0.5,
                work: 1,
            },
            Self::Turn { .. } => self.ring_gap(from, [a, b], within),
        }
    }

    /// The same for a turn, which makes a curve of the line
    fn ring_gap(self, from: V2, [a, b]: [V3; 2], within: f64) -> Gap {
        let at = |share: f64| self.flat(a + (b - a) * share);
        let mut least = f64::INFINITY;
        let (mut most, mut share) = [0.0, 1.0]
            .map(|share| ((at(share) - from).len(), share))
            .into_iter()
            .fold((f64::INFINITY, 0.0), |best, own| {
                if own.0 < best.0 { own } else { best }
            });
        let mut open = vec![[0.0, 1.0]];
        let mut work = 0;
        while let Some([start, end]) = open.pop() {
            work += CHORD;
            let half = (start + end) / 2.0;
            let (chord, beside) = self.chord([start, end].map(|share| a + (b - a) * share));
            let low = segment_gap(from, chord[0], chord[1]) - beside;
            let here = (at(half) - from).len();
            if here < most {
                (most, share) = (here, half);
            }
            if low >= least || low > most.min(within) {
                continue;
            }
            if beside <= RING_STEP {
                least = low;
            } else {
                open.extend([[start, half], [half, end]]);
            }
        }
        Gap {
            size: least.clamp(0.0, most),
            share,
            work,
        }
    }

    /// The straight line between the ends of a line as seen across the way, and how far the line itself
    /// may lie beside it. In a turn that is the square of its length over eight times the distance to
    /// the axis
    fn chord(self, [a, b]: [V3; 2]) -> ([V2; 2], f64) {
        let chord = [a, b].map(|p| self.flat(p));
        let beside = match self {
            Self::Slide { .. } => 0.0,
            Self::Turn { .. } => {
                let long = (b - a).len();
                let inner = (self.flat((a + b) * 0.5).x - long / 2.0).max(0.0);
                (long * long / (8.0 * inner)).min(long / 2.0)
            }
        };
        (chord, beside)
    }

    /// The part of a line around one of its places, which is all of it for a slide
    fn near_part(self, line: [V3; 2], share: f64, within: f64) -> [V3; 2] {
        let [a, b] = line;
        let length = (b - a).len();
        if matches!(self, Self::Slide { .. }) || length <= within {
            return line;
        }
        [-1.0, 1.0].map(|side| a + (b - a) * (share + side * within / length).clamp(0.0, 1.0))
    }

    /// The box around a line across the way, without the third side
    fn room_of(self, line: [V3; 2]) -> Bounds {
        let (chord, beside) = self.chord(line);
        Bounds::of(&chord.map(|p| v3(p.x, p.y, 0.0))).grown(beside)
    }
}

/// The distance across the way from a place to a line
struct Gap {
    /// In mm, or a little less
    size: f64,
    /// Where on the line a place comes close, as a share of its length
    share: f64,
    /// The units that it took
    work: u64,
}

/// The stretch of a line, as shares of its length, where a number is above zero that changes evenly
/// along it
fn above_zero([start, end]: [f64; 2]) -> Option<[f64; 2]> {
    match (start > LEANS, end > LEANS) {
        (true, true) => Some([0.0, 1.0]),
        (true, false) => Some([0.0, (start / (start - end)).min(1.0)]),
        (false, true) => Some([(start / (start - end)).max(0.0), 1.0]),
        (false, false) => None,
    }
}

/// Where a face ends that is nearest to a place
#[derive(Clone, Copy)]
struct End {
    gap: f64,
    /// With the share of its length where it is near. None if it is farther than [`DEEPEST_STOP`]
    line: Option<([V3; 2], f64)>,
}

impl End {
    /// The distances from some places of a piece to this end. No place between them is farther from it
    /// than their mean, with the same weights that give the place from them
    fn most_at(self, seen: &Seen, places: &[V2]) -> Vec<f64> {
        let Some((line, share)) = self.line else {
            return vec![DEEPEST_STOP; places.len()];
        };
        let near = seen.view.near_part(line, share, 2.0 * seen.radius);
        let ([a, b], beside) = seen.view.chord(near);
        places
            .iter()
            .map(|&at| segment_gap(at, a, b) + beside + seen.bulge)
            .collect()
    }
}

/// All lines where a connected face ends
struct Ends {
    lines: Vec<[V3; 2]>,
    /// Their boxes across the way
    tree: BoxTree,
}

impl Ends {
    fn new(view: View, lines: Vec<[V3; 2]>, work: &mut Work) -> Result<Self, Ended> {
        let mut open = lines;
        let mut lines = Vec::with_capacity(open.len());
        while let Some([a, b]) = open.pop() {
            work.spend(LOOK)?;
            if view.chord([a, b]).1 <= BESIDE {
                lines.push([a, b]);
            } else {
                let half = (a + b) * 0.5;
                open.extend([[a, half], [half, b]]);
            }
        }
        let tree = BoxTree::new(lines.iter().map(|&line| view.room_of(line)).collect());
        Ok(Self { lines, tree })
    }

    fn nearest(&self, view: View, from: V2, work: &mut Work) -> Result<End, Ended> {
        let probe = Bounds::point(v3(from.x, from.y, 0.0));
        let gap2 = |i: u32| self.tree.nodes[i as usize].bounds.gap2(probe);
        let mut end = End {
            gap: DEEPEST_STOP,
            line: None,
        };
        let mut open = Vec::new();
        if !self.tree.nodes.is_empty() {
            open.push(0);
        }
        while let Some(i) = open.pop() {
            work.spend(1)?;
            if gap2(i) >= end.gap * end.gap {
                continue;
            }
            match self.tree.nodes[i as usize].kind {
                TreeKind::Leaf { first, count } => {
                    for &id in &self.tree.order[TreeKind::leaf(first, count)] {
                        let id = id as usize;
                        if self.tree.boxes[id].gap2(probe) >= end.gap * end.gap {
                            continue;
                        }
                        let line = self.lines[id];
                        let gap = view.gap(from, line, end.gap);
                        work.spend(gap.work)?;
                        if gap.size < end.gap {
                            end = End {
                                gap: gap.size,
                                line: Some((line, gap.share)),
                            };
                        }
                    }
                }
                TreeKind::Branch { right } => {
                    let (left, right) = (i + 1, right);
                    if gap2(left) <= gap2(right) {
                        open.extend([right, left]);
                    } else {
                        open.extend([left, right]);
                    }
                }
            }
        }
        Ok(end)
    }
}

/// Which way the faces point that count
#[derive(Clone, Copy)]
enum Facing {
    Ahead,
    Back,
}

/// The faces of a solid that point along the way, or back
struct Faces<'a> {
    solid: &'a Solid,
    view: View,
    facing: Facing,
    /// The connected face of each triangle that a search came to, as a row of `ends`
    face_of: Table<Triangle, Option<u32>>,
    ends: Vec<Ends>,
}

impl<'a> Faces<'a> {
    fn new(solid: &'a Solid, view: View, facing: Facing) -> Self {
        Self {
            solid,
            view,
            facing,
            face_of: Table::filled(solid.triangle_count(), None),
            ends: Vec::new(),
        }
    }

    /// How much a triangle points the right way at a place, which changes evenly over it
    fn lean(&self, t: Triangle, p: V3) -> f64 {
        let lean = self.solid.normal(t).unit().dot(self.view.ahead(p));
        match self.facing {
            Facing::Ahead => lean,
            Facing::Back => -lean,
        }
    }

    fn counts(&self, t: Triangle) -> bool {
        self.counts_on(t, self.solid.triangle(t))
    }

    /// Whether a triangle points the right way anywhere on a piece of it
    fn counts_on(&self, t: Triangle, piece: [V3; 3]) -> bool {
        piece.iter().any(|&p| self.lean(t, p) > LEANS)
    }

    /// Where the face ends that a triangle belongs to, nearest to a place on that triangle
    ///
    /// A face can wind over itself, as that of a thread does. Then an end of another winding counts
    /// too, which is never too far
    fn end_near(&mut self, t: Triangle, p: V3, work: &mut Work) -> Result<End, Ended> {
        if self.lean(t, p) <= LEANS {
            return Ok(End {
                gap: 0.0,
                line: Some(([p, p], 0.5)),
            });
        }
        let face = match self.face_of[t] {
            Some(face) => face,
            None => self.find_face(t, work)?,
        };
        self.ends[face as usize].nearest(self.view, self.view.flat(p), work)
    }

    /// Finds all of the face around a triangle, with its ends
    fn find_face(&mut self, t: Triangle, work: &mut Work) -> Result<u32, Ended> {
        let face = self.ends.len() as u32;
        let mut ends = Vec::new();
        let mut open = vec![t];
        self.face_of[t] = Some(face);
        while let Some(t) = open.pop() {
            work.spend(LOOK)?;
            for next in self.add_ends(t, &mut ends).into_iter().flatten() {
                if self.face_of[next].is_none() {
                    self.face_of[next] = Some(face);
                    open.push(next);
                }
            }
        }
        self.ends.push(Ends::new(self.view, ends, work)?);
        Ok(face)
    }

    /// Adds the lines where the part of a triangle that points the right way ends, and tells the
    /// triangles behind the other ones
    fn add_ends(&self, t: Triangle, ends: &mut Vec<[V3; 2]>) -> [Option<Triangle>; 3] {
        let mut turns = Vec::new();
        let beyond = t.sides().map(|h| {
            let [a, b] = [h, h.after()].map(|h: Side| self.solid.corner(h));
            let at = |share: f64| a + (b - a) * share;
            let next = self.solid.pair()[h].triangle();
            let own = [a, b].map(|p| self.lean(t, p));
            let [start, end] = above_zero(own)?;
            turns.extend((own[0] <= LEANS).then(|| at(start)));
            turns.extend((own[1] <= LEANS).then(|| at(end)));
            let both = above_zero([a, b].map(|p| self.lean(next, p)))
                .map(|[low, high]| [low.max(start), high.min(end)])
                .filter(|[low, high]| low < high);
            let Some([low, high]) = both else {
                ends.push([at(start), at(end)]);
                return None;
            };
            let rest = [[start, low], [high, end]].into_iter();
            ends.extend(rest.filter(|[from, to]| from < to).map(|own| own.map(at)));
            Some(next)
        });
        if let &[from, to] = &turns[..] {
            ends.push([from, to]);
        }
        beyond
    }
}

/// Which of the parts that go may meet which of the others
#[derive(Clone, Copy)]
struct Pair {
    part: usize,
    other: usize,
}

/// A piece of a triangle of a part that goes
struct Piece {
    pair: Pair,
    of: Triangle,
    corners: [V3; 3],
}

impl Piece {
    fn middle(&self) -> V3 {
        let [a, b, c] = self.corners;
        (a + b + c) * (1.0 / 3.0)
    }

    /// Both halves of it, cut across its longest side. None for one that is small enough
    fn halves(&self) -> Option<[Self; 2]> {
        let long = |k: usize| (self.corners[(k + 1) % 3] - self.corners[k]).len();
        let k = (1..3).fold(0, |best, k| if long(k) > long(best) { k } else { best });
        if long(k) < SHORTEST {
            return None;
        }
        let [a, b, c] = [k, k + 1, k + 2].map(|k| self.corners[k % 3]);
        let half = (a + b) * 0.5;
        let piece = |corners| Self { corners, ..*self };
        Some([piece([a, half, c]), piece([half, b, c])])
    }
}

/// A piece as seen across the way
struct Seen {
    view: View,
    middle: V3,
    /// No place of the piece is farther from the middle
    radius: f64,
    /// How far a place of the piece may be from where others around it put it. Zero for a slide
    bulge: f64,
    /// The way at the middle
    ahead: V3,
    /// No place of the piece goes a shorter way than this, as the length of [`View::ahead`]
    least_ahead: f64,
}

impl Seen {
    fn new(view: View, piece: &Piece) -> Self {
        let middle = piece.middle();
        let radius = piece.corners.map(|p| (p - middle).len());
        let radius = radius.into_iter().fold(0.0, f64::max);
        let (least_ahead, bulge) = match view {
            View::Slide { .. } => (1.0, 0.0),
            View::Turn { .. } => {
                let inner = (view.flat(middle).x - radius).max(0.0);
                let bulge = (radius * radius / (2.0 * inner)).min(2.0 * radius);
                (inner, bulge)
            }
        };
        Self {
            view,
            middle,
            radius,
            bulge,
            ahead: view.ahead(middle).unit(),
            least_ahead,
        }
    }

    /// The corners of the part of the piece that may meet a triangle at the stop. None at all if they
    /// have no more than a border in common
    fn met_part(&self, piece: &Piece, corners: [V3; 3], normal: V3) -> Vec<V3> {
        let slopes = piece
            .corners
            .map(|p| self.view.ahead(p).dot(normal).abs() / self.least_ahead);
        let slope = slopes.into_iter().fold(0.0, f64::max).min(1.0);
        let reach = TOGETHER * slope + ROUNDING;
        let gap = |p: V3| (corners[0] - p).dot(normal);
        // the way changes its direction along the piece by no more than this
        let drift = match self.view {
            View::Slide { .. } => 0.0,
            View::Turn { .. } => (2.0 * self.radius / self.least_ahead).min(2.0) * TOGETHER,
        };
        let mut shape = cut_off(&piece.corners, |p| gap(p) - reach);
        shape = cut_off(&shape, |p| -gap(p) - reach);
        for k in 0..3 {
            let [a, b, c] = [k, k + 1, k + 2].map(|k| corners[k % 3]);
            let out = (b - a).cross(self.ahead).unit();
            let out = if (c - a).dot(out) > 0.0 { -out } else { out };
            shape = cut_off(&shape, |p| (p - a).dot(out) - drift + ROUNDING);
        }
        shape
    }
}

/// The part of a flat shape where a number is not above zero that changes evenly over it
fn cut_off(shape: &[V3], size: impl Fn(V3) -> f64) -> Vec<V3> {
    let mut kept = Vec::with_capacity(shape.len() + 1);
    for (i, &a) in shape.iter().enumerate() {
        let b = shape[(i + 1) % shape.len()];
        let (own, next) = (size(a), size(b));
        if own <= 0.0 {
            kept.push(a);
        }
        if (own < 0.0 && next > 0.0) || (own > 0.0 && next < 0.0) {
            kept.push(a + (b - a) * (own / (own - next)));
        }
    }
    kept
}

/// The numbers below `count` in an order that soon comes near to each of them, so that the first ones
/// give a fair picture of a fine mesh
fn scattered(count: usize) -> impl Iterator<Item = usize> {
    const GOLDEN: f64 = 0.618_033_988_749_894_9;
    let divides = |mut a: usize, mut b: usize| {
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let mut stride = ((count as f64 * GOLDEN) as usize).max(1);
    while divides(stride, count) > 1 {
        stride += 1;
    }
    let stride = if count > 0 { stride % count } else { 0 };
    let mut at = 0usize;
    (0..count).map(move |_| {
        let own = at;
        let room = count - at;
        at = if stride >= room {
            stride - room
        } else {
            at + stride
        };
        own
    })
}

/// The search for the deepest place between parts where they stop and the others
struct Search<'a> {
    parts: Vec<Faces<'a>>,
    others: Vec<Faces<'a>>,
    /// The triangles of each of the others
    trees: Vec<BoxTree>,
    view: View,
    best: f64,
    /// The one of the others where the best place is
    by: Option<usize>,
    /// Pieces that may have a better place, with the most that is possible there
    open: BinaryHeap<(u64, usize)>,
    pieces: Vec<Piece>,
    work: Work,
    stack: Vec<u32>,
    near: Vec<u32>,
}

impl<'a> Search<'a> {
    fn new(parts: &'a [Solid], others: &[&'a Solid], view: View, most_work: u64) -> Self {
        let faces = |solid, facing| Faces::new(solid, view, facing);
        Self {
            parts: parts.iter().map(|own| faces(own, Facing::Ahead)).collect(),
            others: others.iter().map(|own| faces(own, Facing::Back)).collect(),
            trees: others.iter().map(|own| own.tree(TOGETHER)).collect(),
            view,
            best: 0.0,
            by: None,
            open: BinaryHeap::new(),
            pieces: Vec::new(),
            work: Work::new(most_work),
            stack: Vec::new(),
            near: Vec::new(),
        }
    }

    /// Looks at whole triangles first, and then at pieces of the most promising ones. If there are too
    /// many triangles, half of the work is for the pieces
    fn run(&mut self) -> Result<(), Ended> {
        let triangles = self.candidates()?;
        let mut whole = scattered(triangles.len()).map(|i| triangles[i]);
        let for_pieces = self.work.left / 2;
        while self.best < DEEPEST_STOP {
            let enough = rank_of(self.enough());
            let promising = self.open.peek().filter(|(most, _)| *most > enough);
            let promising = promising.map(|&(_, i)| i);
            let triangle = match promising {
                Some(_) if self.work.left <= for_pieces => None,
                _ => whole.next(),
            };
            if let Some((pair, of)) = triangle {
                let corners = self.parts[pair.part].solid.triangle(of);
                self.look(Piece { pair, of, corners })?;
            } else if let Some(i) = promising {
                self.open.pop();
                for half in self.pieces[i].halves().into_iter().flatten() {
                    self.look(half)?;
                }
            } else {
                break;
            }
        }
        Ok(())
    }

    /// The triangles that point ahead and are near to one of the others
    fn candidates(&mut self) -> Result<Vec<(Pair, Triangle)>, Ended> {
        let mut all = Vec::new();
        for other in &self.others {
            self.work
                .spend(LOOK * other.solid.triangle_count() as u64)?;
        }
        for (part, own) in self.parts.iter().enumerate() {
            for (other, far) in self.others.iter().enumerate() {
                let room = far.solid.bounds().grown(TOGETHER);
                if !room.touches(own.solid.bounds()) {
                    continue;
                }
                let pair = Pair { part, other };
                for t in (0..own.solid.triangle_count()).map(Triangle::new) {
                    self.work.spend(1)?;
                    if room.touches(Bounds::of(&own.solid.triangle(t))) && own.counts(t) {
                        all.push((pair, t));
                    }
                }
            }
        }
        Ok(all)
    }

    /// The depth that makes another place worth a search
    fn enough(&self) -> f64 {
        self.best + (self.best * NO_BETTER).max(NO_BETTER_MM)
    }

    /// Measures the depth on a piece, and keeps the piece if another place of it may be better
    fn look(&mut self, piece: Piece) -> Result<(), Ended> {
        self.work.spend(PIECE)?;
        let Pair { part, other } = piece.pair;
        if !self.parts[part].counts_on(piece.of, piece.corners) {
            return Ok(());
        }
        let seen = Seen::new(self.view, &piece);
        let mut near = std::mem::take(&mut self.near);
        near.clear();
        let bounds = Bounds::of(&piece.corners);
        self.trees[other].collect(bounds, &mut self.stack, &mut near);
        let most = self.measure(&piece, &seen, &near);
        self.near = near;
        let most = most?;
        if most > self.enough() {
            self.open.push((rank_of(most), self.pieces.len()));
            self.pieces.push(piece);
        }
        Ok(())
    }

    /// Counts the depth where a place of a part meets one of the others, with the ends of both faces
    fn keep(&mut self, other: usize, [p, q]: [V3; 2], [own, far]: [End; 2]) {
        let aside = (self.view.flat(p) - self.view.flat(q)).len();
        let depth = own.gap + far.gap - aside;
        if depth > self.best {
            self.best = depth;
            self.by = Some(other);
        }
    }

    /// Measures the depth on a piece against each of some triangles, in the middle of the piece or of
    /// what it has in common with the triangle, and gives the most that is possible anywhere on it
    fn measure(&mut self, piece: &Piece, seen: &Seen, near: &[u32]) -> Result<f64, Ended> {
        let Pair { part, other } = piece.pair;
        let p = seen.middle;
        let solid = self.others[other].solid;
        let mut own: Option<End> = None;
        let mut most = 0.0f64;
        for t in near.iter().map(|&t| Triangle::new(t as usize)) {
            self.work.spend(MEETING)?;
            if !self.others[other].counts(t) {
                continue;
            }
            let met = seen.met_part(piece, solid.triangle(t), solid.normal(t).unit());
            if met.is_empty() {
                continue;
            }
            let own = match own {
                Some(end) => end,
                None => *own.insert(self.parts[part].end_near(piece.of, p, &mut self.work)?),
            };
            let (q, is_met) = met_from(solid, p, seen.ahead, t);
            let far = self.others[other].end_near(t, q, &mut self.work)?;
            if is_met {
                self.keep(other, [p, q], [own, far]);
            } else {
                let p = met.iter().fold(ORIGIN, |sum, &p| sum + p) * (1.0 / met.len() as f64);
                let (q, is_met) = met_from(solid, p, self.view.ahead(p).unit(), t);
                if is_met {
                    let own = self.parts[part].end_near(piece.of, p, &mut self.work)?;
                    let far = self.others[other].end_near(t, q, &mut self.work)?;
                    self.keep(other, [p, q], [own, far]);
                }
            }
            let places: Vec<V2> = met.into_iter().map(|p| self.view.flat(p)).collect();
            let sums = own.most_at(seen, &places).into_iter();
            let sums = sums.zip(far.most_at(seen, &places)).map(|(a, b)| a + b);
            most = sums.fold(most, f64::max);
        }
        Ok(most)
    }
}

/// The place of a triangle that a place of a part comes to, and whether it does so at the stop.
/// Otherwise it is one near to that
fn met_from(solid: &Solid, p: V3, ahead: V3, t: Triangle) -> (V3, bool) {
    let corners = solid.triangle(t);
    let normal = solid.normal(t).unit();
    let slope = ahead.dot(normal);
    if slope.abs() <= LEANS {
        return (closest_on_triangle(p, corners), false);
    }
    let way = (corners[0] - p).dot(normal) / slope;
    let there = p + ahead * way;
    let q = closest_on_triangle(there, corners);
    let is_met = way.abs() <= TOGETHER && (q - there).len() <= ROUNDING;
    (q, is_met)
}

#[cfg(test)]
mod tests {
    use super::{DepthSearch, TooShallow, depth_within, scattered};
    use crate::motion::PartMove;
    use crate::plane::Direction;
    use crate::primitive::{BoxPosition, block};
    use crate::vector::v3;

    #[test]
    fn a_search_that_used_up_its_work_says_so() {
        let low = block(v3(20.0, 20.0, 5.0), BoxPosition::Corner(v3(0.0, 0.0, 0.0))).unwrap();
        let shelf = BoxPosition::Corner(v3(19.6, -5.0, 5.0));
        let shelf = block(v3(10.0, 30.0, 3.0), shelf).unwrap();
        let up = PartMove::Slide {
            along: Direction::Z,
            ratio: 1.0,
        };
        let found_with = |work| depth_within(&[&low], &[("shelf", &shelf)], up, 0.0, work).unwrap();
        let searches: Vec<DepthSearch> = (0..)
            .map(|i| found_with(20 * i))
            .take_while(|found| found.is_cut_short)
            .collect();
        let depths: Vec<f64> = searches
            .iter()
            .filter_map(|found| Some(found.deepest.as_ref()?.depth))
            .collect();
        assert!(!depths.is_empty() && depths.len() < searches.len());
        assert!(depths.iter().all(|own| (0.06..0.4 + 1e-9).contains(own)));
        for found in &searches {
            assert_eq!(found.prove_deeper_than(0.5), Err(TooShallow::CutShort));
            let proven = found.prove_deeper_than(0.05);
            assert_eq!(proven.is_ok(), found.deepest.is_some());
        }
        let whole = found_with(super::MOST_WORK);
        assert_eq!(whole.prove_deeper_than(0.5), Err(TooShallow::Measured));
    }

    #[test]
    fn scattered_visits_every_index_even_past_32_bit_products() {
        assert_eq!(scattered(0).collect::<Vec<_>>(), Vec::<usize>::new());
        assert_eq!(scattered(1).collect::<Vec<_>>(), vec![0]);
        assert_eq!(scattered(2).collect::<Vec<_>>(), vec![0, 1]);

        let count = 128_880usize;
        let mut seen = vec![false; count];
        let mut first_step = None;
        for (i, at) in scattered(count).enumerate() {
            assert!(at < count, "index {at} out of range at step {i}");
            assert!(!seen[at], "duplicate index {at} at step {i}");
            seen[at] = true;
            if i == 1 {
                first_step = Some(at);
            }
            if let Some(stride) = first_step {
                let expected = ((i as u128 * stride as u128) % count as u128) as usize;
                assert_eq!(at, expected, "mismatch at step {i}");
            }
        }
        assert!(seen.into_iter().all(|was| was));
    }
}
