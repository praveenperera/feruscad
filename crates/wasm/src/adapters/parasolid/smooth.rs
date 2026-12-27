//! Creased and closed splines, taken apart into pieces that the format takes
//!
//! No point of the shape changes. A cut follows a crease that is there already, or a line on a
//! smooth patch. An edge between two faces gets every corner that either side needs, so both keep
//! using the same edges

use feruscad_kernel::trig::{atan2, ln, sin_cos, sinh};
use std::collections::HashMap;
use std::f64::consts::TAU;

use crate::adapters::parasolid::geometry::{Curve, Surface, Unit, Vector, cross, dot, far, minus};
use crate::adapters::parasolid::solid::{
    Draft, DraftEdge, DraftFace, EdgeId, Ends, FaceId, Fault, Use, VertexId,
};
use crate::adapters::parasolid::spline::Spline;

/// Places closer than this are one corner: the linear precision of the format, in meters
const TOUCH: f64 = 1e-8;

/// Places where a patch comes apart along each axis, the two ends with them
type Lines = [Vec<f64>; 2];

impl Draft {
    /// The same shape without a crease inside any face or edge, and without closed splines, other
    /// than edges that are smooth all around
    ///
    /// Fails with [`Fault::TrimmedCrease`] for a patch to cut whose borders are not its own four
    /// sides
    pub fn smoothed(mut self) -> Result<Self, Fault> {
        let lines: Vec<Option<Lines>> = self.faces.iter().map(|f| lines_of(&f.surface)).collect();
        let mut stops: Vec<Vec<Vector>> = vec![Vec::new(); self.edges.len()];
        for (face, lines) in self.faces.iter().zip(&lines) {
            let (Surface::Spline(s), Some(lines)) = (&face.surface, lines) else {
                continue;
            };
            for place in corners_on_borders(s, lines) {
                for u in face.loops.iter().flatten() {
                    if self.edges[u.edge.0].curve.misses(place) <= TOUCH {
                        stops[u.edge.0].push(place);
                    }
                }
            }
        }
        let mut pieces = Vec::with_capacity(self.edges.len());
        for (e, stops) in std::mem::take(&mut self.edges).into_iter().zip(stops) {
            pieces.push(self.divided(e, &stops)?);
        }
        for face in &mut self.faces {
            for around in &mut face.loops {
                *around = around
                    .iter()
                    .flat_map(|u| {
                        let own = pieces[u.edge.0].iter().map(|&edge| Use { edge, ..*u });
                        let mut own: Vec<Use> = own.collect();
                        if !u.forward {
                            own.reverse();
                        }
                        own
                    })
                    .collect();
            }
        }
        let mut parts: Vec<Vec<FaceId>> = Vec::with_capacity(lines.len());
        for (i, lines) in lines.into_iter().enumerate() {
            let mut own = vec![FaceId(i)];
            if let Some(lines) = lines {
                let mut patches = self.patches(i, &lines)?.into_iter();
                self.faces[i] = patches.next().ok_or(Fault::TrimmedCrease(FaceId(i)))?;
                for patch in patches {
                    own.push(FaceId(self.faces.len()));
                    self.faces.push(patch);
                }
            }
            parts.push(own);
        }
        for shell in std::iter::once(&mut self.outside).chain(&mut self.hollows) {
            let all = shell
                .iter()
                .map(|f| parts.get(f.0).cloned().ok_or(Fault::Missing));
            *shell = all.collect::<Result<Vec<_>, _>>()?.concat();
        }
        Ok(self)
    }

    /// The corner at a place, a new one if there is none among `known`
    fn corner(&mut self, known: &[VertexId], at: Vector) -> VertexId {
        let near = known.iter().find(|v| far(self.vertices[v.0], at) <= TOUCH);
        near.copied().unwrap_or_else(|| {
            self.vertices.push(at);
            VertexId(self.vertices.len() - 1)
        })
    }

