//! Parts whose shape under load decides, and not the one that was drawn
//!
//! What the solver says is compared with bars that bend and turn as far as they like, which share no
//! code with it. No printed part was broken to confirm either

mod common;

use std::sync::Arc;

use common::{around, boxed, face, full, plastic, told};
use feruscad_kernel::{Affine, Direction, Loop, Profile, Solid, Tolerance, V2, extrude, v2, v3};
use feruscad_strength::{
    Answer, Ask, Beyond, Gap, Lasts, Load, Place, Print, Question, Safety, Service, Stacked,
    Supports, Temperature, Verdict,
};
use feruscad_trig::{asin, hypot, sin_cos};
use feruscad_units::{Force, Length, Positive};

/// The softest and the stiffest that the plastic of these tests may be, in MPa
const SOFTEST: f64 = common::STIFF / 1.5;
const STIFFEST: f64 = common::STIFF * 1.5;

/// A row of straight bars in a plane that start in a wall. The far end is moved down by force, and can
/// neither turn nor go sideways. Each bar turns with its ends (corotational Euler-Bernoulli beams)
struct Bars {
    /// Along and up, in mm
    places: Vec<[f64; 2]>,
    thick: Vec<f64>,
    wide: f64,
    stiff: f64,
}

/// What a row of bars takes at some travel
struct Taken {
    /// At the far end, in N
    force: f64,
    /// The most at the surface of any bar, in MPa
    stress: f64,
}

impl Bars {
    /// Bends the row to each travel in turn
    fn bent(&self, travels: impl Iterator<Item = f64>) -> Vec<Taken> {
        let count = self.places.len();
        let mut moves = vec![[0.0; 3]; count];
        let end = 3 * (count - 1) + 1;
        let mut out = Vec::new();
        for travel in travels {
            for round in 0.. {
                assert!(round < 60, "no balance at {travel} mm");
                let (force, mut table, stress) = self.pushed(&moves);
                let free = 3..3 * (count - 1);
                // the other places go along with the end, so that no single bar takes the whole step
                let more = -travel - moves[count - 1][1];
                moves[count - 1][1] = -travel;
                let left = free.clone().map(|i| -force[i] - table[i][end] * more);
                let mut left: Vec<f64> = left.collect();
                let mut rows: Vec<Vec<f64>> = free
                    .clone()
                    .map(|i| table[i][free.clone()].to_vec())
                    .collect();
                table.clear();
                solve(&mut rows, &mut left);
                let far = left.iter().fold(more.abs(), |a: f64, x| a.max(x.abs()));
                for (i, x) in free.zip(&left) {
                    moves[i / 3][i % 3] += x;
                }
                if far < 1e-9 {
                    let force = -force[end];
                    out.push(Taken { force, stress });
                    break;
                }
            }
        }
        out
    }

    /// The forces that the bars push back with, how they grow, and the most stress
    fn pushed(&self, moves: &[[f64; 3]]) -> (Vec<f64>, Vec<Vec<f64>>, f64) {
        let size = 3 * moves.len();
        let (mut force, mut table) = (vec![0.0; size], vec![vec![0.0; size]; size]);
        let mut most: f64 = 0.0;
        for (n, &t) in self.thick.iter().enumerate() {
            let [a, b] = [self.places[n], self.places[n + 1]];
            let [u, v] = [moves[n], moves[n + 1]];
            let old = [b[0] - a[0], b[1] - a[1]];
            let new = [old[0] + v[0] - u[0], old[1] + v[1] - u[1]];
            let [long, now] = [old, new].map(|w| hypot(w[0], w[1]));
            // the turn of the whole bar, small enough to need no more than one sine
            let turned = asin((old[0] * new[1] - old[1] * new[0]) / (long * now));
            let (area, second) = (self.wide * t, self.wide * t * t * t / 12.0);
            let (pull, bend) = (self.stiff * area / long, self.stiff * second / long);
            let ends = [u[2] - turned, v[2] - turned];
            let pulled = pull * (now - long);
            let bent = [
                bend * (4.0 * ends[0] + 2.0 * ends[1]),
                bend * (2.0 * ends[0] + 4.0 * ends[1]),
            ];
            for m in bent {
                most = most.max(pulled.abs() / area + m.abs() * t / 2.0 / second);
            }
            let (c, s) = (new[0] / now, new[1] / now);
            let along = [-c, -s, 0.0, c, s, 0.0];
            let aside = [s, -c, 0.0, -s, c, 0.0];
            let mut turns = [aside.map(|x| -x / now); 2];
            turns[0][2] = 1.0;
            turns[1][5] = 1.0;
            for i in 0..6 {
                force[3 * n + i] +=
                    pulled * along[i] + bent[0] * turns[0][i] + bent[1] * turns[1][i];
                for j in 0..6 {
                    let (p, q) = ([turns[0][i], turns[1][i]], [turns[0][j], turns[1][j]]);
                    table[3 * n + i][3 * n + j] += pull * along[i] * along[j]
                        + bend
                            * (4.0 * (p[0] * q[0] + p[1] * q[1])
                                + 2.0 * (p[0] * q[1] + p[1] * q[0]))
                        + pulled / now * aside[i] * aside[j]
                        + (bent[0] + bent[1]) / (now * now)
                            * (along[i] * aside[j] + aside[i] * along[j]);
                }
            }
        }
        (force, table, most)
    }
}

