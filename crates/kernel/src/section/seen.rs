//! The curve that a surface shows where a plane cuts it, and where its outline is seen from far away

use crate::budget::Limit;
use crate::curve::by_place;
use crate::faces::{FaceGeometry, FaceNumber};
use crate::plane::{Axis, Plane};
use crate::shadow::Cast;
use crate::solid::Solid;
use crate::surface::Surface;
use crate::tolerance::{LEVEL, REACH};
use crate::trig::{hypot, sin_cos_degrees};
use crate::vector::{V2, V3, v2};

use super::restored::{Track, TrueLine, WholeRound};

/// The sine of the most that an axis may lean and still count as square to a plane or along it
const SQUARE: f64 = 1e-9;

/// The least that the points of a round outline may be off its curve and still belong to it, in mm. A
/// little more than the depth of a facet that curves both ways
const DEEP: f64 = 0.05;

/// What a surface shows on a plane
enum Shown {
    /// The edge between two flat faces, whose corners lie on it
    Straight,
    /// One of these
    Rounds(Vec<WholeRound>),
    /// A curve that is no circle and no ellipse
    Other,
}

impl Shown {
    fn round(round: Option<WholeRound>) -> Self {
        round.map_or(Self::Other, |r| Self::Rounds(vec![r]))
    }

    /// The curve that a side between two places follows, where no place is farther off than `deep`
    fn track(self, ends: [V2; 2], deep: f64) -> Track {
        let off = |r: &WholeRound| {
            ends.iter()
                .fold(0.0, |far: f64, &p| far.max(r.off(p).abs()))
        };
        match self {
            Self::Straight => Track::Straight,
            Self::Rounds(all) => {
                let near = all.into_iter().filter(|r| off(r) <= deep);
                near.min_by(|a, b| by_place(&off(a), &off(b)))
                    .map_or(Track::Curved, Track::Round)
            }
            Self::Other => Track::Curved,
        }
    }
}

impl Solid {
    /// The curve that a side of a cut follows, which a face left on the plane
    ///
    /// `ends` are its two places on the drawing, and the material is on its left for somebody who
    /// looks against `facing`
    pub(super) fn track_cut(&self, f: FaceNumber, ends: [V2; 2], on: Plane, facing: V3) -> Track {
        let deep = self.deepest(f);
        let surface = match self.face_geometry(f) {
            Some(FaceGeometry::Plain(s)) => *s,
            Some(FaceGeometry::Spline(_)) | None => Surface::Free,
        };
        let meeting = Meeting {
            through: on.origin(),
            normal: facing,
            ends: ends.map(|p| on.to_world(p)),
            // the cut takes away what is in front of it
            is_convex: true,
        };
        surface
            .ruled(&meeting, on, deep)
            .unwrap_or_else(|| surface.cut_by(on).track(ends, deep))
    }

    /// The curve that an edge between two faces follows, seen along the normal of a plane
    pub(super) fn track_seen(&self, edge: &Cast, on: Plane) -> Result<Track, Limit> {
        let faces = [edge.side, self.pair()[edge.side]].map(|h| self.face_numbers()[h.triangle()]);
        let deep = self.deepest(faces[0]).max(self.deepest(faces[1]));
        let flat = [edge.line.from, edge.line.to];
        let [a, b] = faces.map(|f| self.surface(f).unwrap_or(Surface::Free));
        let plane = |s| {
            matches!(
                s,
                Surface::Flat { .. } | Surface::Unknown { flat: true, .. }
            )
        };
        if plane(a) && plane(b) {
            return Ok(Track::Straight);
        }
        if a.is_flush_with(b) {
            let ends = [edge.side, edge.side.after()].map(|h| self.corner(h));
            return Ok(match a {
                Surface::Cylinder { axis, radius, .. } => match stand(axis, on) {
                    Stand::Upright(_) => circles(axis, on, &[radius]).track(flat, deep),
                    Stand::Along | Stand::Leaning => {
                        silhouette(axis, radius, (0.0, 1.0), ends, on, deep)
                    }
                },
                Surface::Cone { axis, degrees, .. } => {
                    silhouette(axis, 0.0, sin_cos_degrees(degrees), ends, on, deep)
                }
                Surface::Sphere { center, .. } => self.crest_seen(edge, a, center, on, deep)?,
                Surface::Torus { axis, .. } if matches!(stand(axis, on), Stand::Upright(_)) => {
                    self.crest_seen(edge, a, axis.through, on, deep)?
                }
                _ => Track::Curved,
            });
        }
        let pair = self.pair()[edge.side];
        // each side of the edge runs with its own face on the left
        for (side, h, other) in [(a, pair, b), (b, edge.side, a)] {
            if let Surface::Flat { through, outward } = other {
                let normal = outward.vector();
                let beyond = self.corner(self.pair()[h].before());
                let meeting = Meeting {
                    through,
                    normal,
                    ends: [h, h.after()].map(|h| self.corner(h)),
                    is_convex: (beyond - through).dot(normal) < 0.0,
                };
                return Ok(side.rim_seen(&meeting, on, flat, deep));
            }
            // every edge on an upright cylinder projects onto its circle
            if let Surface::Cylinder { axis, radius, .. } = side
                && matches!(stand(axis, on), Stand::Upright(_))
            {
                return Ok(circles(axis, on, &[radius]).track(flat, deep));
            }
        }
        Ok(Track::Curved)
    }

