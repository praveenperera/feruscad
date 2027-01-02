//! What the depth of a stop promises: a part that moves aside by less than that is still stopped

use std::f64::consts::TAU;

use feruscad_kernel::trig::{cos, hypot, sin};
use feruscad_kernel::{
    Affine, Direction, Loop, PartMove, Profile, Tolerance, V2, extrude, play_of, stop_depth, v2,
};

use super::super::*;

const UP: PartMove = PartMove::Slide {
    along: Direction::Z,
    ratio: 1.0,
};

/// What slides past a corner needs to be this deep into it before that counts as a stop, in mm
const CORNER: f64 = 0.08;

/// Numbers that look random and are the same in each run
struct Dice(u64);

impl Dice {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let share = (self.0 >> 40) as f64 / (1u64 << 24) as f64;
        low + (high - low) * share
    }

    fn one_of<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.between(0.0, all.len() as f64) as usize]
    }
}

/// A bar along y with an outline in x and z
fn bar(outline: &[V2], (y0, y1): (f64, f64)) -> Solid {
    let profile = Profile::new(Loop::polygon(outline).unwrap()).unwrap();
    let upright = extrude(&profile, y1 - y0, Tolerance::default()).unwrap();
    let lying = upright.moved(Affine::turn_x(90.0)).unwrap();
    shifted(&lying, v3(0.0, y1, 0.0))
}

/// Parts of which the first one goes, and how
struct Scene {
    told: String,
    part: Solid,
    others: Vec<Solid>,
    going: PartMove,
}

/// A part that goes up, a rail with a draft that it starts in front of, beside or past, and mostly a
/// shelf farther on
fn scene(dice: &mut Dice, is_turn: bool) -> Scene {
    let wide = dice.between(3.0, 9.0);
    // a thin part shows soonest whether a face that it left behind counts
    let high = dice.one_of(&[0.4, 0.8, 1.6, 5.0]);
    let slant = high * dice.one_of(&[0.0, 0.0, 0.05, 0.5]);
    let part = [
        v2(-wide, 0.0),
        v2(0.0, 0.0),
        v2(-slant, high),
        v2(-wide, high),
    ];
    let along = (0.0, 8.0);

    let long = dice.between(1.0, 12.0);
    let draft = dice.one_of(&[0.0, 0.02, 0.05, 0.1, 0.3, 2.0]);
    let place = dice.one_of(&["ahead", "beside", "slid past", "past", "past"]);
    let (low, side) = match place {
        "ahead" => (high + dice.between(0.0, 1.0), -dice.between(0.1, wide)),
        "beside" => (-dice.between(0.0, long), dice.between(0.0, 0.3)),
        "slid past" => (high + dice.between(0.0, 0.3), -dice.between(0.0, 0.015)),
        _ => (-long - dice.between(0.0, 0.3), -dice.between(0.1, wide)),
    };
    // its wall goes on beside all of the way
    let top = low + long;
    let rail = [
        v2(side + draft, low),
        v2(16.0, low),
        v2(16.0, top + 15.0),
        v2(14.5, top + 15.0),
        v2(14.5, top),
        v2(side, top),
    ];
    let rail_along = dice.one_of(&[(-5.0, 13.0), (4.0, 20.0), (7.7, 20.0), (-9.0, 1.0)]);
    let mut others = vec![bar(&rail, rail_along)];

    let (gap, cover) = (dice.between(0.05, 1.0), dice.between(0.1, 2.0));
    let has_shelf = place != "ahead" || dice.between(0.0, 1.0) < 0.5;
    if has_shelf {
        let low = high + gap;
        others.push(span((-cover - slant, 14.0), (-5.0, 13.0), (low, low + 3.0)));
    }
    let told = format!(
        "{place}, turn {is_turn}, part {wide} x {high} slant {slant}, rail {long} at {low} side {side} draft {draft} along {rail_along:?}, shelf {has_shelf} gap {gap} cover {cover}"
    );
    let part = bar(&part, along);
    if !is_turn {
        return Scene {
            told,
            part,
            others,
            going: UP,
        };
    }
    // x becomes the height, y the distance to the axis, and z the way
    let radius = dice.between(5.0, 20.0);
    let laid = |s: &Solid| {
        let lying = s.moved(Affine::turn_x(-90.0)).unwrap();
        let lying = lying.moved(Affine::turn_y(-90.0)).unwrap();
        shifted(&lying, v3(radius, 0.0, 0.0))
    };
    Scene {
        told: format!("{told}, radius {radius}"),
        part: laid(&part),
        others: others.iter().map(laid).collect(),
        going: SPIN,
    }
}

