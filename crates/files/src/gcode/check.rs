//! Feature expectations and measurements on deposited tracks

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::f64::consts::{FRAC_PI_4, PI, TAU};

use feruscad_kernel::trig::atan2;
use thiserror::Error;

use super::geometry::{Budget, Components, Index, Point, add, cross, dot, length, scale, sub};
use super::stack::{Slab, Stack, TooManyCrossings};
use super::{BeadSegment, FeatureKind, Layer, ObjectId, Toolpath};

const EPS: f64 = 1e-9;
/// How far outside its nominal radius the wall of a bore can start in mm, as with a chamfer
const BORE_WALL_REACH: f64 = 1.0;
/// A wider break in the wall, as of a slot, makes it no bore
const MOST_BARE_ARC: f64 = FRAC_PI_4;
/// Tracks closer than this in mm are one pass. Two that lie side by side are at least a thin line apart
const SAME_PASS: f64 = 0.1;
/// Heights in G-code are rounded, so faces this close in mm are one
pub(super) const ROUNDING: f64 = 0.0101;
const LEAST_STEPS: usize = 20_000_000;
const STEPS_PER_BEAD: usize = 200;

type Inspect<'a> = dyn Fn(&Print, &Budget, &mut CheckReport) + 'a;

/// Invalid input to a feature expectation
#[derive(Debug, Error, PartialEq, Eq)]
#[error("invalid toolpath expectation: {0}")]
pub struct InvalidSpec(&'static str);

fn name(text: &str) -> Result<String, InvalidSpec> {
    if text.trim().is_empty() {
        return Err(InvalidSpec("empty name"));
    }
    Ok(text.to_owned())
}

fn valid(p: Point) -> bool {
    p.iter().all(|v| v.abs() <= 1e9)
}

/// Limits on height in mm, with both ends
#[derive(Debug, Clone, Copy)]
pub struct ZRange {
    pub(super) low: f64,
    pub(super) high: f64,
}

impl ZRange {
    /// Include every layer that shares some height with low through high, also one that is only partly between them
    ///
    /// A layer has its top and not its bottom, so a single height between two layers is of the lower one. Heights
    /// within 0.01 mm are the same
    pub fn new(low: f64, high: f64) -> Result<Self, InvalidSpec> {
        if !valid([low, high]) || low > high {
            return Err(InvalidSpec("expected ordered finite Z limits"));
        }
        Ok(Self { low, high })
    }

    /// Whether a layer, slab or bead between two heights shares some height with the range
    ///
    /// Its top belongs to it and its bottom does not. So one that ends where the range starts is in the range, and
    /// one that starts where the range ends is not. Less than the rounding at the upper end is no overlap
    ///
    /// This is the only rule for what is in a range, so no check skips a height that another one looks at
    pub(super) fn overlaps(self, bottom: f64, top: f64) -> bool {
        // a thin range can be all inside the plastic with less than the usual rounding
        let least = ((self.high - self.low) * 0.5).clamp(0.001, ROUNDING);
        self.low - ROUNDING <= top && bottom < self.high - least
    }

    fn holds(self, layer: &Layer, bead: &BeadSegment) -> bool {
        self.overlaps(layer.z_mm - bead.height_mm, layer.z_mm)
    }
}

/// The print with what several checks need of it
struct Print<'a> {
    path: &'a Toolpath,
    stack: Stack,
    indexes: Vec<OnceCell<Index<'a>>>,
    /// The lowest bottom of the beads of each layer
    bottoms: Vec<f64>,
    /// Whether some bead of each layer has a type
    known: Vec<bool>,
    /// Positions of the layers by height, and in print order at the same height
    by_height: Vec<usize>,
}

impl<'a> Print<'a> {
    fn new(path: &'a Toolpath) -> Result<Self, TooManyCrossings> {
        let bottom = |layer: &Layer| {
            let heights = layer.segments.iter().map(|b| b.height_mm);
            layer.z_mm - heights.fold(0.0, f64::max)
        };
        let layers = &path.layers;
        let known = |l: &Layer| l.segments.iter().any(|b| b.feature != FeatureKind::Unknown);
        let mut by_height: Vec<_> = (0..layers.len()).collect();
        by_height.sort_by(|&a, &b| layers[a].z_mm.total_cmp(&layers[b].z_mm));
        Ok(Self {
            path,
            stack: Stack::new(path, FeatureKind::part)?,
            indexes: layers.iter().map(|_| OnceCell::new()).collect(),
            bottoms: layers.iter().map(bottom).collect(),
            known: layers.iter().map(known).collect(),
            by_height,
        })
    }

