//! Which piece lies on which plate, and where

mod deck;
mod order;
mod pack;

use std::collections::BTreeMap;

use feruscad_kernel::{Affine, V2, v2, v3};
use feruscad_units::Length;

pub use order::{MoveReason, MovedPart, PartPlace};
pub(crate) use order::{Order, REPACK_HINT};

use crate::fault::{Fault, FaultCode, Result};
use crate::part::{Berth, Brim, Supports};
use crate::piece::Piece;
use crate::print::MOST_PLATES;
use crate::printer::PrintArea;
use deck::{Floor, Patch};
use pack::{Home, Obstacle, Packed, Parcel, WAYS};

/// How far supports may reach beyond the part that they hold, in mm
///
/// Two parts that both have them need 5.25 to 6 mm between each other with the usual settings of
/// OrcaSlicer 2.5.4, or it finds that their lines meet and refuses to slice
const REACH: f64 = 2.5;

/// Whether a piece lies on the bed as its part asks, or a quarter turn away from that
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    None,
    Quarter,
}

impl Turn {
    fn degrees(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Quarter => 90.0,
        }
    }
}

/// Where a piece lies: its plate, counting from 1, a turn around its origin, and then a move from
/// the middle of the bed
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub(crate) plate: usize,
    pub(crate) turn: Turn,
    pub(crate) to: V2,
}

impl Spot {
    /// The middle of the bed, for a piece that only has to be somewhere
    pub(crate) const MIDDLE: Self = Self {
        plate: 1,
        turn: Turn::None,
        to: V2 { x: 0.0, y: 0.0 },
    };

    /// Takes [`Piece::lying`] to its place on the plate, where x = y = 0 is the middle of the bed
    pub(crate) fn map(self) -> Affine {
        let to = v3(self.to.x, self.to.y, 0.0);
        Affine::turn_z(self.turn.degrees()).then(Affine::shift(to))
    }
}

/// A piece with its place
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Laid {
    /// Its number in the list of pieces that the plates were made for
    pub(crate) piece: usize,
    pub(crate) spot: Spot,
}

/// All pieces of a design on plates, each on one of them
///
/// No plate is empty, and the order on a plate is that of the files. It is the one of the pieces, unless
/// a layout was packed again. Pieces keep
/// 5 mm between them as far as their boxes tell, with the room for their brims and supports.
/// They keep off the margins and the blocked areas of the bed. A piece that has no room beside them
/// has a plate for itself, and reaches into them or over the edge
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plates {
    plates: Vec<Vec<Laid>>,
    /// Why a part may lie somewhere else than in the files before, by its name. One that is not here
    /// stayed where it was, or is new
    reasons: BTreeMap<String, MoveReason>,
}

impl Plates {
    /// Spreads pieces over as few plates as it finds
    ///
    /// `before` has the parts of an earlier version of the same files. They stay where they were
    /// while they have room there, or at least on their plates, because a saved OrcaSlicer project
    /// knows a part by its place in the list
    pub(crate) fn of(pieces: &[Piece], area: PrintArea, before: &Order) -> Result<Self> {
        if pieces.is_empty() {
            return Err(Fault::new(FaultCode::BadCount, "design", "it has no parts"));
        }
        let floor = Floor::from(area);
        let parcels: Vec<Parcel> = pieces.iter().map(|p| Parcel::of(p, &floor)).collect();
        let listing = before.listing(pieces);
        if before.is_empty() {
            return Self::laid_out(&pack_anew(&parcels, &floor), pieces, &listing);
        }
        let kept = |still| pack_after(&before.homes(pieces, &parcels, still), &floor);
        if let Some(packed) = kept(true) {
            let reason = |&(i, obstacle): &(usize, Obstacle)| {
                let reason = match obstacle {
                    Obstacle::Part(other) => {
                        MoveReason::NoRoomBeside(pieces[other].name.to_string())
                    }
                    Obstacle::Bed => MoveReason::OffTheBed,
                };
                (i, reason)
            };
            let displaced: Vec<_> = packed.displaced.iter().map(reason).collect();
            let plates = Self::laid_out(&packed, pieces, &listing)?;
            return Ok(plates.because(pieces, displaced));
        }
        let packed = kept(false).unwrap_or_else(|| pack_anew(&parcels, &floor));
        let all = (0..pieces.len()).map(|i| (i, MoveReason::LaidOutAgain));
        let plates = Self::laid_out(&packed, pieces, &listing)?;
        Ok(plates.because(pieces, all))
    }

