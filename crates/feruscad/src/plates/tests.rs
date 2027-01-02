use std::fs;
use std::path::Path;

use feruscad_kernel::{Bounds, v3};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{Order, Plates};
use crate::fault::{FaultCode, Result};
use crate::piece::Piece;
use crate::printer::{PrintArea, SPACING};
use crate::{
    BedEdges, BedMargin, BlockedArea, Brim, Design, Move, Part, Point3, Printer, Solid, Supports,
    mm,
};

/// A block with a corner where parts of a model often have one
fn block(x: f64, y: f64) -> Solid {
    let s = Solid::block(mm(x), mm(y), mm(2.0), Point3::ORIGIN).unwrap();
    s.moved((mm(x / 2.0), mm(y / 2.0), mm(1.0))).unwrap()
}

/// A flat part with the corner of its box at the origin
fn part(name: &str, x: f64, y: f64) -> Part {
    Part::new(name, &block(x, y)).unwrap()
}

fn pieces(parts: Vec<Part>) -> Vec<Piece> {
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![]);
    let set = design.unwrap().piece_set();
    assert!(set.answers.is_empty());
    set.pieces
}

/// Flat blocks named `p0`, `p1` and so on, away from the origin
pub(super) fn blocks(sizes: &[(f64, f64)]) -> Vec<Piece> {
    let parts = sizes.iter().enumerate().map(|(i, &(x, y))| {
        let aside = Move::from((mm(7.0), mm(-9.0), mm(1.0)));
        Part::new(&format!("p{i}"), &block(x, y).moved(aside).unwrap()).unwrap()
    });
    pieces(parts.collect())
}

/// The plates for a bed of 256 x 256 mm
fn plates(pieces: &[Piece], before: &Order) -> Result<Plates> {
    Plates::of(pieces, Printer::unmeasured().area(), before)
}

pub(super) fn fresh(pieces: &[Piece]) -> Plates {
    plates(pieces, &Order::default()).unwrap()
}

/// The boxes of the parts of one plate, as they lie on it
fn boxes(pieces: &[Piece], plates: &Plates, plate: usize) -> Vec<Bounds> {
    let on_it = plates.iter().nth(plate - 1).unwrap();
    let placed = on_it.iter().map(|l| {
        assert_eq!(l.spot.plate, plate);
        pieces[l.piece].lying.moved(l.spot.map()).unwrap().bounds()
    });
    placed.collect()
}

/// The room between two boxes, seen from above
fn gap(a: &Bounds, b: &Bounds) -> f64 {
    let x = (a.low.x - b.high.x).max(b.low.x - a.high.x);
    let y = (a.low.y - b.high.y).max(b.low.y - a.high.y);
    x.max(y)
}

/// The plates as text, such as `p0 p1 / p2+90`, after checks that no part leaves the bed or comes
/// close to another
fn layout(pieces: &[Piece], before: &Order) -> String {
    let plates = plates(pieces, before).unwrap();
    let text = plates.iter().enumerate().map(|(i, on_it)| {
        let boxes = boxes(pieces, &plates, i + 1);
        for (i, b) in boxes.iter().enumerate() {
            assert!(b.low.x.min(b.low.y) >= -128.0 - 1e-5);
            assert!(b.high.x.max(b.high.y) <= 128.0 + 1e-5);
            assert!(boxes[..i].iter().all(|a| gap(a, b) >= SPACING - 1e-5));
        }
        let names = on_it.iter().map(|l| {
            let turn = match l.spot.turn {
                super::Turn::None => "",
                super::Turn::Quarter => "+90",
            };
            format!("{}{turn}", pieces[l.piece].name)
        });
        names.collect::<Vec<_>>().join(" ")
    });
    text.collect::<Vec<_>>().join(" / ")
}

/// The order that a folder has from a list of parts
fn read(parts: Value) -> Result<Order> {
    let folder = TempDir::new().unwrap();
    let order = json!({"format": "kit-part-order", "version": 1, "parts": parts});
    fs::write(folder.path().join("part-order.json"), order.to_string()).unwrap();
    Order::read(folder.path()).map(|order| order.expect("the list is there"))
}

/// Parts with their plates from before, and no places
fn on_plates(parts: &[(&str, usize)]) -> Order {
    let known = |(id, plate): &(&str, usize)| json!({"id": id, "plate": plate, "place": null});
    read(parts.iter().map(known).collect()).unwrap()
}

#[test]
fn parts_share_plates_and_turn_or_trade_places_only_when_that_saves_one() {
    for (sizes, wanted) in [
        (&[(120.0, 120.0); 4][..], "p0 p1 p2 p3"),
        // 100, 100 and 40 mm deep with 5 mm between are 250 mm, but the last one stands across
        (
            &[(250.0, 100.0), (250.0, 100.0), (40.0, 250.0)],
            "p0 p1 p2+90",
        ),
        // a turn that saves nothing does not happen
        (&[(250.0, 220.0), (40.0, 250.0)], "p0 / p1"),
        // the last one has room on the first plate too, but there it would come between the others
        // in the list
        (
            &[(200.0, 200.0), (200.0, 200.0), (20.0, 20.0)],
            "p0 / p1 p2",
        ),
        // that would take a third plate here
        (
            &[(250.0, 150.0), (250.0, 200.0), (250.0, 100.0)],
            "p0 p2 / p1",
        ),
        // and here too, since the two small ones would share the first plate
        (
            &[(250.0, 70.0), (250.0, 70.0), (250.0, 181.0), (250.0, 181.0)],
            "p0 p2 / p1 p3",
        ),
        // exactly the bed
        (&[(256.0, 256.0), (10.0, 10.0)], "p0 / p1"),
    ] {
        assert_eq!(layout(&blocks(sizes), &Order::default()), wanted);
    }
}

