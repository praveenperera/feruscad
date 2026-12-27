//! Outlines of solids with their circles and ellipses, instead of the corners of their facets

use std::f64::consts::TAU;

use super::{CutOut, tidy_loop};
use crate::bounds::Bounds;
use crate::budget::{check_budget, step};
use crate::curve::{Curve, MEET, is_round};
use crate::drawing::{Drawing, FillRule};
use crate::error::ShapeError;
use crate::path::Loop;
use crate::path::tidy::tidy_curves;
use crate::plane::Plane;
use crate::profile::Profile;
use crate::region::polygon_area;
use crate::sheet::Sheet;
use crate::solid::Solid;
use crate::tolerance::{LEVEL, SPECK};
use crate::tree::BoxTree;
use crate::trig::atan2;
use crate::vector::{V2, v2};

/// The farthest that a corner on the true curves of both walls goes along them to get to where they
/// meet, in mm
const MOST_MOVED: f64 = 0.5;

/// A corner of a shadow may be this far from the edge that cast it, in mm. Corners go onto a grid
/// where edges lie almost on each other
const CAST: f64 = 3e-3;

/// How far the area inside true curves may be from that inside the facets, in mm for every mm of the
/// way around
const SWELL: f64 = 0.05;

/// An outline of a solid with true curves
#[derive(Clone, Debug, PartialEq)]
pub struct ExactSheet {
    /// The drawing and its plane
    pub sheet: Sheet,
    /// How many curved pieces of its outlines are rows of short lines, which follow the solid as
    /// closely as its facets do
    pub faceted: usize,
}

/// A whole circle or ellipse: `center + u cos t + v sin t`, with `u` and `v` at a right angle
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WholeRound {
    center: V2,
    u: V2,
    v: V2,
}

/// An endless straight line
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TrueLine {
    through: V2,
    /// Of unit length
    across: V2,
}

/// What a side of an outline follows
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Track {
    /// The edge between two flat faces, whose corners are true
    Straight,
    /// A true line beside a curved face, where the corners of the facets can be off
    Generator(TrueLine),
    Round(WholeRound),
    /// A curve that stays a row of short lines
    Curved,
}

/// A corner of an outline, with what the side to the next corner follows
#[derive(Clone, Copy, Debug)]
struct Stop {
    at: V2,
    track: Track,
}

/// How far a place is off a curve, and the direction in which that grows
#[derive(Clone, Copy)]
struct Off {
    by: f64,
    way: V2,
}

impl WholeRound {
    pub(super) fn circle(center: V2, radius: f64) -> Option<Self> {
        Self::ellipse(center, v2(radius, 0.0), v2(0.0, radius))
    }

    pub(super) fn ellipse(center: V2, u: V2, v: V2) -> Option<Self> {
        let is_wide = u.len().min(v.len()) > 2.0 * SPECK;
        let is_in_reach = [center, u, v].iter().all(|p| p.is_in_reach());
        (is_wide && is_in_reach).then_some(Self { center, u, v })
    }

    /// About how far a place is off the curve, below zero inside
    pub(super) fn off(&self, p: V2) -> f64 {
        self.beside(p).by
    }

    fn beside(&self, p: V2) -> Off {
        let d = p - self.center;
        let (a, b) = (self.u.len(), self.v.len());
        let share = v2(d.dot(self.u) / (a * a), d.dot(self.v) / (b * b));
        let out = share.len();
        if out <= 1e-9 {
            return Off {
                by: -a.min(b),
                way: self.u * (1.0 / a),
            };
        }
        // the slope of the share turns it into a distance, which is exact for a circle
        let slope = (self.u * (share.x / (a * a)) + self.v * (share.y / (b * b))) * (1.0 / out);
        let steep = slope.len();
        Off {
            by: (out - 1.0) / steep,
            way: slope * (1.0 / steep),
        }
    }

    /// The angle of the place on the curve that belongs to a point beside it
    fn angle(&self, p: V2) -> f64 {
        let d = p - self.center;
        let (uu, vv) = (self.u.dot(self.u), self.v.dot(self.v));
        atan2(d.dot(self.v) / vv, d.dot(self.u) / uu)
    }