/// Gauss with the largest pivot. Leaves the answer in `right`
fn solve(rows: &mut [Vec<f64>], right: &mut [f64]) {
    let count = right.len();
    for k in 0..count {
        let largest = (k..count).max_by(|&a, &b| rows[a][k].abs().total_cmp(&rows[b][k].abs()));
        let largest = largest.unwrap();
        rows.swap(k, largest);
        right.swap(k, largest);
        let (above, below) = rows.split_at_mut(k + 1);
        for (row, n) in below.iter_mut().zip(k + 1..) {
            let much = row[k] / above[k][k];
            if much != 0.0 {
                row[k..]
                    .iter_mut()
                    .zip(&above[k][k..])
                    .for_each(|(x, y)| *x -= much * y);
                right[n] -= much * right[k];
            }
        }
    }
    for k in (0..count).rev() {
        let sum: f64 = (k + 1..count).map(|j| rows[k][j] * right[j]).sum();
        right[k] = (right[k] - sum) / rows[k][k];
    }
}

/// An arm whose end is moved down by d and cannot turn takes 12 E I d / l^3. A bar between hinges that
/// rises by h over its length l jumps at E A h^3 / (3 sqrt(3) l^3)
#[test]
fn the_bars_of_this_file_follow_the_formulas() {
    let row = |rise: f64, thick: Vec<f64>| {
        let count = thick.len() as f64;
        let at = |n: usize| [40.0 * n as f64 / count, rise * n as f64 / count];
        Bars {
            places: (0..=thick.len()).map(at).collect(),
            thick,
            wide: 5.0,
            stiff: 1000.0,
        }
    };
    let arm = row(0.0, vec![5.0; 20]).bent([0.01].into_iter());
    let formula = 1000.0 * 5.0 * 125.0 * 0.01 / 64_000.0;
    let force = arm[0].force;
    assert!((force / formula - 1.0).abs() < 1e-3, "{force} {formula}");

    // ends so thin and short that they only turn
    let mut thick = vec![5.0; 200];
    thick[0] = 0.1;
    thick[199] = 0.1;
    let travels = (1..=80).map(|n| 0.025 * f64::from(n));
    let most = row(3.5, thick).bent(travels);
    let most = most.iter().map(|t| t.force).fold(0.0, f64::max);
    // the thin ends give way along the bar too
    let area = 5.0 * 40.0 / (0.4 / 0.1 + 39.6 / 5.0);
    let long = hypot(40.0, 3.5);
    let formula = 1000.0 * area * 3.5 * 3.5 * 3.5 / (3.0 * 3f64.sqrt() * long * long * long);
    assert!((most / formula - 1.0).abs() < 0.02, "{most} {formula}");
}

/// A closed outline in x and z, from y = 0 to this
fn along_y(points: &[V2], deep: f64) -> Solid {
    let outline = Profile::new(Loop::polygon(points).unwrap()).unwrap();
    let flat = extrude(&outline, deep, Tolerance::STANDARD).unwrap();
    let up = flat.moved(Affine::turn_x(90.0)).unwrap();
    let low = up.bounds().low.y;
    up.moved(Affine::shift(v3(0.0, -low, 0.0))).unwrap()
}

/// Half of the way between the walls of a toggle, how high its middle lies, how deep and how thick its bars
/// are, and how thick and long the hinge at each end of a bar is, in mm
const SPAN: f64 = 40.0;
const RISE: f64 = 3.5;
const DEEP: f64 = 5.0;
const BAR: f64 = 5.0;
const HINGE: [f64; 2] = [1.0, 2.0];

