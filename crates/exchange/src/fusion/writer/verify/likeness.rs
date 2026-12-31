//! Compare two solids face by face, edge by edge and place by place
//!
//! Both are drawn with facets of their own. So a corner on a curved face can lie elsewhere in each
//! of them, by no more than the facets around it allow. Nothing else may differ, but for the faces
//! of teeth and threads, which the file draws in a way of its own

use super::super::structure::measure::SPECK;
use crate::{brep::same_surface, exact};
use eyre::{Result, bail, ensure};
use feruscad_kernel::{Edge, Face, Id, Nearby, Solid, Surface, Topology, V3, Vertex};

/// How far facets are from their surface where the kernel makes no promise, as for a file, in mm.
/// The kernel keeps the chord of its standard private, so a test compares this one with it
const UNKNOWN_CHORD: f64 = 2.0 * STANDARD_CHORD;
const STANDARD_CHORD: f64 = 0.01;

/// How far a tooth or a thread of the file may be from the one of the engine, in mm. Both are drawn
/// with facets, which are up to 0.01 mm away from the surface
pub(in super::super) const REDRAWN: f64 = 0.03;

/// The kind of the surface below a face
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Support {
    Flat,
    Cylinder,
    Cone,
    Sphere,
    Torus,
    Spline,
    Other,
}

impl Support {
    fn of(face: &Face) -> Self {
        if face.spline().is_some() {
            return Self::Spline;
        }
        match face.surface() {
            Surface::Flat { .. } => Self::Flat,
            Surface::Cylinder { .. } => Self::Cylinder,
            Surface::Cone { .. } => Self::Cone,
            Surface::Sphere { .. } => Self::Sphere,
            Surface::Torus { .. } => Self::Torus,
            _ => Self::Other,
        }
    }
}

/// Faces of the source that the file may draw as others, as many or as few as that takes
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Merge {
    /// The strips of the flank of a tooth, as arcs through its places
    ToothFlank,
    /// The round foot or tip of a tooth, as an arc through its places
    ToothRound,
    /// A foot of a tooth that is as good as straight, as a line
    ToothFoot,
    /// The strips of the flank of a thread, as those of a sweep
    ThreadFlank,
    /// The crest or the root of a thread, as arcs of its section
    ThreadRim,
    /// The slope at the end of a thread
    ThreadEnd,
    /// The last strip of the flank of a thread, as the slope at the end that it runs out into
    ThreadRunout,
}

impl Merge {
    /// What the teeth of a gear need
    pub(in super::super) const TEETH: &[Self] =
        &[Self::ToothFlank, Self::ToothRound, Self::ToothFoot];

    /// What a thread needs
    pub(in super::super) const THREAD: &[Self] = &[
        Self::ThreadFlank,
        Self::ThreadRim,
        Self::ThreadEnd,
        Self::ThreadRunout,
    ];

    /// The surface in the source, and the one in the file
    fn supports(self) -> [Support; 2] {
        match self {
            Self::ToothFlank => [Support::Spline, Support::Cylinder],
            Self::ToothRound | Self::ThreadRim => [Support::Cylinder; 2],
            Self::ToothFoot => [Support::Cylinder, Support::Flat],
            Self::ThreadFlank => [Support::Spline; 2],
            Self::ThreadEnd => [Support::Cone; 2],
            Self::ThreadRunout => [Support::Spline, Support::Cone],
        }
    }
}

/// One of two solids with what each of its faces and corners is allowed
struct Side<'a> {
    topology: Topology<'a>,
    nearby: Nearby<'a>,
    /// The number of the surface of each face, which both solids share
    classes: Vec<usize>,
    /// How far the facets of each face may be from its surface, in mm
    chords: Vec<f64>,
    /// How far a place on each face may be from the other solid, in mm. A flat face ends at the
    /// facets of those beside it
    reach: Vec<f64>,
}

