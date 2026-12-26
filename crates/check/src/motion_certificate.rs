//! Clearance certificates for continuous rigid motion of faceted parts
//!
//! The verifier uses only the claim's vertices and tracks and the supplied planes. It does
//! not call a geometry query or a search. See the motion certificates guide for the claim

mod contact;
mod exact;
mod interval;
#[cfg(test)]
mod tests;
pub use contact::{Contact, ContactWitness, Corner, Surface, Witness, verify_contact};

use interval::I;
use std::collections::BTreeMap;

/// Identifies a request or proof without discarding duplicate fields in the typed parse
pub fn is_contact_json(data: &[u8]) -> Result<bool, serde_json::Error> {
    let fields: BTreeMap<String, serde::de::IgnoredAny> = serde_json::from_slice(data)?;
    Ok(fields.contains_key("surfaces")
        || fields.contains_key("target_gap")
        || fields.contains_key("witnesses"))
}

/// The motion of one part per unit of the drive
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Track {
    /// No motion
    Still {},
    /// Translation along the given vector, in mm per unit of the drive
    Slide {
        /// Direction vector as stored by the model
        direction: [f64; 3],
        /// Signed travel per unit of the drive
        ratio: f64,
    },
    /// Rotation about a fixed axis
    Turn {
        /// Any point on the axis, in mm
        through: [f64; 3],
        /// Axis direction, normalized in the real-number claim
        direction: [f64; 3],
        /// Signed degrees per unit of the drive
        ratio: f64,
    },
}

/// The placement at drive zero and the track of one rigid part
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The name in the motion
    pub name: String,
    /// All facet vertices in mm
    pub vertices: Vec<[f64; 3]>,
    /// Where the part goes
    pub track: Track,
    /// Optional partition into full-depth convex prisms
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partition: Option<Partition>,
}

/// A clearance claim over a closed drive range
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    /// Start and end in drive units. Either travel direction is valid
    pub range: [f64; 2],
    /// Required distance in mm. Zero requires strict separation
    pub gap: f64,
    /// All participating parts, in model order
    pub parts: Vec<Part>,
    /// Sequential world-space increments, empty for the original drive
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
}

/// A plane and conservative bounds checked over one closed subinterval
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    /// Endpoints in ascending drive order
    pub range: [f64; 2],
    /// The first part projects below the second along this normal
    pub normal: [f64; 3],
    /// Lower bound on the projected separation at the midpoint, in mm times normal length
    pub separation: f64,
    /// Upper bound on the loss in projected separation, in the same units
    pub loss: f64,
}

/// Evidence for every unordered part pair, in lexicographic index order
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    /// The two indices into the claim's parts
    pub parts: [usize; 2],
    /// Upper bounds in mm on both rotation radii. Zero for a slide or stationary part
    pub radii: [f64; 2],
    /// Contiguous subintervals in ascending drive order
    pub spans: Vec<Span>,
}

/// A self-contained motion claim and its evidence
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    /// The geometry, motion and gap to which the proof applies
    pub claim: Claim,
    /// One proof per segment, unordered part pair and ordered product of their hulls
    pub pairs: Vec<Pair>,
}

/// A partition of the indexed facets, extruded along one coordinate
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Partition {
    /// Facets indexed into the part vertices
    pub triangles: Vec<[usize; 3]>,
    /// Axis of extrusion, from zero to two
    pub axis: usize,
    /// Triangle indices in each sub-hull
    pub hulls: Vec<Vec<usize>>,
}

/// A closed stretch of the unit path, driven locally from zero to one
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    /// Endpoints in global path time
    pub range: [f64; 2],
    /// One world-space increment per part in claim order
    pub tracks: Vec<Track>,
}

fn ordered([a, b]: [f64; 2]) -> [f64; 2] {
    [a.min(b), a.max(b)]
}

fn pairs(count: usize) -> impl Iterator<Item = [usize; 2]> {
    (0..count).flat_map(move |i| (i + 1..count).map(move |j| [i, j]))
}

