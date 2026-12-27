//! Face connectivity of empty space and removable material across the print

use std::collections::HashSet;

use super::geometry::{Budget, Components, Point, sub};
use super::stack::{Slab, Stack};
use super::{
    BeadSegment, CheckReport, FeatureKind, FindingKind, Layer, SupportAccessCheck, Toolpath,
    Uncheckable,
};

const CELL: f64 = 0.2;
/// No point is farther from the center of a cell, so a bead of this radius always has one
const LEAST_RADIUS: f64 = 0.1415;
const MOST_AREA: usize = 16_000_000;
const MOST_CELLS: usize = 2_000_000_000;
const MOST_REGIONS: usize = 8_000_000;
/// What a row of a bead costs, next to eight of its cells
const ROW_STEPS: usize = 16;
const LEAST_STEPS: usize = 1_000_000_000;
const STEPS_PER_BEAD: usize = 2_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    Air,
    Support,
    Part,
}

struct Grid {
    origin: Point,
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

// a skirt, a brim or a prime tower comes off with the part
fn stays_or_supports(kind: FeatureKind) -> bool {
    kind.part() || kind.support()
}

impl BeadSegment {
    /// The X interval of the bead with a given radius at one Y
    fn across(&self, r: f64, y: f64) -> Option<(f64, f64)> {
        let (a, b) = (self.start, self.end);
        let mut out: Option<(f64, f64)> = None;
        let mut reach = |low: f64, high: f64| {
            out = Some(out.map_or((low, high), |(l, h)| (l.min(low), h.max(high))));
        };
        for [cx, cy] in [a, b] {
            let half = r * r - (y - cy) * (y - cy);
            if half >= 0.0 {
                reach(cx - half.sqrt(), cx + half.sqrt());
            }
        }
        // the shape is convex, so its ends in a row are on a cap or on one of the two long sides
        let [dx, dy] = sub(b, a);
        let long = (dx * dx + dy * dy).sqrt();
        if long > 0.0 && dy != 0.0 {
            for side in [r, -r] {
                let [nx, ny] = [-dy / long * side, dx / long * side];
                let t = (y - a[1] - ny) / dy;
                if (0.0..=1.0).contains(&t) {
                    let x = a[0] + nx + t * dx;
                    reach(x, x);
                }
            }
        }
        out
    }
}

impl Grid {
    fn new(path: &Toolpath, slabs: usize) -> Result<Self, Uncheckable> {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let beads = path.layers.iter().flat_map(|l| &l.segments);
        for bead in beads.filter(|b| stays_or_supports(b.feature)) {
            let r = bead.radius().max(LEAST_RADIUS);
            for i in 0..2 {
                lo[i] = lo[i].min(bead.start[i].min(bead.end[i]) - r);
                hi[i] = hi[i].max(bead.start[i].max(bead.end[i]) + r);
            }
        }
        let [width, height] = sub(hi, lo).map(|n| ((n / CELL).ceil() as usize).saturating_add(3));
        let area = width.saturating_mul(height);
        if area > MOST_AREA || area.saturating_mul(slabs) > MOST_CELLS {
            return Err(Uncheckable::GridLimit);
        }
        Ok(Self {
            origin: sub(lo, [CELL; 2]),
            width,
            height,
            cells: vec![Cell::Air; area],
        })
    }

    fn point(&self, x: usize, y: usize) -> Point {
        [
            self.origin[0] + x as f64 * CELL,
            self.origin[1] + y as f64 * CELL,
        ]
    }

    /// Visits the cells whose center is within a radius of a bead, row by row
    fn rows(
        &mut self,
        bead: &BeadSegment,
        r: f64,
        budget: &Budget,
        mut visit: impl FnMut(&mut [Cell]),
    ) {
        const EPS: f64 = 1e-9;
        let r = r + EPS;
        let [ox, oy] = self.origin;
        let first = |v: f64| (v / CELL).ceil().max(0.0) as usize;
        let last =
            |v: f64, most: usize| ((v / CELL).floor().max(-1.0) + 1.0).min(most as f64) as usize;
        let (low, high) = (
            bead.start[1].min(bead.end[1]),
            bead.start[1].max(bead.end[1]),
        );
        for j in first(low - r - oy)..last(high + r - oy, self.height) {
            let Some((a, b)) = bead.across(r, oy + j as f64 * CELL) else {
                continue;
            };
            let (from, to) = (first(a - ox), last(b - ox, self.width));
            if !budget.spend(ROW_STEPS + to.saturating_sub(from) / 8) {
                return;
            }
            let row = j * self.width;
            if let Some(cells) = self.cells.get_mut(row + from..row + to) {
                visit(cells);
            }
        }
    }

