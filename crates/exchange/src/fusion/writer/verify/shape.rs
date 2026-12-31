//! Compare a solid with the one that the steps or the file give in its place

mod crossing;

use crate::brep::near;
use feruscad_kernel::{SurfaceSpline, VertexId};

/// Whether two faces lie on the same surface. A file has no weights, so what had some there runs through
/// the same places with other control points
fn same_surface(a: &Face, b: &Face) -> bool {
    /// How far a place may be from the other one, in mm
    const APART: f64 = super::SPECK;
    const STEPS: u32 = 16;
    if crate::brep::same_surface(a, b) {
        return true;
    }
    let (Some((own, out)), Some((other, too))) = (a.spline(), b.spline()) else {
        return false;
    };
    let share = |step: u32| f64::from(step) / f64::from(STEPS);
    own.is_rational() != other.is_rational()
        && out == too
        && (0..=STEPS).all(|u| {
            (0..=STEPS).all(|v| {
                let at = [share(u), share(v)];
                place(own, at).distance_to(place(other, at)) < APART
            })
        })
}

/// The place of a surface at shares of its two directions
fn place(on: &SurfaceSpline, [u, v]: [f64; 2]) -> V3 {
    let wide = on.v_knots().len() - on.v_degree() - 1;
    let rows = on.control_rows().into_iter().zip(on.weights().chunks(wide));
    let row = rows.map(|(points, weights)| {
        let own = points.iter().zip(weights);
        mixed(
            on.v_knots(),
            on.v_degree(),
            v,
            own.map(|(&at, &weight)| (at * weight, weight)),
        )
    });
    let (sum, weight) = mixed(on.u_knots(), on.u_degree(), u, row);
    sum * (1.0 / weight)
}

/// The point of a spline with these controls, by the way of de Boor
fn mixed(
    knots: &[f64],
    degree: usize,
    at: f64,
    controls: impl Iterator<Item = (V3, f64)>,
) -> (V3, f64) {
    let last = knots.len() - degree - 2;
    let span = knots.partition_point(|&knot| knot <= at);
    let span = span.saturating_sub(1).clamp(degree, last);
    let mut left: Vec<_> = controls.skip(span - degree).take(degree + 1).collect();
    for level in 1..=degree {
        for i in (level..=degree).rev() {
            let (low, high) = (knots[span - degree + i], knots[span + 1 + i - level]);
            let share = (at - low) / (high - low);
            let [from, to] = [left[i - 1], left[i]];
            left[i] = (
                from.0 * (1.0 - share) + to.0 * share,
                from.1.mul_add(1.0 - share, to.1 * share),
            );
        }
    }
    left[degree]
}

use eyre::{Result, ensure};
use feruscad_kernel::{Edge, Face, Id, ShapeErrorKind, Solid, Surface, Topology, V3};

/// The distance between facets and their curved face where the kernel does not state it.
/// It keeps its own chord private, so a test compares this one with it
const STANDARD_CHORD: f64 = 0.01;

/// How far apart, in mm, two places may be that no facet explains
const EXACT: f64 = 1e-6;

/// How a body that the steps make is like the one of the source
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Likeness {
    /// Each face and edge is the same
    Same,
    /// Only the facets of curved faces lie elsewhere, which can leave or close a sliver where such
    /// a face touches another one
    Facets,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FaceCheck {
    Direct,
    MatchedBorders,
}

/// Several faces of the source that a file may give as fewer ones
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Merge {
    /// Neighbors on one and the same free-form surface, which become one face of it
    SplineSeam,
}

impl Merge {
    /// What may bring faces of one surface that touch each other from one count to another one
    fn permitted(face: &Face, [source, saved]: [usize; 2]) -> Option<Self> {
        (face.spline().is_some() && source > 1 && saved == 1).then_some(Self::SplineSeam)
    }
}

/// Faces of one surface that touch each other
struct Region<'a> {
    face: &'a Face,
    count: usize,
}

