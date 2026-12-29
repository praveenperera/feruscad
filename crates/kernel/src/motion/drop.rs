//! How far a part falls until it meets another one

use super::support::{Block, Side, Spot};
use crate::affine::Affine;
use crate::bounds::Bounds;
use crate::ids::Id;
use crate::placement::Placement;
use crate::plane::Direction;
use crate::solid::Solid;
use crate::tree::{BoxTree, TreeKind};
use crate::vector::{ORIGIN, V2, V3, v2, v3};
use crate::winding::Surrounding;

/// A place where two parts share less than this across the way down holds nothing, in mm. Parts
/// whose sides only touch share no more than rounding
const LEDGE: f64 = 1e-3;

/// A part that is this much too deep in another one still rests on it, in mm
pub(super) const SUNK: f64 = 1e-3;

/// Faces this close to upright hold nothing, as a share of their size
const UPRIGHT: f64 = 1e-6;

/// Corners that meet within this way meet at once, in mm
pub(super) const AT_ONCE: f64 = 1e-6;

/// How far a part falls until it meets another one, and where they meet then
#[derive(Clone, Copy, Debug)]
pub(super) struct Touchdown {
    pub(super) fall: f64,
    pub(super) place: V3,
}

/// Turns everything so that `up` points along z
pub(super) fn frame_with(up: Direction) -> Affine {
    let w = up.vector();
    let side = if w.x.abs() < 0.6 {
        Direction::X
    } else {
        Direction::Y
    };
    let u = side.vector().cross(w).unit();
    let v = w.cross(u);
    Affine {
        x: v3(u.x, v.x, w.x),
        y: v3(u.y, v.y, w.y),
        z: v3(u.z, v.z, w.z),
        origin: ORIGIN,
    }
}

/// The faces of a part in the place that it has, with the way up along z
pub(super) struct Hanging<'a> {
    solid: &'a Solid,
    tree: &'a BoxTree,
    /// Tells what is inside of the part, where it is modeled
    around: Surrounding,
    place: Affine,
    /// Takes a place back to where it was before the part got to where it is
    back: Placement,
    points: Vec<V3>,
    faces: Vec<[V3; 3]>,
    /// For each node of the tree, a box around all of its faces
    all: Vec<Bounds>,
    /// For each node of the tree, a box around its faces that look down
    lower: Vec<Bounds>,
    /// The same for those that look up
    upper: Vec<Bounds>,
}

impl<'a> Hanging<'a> {
    pub(super) fn new(solid: &'a Solid, tree: &'a BoxTree) -> Self {
        let count = tree.nodes.len();
        let mut h = Self {
            solid,
            tree,
            around: Surrounding::of(solid, tree),
            place: Affine::IDENTITY,
            back: Placement::STILL,
            points: solid.points().as_slice().to_vec(),
            all: vec![Bounds::NONE; count],
            faces: solid.places().collect(),
            lower: vec![Bounds::NONE; count],
            upper: vec![Bounds::NONE; count],
        };
        h.put(Affine::IDENTITY);
        h
    }

    /// Moves the part to a place
    pub(super) fn put(&mut self, place: Affine) {
        self.place = place;
        self.back = Placement::of_rigid(place).inverse();
        // about six triangles share each point
        for (there, &p) in self.points.iter_mut().zip(self.solid.points().iter()) {
            *there = place.point(p);
        }
        let corners = self.solid.corners().as_slice().as_chunks::<3>().0;
        for (face, corners) in self.faces.iter_mut().zip(corners) {
            *face = corners.map(|p| self.points[p.row()]);
        }
        // the children of a node come after it
        for (i, node) in self.tree.nodes.iter().enumerate().rev() {
            match node.kind {
                TreeKind::Branch { right } => {
                    let right = right as usize;
                    self.all[i] = self.all[i + 1].join(self.all[right]);
                    self.lower[i] = self.lower[i + 1].join(self.lower[right]);
                    self.upper[i] = self.upper[i + 1].join(self.upper[right]);
                }
                TreeKind::Leaf { first, count } => {
                    let (mut all, mut down, mut up) = (Bounds::NONE, Bounds::NONE, Bounds::NONE);
                    for &t in &self.tree.order[TreeKind::leaf(first, count)] {
                        let p = self.faces[t as usize];
                        let z = (p[1] - p[0]).cross(p[2] - p[0]).z;
                        all = all.join(Bounds::of(&p));
                        if z < 0.0 {
                            down = down.join(Bounds::of(&p));
                        }
                        if z > 0.0 {
                            up = up.join(Bounds::of(&p));
                        }
                    }
                    self.all[i] = all;
                    self.lower[i] = down;
                    self.upper[i] = up;
                }
            }
        }
    }