    fn index(&self, layer: usize) -> &Index<'a> {
        self.indexes[layer].get_or_init(|| Index::new(self.path.layers[layer].segments.iter()))
    }

    /// The layers with some bead in a range. Their other beads can be outside it
    fn reaching(&self, range: ZRange) -> impl Iterator<Item = usize> {
        let layers = self.path.layers.iter().zip(&self.bottoms).enumerate();
        layers.filter_map(move |(k, (l, &low))| range.overlaps(low, l.z_mm).then_some(k))
    }

    /// The beads across a slab whose box is near a segment
    fn beads_near(
        &self,
        slab: &Slab,
        [a, b]: [Point; 2],
        margin: f64,
        budget: &Budget,
    ) -> Vec<&'a BeadSegment> {
        let mut out = Vec::new();
        for &k in &slab.layers {
            let layer = &self.path.layers[k];
            self.index(k).nearby(a, b, margin, budget, |bead| {
                if slab.covered_by(layer, bead) {
                    out.push(bead);
                }
            });
        }
        out
    }

    /// Tells where a feature should be but the print has no plastic at any place
    fn inspect_height(
        &self,
        name: &str,
        range: ZRange,
        center: Point,
        budget: &Budget,
        report: &mut CheckReport,
    ) {
        if self.stack.within(range).next().is_none() {
            report.doubt(Uncheckable::NoLayers(name.to_owned()));
            return;
        }
        let by_height = self.by_height.iter();
        let mut layers = by_height.map(|&k| &self.path.layers[k]).peekable();
        let mut below = None;
        // the gaps are in the order of their heights as well, so one pass finds the layers below all of them
        for (from, to) in self.stack.gaps(range) {
            while let Some(layer) = layers.next_if(|l| l.z_mm <= from + ROUNDING) {
                budget.spend(1);
                below = Some(layer);
            }
            if !budget.spend(1) {
                return;
            }
            report.findings.push(ToolpathFinding {
                feature_name: name.to_owned(),
                kind: FindingKind::UnprintedHeight,
                layer_index: below.map_or(1, |l: &Layer| l.layer_index),
                z_mm: from,
                measured_mm: 0.0,
                required_mm: to - from,
                location_xy: center,
            });
        }
    }
}

/// A cylindrical opening centered at a fixed XY point
#[derive(Debug)]
pub struct BoreSpec {
    name: String,
    center_xy: Point,
    nominal_diameter_mm: f64,
    min_clear_diameter_mm: f64,
    z_range: ZRange,
}

impl BoreSpec {
    /// Require a positive clear diameter up to the nominal diameter
    pub fn new(
        label: &str,
        center_xy: Point,
        nominal_diameter_mm: f64,
        min_clear_diameter_mm: f64,
        z_range: ZRange,
    ) -> Result<Self, InvalidSpec> {
        if !valid(center_xy)
            || !valid([nominal_diameter_mm, min_clear_diameter_mm])
            || min_clear_diameter_mm <= 0.0
            || min_clear_diameter_mm > nominal_diameter_mm
        {
            return Err(InvalidSpec("invalid bore center or diameters"));
        }
        Ok(Self {
            name: name(label)?,
            center_xy,
            nominal_diameter_mm,
            min_clear_diameter_mm,
            z_range,
        })
    }

    /// Designed diameter before slicing
    pub fn nominal_diameter_mm(&self) -> f64 {
        self.nominal_diameter_mm
    }

    fn inspect(&self, print: &Print, budget: &Budget, report: &mut CheckReport) {
        print.inspect_height(&self.name, self.z_range, self.center_xy, budget, report);
        for k in print.reaching(self.z_range) {
            self.inspect_opening(&print.path.layers[k], print.index(k), budget, report);
            if budget.is_spent() {
                return;
            }
        }
        for slab in print.stack.within(self.z_range) {
            self.inspect_wall(print, slab, budget, report);
            if budget.is_spent() {
                return;
            }
        }
    }