#[test]
fn a_part_that_is_too_large_has_a_plate_for_itself() {
    let on_each = |parts: Vec<Part>| -> Vec<Vec<usize>> {
        let plates = fresh(&pieces(parts));
        let numbers = plates.iter().map(|on_it| on_it.iter().map(|l| l.piece));
        numbers.map(Iterator::collect).collect()
    };
    let (wide, small) = (part("wide", 300.0, 10.0), part("small", 10.0, 10.0));
    assert_eq!(on_each(vec![wide.clone(), small.clone()]), [[0], [1]]);
    // it hangs over on both sides alike
    let plates = fresh(&blocks(&[(300.0, 10.0), (10.0, 10.0)]));
    assert_eq!(plates.iter().next().unwrap()[0].spot.to.x, -157.0);
    // it takes the plate that another part leaves empty, so that the check of the bed can tell
    let last = part("last", 10.0, 10.0).with_plate(3).unwrap();
    assert_eq!(
        on_each(vec![wide.clone(), small.clone(), last]),
        [[0], [1], [2]]
    );
    let second = small.with_plate(2).unwrap();
    assert_eq!(on_each(vec![wide, second]), [[0], [1]]);
}

#[test]
fn every_brim_that_a_part_asks_for_has_room_for_its_width() {
    let brims = [
        ("a", Brim::Width(mm(5.0))),
        ("b", Brim::Width(mm(20.0))),
        ("c", Brim::Auto),
        ("d", Brim::Width(mm(2.0))),
    ];
    let parts = brims.map(|(name, brim)| part(name, 40.0, 40.0).with_brim(brim).unwrap());
    let pieces = pieces(parts.to_vec());
    let plates = fresh(&pieces);
    assert_eq!(plates.iter().len(), 1);
    let boxes = boxes(&pieces, &plates, 1);
    let wide: [f64; 4] = [5.0, 20.0, 0.0, 2.0];
    for i in 0..4 {
        for j in 0..i {
            let gap = gap(&boxes[i], &boxes[j]);
            assert!(gap >= (wide[i] + wide[j]).max(SPACING) - 1e-5);
        }
    }
    // side by side, there is no more than `SPACING` between the brims
    assert!(gap(&boxes[0], &boxes[1]) < 30.0 + 1e-5);
}

#[test]
fn no_brim_ends_at_the_edge_of_the_bed_while_another_plate_has_room_for_it() {
    // two of them with their brims take 260 mm, and the bed has 256. Two of 80 mm take 245
    for (size, count) in [(90.0, 2), (80.0, 1)] {
        let parts = ["a", "b"].map(|name| {
            let brim = Brim::Width(mm(20.0));
            part(name, size, size).with_brim(brim).unwrap()
        });
        let pieces = pieces(parts.to_vec());
        let plates = fresh(&pieces);
        assert_eq!(plates.iter().len(), count);
        for b in (1..=count).flat_map(|plate| boxes(&pieces, &plates, plate)) {
            assert!(b.low.x.min(b.low.y) >= 20.0 - 128.0 - 1e-5);
            assert!(b.high.x.max(b.high.y) <= 128.0 - 20.0 + 1e-5);
        }
    }
}

#[test]
fn parts_with_supports_get_more_room_as_far_as_the_bed_has_it() {
    let made = |name, supports| part(name, 40.0, 40.0).with_supports(supports).unwrap();
    let first = |parts: Vec<Part>, before: &Order| {
        let plates = plates(&pieces(parts), before).unwrap();
        let spots = plates.iter().next().unwrap().iter().map(|l| l.spot.to);
        spots.collect::<Vec<_>>()
    };
    let three = vec![
        made("a", Supports::Everywhere),
        made("b", Supports::FromBed),
        made("c", Supports::Off),
    ];
    let at = first(three, &Order::default());
    // 10 mm between two of them, and 7.5 mm beside one
    assert!((at[1].x - at[0].x - 50.0).abs() < 1e-3);
    assert!((at[2].x - at[1].x - 47.5).abs() < 1e-3);
    // one of the size of the bed still lies in its middle
    let whole = Solid::block(mm(256.0), mm(253.0), mm(2.0), Point3::ORIGIN).unwrap();
    let whole = Part::new("whole", &whole)
        .unwrap()
        .with_supports(Supports::Everywhere)
        .unwrap();
    let at = first(vec![whole], &Order::default())[0];
    assert!(at.x.abs() < 1e-3 && at.y.abs() < 1e-3);
    // files from before the part asked for supports have it too close to the next one, so one of
    // them moves
    let before = json!([
        {"id": "a", "plate": 1, "place": {"turn": 0.0, "x": -40.0, "y": 0.0}},
        {"id": "b", "plate": 1, "place": {"turn": 0.0, "x": 5.0, "y": 0.0}},
    ]);
    let two = ["a", "b"].map(|name| made(name, Supports::Everywhere));
    let at = first(two.to_vec(), &read(before).unwrap());
    let apart = at[1] - at[0];
    assert_eq!(at[0].x, -40.0);
    assert!(apart.x.abs().max(apart.y.abs()) >= 50.0 - 1e-3);
}

#[test]
fn parts_stay_on_the_plates_of_the_earlier_files_as_long_as_they_fit() {
    // two and two, though all four would fit on one plate
    let before = on_plates(&[("p0", 1), ("p1", 1), ("p2", 2)]);
    let four = blocks(&[(120.0, 120.0); 4]);
    assert_eq!(layout(&four, &before), "p0 p1 / p2 p3");
    // 130 mm no longer fit on one plate. So the layout starts over
    let wide = blocks(&[
        (130.0, 130.0),
        (130.0, 130.0),
        (100.0, 100.0),
        (100.0, 100.0),
    ]);
    assert_eq!(layout(&wide, &before), "p0 / p1 p2 p3");
    // a new part goes behind the old ones: on the last plate, or on a new one, but never on the
    // first
    let old = on_plates(&[("p0", 1), ("p1", 2)]);
    let last = blocks(&[(100.0, 100.0), (250.0, 200.0), (40.0, 40.0)]);
    assert_eq!(layout(&last, &old), "p0 / p1 p2");
    let new = blocks(&[(100.0, 100.0), (250.0, 250.0), (100.0, 100.0)]);
    assert_eq!(layout(&new, &old), "p0 / p1 / p2");
}