/// Two toggles above each other with one hub, which cannot turn between them
fn toggles() -> Solid {
    let (hub, tier) = (1.5, 14.0);
    let mut all = boxed(v3(-hub, 0.0, RISE - 3.0), v3(hub, DEEP, RISE + tier + 3.0));
    for side in [-1.0, 1.0] {
        let [a, b] = [side * (SPAN + hub), side * (SPAN + hub + 5.0)];
        let wall = boxed(v3(a.min(b), 0.0, -4.0), v3(a.max(b), DEEP, tier + 4.0));
        all = all.union(&wall).unwrap();
        for base in [0.0, tier] {
            // from inside the wall to inside the hub
            let [thin, long] = HINGE;
            let ends = [
                (-0.5, thin),
                (long, thin),
                (long, BAR),
                (SPAN - long, BAR),
                (SPAN - long, thin),
                (SPAN + 0.5, thin),
            ];
            let at = |x: f64, off: f64| v2(side * (x - SPAN - hub), base + RISE * x / SPAN + off);
            let below = ends.iter().map(|&(x, t)| at(x, -t / 2.0));
            let above = ends.iter().rev().map(|&(x, t)| at(x, t / 2.0));
            let bar: Vec<V2> = below.chain(above).collect();
            all = all.union(&along_y(&bar, DEEP)).unwrap();
        }
    }
    all
}

/// The load at which two such toggles jump through, in N
fn jumps_at(stiff: f64) -> f64 {
    let [thin, long] = HINGE;
    let count = 160;
    let step = SPAN / f64::from(count);
    let is_hinge = |x: f64| x < long || x > SPAN - long;
    let bars = Bars {
        places: (0..=count)
            .map(|n| [step * f64::from(n), RISE * f64::from(n) / f64::from(count)])
            .collect(),
        thick: (0..count)
            .map(|n| step * (f64::from(n) + 0.5))
            .map(|x| if is_hinge(x) { thin } else { BAR })
            .collect(),
        wide: DEEP,
        stiff,
    };
    let taken = bars.bent((1..=80).map(|n| 0.8 * RISE * f64::from(n) / 80.0));
    4.0 * taken.iter().map(|t| t.force).fold(0.0, f64::max)
}

/// Layers along y, so that nothing pulls them apart
fn flat() -> Print {
    Print {
        stacked: Stacked::Along(Direction::Y),
        ..full()
    }
}

fn asked(part: Solid, ask: Ask, held: Vec<Place>, limit: f64) -> Answer {
    let supports = Supports {
        held,
        against: Vec::new(),
    };
    let service = Service::new(Lasts::Moment, Temperature::ROOM);
    let p = plastic(limit, limit);
    Question::new(&Arc::new(part), ask, supports, service, flat(), &p)
        .unwrap()
        .with_safety(Safety::new(1.0).unwrap())
        .answer()
}

fn beyond(a: &Answer) -> Vec<Beyond> {
    let gaps = a.gaps().iter();
    gaps.filter_map(|g| match g {
        Gap::Model(beyond) => Some(*beyond),
        Gap::Evidence { .. } | Gap::WorkLimit => None,
    })
    .collect()
}

fn pressed(newtons: f64) -> Answer {
    let load = Load {
        force: Positive::new(Force::newtons(newtons)).unwrap(),
        toward: Direction::Z.reversed(),
        on: vec![face(0.0, DEEP / 2.0, RISE + 17.0)],
    };
    let held = [-46.5, 46.5].map(|x| face(x, DEEP / 2.0, 5.0));
    asked(toggles(), Ask::Carries(vec![load]), held.into(), 60.0)
}

/// As drawn it would jump aside far above this load. It gets flatter first, and jumps through
#[test]
fn a_shallow_arch_that_jumps_through_does_not_hold() {
    let jumps = jumps_at(SOFTEST);
    assert!((13.0..14.5).contains(&jumps), "{jumps}");
    let above = pressed(15.5);
    assert_eq!(above.verdict(), Verdict::NotSupported, "{}", told(&above));
    assert!(
        matches!(beyond(&above).as_slice(), [Beyond::Jumping { times }] if *times < 1.0),
        "{}",
        told(&above)
    );
    // it takes less, and nobody says how much
    assert!(above.takes().is_none(), "{}", told(&above));
}

