//! Refuses steps that this writer cannot build as separate walls, floors and corners

use std::collections::BTreeMap;

use eyre::{Result, ensure};

use super::graph::{Owner, Part, Reach, Shape, turn};
use super::ir::{Millimetres, Sketch, distance};

/// The space that a cut takes in the sketch plane: a box that grows by a radius
#[derive(Clone, Copy)]
struct Room {
    from: [f64; 2],
    to: [f64; 2],
    radius: f64,
}

impl Room {
    fn new(shape: &Shape<Millimetres>) -> Self {
        let (from, sides, radius) = match shape {
            Shape::Circle { diameter, centre } => (centre, [0.0; 2], diameter.value() / 2.0),
            Shape::Rectangle { sides, corner } => (corner, sides.map(Millimetres::value), 0.0),
            Shape::Square { side, corner } => (corner, [side.value(); 2], 0.0),
        };
        let from = from.map(Millimetres::value);
        Self {
            from,
            to: [0, 1].map(|axis| from[axis] + sides[axis]),
            radius,
        }
    }

    fn moved(self, by: [f64; 2]) -> Self {
        let moved = |at: [f64; 2]| [at[0] + by[0], at[1] + by[1]];
        Self {
            from: moved(self.from),
            to: moved(self.to),
            radius: self.radius,
        }
    }

    /// The same room with its places measured from `tip`, where `towards` is 1 or -1 along each axis
    fn seen_from(&self, tip: [f64; 2], towards: [f64; 2]) -> Self {
        let place = |at: [f64; 2]| [0, 1].map(|axis| (at[axis] - tip[axis]) * towards[axis]);
        let (from, to) = (place(self.from), place(self.to));
        Self {
            from: [0, 1].map(|axis| from[axis].min(to[axis])),
            to: [0, 1].map(|axis| from[axis].max(to[axis])),
            radius: self.radius,
        }
    }

    fn corners(&self) -> [[f64; 2]; 4] {
        let ([left, bottom], [right, top]) = (self.from, self.to);
        [[left, bottom], [right, bottom], [right, top], [left, top]]
    }

    /// The distance to a box, or zero if they meet
    fn gap(&self, from: [f64; 2], to: [f64; 2]) -> f64 {
        let gap = |axis: usize| {
            let apart = (from[axis] - self.to[axis]).max(self.from[axis] - to[axis]);
            apart.max(0.0)
        };
        (distance([gap(0), gap(1)], [0.0; 2]) - self.radius).max(0.0)
    }
}

/// What takes the place of a sharp corner
#[derive(Clone, Copy)]
enum Finish {
    Round(f64),
    Bevel(f64),
}

impl Finish {
    /// How much of each side it uses
    fn setback(self) -> f64 {
        match self {
            Self::Round(size) | Self::Bevel(size) => size,
        }
    }

    /// If it leaves `room` alone, whose places are measured from the corner along both sides, towards the material
    fn clears(self, room: &Room) -> bool {
        let mut corners = room.corners().into_iter();
        match self {
            Self::Round(radius) => corners.all(|[x, y]| {
                let beyond = [radius - x, radius - y];
                let out = distance(beyond, [0.0; 2]) + room.radius;
                beyond[0] <= 0.0 || beyond[1] <= 0.0 || out < radius
            }),
            // the flat ends at both sides, so it says nothing about the other arm of a stepped outline
            Self::Bevel(size) => {
                let ends = [[size, 0.0], [0.0, size]];
                let taken = |[x, y]: [f64; 2]| x >= 0.0 && y >= 0.0 && x + y <= size;
                corners.all(|point| !taken(point) && apart(point, ends) > room.radius)
                    && ends.iter().all(|end| room.gap(*end, *end) > 0.0)
            }
        }
    }
}

/// The distance from `point` to the line between two ends
fn apart(point: [f64; 2], [from, to]: [[f64; 2]; 2]) -> f64 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let ahead = (point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1];
    let share = (ahead / (along[0] * along[0] + along[1] * along[1])).clamp(0.0, 1.0);
    distance(point, [0, 1].map(|axis| from[axis] + share * along[axis]))
}