    /// Whether two pieces of a face, or two faces, lie on one curve
    fn is_same(&self, other: &Self) -> bool {
        let is_near = |a: V2, b: V2| (a - b).len() <= LEVEL;
        if !is_near(self.center, other.center) {
            return false;
        }
        if is_round(self.u, self.v) && is_round(other.u, other.v) {
            return (self.u.len() - other.u.len()).abs() <= LEVEL;
        }
        let either = |a: V2, b: V2| is_near(a, b) || is_near(a, b * -1.0);
        either(self.u, other.u) && either(self.v, other.v)
    }

    /// The part from one place to another through `turn` radians, where rounding may be off
    fn arc(&self, from: V2, to: V2, turn: f64) -> Curve {
        let (start, end) = (self.angle(from), self.angle(to));
        Curve::Arc {
            from,
            to,
            center: self.center,
            u: self.u,
            v: self.v,
            start,
            sweep: turn + wrapped(end - start - turn),
        }
    }

    /// The whole curve in two halves, as a loop needs more than one curve
    fn whole(&self, is_left: bool) -> Vec<Curve> {
        let (u, v) = (self.u, if is_left { self.v } else { self.v * -1.0 });
        let ends = [self.center + u, self.center - u];
        let half = |i: usize| Curve::Arc {
            from: ends[i],
            to: ends[1 - i],
            center: self.center,
            u,
            v,
            start: i as f64 * 0.5 * TAU,
            sweep: 0.5 * TAU,
        };
        vec![half(0), half(1)]
    }
}

impl TrueLine {
    /// The line through a place, or none if `across` has no direction
    pub(super) fn new(through: V2, across: V2) -> Option<Self> {
        let long = across.len();
        (long > 1e-9 && through.is_in_reach()).then(|| Self {
            through,
            across: across * (1.0 / long),
        })
    }

    /// What a side between two places follows that belongs on this line, if neither is farther off
    /// than `deep`
    pub(super) fn track(self, ends: [V2; 2], deep: f64) -> Track {
        if ends.iter().all(|&p| self.beside(p).by.abs() <= deep) {
            Track::Generator(self)
        } else {
            Track::Curved
        }
    }

    fn beside(&self, p: V2) -> Off {
        Off {
            by: (p - self.through).dot(self.across),
            way: self.across,
        }
    }

    /// Whether another line runs along this one near a place
    fn is_same(&self, other: &Self, near: V2) -> bool {
        let sign = self.across.dot(other.across).signum();
        let off = self.beside(near).by - sign * other.beside(near).by;
        self.across.cross(other.across).abs() <= 1e-9 && off.abs() <= LEVEL
    }
}

/// The same angle between minus half a turn and half a turn
fn wrapped(angle: f64) -> f64 {
    let turn = angle.rem_euclid(TAU);
    if turn > 0.5 * TAU { turn - TAU } else { turn }
}

/// Neighboring sides that follow one curve, as places in a ring that can go around its end
#[derive(Clone, Copy, Debug)]
struct Run {
    first: usize,
    count: usize,
    track: Track,
}

/// The corners of one closed outline
struct Outline {
    stops: Vec<Stop>,
}

/// An outline with true curves
struct Restored {
    curves: Vec<Curve>,
    faceted: usize,
}

impl Outline {
    fn at(&self, i: usize) -> V2 {
        self.stops[i % self.stops.len()].at
    }

    /// The rows of sides that follow one curve each. Every side between flat faces is a row of its own
    fn runs(&self) -> Vec<Run> {
        let n = self.stops.len();
        let goes_on = |a: Track, b: Track, at: V2| match (a, b) {
            (Track::Round(a), Track::Round(b)) => a.is_same(&b),
            (Track::Generator(a), Track::Generator(b)) => a.is_same(&b, at),
            (Track::Curved, Track::Curved) => true,
            _ => false,
        };
        let track = |i: usize| self.stops[i % n].track;
        let begins = |i: &usize| !goes_on(track(i + n - 1), track(*i), self.at(*i));
        let first = (0..n).find(begins);
        let Some(first) = first else {
            return vec![Run {
                first: 0,
                count: n,
                track: track(0),
            }];
        };
        let starts: Vec<usize> = (first..first + n).filter(|i| begins(&(i % n))).collect();
        let ends = starts.iter().skip(1).copied().chain([first + n]);
        starts
            .iter()
            .zip(ends)
            .map(|(&start, end)| Run {
                first: start % n,
                count: end - start,
                track: track(start),
            })
            .collect()
    }