/// The next numbers of a row that looks random
fn next_size(seed: &mut u64, least: f64, steps: u64) -> (f64, f64) {
    let mut next = || {
        *seed = (*seed * 48271) % 2_147_483_647;
        least + (*seed % steps) as f64 / 10.0
    };
    (next(), next())
}

#[test]
fn the_same_parts_keep_their_places_and_more_at_the_end_never_change_the_order() {
    let mut seed = 11;
    let after = |sizes: &[(f64, f64)], before: &Order| {
        let pieces = blocks(sizes);
        let plates = plates(&pieces, before).unwrap();
        let order = Order::of(&plates, &pieces);
        (plates, order)
    };
    for round in 0..100 {
        let count = 4 + round % 7;
        let sizes: Vec<_> = (0..count)
            .map(|_| next_size(&mut seed, 10.0, 2200))
            .collect();
        let few = &sizes[..count - 2];
        let (first, before) = after(few, &Order::default());
        assert_eq!(after(few, &before).0, first);
        // a part that shrinks moves no other
        let mut less = few.to_vec();
        less[1].0 *= 0.95;
        assert_eq!(after(&less, &before).0, first);
        let (more, now) = after(&sizes, &before);
        before.followed_by(now.clone(), Path::new("out")).unwrap();
        assert_eq!(after(&sizes, &now).0, more);
    }
}

#[test]
fn a_design_may_choose_plates_that_have_room() {
    let on = |name, plate| part(name, 20.0, 20.0).with_plate(plate).unwrap();
    let mut parts = vec![part("a", 20.0, 20.0), on("b", 2), part("c", 20.0, 20.0)];
    let none = Order::default();
    assert_eq!(layout(&pieces(parts.clone()), &none), "a c / b");
    parts.push(part("d", 256.0, 256.0).with_plate(2).unwrap());
    let refused = plates(&pieces(parts), &none).unwrap_err();
    assert_eq!(
        (refused.code, refused.subject.as_str()),
        (FaultCode::NoRoom, "part d")
    );
    assert_eq!(
        refused.reason,
        "it has no room on plate 2, which the design puts it on"
    );
    let far = pieces(vec![on("a", 1), on("b", 3)]);
    let refused = plates(&far, &none).unwrap_err();
    assert_eq!(
        (refused.code, refused.subject.as_str()),
        (FaultCode::BadCount, "plate 2")
    );
}

#[test]
fn a_project_has_so_many_plates() {
    let large = |count| blocks(&vec![(200.0, 200.0); count]);
    assert_eq!(fresh(&large(36)).iter().len(), 36);
    let refused = plates(&large(37), &Order::default()).unwrap_err();
    assert_eq!(refused.code, FaultCode::TooLarge);
    assert_eq!(
        refused.reason,
        "the layout uses 37 plates, and a project has up to 36"
    );
    let none = plates(&[], &Order::default()).unwrap_err();
    assert_eq!(none.code, FaultCode::BadCount);
}

#[test]
fn random_parts_never_meet_and_few_plates_have_to_do() {
    let mut seed = 7;
    for round in 0..60 {
        let count = 5 + round % 20;
        let sizes: Vec<_> = (0..count)
            .map(|_| next_size(&mut seed, 5.0, 1500))
            .collect();
        let area: f64 = sizes
            .iter()
            .map(|(x, y)| (x + SPACING) * (y + SPACING))
            .sum();
        let found = layout(&blocks(&sizes), &Order::default());
        let least = area / (261.0 * 261.0);
        let most = least.ceil() + 1.0 + (least / 3.0).floor();
        assert!(found.split(" / ").count() as f64 <= most, "{found}");
    }
}

#[test]
fn an_order_that_this_program_never_wrote_is_refused() {
    let place = |turn: f64, x: f64| json!([{"id": "a", "plate": 1, "place": {"turn": turn, "x": x, "y": 0.0}}]);
    let on = |plate: usize| json!([{"id": "a", "plate": plate, "place": null}]);
    for good in [place(90.0, 1_000_000.0), on(1), on(36), json!([])] {
        assert_eq!(read(good.clone()).unwrap().is_empty(), good == json!([]));
    }
    for bad in [
        place(45.0, 0.0),
        place(0.0, 1_000_000.1),
        on(0),
        on(37),
        json!([{"id": "a"}]),
        json!({}),
    ] {
        assert_eq!(read(bad).unwrap_err().code, FaultCode::NotOurs);
    }
    let folder = TempDir::new().unwrap();
    assert_eq!(Order::read(folder.path()).unwrap(), None);
    assert_eq!(read(json!([])).unwrap(), Order::default());
    let other = json!({"format": "other", "version": 1, "parts": []}).to_string();
    let newer = json!({"format": "kit-part-order", "version": 2, "parts": []}).to_string();
    let far = json!({"plates": [{"number": 37, "parts": ["a"]}]}).to_string();
    for (file, text) in [
        ("part-order.json", other.as_str()),
        ("part-order.json", &newer),
        ("part-order.json", "{"),
        ("parts.json", &far),
        ("parts.json", "{}"),
    ] {
        let folder = TempDir::new().unwrap();
        fs::write(folder.path().join(file), text).unwrap();
        let refused = Order::read(folder.path()).unwrap_err();
        assert_eq!(refused.code, FaultCode::NotOurs);
        assert!(refused.subject.ends_with(file));
    }
}

/// The place of each part as its plate, its turn and how far its origin is from the middle of the bed
fn places(pieces: &[Piece], before: &Order) -> Vec<(usize, super::Turn, f64, f64)> {
    let plates = plates(pieces, before).unwrap();
    let mut all: Vec<_> = plates.iter().flatten().collect();
    all.sort_by_key(|l| l.piece);
    let place = |l: &super::Laid| (l.spot.plate, l.spot.turn, l.spot.to.x, l.spot.to.y);
    all.into_iter().map(place).collect()
}