    pub(super) fn place(&self) -> Affine {
        self.place
    }

    /// Where a place was before the part got to where it is
    pub(super) fn modeled(&self, p: V3) -> V3 {
        self.back.point(p)
    }

    /// Whether a place is inside of the part where it is now
    fn has_inside(&self, p: V3) -> bool {
        self.around.winding(self.modeled(p), &mut Vec::new()) > 0.5
    }

    /// Whether this solid contains a place in the up-aligned frame
    fn contains_here(&self, p: V3) -> bool {
        let all = self.all[0];
        p.x >= all.low.x
            && p.x <= all.high.x
            && p.y >= all.low.y
            && p.y <= all.high.y
            && p.z >= all.low.z
            && p.z <= all.high.z
            && self.has_inside(p)
    }

    /// Where faces that look down are above ones of `other` that look up, by less than `limit`
    pub(super) fn spots(&self, other: &Self, limit: f64, sunk: f64) -> Vec<Spot> {
        let mut out = Vec::new();
        let all = self.first_of_spots(other, limit, sunk, |spot| {
            out.push(spot);
            None::<()>
        });
        debug_assert!(all.is_none());
        out
    }

    /// The first answer that `ask` has for one of the [`spots`](Self::spots)
    pub(super) fn first_of_spots<T>(
        &self,
        other: &Self,
        limit: f64,
        sunk: f64,
        mut ask: impl FnMut(Spot) -> Option<T>,
    ) -> Option<T> {
        let mut open = vec![(0usize, 0usize)];
        while let Some((i, j)) = open.pop() {
            if !falls_onto(self.lower[i], other.upper[j], limit, sunk) {
                continue;
            }
            match (self.tree.nodes[i].kind, other.tree.nodes[j].kind) {
                (
                    TreeKind::Leaf { first, count },
                    TreeKind::Leaf {
                        first: second,
                        count: more,
                    },
                ) => {
                    for &s in &other.tree.order[TreeKind::leaf(second, more)] {
                        let q = other.faces[s as usize];
                        let bounds = Bounds::of(&q);
                        for &t in &self.tree.order[TreeKind::leaf(first, count)] {
                            let p = self.faces[t as usize];
                            if falls_onto(Bounds::of(&p), bounds, limit, sunk)
                                && let Some(spot) = facet_spot(p, q, limit, sunk, other)
                                && let Some(answer) = ask(spot)
                            {
                                return Some(answer);
                            }
                        }
                    }
                }
                (TreeKind::Branch { right }, TreeKind::Leaf { .. }) => {
                    open.extend([(i + 1, j), (right as usize, j)]);
                }
                (TreeKind::Leaf { .. }, TreeKind::Branch { right }) => {
                    open.extend([(i, j + 1), (i, right as usize)]);
                }
                (TreeKind::Branch { right }, TreeKind::Branch { right: far }) => {
                    if self.lower[i].size().len() >= other.upper[j].size().len() {
                        open.extend([(i + 1, j), (right as usize, j)]);
                    } else {
                        open.extend([(i, j + 1), (i, far as usize)]);
                    }
                }
            }
        }
        None
    }

    /// The middle of the highest block of nothing but material below `b.top`, if it is not below
    /// `b.lowest`. Heights are those of `side`
    pub(super) fn material(&self, side: Side, b: Block) -> Option<f64> {
        let low = b.lowest - b.deep;
        let room = Room {
            low: b.at - v2(b.wide, b.wide),
            high: b.at + v2(b.wide, b.wide),
            heights: [low, b.top],
        };
        // from where to where each face in that room goes, and whether material is below it
        let mut faces = Vec::new();
        let mut open = vec![0usize];
        while let Some(i) = open.pop() {
            if !room.touches(side, self.all[i]) {
                continue;
            }
            match self.tree.nodes[i].kind {
                TreeKind::Branch { right } => open.extend([i + 1, right as usize]),
                TreeKind::Leaf { first, count } => {
                    for &t in &self.tree.order[TreeKind::leaf(first, count)] {
                        let p = self.faces[t as usize];
                        if let Some(span) = room.span_of(side, p) {
                            let n = (p[1] - p[0]).cross(p[2] - p[0]);
                            faces.push((span, side.height(n.z) >= 0.0));
                        }
                    }
                }
            }
        }
        let mut top = b.top;
        loop {
            // what is lower by itself belongs to another layer
            let next = faces
                .iter()
                .filter(|([_, high], is_top)| *is_top && *high >= top - AT_ONCE)
                .fold(top, |least, ([low, _], _)| least.min(*low));
            if next >= top {
                break;
            }
            top = next;
        }
        let middle = top - b.deep;
        let is_empty = |[low, high]: [f64; 2]| high < middle - b.deep || low > top - AT_ONCE;
        if middle < b.lowest || !faces.iter().all(|(span, _)| is_empty(*span)) {
            return None;
        }
        // no face is in the block, so one place of it tells for all of it
        let center = b.at.at_height(side.height(middle));
        self.has_inside(center).then_some(middle)
    }

