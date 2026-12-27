//! A part followed through the shapes that it bends into
//!
//! The linear answer takes a part as if it kept its shape. A shallow arch gets flatter under its load and
//! softer by that, until it jumps through, far below the load at which the shape as drawn would jump
//! aside. A strip that is held at both ends gets longer as its middle moves, and stiffer. So the same cells
//! are bent once more with every force in balance in the shape that the part has then (Newton's method on
//! the strain of [`bow`](crate::bend::bow)), in steps from no load on
//!
//! Each step starts out along the slope of the last shape, and counts only if the balance lies close to
//! where that slope led, and if the part pushes back against every little movement there. So the way
//! cannot lead over a jump into the shape behind it
//!
//! Within a step, a new slope takes the stress that the last one foretold instead of the one of the shape
//! that is not in balance yet (Magisano, Leonetti and Garcea, 2017). Otherwise a thin arm that turns
//! needs many short steps. In balance both are the same

use std::sync::{Arc, OnceLock};

use feruscad_kernel::{V3, in_parallel};

use crate::bend::bow::Bow;
use crate::bend::equations::{Factor, Lower, Order};
use crate::bend::space::Tie;
use crate::bend::stage::{Setup, Stage, add_grip, size_of};
use crate::bend::stiff::Stress;
use crate::bend::worst::Strained;

/// The balance is found when it moves no place any more by this share of the farthest movement
const FOUND: f64 = 1e-5;

/// The way from the slope to the balance is at most this share of the step
const STRAY: f64 = 0.5;

/// An old slope is good enough for as long as each round goes less than this share of the last one
const QUICK: f64 = 0.1;

/// Rounds in one step
const ROUNDS: usize = 12;

/// The shortest step, as a share of the way that was asked for first. A shorter one would only tell more
/// closely where a jump begins, and each costs as much as a linear answer
const SHORTEST: f64 = 1.0 / 16.0;

/// Loads that grow together, or a travel that they force, in the units of a plastic of stiffness 1
#[derive(Clone, Copy, Debug)]
pub(crate) enum Drive {
    /// The loads as they are, times the share of the way and this
    Loads(f64),
    /// The loads move their own places by the share of the way of this, however hard that is
    Travel(f64),
}

/// The part finds no rest near the shape before, from this share of the way on
#[derive(Clone, Copy, Debug)]
pub(crate) struct Jumps {
    pub(crate) at: f64,
}

/// The last shape of a part on its way
#[derive(Clone)]
struct Shape {
    moves: Vec<f64>,
    /// How many times the loads of the setup it carries
    force: f64,
    /// The share of the way
    at: f64,
}

impl Shape {
    fn at_rest(stage: &Stage) -> Self {
        Self {
            moves: vec![0.0; stage.load.len()],
            force: 0.0,
            at: 0.0,
        }
    }
}

/// A shape in which every force is in balance, and how the part pushes back near it
struct Rest {
    shape: Shape,
    slope: Factor,
    /// Where one more unit of the loads leads
    along: Vec<f64>,
}

/// What a course needs beside the stage, the same for each of its shapes
struct Ties {
    all: Vec<Tie>,
    /// The loads, and what the ties would take of them in the linear answer. So a tie holds a node only against
    /// what the bent shape adds, and changes nothing under a small load
    load: Vec<f64>,
    order: OnceLock<Option<Order>>,
}

impl Ties {
    fn new(stage: &Stage, linear: &[f64]) -> Self {
        let mut out = Self {
            all: stage.space.ties(&stage.lattice, &stage.bits),
            load: Vec::new(),
            order: OnceLock::new(),
        };
        let mut load = stage.load.clone();
        out.add_pull(linear, &mut load);
        out.load = load;
        out
    }

    /// Adds how hard the ties pull back at each node
    fn add_pull(&self, moves: &[f64], out: &mut [f64]) {
        for tie in &self.all {
            for axis in 0..3 {
                let at = |node: u32| 3 * node as usize + axis;
                let off: f64 = tie.terms.iter().map(|&(n, x)| x * moves[at(n)]).sum();
                for &(n, x) in &tie.terms {
                    out[at(n)] += tie.hard * off * x;
                }
            }
        }
    }
}