    fn inspect_opening(
        &self,
        layer: &Layer,
        index: &Index,
        budget: &Budget,
        report: &mut CheckReport,
    ) {
        let p = self.center_xy;
        let required = self.min_clear_diameter_mm;
        // the axis of the bore goes through all heights of the range
        let inside = |b: &BeadSegment| self.z_range.holds(layer, b).then_some(f64::NEG_INFINITY);
        if let Some((gap, _)) = index.gap([p, p], 0.0, required * 0.5, budget, inside) {
            let diameter = 2.0 * gap.max(0.0);
            if diameter <= EPS || diameter + EPS < required {
                let kind = if diameter <= EPS {
                    FindingKind::ClosedBore
                } else {
                    FindingKind::ShrunkBore
                };
                report.record(layer, &self.name, kind, p, diameter, required);
            }
        }
    }

    /// An empty place is only a bore where walls go around it
    fn inspect_wall(&self, print: &Print, slab: &Slab, budget: &Budget, report: &mut CheckReport) {
        let (Some(layer), p) = (slab.owner(print.path), self.center_xy) else {
            return;
        };
        let reach = self.nominal_diameter_mm * 0.5 + BORE_WALL_REACH;
        let mut arcs = Vec::new();
        let mut unknown = false;
        for bead in print.beads_near(slab, [p, p], reach, budget) {
            if bead.feature.wall() {
                arcs.extend(bead.arc_around(p, reach + bead.radius()));
            } else {
                unknown |= bead.feature == FeatureKind::Unknown;
            }
        }
        // a search that stopped early does not prove that a wall is missing
        if budget.is_spent() {
            return;
        }
        arcs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let bare = widest_bare_arc(&arcs);
        if bare <= MOST_BARE_ARC {
            return;
        }
        if unknown {
            report.doubt(Uncheckable::FeatureLabels {
                feature_name: self.name.clone(),
                layer_index: layer.layer_index,
            });
            return;
        }
        let around = self.nominal_diameter_mm * PI;
        report.record(
            layer,
            &self.name,
            FindingKind::MissingBoreWall,
            p,
            around * (1.0 - bare / TAU),
            around * (1.0 - MOST_BARE_ARC / TAU),
        );
    }
}

impl BeadSegment {
    /// The angles, from a start with a sweep, of the centerline within a distance around a point
    fn arc_around(&self, p: Point, reach: f64) -> Option<(f64, f64)> {
        let (a, b) = (sub(self.start, p), sub(self.end, p));
        let d = sub(b, a);
        let (square, half) = (dot(d, d), dot(a, d));
        let rest = dot(a, a) - reach * reach;
        let (from, to) = if square == 0.0 {
            (rest <= 0.0).then_some((0.0, 0.0))?
        } else {
            let root = half * half - square * rest;
            if root < 0.0 {
                return None;
            }
            let at = |sign: f64| (sign * root.sqrt() - half) / square;
            (at(-1.0).max(0.0), at(1.0).min(1.0))
        };
        if from > to {
            return None;
        }
        let (a, b) = (add(a, scale(d, from)), add(a, scale(d, to)));
        let sweep = atan2(cross(a, b), dot(a, b));
        let first = if sweep < 0.0 { b } else { a };
        Some((atan2(first[1], first[0]), sweep.abs()))
    }
}

/// The widest angle without an arc, for arcs in the order of their starts
fn widest_bare_arc(arcs: &[(f64, f64)]) -> f64 {
    let Some(&(first, _)) = arcs.first() else {
        return TAU;
    };
    // an arc over the end of the turn also covers its start
    let wrapped = arcs.iter().map(|(a, s)| a + s - TAU).fold(first, f64::max);
    let mut reached = wrapped;
    let mut bare = 0.0_f64;
    for &(start, sweep) in arcs {
        bare = bare.max(start - reached);
        reached = reached.max(start + sweep);
    }
    bare.max(first + TAU - reached.max(wrapped))
}

/// Where to count perimeter passes
#[derive(Clone, Copy, Debug)]
pub enum Probe {
    /// Count wall tracks covering a point
    Point([f64; 2]),
    /// Count distinct centerline crossings of a section
    Segment([f64; 2], [f64; 2]),
}

