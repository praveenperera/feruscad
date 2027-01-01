//! The screw thread that a sketch makes when it is swept up while it turns
//!
//! Such a sketch has an arc over the crest, one over the root, and arcs that follow the flanks in
//! between. The engine makes the flanks of its threads as smooth surfaces, which a sweep of arcs would
//! not get. The flanks of a worm are involutes, and all others come closer to the axis evenly

use std::f64::consts::{PI, TAU};

use eyre::{Result, bail, ensure};
use feruscad_kernel::trig::{atan2, hypot, sin_cos};
use feruscad_kernel::{
    Affine, Axis, Direction, FaceName, Hand, Id, Solid, Surface, ThreadOptions, ThreadSize,
    Tolerance, Triangle, V3, threaded_rod, v3,
};

use super::super::recipe::{Arc, Curve, PointId, Sketch};
use super::worm::Worm;
use super::{END, FIRST_SWEPT_WALL, MadeBy, Numbered, SPECK, START, pocket_loop};

/// How far an arc of the section may be from the thread that stands for the sweep, in mm
const THREAD_CHORD: f64 = 0.02;

/// How many parts of each arc are compared with the thread
const PARTS: usize = 8;

/// How the flanks of a section come closer to the axis
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// Evenly with each angle, like those of a screw. Its crest and root are drawn around one center
    Even,
    /// As involutes, like those of a worm. Its crest and root go through three places each
    Involute,
}

/// An arc of the outline around the middle of the thread
#[derive(Clone, Copy)]
struct Band {
    /// Its place in the outline
    place: usize,
    arc: Arc,
}

impl Band {
    fn share(&self) -> f64 {
        (self.arc.to - self.arc.from) / TAU
    }
}

/// The section of a thread square to its axis
struct Section {
    middle: [f64; 2],
    crest: Band,
    root: Band,
    arcs: Vec<Band>,
    /// The places in the outline of the first arcs after the crest, counterclockwise and clockwise
    flanks: [usize; 2],
    shape: Shape,
}

impl Section {
    fn of(sketch: &Sketch, axis: [f64; 2]) -> Result<Self> {
        let outline = pocket_loop(sketch)?;
        let arcs = outline.iter().enumerate().map(|(place, &id)| {
            let Curve::Arc { center, start, end } = sketch.curve_of(id) else {
                bail!("the section of a thread has only arcs");
            };
            let arc = sketch.arc([center, start, end]);
            Ok((center, Band { place, arc }))
        });
        let arcs: Vec<(PointId, Band)> = arcs.collect::<Result<_>>()?;
        let is_around = |&&(_, Band { arc, .. }): &&(PointId, Band)| {
            hypot(arc.center[0] - axis[0], arc.center[1] - axis[1]) < SPECK
        };
        let bands: Vec<(PointId, Band)> = arcs.iter().filter(is_around).copied().collect();
        let [(first, a), (second, b)] = bands[..] else {
            bail!("a thread has one crest and one root around its path");
        };
        let shape = if first == second {
            Shape::Even
        } else {
            Shape::Involute
        };
        let (crest, root) = if a.arc.radius > b.arc.radius {
            (a, b)
        } else {
            (b, a)
        };
        let mut section = Self {
            middle: axis,
            crest,
            root,
            arcs: arcs.iter().map(|own| own.1).collect(),
            flanks: [0; 2],
            shape,
        };
        let mut nearest = [PI; 2];
        for (_, band) in &arcs {
            if [crest.place, root.place].contains(&band.place) {
                continue;
            }
            let Band { place, arc } = *band;
            let ends = [arc.from, arc.to].map(|angle| on_arc(&arc, angle));
            for (at, off) in [
                (ends[0], SPECK),
                (arc.middle(), THREAD_CHORD),
                (ends[1], SPECK),
            ] {
                let far = match shape {
                    Shape::Even => section.off_flank(at),
                    Shape::Involute => 0.0,
                };
                ensure!(far < off, "an arc is {far} mm off the flank of a thread");
            }
            let [_, turn] = section.polar(arc.middle());
            let side = usize::from(turn < 0.0);
            if turn.abs() < nearest[side] {
                nearest[side] = turn.abs();
                section.flanks[side] = place;
            }
        }
        ensure!(
            nearest.iter().all(|&turn| turn < PI),
            "a thread has two flanks"
        );
        Ok(section)
    }

    /// The angle from x to the middle of the crest
    fn phase(&self) -> f64 {
        f64::midpoint(self.crest.arc.from, self.crest.arc.to)
    }

    /// The way of a place from the axis, and its angle from the middle of the crest in half a turn
    fn polar(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (x, y) = (x - self.middle[0], y - self.middle[1]);
        let turn = atan2(y, x) - self.phase();
        [hypot(x, y), turn - TAU * (turn / TAU).round()]
    }

    /// How far a place is from a flank, which comes closer to the axis evenly with each angle
    fn off_flank(&self, at: [f64; 2]) -> f64 {
        let [radius, turn] = self.polar(at);
        let first = self.crest.share() * PI;
        let last = (1.0 - self.root.share()) * PI;
        let part = (turn.abs() - first) / (last - first);
        let (outer, inner) = (self.crest.arc.radius, self.root.arc.radius);
        (radius - (inner - outer).mul_add(part, outer)).abs()
    }

