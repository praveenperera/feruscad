//! Compare a solid with the one that the steps or the file give in its place

use crate::brep::{near, same_surface};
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
        Ok(pairs(self.regions(), saved.regions(), is_same_region)?
            && pairs(
                self.borders().collect(),
                saved.borders().collect(),
                |own: &&Edge, other: &&Edge| self.is_same_edge(own, saved, other),
            )?)
    }

    /// How far an edge can lie off its true course, in mm. One between two flat faces is as exact as
    /// its corners
    fn reach(&self, edge: &Edge) -> f64 {
        let sides = edge.face_ids().map(|id| self.chords[id.row()]);
        let ends = edge.end_ids().map(|ids| ids.map(|id| self.tips[id.row()]));
        let all = sides.into_iter().chain(ends.into_iter().flatten());
        all.fold(0.0, f64::max)
    }

    fn is_same_edge(&self, own: &Edge, saved: &Self, other: &Edge) -> bool {
        let [a, b] = own.face_ids().map(|id| &self.topology.faces()[id]);
        let [c, d] = other.face_ids().map(|id| &saved.topology.faces()[id]);
        let is_between = same_surface(a, c) && same_surface(b, d);
        if !is_between && !(same_surface(a, d) && same_surface(b, c)) {
            return false;
        }
        // the kernel tells lines from circles by the facets, and one facet of an arc is a line. So the
        // course of the edge counts and not its kind
        let reach = self.reach(own) + saved.reach(other) + EXACT;
        if strays(own, other) > reach || strays(other, own) > reach {
            return false;
        }
        let (Some(from), Some(to)) = (own.end_ids(), other.end_ids()) else {
            return own.end_ids().is_none() && other.end_ids().is_none();
        };
        let ends = from.map(|id| (self.topology.vertices()[id].at(), self.tips[id.row()]));
        let [first, last] = to.map(|id| (saved.topology.vertices()[id].at(), saved.tips[id.row()]));
        let meet = |(own, slack): (V3, f64), (other, more): (V3, f64)| {
            near(own, other) || own.distance_to(other) <= slack + more
        };
        meet(ends[0], first) && meet(ends[1], last) || meet(ends[0], last) && meet(ends[1], first)
    }

    /// Checks that no place of this solid lies off the other one by more than the facets there
    /// explain
    fn check_places(&self, other: &Self) -> Result<()> {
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
                    let off = nearby.nearest(at).distance_to(at);
                    ensure!(
                        off <= allowed,
                        "a face changed by {off:.6} mm at {at:?}, where {allowed:.6} is allowed"
                    );
                }
            }
        }
        Ok(())
    }
}

/// How far the first edge goes away from the second one, in mm
fn strays(own: &Edge, other: &Edge) -> f64 {
    let path = other.points();
    let last = if other.is_closed() {
        path.first()
    } else {
        None
    };
    let sides = path.iter().zip(path.iter().skip(1).chain(last));
    let off = |at: &V3| {
        let all = sides.clone().map(|(&from, &to)| {
            let way = to - from;
            let along = (*at - from).dot(way) / way.dot(way);
            at.distance_to(from + way * along.clamp(0.0, 1.0))
        });
        all.fold(f64::INFINITY, f64::min)
    };
    own.points().iter().map(off).fold(0.0, f64::max)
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
fn pairs<T>(own: Vec<T>, mut left: Vec<T>, equal: impl Fn(&T, &T) -> bool) -> Result<bool> {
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
    check_same(&source, &saved)
}

fn check_same(source: &Skin<'_>, saved: &Skin<'_>) -> Result<()> {
    ensure!(
        source.matches(saved)?,
        "face or edge mismatch ({} vs {} faces, {} vs {} edges)",
        source.topology.faces().len(),
        saved.topology.faces().len(),
        source.topology.edges().len(),
        saved.topology.edges().len()
    );
    source.check_places(saved)?;
    saved.check_places(source)
}

pub(in super::super) fn likeness(source: &Solid, built: &Solid) -> Result<Likeness> {
    let [own, other] = [Skin::of(source)?, Skin::of(built)?];
    let Err(unlike) = check_same(&own, &other) else {
        return Ok(Likeness::Same);
    };
    let within = own.widest() + other.widest();
    let is_near = within > 0.0
        && source.euler() == built.euler()
        && own.check_places(&other).is_ok()
        && other.check_places(&own).is_ok();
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