impl<'a> Side<'a> {
    fn of(solid: &'a Solid) -> Result<Self> {
        let topology = solid.topology()?;
        let chord = |face: &Face| match Support::of(face) {
            Support::Flat => 0.0,
            _ => solid.chord_bound(face.number()).unwrap_or(UNKNOWN_CHORD),
        };
        let chords: Vec<f64> = topology.faces().iter().map(chord).collect();
        let mut reach = Vec::new();
        for (face, own) in topology.faces().iter().zip(&chords) {
            let beside = topology.neighbors_of(face)?;
            let beside = beside.as_slice().iter().map(|face| chords[face.id().row()]);
            reach.push(match Support::of(face) {
                Support::Flat => beside.fold(0.0, f64::max),
                _ => *own,
            });
        }
        Ok(Self {
            nearby: solid.nearby(),
            topology,
            classes: Vec::new(),
            chords,
            reach,
        })
    }

    fn faces(&self) -> impl Iterator<Item = &Face> {
        self.topology.faces().iter()
    }

    fn solid(&self) -> &'a Solid {
        self.topology.solid()
    }

    fn count(&self, class: usize) -> usize {
        self.classes.iter().filter(|own| **own == class).count()
    }

    /// The most of some amounts of the faces on a surface
    fn most_on(&self, class: usize, amounts: &[f64]) -> f64 {
        let own = self.classes.iter().zip(amounts);
        let own = own
            .filter(|(of, _)| **of == class)
            .map(|(_, amount)| *amount);
        own.fold(0.0, f64::max)
    }

    /// Whether a place lies on all surfaces that meet in a corner, as far as the facets of both
    /// solids tell. The faces may end before the place, so only the way off a surface counts
    fn is_corner(&self, corner: &Vertex, at: V3, other: &Self) -> Result<bool> {
        for face in self.topology.faces_at(corner)?.as_slice() {
            let row = face.id().row();
            let within = self.chords[row] + other.most_on(self.classes[row], &other.chords);
            let off = at - self.topology.nearest_on(face, at)?;
            let way = self.topology.outward_at(face, at)?;
            if off.dot(way.vector()).abs() > within + SPECK {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The surfaces on both sides of an edge
    fn beside(&self, edge: &Edge) -> [usize; 2] {
        let mut sides = edge.face_ids().map(|face| self.classes[face.row()]);
        sides.sort_unstable();
        sides
    }

    /// The places in the middle and at the corners of the facets of a face
    fn places(&self, face: &Face) -> impl Iterator<Item = (V3, f64)> {
        let solid = self.solid();
        face.triangles().iter().flat_map(move |&facet| {
            let [a, b, c] = solid.triangle(facet);
            let area = (b - a).cross(c - a).len() / 2.0;
            let middle = (a + b + c) * (1.0 / 3.0);
            [(middle, area), (a, 0.0), (b, 0.0), (c, 0.0)]
        })
    }
}

/// Reads both solids, and gives the same number to all faces on one surface
fn sides<'a>(source: &'a Solid, built: &'a Solid) -> Result<[Side<'a>; 2]> {
    ensure!(
        source.euler() == built.euler(),
        "the bodies have {} and {} tunnels",
        1 - source.euler() / 2,
        1 - built.euler() / 2
    );
    let mut sides = [Side::of(source)?, Side::of(built)?];
    let mut classes = [Vec::new(), Vec::new()];
    let mut known: Vec<&Face> = Vec::new();
    for (side, classes) in sides.iter().zip(&mut classes) {
        for face in side.faces() {
            feruscad_kernel::check_budget()?;
            let found = known.iter().position(|own| same_surface(own, face));
            classes.push(found.unwrap_or_else(|| {
                known.push(face);
                known.len() - 1
            }));
        }
    }
    for (side, classes) in sides.iter_mut().zip(classes) {
        side.classes = classes;
    }
    Ok(sides)
}

/// Checks that two solids have the same faces, edges and corners, and that no place of either
/// surface is farther from the other one than the facets there allow
pub(in super::super) fn likeness(source: &Solid, built: &Solid) -> Result<()> {
    let [a, b] = sides(source, built)?;
    for class in a.classes.iter().chain(&b.classes) {
        let counts = [a.count(*class), b.count(*class)];
        if counts[0] != counts[1] {
            let all = a.faces().zip(&a.classes).chain(b.faces().zip(&b.classes));
            let of = all.into_iter().find(|(_, own)| *own == class);
            bail!(
                "{} and {} faces lie on {:?}",
                counts[0],
                counts[1],
                of.map(|(face, _)| face.surface())
            );
        }
    }
    if !exact::matches(&a.topology, &b.topology)? {
        same_edges(&a, &b)?;
    }
    for (own, other) in [(&a, &b), (&b, &a)] {
        for (face, class) in own.faces().zip(&own.classes) {
            let within = own.reach[face.id().row()] + other.most_on(*class, &other.reach) + SPECK;
            stays_near(own, face, other, within)?;
        }
    }
    Ok(())
}

/// Pairs each edge with one between the same surfaces whose ends are as near as facets allow
fn same_edges(a: &Side<'_>, b: &Side<'_>) -> Result<()> {
    let [edges, others] = [a, b].map(|side| side.topology.edges());
    ensure!(
        edges.len() == others.len() && a.topology.vertices().len() == b.topology.vertices().len(),
        "{} edges became {}",
        edges.len(),
        others.len()
    );
    let mut left: Vec<&Edge> = others.iter().collect();
    for edge in edges.iter() {
        feruscad_kernel::check_budget()?;
        let sides = a.beside(edge);
        let mut best: Option<(usize, f64)> = None;
        for (place, other) in left.iter().enumerate() {
            if edge.is_closed() != other.is_closed()
                || sides != b.beside(other)
                || !goes_the_same_way(edge, other)?
            {
                continue;
            }
            let Some(off) = ends_off((a, edge), (b, other))? else {
                continue;
            };
            if best.is_none_or(|(_, least)| off < least) {
                best = Some((place, off));
            }
        }
        let Some((place, _)) = best else {
            bail!(
                "the edge from {:?} to {:?} is not there",
                edge.start(),
                edge.end()
            );
        };
        left.swap_remove(place);
    }
    Ok(())
}

/// Whether the middle of one of two edges is near the other one. Two surfaces can meet in several
/// curves between the same ends, such as both parts of a circle, which are far apart there. A flat
/// arc can have a single facet in one of the solids, so no kind of curve is compared
fn goes_the_same_way(edge: &Edge, other: &Edge) -> Result<bool> {
    if edge.is_closed() {
        return Ok(true);
    }
    let room = edge.length().max(other.length()) / 4.0;
    for (own, along) in [(edge, other), (other, edge)] {
        let middle = own.point_at(0.5)?;
        let facets = along.points().windows(2);
        let off = facets.map(|ends| distance_to_line(middle, [ends[0], ends[1]]));
        if off.fold(f64::INFINITY, f64::min) <= room {
            return Ok(true);
        }
    }
    Ok(false)
}

/// How far a place is from a line between two others
fn distance_to_line(at: V3, [from, to]: [V3; 2]) -> f64 {
    let along = to - from;
    let length = along.dot(along);
    let part = if length > 0.0 {
        ((at - from).dot(along) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (from + along * part).distance_to(at)
}

/// How far the ends of two edges are apart, or nothing if that is more than facets allow
fn ends_off((a, edge): (&Side<'_>, &Edge), (b, other): (&Side<'_>, &Edge)) -> Result<Option<f64>> {
    let ends = [a.topology.ends_of(edge)?, b.topology.ends_of(other)?];
    let [Some([from, to]), Some([start, end])] = ends else {
        return Ok(Some(0.0));
    };
    let mut least: Option<f64> = None;
    for pairs in [[(from, start), (to, end)], [(from, end), (to, start)]] {
        let off = pairs.map(|(own, there)| own.at().distance_to(there.at()));
        let off = off[0].max(off[1]);
        if least.is_some_and(|least| least <= off) {
            continue;
        }
        let mut is_same = true;
        for (own, there) in pairs {
            is_same = is_same && is_same_corner((a, own), (b, there))?;
        }
        if is_same {
            least = Some(off);
        }
    }
    Ok(least)
}

fn is_same_corner(
    (a, own): (&Side<'_>, &Vertex),
    (b, other): (&Side<'_>, &Vertex),
) -> Result<bool> {
    Ok(own.at().distance_to(other.at()) <= SPECK
        || a.is_corner(own, other.at(), b)? && b.is_corner(other, own.at(), a)?)
}

fn stays_near(own: &Side<'_>, face: &Face, other: &Side<'_>, within: f64) -> Result<()> {
    for (at, _) in own.places(face) {
        let off = other.nearby.nearest(at).distance_to(at);
        ensure!(
            off <= within,
            "the bodies are {off:.6} mm apart at {at:?}, where {within:.6} mm are allowed"
        );
    }
    Ok(())
}

/// Checks that two solids have the same faces but for some that are drawn in another way, and that
/// no place of either surface is farther than [`REDRAWN`] from the other one
pub(in super::super) fn redrawn(source: &Solid, built: &Solid, merges: &[Merge]) -> Result<()> {
    let [a, b] = sides(source, built)?;
    for (is_source, own, other) in [(true, &a, &b), (false, &b, &a)] {
        for (face, class) in own.faces().zip(&own.classes) {
            feruscad_kernel::check_budget()?;
            stays_near(own, face, other, REDRAWN)?;
            if other.count(*class) > 0 {
                continue;
            }
            let Some(there) = lies_on(own, face, other)? else {
                continue;
            };
            let here = Support::of(face);
            let pair = if is_source {
                [here, there]
            } else {
                [there, here]
            };
            ensure!(
                merges.iter().any(|merge| merge.supports() == pair),
                "a face on a {:?} became one on a {:?} at {:?}",
                pair[0],
                pair[1],
                face.center()
            );
        }
    }
    Ok(())
}

/// The kind of the faces that most of a face lies on in the other solid. A face that is nowhere
/// wider than [`REDRAWN`] can lie on any of those beside it, so there is no answer for it
fn lies_on(own: &Side<'_>, face: &Face, other: &Side<'_>) -> Result<Option<Support>> {
    let edges = own.topology.edges_of(face)?;
    let around: f64 = edges.as_slice().iter().map(|edge| edge.length()).sum();
    if face.area() <= REDRAWN * around / 2.0 {
        return Ok(None);
    }
    let mut areas: Vec<(Support, f64)> = Vec::new();
    for (at, area) in own.places(face).filter(|(_, area)| *area > 0.0) {
        let there = other.nearby.nearest(at);
        let mut best: Option<(&Face, f64)> = None;
        for found in other.faces() {
            if !is_around(found, there) {
                continue;
            }
            let off = other.topology.nearest_on(found, there)?.distance_to(there);
            if best.is_none_or(|(_, least)| off < least) {
                best = Some((found, off));
            }
        }
        let Some((found, _)) = best else {
            bail!("no face is at {there:?}");
        };
        let kind = Support::of(found);
        match areas.iter_mut().find(|(own, _)| *own == kind) {
            Some((_, all)) => *all += area,
            None => areas.push((kind, area)),
        }
    }
    let most = areas.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
    Ok(most.map(|(kind, _)| kind))
}

fn is_around(face: &Face, at: V3) -> bool {
    let (low, high) = (face.bounds().low, face.bounds().high);
    let is_between = |low: f64, at: f64, high: f64| low - SPECK <= at && at <= high + SPECK;
    is_between(low.x, at.x, high.x)
        && is_between(low.y, at.y, high.y)
        && is_between(low.z, at.z, high.z)
}

#[cfg(test)]
mod tests {
    use super::{Merge, STANDARD_CHORD, likeness, redrawn};
    use feruscad_kernel::{
        Affine, BoxPosition, RoundOptions, Solid, Tolerance, V3, block, cylinder, v3,
    };

    fn post(radius: f64, height: f64) -> Solid {
        cylinder(radius, height, RoundOptions::default()).unwrap()
    }

    fn cuboid(x: f64, y: f64, z: f64) -> Solid {
        block(v3(x, y, z), BoxPosition::Corner(v3(0., 0., 0.))).unwrap()
    }

    fn at(solid: &Solid, to: V3) -> Solid {
        solid.moved(Affine::shift(to)).unwrap()
    }

    fn why(source: &Solid, built: &Solid) -> String {
        likeness(source, built).unwrap_err().to_string()
    }

    #[test]
    fn unknown_chord_tracks_the_kernel() {
        assert_eq!(
            Tolerance::new(STANDARD_CHORD, 8.).unwrap(),
            Tolerance::STANDARD
        );
    }

    #[test]
    fn a_narrow_deep_bore_cannot_vanish() {
        let post = post(10., 20.);
        likeness(&post, &post).unwrap();
        let pin = at(&self::post(0.015, 18.), v3(3., 2., 5.));
        let bored = post.cut(&pin).unwrap();
        assert_eq!(bored.euler(), post.euler());
        for (source, built) in [(&bored, &post), (&post, &bored)] {
            assert!(why(source, built).contains("faces lie on"));
            assert!(redrawn(source, built, Merge::TEETH).is_err());
        }
    }

    #[test]
    fn a_small_step_counts_on_a_large_part() {
        // the volume of the whole part changes by much less than its facets would allow
        let plate = cuboid(200., 200., 5.);
        let plate = plate.cut(&at(&post(40., 9.), v3(100., 100., -2.))).unwrap();
        let pad = |high| at(&cuboid(4., 4., high), v3(5., 5., 4.));
        let [low, high] = [2., 2.02].map(|high| plate.union(&pad(high)).unwrap());
        assert!(why(&low, &high).contains("faces lie on"));
    }

    #[test]
    fn a_hole_cannot_move_by_less_than_its_facets() {
        let plate = cuboid(40., 40., 5.);
        let [here, there] = [20., 20.005].map(|x| {
            let drill = at(&post(6., 9.), v3(x, 20., -2.));
            plate.cut(&drill).unwrap()
        });
        assert!(why(&here, &there).contains("faces lie on"));
    }

    #[test]
    fn corners_move_only_as_far_as_the_facets_around_them() {
        // a cut across a round wall ends on it wherever its facets are
        let cut = |turn: f64| {
            let round = post(20., 10.).moved(Affine::turn_z(turn));
            let side = at(&cuboid(60., 60., 30.), v3(-30., 11., -5.));
            round.unwrap().cut(&side).unwrap()
        };
        let [own, turned] = [cut(0.), cut(3.)];
        let topologies = [own.topology().unwrap(), turned.topology().unwrap()];
        assert!(!crate::exact::matches(&topologies[0], &topologies[1]).unwrap());
        likeness(&own, &turned).unwrap();
    }

    #[test]
    fn only_a_named_merge_may_redraw_a_face() {
        // a wall that is so round that it is as good as flat
        let bar = cuboid(4., 1., 2.);
        let round = post(2_000., 2.);
        let long = at(&cuboid(4., 3., 2.), v3(-2., 1_998., 0.));
        let bent = round.intersect(&long).unwrap();
        let bar = at(&bar, v3(-2., 1_999., 0.));
        let bar = bar.union(&at(&cuboid(4., 1.5, 2.), v3(-2., 1_998., 0.)));
        let bar = bar.unwrap();
        redrawn(&bent, &bar, Merge::TEETH).unwrap();
        let why = redrawn(&bent, &bar, Merge::THREAD).unwrap_err().to_string();
        assert!(
            why.contains("a face on a Cylinder became one on a Flat"),
            "{why}"
        );
        // the file may not make a round wall out of a flat one
        assert!(redrawn(&bar, &bent, Merge::TEETH).is_err());
    }
}