    /// From where to where it is solid on the upright line through a place inside of it
    pub(super) fn span_at(&self, p: V3) -> [f64; 2] {
        let mut span = [f64::NEG_INFINITY, f64::INFINITY];
        for q in &self.faces {
            let beside = |e: usize| {
                let (from, to) = (q[e], q[(e + 1) % 3]);
                let (along, there) = (to - from, p - from);
                along.x * there.y - along.y * there.x
            };
            let sides = [beside(0), beside(1), beside(2)];
            // a line through an edge meets both of its triangles
            let is_through = sides.iter().all(|&s| s >= 0.0) || sides.iter().all(|&s| s <= 0.0);
            let across = (q[1] - q[0]).cross(q[2] - q[0]);
            if !is_through || across.z == 0.0 {
                continue;
            }
            let z = q[0].z - (across.x * (p.x - q[0].x) + across.y * (p.y - q[0].y)) / across.z;
            if z <= p.z {
                span[0] = span[0].max(z);
            } else {
                span[1] = span[1].min(z);
            }
        }
        span
    }

    /// How far it falls straight down until it rests on `other`, if it ever does and that is less
    /// than `limit`
    ///
    /// This is the smallest distance along the upright lines through both, from a face of the one
    /// that looks down to one of the other that looks up. Faces above each other in another order
    /// hold nothing, so sides that touch do not count as a rest. `sunk` is how much too deep it may
    /// be in the other one and still rest on it
    pub(super) fn landing(&self, other: &Self, limit: f64, sunk: f64) -> Option<Touchdown> {
        let mut best = limit;
        let mut found = None;
        let mut open = vec![(0usize, 0usize)];
        while let Some((i, j)) = open.pop() {
            if !falls_onto(self.lower[i], other.upper[j], best, sunk) {
                continue;
            }
            match (self.tree.nodes[i].kind, other.tree.nodes[j].kind) {
                (
                    TreeKind::Leaf { first, count },
                    TreeKind::Leaf {
                        first: second,
                        count: more,
                    },
                ) => {
                    for &s in &other.tree.order[TreeKind::leaf(second, more)] {
                        let q = other.faces[s as usize];
                        let bounds = Bounds::of(&q);
                        if !falls_onto(self.lower[i], bounds, best, sunk) {
                            continue;
                        }
                        for &t in &self.tree.order[TreeKind::leaf(first, count)] {
                            let p = self.faces[t as usize];
                            if !falls_onto(Bounds::of(&p), bounds, best, sunk) {
                                continue;
                            }
                            if let Some(l) = facet_landing(p, q, sunk, other)
                                && l.fall < best
                            {
                                best = l.fall;
                                found = Some(l);
                            }
                        }
                    }
                }
                (TreeKind::Branch { right }, TreeKind::Leaf { .. }) => {
                    open.extend(self.lower_first(i + 1, right as usize).map(|i| (i, j)));
                }
                (TreeKind::Leaf { .. }, TreeKind::Branch { right }) => {
                    open.extend(other.higher_first(j + 1, right as usize).map(|j| (i, j)));
                }
                (TreeKind::Branch { right }, TreeKind::Branch { right: far }) => {
                    if self.lower[i].size().len() >= other.upper[j].size().len() {
                        open.extend(self.lower_first(i + 1, right as usize).map(|i| (i, j)));
                    } else {
                        open.extend(other.higher_first(j + 1, far as usize).map(|j| (i, j)));
                    }
                }
            }
            if best == 0.0 {
                break;
            }
        }
        found
    }

    /// Two halves of a node of the part that falls. The one that is nearer to the ground comes
    /// last, and so has its turn first
    fn lower_first(&self, one: usize, two: usize) -> [usize; 2] {
        if self.lower[one].low.z <= self.lower[two].low.z {
            [two, one]
        } else {
            [one, two]
        }
    }

    fn higher_first(&self, one: usize, two: usize) -> [usize; 2] {
        if self.upper[one].high.z >= self.upper[two].high.z {
            [two, one]
        } else {
            [one, two]
        }
    }
}

