//! The numbers that FreeCAD gives the edges of a box, a cylinder and a pad
//!
//! A fillet in FreeCAD names its edges by number, and the numbers come from the order in which Open
//! CASCADE builds a solid. That order is known for these shapes only. An edge counts as found when
//! its places lie on the edges that somebody chose, and when both are equally long

use feruscad_kernel::{Affine, Bounds, V2, V3, v2, v3};

use super::shape::Shape;
use super::sketch::{Element, Sketched};
use crate::history::{EdgeTrace, Finish, Primitive, PrimitiveKind, Prism, Turned, corners_of};

/// How far a facet of a solid is from the round edge that it stands for at most, in mm, with some
/// room for the rounding of moves
const OFF: f64 = 0.02;

/// How much shorter the facets of a round edge may be than the edge, for its length
const SHORTER: f64 = 4e-3;

/// An edge of a solid in FreeCAD
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Edge {
    pub(super) number: usize,
    /// Three places along it
    pub(super) places: [V3; 3],
    pub(super) length: f64,
    chain: Chain,
}

/// Edges that go on into each other smoothly. FreeCAD takes all of them or none
#[derive(Clone, Copy, Debug, PartialEq)]
enum Chain {
    /// The edge has a sharp corner at both ends
    Alone(usize),
    /// The edges above or below one run of sides, by the first of these
    Run { first: usize, is_far: bool },
}

fn straight(number: usize, [a, b]: [V3; 2]) -> Edge {
    Edge {
        number,
        places: [0.25, 0.5, 0.75].map(|t| a + (b - a) * t),
        length: (b - a).len(),
        chain: Chain::Alone(number),
    }
}

/// The edges of a first feature that a fillet can take
pub(super) fn edges_of(shape: &Shape) -> Option<Vec<Edge>> {
    match shape {
        Shape::Primitive(own) => of_primitive(*own),
        Shape::Prism(own) => of_prism(own),
        _ => None,
    }
}

fn of_primitive(own: Primitive) -> Option<Vec<Edge>> {
    let PrimitiveKind::Block { size } = own.kind else {
        return None;
    };
    let V3 { x, y, z } = size;
    let along = |axis: V3, corners: [(usize, V3); 4]| {
        corners.map(|(number, from)| straight(number, [from, from + axis]))
    };
    let upright = [(1, 0.0, 0.0), (3, 0.0, y), (5, x, 0.0), (7, x, y)];
    let deep = [(4, 0.0, 0.0), (2, 0.0, z), (8, x, 0.0), (6, x, z)];
    let wide = [(9, 0.0, 0.0), (10, 0.0, z), (11, y, 0.0), (12, y, z)];
    let all = [
        along(v3(0.0, 0.0, z), upright.map(|(i, x, y)| (i, v3(x, y, 0.0)))),
        along(v3(0.0, y, 0.0), deep.map(|(i, x, z)| (i, v3(x, 0.0, z)))),
        along(v3(x, 0.0, 0.0), wide.map(|(i, y, z)| (i, v3(0.0, y, z)))),
    ];
    let map = own.place.map();
    let placed = all.into_iter().flatten().map(|edge| Edge {
        places: edge.places.map(|p| map.point(p)),
        ..edge
    });
    Some(placed.collect())
}

fn of_prism(own: &Prism) -> Option<Vec<Edge>> {
    let sketched = Sketched::of(&own.drawing).ok()?;
    // with one outline and no holes, all numbers come from its order
    let [range] = sketched.loops.as_slice() else {
        return None;
    };
    let elements = &sketched.elements[range.clone()];
    if let [only] = elements
        && let Element::Circle { .. } = only.element
    {
        return None;
    }
    let count = elements.len();
    let world = |at: V2, height: f64| own.plane.to_world(at) + own.plane.normal().vector() * height;
    let goes_on = |i: usize| elements[(i + count - 1) % count].bend(&elements[i]) == 0.0;
    let first_of_run = |i: usize| {
        let back = (0..count).map(|back| (i + count - back) % count);
        // a ring without any corner is one run
        back.into_iter().find(|&k| !goes_on(k)).unwrap_or(0)
    };
    let level = |number: usize, i: usize, is_far: bool| {
        let height = if is_far { own.height } else { 0.0 };
        let element = &elements[i].element;
        Some(Edge {
            number,
            places: element.inner_places()?.map(|at| world(at, height)),
            length: element.length()?,
            chain: Chain::Run {
                first: first_of_run(i),
                is_far,
            },
        })
    };
    let upright = |number: usize, i: usize| {
        let at = elements[i % count].corner();
        straight(number, [0.0, own.height].map(|height| world(at, height)))
    };
    let mut all = vec![upright(1, 0), upright(2, 1)];
    all.extend([level(3, 0, false)?, level(4, 0, true)?]);
    for i in 1..count {
        // the last side closes the outline, so both of its upright edges are there already
        if i + 1 < count {
            all.push(upright(all.len() + 1, i + 1));
        }
        all.push(level(all.len() + 1, i, false)?);
        all.push(level(all.len() + 1, i, true)?);
    }
    Some(all)
}