impl Probe {
    fn ends(self) -> [Point; 2] {
        match self {
            Self::Point(p) => [p, p],
            Self::Segment(a, b) => [a, b],
        }
    }

    fn center(self) -> Point {
        let [a, b] = self.ends();
        scale(add(a, b), 0.5)
    }

    /// Nothing when a bead without a type is at the probe
    fn count(self, beads: &[&BeadSegment], budget: &Budget) -> Option<usize> {
        match self {
            Self::Point(p) => Self::count_at(p, beads, budget),
            Self::Segment(a, b) => Self::count_across([a, b], beads),
        }
    }

    fn count_at(p: Point, beads: &[&BeadSegment], budget: &Budget) -> Option<usize> {
        let mut joints = HashMap::new();
        let mut passes = Components::default();
        let mut places: Vec<(Point, usize)> = Vec::new();
        for bead in beads {
            let nearest = bead.nearest(p);
            let covers = |q| length(sub(p, q)) <= bead.radius() + EPS;
            if !covers(nearest) {
                continue;
            }
            if bead.feature == FeatureKind::Unknown {
                return None;
            }
            if !bead.feature.wall() {
                continue;
            }
            // a corner or arc can have several chords inside the same probe
            let id = passes.insert();
            for q in [nearest, bead.start, bead.end]
                .into_iter()
                .filter(|&q| covers(q))
            {
                let key = q.map(|v| (v + 0.0).to_bits());
                if let Some(other) = joints.insert(key, id) {
                    passes.join(id, other);
                }
            }
            if !budget.spend(places.len() + 1) {
                break;
            }
            // a scarf seam goes over its own start once more
            let same = |&&(q, _): &&(Point, usize)| length(sub(q, nearest)) < SAME_PASS;
            if let Some(&(_, other)) = places.iter().find(same) {
                passes.join(id, other);
            } else {
                places.push((nearest, id));
            }
        }
        Some(passes.count())
    }

    fn count_across([a, b]: [Point; 2], beads: &[&BeadSegment]) -> Option<usize> {
        let mut hits = Vec::new();
        for bead in beads {
            if let Some(hit) = bead.crossing(a, b) {
                match bead.feature {
                    FeatureKind::Unknown => return None,
                    kind if kind.wall() => hits.push(hit),
                    _ => {}
                }
            }
        }
        // a vertex, split edge, scarf seam or retrace contributes only one pass
        let same = SAME_PASS / length(sub(b, a));
        hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        hits.dedup_by(|p, q| {
            let join = p.0 <= q.1 + same;
            if join {
                q.1 = q.1.max(p.1);
            }
            join
        });
        Some(hits.len())
    }
}

/// Required perimeter count at a tooth or thin wall
#[derive(Debug)]
pub struct WallZoneSpec {
    name: String,
    probe: Probe,
    z_range: ZRange,
    min_wall_lines: usize,
}

impl WallZoneSpec {
    /// Require at least one perimeter and a finite, nonempty probe
    pub fn new(
        label: &str,
        probe: Probe,
        z_range: ZRange,
        min_wall_lines: usize,
    ) -> Result<Self, InvalidSpec> {
        let ok = match probe {
            Probe::Point(p) => valid(p),
            Probe::Segment(a, b) => valid(a) && valid(b) && a != b,
        };
        if !ok || min_wall_lines == 0 {
            return Err(InvalidSpec("invalid wall probe or line count"));
        }
        Ok(Self {
            name: name(label)?,
            probe,
            z_range,
            min_wall_lines,
        })
    }