/// An upright column between two heights
struct Room {
    low: V2,
    high: V2,
    heights: [f64; 2],
}

impl Room {
    fn touches(&self, side: Side, b: Bounds) -> bool {
        let [from, to] = [side.height(b.low.z), side.height(b.high.z)];
        b.low.x <= self.high.x
            && self.low.x <= b.high.x
            && b.low.y <= self.high.y
            && self.low.y <= b.high.y
            && from.min(to) <= self.heights[1]
            && self.heights[0] <= from.max(to)
    }

    /// From where to where a triangle goes in the column
    fn span_of(&self, side: Side, p: [V3; 3]) -> Option<[f64; 2]> {
        let mut shape = p.map(|c| v3(c.x, c.y, side.height(c.z))).to_vec();
        // how far a corner is on the wrong side of each wall
        let walls: [&dyn Fn(V3) -> f64; 6] = [
            &|p| self.low.x - p.x,
            &|p| p.x - self.high.x,
            &|p| self.low.y - p.y,
            &|p| p.y - self.high.y,
            &|p| self.heights[0] - p.z,
            &|p| p.z - self.heights[1],
        ];
        for past in walls {
            let mut cut = Vec::with_capacity(shape.len() + 1);
            for (k, &here) in shape.iter().enumerate() {
                let next = shape[(k + 1) % shape.len()];
                let (one, two) = (past(here), past(next));
                if one <= 0.0 {
                    cut.push(here);
                }
                if (one > 0.0 && two < 0.0) || (one < 0.0 && two > 0.0) {
                    cut.push(here + (next - here) * (one / (one - two)));
                }
            }
            shape = cut;
        }
        let low = shape.iter().map(|p| p.z).reduce(f64::min)?;
        let high = shape.iter().map(|p| p.z).reduce(f64::max)?;
        Some([low, high])
    }
}

/// The middle of what two triangles have above each other, if the upper one is less than `limit`
/// above the lower one there
fn facet_spot(p: [V3; 3], q: [V3; 3], limit: f64, sunk: f64, other: &Hanging<'_>) -> Option<Spot> {
    let [m, n] = [p, q].map(across_if_flat);
    let (m, n) = (m.filter(|m| m.z < 0.0)?, n.filter(|n| n.z > 0.0)?);
    let shape = shared_from_above(p, q);
    let shape = shape.corners();
    let &start = shape.first()?;
    let (mut twice, mut sum) = (0.0, v2(0.0, 0.0));
    for w in shape[1..].windows(2) {
        let part = (w[0] - start).cross(w[1] - start);
        twice += part;
        sum = sum + (w[0] + w[1] + start) * (part / 3.0);
    }
    if twice == 0.0 {
        return None;
    }
    let at = sum * (1.0 / twice);
    let heights = [height(p[0], m, at), height(q[0], n, at)];
    let fall = heights[0] - heights[1];
    if fall >= limit || fall < -sunk {
        return None;
    }
    // when the upper face lies below the lower one, the lower solid must still reach down past it,
    // or the upper part is only hanging in empty air beneath a shelf
    if fall < -AT_ONCE {
        let mut chosen = None;
        if other.contains_here(at.at_height(heights[0] - AT_ONCE)) {
            chosen = Some((at, heights));
        } else {
            // an L-shelf can have a solid wall beside a thin overhang under the same top triangle
            'corners: for step in [0.05, 1e-3] {
                for &s in shape {
                    let pt = s + (at - s) * step;
                    let h = [height(p[0], m, pt), height(q[0], n, pt)];
                    let f = h[0] - h[1];
                    if f < limit && f >= -sunk && other.contains_here(pt.at_height(h[0] - AT_ONCE))
                    {
                        chosen = Some((pt, h));
                        break 'corners;
                    }
                }
            }
        }
        let (at, heights) = chosen?;
        return Some(Spot {
            at,
            area: twice.abs() / 2.0,
            heights,
        });
    }
    Some(Spot {
        at,
        area: twice.abs() / 2.0,
        heights,
    })
}

/// How high the plane through a corner and across a direction is at a place
fn height(corner: V3, across: V3, at: V2) -> f64 {
    corner.z - (across.x * (at.x - corner.x) + across.y * (at.y - corner.y)) / across.z
}

/// The direction across a triangle that is not upright
fn across_if_flat(t: [V3; 3]) -> Option<V3> {
    let across = (t[1] - t[0]).cross(t[2] - t[0]);
    (across.z.abs() > UPRIGHT * across.len()).then_some(across)
}

