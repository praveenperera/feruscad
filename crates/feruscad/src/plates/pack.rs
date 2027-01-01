//! Putting parts on as few plates as possible

use std::cmp::Reverse;
use std::slice;

use feruscad_kernel::V2;

use super::deck::{Deck, Floor, Patch};
use super::{Spot, Turn};

/// Rounding must not refuse a part of exactly the size of the bed
pub(super) const SLACK: f64 = 1e-6;

/// Where a part may go
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Home {
    /// Wherever there is room
    Anywhere,
    /// On this plate, where there is room
    On(usize),
    /// On this plate or a later one, where there is room
    From(usize),
    /// Where it was, or else on that plate where there is room
    Stay(Spot),
    /// There, also when it has no room
    At(Spot),
}

impl Home {
    /// The only plate for the part, if it has one
    pub(super) fn only(self) -> Option<usize> {
        match self {
            Self::On(plate) | Self::Stay(Spot { plate, .. }) | Self::At(Spot { plate, .. }) => {
                Some(plate)
            }
            Self::Anywhere | Self::From(_) => None,
        }
    }
}

/// The outline of a part after a turn
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    pub(super) turn: Turn,
    pub(super) patch: Patch,
    /// True when the bed or a blocked area trimmed the requested brim or support margin
    pub(super) clipped: bool,
}

/// A part for the packer, with its outline as it is and after a quarter turn
#[derive(Clone, Debug)]
pub(super) struct Parcel {
    pub(super) home: Home,
    pub(super) shapes: [Shape; 2],
}

impl Parcel {
    /// The room that it takes in a place
    fn at(&self, spot: Spot) -> Patch {
        let [still, quarter] = self.shapes;
        let shape = if spot.turn == quarter.turn {
            quarter
        } else {
            still
        };
        shape.patch.moved(spot.to)
    }

    /// The turns that have room on an empty bed. Unless it `may_turn`, a part only turns when it must
    fn allowed(&self, empty: &Deck, may_turn: bool) -> Vec<Shape> {
        let fits = |s: &&Shape| empty.find(slice::from_ref(*s), false).is_some();
        let most = if may_turn { self.shapes.len() } else { 1 };
        self.shapes
            .iter()
            .filter(fits)
            .take(most)
            .copied()
            .collect()
    }
}

/// In which order parts go onto the plates
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turns {
    /// As the design has them, and none goes back to an earlier plate. So the files list the parts
    /// in the order of the design, and a part that comes last there can come and go without moving
    /// another one in the list
    InOrder,
    /// As the design has them, each on the first plate with room
    FirstRoom,
    LargestFirst,
}