pub(crate) fn check(part: &Part<Millimetres>) -> Result<()> {
    let thickness = part.thickness.value();
    let outline = Sketch::outline(&part.outline).corners();
    let finishes = finishes(part, &outline)?;
    let mut rooms = Vec::new();
    let span = |cut: &super::graph::Cut<Millimetres>| match cut.reach {
        Reach::Blind(d) => [0., d.value()],
        Reach::FromTop(d) => [thickness - d.value(), thickness],
        Reach::Through | Reach::ThroughFromTop => [0., thickness],
    };
    for (at, cut) in part.cuts.iter().enumerate() {
        let name = Owner::Cut(at).name();
        if let Reach::Blind(depth) | Reach::FromTop(depth) = &cut.reach {
            ensure!(depth.value() <= thickness, "{name} goes through the part");
        }
        rooms.push((name, Room::new(&cut.shape), span(cut)));
    }
    for (at, repeat) in part.repeats.iter().enumerate() {
        let name = Owner::Repeat(at).name();
        let cut = part.cuts.get(repeat.cut);
        ensure!(cut.is_some(), "{name} repeats a cut that the part lacks");
        let room = cut.map(|cut| Room::new(&cut.shape));
        let copies = repeat.copies().into_iter();
        rooms.extend(
            copies.filter_map(|(_, away)| Some((name.clone(), room?.moved(away), span(cut?)))),
        );
    }
    for (at, (name, room, z)) in rooms.iter().enumerate() {
        inside_walls(name, room, &outline)?;
        for (corner, finish) in &finishes {
            if !turn(&outline, *corner) {
                // an inside corner gains material, away from every cut
                continue;
            }
            let count = outline.len();
            let [a, tip, c] = [*corner, corner + 1, corner + 2].map(|at| outline[at % count]);
            // towards the inside of the part along both sides
            let inward = [0, 1].map(|x| {
                (a[x] - tip[x]).signum() * f64::from(a[x] != tip[x])
                    + (c[x] - tip[x]).signum() * f64::from(c[x] != tip[x])
            });
            ensure!(
                finish.clears(&room.seen_from(tip, inward)),
                "{name} meets the {}",
                match finish {
                    Finish::Round(_) => "fillet",
                    Finish::Bevel(_) => "chamfer",
                }
            );
        }
        for (other, second, w) in rooms.iter().skip(at + 1) {
            ensure!(
                z[1] < w[0] || w[1] < z[0] || room.gap(second.from, second.to) > second.radius,
                "{name} meets {other}"
            );
        }
    }
    Ok(())
}

/// The corners of the outline that a fillet or a chamfer replaces
fn finishes(part: &Part<Millimetres>, outline: &[[f64; 2]]) -> Result<BTreeMap<usize, Finish>> {
    let count = outline.len();
    let mut finishes = BTreeMap::new();
    let round = part.round.as_ref();
    let round = round.map(|round| (&round.corners, Finish::Round(round.radius.value())));
    let bevel = part.bevel.as_ref();
    let bevel = bevel.map(|bevel| (&bevel.corners, Finish::Bevel(bevel.size.value())));
    for (corners, finish) in round.into_iter().chain(bevel) {
        ensure!(!corners.is_empty(), "a fillet or a chamfer needs an edge");
        for corner in corners {
            ensure!(*corner < count, "the outline has {count} corners");
            ensure!(
                finishes.insert(*corner, finish).is_none(),
                "corner {corner} has a fillet and a chamfer"
            );
        }
    }
    for at in 0..count {
        let (a, b) = (outline[at], outline[(at + 1) % count]);
        let ends = [at + count - 1, at].map(|at| {
            let finish = finishes.get(&(at % count));
            finish.map_or(0.0, |finish| finish.setback())
        });
        ensure!(
            ends[0] + ends[1] < distance(a, b),
            "the fillets and chamfers use up a side of the outline"
        );
    }
    Ok(finishes)
}

fn inside_walls(name: &str, room: &Room, outline: &[[f64; 2]]) -> Result<()> {
    let count = outline.len();
    ensure!(
        room.corners().iter().all(|point| inside(outline, *point)),
        "{name} leaves the outline"
    );
    for side in 0..count {
        let (a, b) = (outline[side], outline[(side + 1) % count]);
        let [from, to] = [f64::min, f64::max].map(|pick| [0, 1].map(|x| pick(a[x], b[x])));
        ensure!(room.gap(from, to) > 0.0, "{name} meets the outline");
    }
    Ok(())
}

/// If `point` is inside corners that run along the axes
fn inside(corners: &[[f64; 2]], point: [f64; 2]) -> bool {
    let next = corners.iter().cycle().skip(1);
    let crossed = corners
        .iter()
        .zip(next)
        .filter(|(a, b)| a[0] == b[0] && a[0] > point[0] && (a[1] > point[1]) != (b[1] > point[1]));
    crossed.count() % 2 == 1
}
