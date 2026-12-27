//! The direction that a surface faces at each corner of its triangles, for light on it
//!
//! A cylinder, a cone, a ball, a ring or a plane knows its own direction at each place, so its facets look
//! round and its rims stay sharp. All other faces take the mean of the facets around a corner, up to
//! where the surface has a crease

use feruscad_kernel::{FaceNumber, SPECK, Side, Solid, Surface, Table, Triangle, V3, trig, v3};

/// Neighbors of one curved face that turn by more than this many degrees meet in a crease
const CREASE: f64 = 40.0;

/// The same for neighbors on two different faces. A sharp edge of a model may turn by little, while the
/// facets of a smooth curve turn by 8 degrees
const SEAM: f64 = 15.0;

/// Smallest cosine between a facet and the exact direction of its face. A coarse facet turns by up to
/// 45 degrees, and beyond this the face says nothing about the facet
const LEAST_AGREEMENT: f64 = 0.5;

/// The unit vector out of the solid at the start of each side, as the surface there faces
pub(super) fn corner_normals(s: &Solid) -> Table<Side, V3> {
    let facets: Table<Triangle, Facet> = s.triangles().map(|t| Facet::of(s, t)).collect();
    let mut normals: Table<Side, Option<V3>> = s
        .triangles()
        .flat_map(|t| {
            let corners = s.triangle(t);
            let middle = (corners[0] + corners[1] + corners[2]) * (1.0 / 3.0);
            corners.map(|at| facets[t].exact_normal(at, middle))
        })
        .collect();
    let mut is_done = Table::filled(normals.len(), false);
    let mut fan = Vec::new();
    for first in s.corners().ids() {
        if is_done[first] {
            continue;
        }
        fan.clear();
        let mut h = first;
        loop {
            is_done[h] = true;
            fan.push(h);
            h = s.pair()[h].after();
            if h == first {
                break;
            }
        }
        if fan.iter().any(|&h| normals[h].is_none()) {
            smooth_fan(s, &facets, &fan, &mut normals);
        }
    }
    // nothing around a corner without any direction covers anything, and a file still needs a unit vector
    normals.map(|n| n.unwrap_or(v3(0.0, 0.0, 1.0)))
}

/// A triangle as far as light on it goes
struct Facet {
    /// None for a needle, whose direction is only rounding
    normal: Option<V3>,
    face: FaceNumber,
    surface: Surface,
}

impl Facet {
    fn of(s: &Solid, t: Triangle) -> Self {
        let [a, b, c] = s.triangle(t);
        let twice = s.normal(t);
        let longest = a.distance_to(b).max(b.distance_to(c)).max(c.distance_to(a));
        let face = s.face_numbers()[t];
        Self {
            normal: (twice.len() > SPECK * longest).then(|| twice.unit()),
            face,
            surface: s.surface(face).unwrap_or(Surface::Free),
        }
    }

    /// The direction of its exact surface at a corner, unless it has none or that is not the way it lies.
    /// `middle` stands for a corner where the surface has no single direction, as at the tip of a cone
    fn exact_normal(&self, at: V3, middle: V3) -> Option<V3> {
        let exact = normal_of(self.surface, at).or_else(|| normal_of(self.surface, middle))?;
        let agrees = self
            .normal
            .is_none_or(|own| own.dot(exact) >= LEAST_AGREEMENT);
        agrees.then_some(exact)
    }

    /// Whether light goes over the edge to a neighbor without a crease
    fn flows_into(&self, other: &Self) -> bool {
        let (Some(own), Some(next)) = (self.normal, other.normal) else {
            return false;
        };
        let most = match self.surface {
            _ if self.face != other.face => SEAM,
            // neighbors with a larger turn only share the face by a way around the edge
            Surface::Unknown { degrees, .. } => degrees,
            _ => CREASE,
        };
        let (_, least) = trig::sin_cos_degrees(most);
        own.dot(next) >= least - 1e-9
    }
}