/// How parts go onto the plates, and whether they turn
#[derive(Clone, Copy)]
pub(super) struct Way {
    turns: Turns,
    rotation: Rotation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rotation {
    OnlyIfNeeded,
    Compact,
    PreferUnclipped,
}

const fn way(turns: Turns, rotation: Rotation) -> Way {
    Way { turns, rotation }
}

/// Ways that leave more as the design has it come first, and win when another way saves no plate
pub(super) const WAYS: [Way; 9] = [
    way(Turns::InOrder, Rotation::OnlyIfNeeded),
    way(Turns::InOrder, Rotation::PreferUnclipped),
    way(Turns::InOrder, Rotation::Compact),
    way(Turns::FirstRoom, Rotation::OnlyIfNeeded),
    way(Turns::FirstRoom, Rotation::PreferUnclipped),
    way(Turns::FirstRoom, Rotation::Compact),
    way(Turns::LargestFirst, Rotation::OnlyIfNeeded),
    way(Turns::LargestFirst, Rotation::PreferUnclipped),
    way(Turns::LargestFirst, Rotation::Compact),
];

/// Why a part could not stay where it was
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Obstacle {
    /// This part is there, or too close
    Part(usize),
    /// It would reach over the edge of the room, or into a blocked area
    Bed,
}

/// A finished layout
pub(super) struct Packed {
    /// The place of each part, in their order
    pub(super) spots: Vec<Spot>,
    pub(super) plates: usize,
    /// The parts that had to go where another one is
    pub(super) crowded: Vec<usize>,
    /// The parts whose chosen orientation trimmed their brim or support clearance
    pub(super) shortened: usize,
    /// The parts that could not stay where they were
    pub(super) displaced: Vec<(usize, Obstacle)>,
}

impl Packed {
    pub(super) fn has_gap(&self) -> bool {
        let is_used = |plate| self.spots.iter().any(|s| s.plate == plate);
        !(1..=self.plates).all(is_used)
    }
}

/// A place that the packer found, with the room that the part takes there
///
/// Room that is not known keeps the part where it is when the others go to the middle
#[derive(Clone, Copy)]
struct Found {
    spot: Spot,
    room: Option<Patch>,
}

/// The plates while they fill up
struct Stack {
    rotation: Rotation,
    empty: Deck,
    decks: Vec<Deck>,
    found: Vec<Option<Found>>,
    /// What lies where the design or an earlier layout put it: its plate, its number and its room
    held: Vec<(usize, usize, Patch)>,
}

impl Stack {
    /// The plate with this number, after adding those that are missing
    fn deck(&mut self, plate: usize) -> &mut Deck {
        let count = self.decks.len().max(plate);
        self.decks.resize_with(count, || self.empty.clone());
        &mut self.decks[plate - 1]
    }

    /// Leaves a part in a place that it has already
    fn hold(&mut self, part: usize, spot: Spot, there: Patch) {
        self.deck(spot.plate).fill(there);
        self.held.push((spot.plate, part, there));
        self.found[part] = Some(Found { spot, room: None });
    }

    /// What takes the room there, on a plate where a part has none
    fn obstacle(&self, plate: usize, there: Patch) -> Obstacle {
        if !self.empty.has_room(there) {
            return Obstacle::Bed;
        }
        let is_near = |own: Patch| {
            let mut deck = self.empty.clone();
            deck.fill(own);
            !deck.has_room(there)
        };
        let mut on_it = self.held.iter().filter(|own| own.0 == plate);
        on_it
            .find(|own| is_near(own.2))
            .map_or(Obstacle::Bed, |own| Obstacle::Part(own.1))
    }

    fn is_empty(&self, plate: usize) -> bool {
        !self.found.iter().flatten().any(|f| f.spot.plate == plate)
    }

