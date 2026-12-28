//! Cylindrical and conical faces whose outline winds around the axis more than once

use std::f64::consts::{PI, TAU};
use std::ops::Range;

use feruscad_kernel::trig::atan2;
use feruscad_kernel::{
    Axis, CornerNumber, Direction, EdgeCurve, EdgeUse, FaceNumber, Loop, Profile, Surface,
    Tolerance, TrimmedBody, TrimmedEdge, TrimmedFace, TrimmedSurface, V2, V3, v2,
};

use super::{EXACT, curves::slanted_cut};

/// A corner on the unrolled band, with its outgoing edge
struct Stop {
    corner: CornerNumber,
    angle: f64,
    next: EdgeUse,
    path: Vec<V2>,
}

/// Longitude and height along an edge, continuing from the last edge's longitude
fn trace(
    body: &TrimmedBody,
    axis: Axis,
    edge: &TrimmedEdge,
    forward: bool,
    angle: &mut f64,
) -> Option<Vec<V2>> {
    let z = axis.direction.vector();
    let mut points = edge
        .places(&body.corners, Tolerance::new(0.0001, 2.0).ok()?)
        .ok()?;
    if !forward {
        points.reverse();
    }
    let mut path = Vec::with_capacity(points.len() - 1);
    for pair in points.windows(2) {
        path.push(v2(*angle, z.dot(pair[0] - axis.through)));
        let [a, b] = [pair[0], pair[1]].map(|p| z.cross(p - axis.through));
        *angle += atan2(z.dot(a.cross(b)), a.dot(b));
    }
    Some(path)
}

/// Follow the wire continuously so corners a turn apart cannot be paired
fn unroll(body: &TrimmedBody, axis: Axis, wire: &[EdgeUse]) -> Option<Vec<Stop>> {
    let mut stops = Vec::with_capacity(wire.len());
    let mut angle = 0.0;
    for &next in wire {
        let edge = &body.edges[next.edge];
        let corner = if next.forward { edge.from } else { edge.to };
        stops.push(Stop {
            corner,
            angle,
            next,
            path: trace(body, axis, edge, next.forward, &mut angle)?,
        });
    }
    // a band returns to its starting angle, a complete rim winds once
    if angle.abs() > 1e-8 {
        return None;
    }
    let low = stops
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.angle.total_cmp(&b.angle))?
        .0;
    stops.rotate_left(low);
    Some(stops)
}

/// Lines on the unrolled band that come this close touch, as those of a profile do
const TOUCHING: f64 = 1e-9;

/// How far a place is from a straight step
fn gap(p: V2, [a, b]: [V2; 2]) -> f64 {
    let way = b - a;
    let share = ((p - a).dot(way) / way.dot(way)).clamp(0.0, 1.0);
    (a + way * share - p).len()
}

/// Whether two steps touch, other than at a corner that they share
fn meet(s: [V2; 2], t: [V2; 2]) -> bool {
    let shared = s.iter().filter(|p| t.contains(p)).count();
    if shared == 2 {
        return true;
    }
    let ends_on =
        |s: [V2; 2], t: [V2; 2]| s.iter().any(|p| !t.contains(p) && gap(*p, t) <= TOUCHING);
    let splits = |[a, b]: [V2; 2], t: [V2; 2]| {
        let [p, q] = t.map(|p| (b - a).cross(p - a) > 0.0);
        p != q
    };
    ends_on(s, t) || ends_on(t, s) || shared == 0 && splits(s, t) && splits(t, s)
}

/// The least and the most longitude of a line
fn span(line: impl Iterator<Item = V2>) -> (f64, f64) {
    line.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
        (low.min(p.x), high.max(p.x))
    })
}

/// What is left of a band after the sections so far
///
/// Its outline is simple, and stays so with a section that touches it only at its ends. The piece
/// that is split off then has the winding and less than the area of what was left only if the section
/// runs inside, as one outside, such as across a slot, makes one of both pieces run backwards. So a
/// cut looks at the new piece and at the edges beside the section, and never at the whole band again
struct Rest<'a> {
    stops: &'a [Stop],
    left: usize,
    right: usize,
    /// The last section, which closes the band where it was cut
    closing: Vec<V2>,
    area: f64,
    hollow: bool,
}

impl<'a> Rest<'a> {
    /// The area of a simple outline with the winding of the band
    fn area(points: &[V2], hollow: bool) -> Option<f64> {
        let wire = Loop::polygon(points).ok()?;
        let area = wire.area();
        ((area < 0.0) == hollow && Profile::new(wire).is_ok()).then_some(area.abs())
    }

    /// None for an outline that touches itself, which has no safe section
    fn whole(stops: &'a [Stop], hollow: bool) -> Option<Self> {
        let points: Vec<V2> = stops.iter().flat_map(|s| s.path.iter().copied()).collect();
        Some(Self {
            stops,
            left: 0,
            right: stops.len(),
            closing: Vec::new(),
            area: Self::area(&points, hollow)?,
            hollow,
        })
    }

