//! Continuous clearance and stationary contact witnesses for faceted models

pub use feruscad_check::motion_certificate::*;
use feruscad_kernel::{self as kernel, Id, PartMove, PartTrack, V3, v3};
use kernel::motion_certificate as legacy;
pub use legacy::{NotClear, Options, Unsupported};

/// Outcome of a clearance search
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A certificate accepted by the independent checker
    Holds(Certificate),
    /// An inconclusive search or a candidate collision
    NotClear(NotClear),
    /// A claim outside the supported fragment
    Unsupported(Unsupported),
}

fn xyz(p: V3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

/// Facets in the modeled pose for a stationary contact claim
pub fn surface(solid: &crate::Solid) -> Surface {
    let s = solid.kernel();
    s.triangles().map(|t| s.triangle(t).map(xyz)).collect()
}

/// Builds a part with a separate full-depth prism for every facet
pub fn partitioned(name: &str, s: &kernel::Solid, track: Track, axis: usize) -> Part {
    let triangles: Vec<_> = s
        .triangles()
        .map(|t| t.sides().map(|h| s.corners()[h].row()))
        .collect();
    let hulls = (0..triangles.len()).map(|i| vec![i]).collect();
    Part {
        name: name.into(),
        vertices: s.points().iter().copied().map(xyz).collect(),
        track,
        partition: Some(Partition {
            axis,
            triangles,
            hulls,
        }),
    }
}

fn original(c: legacy::Certificate) -> Certificate {
    let parts = c
        .claim
        .parts
        .into_iter()
        .map(|p| Part {
            name: p.name,
            vertices: p.vertices,
            partition: None,
            track: match p.track {
                legacy::Track::Still {} => Track::Still {},
                legacy::Track::Slide { direction, ratio } => Track::Slide { direction, ratio },
                legacy::Track::Turn {
                    through,
                    direction,
                    ratio,
                } => Track::Turn {
                    through,
                    direction,
                    ratio,
                },
            },
        })
        .collect();
    let pairs = c
        .pairs
        .into_iter()
        .map(|p| Pair {
            parts: p.parts,
            radii: p.radii,
            spans: p
                .spans
                .into_iter()
                .map(|s| Span {
                    range: s.range,
                    normal: s.normal,
                    separation: s.separation,
                    loss: s.loss,
                })
                .collect(),
        })
        .collect();
    Certificate {
        claim: Claim {
            parts,
            range: c.claim.range,
            gap: c.claim.gap,
            segments: vec![],
        },
        pairs,
    }
}

pub(crate) fn clearance(
    motion: &kernel::Motion,
    range: [f64; 2],
    gap: f64,
    options: Options,
) -> Outcome {
    let why = match motion.certify_clearance(gap, options) {
        legacy::Outcome::Holds(c) => {
            let certificate = original(c);
            return if verify(&certificate) {
                Outcome::Holds(certificate)
            } else {
                Outcome::NotClear(NotClear::Exhausted)
            };
        }
        legacy::Outcome::Unsupported(reason) => return Outcome::Unsupported(reason),
        legacy::Outcome::NotClear(why @ NotClear::Sample { .. }) => return Outcome::NotClear(why),
        legacy::Outcome::NotClear(why) => why,
    };
    let mut whole = Vec::new();
    let mut solids = Vec::new();
    for p in motion.parts() {
        let PartTrack::Moves(moves) = p.track else {
            return Outcome::Unsupported(Unsupported::Track);
        };
        let track = match moves.as_slice() {
            [] => Track::Still {},
            [PartMove::Slide { along, ratio }] => Track::Slide {
                direction: xyz(along.vector()),
                ratio: *ratio,
            },
            [PartMove::Turn { around, ratio }] => Track::Turn {
                through: xyz(around.through),
                direction: xyz(around.direction.vector()),
                ratio: *ratio,
            },
            _ => return Outcome::Unsupported(Unsupported::Track),
        };
        whole.push(Part {
            name: p.name.into(),
            track,
            partition: None,
            vertices: p.solid.points().iter().copied().map(xyz).collect(),
        });
        solids.push(p.solid);
    }
    let mut concave: Vec<_> = (0..solids.len())
        .filter(|&i| !solids[i].is_convex())
        .collect();
    concave.sort_by_key(|&i| solids[i].triangle_count());
    // first try opening just one slot, then all dents if several parts block the path
    let singles = concave.iter().map(std::slice::from_ref);
    for split in singles.chain((concave.len() > 1).then_some(concave.as_slice())) {
        let mut counts = vec![1; solids.len()];
        for &i in split {
            counts[i] = solids[i].triangle_count();
        }
        // even one span per pair must fit, independently of the extrusion axis
        let mut previous = 0_usize;
        let mut pairs = 0_usize;
        for n in counts {
            pairs = pairs.saturating_add(previous.saturating_mul(n));
            previous = previous.saturating_add(n);
        }
        if pairs > options.max_intervals {
            continue;
        }
        for axis in [2, 1, 0] {
            let mut parts = whole.clone();
            for &i in split {
                parts[i] = partitioned(&whole[i].name, solids[i], whole[i].track, axis);
            }
            let claim = Claim {
                range,
                gap,
                parts,
                segments: vec![],
            };
            if let held @ Outcome::Holds(_) = certify(claim, options) {
                return held;
            }
        }
    }
    Outcome::NotClear(why)
}

/// Searches for planes over a drive or a sequence of world-space increments
pub fn certify(claim: Claim, options: Options) -> Outcome {
    let mut left = options.max_intervals;
    let mut pairs = vec![];
    let mut exhausted = false;
    let complete = visit(&claim, |job| {
        let mut spans = vec![];
        let mut pending = vec![(job.range, 0)];
        while let Some((range @ [lo, hi], depth)) = pending.pop() {
            if left == 0 || kernel::limit_now().is_some() {
                exhausted = true;
                return false;
            }
            left -= 1;
            let plane = (0..6)
                .find_map(|i| {
                    let mut normal = [0.; 3];
                    normal[i / 2] = if i % 2 == 0 { 1. } else { -1. };
                    job.span(range, normal)
                })
                .or_else(|| hull_span(&job, range, claim.gap));
            if let Some(span) = plane {
                spans.push(span);
                continue;
            }
            let mid = lo.midpoint(hi);
            if depth >= options.max_depth || !(lo < mid && mid < hi) {
                exhausted = true;
                return false;
            }
            pending.extend([([mid, hi], depth + 1), ([lo, mid], depth + 1)]);
        }
        pairs.push(job.pair(spans));
        true
    });
    if !complete && !exhausted {
        return Outcome::Unsupported(Unsupported::Input);
    }
    let certificate = Certificate { claim, pairs };
    if complete && verify(&certificate) {
        Outcome::Holds(certificate)
    } else {
        Outcome::NotClear(NotClear::Exhausted)
    }
}

fn hull_span(job: &Obligation<'_>, range: [f64; 2], gap: f64) -> Option<Span> {
    let [a, b] = job
        .midpoint(range)
        .map(|points| points.into_iter().map(point).collect::<Vec<_>>());
    let mut want = gap.max(1e-12);
    // the first midpoint gap may leave too little room for motion to either end
    for _ in 0..16 {
        let slab = crate::certificate::hull::slab(&a, &b, want)?;
        if let Some(span) = job.span(range, xyz(slab.normal)) {
            return Some(span);
        }
        let next = slab.gap().next_up();
        if !next.is_finite() || next <= want || kernel::limit_now().is_some() {
            break;
        }
        want = next;
    }
    None
}

/// Finds a supporting coordinate plane and a verified contact at rest
pub fn certify_contact(surfaces: [Surface; 2], target_gap: f64) -> Result<Contact, Unsupported> {
    if !(0.0..=1e6).contains(&target_gap)
        || surfaces.iter().any(Vec::is_empty)
        || !surfaces
            .iter()
            .flatten()
            .flatten()
            .flatten()
            .all(|x| x.abs() <= 1e6)
    {
        return Err(Unsupported::Input);
    }
    if surfaces[0].len().saturating_mul(surfaces[1].len()) > 1_000_000 {
        return Err(Unsupported::Contact);
    }
    for axis in 0..3 {
        let bounds = surfaces.each_ref().map(|s| {
            let points = s.iter().flatten().map(|p| p[axis]);
            (
                points.clone().reduce(f64::min).unwrap(),
                points.reduce(f64::max).unwrap(),
            )
        });
        if bounds[0].1 > bounds[1].0 && bounds[1].1 > bounds[0].0 {
            continue;
        }
        if let Some(witnesses) = contact_pair(&surfaces, axis, target_gap) {
            let contact = Contact {
                surfaces,
                target_gap,
                axis,
                witnesses,
            };
            return verify_contact(&contact)
                .then_some(contact)
                .ok_or(Unsupported::Contact);
        }
    }
    Err(Unsupported::Contact)
}

fn contact_pair(surfaces: &[Surface; 2], axis: usize, gap: f64) -> Option<ContactWitness> {
    for (i, a) in surfaces[0].iter().enumerate() {
        for (j, b) in surfaces[1].iter().enumerate() {
            if kernel::limit_now().is_some() {
                return None;
            }
            if gap > 0. {
                let pair = closest([i, j], [*a, *b]);
                let [p, q] = pair.each_ref().map(|w| point(w.point));
                if (p - q).len() <= gap {
                    let candidate = ContactWitness::Points(pair);
                    if candidate.within(surfaces, axis, gap) {
                        return Some(candidate);
                    }
                }
            }
            // rounded weights can miss an exact distance even for a positive gap
            let level = |t: &[[f64; 3]; 3]| t.iter().all(|v| v[axis] == t[0][axis]);
            let triangles = [i, j];
            let corner = match (level(a), level(b)) {
                (true, true) => {
                    let facets = ContactWitness::Facets(triangles);
                    if facets.within(surfaces, axis, gap) {
                        return Some(facets);
                    }
                    continue;
                }
                (true, false) => Corner::Second,
                (false, true) => Corner::First,
                (false, false) => continue,
            };
            for k in 0..3 {
                let candidate = ContactWitness::Vertex {
                    triangles,
                    corner: corner(k),
                };
                if candidate.within(surfaces, axis, gap) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn point([x, y, z]: [f64; 3]) -> V3 {
    v3(x, y, z)
}

fn closest(indices: [usize; 2], triangles: [[[f64; 3]; 3]; 2]) -> [Witness; 2] {
    let [a, b] = triangles.map(|t| t.map(point));
    let mut best = [[1., 0., 0.]; 2];
    let mut distance = f64::INFINITY;
    let mut consider = |weights: [[f64; 3]; 2]| {
        let at = |t: [V3; 3], w: [f64; 3]| t[0] * w[0] + t[1] * w[1] + t[2] * w[2];
        let [p, q] = [at(a, weights[0]), at(b, weights[1])];
        let d = (p - q).len();
        if d < distance {
            distance = d;
            best = weights;
        }
    };
    let edge = |i: usize, s: f64| {
        let mut w = [0.; 3];
        w[i] = 1. - s;
        w[(i + 1) % 3] = s;
        w
    };
    for i in 0..3 {
        let nearest = |p: V3, t: [V3; 3]| {
            let w = crate::certificate::hull::nearest(&t.map(|v| v - p));
            [w[0], w[1], w[2]]
        };
        consider([edge(i, 0.), nearest(a[i], b)]);
        consider([nearest(b[i], a), edge(i, 0.)]);
        // endpoint and parallel minima are already covered by vertex projections
        let u = a[(i + 1) % 3] - a[i];
        for j in 0..3 {
            let v = b[(j + 1) % 3] - b[j];
            let n = u.cross(v);
            let square = n.dot(n);
            if square > 0. {
                let w = b[j] - a[i];
                let s = w.cross(v).dot(n) / square;
                let t = w.cross(u).dot(n) / square;
                if (0.0..=1.).contains(&s) && (0.0..=1.).contains(&t) {
                    consider([edge(i, s), edge(j, t)]);
                }
            }
        }
    }
    std::array::from_fn(|i| {
        // round the proposal to a common binary grid so the sum is exactly one
        let grid = (1_u64 << 52) as f64;
        let round = |w: f64| (w * grid).round() / grid;
        let u = round(best[i][0]);
        let v = round(best[i][1]).min(1. - u);
        Witness::new(indices[i], [u, v, 1. - u - v], triangles[i])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bad_covers_and_partial_paths_are_unsupported() {
        let part = |name: &str, x| Part {
            name: name.into(),
            vertices: vec![[x, 0., 0.]],
            track: Track::Still {},
            partition: None,
        };
        let mut claim = Claim {
            parts: vec![part("a", 0.), part("b", 2.)],
            range: [0., 1.],
            gap: 1.,
            segments: vec![],
        };
        claim.segments.push(Segment {
            range: [0., 0.99],
            tracks: vec![Track::Still {}; 2],
        });
        assert_eq!(
            certify(claim.clone(), Options::default()),
            Outcome::Unsupported(Unsupported::Input)
        );
        claim.segments.clear();
        claim.parts[0].partition = Some(Partition {
            axis: 0,
            triangles: vec![[0; 3]],
            hulls: vec![],
        });
        assert_eq!(
            certify(claim, Options::default()),
            Outcome::Unsupported(Unsupported::Input)
        );
    }

    #[test]
    fn a_face_point_can_witness_zero_gap() {
        let a = vec![[[0., 0., 0.], [4., 0., 0.], [0., 4., 0.]]];
        let b = vec![[[1., 1., 0.], [2., 1., 0.], [1., 2., 0.]]];
        let c = certify_contact([a, b], 0.).unwrap();
        assert_eq!(c.witnesses, ContactWitness::Facets([0, 0]));
        assert!(verify_contact(&c));
    }
}
