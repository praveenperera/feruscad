//! Exact segment queries with a per-layer bounding box tree

use std::cell::Cell;

use super::BeadSegment;

pub(super) type Point = [f64; 2];

/// Work that one check may take, so a small hostile file cannot stall it
pub(super) struct Budget(Cell<usize>);

impl Budget {
    pub(super) fn new(steps: usize) -> Self {
        Self(Cell::new(steps))
    }

    /// Takes some steps, or tells that they are used up
    pub(super) fn spend(&self, steps: usize) -> bool {
        let left = self.0.get().saturating_sub(steps);
        self.0.set(left);
        left > 0
    }

    pub(super) fn is_spent(&self) -> bool {
        self.0.get() == 0
    }
}

// connected bead ends and open grid rows both form undirected components
#[derive(Default)]
pub(super) struct Components(Vec<usize>);

impl Components {
    pub(super) fn insert(&mut self) -> usize {
        let id = self.0.len();
        self.0.push(id);
        id
    }

    pub(super) fn root(&mut self, mut id: usize) -> usize {
        while self.0[id] != id {
            self.0[id] = self.0[self.0[id]];
            id = self.0[id];
        }
        id
    }

    pub(super) fn join(&mut self, a: usize, b: usize) {
        let x = self.root(a);
        let y = self.root(b);
        self.0[x.max(y)] = x.min(y);
    }

    pub(super) fn count(&self) -> usize {
        self.0.iter().enumerate().filter(|&(i, &p)| i == p).count()
    }
}

pub(super) fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}

pub(super) fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

pub(super) fn scale(a: Point, s: f64) -> Point {
    [a[0] * s, a[1] * s]
}

pub(super) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(super) fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub(super) fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn closest(p: Point, a: Point, b: Point) -> Point {
    let d = sub(b, a);
    let denom = dot(d, d);
    if denom == 0.0 {
        return a;
    }
    add(a, scale(d, (dot(sub(p, a), d) / denom).clamp(0.0, 1.0)))
}

impl BeadSegment {
    pub(super) fn nearest(&self, p: Point) -> Point {
        closest(p, self.start, self.end)
    }

    pub(super) fn radius(&self) -> f64 {
        self.width_mm * 0.5
    }

    // closed parameter interval on the probe, including collinear shared edges
    pub(super) fn crossing(&self, a: Point, b: Point) -> Option<(f64, f64)> {
        let r = sub(b, a);
        let s = sub(self.end, self.start);
        let d = sub(self.start, a);
        let det = cross(r, s);
        if det != 0.0 {
            let t = cross(d, s) / det;
            let u = cross(d, r) / det;
            let inside = -1e-12..=1.0 + 1e-12;
            return (inside.contains(&t) && inside.contains(&u)).then_some((t, t));
        }
        if cross(d, r) != 0.0 || a == b {
            return None;
        }
        let t = dot(d, r) / dot(r, r);
        let u = dot(sub(self.end, a), r) / dot(r, r);
        let lo = t.min(u).max(0.0);
        let hi = t.max(u).min(1.0);
        (lo <= hi).then_some((lo, hi))
    }

    fn pair(&self, a: Point, b: Point) -> (Point, Point) {
        if a == b {
            return (a, self.nearest(a));
        }
        if let Some((t, _)) = self.crossing(a, b) {
            let p = add(a, scale(sub(b, a), t));
            return (p, p);
        }
        let pairs = [
            (a, self.nearest(a)),
            (b, self.nearest(b)),
            (closest(self.start, a, b), self.start),
            (closest(self.end, a, b), self.end),
        ];
        let distance = |&(p, q): &(Point, Point)| dot(sub(p, q), sub(p, q));
        pairs
            .into_iter()
            .min_by(|x, y| distance(x).total_cmp(&distance(y)))
            .expect("four endpoint pairs")
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Point,
    hi: Point,
}

impl Bounds {
    fn around(a: Point, b: Point, margin: f64) -> Self {
        Self {
            lo: [a[0].min(b[0]) - margin, a[1].min(b[1]) - margin],
            hi: [a[0].max(b[0]) + margin, a[1].max(b[1]) + margin],
        }
    }

    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|i| self.hi[i] >= other.lo[i] && other.hi[i] >= self.lo[i])
    }
}

