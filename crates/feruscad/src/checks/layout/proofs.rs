//! Proofs that Kani checks about the room on a bed

use feruscad_kernel::v2;
use feruscad_units::Length;

use super::{into_the_area, over_the_edge};
use crate::checks::proofs::any_box;
use crate::printer::{Bed, BedEdges, BedMargin, Patch, PrintArea};

// Rejected margins need no diagnostic text in this proof.
fn no_text(_: std::fmt::Arguments<'_>) -> String {
    String::new()
}

/// A box that is said to have room lies on the bed inside of the margins with every point, and no
/// other box is refused
#[kani::proof]
#[kani::unwind(8)]
#[kani::stub(std::fmt::format, no_text)]
fn a_box_has_room_exactly_when_it_lies_on_the_bed() {
    let (b, p) = any_box();
    let [width, depth, height]: [f64; 3] = kani::any();
    let is_size = |x: f64| x > 0.0 && x.is_finite();
    kani::assume(is_size(width) && is_size(depth) && is_size(height));
    let bed = Bed {
        width: Length::mm(width),
        depth: Length::mm(depth),
        height: Length::mm(height),
    };
    let edges: [f64; 4] = kani::any();
    kani::assume(edges.iter().all(|&x| x >= 0.0 && x.is_finite()));
    let [left, right, front, back] = edges.map(Length::mm);
    let margin = BedEdges {
        left,
        right,
        front,
        back,
    };
    let Ok(margin) = BedMargin::edges(margin) else {
        panic!("finite nonnegative margins are valid");
    };
    let area = PrintArea {
        bed,
        margin,
        blocked: &[],
    };
    let has_room = over_the_edge(b, area) <= 0.0;
    let (half, side) = (width / 2.0, depth / 2.0);
    let [left, right, front, back] = edges;
    let is_on_bed = -half + left <= b.low.x
        && b.high.x <= half - right
        && -side + front <= b.low.y
        && b.high.y <= side - back
        && b.high.z <= height;
    assert_eq!(has_room, is_on_bed);
    if has_room {
        assert!(p.x.abs() <= half && p.y.abs() <= side && p.z <= height);
    }
    kani::cover!(has_room);
    kani::cover!(!has_room);
}

/// A box that is said to lie beside a blocked area has no point inside of it, and every box that
/// overlaps the area is told, also one that is larger than the area or lies in its middle
#[kani::proof]
fn a_box_lies_beside_a_blocked_area_exactly_when_they_do_not_overlap() {
    let (b, p) = any_box();
    let [min_x, max_x, min_y, max_y]: [f64; 4] = kani::any();
    kani::assume([min_x, max_x, min_y, max_y].iter().all(|x| x.is_finite()));
    kani::assume(min_x < max_x && min_y < max_y);
    let area = Patch {
        low: v2(min_x, min_y),
        high: v2(max_x, max_y),
    };
    let is_beside = into_the_area(b, area) <= 0.0;
    let overlaps = b.low.x < max_x && min_x < b.high.x && b.low.y < max_y && min_y < b.high.y;
    assert_eq!(is_beside, !overlaps);
    if is_beside {
        let is_inside = min_x < p.x && p.x < max_x && min_y < p.y && p.y < max_y;
        assert!(!is_inside);
    }
    kani::cover!(is_beside);
    kani::cover!(!is_beside);
}