/// A part on its way under growing loads
pub(crate) struct Course<'a> {
    stage: &'a Stage,
    setup: &'a Setup,
    drive: Drive,
    ties: Arc<Ties>,
    now: Shape,
    /// Where one more unit of the loads leads from the last shape
    along: Vec<f64>,
    /// The same from no load on
    first: Vec<f64>,
    /// The slope near the last shape. A factor is by far the largest thing here, so there is one at a time
    /// at most, and none after a rest
    slope: Option<Factor>,
}

/// What the shape and its forces are like in every bit
struct Pushing {
    force: Vec<f64>,
    /// Which spots of the supports press
    presses: Vec<bool>,
}

impl<'a> Course<'a> {
    /// Starts from no load, where the slope is that of the linear answer
    pub(crate) fn new(stage: &'a Stage, setup: &'a Setup, drive: Drive, linear: Factor) -> Self {
        let mut along = stage.load.clone();
        linear.solve(&mut along, 1);
        Self {
            stage,
            setup,
            drive,
            ties: Arc::new(Ties::new(stage, &along)),
            now: Shape::at_rest(stage),
            first: along.clone(),
            along,
            slope: Some(linear),
        }
    }

    /// The same way once more, from no load on
    pub(crate) fn again(&self) -> Self {
        Self {
            now: Shape::at_rest(self.stage),
            ties: self.ties.clone(),
            along: self.first.clone(),
            first: self.first.clone(),
            slope: None,
            ..*self
        }
    }

    /// Another way on from the same shape
    pub(crate) fn branch(&self) -> Self {
        Self {
            now: self.now.clone(),
            ties: self.ties.clone(),
            along: self.along.clone(),
            first: self.first.clone(),
            slope: None,
            ..*self
        }
    }

    /// Makes room for the slope of another course
    pub(crate) fn rest(&mut self) {
        self.slope = None;
    }