    fn paint_part(&mut self, bead: &BeadSegment, budget: &Budget) {
        // a thinner bead takes the nearest cells, so it cannot vanish and leave a hole in a wall
        let r = bead.radius().max(LEAST_RADIUS);
        self.rows(bead, r, budget, |cells| cells.fill(Cell::Part));
    }

    /// Tells whether some of the support is outside the part
    fn paint_support(&mut self, bead: &BeadSegment, budget: &Budget) -> bool {
        let mut is_seen = false;
        let r = bead.radius().max(LEAST_RADIUS);
        self.rows(bead, r, budget, |cells| {
            for cell in cells.iter_mut().filter(|c| **c != Cell::Part) {
                *cell = Cell::Support;
                is_seen = true;
            }
        });
        is_seen
    }

    /// Whether other support is right beside a bead that the part hides
    fn has_support_beside(&mut self, bead: &BeadSegment, budget: &Budget) -> bool {
        let mut is_near = false;
        let r = bead.radius().max(LEAST_RADIUS) + 1.5 * CELL;
        self.rows(bead, r, budget, |cells| {
            is_near = is_near || cells.contains(&Cell::Support);
        });
        is_near
    }
}

// each horizontal run of open cells needs only one connectivity label
struct Run {
    start: usize,
    end: usize,
    label: usize,
}

impl Run {
    fn connect(a: &[Run], b: &[Run], regions: &mut Components) {
        let (mut i, mut j) = (0, 0);
        while let (Some(left), Some(right)) = (a.get(i), b.get(j)) {
            if left.start < right.end && right.start < left.end {
                regions.join(left.label, right.label);
            }
            if left.end < right.end {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
}

/// Support in one run of open cells
struct Sample {
    layer: usize,
    label: usize,
    point: Point,
}

/// Which support beads were outside the part at some height
struct Seen {
    starts: Vec<usize>,
    beads: Vec<bool>,
}

impl Seen {
    fn new(path: &Toolpath) -> Self {
        let mut starts = Vec::with_capacity(path.layers.len());
        let mut beads = Vec::with_capacity(path.coverage.total_segments);
        for layer in &path.layers {
            starts.push(beads.len());
            beads.extend(layer.segments.iter().map(|b| !b.feature.support()));
        }
        Self { starts, beads }
    }
}

/// The layers of a slab with their beads of one kind that reach it
fn beads<'a>(
    path: &'a Toolpath,
    slab: &'a Slab,
    is_support: bool,
) -> impl Iterator<Item = (usize, usize, &'a BeadSegment)> {
    slab.layers.iter().flat_map(move |&k| {
        let layer: &Layer = &path.layers[k];
        let beads = layer.segments.iter().enumerate();
        beads
            .filter(move |(_, b)| {
                (if is_support {
                    b.feature.support()
                } else {
                    b.feature.part()
                }) && slab.covered_by(layer, b)
            })
            .map(move |(i, bead)| (k, i, bead))
    })
}

impl SupportAccessCheck {
    /// Records proven findings also when something else stays unknown
    pub(super) fn inspect(self, path: &Toolpath, report: &mut CheckReport) {
        if let Err(reason) = self.search(path, report) {
            report.doubt(reason);
        }
    }

    fn search(self, path: &Toolpath, report: &mut CheckReport) -> Result<(), Uncheckable> {
        let has = |layer: &Layer, own: fn(FeatureKind) -> bool| {
            layer.segments.iter().any(|s| own(s.feature))
        };
        if let Some(layer) = path
            .layers
            .iter()
            .find(|l| has(l, |kind| kind == FeatureKind::Unknown))
        {
            return Err(Uncheckable::FeatureLabels {
                feature_name: "support".into(),
                layer_index: layer.layer_index,
            });
        }
        if !path.layers.iter().any(|l| has(l, FeatureKind::support)) {
            return Ok(());
        }
        let too_much = || Uncheckable::WorkLimit("support".into());
        let stack = Stack::new(path, stays_or_supports).map_err(|_| too_much())?;
        let budget =
            Budget::new(LEAST_STEPS + STEPS_PER_BEAD.saturating_mul(path.coverage.total_segments));
        let mut grid = Grid::new(path, stack.0.len())?;
        let mut regions = Components::default();
        let exterior = regions.insert();
        let mut rows: Vec<Vec<Run>> = (0..grid.height).map(|_| Vec::new()).collect();
        let mut samples = Vec::new();
        let mut runs = Vec::new();
        let mut seen = Seen::new(path);
        let mut hidden = Vec::new();
        // heights without the part, which only count when there is more of it above
        let mut has_part = false;
        let mut is_open = false;
        for (k, slab) in stack.0.iter().enumerate() {
            grid.cells.fill(Cell::Air);
            for &layer in &slab.layers {
                // each bead of a layer is looked at for every slab
                budget.spend(path.layers[layer].segments.len());
            }
            let lower =
                |a: &usize, b: &usize| path.layers[*a].z_mm.total_cmp(&path.layers[*b].z_mm);
            let mut part: Option<usize> = None;
            for (layer, _, bead) in beads(path, slab, false) {
                grid.paint_part(bead, &budget);
                part = Some(part.map_or(layer, |own| std::cmp::min_by(own, layer, lower)));
            }
            // support has to survive the part whatever was printed first
            for (layer, i, bead) in beads(path, slab, true) {
                if grid.paint_support(bead, &budget) {
                    seen.beads[seen.starts[layer] + i] = true;
                } else {
                    hidden.push((layer, i));
                }
            }
            for (layer, i) in hidden.drain(..) {
                let own = seen.starts[layer] + i;
                if !seen.beads[own] {
                    let bead = &path.layers[layer].segments[i];
                    seen.beads[own] = grid.has_support_beside(bead, &budget);
                }
            }
            if budget.is_spent() {
                return Err(too_much());
            }
            let owner = slab.layers.iter().copied().min_by(lower);
            if let Some(k) = part {
                has_part = true;
                // without thickness in the file, this could as well be a wall that is not known
                if std::mem::take(&mut is_open) && path.coverage.inferred_heights > 0 {
                    let layer_index = path.layers[k].layer_index;
                    report.doubt(Uncheckable::LayerHeight { layer_index });
                }
            } else {
                is_open = has_part;
            }
            for (y, row) in grid.cells.chunks_exact(grid.width).enumerate() {
                runs.clear();
                let mut x = 0;
                while x < grid.width {
                    if row[x] == Cell::Part {
                        x += 1;
                        continue;
                    }
                    let start = x;
                    let mut support = None;
                    while x < grid.width && row[x] != Cell::Part {
                        if row[x] == Cell::Support {
                            support = Some(x);
                        }
                        x += 1;
                    }
                    let boundary = start == 0
                        || x == grid.width
                        || y == 0
                        || y + 1 == grid.height
                        || k == 0
                        || k + 1 == stack.0.len();
                    let label = if boundary {
                        exterior
                    } else {
                        let label = regions.insert();
                        if label >= MOST_REGIONS {
                            return Err(Uncheckable::GridLimit);
                        }
                        label
                    };
                    if let (false, Some(i), Some(layer)) = (boundary, support, owner) {
                        let point = grid.point(i, y);
                        samples.push(Sample {
                            layer,
                            label,
                            point,
                        });
                    }
                    runs.push(Run {
                        start,
                        end: x,
                        label,
                    });
                }
                // the preceding row is on this slab, the current row is still on the slab below
                if y > 0 {
                    Run::connect(&runs, &rows[y - 1], &mut regions);
                }
                Run::connect(&runs, &rows[y], &mut regions);
                std::mem::swap(&mut runs, &mut rows[y]);
            }
        }
        let mut told = HashSet::new();
        for Sample {
            layer,
            label,
            point,
        } in samples
        {
            let root = regions.root(label);
            if root != exterior && told.insert((layer, root)) {
                report.record(
                    &path.layers[layer],
                    "support",
                    FindingKind::TrappedSupport,
                    point,
                    0.0,
                    CELL,
                );
            }
        }
        if seen.beads.iter().all(|&own| own) {
            Ok(())
        } else {
            Err(Uncheckable::SupportResolution)
        }
    }
}