/// The numbers of the chosen edges. None unless each of them is one whole edge in FreeCAD
pub(super) fn numbers_of(shape: &Shape, traces: &[EdgeTrace]) -> Option<Vec<usize>> {
    let is_on = |p: V3| traces.iter().any(|own| distance(p, own.0) <= OFF);
    let edges = edges_of(shape)?;
    let (found, others): (Vec<Edge>, Vec<Edge>) = edges
        .into_iter()
        .partition(|own| own.places.into_iter().all(is_on));
    let splits_chain = others
        .iter()
        .any(|own| found.iter().any(|other| other.chain == own.chain));
    let long: f64 = found.iter().map(|own| own.length).sum();
    let chosen: f64 = traces.iter().map(|own| (own.0[1] - own.0[0]).len()).sum();
    let is_whole = !found.is_empty() && (long - chosen).abs() <= SHORTER * long;
    (is_whole && !splits_chain).then(|| found.into_iter().map(|own| own.number).collect())
}

/// The room that work on some edges takes, as one box around each piece of them
pub(super) struct Reach(Vec<Bounds>);

impl Reach {
    /// `first` is the feature that has the edges
    pub(super) fn of(traces: &[EdgeTrace], finish: Finish, first: &Shape) -> Option<Self> {
        let wide = match finish {
            Finish::Round(radius) => radius * widest_bend(first)?,
            Finish::Chamfer(size) => size,
        };
        let out = v3(1.0, 1.0, 1.0) * (wide + OFF);
        let widened = |own: &EdgeTrace| {
            let Bounds { low, high } = around(own.0);
            Bounds {
                low: low - out,
                high: high + out,
            }
        };
        Some(Self(traces.iter().map(widened).collect()))
    }

    /// Whether a shape is nowhere in this room
    pub(super) fn is_away_from(&self, shape: &Shape) -> bool {
        let own = room_of(shape);
        self.0.iter().all(|room| are_apart(*room, own))
    }
}

/// How far a round of radius 1 goes from an edge at most, seen on the faces beside it
fn widest_bend(first: &Shape) -> Option<f64> {
    let Shape::Prism(own) = first else {
        return Some(1.0);
    };
    let sketched = Sketched::of(&own.drawing).ok()?;
    let mut most = 1.0_f64;
    for range in &sketched.loops {
        let own = &sketched.elements[range.clone()];
        for (a, b) in own.iter().zip(own.iter().cycle().skip(1)) {
            most = most.max(a.bend(b));
        }
    }
    Some(most)
}

fn are_apart(a: Bounds, b: Bounds) -> bool {
    let clear = |low: f64, high: f64| low > high;
    clear(a.low.x, b.high.x)
        || clear(b.low.x, a.high.x)
        || clear(a.low.y, b.high.y)
        || clear(b.low.y, a.high.y)
        || clear(a.low.z, b.high.z)
        || clear(b.low.z, a.high.z)
}

/// The box around some places
fn around(places: impl IntoIterator<Item = V3>) -> Bounds {
    let one = |p: V3| Bounds { low: p, high: p };
    let boxes = places.into_iter().map(one);
    boxes.fold(Bounds::NONE, Bounds::join)
}

/// A box that a shape surely lies in
fn room_of(shape: &Shape) -> Bounds {
    match shape {
        Shape::Primitive(own) => room_of_primitive(*own),
        Shape::Prism(Prism {
            drawing,
            plane,
            height,
        }) => {
            let (low, high) = (drawing.bounds().low(), drawing.bounds().high());
            let map = Affine::onto(*plane);
            let room = Bounds {
                low: v3(low.x, low.y, height.min(0.0)),
                high: v3(high.x, high.y, height.max(0.0)),
            };
            around(corners_of(room).map(|p| map.point(p)))
        }
        Shape::Turned(own) => room_of_turned(own),
        Shape::Cut { base, .. } => room_of(base),
        Shape::Join(all) => all.iter().map(room_of).fold(Bounds::NONE, Bounds::join),
        // it is a part of each of them
        Shape::Common(all) => all.first().map_or(Bounds::NONE, room_of),
        Shape::Finished { of, .. } => room_of(of),
        Shape::Fixed { solid, .. } => solid.bounds(),
    }
}

fn room_of_primitive(own: Primitive) -> Bounds {
    let round = |radius: f64, low: f64, high: f64| Bounds {
        low: v3(-radius, -radius, low),
        high: v3(radius, radius, high),
    };
    let room = match own.kind {
        PrimitiveKind::Block { size } => Bounds {
            low: v3(0.0, 0.0, 0.0),
            high: size,
        },
        PrimitiveKind::Cylinder { radius, height } => round(radius, 0.0, height),
        PrimitiveKind::Cone {
            bottom,
            top,
            height,
        } => round(bottom.max(top), 0.0, height),
        PrimitiveKind::Ball { radius } => round(radius, -radius, radius),
        PrimitiveKind::Ring { ring, tube } => round(ring + tube, -tube, tube),
    };
    let map = own.place.map();
    around(corners_of(room).map(|p| map.point(p)))
}

/// Balls around both ends of the axis inside the drawing, as wide as it ever gets
fn room_of_turned(own: &Turned) -> Bounds {
    let (low, high) = (own.drawing.bounds().low(), own.drawing.bounds().high());
    let corners = [low, v2(low.x, high.y), v2(high.x, low.y), high];
    let up = own.axis.direction.vector();
    let places = corners.map(|at| {
        let from = own.plane.to_world(at) - own.axis.through;
        let along = up * from.dot(up);
        (own.axis.through + along, (from - along).len())
    });
    let ball = |(middle, radius): (V3, f64)| {
        let out = v3(1.0, 1.0, 1.0) * radius;
        [middle - out, middle + out]
    };
    around(places.into_iter().flat_map(ball))
}

fn distance(p: V3, [a, b]: [V3; 2]) -> f64 {
    let way = b - a;
    let long = way.dot(way);
    let part = if long > 0.0 {
        ((p - a).dot(way) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + way * part)).len()
}