    /// Puts an edge back with a corner at each stop, crease and closing point. The pieces come in
    /// the order of the edge
    fn divided(&mut self, e: DraftEdge, stops: &[Vector]) -> Result<Vec<EdgeId>, Fault> {
        let spline = match &e.curve {
            Curve::Spline(s) => Some(s),
            _ => None,
        };
        let mut cuts = spline.map_or_else(Vec::new, hyperbola_cuts);
        let is_whole = cuts.is_empty()
            && stops.is_empty()
            && spline.is_none_or(|s| s.creases(0).is_empty() && !s.is_cornered());
        if is_whole {
            self.edges.push(e);
            return Ok(vec![EdgeId(self.edges.len() - 1)]);
        }
        // from here on everything runs the way of the curve
        let ends = match e.ends {
            Ends::Ring => None,
            Ends::Between(a, b) if e.with_curve => Some([a, b]),
            Ends::Between(a, b) => Some([b, a]),
        };
        let turn = e.curve.turn();
        let place = |v: VertexId| self.vertices.get(v.0).copied().ok_or(Fault::Missing);
        let start = match (ends, spline) {
            (Some([a, _]), _) => e.curve.number(place(a)?),
            (None, Some(s)) => s.domain(0).0,
            (None, None) => stops.first().map_or(0.0, |&p| e.curve.number(p)),
        };
        // numbers rise from the start on, over the closing point of a curve where they have to
        let after = |t: f64| match turn {
            Some(turn) if t <= start + turn * 1e-9 => t + turn,
            _ => t,
        };
        let is_around = ends.is_none_or(|[a, b]| a == b);
        let end = match (ends, turn) {
            (_, Some(turn)) if is_around => start + turn,
            (Some([_, b]), _) => after(e.curve.number(place(b)?)),
            (None, _) => return Err(Fault::EndlessCurve(EdgeId(self.edges.len()))),
        };
        cuts.extend(stops.iter().map(|&p| after(e.curve.number(p))));
        if let Some(s) = spline {
            cuts.extend(s.creases(0).into_iter().map(after));
            if turn.is_some() {
                cuts.push(after(s.domain(0).0));
            }
        }
        if is_around && cuts.iter().all(|&t| near(t, start) || near(t, end)) {
            cuts.push(0.5 * (start + end));
        }
        cuts.retain(|&t| t > start && t < end);
        cuts.sort_by(f64::total_cmp);
        // a crease of the edge and a line of a face beside it are one place
        let at = |t: f64| e.curve.at(turn.map_or(t, |turn| e.curve.wrapped(t, turn)));
        let limits = [at(start), at(end)];
        let mut kept: Vec<f64> = Vec::new();
        for t in cuts {
            let p = at(t);
            let is_new = kept.last().is_none_or(|&k| far(at(k), p) > TOUCH);
            if is_new && limits.iter().all(|&l| far(l, p) > TOUCH) {
                kept.push(t);
            }
        }
        let first = match ends {
            Some([a, _]) => a,
            None => self.corner(&[], limits[0]),
        };
        let mut way = vec![(start, first)];
        for t in kept {
            let v = self.corner(&[], at(t));
            way.push((t, v));
        }
        way.push((end, ends.map_or(first, |[_, b]| b)));
        let mut made = Vec::with_capacity(way.len() - 1);
        for pair in way.windows(2) {
            let [(a, from), (b, to)] = [pair[0], pair[1]];
            let curve = match spline {
                None => e.curve.clone(),
                Some(s) => {
                    let (low, high) = s.domain(0);
                    let long = high - low;
                    // a piece lies on one side of the closing point, as that is always a cut
                    let shift = if turn.is_some() && 0.5 * (a + b) > high {
                        long
                    } else {
                        0.0
                    };
                    self.shortened(s, [a - shift, b - shift], [from, to])?
                }
            };
            self.edges.push(DraftEdge {
                curve,
                with_curve: e.with_curve,
                ends: if e.with_curve {
                    Ends::Between(from, to)
                } else {
                    Ends::Between(to, from)
                },
            });
            made.push(EdgeId(self.edges.len() - 1));
        }
        if !e.with_curve {
            made.reverse();
        }
        Ok(made)
    }

    /// The part of a spline between two of its parameters, as a line where it is one
    fn shortened(
        &self,
        s: &Spline<1>,
        [a, b]: [f64; 2],
        [from, to]: [VertexId; 2],
    ) -> Result<Curve, Fault> {
        let (low, high) = s.domain(0);
        let mut own = s.clone();
        if b < high && !near(b, high) {
            [own, _] = own.cut(0, b)?;
        }
        if a > low && !near(a, low) {
            [_, own] = own.cut(0, a)?;
        }
        straightened(own, [self.vertices[from.0], self.vertices[to.0]])
    }