    /// Packs only the pieces at `included`, keeping each [`Laid::piece`] as its index in `pieces`
    /// and compacting any plates left empty by omitted parts
    pub(crate) fn of_selected(
        pieces: &[Piece],
        included: &[usize],
        area: PrintArea,
    ) -> Result<Self> {
        if included.is_empty() {
            return Err(Fault::new(FaultCode::BadCount, "design", "it has no parts"));
        }
        let floor = Floor::from(area);
        let parcels: Vec<Parcel> = included
            .iter()
            .map(|&index| Parcel::of(&pieces[index], &floor))
            .collect();
        let packed = pack_anew(&parcels, &floor);
        if let Some(&crowded) = packed.crowded.first() {
            let subject = format!("part {}", pieces[included[crowded]].name);
            let plate = packed.spots[crowded].plate;
            let reason = format!("it has no room on plate {plate}, which the design puts it on");
            let fault = Fault::new(FaultCode::NoRoom, subject, reason);
            return Err(fault.hint("give it another plate, or none"));
        }
        let mut grouped = vec![Vec::new(); packed.plates];
        for (local, &piece) in included.iter().enumerate() {
            let spot = packed.spots[local];
            grouped[spot.plate - 1].push(Laid { piece, spot });
        }
        let mut plates = Vec::new();
        for mut on_plate in grouped {
            if on_plate.is_empty() {
                continue;
            }
            let plate_number = plates.len() + 1;
            for laid in &mut on_plate {
                laid.spot.plate = plate_number;
            }
            plates.push(on_plate);
        }
        if plates.len() > MOST_PLATES {
            let count = plates.len();
            let reason =
                format!("the layout uses {count} plates, and a project has up to {MOST_PLATES}");
            return Err(Fault::new(FaultCode::TooLarge, "design", reason));
        }
        Ok(Self {
            plates,
            reasons: BTreeMap::new(),
        })
    }

    /// Spreads pieces over plates again and keeps the place of each one in the list of the files from
    /// `before`. What the design puts somewhere stays there, and every other one may go anywhere
    pub(crate) fn repacked(pieces: &[Piece], area: PrintArea<'_>, before: &Order) -> Result<Self> {
        let floor = Floor::from(area);
        let listing = before.by_rank(pieces);
        let parcels: Vec<Parcel> = listing
            .iter()
            .map(|&i| Parcel::of(&pieces[i], &floor))
            .collect();
        // a part without a plate of its own goes no farther back than those before it in the list
        let mut least = 1;
        let free = parcels.iter().map(|p| {
            least = p.home.only().map_or(least, |plate| least.max(plate));
            let home = match p.home {
                Home::Anywhere => Home::From(least),
                home => home,
            };
            Parcel { home, ..p.clone() }
        });
        // the plates from before surely go with the list, if they still have room
        let old = listing.iter().zip(&parcels).map(|(&i, p)| {
            let home = match (p.home, before.plate_of(&pieces[i])) {
                (Home::Anywhere, Some(plate)) => Home::On(plate),
                (Home::Anywhere, None) => Home::From(before.last_plate()),
                (home, _) => home,
            };
            Parcel { home, ..p.clone() }
        });
        let is_listed = |p: &Packed| p.spots.is_sorted_by_key(|spot| spot.plate);
        let found = [free.collect::<Vec<_>>(), old.collect()]
            .iter()
            .filter_map(|parcels| pack_with(parcels, &floor, is_listed))
            .min_by_key(|p| (p.plates, p.shortened));
        let Some(mut packed) = found else {
            let reason = "no layout has room for all parts and keeps the place of each one in the list of the files, with the plates and spots that the design chooses";
            let fault = Fault::new(FaultCode::OrderChanged, "design", reason);
            let hint = "leave out plates and spots, or export anew if no OrcaSlicer project uses the files";
            return Err(fault.hint(hint));
        };
        // back to the order of the design
        let mut spots = vec![Spot::MIDDLE; pieces.len()];
        for (&i, &spot) in listing.iter().zip(&packed.spots) {
            spots[i] = spot;
        }
        packed.spots = spots;
        let all = (0..pieces.len()).map(|i| (i, MoveReason::PackedAgain));
        let plates = Self::laid_out(&packed, pieces, &listing)?;
        Ok(plates.because(pieces, all))
    }

    /// The same with why each of these pieces may have moved. One with a spot in the design goes
    /// there whatever else happens
    fn because(
        self,
        pieces: &[Piece],
        moved: impl IntoIterator<Item = (usize, MoveReason)>,
    ) -> Self {
        let chosen = pieces.iter().enumerate();
        let chosen = chosen.filter(|(_, piece)| matches!(piece.options.berth, Berth::At { .. }));
        let chosen = chosen.map(|(i, _)| (i, MoveReason::Design));
        let all = moved.into_iter().chain(chosen);
        Self {
            reasons: all
                .map(|(i, reason)| (pieces[i].name.to_string(), reason))
                .collect(),
            ..self
        }
    }