    fn crest_seen(
        &self,
        edge: &Cast,
        surface: Surface,
        center: V3,
        on: Plane,
        deep: f64,
    ) -> Result<Track, Limit> {
        let up = on.normal().vector();
        let Some(height) = self.crest_height(edge.side, surface, center, up)? else {
            return Ok(Track::Curved);
        };
        let point = center + up * height;
        let Ok(level) = on.at(on.origin() + up * (point - on.origin()).dot(up)) else {
            return Ok(Track::Curved);
        };
        Ok(surface
            .cut_by(level)
            .track([edge.line.from, edge.line.to], deep))
    }

    /// How far the points of a side may lie off the true curve of a face, in mm
    fn deepest(&self, f: FaceNumber) -> f64 {
        let chord = self.chord_bound(f).unwrap_or(0.0) + self.grid_error(f);
        // a face that curves both ways can be twice as deep
        DEEP.max(2.5 * chord)
    }
}

/// An edge between a flat face and another one
struct Meeting {
    /// A place on the flat face
    through: V3,
    /// Out of the material of the flat face
    normal: V3,
    /// Its two corners, with the flat face on the left for somebody who looks against the normal
    ends: [V3; 2],
    /// Whether the material fills less than half a turn around the edge
    is_convex: bool,
}

/// One of the straight lines on a cylinder or a cone, where a plane meets it
struct Ruling {
    through: V3,
    way: V3,
    /// The direction in the plane that leads out of the cylinder or cone
    out: V3,
}

impl Ruling {
    fn seen(&self, on: Plane) -> Option<TrueLine> {
        let [x, y] = [on.x(), on.y()].map(|d| self.way.dot(d.vector()));
        TrueLine::new(on.to_local(self.through), v2(x, y).left())
    }
}

/// The directions square to an axis that have this cosine to the side where `toward` leads, each
/// with the direction from the other one to it. A cosine that is `slack` off one gives a single one
fn spokes(way: V3, toward: V3, cosine: f64, slack: f64) -> Vec<(V3, V3)> {
    let level = toward - way * toward.dot(way);
    if level.len() <= SQUARE || cosine.abs() > 1.0 + slack {
        return Vec::new();
    }
    let middle = level.unit();
    let beside = way.cross(middle);
    if cosine.abs() >= 1.0 - slack {
        return vec![(middle * cosine.signum(), beside)];
    }
    let wide = (1.0 - cosine * cosine).sqrt();
    [1.0, -1.0]
        .map(|side| (middle * cosine + beside * (wide * side), beside * side))
        .into()
}

/// The edge where a cylinder or cone turns away from the viewer. The corners of facets are never
/// farther out than this line, so it is the line and not they that is the outline
fn silhouette(
    axis: Axis,
    radius: f64,
    (sin, cos): (f64, f64),
    ends: [V3; 2],
    on: Plane,
    deep: f64,
) -> Track {
    let [p, q] = ends.map(|p| axis.away(p));
    // the edge has to run at one angle around the axis
    if p.cross(q).len() > SQUARE * p.len() * q.len() || p.dot(q) < 0.0 {
        return Track::Curved;
    }
    let (way, up) = (axis.direction.vector(), on.normal().vector());
    // where the normal of the surface is square to the view
    let cosine = sin * way.dot(up) / (cos * way.cross(up).len());
    let near = spokes(way, up, cosine, 0.0)
        .into_iter()
        .map(|(spoke, _)| spoke)
        .max_by(|a, b| a.dot(p + q).total_cmp(&b.dot(p + q)));
    let line = near.and_then(|spoke| {
        let normal = spoke * cos - way * sin;
        TrueLine::new(
            on.to_local(axis.through + spoke * radius),
            v2(normal.dot(on.x().vector()), normal.dot(on.y().vector())),
        )
    });
    line.map_or(Track::Curved, |line| {
        line.track(ends.map(|p| on.to_local(p)), deep)
    })
}

/// How an axis stands to a plane
enum Stand {
    /// It goes straight through, at this place
    Upright(V2),
    /// It runs along the plane
    Along,
    /// It goes through at a slant
    Leaning,
}