/// The direction of an exact surface at a place on it, out of the material. None for other surfaces and
/// where all directions around an axis meet
fn normal_of(surface: Surface, at: V3) -> Option<V3> {
    let (out, is_hollow) = match surface {
        Surface::Flat { outward, .. } => return Some(outward.vector()),
        Surface::Cylinder { axis, hollow, .. } => (
            away_from(axis.through, axis.direction.vector(), at)?,
            hollow,
        ),
        Surface::Cone {
            axis,
            degrees,
            hollow,
        } => {
            let along = axis.direction.vector();
            let (s, c) = trig::sin_cos_degrees(degrees);
            let across = away_from(axis.through, along, at)?;
            (across * c - along * s, hollow)
        }
        Surface::Sphere { center, hollow, .. } => (long_enough(at - center)?, hollow),
        Surface::Torus {
            axis,
            ring_radius,
            hollow,
            ..
        } => {
            let across = away_from(axis.through, axis.direction.vector(), at)?;
            let ring = axis.through + across * ring_radius;
            (long_enough(at - ring)?, hollow)
        }
        Surface::Turned { .. } | Surface::Free | Surface::Unknown { .. } => return None,
    };
    Some(if is_hollow { -out } else { out }.unit())
}

/// The direction straight away from a line
fn away_from(through: V3, along: V3, at: V3) -> Option<V3> {
    let v = at - through;
    long_enough(v - along * v.dot(along))
}

/// The direction of a vector that is longer than what rounding makes of a zero one
fn long_enough(v: V3) -> Option<V3> {
    (v.len() > SPECK).then(|| v.unit())
}

/// Gives the corners around a point that have no direction yet the mean of their facets, one for each
/// run between two creases
///
/// `fan` has one corner of each triangle around the point, in their order
fn smooth_fan(
    s: &Solid,
    facets: &Table<Triangle, Facet>,
    fan: &[Side],
    normals: &mut Table<Side, Option<V3>>,
) {
    let of = |h: Side| &facets[h.triangle()];
    // a needle parts nothing, as the facets beside it meet along it
    let wide: Vec<Side> = fan
        .iter()
        .copied()
        .filter(|&h| of(h).normal.is_some())
        .collect();
    let flows = |i: usize| {
        let (h, next) = (wide[i], wide[(i + 1) % wide.len()]);
        normals[h].is_none() && normals[next].is_none() && of(h).flows_into(of(next))
    };
    let ends: Vec<bool> = (0..wide.len()).map(|i| !flows(i)).collect();
    // behind a crease, so that no run goes over the end of the list
    let start = ends.iter().position(|&is_end| is_end).map_or(0, |i| i + 1);
    let mut run: Vec<Side> = Vec::new();
    for k in 0..wide.len() {
        let i = (start + k) % wide.len();
        run.push(wide[i]);
        if !ends[i] && k + 1 < wide.len() {
            continue;
        }
        let sum = run.iter().fold(v3(0.0, 0.0, 0.0), |sum, &h| {
            sum + of(h).normal.unwrap_or(v3(0.0, 0.0, 0.0)) * angle_at(s, h)
        });
        let mean = long_enough(sum);
        for h in run.drain(..) {
            normals[h] = normals[h].or(mean).or(of(h).normal);
        }
    }
    // needles look like what lies before them
    let mut last = wide.last().and_then(|&h| normals[h]);
    for &h in fan {
        normals[h] = normals[h].or(last);
        last = normals[h];
    }
}

/// The angle of a triangle at the start of one of its sides
fn angle_at(s: &Solid, h: Side) -> f64 {
    let place = |h: Side| s.points()[s.corners()[h]];
    let at = place(h);
    let (u, v) = (place(h.after()) - at, place(h.before()) - at);
    trig::atan2(u.cross(v).len(), u.dot(v))
}

#[cfg(test)]
mod tests {
    use feruscad_kernel::{
        Affine, BoxPosition, ORIGIN, RingOptions, RoundOptions, block, cone, cylinder, sphere,
        torus,
    };