    /// How far a row goes around the middle of its curve, in radians and to the left
    fn turn(&self, run: Run, round: &WholeRound) -> f64 {
        let side = |i: usize| wrapped(round.angle(self.at(i + 1)) - round.angle(self.at(i)));
        (run.first..run.first + run.count).map(side).sum()
    }

    /// The most area that lies between the corners of the facets and the true lines beside them
    fn swept(&self, runs: &[Run]) -> f64 {
        let area = |run: &Run| {
            let Track::Generator(line) = run.track else {
                return 0.0;
            };
            let places = (run.first..=run.first + run.count).map(|i| self.at(i));
            let off = places.fold(0.0, |far: f64, p| far.max(line.beside(p).by.abs()));
            off * (self.at(run.first + run.count) - self.at(run.first)).len()
        };
        runs.iter().map(area).sum()
    }

    /// The outline with an arc for every row of sides on a round face
    ///
    /// A row whose ends do not get onto its curve stays as it is and counts as a row of short lines
    fn restored(mut self) -> Restored {
        loop {
            let runs = self.runs();
            match self.curves(&runs) {
                Ok(curves) => {
                    let faceted = runs.iter().filter(|r| r.track == Track::Curved).count();
                    return Restored { curves, faceted };
                }
                Err(run) => {
                    let n = self.stops.len();
                    for i in run.first..run.first + run.count {
                        self.stops[i % n].track = Track::Curved;
                    }
                }
            }
        }
    }

    /// The curves of all rows, or the first one that does not get onto its curve
    fn curves(&self, runs: &[Run]) -> Result<Vec<Curve>, Run> {
        if let &[only] = runs
            && let Track::Round(round) = only.track
        {
            let turn = self.turn(only, &round);
            let is_whole = (turn.abs() - TAU).abs() <= 1e-6;
            return is_whole.then(|| round.whole(turn > 0.0)).ok_or(only);
        }
        if let &[only] = runs
            && let Track::Generator(_) = only.track
        {
            // a line closes nothing
            return Err(only);
        }
        let n = runs.len();
        let mut joints = Vec::with_capacity(n);
        for (i, &run) in runs.iter().enumerate() {
            joints.push(self.joint(runs[(i + n - 1) % n], run)?);
        }
        let mut out = Vec::new();
        for (i, &run) in runs.iter().enumerate() {
            let (from, to) = (joints[i], joints[(i + 1) % n]);
            match run.track {
                Track::Round(round) => {
                    let arc = round.arc(from, to, self.turn(run, &round));
                    let Curve::Arc { sweep, .. } = arc else {
                        return Err(run);
                    };
                    let is_short = (to - from).len() <= MEET && sweep.abs() < 1.0;
                    if is_short || sweep.abs() > TAU || sweep * self.turn(run, &round) <= 0.0 {
                        return Err(run);
                    }
                    out.push(arc);
                }
                Track::Generator(_) => {
                    let was = self.at(run.first + run.count) - self.at(run.first);
                    if (to - from).len() > MEET && (to - from).dot(was) <= 0.0 {
                        return Err(run);
                    }
                    out.push(Curve::Line { from, to });
                }
                Track::Straight | Track::Curved => {
                    let inner = (1..run.count).map(|k| self.at(run.first + k));
                    let mut last = from;
                    for p in inner.chain([to]) {
                        out.push(Curve::Line { from: last, to: p });
                        last = p;
                    }
                }
            }
        }
        Ok(out)
    }