#[test]
fn a_design_may_choose_the_place_of_a_part() {
    let on = |name, x, y| {
        let part = part(name, 20.0, 20.0);
        part.with_spot(1, (mm(x), mm(y))).unwrap()
    };
    let none = Order::default();
    let still = super::Turn::None;
    let second = part("b", 20.0, 20.0).with_plate(2).unwrap();
    let three = pieces(vec![part("a", 20.0, 20.0), second, on("c", -128.0, -128.0)]);
    // the first one goes around the last one, although that comes later
    assert_eq!(layout(&three, &none), "a c / b");
    let found = places(&three, &none);
    assert_eq!(found[2], (1, still, -128.0, -128.0));
    assert!(found[0].2 > -109.0);

    // no turn and no move, however little room there is, and not for another plate either
    let close = pieces(vec![
        on("a", 0.0, 0.0),
        on("b", 20.5, 0.0),
        on("c", 120.0, 0.0),
    ]);
    let there = [(0.0, 0.0), (20.5, 0.0), (120.0, 0.0)].map(|(x, y)| (1, still, x, y));
    assert_eq!(places(&close, &none), there);

    // a place of the design wins over the one that the files had, and one that is gone leaves it
    let before = read(json!([
        {"id": "a", "plate": 1, "place": {"turn": 0.0, "x": -50.0, "y": 10.0}},
        {"id": "b", "plate": 1, "place": {"turn": 90.0, "x": 50.0, "y": 10.0}},
    ]))
    .unwrap();
    let plain = || part("b", 20.0, 20.0);
    let two = |a: Part| pieces(vec![a, plain()]);
    let turned = (1, super::Turn::Quarter, 50.0, 10.0);
    let old = places(&two(part("a", 20.0, 20.0)), &before);
    assert_eq!(old, [(1, still, -50.0, 10.0), turned]);
    let new = places(&two(on("a", -80.0, 30.0)), &before);
    assert_eq!(new, [(1, still, -80.0, 30.0), turned]);
    // what was there makes room
    let new = places(&two(on("a", 30.0, 10.0)), &before);
    assert_eq!(new[0], (1, still, 30.0, 10.0));
    assert_ne!(new[1], turned);
}

#[test]
fn a_spot_has_a_plate_and_is_within_reach() {
    let small = part("a", 20.0, 20.0);
    let said = |x: f64, plate: usize| {
        let refused = small.with_spot(plate, (mm(x), mm(0.0))).unwrap_err();
        assert_eq!(refused.subject, "part a");
        (refused.code, refused.reason.clone())
    };
    for x in [f64::NAN, f64::INFINITY, 1e9] {
        assert_eq!(
            said(x, 1),
            (FaultCode::OutOfRange, "its spot is out of reach".into())
        );
    }
    let (code, reason) = said(0.0, 37);
    assert_eq!(code, FaultCode::OutOfRange);
    assert_eq!(reason, "plates go from 1 to 36, and not to 37");
    // a later wish for a plate alone gives the spot up
    let free = small.with_spot(1, (mm(50.0), mm(50.0))).unwrap();
    let free = pieces(vec![free.with_plate(1).unwrap()]);
    let middle = (1, super::Turn::None, -10.0, -10.0);
    assert_eq!(places(&free, &Order::default()), [middle]);
}

/// A printer with a bed of 256 x 256 mm that keeps so much free on the left, right, front and back
fn inside(margins: [f64; 4]) -> Printer {
    let [left, right, front, back] = margins.map(mm);
    let margin = BedMargin::edges(BedEdges {
        left,
        right,
        front,
        back,
    });
    let printer = Printer::unmeasured().with_bed_margin(margin.unwrap());
    printer.unwrap()
}

/// The box around everything on a plate
fn whole(all: &[Bounds]) -> Bounds {
    let mut all = all.iter().copied();
    let first = all.next().unwrap();
    all.fold(first, |a, b| Bounds {
        low: v3(a.low.x.min(b.low.x), a.low.y.min(b.low.y), 0.0),
        high: v3(a.high.x.max(b.high.x), a.high.y.max(b.high.y), 0.0),
    })
}

fn assert_box(b: Bounds, low: [f64; 2], high: [f64; 2]) {
    let off = [
        b.low.x - low[0],
        b.low.y - low[1],
        b.high.x - high[0],
        b.high.y - high[1],
    ];
    assert!(off.iter().all(|x| x.abs() < 1e-5), "{b:?}");
}

#[test]
fn parts_keep_off_the_margins_and_go_to_the_middle_of_what_is_left() {
    let none = Order::default();
    let laid = |sizes: &[(f64, f64)], margins: [f64; 4]| -> Vec<Bounds> {
        let pieces = blocks(sizes);
        let plates = Plates::of(&pieces, inside(margins).area(), &none).unwrap();
        let on_each = (1..=plates.iter().len()).map(|n| whole(&boxes(&pieces, &plates, n)));
        on_each.collect()
    };
    // 2 x 110.5 and 5 mm between them are 226 mm, which is all that 15 mm on each side leave
    let four = [(110.5, 110.5); 4];
    let all = laid(&four, [15.0; 4]);
    assert_eq!(all.len(), 1);
    assert_box(all[0], [-113.0, -113.0], [113.0, 113.0]);
    // a tenth more needs another plate, and none without the margin
    let more = [(110.6, 110.6); 4];
    assert_eq!(laid(&more, [15.0; 4]).len(), 4);
    assert_eq!(laid(&more, [0.0; 4]).len(), 1);

    // from -108 to 118 along x, and from -103 to 118 along y
    let edges = [20.0, 10.0, 25.0, 10.0];
    let all = laid(&[(226.0, 221.0)], edges);
    assert_box(all[0], [-108.0, -103.0], [118.0, 118.0]);
    let all = laid(&[(30.0, 10.0)], edges);
    assert_box(all[0], [5.0 - 15.0, 7.5 - 5.0], [5.0 + 15.0, 7.5 + 5.0]);
    // it only fits after a turn
    let all = laid(&[(221.0, 226.0)], edges);
    assert_box(all[0], [-108.0, -103.0], [118.0, 118.0]);
    // too large for the room, so it hangs over on both sides alike
    let all = laid(&[(240.0, 20.0)], edges);
    assert_box(all[0], [5.0 - 120.0, 7.5 - 10.0], [5.0 + 120.0, 7.5 + 10.0]);
}