    /// The pieces of a patch between its lines, with the edges inside it
    fn patches(&mut self, i: usize, lines: &Lines) -> Result<Vec<DraftFace>, Fault> {
        let trimmed = Fault::TrimmedCrease(FaceId(i));
        let face = self.faces[i].clone();
        let Surface::Spline(whole) = &face.surface else {
            return Err(trimmed);
        };
        // the border uses by their first corner, in the way of the face
        let mut after: HashMap<VertexId, Use> = HashMap::new();
        let mut known = Vec::new();
        let mut open = 0;
        for &u in face.loops.iter().flatten() {
            let from = self.way(u)?[0];
            if after.insert(from, u).is_some() {
                return Err(trimmed);
            }
            known.push(from);
            open += 1;
        }
        let closed = [0, 1].map(|axis| whole.is_closed(axis));
        let count = [0, 1].map(|axis| lines[axis].len() - 1);
        let mut corner_at = HashMap::new();
        for a in 0..=count[0] {
            for b in 0..=count[1] {
                // the two ends of a closed axis are one line
                let own = [(a, 0), (b, 1)].map(
                    |(k, axis): (usize, usize)| {
                        if closed[axis] { k % count[axis] } else { k }
                    },
                );
                if corner_at.contains_key(&own) {
                    continue;
                }
                let p = whole.at([lines[0][own[0]], lines[1][own[1]]]);
                let is_border = (0..2).any(|x| !closed[x] && (own[x] == 0 || own[x] == count[x]));
                let v = self.corner(if is_border { &known } else { &[] }, p);
                if is_border && !after.contains_key(&v) {
                    return Err(trimmed);
                }
                corner_at.insert(own, v);
            }
        }
        let corner = |a: usize, b: usize| {
            let own =
                [(a, 0), (b, 1)].map(|(k, axis)| if closed[axis] { k % count[axis] } else { k });
            corner_at[&own]
        };
        let mut inner: HashMap<(usize, usize, usize), EdgeId> = HashMap::new();
        let mut made = Vec::with_capacity(count[0] * count[1]);
        for (a, strip) in whole
            .cut_all(0, &lines[0][1..count[0]])?
            .into_iter()
            .enumerate()
        {
            for (b, patch) in strip
                .cut_all(1, &lines[1][1..count[1]])?
                .into_iter()
                .enumerate()
            {
                let mut around = Vec::new();
                // counterclockwise over u and v: the axis that stays, its end, and whether the side
                // runs the way of the other axis
                for (fixed, high, ahead) in [
                    (1, false, true),
                    (0, true, true),
                    (1, true, false),
                    (0, false, false),
                ] {
                    let ahead = ahead == face.outward;
                    let ends = match (fixed, high) {
                        (1, false) => [corner(a, b), corner(a + 1, b)],
                        (1, _) => [corner(a, b + 1), corner(a + 1, b + 1)],
                        (_, false) => [corner(a, b), corner(a, b + 1)],
                        _ => [corner(a + 1, b), corner(a + 1, b + 1)],
                    };
                    let line = [a, b][fixed] + usize::from(high);
                    let on_border = !closed[fixed] && (line == 0 || line == count[fixed]);
                    let mut side = Vec::new();
                    if on_border {
                        let [mut at, end] = if ahead { ends } else { [ends[1], ends[0]] };
                        while at != end || side.is_empty() {
                            let u = after.remove(&at).ok_or(trimmed)?;
                            open -= 1;
                            at = self.way(u)?[1];
                            side.push(u);
                        }
                    } else {
                        let line = if closed[fixed] {
                            line % count[fixed]
                        } else {
                            line
                        };
                        let key = (fixed, line, [a, b][1 - fixed]);
                        let edge = match inner.get(&key) {
                            Some(&edge) => edge,
                            None => {
                                let places = ends.map(|v| self.vertices[v.0]);
                                self.edges.push(DraftEdge {
                                    curve: straightened(patch.border(fixed, high)?, places)?,
                                    with_curve: true,
                                    ends: Ends::Between(ends[0], ends[1]),
                                });
                                let edge = EdgeId(self.edges.len() - 1);
                                inner.insert(key, edge);
                                edge
                            }
                        };
                        side.push(Use {
                            edge,
                            forward: ahead,
                        });
                    }
                    around.push(side);
                }
                // an inward face has its left on the other side
                if !face.outward {
                    around.reverse();
                }
                made.push(DraftFace {
                    surface: Surface::Spline(patch),
                    outward: face.outward,
                    loops: vec![around.concat()],
                    tips: Vec::new(),
                    color: face.color,
                });
            }
        }
        // what is left is a border inside the patch, as of a hole
        if open != 0 || !face.tips.is_empty() {
            return Err(trimmed);
        }
        Ok(made)
    }