/// A solid with what the facets of each face can hide
struct Skin<'a> {
    solid: &'a Solid,
    topology: Topology<'a>,
    /// How far each face can lie off its own facets, in mm
    chords: Vec<f64>,
    /// How far each face can lie off its facets or those of its neighbors, in mm
    slack: Vec<f64>,
    /// How far each corner can lie off its true place, in mm
    tips: Vec<f64>,
    /// The number of the region of each face
    region: Vec<usize>,
}

impl<'a> Skin<'a> {
    fn of(solid: &'a Solid) -> Result<Self> {
        let topology = solid.topology()?;
        let faces = topology.faces().iter();
        let chords: Vec<_> = faces.map(|face| chord(solid, face)).collect();
        let mut slack = chords.clone();
        let mut tips = vec![0.0_f64; topology.vertices().len()];
        let mut region: Vec<_> = (0..chords.len()).collect();
        for edge in topology.edges().iter() {
            let sides = edge.face_ids();
            let [left, right] = sides.map(|id| id.row());
            let widest = chords[left].max(chords[right]);
            for side in [left, right] {
                slack[side] = slack[side].max(widest);
            }
            for tip in edge.end_ids().into_iter().flatten() {
                tips[tip.row()] = tips[tip.row()].max(widest);
            }
            let [one, other] = sides.map(|id| &topology.faces()[id]);
            if one.spline().is_some() && same_surface(one, other) {
                let [kept, gone] = [region[left], region[right]];
                for own in region.iter_mut().filter(|own| **own == gone) {
                    *own = kept;
                }
            }
        }
        Ok(Self {
            solid,
            topology,
            chords,
            slack,
            tips,
            region,
        })
    }

    fn widest(&self) -> f64 {
        self.slack.iter().copied().fold(0.0, f64::max)
    }