#[test]
fn brims_and_supports_keep_off_the_margins_too() {
    let printer = inside([20.0, 10.0, 25.0, 10.0]);
    let brim = |name| {
        let part = part(name, 100.0, 40.0).with_brim(Brim::Width(mm(8.0)));
        part.unwrap()
    };
    let supported = part("c", 100.0, 40.0)
        .with_supports(Supports::Everywhere)
        .unwrap();
    let pieces = pieces(vec![brim("a"), brim("b"), supported]);
    let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
    for plate in 1..=plates.iter().len() {
        let laid = plates.iter().nth(plate - 1).unwrap();
        for (l, b) in laid.iter().zip(boxes(&pieces, &plates, plate)) {
            let around = [8.0, 8.0, 2.5][l.piece] - 1e-5;
            assert!(b.low.x - around >= -108.0 && b.high.x + around <= 118.0);
            assert!(b.low.y - around >= -103.0 && b.high.y + around <= 118.0);
        }
    }
}

#[test]
fn random_parts_never_reach_into_a_margin_and_no_margin_changes_no_bit() {
    let mut seed = 23;
    for round in 0..60 {
        let count = 3 + round % 9;
        let sizes: Vec<_> = (0..count)
            .map(|_| next_size(&mut seed, 5.0, 1500))
            .collect();
        let pieces = blocks(&sizes);
        let fresh = fresh(&pieces);
        let zero = Plates::of(&pieces, inside([0.0; 4]).area(), &Order::default()).unwrap();
        for (a, b) in fresh.iter().flatten().zip(zero.iter().flatten()) {
            assert_eq!(a, b);
            assert_eq!(a.spot.to.x.to_bits(), b.spot.to.x.to_bits());
            assert_eq!(a.spot.to.y.to_bits(), b.spot.to.y.to_bits());
        }
        let edges = [3.0, 40.0, 17.0, 0.5];
        let plates = Plates::of(&pieces, inside(edges).area(), &Order::default()).unwrap();
        for plate in 1..=plates.iter().len() {
            let all = boxes(&pieces, &plates, plate);
            for (i, b) in all.iter().enumerate() {
                assert!(b.low.x >= -125.0 - 1e-5 && b.high.x <= 88.0 + 1e-5);
                assert!(b.low.y >= -111.0 - 1e-5 && b.high.y <= 127.5 + 1e-5);
                assert!(all[..i].iter().all(|a| gap(a, b) >= SPACING - 1e-5));
            }
        }
    }
}

/// The plates of a layout that was packed again, by the names of the parts
fn repacked(pieces: &[Piece], area: PrintArea<'_>, before: &Order) -> Result<Vec<Vec<String>>> {
    let plates = Plates::repacked(pieces, area, before)?;
    let names = plates.iter().map(|on_it| {
        let names = on_it.iter().map(|l| pieces[l.piece].name.to_string());
        names.collect()
    });
    Ok(names.collect())
}

#[test]
fn a_layout_that_is_packed_again_keeps_the_list_and_not_the_plates() {
    let printer = Printer::unmeasured();
    let bed = printer.area();
    let four = blocks(&[(120.0, 120.0); 4]);
    // the list has another order than the design, and two plates though one is enough
    let before = on_plates(&[("p2", 1), ("p0", 1), ("p1", 2)]);
    let all = repacked(&four, bed, &before).unwrap();
    assert_eq!(all, [["p2", "p0", "p1", "p3"]]);
    // with a margin only one fits on each
    let all = repacked(&four, inside([15.0; 4]).area(), &before).unwrap();
    assert_eq!(all, [["p2"], ["p0"], ["p1"], ["p3"]]);

    // a part that is gone may only be the last one
    let gone = on_plates(&[("p0", 1), ("p1", 1), ("p9", 2)]);
    let two = blocks(&[(50.0, 50.0); 2]);
    assert_eq!(repacked(&two, bed, &gone).unwrap(), [["p0", "p1"]]);
    let plates = Plates::repacked(&two, bed, &gone).unwrap();
    let now = gone.repacked_by(Order::of(&plates, &two), &[0, 1], Path::new("out"));
    assert_eq!(now.unwrap().ids(), ["p0", "p1", "p9"]);

    // plates that the design chooses against the list leave no layout
    let on = |name, plate| part(name, 20.0, 20.0).with_plate(plate).unwrap();
    let swapped = pieces(vec![on("a", 2), on("b", 1)]);
    let refused = repacked(&swapped, bed, &on_plates(&[("a", 1), ("b", 2)])).unwrap_err();
    assert_eq!(refused.code, FaultCode::OrderChanged);
}

/// A bed of 256 x 256 mm with rectangles that nothing may print on, each from the first to the second
/// distance along x and along y, from its front left corner
fn blocking(areas: &[[[f64; 2]; 2]]) -> Printer {
    let areas = areas
        .iter()
        .map(|[x, y]| BlockedArea::new(x.map(mm), y.map(mm)).unwrap());
    Printer::unmeasured().with_blocked_areas(areas).unwrap()
}

/// The boxes on each plate as `[x, y]` from the front left corner of the bed, after checks that every
/// part is on the bed, beside the areas and away from the others. `around` is what each one needs free
fn beside(
    pieces: &[Piece],
    plates: &Plates,
    areas: &[[[f64; 2]; 2]],
    around: f64,
) -> Vec<Vec<[[f64; 2]; 2]>> {
    let on_plate = |plate: usize| {
        let all = boxes(pieces, plates, plate);
        for (i, b) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|a| gap(a, b) >= SPACING - 1e-5));
        }
        let from_corner = |b: &Bounds| {
            let own = [
                [b.low.x + 128.0, b.high.x + 128.0],
                [b.low.y + 128.0, b.high.y + 128.0],
            ];
            for [low, high] in own {
                assert!(low >= around - 1e-5 && high <= 256.0 - around + 1e-5);
            }
            for area in areas {
                let apart = [0, 1].map(|k| (own[k][0] - area[k][1]).max(area[k][0] - own[k][1]));
                assert!(
                    apart[0].max(apart[1]) >= around - 1e-5,
                    "{own:?} reaches into {area:?}"
                );
            }
            own
        };
        all.iter().map(from_corner).collect()
    };
    (1..=plates.iter().len()).map(on_plate).collect()
}