    fn inspect(&self, print: &Print, budget: &Budget, report: &mut CheckReport) {
        let center = self.probe.center();
        print.inspect_height(&self.name, self.z_range, center, budget, report);
        for slab in print.stack.within(self.z_range) {
            let Some(layer) = slab.owner(print.path) else {
                continue;
            };
            let beads = print.beads_near(slab, self.probe.ends(), EPS, budget);
            let count = self.probe.count(&beads, budget);
            // a search that stopped early does not prove that a line is missing
            if budget.is_spent() {
                return;
            }
            let is_known = |&k: &usize| print.known[k];
            let Some(measured) = count.filter(|_| slab.layers.iter().any(is_known)) else {
                report.doubt(Uncheckable::FeatureLabels {
                    feature_name: self.name.clone(),
                    layer_index: layer.layer_index,
                });
                continue;
            };
            let required = self.min_wall_lines;
            if measured < required {
                let kind = if measured == 0 {
                    FindingKind::MissingWall { required }
                } else {
                    FindingKind::TooFewWallLines { measured, required }
                };
                let width = print.path.wall_width;
                report.record(
                    layer,
                    &self.name,
                    kind,
                    center,
                    measured as f64 * width,
                    required as f64 * width,
                );
            }
        }
    }
}

/// A required surface gap between two distinct slicer objects
#[derive(Debug)]
pub struct ClearanceSpec {
    name: String,
    object_a: String,
    object_b: String,
    min_gap_mm: f64,
    z_range: ZRange,
}

/// Support and brims come off, so they are neither an object nor a contact
fn part_of(layer: &Layer, object: Option<ObjectId>) -> impl Iterator<Item = &BeadSegment> {
    let own = move |b: &&BeadSegment| object.is_some() && b.object == object && b.feature.part();
    layer.segments.iter().filter(own)
}

/// The beads of both objects on one layer that are in the range
struct Pair<'a> {
    layer: &'a Layer,
    bottom: f64,
    beads: [Index<'a>; 2],
}

impl ClearanceSpec {
    /// Use the exact, case-sensitive names in printing object comments
    pub fn new(
        label: &str,
        object_a: &str,
        object_b: &str,
        min_gap_mm: f64,
        z_range: ZRange,
    ) -> Result<Self, InvalidSpec> {
        if object_a == object_b || !min_gap_mm.is_finite() || min_gap_mm <= 0.0 {
            return Err(InvalidSpec("expected distinct objects and a positive gap"));
        }
        Ok(Self {
            name: name(label)?,
            object_a: name(object_a)?,
            object_b: name(object_b)?,
            min_gap_mm,
            z_range,
        })
    }

    fn inspect(&self, print: &Print, budget: &Budget, report: &mut CheckReport) {
        let path = print.path;
        let objects = [&self.object_a, &self.object_b].map(|name| path.object(name));
        let mut unlabeled = BTreeSet::new();
        let mut pairs = Vec::new();
        for k in print.reaching(self.z_range) {
            let layer = &path.layers[k];
            let inside = |b: &&BeadSegment| self.z_range.holds(layer, b);
            let mut parts = layer.segments.iter().filter(|b| b.feature.part());
            if parts.any(|b| b.object.is_none() && inside(&b)) {
                unlabeled.insert(layer.layer_index);
            }
            let beads = objects.map(|own| Index::new(part_of(layer, own).filter(inside)));
            let heights = beads.iter().flat_map(Index::beads).map(|b| b.height_mm);
            let thickest = heights.fold(0.0, f64::max);
            if thickest > 0.0 {
                pairs.push(Pair {
                    layer,
                    bottom: layer.z_mm - thickest,
                    beads,
                });
            }
        }
        // the thickest bead of each object on a layer, which goes over all heights of the others
        let mut thickest: HashMap<usize, [f64; 2]> = HashMap::new();
        let mut center = None;
        for slab in print.stack.within(self.z_range) {
            let mut is_there = [false; 2];
            for &k in &slab.layers {
                let layer = &path.layers[k];
                let own = thickest.entry(k).or_insert_with(|| {
                    objects.map(|own| {
                        let heights = part_of(layer, own).map(|b| b.height_mm);
                        heights.fold(0.0, f64::max)
                    })
                });
                for (there, &height) in is_there.iter_mut().zip(&*own) {
                    *there |= height > 0.0 && slab.reached_by(layer.z_mm, height);
                }
            }
            if let (false, Some(layer)) = (is_there == [true; 2], slab.owner(path)) {
                unlabeled.insert(layer.layer_index);
            }
        }
        for layer_index in unlabeled {
            report.doubt(Uncheckable::ObjectLabels {
                feature_name: self.name.clone(),
                layer_index,
            });
        }
        pairs.sort_by(|a, b| a.layer.z_mm.total_cmp(&b.layer.z_mm));
        for (i, upper) in pairs.iter().enumerate() {
            if let Some((gap, p)) = self.worst_gap(&pairs[..i], upper, budget) {
                let kind = if gap <= EPS {
                    FindingKind::Fused
                } else {
                    FindingKind::NarrowGap
                };
                report.record(upper.layer, &self.name, kind, p, gap, self.min_gap_mm);
            }
            center = center.or_else(|| upper.beads.iter().find_map(Index::any_point));
            if budget.is_spent() {
                break;
            }
        }
        let center = center.unwrap_or_default();
        print.inspect_height(&self.name, self.z_range, center, budget, report);
    }