    fn regions(&self) -> Vec<Region<'_>> {
        let faces = self.topology.faces().iter().enumerate();
        let first = faces.filter(|(row, _)| self.region[*row] == *row);
        let regions = first.map(|(row, face)| Region {
            face,
            count: self.region.iter().filter(|own| **own == row).count(),
        });
        regions.collect()
    }

    /// The edges between different regions
    fn borders(&self) -> impl Iterator<Item = &Edge> {
        self.topology.edges().iter().filter(|edge| {
            let [left, right] = edge.face_ids().map(|id| self.region[id.row()]);
            left != right || edge.face_ids()[0] == edge.face_ids()[1]
        })
    }

    /// Whether both solids have the same faces with the same edges between them
    fn matches(&self, saved: &Self) -> Result<bool> {
        let is_same_region = |own: &Region<'_>, other: &Region<'_>| {
            same_surface(own.face, other.face)
                && (own.count == other.count
                    || Merge::permitted(own.face, [own.count, other.count]).is_some())
        };
        if !pairs(self.regions(), saved.regions(), is_same_region)? {
            return Ok(false);
        }
        let own: Vec<_> = self.borders().collect();
        let other: Vec<_> = saved.borders().collect();
        if own.len() == other.len() {
            return pairs(own, other, |a, b| self.is_same_edge(a, saved, b));
        }
        // STEP can replace several successive cuts through the same spline
        // by one curve. Keep both end vertices, both faces and the full path.
        if own.len() < other.len() || self.solid.euler() != saved.solid.euler() {
            return Ok(false);
        }
        let chains = self.chains(own);
        let gap = (self.solid.volume() - saved.solid.volume()).abs();
        let allowance = |skin: &Self| {
            skin.topology
                .faces()
                .iter()
                .zip(&skin.chords)
                .map(|(face, chord)| face.area() * chord)
                .sum::<f64>()
        };
        Ok(gap <= allowance(self) + allowance(saved)
            && pairs(chains, other, |chain, edge| {
                self.same_chain(chain, saved, edge)
            })?)
    }

    /// Join only through degree-two vertices on a plane/spline intersection.
    fn chains<'b>(&self, mut edges: Vec<&'b Edge>) -> Vec<Chain<'b>> {
        let mut degree = vec![0; self.tips.len()];
        for edge in self.topology.edges().iter() {
            for vertex in edge.end_ids().into_iter().flatten() {
                degree[vertex.row()] += 1;
            }
        }
        let mut chains = Vec::new();
        while let Some(edge) = edges.pop() {
            let mut chain = Chain {
                parts: vec![edge],
                ends: edge.end_ids(),
            };
            let [a, b] = edge.face_ids().map(|id| &self.topology.faces()[id]);
            let cut = |a: &Face, b: &Face| {
                a.spline().is_some() && matches!(b.surface(), Surface::Flat { .. })
            };
            if (cut(a, b) || cut(b, a))
                && let Some(ends) = &mut chain.ends
            {
                for end in ends {
                    while degree[end.row()] == 2 {
                        let Some((index, next)) =
                            edges.iter().enumerate().find_map(|(i, other)| {
                                if other.face_ids() != edge.face_ids() {
                                    return None;
                                }
                                let [x, y] = other.end_ids()?;
                                if x == *end {
                                    Some((i, y))
                                } else if y == *end {
                                    Some((i, x))
                                } else {
                                    None
                                }
                            })
                        else {
                            break;
                        };
                        chain.parts.push(edges.swap_remove(index));
                        *end = next;
                    }
                }
            }
            chains.push(chain);
        }
        chains
    }

    fn same_chain(&self, chain: &Chain<'_>, saved: &Self, other: &Edge) -> bool {
        let [first, ..] = chain.parts.as_slice() else {
            return false;
        };
        if chain.parts.len() == 1 {
            return self.is_same_edge(first, saved, other);
        }
        if !self.same_sides(first, saved, other) || !self.meet(chain.ends, saved, other.end_ids()) {
            return false;
        }
        let reach = |part: &Edge| self.reach(part) + saved.reach(other) + EXACT;
        chain
            .parts
            .iter()
            .all(|part| strays(part, other) <= reach(part))
            && other.points().iter().all(|at| {
                chain
                    .parts
                    .iter()
                    .any(|part| distance(at, part) <= reach(part))
            })
    }

    /// How far an edge can lie off its true course, in mm. One between two flat faces is as exact as
    /// its corners
    fn reach(&self, edge: &Edge) -> f64 {
        let sides = edge.face_ids().map(|id| self.chords[id.row()]);
        let ends = edge.end_ids().map(|ids| ids.map(|id| self.tips[id.row()]));
        let all = sides.into_iter().chain(ends.into_iter().flatten());
        all.fold(0.0, f64::max)
    }

    fn same_sides(&self, own: &Edge, saved: &Self, other: &Edge) -> bool {
        let [a, b] = own.face_ids().map(|id| &self.topology.faces()[id]);
        let [c, d] = other.face_ids().map(|id| &saved.topology.faces()[id]);
        let is_between = same_surface(a, c) && same_surface(b, d);
        is_between || same_surface(a, d) && same_surface(b, c)
    }

    fn is_same_edge(&self, own: &Edge, saved: &Self, other: &Edge) -> bool {
        if !self.same_sides(own, saved, other) {
            return false;
        }
        // the kernel tells lines from circles by the facets, and one facet of an arc is a line. So the
        // course of the edge counts and not its kind
        let reach = self.reach(own) + saved.reach(other) + EXACT;
        if strays(own, other) > reach || strays(other, own) > reach {
            return self.same_crossing(own, saved, other, None);
        }
        self.meet(own.end_ids(), saved, other.end_ids())
    }

    fn meet(&self, from: Option<[VertexId; 2]>, saved: &Self, to: Option<[VertexId; 2]>) -> bool {
        let (Some(from), Some(to)) = (from, to) else {
            return from.is_none() && to.is_none();
        };
        self.meet_in_order(from, saved, to) || self.meet_in_order(from, saved, [to[1], to[0]])
    }

    fn meet_in_order(&self, from: [VertexId; 2], saved: &Self, to: [VertexId; 2]) -> bool {
        from.into_iter().zip(to).all(|(i, j)| {
            let own = self.topology.vertices()[i].at();
            let other = saved.topology.vertices()[j].at();
            near(own, other) || own.distance_to(other) <= self.tips[i.row()] + saved.tips[j.row()]
        })
    }

    /// Checks that no place of this solid lies off the other one by more than the facets there
    /// explain
    fn check_places(&self, other: &Self, comparison: FaceCheck) -> Result<()> {
        let nearby = other.solid.nearby();
        for (face, slack) in self.topology.faces().iter().zip(&self.slack) {
            feruscad_kernel::check_budget()?;
            let faces = other.topology.faces().iter().zip(&other.slack);
            let same = faces.filter(|(own, _)| same_surface(face, own));
            let there = same.map(|(_, slack)| *slack).reduce(f64::max);
            let allowed = slack + there.unwrap_or_else(|| other.widest()) + EXACT;
            for &triangle in face.triangles() {
                let [a, b, c] = self.solid.triangle(triangle);
                let middles = [(a, b), (b, c), (c, a)].map(|(p, q)| (p + q) * 0.5);
                let center = (a + b + c) * (1.0 / 3.0);
                for at in [a, b, c, center].into_iter().chain(middles) {
                    let nearest = nearby.nearest(at);
                    let off = nearest.distance_to(at);
                    ensure!(
                        off <= allowed
                            || (comparison == FaceCheck::MatchedBorders
                                && self.on_crossing(face, at, other, nearest)),
                        "a face changed by {off:.6} mm at {at:?}, where {allowed:.6} is allowed"
                    );
                }
            }
        }
        Ok(())
    }
}