/// How far the part goes, if something stops it. An error if that is undecided
fn stop(part: &Solid, others: &[Solid], going: PartMove) -> Result<Option<f64>, MotionError> {
    let others: Vec<(&str, &Solid)> = others.iter().map(|own| ("other", own)).collect();
    let play = play_of(part, &others, going)?;
    Ok(play.stop.map(|_| play.travel))
}

/// The depth that is told, and whether the part comes free before the others moved aside that far
fn told_and_broken(scene: &Scene) -> Option<(f64, bool)> {
    let Scene {
        part,
        others,
        going,
        ..
    } = scene;
    let travel = stop(part, others, *going).ok()??;
    let named: Vec<(&str, &Solid)> = others.iter().map(|own| ("other", own)).collect();
    let found = stop_depth(&[part], &named, *going, travel).unwrap();
    let depth = found.deepest?.depth;
    let aside = depth - CORNER;
    let comes_free = |angle: f64| {
        let (a, b) = (aside * cos(angle), aside * sin(angle));
        let by = match going {
            PartMove::Slide { .. } => v3(a, b, 0.0),
            PartMove::Turn { .. } => v3(a, 0.0, b),
        };
        let others: Vec<Solid> = others.iter().map(|own| shifted(own, by)).collect();
        stop(part, &others, *going) == Ok(None)
    };
    let is_broken = aside > 0.0 && (0..8).any(|i| comes_free(f64::from(i) * TAU / 8.0));
    Some((depth, is_broken))
}

#[test]
fn a_part_is_still_stopped_while_the_others_move_aside_by_less_than_the_depth() {
    let mut dice = Dice(20_270_102);
    let mut counts = [0; 2];
    let mut broken = Vec::new();
    for i in 0..400 {
        let scene = scene(&mut dice, i % 2 == 1);
        let Some((depth, is_broken)) = told_and_broken(&scene) else {
            continue;
        };
        counts[i % 2] += usize::from(depth > 2.0 * CORNER);
        if is_broken {
            broken.push(format!("{depth}: {}", scene.told));
        }
    }
    assert!(
        broken.is_empty(),
        "{} of {counts:?}: {broken:#?}",
        broken.len()
    );
    assert!(counts.iter().all(|own| *own > 150), "{counts:?}");
}

#[test]
fn a_vane_that_turns_away_from_a_rail_is_not_held_by_it() {
    // it starts beside the end of a flat rail that covers it by 3 mm, and the post covers it by 0.3 mm
    let vane = span((1.0, 8.0), (0.0, 0.3), (0.0, 8.0));
    let rail = span((5.0, 30.0), (-10.0, -0.02), (-2.0, 10.0));
    let far = hypot(8.0, 0.3) - 0.3;
    let corner = far * far - 0.4 * 0.4;
    let post = span((corner.sqrt(), 30.0), (0.4, 3.0), (-2.0, 10.0));
    let travel = stop(&vane, &[rail.clone(), post.clone()], SPIN);
    let travel = travel.unwrap().unwrap();
    let others = [("rail", &rail), ("post", &post)];
    let found = stop_depth(&[&vane], &others, SPIN, travel).unwrap();
    let found = found.deepest.unwrap();
    assert_eq!(found.part, "post");
    assert!((0.29..=0.4).contains(&found.depth), "{found:?}");
}