    /// The first and the last corner of a use
    fn way(&self, u: Use) -> Result<[VertexId; 2], Fault> {
        match self.edges[u.edge.0].ends {
            Ends::Ring => Err(Fault::EndlessCurve(u.edge)),
            Ends::Between(a, b) if u.forward => Ok([a, b]),
            Ends::Between(a, b) => Ok([b, a]),
        }
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1.0)
}

/// Where a patch has to come apart, or none for one that is fine as it is
fn lines_of(surface: &Surface) -> Option<Lines> {
    let Surface::Spline(s) = surface else {
        return None;
    };
    let mut lines = [0, 1].map(|axis| s.creases(axis));
    for (axis, own) in lines.iter_mut().enumerate() {
        let (low, high) = s.domain(axis);
        // one line across a closed axis only opens it, and the piece still meets itself
        if s.is_closed(axis) && own.is_empty() {
            own.push(0.5 * (low + high));
        }
        own.insert(0, low);
        own.push(high);
    }
    lines.iter().any(|own| own.len() > 2).then_some(lines)
}

/// Where the lines of a patch end on its borders
fn corners_on_borders(s: &Spline<2>, lines: &Lines) -> Vec<Vector> {
    let mut found = Vec::new();
    for axis in 0..2 {
        let other = 1 - axis;
        if s.is_closed(other) {
            continue;
        }
        let (low, high) = s.domain(other);
        for &t in &lines[axis] {
            for end in [low, high] {
                let mut at = [end; 2];
                at[axis] = t;
                found.push(s.at(at));
            }
        }
    }
    found
}

/// Equal steps along the hyperbolic parameter of a rational quadratic
///
/// Long arcs lose accuracy when a reader fits their projection onto a cone.
/// A half span of 0.6 limits each middle weight to cosh(0.6), below 1.19
fn hyperbola_cuts(s: &Spline<1>) -> Vec<f64> {
    let Some(&[a, w, b]) = s.weights.as_deref() else {
        return Vec::new();
    };
    if s.axes[0].degree != 2 || a != 1. || b != 1. || w <= 1. {
        return Vec::new();
    }
    let half = ln(w + (w * w - 1.).sqrt());
    let count = (half / 0.6).ceil().min(64.) as usize;
    let (low, high) = s.domain(0);
    (1..count)
        .map(|i| {
            let t = half * i as f64 / count as f64;
            low + (high - low) * sinh(t) / (sinh(t) + sinh(half - t))
        })
        .collect()
}

/// A spline of two controls is a line between its corners
fn straightened(mut s: Spline<1>, [from, to]: [Vector; 2]) -> Result<Curve, Fault> {
    Ok(if s.controls.len() == 2 {
        Curve::Line {
            through: from,
            along: Unit::of(minus(to, from))?,
        }
    } else {
        // geometric scaling of the three weights changes only the parameter on this arc
        if s.axes[0].degree == 2
            && let Some(&[a, w, b]) = s.weights.as_deref()
        {
            let middle = w / a.sqrt() / b.sqrt();
            if middle > 1. {
                s = Spline::new(s.axes, s.controls, &[1., middle, 1.])?;
            }
        }
        Curve::Spline(s)
    })
}

impl Curve {
    /// How far the parameter goes until the curve is back at its start
    fn turn(&self) -> Option<f64> {
        match self {
            Self::Line { .. } => None,
            Self::Circle { .. } | Self::Ellipse { .. } => Some(TAU),
            Self::Spline(s) => s.is_closed(0).then(|| s.domain(0).1 - s.domain(0).0),
        }
    }

    fn wrapped(&self, t: f64, turn: f64) -> f64 {
        match self {
            Self::Spline(s) if t > s.domain(0).1 => t - turn,
            _ => t,
        }
    }