fn assert_near(found: [[f64; 2]; 2], wanted: [[f64; 2]; 2]) {
    let pairs = found.iter().flatten().zip(wanted.iter().flatten());
    assert!(
        pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-4),
        "{found:?} and not {wanted:?}"
    );
}

#[test]
fn a_part_lies_right_beside_a_blocked_area_on_every_side() {
    let none = Order::default();
    // the area, and the largest part beside it with its only place
    for (area, size, wanted) in [
        (
            [[0.0, 18.0], [0.0, 28.0]],
            (238.0, 256.0),
            [[18.0, 256.0], [0.0, 256.0]],
        ),
        (
            [[0.0, 18.0], [0.0, 28.0]],
            (256.0, 228.0),
            [[0.0, 256.0], [28.0, 256.0]],
        ),
        (
            [[238.0, 256.0], [0.0, 28.0]],
            (238.0, 256.0),
            [[0.0, 238.0], [0.0, 256.0]],
        ),
        (
            [[238.0, 256.0], [0.0, 28.0]],
            (256.0, 228.0),
            [[0.0, 256.0], [28.0, 256.0]],
        ),
        (
            [[0.0, 18.0], [228.0, 256.0]],
            (238.0, 256.0),
            [[18.0, 256.0], [0.0, 256.0]],
        ),
        (
            [[0.0, 18.0], [228.0, 256.0]],
            (256.0, 228.0),
            [[0.0, 256.0], [0.0, 228.0]],
        ),
        (
            [[238.0, 256.0], [228.0, 256.0]],
            (238.0, 256.0),
            [[0.0, 238.0], [0.0, 256.0]],
        ),
        (
            [[238.0, 256.0], [228.0, 256.0]],
            (256.0, 228.0),
            [[0.0, 256.0], [0.0, 228.0]],
        ),
        // in the middle, and narrower than the room between two parts
        (
            [[126.0, 130.0], [100.0, 150.0]],
            (126.0, 256.0),
            [[0.0, 126.0], [0.0, 256.0]],
        ),
        (
            [[126.0, 129.0], [127.0, 129.0]],
            (127.0, 256.0),
            [[129.0, 256.0], [0.0, 256.0]],
        ),
        (
            [[100.0, 150.0], [126.5, 128.5]],
            (256.0, 127.5),
            [[0.0, 256.0], [128.5, 256.0]],
        ),
    ] {
        let printer = blocking(&[area]);
        let pieces = blocks(&[size]);
        let plates = Plates::of(&pieces, printer.area(), &none).unwrap();
        let found = beside(&pieces, &plates, &[area], 0.0);
        assert_near(found[0][0], wanted);
        assert_eq!(
            plates.iter().next().unwrap()[0].spot.turn,
            super::Turn::None
        );
    }
}

#[test]
fn a_blocked_area_takes_no_room_on_any_side_and_two_parts_still_keep_theirs() {
    // a cross of two strips as wide as the room between parts leaves four corners, and each one is as
    // large as its part
    let areas = [
        [[100.0, 105.0], [0.0, 256.0]],
        [[0.0, 256.0], [150.0, 155.0]],
    ];
    let printer = blocking(&areas);
    let corners = blocks(&[
        (100.0, 150.0),
        (151.0, 150.0),
        (100.0, 101.0),
        (151.0, 101.0),
    ]);
    let plates = Plates::of(&corners, printer.area(), &Order::default()).unwrap();
    let found = beside(&corners, &plates, &areas, 0.0);
    assert_eq!(found.len(), 1);
    assert_near(found[0][0], [[0.0, 100.0], [0.0, 150.0]]);
    assert_near(found[0][3], [[105.0, 256.0], [155.0, 256.0]]);

    // side by side in one of them, the parts need 5 mm
    for (wide, count) in [(74.0, 1), (74.1, 2)] {
        let areas = [
            [[0.0, 103.0], [0.0, 256.0]],
            [[103.0, 256.0], [20.0, 256.0]],
        ];
        let two = blocks(&[(wide, 20.0); 2]);
        let printer = blocking(&areas);
        let plates = Plates::of(&two, printer.area(), &Order::default()).unwrap();
        assert_eq!(beside(&two, &plates, &areas, 0.0).len(), count);
    }
}

#[test]
fn parts_go_to_the_middle_only_where_no_blocked_area_is() {
    let laid = |sizes: &[(f64, f64)], area: [[f64; 2]; 2]| {
        let pieces = blocks(sizes);
        let printer = blocking(&[area]);
        let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
        beside(&pieces, &plates, &[area], 0.0)
    };
    let corner = [[0.0, 18.0], [0.0, 28.0]];
    assert_near(laid(&[(20.0, 20.0)], corner)[0][0], [[118.0, 138.0]; 2]);
    // in the middle of the bed it would reach into the corner, so it lies behind it
    let found = laid(&[(240.0, 220.0)], corner);
    assert_near(found[0][0], [[8.0, 248.0], [32.0, 252.0]]);
    // the area is in the middle itself
    let found = laid(&[(20.0, 20.0)], [[100.0, 156.0], [100.0, 156.0]]);
    assert_near(found[0][0], [[40.0, 60.0], [118.0, 138.0]]);
    // these two lie on both sides of it. No move takes them to the middle, so they stay
    let found = laid(&[(90.0, 200.0); 2], [[90.0, 156.0], [100.0, 156.0]]);
    assert_near(found[0][0], [[0.0, 90.0], [0.0, 200.0]]);
    assert_near(found[0][1], [[156.0, 246.0], [0.0, 200.0]]);
}