#[test]
fn the_same_arch_holds_far_below_its_jump() {
    let jumps = jumps_at(SOFTEST);
    let below = pressed(0.4 * jumps);
    assert_eq!(below.verdict(), Verdict::Holds, "{}", told(&below));
    let takes = below.takes().unwrap().in_newtons();
    assert!(
        (0.4 * jumps..jumps / 1.4).contains(&takes),
        "{takes} {jumps}"
    );
}

/// How far a strip is free on each side of the hub, and how thick it is
const FREE: f64 = 20.0;
const STRIP: f64 = 0.8;

/// A beam that is far stiffer than the thin strip between two posts that hangs on its middle
fn beam_and_strip() -> Solid {
    let (deep, post) = (8.0, FREE + 3.0);
    let round = |x: f64, z: f64, from: f64| {
        (0..=8).map(move |k| {
            let (sin, cos) = sin_cos((from - 90.0 * f64::from(k) / 8.0).to_radians());
            v2(x + cos, z + sin)
        })
    };
    let beam = boxed(v3(-143.0, 0.0, 5.0), v3(143.0, deep, 37.0));
    let mut all = beam
        .union(&boxed(v3(-3.0, 0.0, 0.0), v3(3.0, deep, 6.0)))
        .unwrap();
    for side in [-1.0, 1.0] {
        let [a, b] = [side * post, side * (post + 8.0)];
        let block = boxed(v3(a.min(b), 0.0, -5.0), v3(a.max(b), deep, 3.0));
        all = all.union(&block).unwrap();
        let mut strip = vec![v2(2.0, 0.0)];
        strip.extend(round(post - 1.0, -1.0, 90.0));
        strip.extend([v2(post + 1.0, -1.0), v2(post + 1.0, STRIP + 1.0)]);
        strip.extend(round(post - 1.0, STRIP + 1.0, 0.0));
        strip.extend(round(4.0, STRIP + 1.0, -90.0));
        strip.push(v2(2.0, STRIP + 1.0));
        let strip: Vec<V2> = strip.into_iter().map(|p| v2(side * p.x, p.y)).collect();
        all = all.union(&along_y(&strip, deep)).unwrap();
    }
    all
}

/// The most that the strip takes when its end at the hub moves by this, in MPa, and the same for a strip
/// that only bends
fn strip_takes(by: f64, stiff: f64) -> [f64; 2] {
    let count = 100;
    let bars = Bars {
        places: (0..=count)
            .map(|n| [FREE * f64::from(n) / f64::from(count), 0.0])
            .collect(),
        thick: vec![STRIP; count as usize],
        wide: 8.0,
        stiff,
    };
    let taken = bars.bent((1..=20).map(|n| by * f64::from(n) / 20.0));
    let linear = 3.0 * stiff * STRIP * by / (FREE * FREE);
    [taken.last().unwrap().stress, linear]
}

fn opened(by: f64) -> Answer {
    let ask = Ask::Opens {
        by: Positive::new(Length::mm(by)).unwrap(),
        toward: Direction::Z,
        at: around(0.0, 4.0, 37.0, 14.0),
        against: None,
    };
    let sides = [-1.0, 1.0].into_iter();
    let held = sides.flat_map(|side| {
        [
            face(side * 143.0, 4.0, 20.0),
            face(side * 31.0, 4.0, -1.0),
            face(side * 27.0, 4.0, -5.0),
        ]
    });
    asked(beam_and_strip(), ask, held.collect(), 118.0)
}

/// Nearly all of the energy is in the beam, so nothing about the whole part tells of the strip
#[test]
fn a_stiff_beam_does_not_hide_a_strip_that_it_stretches() {
    let [bent, linear] = strip_takes(2.8, STIFFEST);
    assert!(bent > 118.0 && linear < 60.0, "{bent} {linear}");
    let much = opened(2.8);
    assert_eq!(much.verdict(), Verdict::NotSupported, "{}", told(&much));
    assert!(
        matches!(beyond(&much).as_slice(), [Beyond::Stretching { share, most }] if share > most),
        "{}",
        told(&much)
    );
}

#[test]
fn a_strip_that_is_stretched_a_little_holds_with_that_in_its_range() {
    for by in [0.1, 0.8] {
        let [bent, _] = strip_takes(by, STIFFEST);
        let a = opened(by);
        assert_eq!(a.verdict(), Verdict::Holds, "{}", told(&a));
        assert!(
            a.weakest().unwrap().stress.high() > bent,
            "{by} mm, bars take {bent}: {}",
            told(&a)
        );
    }
}