    fn misses(&self, p: Vector) -> f64 {
        far(self.at(self.number(p)), p)
    }

    fn at(&self, t: f64) -> Vector {
        let oval = |centre: Vector, normal: Unit, x: Unit, a: f64, b: f64| {
            let y = cross(normal.vector(), x.vector());
            let (sin, cos) = sin_cos(t);
            std::array::from_fn(|i| centre[i] + a * cos * x.vector()[i] + b * sin * y[i])
        };
        match *self {
            Self::Spline(ref s) => s.at([t]),
            Self::Line { through, along } => {
                std::array::from_fn(|i| through[i] + t * along.vector()[i])
            }
            Self::Circle {
                centre,
                normal,
                x,
                radius,
            } => oval(centre, normal, x, radius, radius),
            Self::Ellipse {
                centre,
                normal,
                x,
                major,
                minor,
            } => oval(centre, normal, x, major, minor),
        }
    }

    /// The parameter of the place on the curve that is closest to one nearly on it
    fn number(&self, p: Vector) -> f64 {
        let around = |centre: Vector, normal: Unit, x: Unit, a: f64, b: f64| {
            let d = minus(p, centre);
            let y = cross(normal.vector(), x.vector());
            atan2(dot(d, y) / b, dot(d, x.vector()) / a)
        };
        match *self {
            Self::Spline(ref s) => closest(s, p),
            Self::Line { through, along } => dot(minus(p, through), along.vector()),
            Self::Circle {
                centre, normal, x, ..
            } => around(centre, normal, x, 1.0, 1.0),
            Self::Ellipse {
                centre,
                normal,
                x,
                major,
                minor,
            } => around(centre, normal, x, major, minor),
        }
    }
}