    /// Checks that a thread has this section at half of its height, where the sweep has turned by
    /// half of its angle
    fn is_cut_from(&self, thread: &Solid, height: f64, degrees: f64) -> Result<()> {
        let [x, y] = self.middle;
        let (sin, cos) = sin_cos((0.5 * degrees).to_radians());
        let near = thread.nearby();
        for Band { arc, .. } in &self.arcs {
            for part in 0..=PARTS {
                let angle = (arc.to - arc.from).mul_add(part as f64 / PARTS as f64, arc.from);
                let [right, up] = on_arc(arc, angle);
                let (right, up) = (right - x, up - y);
                let at = v3(
                    right.mul_add(cos, -up * sin) + x,
                    right.mul_add(sin, up * cos) + y,
                    height,
                );
                let far = near.nearest(at).distance_to(at);
                ensure!(
                    far < THREAD_CHORD,
                    "an arc of the section is {far} mm off the thread"
                );
            }
        }
        Ok(())
    }
}

fn on_arc(arc: &Arc, angle: f64) -> [f64; 2] {
    let (sin, cos) = sin_cos(angle);
    [
        arc.radius.mul_add(cos, arc.center[0]),
        arc.radius.mul_add(sin, arc.center[1]),
    ]
}

/// Which side of the ridge a flank is on
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flank {
    Lower,
    Upper,
}

/// The thread that a sketch makes on its way between two places on its axis while it turns by some
/// degrees, counterclockwise as seen from above, and what made each of its faces
pub(super) fn swept(
    sketch: &Sketch,
    [from, to]: [V3; 2],
    degrees: f64,
    feature: &str,
    facets: Tolerance,
) -> Result<(Solid, Vec<Numbered>)> {
    let section = Section::of(sketch, [from.x, from.y])?;
    let height = to.z - from.z;
    let hand = if degrees < 0.0 {
        Hand::Left
    } else {
        Hand::Right
    };
    let (outer, inner) = (section.crest.arc.radius, section.root.arc.radius);
    let pitch = height * 360.0 / degrees.abs();
    let thread = match section.shape {
        Shape::Even => {
            let size = ThreadSize {
                diameter: 2.0 * outer,
                pitch,
                length: height,
                clearance: 0.0,
            };
            let options = ThreadOptions {
                crest: section.crest.share(),
                root: section.root.share(),
                depth: Some(outer - inner),
                hand,
                lead_in: false,
                tolerance: facets,
            };
            threaded_rod(size, &options)?
        }
        Shape::Involute => Worm {
            outer,
            inner,
            crest: section.crest.share() * PI,
            root: (1.0 - section.root.share()) * PI,
            lead: pitch,
            length: height,
            hand,
        }
        .solid(facets)?,
    };
    let turn = Affine::turn(section.phase().to_degrees(), upright()?);
    let thread = thread.moved(turn.then(Affine::shift(from)))?;
    section.is_cut_from(&thread, f64::midpoint(from.z, to.z), degrees)?;

    let count = sketch.curves().count();
    let name = |own: Part| {
        let whole = FaceName::feature(feature);
        match own {
            Part::Start => whole.start(),
            Part::End => whole.end(),
            Part::Wall(place) => whole.side(place, count),
        }
    };
    // counterclockwise from the crest of a right-handed thread, the ridge is still above
    let [ahead, behind] = section.flanks;
    let place_of = |flank| {
        if (flank == Flank::Lower) == (hand == Hand::Right) {
            ahead
        } else {
            behind
        }
    };
    let middle = f64::midpoint(section.crest.arc.radius, section.root.arc.radius);
    let places: Vec<[V3; 3]> = thread.places().collect();
    let topology = thread.topology()?;
    let mut faces: Vec<(Part, Vec<Triangle>)> = Vec::new();
    for face in topology.faces() {
        let own = match face.surface() {
            Surface::Flat { outward, .. } if outward.vector().z < 0.0 => Part::Start,
            Surface::Flat { .. } => Part::End,
            Surface::Cylinder { radius, .. } if radius > middle => Part::Wall(section.crest.place),
            Surface::Cylinder { .. } => Part::Wall(section.root.place),
            _ => {
                let rise: f64 = face
                    .triangles()
                    .iter()
                    .filter_map(|own| places.get(own.row()))
                    .map(|[a, b, c]| (*b - *a).cross(*c - *a).z)
                    .sum();
                let flank = if rise < 0.0 {
                    Flank::Lower
                } else {
                    Flank::Upper
                };
                Part::Wall(place_of(flank))
            }
        };
        match faces.iter_mut().find(|(other, _)| *other == own) {
            Some((_, all)) => all.extend(face.triangles()),
            None => faces.push((own, face.triangles().to_vec())),
        }
    }
    let named: Vec<_> = faces.iter().map(|(own, all)| (name(*own), all)).collect();
    let entries: Vec<_> = named
        .iter()
        .map(|(name, all)| (name, all.as_slice()))
        .collect();
    let thread = thread.with_named_parts(&entries)?;
    let parts = faces.iter().map(|&(own, _)| Numbered {
        name: name(own),
        by: MadeBy::Own(match own {
            Part::Start => START,
            Part::End => END,
            Part::Wall(place) => FIRST_SWEPT_WALL + place,
        }),
    });
    Ok((thread, parts.collect()))
}

/// A part of a sweep
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Start,
    End,
    /// The wall that a curve of the outline made, by its place there
    Wall(usize),
}

fn upright() -> Result<Axis> {
    Ok(Axis {
        through: v3(0.0, 0.0, 0.0),
        direction: Direction::new(v3(0.0, 0.0, 1.0))?,
    })
}