    /// Splits off the piece up to a section from `i` to `j`, unless that leaves the band
    fn split(&mut self, i: usize, j: usize, mut section: Vec<V2>) -> bool {
        let stops = self.stops;
        // both ends are the very corners of the outline, so a shared corner is an equal one
        let [from, to] = [i, j].map(|k| stops[k].path[0]);
        *section.first_mut().expect("a section has two ends") = from;
        section.push(to);
        let (low, high) = span(section.iter().copied());
        let is_clear = (i..j).all(|k| {
            let edge = || stops[k].path.iter().copied().chain([stops[k + 1].path[0]]);
            let (from, to) = span(edge());
            from > high + TOUCHING
                || to < low - TOUCHING
                || edge().zip(edge().skip(1)).all(|(a, b)| {
                    let mut steps = section.windows(2);
                    steps.all(|step| !meet([step[0], step[1]], [a, b]))
                })
        });
        if !is_clear {
            return false;
        }
        let edges = |of: Range<usize>| stops[of].iter().flat_map(|s| s.path.iter().copied());
        let piece: Vec<V2> = edges(self.left..i)
            .chain(section[..section.len() - 1].iter().copied())
            .chain(edges(j..self.right))
            .chain(self.closing.iter().skip(1).rev().copied())
            .collect();
        match Self::area(&piece, self.hollow) {
            Some(area) if area < self.area => {
                self.area -= area;
                (self.left, self.right, self.closing) = (i, j, section);
                true
            }
            _ => false,
        }
    }
}

/// A section through both corners. The plane parallel to a cone's axis cuts a hyperbola
fn section(axis: Axis, surface: Surface, a: V3, b: V3) -> Option<EdgeCurve> {
    let z = axis.direction.vector();
    let chord = b - a;
    let across = z.cross(chord).len();
    if across <= EXACT {
        return Some(EdgeCurve::Line);
    }
    let Surface::Cylinder { radius, .. } = surface else {
        let outward = Direction::new(z.cross(chord)).ok()?;
        let plane = Surface::Flat {
            through: a,
            outward,
        };
        return slanted_cut(plane, surface, a);
    };
    // the flank boundaries can be staggered. Projecting the ellipse onto a plane normal
    // to the axis gives a circle, so the projected half axes must both have length radius
    let middle = (a + b) * 0.5;
    let center = axis.through + z * z.dot(middle - axis.through);
    Some(EdgeCurve::Ellipse {
        center,
        x: chord * (radius / across),
        y: (center - middle).unit() * radius,
    })
}

/// Divide a winding band along shared sections. A Boolean on a periodic surface can otherwise
/// use an intersection from the wrong turn, leaving an open or inverted face
pub(super) fn divide(body: &mut TrimmedBody, f: FaceNumber) -> Vec<FaceNumber> {
    let face = &body.faces[f];
    let TrimmedSurface::Plain(
        surface @ (Surface::Cylinder { axis, hollow, .. } | Surface::Cone { axis, hollow, .. }),
    ) = face.surface
    else {
        return Vec::new();
    };
    let [wire] = face.outlines.as_slice() else {
        return Vec::new();
    };
    if !wire
        .iter()
        .any(|u| matches!(body.edges[u.edge].curve, EdgeCurve::Spline(_)))
    {
        return Vec::new();
    }
    let Some(stops) = unroll(body, axis, wire) else {
        return Vec::new();
    };
    let top = stops
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.angle.total_cmp(&b.angle))
        .expect("unrolling starts at a corner")
        .0;
    let mut start = stops[0].angle;
    let end = stops[top].angle;
    if end - start < TAU
        || !stops[..=top].is_sorted_by(|a, b| a.angle <= b.angle + 1e-8)
        || !stops[top..].is_sorted_by(|a, b| a.angle + 1e-8 >= b.angle)
    {
        return Vec::new();
    }
    let Some(mut rest) = Rest::whole(&stops, hollow) else {
        return Vec::new();
    };
    let mut cuts = Vec::new();
    let mut j = stops.len() - 1;
    // the flank patches span about a quarter turn. Aim for two per section and one at the end, but
    // take a corner closer to either end when a long circular arc leaves no other choice
    for i in 1..top {
        let a = &stops[i];
        if (a.angle - start < PI * 0.75 && stops[i + 1].angle - start < TAU)
            || (end - a.angle < PI * 0.5 && end - start <= TAU)
        {
            continue;
        }
        let distance = |k: usize| (stops[k].angle - a.angle).abs();
        while j > top + 1 && distance(j - 1) < distance(j) {
            j -= 1;
        }
        // keep the section within half a flank patch of the generator
        if distance(j) > PI * 0.25 || j == rest.right {
            continue;
        }
        let b = &stops[j];
        let Some(curve) = section(
            axis,
            surface,
            body.corners[a.corner],
            body.corners[b.corner],
        ) else {
            continue;
        };
        let edge = TrimmedEdge {
            from: a.corner,
            to: b.corner,
            curve,
            reversed: false,
        };
        let mut angle = a.angle;
        let Some(path) = trace(body, axis, &edge, true, &mut angle) else {
            continue;
        };
        if (angle - b.angle).abs() > 1e-8 || !rest.split(i, j, path) {
            continue;
        }
        if a.angle.max(b.angle) - start > TAU {
            return Vec::new();
        }
        cuts.push((i, j, edge));
        start = a.angle.min(b.angle);
    }
    if end - start > TAU {
        return Vec::new();
    }
    let mut added = Vec::new();
    let mut left = 0;
    let mut right = stops.len();
    let mut previous = None;
    for (i, j, edge) in cuts {
        let across = EdgeUse {
            edge: body.edges.push(edge),
            forward: true,
        };
        let outline = previous
            .into_iter()
            .chain(stops[left..i].iter().map(|s| s.next))
            .chain([across])
            .chain(stops[j..right].iter().map(|s| s.next))
            .collect();
        added.push(body.faces.push(TrimmedFace {
            surface: TrimmedSurface::Plain(surface),
            outlines: vec![outline],
            is_open_side: false,
        }));
        previous = Some(across.turned());
        left = i;
        right = j;
    }
    if let Some(last) = previous {
        body.faces[f].outlines = vec![
            std::iter::once(last)
                .chain(stops[left..right].iter().map(|s| s.next))
                .collect(),
        ];
    }
    added
}
