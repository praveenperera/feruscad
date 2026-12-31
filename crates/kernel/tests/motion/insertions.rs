//! Parts on their straight ways into their places

use std::sync::Arc;

use feruscad_kernel::{Plane, Seat, Seated, ShapeErrorKind, Stroke};

use super::super::*;

fn seated(name: &str, solid: Solid) -> Seated<'_> {
    Seated {
        name,
        solid: Arc::new(solid),
    }
}

#[test]
fn a_part_that_comes_back_meets_the_nearest_obstacle_whichever_is_named_first() {
    let part = seated("part", span((0.0, 1.0), (0.0, 1.0), (0.0, 1.0)));
    let near = seated("near", span((7.0, 8.0), (0.0, 1.0), (0.0, 1.0)));
    let far = seated("far", span((1.0, 2.0), (0.0, 1.0), (0.0, 1.0)));
    let way = Stroke::new(Direction::X.reversed(), [-10.0, 0.0]).unwrap();
    for there in [[near.clone(), far.clone()], [far, near]] {
        let loose = |_: &Seated<'_>| Ok::<_, MotionError>(Seat::Loose);
        let hit = part.first_in_way(&there, way, loose).unwrap().unwrap();
        assert_eq!(hit.second, "near");
        assert_near(hit.value, -8.0, 0.001);
    }
    for stretch in [[10.0, 0.0], [1.0, 1.0], [f64::NAN, 0.0], [0.0, f64::NAN]] {
        let backwards = Stroke::new(Direction::X, stretch);
        assert!(matches!(backwards, Err(MotionError::BadRange)));
    }
}

#[test]
fn only_the_thread_of_the_part_that_moves_may_go_into_its_owner() {
    let screw = |head: f64| {
        let shank = pin(2.0, 10.0, v3(0.0, 0.0, -10.0));
        seated("screw", shank.union(&pin(head, 3.0, ORIGIN)).unwrap())
    };
    // a plate with a hole that is 0.1 mm too narrow, and a bracket beside the head
    let plate = span((-20.0, 20.0), (-20.0, 20.0), (-12.0, -3.0))
        .cut(&pin(1.9, 20.0, v3(0.0, 0.0, -15.0)))
        .unwrap()
        .union(&span((5.0, 8.0), (-20.0, 20.0), (-4.0, 10.0)))
        .unwrap();
    let there = [seated("plate", plate)];
    let way = Stroke::new(Direction::Z.reversed(), [-30.0, 0.0]).unwrap();
    let sweep = |head: f64, z: f64| {
        let end = Plane::facing(v3(0.0, 0.0, z), Direction::Z).unwrap();
        let seat = |_: &Seated<'_>| Ok::<_, MotionError>(Seat::Threaded { end });
        screw(head).first_in_way(&there, way, seat)
    };
    assert_eq!(sweep(4.0, -2.0).unwrap(), None);
    let hit = sweep(6.0, -2.0).unwrap().unwrap();
    assert_eq!(hit.second, "plate");
    assert_near(hit.value, -10.0, 0.001);
    // a plane beside the screw parts no thread from it
    for z in [-50.0, 50.0] {
        let nothing = sweep(4.0, z).unwrap_err();
        assert!(matches!(nothing, MotionError::Shape(e) if e.kind == ShapeErrorKind::Nothing));
    }
}