    /// Where two rows meet: the corner between them, on the true curves of both
    fn joint(&self, before: Run, after: Run) -> Result<V2, Run> {
        let corner = self.at(after.first);
        let beside = |run: Run| match run.track {
            Track::Round(round) => Some(Beside::Round(round)),
            Track::Generator(line) => Some(Beside::Line(line)),
            Track::Straight => self.line(run.first),
            Track::Curved => None,
        };
        let bent = [after, before]
            .into_iter()
            .find(|r| matches!(r.track, Track::Round(_)))
            .or_else(|| {
                [after, before]
                    .into_iter()
                    .find(|r| matches!(r.track, Track::Generator(_)))
            });
        // between flat faces, and beside a row of short lines, the corner is where it has to be
        let Some(bent) = bent else {
            return Ok(corner);
        };
        let (a, b) = match (beside(before), beside(after)) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) | (None, Some(a)) => (a, a),
            (None, None) => return Ok(corner),
        };
        // the corner is that of the facets, so a caller must not take it for a true one
        crossing(corner, a, b)
            .or_else(|| between(corner, a, b))
            .ok_or(bent)
    }

    /// The endless line along a side, or none for a side that is too short to have a direction
    fn line(&self, side: usize) -> Option<Beside> {
        let (from, to) = (self.at(side), self.at(side + 1));
        let way = to - from;
        let long = way.len();
        (long > 10.0 * MEET)
            .then(|| TrueLine::new(from, way.left()))
            .flatten()
            .map(Beside::Line)
    }
}

/// A curve that a corner has to lie on
#[derive(Clone, Copy)]
enum Beside {
    Round(WholeRound),
    Line(TrueLine),
}

impl Beside {
    fn off(&self, p: V2) -> Off {
        match self {
            Self::Round(round) => round.beside(p),
            Self::Line(line) => line.beside(p),
        }
    }
}

/// The farthest that a corner may go to get onto both curves. A shallow cut puts the corners of facets
/// far off, and then they have to come all the way back
fn most_moved(corner: V2, a: Beside, b: Beside) -> f64 {
    MOST_MOVED + 2.0 * a.off(corner).by.abs().max(b.off(corner).by.abs())
}

/// Where two curves cross near a corner. None where they run along each other
fn crossing(corner: V2, a: Beside, b: Beside) -> Option<V2> {
    let most = most_moved(corner, a, b);
    // near tangency a small error across the line leaves a much larger error along it
    if let (Beside::Round(r), line @ Beside::Line(_)) | (line @ Beside::Line(_), Beside::Round(r)) =
        (a, b)
        && is_round(r.u, r.v)
    {
        let off = line.off(r.center);
        let foot = r.center - off.way * off.by;
        if (off.by.abs() - r.u.len()).abs() <= 1e-10 && (foot - corner).len() <= most {
            return Some(foot);
        }
    }
    let mut p = corner;
    for _ in 0..30 {
        let (f, g) = (a.off(p), b.off(p));
        if f.by.abs().max(g.by.abs()) <= 1e-10 {
            return Some(p);
        }
        let apart = f.way.cross(g.way);
        if apart.abs() <= 1e-6 {
            return None;
        }
        let by = v2(
            g.way.y * f.by - f.way.y * g.by,
            f.way.x * g.by - g.way.x * f.by,
        );
        p = p - by * (1.0 / apart);
        if !p.is_in_reach() || (p - corner).len() > most {
            return None;
        }
    }
    None
}

/// The place near a corner where two curves run along each other, as at the end of a round corner
fn between(corner: V2, a: Beside, b: Beside) -> Option<V2> {
    let mut p = corner;
    for _ in 0..40 {
        for c in [a, b] {
            let off = c.off(p);
            p = p - off.way * off.by;
        }
    }
    let is_on = a.off(p).by.abs().max(b.off(p).by.abs()) <= MEET;
    (is_on && (p - corner).len() <= most_moved(corner, a, b)).then_some(p)
}

/// The curves of all outlines as a drawing, or the drawing of the facets where that does not work
fn restored(rings: Vec<Vec<Stop>>, facets: Drawing) -> Result<(Drawing, usize), ShapeError> {
    let mut loops = Vec::with_capacity(rings.len());
    let (mut faceted, mut curved) = (0, 0);
    for stops in rings {
        step(stops.len())?;
        let points: Vec<V2> = stops.iter().map(|s| s.at).collect();
        // slivers without an area are no outline in the drawing of the facets either
        let Some(plain) = tidy_loop(&points) else {
            continue;
        };
        let outline = Outline { stops };
        let runs = outline.runs();
        let bent = runs.iter().filter(|r| r.track != Track::Straight).count();
        let swept = outline.swept(&runs);
        curved += bent;
        let made = outline.restored();
        let around: f64 = made.curves.iter().map(|c| c.length()).sum();
        let exact = Loop::of_curves(tidy_curves(made.curves));
        let grown = (exact.area() - polygon_area(&points)).abs();
        let is_like = grown <= SWELL * around + swept && Profile::new(exact.clone()).is_ok();
        check_budget()?;
        if is_like {
            loops.push(exact);
            faceted += made.faceted;
        } else {
            loops.push(plain);
            faceted += bent;
        }
    }
    match Drawing::from_loops(&loops, FillRule::EvenOdd) {
        Ok(exact) if exact.loops().count() == facets.loops().count() => Ok((exact, faceted)),
        _ => {
            check_budget()?;
            Ok((facets, curved))
        }
    }
}