    /// Room for one of the shapes on the `only` plate, or on the first one from `least` on that has
    /// it. That may be a new one
    fn find(&mut self, shapes: &[Shape], only: Option<usize>, least: usize) -> Option<Chosen> {
        let new = self.decks.len() + 1;
        let plates = only.map_or(least.min(new)..=new, |plate| plate..=plate);
        for plate in plates {
            let prefer_unclipped = self.rotation == Rotation::PreferUnclipped;
            if let Some((shape, low)) = self.deck(plate).find(shapes, prefer_unclipped) {
                return Some(Chosen { plate, shape, low });
            }
        }
        None
    }
}

/// A shape that goes to a plate with its lower left corner at a place
struct Chosen {
    plate: usize,
    shape: Shape,
    low: V2,
}

impl Way {
    /// Puts all parts into the room of each plate
    pub(super) fn pack(self, parcels: &[Parcel], floor: impl Into<Floor>) -> Packed {
        let floor = floor.into();
        let middle = floor.room.middle();
        let mut stack = Stack {
            rotation: self.rotation,
            empty: floor.empty.clone(),
            decks: Vec::new(),
            found: vec![None; parcels.len()],
            held: Vec::new(),
        };
        // plates that have a part with a place already
        let mut settled: Vec<usize> = Vec::new();
        // what the design puts somewhere goes first, and then what stays, so that the others find the
        // room that is left
        for (i, parcel) in parcels.iter().enumerate() {
            let Home::At(spot) = parcel.home else {
                continue;
            };
            stack.hold(i, spot, parcel.at(spot));
            settled.push(spot.plate);
        }
        let mut displaced = Vec::new();
        for (i, parcel) in parcels.iter().enumerate() {
            let Home::Stay(spot) = parcel.home else {
                continue;
            };
            let there = parcel.at(spot);
            if stack.deck(spot.plate).has_room(there) {
                stack.hold(i, spot, there);
                settled.push(spot.plate);
            } else {
                displaced.push((i, stack.obstacle(spot.plate, there)));
            }
        }
        let mut order: Vec<usize> = (0..parcels.len())
            .filter(|&i| stack.found[i].is_none())
            .collect();
        let footprint = |i: usize| {
            let size = parcels[i].shapes[0].patch.size();
            size.x * size.y
        };
        if self.turns == Turns::LargestFirst {
            order.sort_by(|&a, &b| footprint(b).total_cmp(&footprint(a)));
        }
        // parts with a plate of their own come first, and equal ones stay in the order of the
        // design
        order.sort_by_key(|&i| Reverse(parcels[i].home.only().is_some()));
        let mut crowded = Vec::new();
        let mut shortened = 0;
        // the first plate for the next part without a plate of its own
        let mut next = 1;
        for i in order {
            let parcel = &parcels[i];
            let shapes = parcel.allowed(&floor.empty, self.rotation != Rotation::OnlyIfNeeded);
            let only = parcel.home.only();
            let least = match parcel.home {
                Home::From(plate) => plate.max(next),
                _ => next,
            };
            let plate = if shapes.is_empty() {
                // no turn has room on the bed, so the check of the bed tells about it. It
                // shares no plate, and takes an empty one if it can, since the error about an empty
                // plate would hide that check
                let count = stack.decks.len();
                let empty = (least..=count).find(|&k| stack.is_empty(k));
                let plate = only.or(empty).unwrap_or(count + 1);
                stack.deck(plate).close();
                let Shape {
                    turn,
                    patch,
                    clipped,
                } = parcel.shapes[0];
                if clipped {
                    shortened += 1;
                }
                let to = (patch.middle() - middle) * -1.0;
                let spot = Spot { plate, turn, to };
                stack.found[i] = Some(Found { spot, room: None });
                plate
            } else {
                let chosen = stack.find(&shapes, only, least).unwrap_or_else(|| {
                    // no room on the plate that the design asks for
                    crowded.push(i);
                    let shape = shapes[0];
                    Chosen {
                        plate: only.unwrap_or(least),
                        shape,
                        low: middle - shape.patch.size() * 0.5,
                    }
                });
                let Chosen { plate, shape, low } = chosen;
                if shape.clipped {
                    shortened += 1;
                }
                let room = Patch {
                    low,
                    high: low + shape.patch.size(),
                };
                stack.deck(plate).fill(room);
                let to = low - shape.patch.low;
                let spot = Spot {
                    plate,
                    turn: shape.turn,
                    to,
                };
                stack.found[i] = Some(Found {
                    spot,
                    room: Some(room),
                });
                plate
            };
            if only.is_none() && self.turns == Turns::InOrder {
                next = plate;
            }
        }
        let plates = stack.decks.len();
        let mut found: Vec<Found> = stack.found.into_iter().flatten().collect();
        for plate in (1..=plates).filter(|plate| !settled.contains(plate)) {
            center(&mut found, plate, &floor);
        }
        Packed {
            spots: found.into_iter().map(|f| f.spot).collect(),
            plates,
            crowded,
            shortened,
            displaced,
        }
    }
}

/// Moves the parts of a plate to the middle of its room, as far as no blocked area is there
fn center(found: &mut [Found], plate: usize, floor: &Floor) {
    let on_it = |f: &&mut Found| f.spot.plate == plate && f.room.is_some();
    let rooms = found.iter_mut().filter(on_it).filter_map(|f| f.room);
    let by = floor.to_middle(&rooms.collect::<Vec<_>>());
    for f in found.iter_mut().filter(on_it) {
        f.spot.to = f.spot.to - by;
    }
}