    /// The stress in the last shape, and the slope there for what one more little load would do
    pub(crate) fn strained(&mut self) -> Result<Strained<'_>, Jumps> {
        if self.slope.is_none() {
            self.slope = self.slope_at(&self.now.moves, None);
        }
        let corners = self.stress();
        let slope = self.slope.as_ref().ok_or(Jumps { at: self.now.at })?;
        Ok(Strained { corners, slope })
    }

    /// The stress in the last shape for each unit of the loads, as the linear answer gives it
    fn stress(&self) -> Vec<[Stress; 4]> {
        let much = 1.0 / self.per_force();
        self.each_bow(|bow| bow.stress.map(|corner| corner.map(|s| s * much)))
    }

    /// The farthest that a place of the surface moves for each unit of the loads
    pub(crate) fn farthest(&self) -> f64 {
        self.stage.farthest_bent(&self.now.moves) / self.per_force()
    }

    /// How many units of the loads the linear answer would take for the same way
    fn per_force(&self) -> f64 {
        self.now.at
            * match self.drive {
                Drive::Loads(much) => much,
                Drive::Travel(by) => by / self.stage.work(&self.stage.moves),
            }
    }

    /// Bends the part on up to this share of the way. After a jump, the last shape before it is left
    pub(crate) fn to(&mut self, at: f64) -> Result<(), Jumps> {
        let whole = at - self.now.at;
        let mut step = whole;
        while self.now.at < at {
            let next = (self.now.at + step).min(at);
            self.rest();
            match self.step(next) {
                Some(Rest {
                    shape,
                    slope,
                    along,
                }) => {
                    self.now = shape;
                    self.along = along;
                    self.slope = Some(slope);
                    step *= 2.0;
                }
                None if step > SHORTEST * whole => step /= 2.0,
                None => return Err(Jumps { at: self.now.at }),
            }
        }
        Ok(())
    }

    fn step(&self, at: f64) -> Option<Rest> {
        let (load, along) = (&self.ties.load, &self.along);
        let more = match self.drive {
            Drive::Loads(much) => at * much - self.now.force,
            Drive::Travel(by) => (at * by - self.work(&self.now.moves)) / self.work(along),
        };
        let mut shape = Shape {
            moves: added(&self.now.moves, along, more),
            force: self.now.force + more,
            at,
        };
        let first = size(along) * more.abs();
        let mut slope: Option<(Factor, Vec<f64>, Vec<bool>)> = None;
        let led = shape.moves.clone();
        let mut last = first;
        let mut is_slow = false;
        let mut by: Vec<f64> = along.iter().map(|m| m * more).collect();
        for _ in 0..ROUNDS {
            let pushing = self.pushing(&shape.moves);
            // another spot that presses changes the slope at once
            let is_old = |(_, _, presses): &(Factor, Vec<f64>, Vec<bool>)| {
                is_slow || *presses != pushing.presses
            };
            let is_new = slope.as_ref().is_none_or(is_old);
            if is_new {
                // the last one makes room first
                drop(slope.take());
                let factor = self.slope_at(&shape.moves, Some(&by))?;
                let mut along = load.clone();
                factor.solve(&mut along, 1);
                slope = Some((factor, along, pushing.presses.clone()));
            }
            let (factor, along, _) = slope.as_ref()?;
            let mut back: Vec<f64> = (load.iter().zip(&pushing.force))
                .map(|(load, own)| shape.force * load - own)
                .collect();
            factor.solve(&mut back, 1);
            let more = match self.drive {
                Drive::Loads(_) => 0.0,
                Drive::Travel(by) => {
                    (at * by - self.work(&shape.moves) - self.work(&back)) / self.work(along)
                }
            };
            let next = added(&back, along, more);
            let far = size(&next);
            is_slow = far > QUICK * last;
            // where an old slope leads far away says nothing about the part
            if !is_new && (!far.is_finite() || is_slow) {
                is_slow = true;
                continue;
            }
            let moves = added(&shape.moves, &next, 1.0);
            // far from where the slope led, so somewhere else
            let off = size(&added(&moves, &led, -1.0));
            if !off.is_finite() || off > STRAY * first {
                return None;
            }
            by = next;
            shape.moves = moves;
            shape.force += more;
            if far <= FOUND * size(&shape.moves) {
                // the slope of an unfinished shape is off by so much of a thin arm's stress that the next
                // step would start out wrong, and this shape has to push back as well
                drop(slope.take());
                let slope = self.slope_at(&shape.moves, None)?;
                let mut along = load.clone();
                slope.solve(&mut along, 1);
                return Some(Rest {
                    shape,
                    slope,
                    along,
                });
            }
            last = far;
        }
        None
    }

    /// The work of a unit of the loads on some movements
    fn work(&self, moves: &[f64]) -> f64 {
        self.stage.work(moves)
    }

    fn bow(&self, bit: usize, moves: &[f64]) -> (f64, Bow) {
        let frame = self.stage.frame(bit);
        let own = self.stage.space.moves_of(bit, moves);
        let bow = Bow::new(&self.stage.bits.all[bit], &frame, &own, self.setup.elastic);
        (frame.volume, bow)
    }

    fn each_bow<T: Send>(&self, of: impl Fn(Bow) -> T + Sync) -> Vec<T> {
        let numbers: Vec<usize> = (0..self.stage.bits.all.len()).collect();
        let parts: Vec<&[usize]> = numbers.chunks(128).collect();
        let each = in_parallel(&parts, |part| {
            let own = part.iter().map(|&b| of(self.bow(b, &self.now.moves).1));
            own.collect::<Vec<T>>()
        });
        each.into_iter().flatten().collect()
    }

    /// How the part pushes back in some shape
    fn pushing(&self, moves: &[f64]) -> Pushing {
        let stage = self.stage;
        let numbers: Vec<usize> = (0..stage.bits.all.len()).collect();
        let parts: Vec<&[usize]> = numbers.chunks(128).collect();
        let each = in_parallel(&parts, |part| {
            let of = |&b: &usize| {
                let (volume, bow) = self.bow(b, moves);
                let mut force = bow.force();
                let mut presses = Vec::new();
                let own = stage.space.moves_of(b, moves);
                for (stop, grip) in stage.grips.at(b, size_of(volume)) {
                    let moved = (own.iter().zip(grip.counts))
                        .fold(V3::default(), |sum, (m, c)| sum + *m * c);
                    let back = match grip.only {
                        None => moved,
                        Some(way) => way * moved.dot(way).max(0.0),
                    };
                    for (n, c) in grip.counts.iter().enumerate() {
                        let own = back * (grip.hard * c);
                        force[3 * n] += own.x;
                        force[3 * n + 1] += own.y;
                        force[3 * n + 2] += own.z;
                    }
                    presses.extend(stop.map(|n| (n, back != V3::default())));
                }
                (b, force, presses)
            };
            part.iter().map(of).collect::<Vec<_>>()
        });
        let mut out = Pushing {
            force: vec![0.0; moves.len()],
            presses: vec![false; stage.grips.stops.len()],
        };
        for (b, force, presses) in each.iter().flatten() {
            for n in 0..10 {
                for &(node, much) in stage.space.terms(*b, n) {
                    for axis in 0..3 {
                        out.force[3 * node as usize + axis] += much * force[3 * n + axis];
                    }
                }
            }
            for &(n, is_pressed) in presses {
                out.presses[n] = is_pressed;
            }
        }
        self.ties.add_pull(moves, &mut out.force);
        if let Some((pins, hard)) = &stage.grips.pins {
            for &(node, axis) in pins {
                let own = &mut out.force[3 * node..3 * node + 3];
                let at = &moves[3 * node..3 * node + 3];
                let much = hard * (at[0] * axis.x + at[1] * axis.y + at[2] * axis.z);
                own[0] += much * axis.x;
                own[1] += much * axis.y;
                own[2] += much * axis.z;
            }
        }
        out
    }

    /// The slope at some shape, with the stress that is foretold for it if the last movement did not lead
    /// to a balance yet. Nothing if some little movement there would go on by itself
    fn slope_at(&self, moves: &[f64], by: Option<&[f64]>) -> Option<Factor> {
        let stage = self.stage;
        let table = |b: usize| {
            let (volume, mut bow) = self.bow(b, moves);
            if let Some(by) = by {
                let by = stage.space.moves_of(b, by);
                let (bit, frame) = (&stage.bits.all[b], stage.frame(b));
                bow = bow.foretold(bit, &frame, &by, self.setup.elastic);
            }
            let mut out = bow.resistance(self.setup.elastic);
            let own = stage.space.moves_of(b, moves);
            for (_, grip) in stage.grips.at(b, size_of(volume)) {
                let into = |way: V3| {
                    let each = own.iter().zip(grip.counts);
                    each.map(|(m, c)| m.dot(way) * c).sum::<f64>()
                };
                if grip.only.is_none_or(|way| into(way) > 0.0) {
                    add_grip(&mut out, &grip);
                }
            }
            out
        };
        let mut lower = Lower::new(&stage.space, &self.ties.all, stage.bits.all.len(), table);
        if let Some((pins, hard)) = &stage.grips.pins {
            for &(node, axis) in pins {
                lower.pin(node, axis, *hard);
            }
        }
        let order = self.ties.order.get_or_init(|| Order::new(&lower));
        Factor::new(&lower, order.clone()?)
    }
}

fn added(a: &[f64], b: &[f64], much: f64) -> Vec<f64> {
    a.iter().zip(b).map(|(a, b)| a + much * b).collect()
}

/// The farthest that any node goes
fn size(moves: &[f64]) -> f64 {
    let far = |m: &[f64]| m.iter().map(|x| x * x).sum::<f64>();
    moves.chunks(3).map(far).fold(0.0, f64::max).sqrt()
}