    /// The smallest gap below the limit within a layer and to the ones below it
    fn worst_gap(&self, lower: &[Pair], upper: &Pair, budget: &Budget) -> Option<(f64, Point)> {
        let mut best = None;
        let mut limit = self.min_gap_mm;
        let mut compare = |beads: &Index, layer: &Layer, others: &Index, other: &Layer| {
            for bead in beads.beads() {
                let (z, bottom) = (layer.z_mm, layer.z_mm - bead.height_mm);
                let air = |own: &BeadSegment| {
                    Some((bottom - other.z_mm).max(other.z_mm - own.height_mm - z))
                };
                let ends = [bead.start, bead.end];
                if let Some(own) = others.gap(ends, bead.radius(), limit, budget, air) {
                    limit = own.0;
                    best = Some(own);
                }
                if budget.is_spent() {
                    break;
                }
            }
        };
        let [a, b] = &upper.beads;
        compare(a, upper.layer, b, upper.layer);
        for below in lower.iter().rev() {
            if below.layer.z_mm <= upper.bottom - self.min_gap_mm || !budget.spend(1) {
                break;
            }
            let [c, d] = &below.beads;
            compare(a, upper.layer, d, below.layer);
            compare(b, upper.layer, c, below.layer);
        }
        best.filter(|own| own.0 <= EPS || own.0 + EPS < self.min_gap_mm)
    }
}

/// Test for exterior access through a face-connected grid of 0.2 mm cells
#[derive(Debug, Clone, Copy)]
pub struct SupportAccessCheck;

/// The features to inspect on this print
#[derive(Debug, Default)]
pub struct ToolpathExpectations {
    /// Cylindrical openings
    pub bores: Vec<BoreSpec>,
    /// Wall and tooth cross-sections
    pub walls: Vec<WallZoneSpec>,
    /// Pairs of labeled objects
    pub clearances: Vec<ClearanceSpec>,
    /// Optional check across the whole print
    pub support: Option<SupportAccessCheck>,
}

/// A measured violation
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    /// A bead covers the bore center
    ClosedBore,
    /// The inscribed diameter is too small
    ShrunkBore,
    /// No perimeter goes around the place of the bore
    MissingBoreWall,
    /// No perimeter at the probe
    MissingWall {
        /// Minimum line count
        required: usize,
    },
    /// Some required perimeters are absent
    TooFewWallLines {
        /// Distinct passes
        measured: usize,
        /// Minimum line count
        required: usize,
    },
    /// Nothing at all is printed over a part of the Z range
    UnprintedHeight,
    /// Beads touch or overlap
    Fused,
    /// Positive separation below the limit
    NarrowGap,
    /// No face-connected path to the exterior
    TrappedSupport,
}

/// Evidence for one feature on one layer
#[derive(Debug)]
pub struct ToolpathFinding {
    /// Name of the feature under test
    pub feature_name: String,
    /// Violation and any line counts
    pub kind: FindingKind,
    /// One-based print order. The last layer below an unprinted height
    pub layer_index: usize,
    /// Deposition height, or the start of an unprinted height
    pub z_mm: f64,
    /// Diameter, length of the wall around a bore, printed height, signed gap, equivalent wall width or escape width
    pub measured_mm: f64,
    /// Limit in the same units
    pub required_mm: f64,
    /// Probe center, closest gap midpoint or enclosed cell center
    pub location_xy: [f64; 2],
}