    /// Why a part lies somewhere else than in the files before. None for one that stayed or is new
    pub(crate) fn reason(&self, part: &str) -> Option<&MoveReason> {
        self.reasons.get(part)
    }

    /// The plates of a layout, unless it is one that no project can have. `listing` has the pieces in
    /// the order of the files
    fn laid_out(packed: &Packed, pieces: &[Piece], listing: &[usize]) -> Result<Self> {
        if packed.plates > MOST_PLATES {
            let count = packed.plates;
            let reason =
                format!("the layout uses {count} plates, and a project has up to {MOST_PLATES}");
            return Err(Fault::new(FaultCode::TooLarge, "design", reason));
        }
        if let Some(&crowded) = packed.crowded.first() {
            let subject = format!("part {}", pieces[crowded].name);
            let plate = packed.spots[crowded].plate;
            let reason = format!("it has no room on plate {plate}, which the design puts it on");
            let fault = Fault::new(FaultCode::NoRoom, subject, reason);
            return Err(fault.hint("give it another plate, or none"));
        }
        let mut plates = vec![Vec::new(); packed.plates];
        for &piece in listing {
            let spot = packed.spots[piece];
            plates[spot.plate - 1].push(Laid { piece, spot });
        }
        if let Some(empty) = plates.iter().position(Vec::is_empty) {
            let subject = format!("plate {}", empty + 1);
            let reason = "it has no parts, and a later plate has some";
            return Err(Fault::new(FaultCode::BadCount, subject, reason));
        }
        Ok(Self {
            plates,
            reasons: BTreeMap::new(),
        })
    }

    /// The pieces on each plate, from the first one on
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = &[Laid]> {
        self.plates.iter().map(Vec::as_slice)
    }
}

/// The layout that takes the fewest plates, after the one that crowds the fewest parts,
/// breaking ties toward full brims and support margins
fn pack_anew(parcels: &[Parcel], floor: &Floor) -> Packed {
    let [first, rest @ ..] = WAYS;
    rest.iter()
        .fold(first.pack(parcels, floor.clone()), |best, way| {
            let next = way.pack(parcels, floor.clone());
            let rank = |p: &Packed| (p.crowded.len(), p.plates, p.shortened);
            if rank(&next) < rank(&best) {
                next
            } else {
                best
            }
        })
}

/// The layout with the fewest plates. None when a part has no room, or a plate no part
fn pack_after(parcels: &[Parcel], floor: &Floor) -> Option<Packed> {
    pack_with(parcels, floor, |_| true)
}

/// The same among the layouts that are good for something else too
fn pack_with(
    parcels: &[Parcel],
    floor: &Floor,
    is_good: impl Fn(&Packed) -> bool,
) -> Option<Packed> {
    let mut best: Option<Packed> = None;
    for way in WAYS {
        let next = way.pack(parcels, floor.clone());
        let is_better = best
            .as_ref()
            .is_none_or(|b| (next.plates, next.shortened) < (b.plates, b.shortened));
        if next.crowded.is_empty() && !next.has_gap() && is_better && is_good(&next) {
            best = Some(next);
        }
    }
    best
}

impl Parcel {
    /// The room for a piece as it lies on the bed, and after a quarter turn. Its supports and its
    /// brim are in it, as far as there is room inside of the margins and beside the blocked areas
    fn of(piece: &Piece, floor: &Floor) -> Self {
        let b = piece.lying.bounds();
        let turns = [
            (Turn::None, v2(b.low.x, b.low.y), v2(b.high.x, b.high.y)),
            (
                Turn::Quarter,
                v2(-b.high.y, b.low.x),
                v2(-b.low.y, b.high.x),
            ),
        ];
        // a brim ends where the next part, its brim or the edge of the bed begins, and would hold
        // less than it should
        let brim = match piece.options.brim {
            Some(Brim::Width(wide)) => wide,
            Some(Brim::Auto | Brim::On | Brim::Off) | None => Length::mm(0.0),
        };
        let supports = match piece.options.supports {
            Some(Supports::Everywhere | Supports::FromBed) => REACH,
            Some(Supports::Off) | None => 0.0,
        };
        let around = brim.in_mm().max(supports);
        Self {
            home: match piece.options.berth {
                Berth::Anywhere => Home::Anywhere,
                Berth::On(plate) => Home::On(plate),
                Berth::At { plate, spot } => Home::At(Spot {
                    plate,
                    turn: Turn::None,
                    to: spot.into(),
                }),
            },
            shapes: turns.map(|(turn, low, high)| {
                let more = floor.reach(high - low, around);
                let clipped = around > 0.0
                    && (more.x < around - pack::SLACK || more.y < around - pack::SLACK);
                pack::Shape {
                    turn,
                    patch: Patch {
                        low: low - more,
                        high: high + more,
                    },
                    clipped,
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests;