struct Chain<'a> {
    parts: Vec<&'a Edge>,
    ends: Option<[VertexId; 2]>,
}

/// How far the first edge goes away from the second one, in mm
fn strays(own: &Edge, other: &Edge) -> f64 {
    own.points()
        .iter()
        .map(|at| distance(at, other))
        .fold(0., f64::max)
}

fn distance(at: &V3, other: &Edge) -> f64 {
    let path = other.points();
    let last = if other.is_closed() {
        path.first()
    } else {
        None
    };
    let sides = path.iter().zip(path.iter().skip(1).chain(last));
    let all = sides.map(|(&from, &to)| {
        let way = to - from;
        let along = (*at - from).dot(way) / way.dot(way);
        at.distance_to(from + way * along.clamp(0.0, 1.0))
    });
    all.fold(f64::INFINITY, f64::min)
}

fn chord(solid: &Solid, face: &Face) -> f64 {
    match face.surface() {
        Surface::Flat { .. } => 0.0,
        _ => {
            let chord = solid.chord_bound(face.number());
            chord.unwrap_or(2. * STANDARD_CHORD) + solid.grid_error(face.number())
        }
    }
}

/// Whether each item of a list has one of its own in the other list
fn pairs<T, U>(own: Vec<T>, mut left: Vec<U>, equal: impl Fn(&T, &U) -> bool) -> Result<bool> {
    if own.len() != left.len() {
        return Ok(false);
    }
    for item in &own {
        feruscad_kernel::check_budget()?;
        let Some(at) = left.iter().position(|other| equal(item, other)) else {
            return Ok(false);
        };
        left.swap_remove(at);
    }
    Ok(true)
}

/// Checks that a file holds exactly a solid of the source
pub(super) fn same(source: &Solid, saved: &Solid) -> Result<()> {
    let [source, saved] = [Skin::of(source)?, Skin::of(saved)?];
    check_borders(&source, &saved)?;
    check_faces(&source, &saved, FaceCheck::Direct)
}

fn check_borders(source: &Skin<'_>, saved: &Skin<'_>) -> Result<()> {
    ensure!(
        source.matches(saved)?,
        "face or edge mismatch ({} vs {} faces, {} vs {} edges)",
        source.topology.faces().len(),
        saved.topology.faces().len(),
        source.topology.edges().len(),
        saved.topology.edges().len()
    );
    Ok(())
}