/// Looks at places between all knots, and then closer and closer around the best one
fn closest(s: &Spline<1>, p: Vector) -> f64 {
    const PARTS: usize = 16;
    let knots: Vec<f64> = s.axes[0].knots.iter().map(|k| k.0).collect();
    let mut places: Vec<f64> = Vec::with_capacity(PARTS * knots.len());
    for w in knots.windows(2) {
        places.extend((0..PARTS).map(|i| w[0] + (w[1] - w[0]) * i as f64 / PARTS as f64));
    }
    places.push(knots[knots.len() - 1]);
    let gap = |t: f64| far(s.at([t]), p);
    let gaps: Vec<f64> = places.iter().map(|&t| gap(t)).collect();
    let best = (0..places.len())
        .min_by(|&a, &b| gaps[a].total_cmp(&gaps[b]))
        .expect("a spline has knots");
    // a knot that is the place gives its own number, without a rounding error
    if gaps[best] <= TOUCH * 1e-4 {
        return places[best];
    }
    let mut low = places[best.saturating_sub(1)];
    let mut high = places[(best + 1).min(places.len() - 1)];
    for _ in 0..90 {
        let (a, b) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if gap(a) <= gap(b) {
            high = b;
        } else {
            low = a;
        }
    }
    0.5 * (low + high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::parasolid::spline::Basis;
    use crate::adapters::parasolid::{Schema, Solid, Transmission};

    /// A bar of length 2 along x whose section is a unit square with a roof: the top rises to a
    /// crease in the middle
    fn roof() -> Draft {
        let v = |x: f64, y: f64, z: f64| [x, y, z];
        let vertices = vec![
            v(0., 0., 0.),
            v(2., 0., 0.),
            v(2., 1., 0.),
            v(0., 1., 0.),
            v(0., 0., 1.),
            v(2., 0., 1.),
            v(2., 1., 1.),
            v(0., 1., 1.),
        ];
        let line = |a: usize, b: usize| DraftEdge {
            curve: Curve::Line {
                through: vertices[a],
                along: Unit::of(minus(vertices[b], vertices[a])).unwrap(),
            },
            with_curve: true,
            ends: Ends::Between(VertexId(a), VertexId(b)),
        };
        let bend = || Basis::new(1, &[0., 0., 0.5, 1., 1.]).unwrap();
        let gable = |a: usize, b: usize, x: f64| DraftEdge {
            curve: Curve::Spline(
                Spline::new(
                    [bend()],
                    vec![vertices[a], [x, 0.5, 1.5], vertices[b]],
                    &[1.; 3],
                )
                .unwrap(),
            ),
            with_curve: true,
            ends: Ends::Between(VertexId(a), VertexId(b)),
        };
        let edges = vec![
            line(0, 1),
            line(1, 2),
            line(2, 3),
            line(3, 0),
            line(0, 4),
            line(1, 5),
            line(2, 6),
            line(3, 7),
            line(4, 5),
            gable(5, 6, 2.),
            line(6, 7),
            gable(4, 7, 0.),
        ];
        let uses_of = |uses: &[(usize, bool)]| {
            let own = uses.iter().map(|&(e, forward)| Use {
                edge: EdgeId(e),
                forward,
            });
            own.collect::<Vec<_>>()
        };
        let flat = |through: Vector, normal: Vector, x: Vector, uses: &[(usize, bool)]| DraftFace {
            surface: Surface::Plane {
                through,
                normal: Unit::of(normal).unwrap(),
                x: Unit::of(x).unwrap(),
            },
            outward: true,
            loops: vec![uses_of(uses)],
            tips: vec![],
            color: None,
        };
        let top = Spline::new(
            [Basis::new(1, &[0., 0., 1., 1.]).unwrap(), bend()],
            vec![
                vertices[4],
                [0., 0.5, 1.5],
                vertices[7],
                vertices[5],
                [2., 0.5, 1.5],
                vertices[6],
            ],
            &[1.; 6],
        )
        .unwrap();
        let faces = vec![
            flat(
                [0.; 3],
                [0., 0., -1.],
                [1., 0., 0.],
                &[(0, false), (3, false), (2, false), (1, false)],
            ),
            flat(
                [0.; 3],
                [0., -1., 0.],
                [1., 0., 0.],
                &[(0, true), (5, true), (8, false), (4, false)],
            ),
            flat(
                [2., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                &[(1, true), (6, true), (9, false), (5, false)],
            ),
            flat(
                [0., 1., 0.],
                [0., 1., 0.],
                [1., 0., 0.],
                &[(2, true), (7, true), (10, false), (6, false)],
            ),
            flat(
                [0.; 3],
                [-1., 0., 0.],
                [0., 1., 0.],
                &[(3, true), (4, true), (11, true), (7, false)],
            ),
            DraftFace {
                surface: Surface::Spline(top),
                outward: true,
                loops: vec![uses_of(&[(8, true), (9, true), (10, true), (11, false)])],
                tips: vec![],
                color: Some(crate::adapters::parasolid::Color::new([1., 0., 0.]).unwrap()),
            },
        ];
        Draft {
            vertices,
            edges,
            outside: (0..faces.len()).map(FaceId).collect(),
            faces,
            hollows: vec![],
        }
    }

    #[test]
    fn a_creased_face_comes_apart_at_its_crease() {
        assert_eq!(Solid::new(roof()), Err(Fault::Crease));
        let smooth = roof().smoothed().unwrap();
        // the ridge has two new corners and is one new edge, and each gable is two lines
        assert_eq!(
            [
                smooth.vertices.len(),
                smooth.edges.len(),
                smooth.faces.len()
            ],
            [10, 15, 7]
        );
        assert_eq!(smooth.outside.len(), 7);
        // both halves of the top keep its color
        let red = smooth.faces.iter().filter(|f| f.color.is_some());
        assert_eq!(red.count(), 2);
        let ridge = [[0., 0.5, 1.5], [2., 0.5, 1.5]];
        assert!(ridge.iter().all(|p| smooth.vertices.contains(p)));
        let is_line = |e: &DraftEdge| matches!(e.curve, Curve::Line { .. });
        assert!(smooth.edges.iter().all(is_line));
        let solid = Solid::new(smooth).unwrap();
        assert!(
            Transmission::from_part(
                &crate::adapters::parasolid::Part::body(solid),
                Schema::V13006
            )
            .is_ok()
        );
    }

    #[test]
    fn a_crease_across_other_borders_is_refused_by_name() {
        let mut draft = roof();
        // the same crease, with borders that lie on another patch
        let Surface::Spline(top) = &mut draft.faces[5].surface else {
            unreachable!()
        };
        top.controls[0][0] -= 1.0;
        top.controls[1][0] -= 1.0;
        top.controls[2][0] -= 1.0;
        assert_eq!(
            draft.smoothed().err(),
            Some(Fault::TrimmedCrease(FaceId(5)))
        );
    }
}