struct Node {
    bounds: Bounds,
    children: Option<[usize; 2]>,
}

pub(super) struct Index<'a> {
    beads: Vec<&'a BeadSegment>,
    nodes: Vec<Node>,
}

impl<'a> Index<'a> {
    pub(super) fn new(beads: impl Iterator<Item = &'a BeadSegment>) -> Self {
        let mut index = Self {
            beads: beads.collect(),
            nodes: Vec::new(),
        };
        if !index.beads.is_empty() {
            Self::build(&mut index.beads, &mut index.nodes);
        }
        index
    }

    pub(super) fn beads(&self) -> &[&'a BeadSegment] {
        &self.beads
    }

    pub(super) fn any_point(&self) -> Option<Point> {
        self.beads.first().map(|b| b.start)
    }

    fn build(beads: &mut [&BeadSegment], nodes: &mut Vec<Node>) -> usize {
        let mut bounds = Bounds {
            lo: [f64::INFINITY; 2],
            hi: [f64::NEG_INFINITY; 2],
        };
        for bead in beads.iter() {
            let b = Bounds::around(bead.start, bead.end, bead.radius());
            for i in 0..2 {
                bounds.lo[i] = bounds.lo[i].min(b.lo[i]);
                bounds.hi[i] = bounds.hi[i].max(b.hi[i]);
            }
        }
        let id = nodes.len();
        nodes.push(Node {
            bounds,
            children: None,
        });
        if beads.len() > 8 {
            let [x, y] = sub(bounds.hi, bounds.lo);
            let axis = usize::from(y > x);
            let mid = beads.len() / 2;
            let center = |b: &BeadSegment| b.start[axis] + b.end[axis];
            beads.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
            let (left, right) = beads.split_at_mut(mid);
            nodes[id].children = Some([Self::build(left, nodes), Self::build(right, nodes)]);
        }
        id
    }

    pub(super) fn nearby(
        &self,
        a: Point,
        b: Point,
        margin: f64,
        budget: &Budget,
        mut visit: impl FnMut(&'a BeadSegment),
    ) {
        if !self.nodes.is_empty() {
            self.query(
                0,
                &self.beads,
                Bounds::around(a, b, margin),
                budget,
                &mut visit,
            );
        }
    }

    fn query(
        &self,
        id: usize,
        beads: &[&'a BeadSegment],
        area: Bounds,
        budget: &Budget,
        visit: &mut impl FnMut(&'a BeadSegment),
    ) {
        let node = &self.nodes[id];
        if !budget.spend(1) || !node.bounds.overlaps(area) {
            return;
        }
        if let Some([l, r]) = node.children {
            let (left, right) = beads.split_at(beads.len() / 2);
            self.query(l, left, area, budget, visit);
            self.query(r, right, area, budget, visit);
        } else if budget.spend(beads.len()) {
            for &bead in beads {
                if area.overlaps(Bounds::around(bead.start, bead.end, bead.radius())) {
                    visit(bead);
                }
            }
        }
    }

    /// The smallest gap below a limit, for beads with straight sides at two heights
    ///
    /// The signed distance between their Z spans is positive for air. Beads that share a height have only the gap in XY.
    /// A bead without a distance is left out
    pub(super) fn gap(
        &self,
        [a, b]: [Point; 2],
        radius: f64,
        limit: f64,
        budget: &Budget,
        air: impl Fn(&BeadSegment) -> Option<f64>,
    ) -> Option<(f64, Point)> {
        let mut best: Option<(f64, Point)> = None;
        self.nearby(a, b, radius + limit.max(0.0), budget, |bead| {
            let Some(air) = air(bead) else { return };
            let (p, q) = bead.pair(a, b);
            let d = length(sub(q, p));
            let beside = d - radius - bead.radius();
            // coordinates in G-code are rounded, so this much overlap is contact of two layers
            let gap = if air <= -0.005 {
                beside
            } else {
                length([beside.max(0.0), air.max(0.0)])
            };
            if gap < best.map_or(limit, |own| own.0) {
                let point = if d == 0.0 {
                    p
                } else {
                    add(p, scale(sub(q, p), (radius + beside * 0.5) / d))
                };
                best = Some((gap, point));
            }
        });
        best
    }
}