#[test]
fn a_part_that_fits_only_across_a_blocked_area_has_a_plate_for_itself() {
    let corner = [[0.0, 18.0], [0.0, 28.0]];
    let printer = blocking(&[corner]);
    let of = |sizes: &[(f64, f64)]| {
        let pieces = blocks(sizes);
        let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
        let lists = plates
            .iter()
            .map(|on_it| on_it.iter().map(|l| (l.piece, l.spot.turn)));
        lists.map(Iterator::collect).collect::<Vec<Vec<_>>>()
    };
    let (still, quarter) = (super::Turn::None, super::Turn::Quarter);
    assert_eq!(
        of(&[(240.0, 240.0), (10.0, 10.0)]),
        [[(0, still)], [(1, still)]]
    );
    // it fits beside the area after a turn
    assert_eq!(of(&[(230.0, 250.0)]), [[(0, still)]]);
    assert_eq!(of(&[(250.0, 235.0)]), [[(0, quarter)]]);
}

#[test]
fn a_brim_keeps_off_a_blocked_area_and_shrinks_before_a_part_is_too_large() {
    let corner = [[0.0, 18.0], [0.0, 28.0]];
    let printer = blocking(&[corner]);
    let laid = |x: f64, y: f64, around: f64| {
        let brim = Brim::Width(mm(8.0));
        let pieces = pieces(vec![part("a", x, y).with_brim(brim).unwrap()]);
        let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
        beside(&pieces, &plates, &[corner], around)[0][0]
    };
    // with its brim it is as large as the room to the right of the corner
    assert_near(laid(222.0, 240.0, 8.0), [[26.0, 248.0], [8.0, 248.0]]);
    // there is room for 2 mm of it, and the part is not too large for the bed
    assert_near(laid(234.0, 240.0, 2.0), [[20.0, 254.0], [8.0, 248.0]]);
    let supported = part("a", 233.0, 256.0).with_supports(Supports::Everywhere);
    let pieces = pieces(vec![supported.unwrap()]);
    let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
    let found = beside(&pieces, &plates, &[corner], 0.0);
    assert_near(found[0][0], [[20.5, 253.5], [0.0, 256.0]]);
}

#[test]
fn a_part_that_was_in_a_blocked_area_moves_and_one_with_a_spot_stays() {
    let corner = [[0.0, 18.0], [0.0, 28.0]];
    let printer = blocking(&[corner]);
    let before = read(json!([
        {"id": "a", "plate": 1, "place": {"turn": 0.0, "x": -128.0, "y": -128.0}},
        {"id": "b", "plate": 1, "place": {"turn": 0.0, "x": -110.0, "y": -128.0}},
    ]))
    .unwrap();
    let two = pieces(vec![part("a", 10.0, 20.0), part("b", 20.0, 20.0)]);
    let plates = Plates::of(&two, printer.area(), &before).unwrap();
    let found = beside(&two, &plates, &[corner], 0.0);
    assert_eq!(found[0].len(), 2);
    // right beside the area is good enough to stay
    assert_near(found[0][1], [[18.0, 38.0], [0.0, 20.0]]);

    let plates = Plates::repacked(&two, printer.area(), &before).unwrap();
    assert_eq!(beside(&two, &plates, &[corner], 0.0)[0].len(), 2);

    let spot = part("a", 10.0, 20.0).with_spot(1, (mm(-128.0), mm(-128.0)));
    let two = pieces(vec![spot.unwrap(), part("b", 20.0, 20.0)]);
    let plates = Plates::of(&two, printer.area(), &Order::default()).unwrap();
    let spots: Vec<_> = plates.iter().flatten().map(|l| l.spot.to).collect();
    assert_eq!((spots[0].x, spots[0].y), (-128.0, -128.0));
    // the other one keeps off the area and off the first
    assert!(spots[1].x >= -110.0 - 1e-5 || spots[1].y >= -100.0 - 1e-5);
}

#[test]
fn random_parts_never_reach_into_a_blocked_area() {
    let mut seed = 31;
    for round in 0..60 {
        let count = 3 + round % 9;
        let sizes: Vec<_> = (0..count).map(|_| next_size(&mut seed, 5.0, 900)).collect();
        let areas: Vec<_> = (0..1 + round % 5)
            .map(|_| {
                let (x, y) = next_size(&mut seed, 0.0, 2000);
                let (wide, deep) = next_size(&mut seed, 1.0, 400);
                [[x, x + wide], [y, y + deep]]
            })
            .collect();
        let pieces = blocks(&sizes);
        let printer = blocking(&areas);
        let plates = Plates::of(&pieces, printer.area(), &Order::default()).unwrap();
        beside(&pieces, &plates, &areas, 0.0);
    }
}

fn bed_with_strip_and_bar() -> (Printer, Part) {
    let strip = BlockedArea::new([mm(85.0), mm(100.0)], [mm(0.0), mm(100.0)]).unwrap();
    let printer = Printer::unmeasured()
        .with_bed(crate::Bed {
            width: mm(100.0),
            depth: mm(100.0),
            height: mm(100.0),
        })
        .unwrap()
        .with_blocked_areas([strip])
        .unwrap();
    let wide = part("bar", 84.0, 30.0)
        .with_brim(Brim::Width(mm(5.0)))
        .unwrap();
    (printer, wide)
}

#[test]
fn layout_keeps_both_parts_on_their_plate_even_when_the_bar_loses_some_brim() {
    let (printer, bar) = bed_with_strip_and_bar();
    let parts = pieces(vec![
        bar.with_plate(1).unwrap(),
        part("block", 47., 65.).with_plate(1).unwrap(),
    ]);
    let plates = Plates::of(&parts, printer.area(), &Order::default()).unwrap();
    let [plate] = plates.plates.as_slice() else {
        panic!("expected a single plate")
    };
    assert_eq!(plate.len(), 2);
    assert_eq!(plate[0].spot.turn, super::Turn::None);
    assert_eq!(plate[1].spot.turn, super::Turn::Quarter);
}