/// Whether something in the first box can fall onto something in the second by less than `best`
fn falls_onto(a: Bounds, b: Bounds, best: f64, sunk: f64) -> bool {
    a.low.x < b.high.x
        && b.low.x < a.high.x
        && a.low.y < b.high.y
        && b.low.y < a.high.y
        && a.high.z >= b.low.z - sunk
        && a.low.z - b.high.z < best
}

/// Most corners that three cuts leave of a triangle, also when rounding bends its sides
///
/// A cut keeps the corners on its one side and adds one for each side that it goes through. That
/// makes 4 out of 3, 6 out of 4 and 9 out of 6 at most
const MOST_CORNERS: usize = 9;

/// A flat shape with few corners
struct Outline {
    corners: [V2; MOST_CORNERS],
    count: usize,
}

impl Outline {
    const NOTHING: Self = Self {
        corners: [v2(0.0, 0.0); MOST_CORNERS],
        count: 0,
    };

    fn corners(&self) -> &[V2] {
        &self.corners[..self.count]
    }

    fn push(&mut self, corner: V2) {
        self.corners[self.count] = corner;
        self.count += 1;
    }

    /// What is on the left of a line
    fn left_of(&self, from: V2, along: V2) -> Self {
        let corners = self.corners();
        let mut cut = Self::NOTHING;
        let side = |p: V2| along.cross(p - from);
        let Some(&start) = corners.first() else {
            return cut;
        };
        let first = side(start);
        let mut one = first;
        for (k, &here) in corners.iter().enumerate() {
            let (next, two) = match corners.get(k + 1) {
                Some(&next) => (next, side(next)),
                None => (start, first),
            };
            if one >= 0.0 {
                cut.push(here);
            }
            if (one > 0.0 && two < 0.0) || (one < 0.0 && two > 0.0) {
                cut.push(here + (next - here) * (one / (one - two)));
            }
            one = two;
        }
        cut
    }
}

/// What two triangles cover together as seen from above. The second one goes around to the left
fn shared_from_above(p: [V3; 3], q: [V3; 3]) -> Outline {
    let flat = |x: V3| v2(x.x, x.y);
    let mut shape = Outline::NOTHING;
    for x in p {
        shape.push(flat(x));
    }
    for e in 0..3 {
        let from = flat(q[e]);
        shape = shape.left_of(from, flat(q[(e + 1) % 3]) - from);
        if shape.count < 3 {
            return Outline::NOTHING;
        }
    }
    shape
}

/// How far one triangle falls until it meets another one below it
fn facet_landing(p: [V3; 3], q: [V3; 3], sunk: f64, other: &Hanging<'_>) -> Option<Touchdown> {
    let [m, n] = [p, q].map(across_if_flat);
    let (m, n) = (m.filter(|m| m.z < 0.0)?, n.filter(|n| n.z > 0.0)?);
    let shape = shared_from_above(p, q);
    let shape = shape.corners();
    let &start = shape.first()?;
    let (mut twice, mut long) = (0.0f64, 0.0f64);
    for (k, &here) in shape.iter().enumerate() {
        twice += (here - start).cross(shape[(k + 1) % shape.len()] - start);
        for &earlier in &shape[..k] {
            long = long.max((here - earlier).len());
        }
    }
    if twice.abs() <= LEDGE * long {
        return None;
    }
    let fall = |s: V2| height(p[0], m, s) - height(q[0], n, s);
    let (mut least, mut most) = (fall(start), fall(start));
    for &s in shape {
        (least, most) = (least.min(fall(s)), most.max(fall(s)));
    }
    if most < -sunk {
        return None;
    }
    // when the whole overlap lies below the lower face, the lower solid must reach down past it,
    // or the upper part is only hanging in empty air beneath a shelf
    if most < -AT_ONCE {
        let center =
            shape.iter().copied().fold(v2(0.0, 0.0), |a, b| a + b) * (1.0 / shape.len() as f64);
        let holds = |xy: V2| other.contains_here(xy.at_height(height(p[0], m, xy) - AT_ONCE));
        let supported = holds(center) || shape.iter().any(|&s| holds(s + (center - s) * 1e-3));
        if !supported {
            return None;
        }
    }
    // the middle of the corners that meet first
    let (mut sum, mut count) = (v2(0.0, 0.0), 0.0f64);
    for &at in shape {
        if fall(at) <= least + AT_ONCE {
            sum = sum + at;
            count += 1.0;
        }
    }
    let at = sum * (1.0 / count);
    Some(Touchdown {
        fall: least.max(0.0),
        place: v3(at.x, at.y, height(q[0], n, at)),
    })
}