fn check_faces(source: &Skin<'_>, saved: &Skin<'_>, comparison: FaceCheck) -> Result<()> {
    source.check_places(saved, comparison)?;
    saved.check_places(source, comparison)
}

pub(in super::super) fn likeness(source: &Solid, built: &Solid) -> Result<Likeness> {
    let [own, other] = [Skin::of(source)?, Skin::of(built)?];
    let (unlike, comparison) = match check_borders(&own, &other) {
        Err(why) => (why, FaceCheck::Direct),
        Ok(()) => match check_faces(&own, &other, FaceCheck::Direct) {
            Ok(()) => return Ok(Likeness::Same),
            Err(why) => (why, FaceCheck::MatchedBorders),
        },
    };
    let within = own.widest() + other.widest();
    let is_near = within > 0.0
        && source.euler() == built.euler()
        && check_faces(&own, &other, comparison).is_ok();
    if !is_near {
        return Err(unlike);
    }
    match is_film_apart(source, built, within) {
        Ok(true) => Ok(Likeness::Facets),
        Ok(false) => Err(unlike),
        Err(why) => Err(unlike.wrap_err(format!("no film to compare: {why:#}"))),
    }
}

/// Whether what only one of two bodies has is nowhere thicker than twice some mm
fn is_film_apart(source: &Solid, built: &Solid, within: f64) -> Result<bool> {
    for (own, other) in [(source, built), (built, source)] {
        let film = match own.cut(other) {
            Ok(film) => film,
            Err(error) if error.kind == ShapeErrorKind::Nothing => continue,
            Err(error) => return Err(error.into()),
        };
        let (probe, nearby) = (film.probe(), film.nearby());
        // a ball of this radius that touches the middle of a facet from inside
        let is_thick = film.places().any(|[a, b, c]| {
            let across = (b - a).cross(c - a);
            if across.len() == 0.0 {
                return false;
            }
            let middle = (a + b + c) * (1.0 / 3.0);
            let ball = middle - across * (1.01 * within / across.len());
            nearby.nearest(ball).distance_to(ball) > within && probe.contains(ball)
        });
        if is_thick {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether no place of either surface is farther than some mm from the other one
pub(in super::super) fn close(source: &Solid, built: &Solid, within: f64) -> Result<()> {
    ensure!(
        source.euler() == built.euler(),
        "the bodies have {} and {} tunnels",
        1 - source.euler() / 2,
        1 - built.euler() / 2
    );
    for (own, other) in [(source, built), (built, source)] {
        let nearby = other.nearby();
        let middles = own.places().map(|[a, b, c]| (a + b + c) * (1.0 / 3.0));
        for at in own.points().iter().copied().chain(middles) {
            let off = nearby.nearest(at).distance_to(at);
            ensure!(off <= within, "the bodies are {off:.4} mm apart at {at:?}");
        }
    }
    let gap = (source.volume() - built.volume()).abs() / source.area();
    ensure!(
        gap <= within,
        "the volumes differ by {gap:.4} mm all around"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Likeness, Merge, STANDARD_CHORD, is_film_apart, likeness, same};
    use feruscad_kernel::{
        Affine, BoxPosition, EdgeKind, RoundOptions, Solid, Tolerance, block, cylinder, v3,
    };

    fn post(radius: f64, height: f64) -> Solid {
        cylinder(radius, height, RoundOptions::default()).unwrap()
    }

    #[test]
    fn fallback_chord_tracks_the_kernel() {
        assert_eq!(
            Tolerance::new(STANDARD_CHORD, 8.).unwrap(),
            Tolerance::STANDARD
        );
    }

    #[test]
    fn a_narrow_deep_bore_cannot_vanish() {
        let post = post(10., 20.);
        assert_eq!(likeness(&post, &post).unwrap(), Likeness::Same);
        let pin = self::post(0.015, 18.);
        let pin = pin.moved(Affine::shift(v3(3., 2., 5.))).unwrap();
        let bored = post.cut(&pin).unwrap();
        assert_eq!(bored.euler(), post.euler());
        // what is missing is nowhere thick, so only its depth tells
        assert!(is_film_apart(&bored, &post, 0.02).unwrap());
        for (source, built) in [(&bored, &post), (&post, &bored)] {
            let why = likeness(source, built).unwrap_err();
            assert!(why.to_string().contains("face or edge mismatch"), "{why}");
        }
    }

    /// A wide disk hides 0.1 mm of a small pin when the volume of the whole part may change by the
    /// facets of all its curved faces
    #[test]
    fn a_large_curved_face_does_not_excuse_a_small_one() {
        let disk = post(400., 60.);
        let with = |height: f64| {
            let pin = post(1., 60. + height);
            disk.union(&pin).unwrap()
        };
        let (short, tall) = (with(5.), with(5.1));
        let excused = disk.area() * 2. * STANDARD_CHORD;
        assert!((tall.volume() - short.volume()).abs() < excused);
        assert!(same(&short, &short).is_ok());
        assert!(same(&short, &tall).is_err());
        assert!(likeness(&short, &tall).is_err());
    }

    /// One facet of a short arc looks like a line
    #[test]
    fn an_arc_is_the_same_with_other_facets() {
        let bar = |degrees: f64, wide: f64| {
            let place = BoxPosition::Corner(v3(0., 0., 0.));
            let bar = block(v3(30., wide, 10.), place).unwrap();
            let bar = bar.moved(Affine::turn_z(degrees)).unwrap();
            let bar = post(10., 10.).intersect(&bar).unwrap();
            bar.moved(Affine::turn_z(-degrees)).unwrap()
        };
        let lines = |own: &Solid| {
            let topology = own.topology().unwrap();
            let edges = topology.edges().iter();
            let lines = edges.filter(|own| matches!(own.kind(), EdgeKind::Straight { .. }));
            lines.count()
        };
        let all = [0., 1., 2., 3., 4.].map(|degrees| bar(degrees, 0.3));
        let counts: BTreeSet<_> = all.iter().map(lines).collect();
        assert_eq!(counts, BTreeSet::from([10, 12]));
        for own in &all {
            same(&all[0], own).unwrap();
        }
        assert!(same(&all[0], &bar(0., 0.4)).is_err());
    }

    #[test]
    fn two_arcs_with_missing_sections_cannot_replace_a_closed_border() {
        use super::{Chain, Skin};
        let cylinder = post(5., 10.);
        let slab = block(v3(6., 12., 12.), BoxPosition::Center(v3(0., 0., 5.))).unwrap();
        let clipped = cylinder.intersect(&slab).unwrap();
        let full = Skin::of(&cylinder).unwrap();
        let cut = Skin::of(&clipped).unwrap();
        let rim = full
            .borders()
            .find(|edge| edge.end_ids().is_none())
            .unwrap();
        // Both arcs follow the original rim on the same surfaces. Even if
        // presented as a closed chain they leave gaps on either side.
        let parts: Vec<_> = cut
            .borders()
            .filter(|edge| cut.same_sides(edge, &full, rim))
            .collect();
        assert_eq!(parts.len(), 2);
        assert!(
            parts
                .iter()
                .all(|edge| super::strays(edge, rim) < super::EXACT)
        );
        let broken = Chain { parts, ends: None };
        assert!(!cut.same_chain(&broken, &full, rim));
        assert!(same(&clipped, &cylinder).is_err());
    }

    #[test]
    fn faces_of_analytic_surfaces_never_merge() {
        let block = block(v3(10., 10., 10.), BoxPosition::Center(v3(0., 0., 5.))).unwrap();
        let post = post(4., 10.);
        for solid in [&block, &post] {
            for face in solid.topology().unwrap().faces().iter() {
                for counts in [[2, 1], [1, 2], [3, 2]] {
                    assert_eq!(Merge::permitted(face, counts), None);
                }
            }
        }
    }
}