fn stand(axis: Axis, on: Plane) -> Stand {
    let way = axis.direction.vector();
    let up = on.normal().vector();
    if way.cross(up).len() <= SQUARE {
        Stand::Upright(on.to_local(axis.through))
    } else if way.dot(up).abs() <= SQUARE {
        Stand::Along
    } else {
        Stand::Leaning
    }
}

impl Surface {
    /// How far a place is off a cylinder or cone, or none for any other surface
    fn off_ruled(self, p: V3) -> Option<f64> {
        match self {
            Self::Cylinder { axis, radius, .. } => Some(axis.away(p).len() - radius),
            Self::Cone { axis, degrees, .. } => {
                let (sin, cos) = sin_cos_degrees(degrees);
                let along = (p - axis.through).dot(axis.direction.vector());
                Some(axis.away(p).len() * cos - along * sin)
            }
            _ => None,
        }
    }

    /// The straight lines where a plane meets a cylinder along its axis or a cone through its tip, or
    /// none if it meets the surface in any other curve
    fn rulings(self, through: V3, normal: V3) -> Option<Vec<Ruling>> {
        let (axis, radius, (sin, cos), cosine, slack) = match self {
            Self::Cylinder { axis, radius, .. } => {
                if axis.direction.vector().dot(normal).abs() > SQUARE {
                    return None;
                }
                let height = (through - axis.through).dot(normal);
                (axis, radius, (0.0, 1.0), height / radius, LEVEL / radius)
            }
            Self::Cone { axis, degrees, .. } => {
                let way = axis.direction.vector();
                let level = way.cross(normal).len();
                if (through - axis.through).dot(normal).abs() > LEVEL || level <= SQUARE {
                    return None;
                }
                let (sin, cos) = sin_cos_degrees(degrees);
                let cosine = -way.dot(normal) * cos / (sin * level);
                (axis, 0.0, (sin, cos), cosine, SQUARE)
            }
            _ => return None,
        };
        let axial = axis.direction.vector();
        let lines = spokes(axial, normal, cosine, slack).into_iter();
        let lines = lines.map(|(spoke, side)| {
            let way = axial * cos + spoke * sin;
            let out = normal.cross(way);
            Ruling {
                through: axis.through + spoke * radius,
                way,
                out: if out.dot(side) < 0.0 { out * -1.0 } else { out },
            }
        });
        Some(lines.collect())
    }

    /// The straight line that an edge with a flat face follows, or none if that is no line
    fn ruled(self, edge: &Meeting, on: Plane, deep: f64) -> Option<Track> {
        let lines = self.rulings(edge.through, edge.normal)?;
        // a shallow cut puts the corners of facets far off along the plane, so it is their distance
        // from the surface that tells whether they belong to it
        let is_on = |&p: &V3| self.off_ruled(p).is_some_and(|off| off.abs() <= deep);
        if !edge.ends.iter().all(is_on) {
            return Some(Track::Curved);
        }
        let is_hollow = matches!(
            self,
            Self::Cylinder { hollow: true, .. } | Self::Cone { hollow: true, .. }
        );
        // the flat face ends where the round one begins, so the edge runs around the inside of a rod
        // and the outside of a hole
        let right = (edge.ends[1] - edge.ends[0]).cross(edge.normal);
        let away = if is_hollow == edge.is_convex {
            right * -1.0
        } else {
            right
        };
        let own = match &lines[..] {
            [only] => Some(only),
            both => both.iter().find(|line| line.out.dot(away) > 0.0),
        };
        let line = own.and_then(|line| line.seen(on));
        Some(line.map_or(Track::Curved, Track::Generator))
    }

    /// The edge with a flat face, projected along the viewing direction
    ///
    /// `flat` is the same edge on the drawing
    fn rim_seen(self, edge: &Meeting, on: Plane, flat: [V2; 2], deep: f64) -> Track {
        let &Meeting {
            through, normal, ..
        } = edge;
        let up = on.normal().vector();
        let lean = normal.dot(up);
        // a plane seen edge on is a line, whatever ends it
        if lean.abs() <= SQUARE {
            let across = v2(normal.dot(on.x().vector()), normal.dot(on.y().vector()));
            let line = TrueLine::new(on.to_local(through), across);
            return line.map_or(Track::Curved, |line| line.track(flat, deep));
        }
        if let Some(track) = self.ruled(edge, on, deep) {
            return track;
        }
        if normal.cross(up).len() <= SQUARE {
            // use the face plane even where a Boolean moved a vertex
            return on
                .at(on.origin() + up * (through - on.origin()).dot(up))
                .map_or(Shown::Other, |level| self.cut_by(level))
                .track(flat, deep);
        }
        self.slanted_rim(through, normal, on).track(flat, deep)
    }