/// Missing evidence, separate from measured violations
#[derive(Debug, PartialEq, Eq)]
pub enum Uncheckable {
    /// No checks requested
    NoExpectations,
    /// No deposition in the requested interval
    NoLayers(String),
    /// A required object has no labeled beads
    ObjectLabels {
        /// Clearance name
        feature_name: String,
        /// Affected layer
        layer_index: usize,
    },
    /// Unknown bead classification prevents a decision
    FeatureLabels {
        /// Wall, bore or support name
        feature_name: String,
        /// Affected layer
        layer_index: usize,
    },
    /// Firmwares disagree on whether E is relative, so a move could be plastic or a retraction. No other check runs
    ExtrusionMode {
        /// One-based line of the first such move
        line: usize,
    },
    /// The file has no bead thickness, and the part has a break below this layer
    LayerHeight {
        /// First layer above the break
        layer_index: usize,
    },
    /// Support occupancy cannot be resolved on this grid
    SupportResolution,
    /// The print exceeds the support grid budget
    GridLimit,
    /// A named check needs too much work for the size of the file
    WorkLimit(String),
}

/// All failed and undecidable checks
#[derive(Debug, Default)]
#[must_use]
pub struct CheckReport {
    findings: Vec<ToolpathFinding>,
    uncheckable: Vec<Uncheckable>,
}

impl CheckReport {
    /// Measured violations
    pub fn findings(&self) -> &[ToolpathFinding] {
        &self.findings
    }

    /// Checks that could not be completed
    pub fn uncheckable(&self) -> &[Uncheckable] {
        &self.uncheckable
    }

    /// True only when every requested check completed without a violation
    pub fn passed(&self) -> bool {
        self.findings.is_empty() && self.uncheckable.is_empty()
    }

    pub(super) fn doubt(&mut self, reason: Uncheckable) {
        // a layer can span several slabs, and those come one after the other
        if self.uncheckable.last() != Some(&reason) {
            self.uncheckable.push(reason);
        }
    }

    pub(super) fn record(
        &mut self,
        layer: &Layer,
        name: &str,
        kind: FindingKind,
        location_xy: Point,
        measured_mm: f64,
        required_mm: f64,
    ) {
        if let Some(last) = self.findings.last()
            && last.layer_index == layer.layer_index
            && last.kind == kind
            && last.feature_name == name
            && last.location_xy == location_xy
        {
            return;
        }
        self.findings.push(ToolpathFinding {
            feature_name: name.to_owned(),
            kind,
            layer_index: layer.layer_index,
            z_mm: layer.z_mm,
            measured_mm,
            required_mm,
            location_xy,
        });
    }
}

/// Inspect the actual deposited tracks, including support inside each bore
pub fn check(path: &Toolpath, specs: &ToolpathExpectations) -> CheckReport {
    let mut report = CheckReport::default();
    // unknown plastic can close a bore and be a missing wall as well
    if let Some(line) = path.coverage.uncertain_extrusion {
        report.doubt(Uncheckable::ExtrusionMode { line });
        return report;
    }
    let mut checks: Vec<(&str, Box<Inspect>)> = Vec::new();
    for spec in &specs.bores {
        checks.push((&spec.name, Box::new(|p, b, r| spec.inspect(p, b, r))));
    }
    for spec in &specs.walls {
        checks.push((&spec.name, Box::new(|p, b, r| spec.inspect(p, b, r))));
    }
    for spec in &specs.clearances {
        checks.push((&spec.name, Box::new(|p, b, r| spec.inspect(p, b, r))));
    }
    if checks.is_empty() && specs.support.is_none() {
        report.doubt(Uncheckable::NoExpectations);
    }
    if !checks.is_empty() {
        let print = Print::new(path);
        let steps = LEAST_STEPS + STEPS_PER_BEAD.saturating_mul(path.coverage.total_segments);
        for (name, inspect) in checks {
            let budget = Budget::new(steps);
            if let Ok(print) = &print {
                inspect(print, &budget, &mut report);
            }
            if print.is_err() || budget.is_spent() {
                report.doubt(Uncheckable::WorkLimit(name.to_owned()));
            }
        }
    }
    report.findings.sort_by_key(|f| f.layer_index);
    if let Some(support) = specs.support {
        support.inspect(path, &mut report);
    }
    report
}