    use super::*;

    /// Checks every corner against the direction that it has to have
    #[track_caller]
    fn assert_normals(s: &Solid, wanted: impl Fn(V3, V3) -> V3) {
        for (h, &normal) in corner_normals(s).numbered() {
            let facet = s.normal(h.triangle()).unit();
            let at = s.points()[s.corners()[h]];
            let off = (normal - wanted(at, facet)).len();
            assert!(off < 1e-6, "{normal:?} at {at:?} on {facet:?}");
        }
    }

    fn flat(p: V3) -> V3 {
        v3(p.x, p.y, 0.0).unit()
    }

    #[test]
    fn exact_faces_have_their_own_direction_and_rims_stay_sharp() {
        let up = |facet: V3| facet.z.abs() > 0.99;
        let rod = cylinder(5.0, 10.0, RoundOptions::default()).unwrap();
        assert_normals(&rod, |at, facet| if up(facet) { facet } else { flat(at) });

        // the material lies around a hole, so its wall faces the axis
        let plate = block(v3(30.0, 30.0, 4.0), BoxPosition::Center(v3(0.0, 0.0, 5.0))).unwrap();
        let bored = plate.cut(&rod).unwrap();
        assert_normals(&bored, |at, facet| {
            let is_wall = at.x.abs() < 14.0 && !up(facet);
            if is_wall { -flat(at) } else { facet }
        });

        let ball = sphere(8.0, RingOptions::default()).unwrap();
        assert_normals(&ball, |at, _| at.unit());

        let ring = torus(12.0, 3.0, RingOptions::default()).unwrap();
        assert_normals(&ring, |at, _| (at - flat(at) * 12.0).unit());
    }

    #[test]
    fn a_tip_faces_the_way_of_each_facet_beside_it() {
        let tip = cone(5.0, 0.0, 5.0, RoundOptions::default()).unwrap();
        let half = 0.5f64.sqrt();
        for (h, &normal) in corner_normals(&tip).numbered() {
            let facet = tip.normal(h.triangle()).unit();
            if facet.z < -0.99 {
                assert!((normal - facet).len() < 1e-9);
                continue;
            }
            // the side leans by 45 degrees everywhere
            assert!((normal.z - half).abs() < 1e-3, "{normal:?}");
            assert!(normal.dot(facet) > 0.99, "{normal:?} on {facet:?}");
        }
    }

    #[test]
    fn faces_without_a_surface_are_smooth_up_to_their_creases() {
        // a stretch leaves nothing exact of a cylinder but its two ends
        let rod = cylinder(5.0, 10.0, RoundOptions::default()).unwrap();
        let oval = rod.moved(Affine::scale(2.0, 1.0, 1.0, ORIGIN)).unwrap();
        for (h, &normal) in corner_normals(&oval).numbered() {
            let facet = oval.normal(h.triangle()).unit();
            let at = oval.points()[oval.corners()[h]];
            if facet.z.abs() > 0.99 {
                assert!((normal - facet).len() < 1e-9, "{normal:?} on {facet:?}");
            } else {
                let exact = v3(at.x / 4.0, at.y, 0.0).unit();
                assert!(normal.dot(exact) > 0.999, "{normal:?}, not {exact:?}");
            }
        }

        // the same shapes from a file know their surfaces no more
        let read = |s: &Solid| s.to_mesh().to_solid().unwrap();
        let smooth = read(&rod);
        for (h, &normal) in corner_normals(&smooth).numbered() {
            let facet = smooth.normal(h.triangle()).unit();
            let at = smooth.points()[smooth.corners()[h]];
            let is_end = facet.z.abs() > 0.99;
            let exact = if is_end { facet } else { flat(at) };
            assert!(normal.dot(exact) > 0.999, "{normal:?}, not {exact:?}");
        }
        let cube = block(v3(4.0, 4.0, 4.0), BoxPosition::Center(ORIGIN)).unwrap();
        assert_normals(&read(&cube), |_, facet| facet);
    }
}