impl Solid {
    /// The flat outline on a plane as [`section`](Self::section) gives it, with true curves
    ///
    /// A solid is made of flat facets that remember the surface they follow. Where the plane cuts a
    /// cylinder, a cone, a ball or a ring in a circle or an ellipse, that curve is in the drawing and
    /// not the corners of the facets. Its corners are where the true curves meet. Other curves stay
    /// rows of short lines, and [`ExactSheet::faceted`] counts them
    pub fn exact_section(&self, on: Plane) -> Result<Option<ExactSheet>, ShapeError> {
        check_budget()?;
        let (cut, facets) = match self.plain_cut_out(on) {
            Some(found) => found,
            None => match self.cut_out(on)? {
                Some(cut) => {
                    let facets = cut.drawing()?;
                    (cut, facets)
                }
                None => return Ok(None),
            },
        };
        let CutOut {
            half,
            rings,
            facing,
        } = cut;
        let owner = half.as_ref().unwrap_or(self);
        let stops = rings.iter().map(|ring| {
            let next = ring.iter().cycle().skip(1);
            let sides = ring.iter().zip(next).map(|(mark, next)| Stop {
                at: mark.at,
                track: owner.track_cut(mark.wall, [mark.at, next.at], on, facing),
            });
            sides.collect()
        });
        let (drawing, faceted) = restored(stops.collect(), facets)?;
        Ok(Some(ExactSheet {
            sheet: drawing.on(on),
            faceted,
        }))
    }

    /// The outline of the whole part as [`shadow`](Self::shadow) gives it, with true curves
    ///
    /// Balls and rings show their widest remaining circles. A sloping cut through a cylinder
    /// or cone can also show a circular arc. [`ExactSheet::faceted`] counts curves left as short lines
    pub fn exact_shadow(&self, on: Plane) -> Result<ExactSheet, ShapeError> {
        let cast = self.cast_on(on)?;
        let facets = Drawing::around_lines(&cast.iter().map(|c| c.line).collect::<Vec<_>>())?;
        let boxes = cast.iter().map(|c| {
            let box_of = |p: V2| Bounds::point(p.at_height(0.0));
            box_of(c.line.from).join(box_of(c.line.to))
        });
        let tree = BoxTree::new(boxes.collect());
        let (mut stack, mut near) = (Vec::new(), Vec::new());
        let mut rings = Vec::new();
        for l in facets.loops() {
            let mut stops = Vec::with_capacity(l.curves().len());
            for c in l.curves() {
                let ends = [c.from_point(), c.to_point()];
                near.clear();
                let middle = c.at(0.5).at_height(0.0);
                tree.collect(Bounds::point(middle).grown(CAST), &mut stack, &mut near);
                step(1 + near.len())?;
                let way = c.heading(0.5);
                // the edge that runs along the side and lies nearest to it
                let along = near.iter().map(|&k| &cast[k as usize]).filter_map(|own| {
                    let d = own.line.to - own.line.from;
                    let is_along = d.cross(way).abs() * c.length().min(d.len()) <= CAST * d.len();
                    let gap = own.line.distance(c.at(0.5));
                    (is_along && gap <= CAST).then_some((gap, own))
                });
                let nearest = along.min_by(|a, b| a.0.total_cmp(&b.0));
                let track = match nearest {
                    Some((_, own)) => self.track_seen(own, on)?,
                    None => Track::Curved,
                };
                stops.push(Stop { at: ends[0], track });
            }
            rings.push(stops);
        }
        let (drawing, faceted) = restored(rings, facets)?;
        Ok(ExactSheet {
            sheet: drawing.on(on),
            faceted,
        })
    }
}