const LIMIT: f64 = 1e6;
type Vector = [I; 3];

fn vector(v: [f64; 3]) -> Vector {
    v.map(I::of)
}

fn add(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Vector, b: Vector) -> Vector {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: Vector, by: I) -> Vector {
    a.map(|x| x * by)
}

fn dot([a, b, c]: Vector, [x, y, z]: Vector) -> I {
    a * x + b * y + c * z
}

fn cross([a, b, c]: Vector, [x, y, z]: Vector) -> Vector {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

fn direction(v: [f64; 3]) -> bool {
    v.iter().all(|x| x.abs() <= 1.0) && v.iter().any(|x| x.abs() >= 0.5)
}

struct Prepared {
    track: Track,
    points: Vec<Vector>,
    velocity: Vector,
    axis: Vector,
    radius: f64,
    angular_speed: I,
}

fn in_reach(p: [f64; 3]) -> bool {
    p.into_iter().all(|x| x.abs() <= LIMIT)
}

impl Prepared {
    fn new(points: Vec<Vector>) -> Self {
        Self {
            track: Track::Still {},
            points,
            velocity: [I::ZERO; 3],
            axis: [I::ZERO; 3],
            radius: 0.,
            angular_speed: I::ZERO,
        }
    }

    fn drive(&mut self, track: Track) -> Option<()> {
        self.track = track;
        self.velocity = [I::ZERO; 3];
        self.radius = 0.;
        self.angular_speed = I::ZERO;
        match track {
            Track::Still {} => {}
            Track::Slide {
                direction: d,
                ratio,
            } if direction(d) && ratio.abs() <= LIMIT => {
                self.velocity = scale(vector(d), I::of(ratio));
            }
            Track::Turn {
                through,
                direction: d,
                ratio,
            } if in_reach(through) && direction(d) && ratio.abs() <= LIMIT => {
                let d = vector(d);
                let length = I::norm(d);
                self.axis = d.map(|x| x / length);
                self.radius = self
                    .points
                    .iter()
                    .map(|&p| {
                        let off = sub(p, vector(through));
                        I::norm(cross(self.axis, off)).1
                    })
                    .fold(0.0, f64::max);
                self.angular_speed = I::of(ratio.abs()).radians();
            }
            _ => return None,
        }
        Some(())
    }
}

#[derive(Clone, Copy)]
enum Pose {
    Still,
    Slide(Vector),
    Turn {
        through: Vector,
        axis: Vector,
        sin: I,
        cos: I,
    },
}

impl Prepared {
    fn pose(&self, at: f64) -> Pose {
        match self.track {
            Track::Still {} => Pose::Still,
            Track::Slide { .. } => Pose::Slide(scale(self.velocity, I::of(at))),
            Track::Turn { through, ratio, .. } => {
                let degrees = I::of(at) * I::of(ratio);
                let quadrant = ((at * ratio) / 90.0).round();
                let (sin, cos) = degrees.sin_cos(quadrant);
                Pose::Turn {
                    through: vector(through),
                    axis: self.axis,
                    sin,
                    cos,
                }
            }
        }
    }
}

impl Pose {
    fn point(self, p: Vector) -> Vector {
        match self {
            Self::Still => p,
            Self::Slide(by) => add(p, by),
            Self::Turn {
                through,
                axis,
                sin,
                cos,
            } => {
                let off = sub(p, through);
                // rotate the offset with Rodrigues' formula
                let along = scale(axis, dot(axis, off) * (I::ONE - cos));
                add(
                    through,
                    add(along, add(scale(off, cos), scale(cross(axis, off), sin))),
                )
            }
        }
    }
}

struct Bounds {
    separation: f64,
    loss: f64,
    normal_length: I,
}

impl Bounds {
    fn proves(&self, gap: f64) -> bool {
        let left = I::of(self.separation) - I::of(self.loss);
        left.0 > 0.0 && left.0 >= (I::of(gap) * self.normal_length).1
    }
}

fn bounds(
    [a, b]: [&Prepared; 2],
    [pose_a, pose_b]: [Pose; 2],
    [lo, hi]: [f64; 2],
    normal: [f64; 3],
) -> Option<Bounds> {
    if !direction(normal) {
        return None;
    }
    let n = vector(normal);
    let normal_length = I::norm(n);
    let top = a
        .points
        .iter()
        .map(|&p| dot(n, pose_a.point(p)).1)
        .fold(f64::NEG_INFINITY, f64::max);
    let bottom = b
        .points
        .iter()
        .map(|&p| dot(n, pose_b.point(p)).0)
        .fold(f64::INFINITY, f64::min);
    let separation = (I::of(bottom) - I::of(top)).0;
    let mid = I::of(lo.midpoint(hi));
    let half = (mid - I::of(lo)).1.max((I::of(hi) - mid).1);
    // translation can only change this projection by its projected relative velocity
    let slide = dot(n, sub(b.velocity, a.velocity)).abs();
    // every vertex and every convex combination stays within the maximal radius
    let spin = I::of(a.radius) * a.angular_speed + I::of(b.radius) * b.angular_speed;
    let loss = ((slide + spin * normal_length) * I::of(half)).1;
    (separation.is_finite() && loss.is_finite()).then_some(Bounds {
        separation,
        loss,
        normal_length,
    })
}

impl Part {
    fn hulls(&self) -> Option<Vec<Prepared>> {
        if self.vertices.is_empty() || !self.vertices.iter().copied().all(in_reach) {
            return None;
        }
        let Some(partition) = &self.partition else {
            return Some(vec![Prepared::new(
                self.vertices.iter().copied().map(vector).collect(),
            )]);
        };
        let axis = partition.axis;
        if axis >= 3 || partition.hulls.is_empty() {
            return None;
        }
        // a ray from any interior point of a closed surface meets a facet with the same projection
        let mut balance = BTreeMap::new();
        let depths = self.vertices.iter().map(|p| p[axis]);
        let ends = [depths.clone().reduce(f64::min)?, depths.reduce(f64::max)?];
        let mut used = vec![false; self.vertices.len()];
        let mut covered = vec![false; partition.triangles.len()];
        let mut pieces = Vec::new();
        for hull in &partition.hulls {
            if hull.is_empty() {
                return None;
            }
            let mut points = Vec::new();
            for &t in hull {
                if std::mem::replace(covered.get_mut(t)?, true) {
                    return None;
                }
                let [a, b, c] = partition.triangles[t];
                let facet = [
                    *self.vertices.get(a)?,
                    *self.vertices.get(b)?,
                    *self.vertices.get(c)?,
                ];
                if !(0..3).any(|i| exact::has_area(exact::projected(facet, i))) {
                    return None;
                }
                // match coincident corners across seams, including signed zeros
                let [u, v, w] = facet.map(|p| p.map(|x| if x == 0. { 0 } else { x.to_bits() }));
                for (from, to) in [(u, v), (v, w), (w, u)] {
                    let edge = (from.min(to), from.max(to));
                    *balance.entry(edge).or_insert(0_isize) += if from < to { 1 } else { -1 };
                }
                for i in [a, b, c] {
                    used[i] = true;
                }
                for mut p in facet {
                    for depth in ends {
                        p[axis] = depth;
                        points.push(vector(p));
                    }
                }
            }
            pieces.push(Prepared::new(points));
        }
        (balance.values().all(|&n| n == 0)
            && used.into_iter().all(|x| x)
            && covered.into_iter().all(|x| x))
        .then_some(pieces)
    }
}

/// One mandatory proof obligation in canonical order
pub struct Obligation<'a> {
    parts: [&'a Prepared; 2],
    indices: [usize; 2],
    gap: f64,
    /// Local drive interval in ascending order
    pub range: [f64; 2],
}

impl Obligation<'_> {
    /// Approximate midpoint positions for choosing candidate normals
    pub fn midpoint(&self, [lo, hi]: [f64; 2]) -> [Vec<[f64; 3]>; 2] {
        self.parts.map(|p| {
            let pose = p.pose(lo.midpoint(hi));
            p.points
                .iter()
                .map(|&v| pose.point(v).map(|x| x.0.midpoint(x.1)))
                .collect()
        })
    }

    /// Checks a candidate plane and computes conservative bounds
    pub fn span(&self, range: [f64; 2], normal: [f64; 3]) -> Option<Span> {
        let [lo, hi] = range;
        if !(self.range[0] <= lo && lo < hi && hi <= self.range[1]) {
            return None;
        }
        let poses = self.parts.map(|p| p.pose(lo.midpoint(hi)));
        let b = bounds(self.parts, poses, range, normal)?;
        b.proves(self.gap).then_some(Span {
            range,
            normal,
            separation: b.separation,
            loss: b.loss,
        })
    }

    /// Attaches the part indices and checked radius bounds to a candidate proof
    pub fn pair(&self, spans: Vec<Span>) -> Pair {
        Pair {
            parts: self.indices,
            radii: self.parts.map(|p| p.radius),
            spans,
        }
    }
}