    /// The edge with a flat face that leans to the drawing, which can look like a circle
    fn slanted_rim(self, through: V3, normal: V3, on: Plane) -> Shown {
        let up = on.normal().vector();
        let lean = normal.dot(up);
        let (axis, radius, slope) = match self {
            Self::Cylinder { axis, radius, .. } => (axis, radius, 0.0),
            Self::Cone { axis, degrees, .. } => {
                let (sin, cos) = sin_cos_degrees(degrees);
                (axis, 0.0, sin / cos)
            }
            _ => return Shown::Other,
        };
        // lift sketch coordinates to the cutting plane. The squared radial distance
        // minus the squared growth along the axis must have equal coefficients
        // on x² and y² and no xy term for the rim to project to a circle
        let lift = |v: V3| v - up * (v.dot(normal) / lean);
        let x = lift(on.x().vector());
        let y = lift(on.y().vector());
        let origin = up * ((through - axis.through).dot(normal) / lean);
        let way = axis.direction.vector();
        let form =
            |u: V3, v: V3| u.cross(way).dot(v.cross(way)) - slope * slope * u.dot(way) * v.dot(way);
        let k = form(x, x);
        if k <= 0.0 || (k - form(y, y)).abs() > SQUARE * k || form(x, y).abs() > SQUARE * k {
            return Shown::Other;
        }
        let shift = v2(-form(origin, x) / k, -form(origin, y) / k);
        let center = origin + x * shift.x + y * shift.y;
        let wide = ((radius * radius - form(center, center)) / k).sqrt();
        Shown::round(WholeRound::circle(on.to_local(axis.through) + shift, wide))
    }

    /// The curve that a plane cuts out of the surface. [`ruled`](Self::ruled) has the straight lines of
    /// cylinders and cones
    fn cut_by(self, on: Plane) -> Shown {
        // how far along an axis the plane crosses it
        let along = |axis: Axis| (on.origin() - axis.through).dot(axis.direction.vector());
        match self {
            Self::Flat { .. } | Self::Unknown { flat: true, .. } => Shown::Straight,
            Self::Cylinder { axis, radius, .. } => match stand(axis, on) {
                Stand::Upright(center) => Shown::round(WholeRound::circle(center, radius)),
                Stand::Along => Shown::Other,
                Stand::Leaning => Shown::round(slanted(axis, radius, on)),
            },
            Self::Cone { axis, degrees, .. } => match stand(axis, on) {
                Stand::Upright(center) => {
                    let (sin, cos) = sin_cos_degrees(degrees);
                    Shown::round(WholeRound::circle(center, along(axis) * sin / cos))
                }
                Stand::Along | Stand::Leaning => Shown::Other,
            },
            Self::Sphere { center, radius, .. } => {
                let height = (center - on.origin()).dot(on.normal().vector());
                let wide = half_chord(radius, height);
                Shown::round(WholeRound::circle(on.to_local(center), wide))
            }
            Self::Torus {
                axis,
                ring_radius,
                tube_radius,
                ..
            } => {
                let wide = half_chord(tube_radius, along(axis));
                circles(axis, on, &[ring_radius + wide, ring_radius - wide])
            }
            Self::Turned {
                axis,
                curve,
                off: 0.0,
            } => {
                let places = curve.passes(v2(0.0, along(axis)), v2(1.0, 0.0));
                let radii: Vec<f64> = places.iter().map(|&t| curve.raw(t).x).collect();
                circles(axis, on, &radii)
            }
            Self::Turned { .. } | Self::Free | Self::Unknown { .. } => Shown::Other,
        }
    }
}

/// Half as wide as a circle is at a distance from its middle
fn half_chord(radius: f64, height: f64) -> f64 {
    (radius * radius - height * height).max(0.0).sqrt()
}

/// Circles around an axis that goes straight through the plane
fn circles(axis: Axis, on: Plane, radii: &[f64]) -> Shown {
    match stand(axis, on) {
        Stand::Upright(center) => {
            let all = radii.iter().filter_map(|&r| WholeRound::circle(center, r));
            Shown::Rounds(all.collect())
        }
        Stand::Along | Stand::Leaning => Shown::Other,
    }
}

/// The ellipse where a plane cuts a cylinder at a slant, or none for one that is too long to draw
fn slanted(axis: Axis, radius: f64, on: Plane) -> Option<WholeRound> {
    let way = axis.direction.vector();
    let up = on.normal().vector();
    let lean = way.dot(up);
    let center = axis.through + way * ((on.origin() - axis.through).dot(up) / lean);
    let flat = v2(way.dot(on.x().vector()), way.dot(on.y().vector()));
    let long = hypot(flat.x, flat.y);
    let u = flat * (radius / (lean.abs() * long));
    let is_in_reach = center.is_in_reach() && u.len() <= REACH;
    is_in_reach
        .then(|| WholeRound::ellipse(on.to_local(center), u, u.left() * (radius / u.len())))
        .flatten()
}