#[test]
fn layout_turns_a_part_to_keep_its_brim_out_of_a_blocked_area() {
    let (printer, wide) = bed_with_strip_and_bar();
    let design = Design::new(&printer, vec![wide], vec![], vec![]).unwrap();
    let report = design.verify(&crate::Exceptions::none()).unwrap();
    let bed = report
        .report()
        .answers
        .iter()
        .find(|a| a.subject == crate::Subject::Bed)
        .expect("bed check");
    assert_eq!(bed.verdict, crate::Verdict::Holds(crate::Basis::Bounded));
    assert!(!bed.is_warning, "expected no brim warning: {}", bed.text);
}

/// A number of tenths as somebody writes it, such as 12.3
fn tenths(x: i32) -> f64 {
    f64::from(x) / 10.0
}

/// An order with each part on plate 1, as far to the right as asked
fn in_a_row(parts: &[(&str, f64)]) -> Order {
    let known = |&(id, x): &(&str, f64)| json!({"id": id, "plate": 1, "place": {"turn": 0.0, "x": x, "y": -125.0}});
    read(parts.iter().map(known).collect()).unwrap()
}

#[test]
fn parts_stay_when_they_are_as_far_apart_as_the_layout_asks_and_move_when_nearer() {
    let mut seen = 0;
    for start in -1270..-1230 {
        for wide in [103, 611, 707, 1009] {
            let pair = pieces(vec![
                part("a", tenths(wide), 250.0),
                part("b", 100.0, 250.0),
            ]);
            let next = tenths(start + wide + 50);
            for (less, stays) in [(0.0, true), (0.001, false)] {
                let before = in_a_row(&[("a", tenths(start)), ("b", next - less)]);
                let now = places(&pair, &before);
                assert_eq!(now[0].2, tenths(start));
                assert_eq!(now[1].2 == next - less, stays, "{start} {wide}: {now:?}");
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 320);
}

#[test]
fn a_part_goes_between_two_others_when_it_has_just_the_room_there() {
    let mut refused = Vec::new();
    for start in -1270..-1230 {
        for (wide, hole) in [(103, 611), (611, 103), (707, 701), (1009, 307)] {
            // from the left: a, 5 mm, the hole for b, 5 mm, and c nearly up to the edge
            let from = start + wide + 50;
            let last = from + hole + 50;
            let all = |more: f64| {
                pieces(vec![
                    part("a", tenths(wide), 250.0),
                    part("b", tenths(hole) + more, 250.0),
                    part("c", tenths(1275 - last), 250.0),
                ])
            };
            // b lay 1 mm too close to a
            let old = [
                ("a", tenths(start)),
                ("b", tenths(from) - 1.0),
                ("c", tenths(last)),
            ];
            let before = in_a_row(&old);
            let now = places(&all(0.0), &before);
            let is_kept = now[0].2 == old[0].1 && now[2].2 == old[2].1;
            if !is_kept || (now[1].2 - tenths(from)).abs() > 1e-6 {
                refused.push((start, wide, hole));
            }
            // without the 5 mm, all of them go somewhere else
            let now = places(&all(0.001), &before);
            assert_ne!((now[0].2, now[2].2), (old[0].1, old[2].1));
        }
    }
    assert_eq!(refused, []);
}

#[test]
fn a_part_that_moves_has_the_reason_why_and_one_that_stays_has_none() {
    use super::MoveReason::{Design, LaidOutAgain, NoRoomBeside, OffTheBed, PackedAgain};
    let told = |pieces: &[Piece], before: &Order, plates: &Plates| {
        let moved = before.moved(&Order::of(plates, pieces), plates);
        let moved = moved.into_iter().map(|own| (own.part, own.reason));
        moved.collect::<Vec<_>>()
    };
    let kept =
        |pieces: &[Piece], before: &Order| told(pieces, before, &plates(pieces, before).unwrap());
    let name = |name: &str| name.to_owned();

    let before = in_a_row(&[("a", -50.0), ("b", 50.0)]);
    let small = |name| part(name, 20.0, 20.0);
    let on = |x, y| small("a").with_spot(1, (mm(x), mm(y))).unwrap();
    let two = |a: Part| pieces(vec![a, small("b")]);
    assert_eq!(kept(&two(small("a")), &before), []);
    assert_eq!(kept(&two(on(-50.0, -125.0)), &before), []);
    assert_eq!(kept(&two(on(-50.0, 0.0)), &before), [(name("a"), Design)]);
    let both = [(name("a"), Design), (name("b"), NoRoomBeside(name("a")))];
    assert_eq!(kept(&two(on(40.0, -125.0)), &before), both);

    // b lay 1 mm too close to a, and there is exactly the room that it needs, or a little less
    let row = |wide| {
        pieces(vec![
            part("a", 100.0, 250.0),
            part("b", wide, 250.0),
            part("c", 90.0, 250.0),
        ])
    };
    let before = in_a_row(&[("a", -127.0), ("b", -23.0), ("c", 36.0)]);
    let only_b = [(name("b"), NoRoomBeside(name("a")))];
    assert_eq!(kept(&row(53.0), &before), only_b);
    let again = kept(&row(53.001), &before);
    assert!(again.len() > 1, "{again:?}");
    assert!(again.iter().all(|(_, why)| *why == LaidOutAgain));

    let corner = blocking(&[[[0.0, 18.0], [0.0, 28.0]]]);
    let before = in_a_row(&[("a", -127.0), ("b", 50.0)]);
    let two = two(small("a"));
    let plates = Plates::of(&two, corner.area(), &before).unwrap();
    assert_eq!(told(&two, &before, &plates), [(name("a"), OffTheBed)]);
    let plates = Plates::repacked(&two, corner.area(), &before).unwrap();
    let all = ["a", "b"].map(|own| (name(own), PackedAgain));
    assert_eq!(told(&two, &before, &plates), all);
}