/// Visits every required hull pair, stopping on invalid input or visitor refusal
pub fn visit(claim: &Claim, mut visitor: impl FnMut(Obligation<'_>) -> bool) -> bool {
    let [a, b] = claim.range;
    if !(a.abs() <= LIMIT && b.abs() <= LIMIT && a != b && (0.0..=LIMIT).contains(&claim.gap))
        || claim.parts.len() < 2
    {
        return false;
    }
    let mut names = std::collections::BTreeSet::new();
    let mut bodies = Vec::new();
    let chained = !claim.segments.is_empty();
    for part in &claim.parts {
        if !names.insert(&part.name) || chained && !matches!(part.track, Track::Still {}) {
            return false;
        }
        let Some(hulls) = part.hulls() else {
            return false;
        };
        bodies.push(hulls);
    }
    let mut next = 0.;
    for k in 0..claim.segments.len().max(1) {
        let segment = claim.segments.get(k);
        if let Some(s) = segment {
            let [lo, hi] = s.range;
            if claim.range != [0., 1.]
                || s.tracks.len() != bodies.len()
                || lo != next
                || !(lo < hi && hi <= 1.)
            {
                return false;
            }
            next = hi;
        }
        for (i, hulls) in bodies.iter_mut().enumerate() {
            let track = segment.map_or(claim.parts[i].track, |s| s.tracks[i]);
            for hull in hulls {
                // carry the complete endpoint enclosure, with no independently supplied restart
                if k > 0 {
                    let end = hull.pose(1.);
                    for point in &mut hull.points {
                        *point = end.point(*point);
                        if !point
                            .iter()
                            .all(|v| v.0.abs() <= LIMIT && v.1.abs() <= LIMIT)
                        {
                            return false;
                        }
                    }
                }
                if hull.drive(track).is_none() {
                    return false;
                }
            }
        }
        for indices @ [i, j] in pairs(bodies.len()) {
            for first in &bodies[i] {
                for second in &bodies[j] {
                    if !visitor(Obligation {
                        parts: [first, second],
                        indices,
                        gap: claim.gap,
                        range: ordered(claim.range),
                    }) {
                        return false;
                    }
                }
            }
        }
    }
    !chained || next == 1.
}

/// Replays every plane, coverage check and pose handoff against the embedded claim
pub fn verify(certificate: &Certificate) -> bool {
    let mut proofs = certificate.pairs.iter();
    visit(&certificate.claim, |job| {
        let Some(pair) = proofs.next() else {
            return false;
        };
        if pair.parts != job.indices || pair.radii != job.parts.map(|p| p.radius) {
            return false;
        }
        let [mut next, end] = job.range;
        for span in &pair.spans {
            if span.range[0] != next || job.span(span.range, span.normal) != Some(*span) {
                return false;
            }
            next = span.range[1];
        }
        next == end
    }) && proofs.next().is_none()
}
