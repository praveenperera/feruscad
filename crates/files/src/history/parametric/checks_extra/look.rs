//! Measures the parts around a screw along straight lines from its axis
//!
//! The lines, the heights and the limits are those of the SDK, as both have to come to one verdict

use std::sync::Arc;

use feruscad_kernel::{
    self as k, Affine, Interference, Plane, RoundOptions, Solid, V2, V3, trig, v2, v3,
};

use super::super::fits::GAP_WITHIN;
use super::super::frame::FrameError;
use super::super::{Key, PlannedPlane, Rebuilt};
use super::fastener::{Hold, Insert, Nut, PlannedInstall, Screw, corners};
use super::text;

/// How far a head may stand out and still count as flush, in mm
const FLUSH: f64 = 0.05;

/// The least material around a screw, in mm: four lines of a nozzle of 0.4 mm
const LEAST_WALL: f64 = 1.6;

/// How many ways around the axis are measured
const AROUND: usize = 48;

/// How many heights of a stretch are measured
const HEIGHTS: usize = 12;

/// How far from the end of a stretch the first height lies, in mm, as edges are often broken there
const INSET: f64 = 0.5;

/// Just below or above a face, in mm
const SKIN: f64 = 0.05;

/// How many ways around the axis are measured for a nut, which can turn until its corners have room
const AROUND_NUT: usize = 240;

/// The least radius that lets the core of a screw through, in pitches below that of its thread
const CORE: f64 = 0.65;

/// How much of the side of a countersunk head may lie off its countersink and still count as lying
/// on it, as a share of the depth of the head
const OFF_CONE: f64 = 0.03;

/// The share of the face under a head or a nut that has to be there
const LEAST_SEAT: f64 = 0.5;

/// How many sectors around the axis the triangles are sorted into, so that a line looks at few of them
const SECTORS: usize = 64;

type Verdict = Result<(), String>;

/// The part of a line that lies in material, in mm along it
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    from: f64,
    to: f64,
}

impl Stretch {
    fn length(self) -> f64 {
        self.to - self.from
    }

    fn holds(self, at: f64) -> bool {
        (self.from..=self.to).contains(&at)
    }

    /// What of it lies between two places
    fn within(self, from: f64, to: f64) -> Option<Self> {
        let own = Self {
            from: self.from.max(from),
            to: self.to.min(to),
        };
        (own.to > own.from).then_some(own)
    }

    /// Heights from one end to the other, off both ends
    fn heights(self) -> impl Iterator<Item = f64> {
        let inset = INSET.min(self.length() / 10.);
        let (low, high) = (self.from + inset, self.to - inset);
        (0..HEIGHTS).map(move |k| low + (high - low) * k as f64 / (HEIGHTS - 1) as f64)
    }
}

/// What a screw reaches of a part, in its own frame: the axis is z, and its head is up
struct Lines {
    /// For each sector every triangle that a level line can meet between the lowest and the highest
    /// one
    level: Vec<Vec<[V3; 3]>>,
    /// Every triangle that an upright line can meet close to the axis
    upright: Vec<[V3; 3]>,
}

impl Lines {
    /// Prepares for level lines between two heights, and for upright ones up to a distance from the
    /// axis
    fn new(solid: &Solid, frame: Plane, heights: [f64; 2], far: f64) -> Self {
        let own = |p: V3| {
            let p = p - frame.origin();
            v3(
                p.dot(frame.x().vector()),
                p.dot(frame.y().vector()),
                p.dot(frame.normal().vector()),
            )
        };
        let mut lines = Self {
            level: vec![Vec::new(); SECTORS],
            upright: Vec::new(),
        };
        for triangle in solid.places() {
            let t = triangle.map(own);
            let [a, b, c] = t;
            let (low, high) = (a.low(b).low(c), a.high(b).high(c));
            if low.z <= heights[1] && high.z >= heights[0] {
                for sector in sectors(t) {
                    lines.level[sector % SECTORS].push(t);
                }
            }
            if low.x <= far && high.x >= -far && low.y <= far && high.y >= -far {
                lines.upright.push(t);
            }
        }
        lines
    }

    /// The material along the axis at a place beside it, from below to above
    fn upright(&self, at: V2) -> Vec<Stretch> {
        paired(crossings(&self.upright, |p| {
            v3(p.x - at.x, p.y - at.y, p.z)
        }))
    }

    /// The material outward from the axis at a height, from the inside to the outside
    fn outward(&self, way: V2, height: f64) -> Vec<Stretch> {
        let sector = sector_of(trig::atan2(way.y, way.x)).rem_euclid(SECTORS as i64);
        let mut cuts = crossings(&self.level[sector as usize], |p| {
            v3(
                p.y * way.x - p.x * way.y,
                p.z - height,
                p.x * way.x + p.y * way.y,
            )
        });
        cuts.retain(|own| *own > 0.);
        // a line that leaves the material once more than it enters has started in it
        if !cuts.len().is_multiple_of(2) {
            cuts.push(0.);
        }
        paired(cuts)
    }

    /// The material that starts the wall of a hole: the first one outward
    fn wall(&self, way: V2, height: f64) -> Option<Stretch> {
        self.outward(way, height).first().copied()
    }

    /// Where the part has material on circles around the axis, from below to above. Pieces that
    /// overlap are one, such as the ridges of a thread with the material behind them
    fn layers_at(&self, radii: impl Iterator<Item = f64>) -> Vec<Stretch> {
        let mut all: Vec<Stretch> = radii
            .flat_map(|radius| ways(AROUND / 2).map(move |way| way * radius))
            .flat_map(|at| self.upright(at))
            .collect();
        all.sort_by(|a, b| a.from.total_cmp(&b.from));
        let mut layers: Vec<Stretch> = Vec::new();
        for own in all {
            match layers.last_mut() {
                Some(last) if own.from <= last.to => last.to = last.to.max(own.to),
                _ => layers.push(own),
            }
        }
        layers
    }

    /// The layers of the part around its hole. A hole that is wider than usual has them farther out
    fn layers(&self, near: f64, far: f64) -> Vec<Stretch> {
        let radii = |from: f64, to: f64| {
            let steps = ((to - from) / 0.25).ceil().max(1.) as u32;
            (1..=steps).map(move |k| from + (to - from) * f64::from(k) / f64::from(steps))
        };
        let close = self.layers_at(std::iter::once(0.).chain(radii(0., near)));
        std::iter::once(close)
            .chain(radii(near, far).map(|radius| self.layers_at(std::iter::once(radius))))
            .find(|own| !own.is_empty())
            .unwrap_or_default()
    }

    /// The radius of the narrowest place around the axis at some heights
    fn narrowest(&self, layers: &[Stretch]) -> Option<f64> {
        let heights = layers.iter().flat_map(|own| own.heights());
        heights
            .flat_map(|height| ways(AROUND).filter_map(move |way| self.wall(way, height)))
            .map(|wall| wall.from)
            .min_by(f64::total_cmp)
    }
}

/// The sector of an angle in radians. One below zero counts back from the last
fn sector_of(angle: f64) -> i64 {
    (angle / std::f64::consts::TAU * SECTORS as f64).floor() as i64
}

/// The sectors that a triangle reaches into, seen from the axis
fn sectors(t: [V3; 3]) -> std::ops::Range<usize> {
    let half = std::f64::consts::PI;
    let angles = t.map(|p| trig::atan2(p.y, p.x));
    // counted from the first corner, by the short way
    let turns = angles.map(|own| {
        let off = own - angles[0];
        if off > half {
            off - 2. * half
        } else if off < -half {
            off + 2. * half
        } else {
            off
        }
    });
    let low = turns.into_iter().fold(0., f64::min);
    let high = turns.into_iter().fold(0., f64::max);
    let is_beside = t.iter().all(|p| p.x * p.x + p.y * p.y > 1e-12) && high - low < 0.99 * half;
    if !is_beside {
        return 0..SECTORS;
    }
    // a little more on both sides, as an angle is rounded
    let first = sector_of(angles[0] + low - 1e-9);
    let count = sector_of(angles[0] + high + 1e-9) - first;
    let first = first.rem_euclid(SECTORS as i64) as usize;
    first..first + count as usize + 1
}

/// Where the line on which the first two axes of a frame are zero goes through triangles, along the
/// third axis
fn crossings(triangles: &[[V3; 3]], frame: impl Fn(V3) -> V3) -> Vec<f64> {
    let mut cuts = Vec::new();
    for t in triangles {
        let t = t.map(&frame);
        // both triangles of an edge judge it the same way, so none is counted twice or missed
        let mut is_met = false;
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let is_rising = a.y < b.y || a.y == b.y && a.x < b.x;
            let (p, q) = if is_rising { (a, b) } else { (b, a) };
            if (p.y > 0.) != (q.y > 0.) && 0. < p.x - (q.x - p.x) * p.y / (q.y - p.y) {
                is_met = !is_met;
            }
        }
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        if is_met && n.z != 0. {
            cuts.push(t[0].z + (t[0].x * n.x + t[0].y * n.y) / n.z);
        }
    }
    cuts
}

/// The material between the places where a line enters and leaves it
fn paired(mut cuts: Vec<f64>) -> Vec<Stretch> {
    cuts.sort_by(f64::total_cmp);
    let (pairs, _) = cuts.as_chunks::<2>();
    pairs
        .iter()
        .map(|&[from, to]| Stretch { from, to })
        .collect()
}

/// Evenly spread ways around the axis. They start off the world axes, where the corners of a part
/// often lie
fn ways(count: usize) -> impl Iterator<Item = V2> + Clone {
    (0..count).map(move |k| way(360. * (k as f64 + 0.37) / count as f64))
}

/// The way at an angle in degrees
fn way(degrees: f64) -> V2 {
    let (sin, cos) = trig::sin_cos_degrees(degrees);
    v2(cos, sin)
}

/// How far off the axis the wall of a hole may start for a thread of this radius and pitch
fn near_of(screw: f64, pitch: f64) -> f64 {
    screw + pitch.max(1.)
}

/// A length for a person to read
fn mm(x: f64) -> String {
    format!("{} mm", (x * 1000.).round() / 1000. + 0.)
}

/// Fails for a measure that is more than facets of curves take up below its limit
fn at_least(measured: f64, least: f64, what: impl FnOnce() -> String) -> Verdict {
    if measured >= least - GAP_WITHIN {
        return Ok(());
    }
    let (measured, least) = (mm(measured), mm(least));
    Err(format!(
        "{}: {measured}, and at least {least} is needed",
        what()
    ))
}

/// A part of the design around the screw
struct Around<'a> {
    name: &'a Key,
    solid: Arc<Solid>,
    lines: Lines,
    /// Where it has material close to the hole, from below to above
    layers: Vec<Stretch>,
}

impl Around<'_> {
    /// What of its layers lies between two heights, less what is thinner than a skin
    fn layers_in(&self, low: f64, high: f64) -> Vec<Stretch> {
        let own = self.layers.iter().filter_map(|own| own.within(low, high));
        own.filter(|own| own.length() > SKIN).collect()
    }
}

/// The thinnest material at some heights
struct Thin<'a> {
    size: f64,
    least: f64,
    name: &'a Key,
    what: &'static str,
}

/// Everything about one screw in its own frame: the axis is z, the head is up, and it is measured
/// from zero
struct Look<'a> {
    screw: Screw,
    /// Every part that is there while the screw goes in. Those of the stack come first, in their order
    parts: Vec<Around<'a>>,
    /// How many parts the screw holds together
    stack: usize,
    frame: Plane,
    /// The radius of the thread
    radius: f64,
    /// The radius of the head
    head: f64,
    /// The top of the head, and where its shank starts
    top: f64,
    neck: f64,
    /// Where the screw ends
    tip: f64,
}

impl Rebuilt {
    pub(super) fn fastener(&self, own: &PlannedInstall) -> Verdict {
        let screw = Screw::of(own, self.model().parameters())?;
        let look = Look::new(self, own, screw)?;
        for part in [
            Look::head_sits,
            Look::hole_is_free,
            Look::thread_holds,
            Look::tip_has_room,
            Look::walls_hold,
            Look::floor_holds,
            Look::tool_fits,
        ] {
            k::check_budget().map_err(text)?;
            part(&look)?;
        }
        Ok(())
    }
}

impl<'a> Look<'a> {
    fn new(built: &Rebuilt, own: &'a PlannedInstall, screw: Screw) -> Result<Self, String> {
        let facing = PlannedPlane::facing(own.at.clone(), own.into.reversed());
        let frame = facing.resolve(built.model().parameters());
        let frame = frame.map_err(|e| match e {
            FrameError::Formula(why) => why.to_string(),
            FrameError::Shape(why) => why.to_string(),
        })?;
        let (radius, head) = (screw.diameter / 2., screw.head / 2.);
        let (top, tip) = (screw.head_top(), -screw.length);
        // everything around the rim of a recess
        let far = screw.recess() / 2. + 2. * head;
        let past = match screw.hold {
            Hold::Anchor { depth, .. } => screw.length + depth,
            Hold::Nut { nut, grip } => grip + nut.height,
            Hold::Insert { insert, grip } => grip + insert.length,
            Hold::Plastic | Hold::Metal | Hold::Wood => 0.,
        };
        let mut parts = Vec::new();
        for (row, name) in own.stack.iter().chain(&own.around).enumerate() {
            let solid = built.whole(name)?.solid;
            let mut high = top + 1.;
            if screw.is_cone && row == 0 {
                // the head may lie deep below its face, where the mouth of the countersink is
                let up = |p: &V3| (*p - frame.origin()).dot(frame.normal().vector());
                high = solid.points().iter().map(up).fold(high, f64::max);
            }
            // A blind anchor bore has material near the axis only at its floor.
            let anchor = match screw.hold {
                Hold::Anchor { hole, .. } if row + 1 == own.stack.len() => Some(hole / 2.),
                _ => None,
            };
            let reach = anchor.map_or(far, |radius| far.max(radius + 1.));
            let lines = Lines::new(&solid, frame, [tip.min(-past) - 1., high], reach);
            // Sample beyond a small chamfer as well, so it does not lower the entry face.
            let layers = if let Some(radius) = anchor {
                lines.layers_at([radius + SKIN, radius + INSET].into_iter())
            } else if row < own.stack.len() {
                lines.layers(near_of(radius, screw.pitch), far)
            } else {
                Vec::new()
            };
            parts.push(Around {
                name,
                solid,
                lines,
                layers,
            });
        }
        Ok(Self {
            parts,
            stack: own.stack.len(),
            frame,
            radius,
            head,
            top,
            neck: -screw.head_depth(),
            tip,
            screw,
        })
    }

    fn under_head(&self) -> &Around<'a> {
        &self.parts[0]
    }

    fn last(&self) -> &Around<'a> {
        &self.parts[self.stack - 1]
    }

    /// The parts that the screw clamps, and that its thread must not hold on to
    fn clamped(&self) -> &[Around<'a>] {
        &self.parts[..self.stack - 1]
    }

    fn least_wall(&self) -> f64 {
        self.screw.least_wall.unwrap_or(LEAST_WALL)
    }

    /// How far off the axis the wall of a hole for the shank or the thread may start
    fn near(&self) -> f64 {
        near_of(self.radius, self.screw.pitch)
    }

    /// How far off the axis the wall of a recess may start. Beyond it is something beside the head
    fn recess_reach(&self) -> f64 {
        self.screw.recess() / 2. + self.head
    }

    /// The narrowest place around the axis between two heights, over all parts that are there
    fn narrowest(&self, from: f64, to: f64) -> Option<(f64, &'a Key)> {
        let zone = [Stretch { from, to }];
        let all = self.parts.iter();
        all.filter_map(|part| Some((part.lines.narrowest(&zone)?, part.name)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How much of a flat ring around the axis has material right below or above a height
    fn seat(&self, lines: &Lines, ring: [f64; 2], height: f64) -> f64 {
        let shares = [0.3, 0.6, 0.9];
        let carries = |share: f64, way: V2| {
            let at = way * (ring[0] + (ring[1] - ring[0]) * share);
            lines.upright(at).iter().any(|own| own.holds(height))
        };
        let places = shares
            .into_iter()
            .flat_map(|share| ways(AROUND).map(move |way| (share, way)));
        let count = places.filter(|&(share, way)| carries(share, way)).count();
        count as f64 / (shares.len() * AROUND) as f64
    }

    fn head_sits(&self) -> Verdict {
        if self.screw.is_cone {
            self.cone_sits()
        } else {
            self.flat_head_sits()
        }
    }

    fn flat_head_sits(&self) -> Verdict {
        let part = self.under_head();
        let seat = self.seat(&part.lines, [self.radius, self.head], -SKIN);
        if seat < LEAST_SEAT {
            let share = (seat * 100.).round();
            return Err(format!(
                "only {share}% of the head has a face of {} below it to rest on",
                part.name
            ));
        }
        if let Some((narrow, name)) = self.narrowest(0., self.top) {
            at_least(narrow, self.head, || {
                format!("the radius that {name} leaves for the head")
            })?;
        }
        let Some(rim) = self.rim(&part.lines) else {
            return Ok(());
        };
        if self.top - rim <= FLUSH || self.screw.may_stand_out {
            return Ok(());
        }
        Err(format!(
            "the head stands {} out of its counterbore in {}",
            mm(self.top - rim),
            part.name
        ))
    }

    /// The lowest rim of a recess around the head, in height above its foot. None when the head lies
    /// on a face with no walls around it
    fn rim(&self, lines: &Lines) -> Option<f64> {
        let rims: Vec<f64> = ways(AROUND)
            .filter_map(|way| {
                let wall = lines.wall(way, SKIN)?;
                if wall.from >= self.recess_reach() {
                    return None;
                }
                let off = wall.from + SKIN.min(wall.length() / 2.);
                let stretches = lines.upright(way * off);
                stretches
                    .iter()
                    .find(|own| own.holds(SKIN))
                    .map(|own| own.to)
            })
            .collect();
        // a wall on one side only is something beside the head
        if 4 * rims.len() < 3 * AROUND {
            return None;
        }
        rims.into_iter().min_by(f64::total_cmp)
    }

    /// A head that is a cone of 90 degrees
    fn cone_sits(&self) -> Verdict {
        let part = self.under_head();
        let deep = -self.neck;
        let samples = 64;
        let step = deep / f64::from(samples);
        let levels = || (0..samples).map(|k| -step * (f64::from(k) + 0.5));
        // only the seat can let the head stand out. Other parts must clear the cone as placed
        for other in &self.parts[1..] {
            for height in levels() {
                for way in ways(AROUND) {
                    if let Some(wall) = other.lines.wall(way, height) {
                        at_least(wall.from, self.head + height, || {
                            format!("the radius that {} leaves for the head", other.name)
                        })?;
                    }
                }
            }
        }
        // how far the cone has to rise to have room at a place, which is negative where it has some
        let rise = |way: V2, height: f64| {
            let wall = part.lines.wall(way, height)?;
            Some(self.head + height - wall.from)
        };
        let mut highest: Option<(f64, V2, f64)> = None;
        let mut near = Vec::new();
        for way in ways(AROUND) {
            for height in levels() {
                if let Some(up) = rise(way, height) {
                    near.push(up);
                    if highest.is_none_or(|(most, ..)| up > most) {
                        highest = Some((up, way, height));
                    }
                }
            }
        }
        let gone = || format!("{} has no countersink below the head", part.name);
        let (mut up, way, mut height) = highest.ok_or_else(gone)?;
        // closer to the edge that the cone rests on
        for part in 1..=8 {
            let finer = step / f64::from(1 << part);
            for next in [height - finer, height + finer] {
                if next < 0.
                    && next > -deep
                    && let Some(own) = rise(way, next).filter(|own| *own > up)
                {
                    (up, height) = (own, next);
                }
            }
        }
        if up < -0.5 {
            return Err(format!(
                "the head sinks {} deeper into {} than the design has it",
                mm(-up),
                part.name
            ));
        }
        let out = up - self.face(&part.lines).ok_or_else(gone)?;
        if out > FLUSH && !self.screw.may_stand_out {
            return Err(format!("the head stands {} out of {}", mm(out), part.name));
        }
        // a cone with another angle touches along an edge only
        let rows = f64::from(samples) * AROUND as f64;
        let is_on = |own: &&f64| up - **own <= OFF_CONE * deep;
        if (near.iter().filter(is_on).count() as f64 / rows) < 0.35 {
            return Err(format!(
                "the countersink in {} does not lie on the sides of the head",
                part.name
            ));
        }
        Ok(())
    }

    /// The lowest place of the face around a countersunk head
    fn face(&self, lines: &Lines) -> Option<f64> {
        ways(AROUND)
            .filter_map(|way| {
                // the wall of a deeper seat goes straight up from the edge of the head
                let stretches = lines.upright(way * (self.head + 0.2));
                let below = stretches.iter().filter(|own| own.from < self.neck / 2.);
                below.map(|own| own.to).max_by(f64::total_cmp)
            })
            .min_by(f64::total_cmp)
    }

    /// Whether the screw goes freely through all parts that it clamps
    fn hole_is_free(&self) -> Verdict {
        let last = self.last();
        // the last part is also clamped ahead of the nut or a recessed insert
        let behind = match self.screw.hold {
            Hold::Nut { grip, .. } if -grip < self.neck => {
                Some((last, last.layers_in(-grip, self.neck)))
            }
            Hold::Insert { grip, .. } => {
                let layers = last.layers_in(-grip, self.neck);
                (!layers.is_empty()).then_some((last, layers))
            }
            Hold::Anchor { .. } | Hold::Nut { .. } => None,
            Hold::Plastic | Hold::Metal | Hold::Wood => None,
        };
        let through = self.clamped().iter();
        let through = through.map(|part| (part, part.layers_in(self.tip, self.neck)));
        for (part, mut layers) in through.chain(behind) {
            // a lid that is no thicker than a countersunk head has only the wall around that
            if layers.is_empty() && self.screw.is_cone && part.name == self.under_head().name {
                layers = part.layers_in(self.neck, self.top);
            }
            let radius = part.lines.narrowest(&layers);
            let radius =
                radius.ok_or_else(|| format!("the screw does not go through {}", part.name))?;
            at_least(2. * radius, 2. * self.radius, || {
                format!("the hole that the screw clamps through in {}", part.name)
            })?;
        }
        Ok(())
    }

    /// Where the thread of the screw is, from the tip up
    fn threaded(&self) -> [f64; 2] {
        [self.tip, (self.tip + self.screw.thread).min(self.neck)]
    }

    fn thread_holds(&self) -> Verdict {
        match self.screw.hold {
            Hold::Plastic => self.cut_thread_holds(1.5),
            Hold::Metal => self.cut_thread_holds(1.),
            Hold::Wood => self.cut_thread_holds(2.),
            Hold::Anchor { hole, depth } => self.anchor_holds(hole, depth),
            Hold::Insert { insert, grip } => {
                self.insert_holds([-grip - insert.length, -grip], insert)
            }
            Hold::Nut { nut, grip } => self.nut_holds([-grip - nut.height, -grip], nut),
        }
    }

    /// Wood can compress around a narrower pilot than a machine thread allows.
    fn pilot_floor(&self) -> f64 {
        if matches!(self.screw.hold, Hold::Wood) {
            0.60 * self.radius
        } else {
            self.radius - CORE * self.screw.pitch
        }
    }

    /// The thread that a hole in the last part has or gets
    fn cut_thread_holds(&self, diameters: f64) -> Verdict {
        let part = self.last();
        let usual = diameters * 2. * self.radius;
        let least = self.screw.least_thread.unwrap_or(usual);
        let [low, high] = self.threaded();
        let floor = self.end_of_hole().map_or(low, |(end, ..)| end.max(low));
        let pilot = self.pilot_floor();
        let wood = matches!(self.screw.hold, Hold::Wood);
        if let Some(narrow) = part.lines.narrowest(&part.layers_in(floor, high))
            && narrow < pilot - GAP_WITHIN
        {
            return at_least(2. * narrow, 2. * pilot, || {
                if wood {
                    format!(
                        "the wood pilot hole in {} (aim for 65–75% of the nominal screw diameter)",
                        part.name
                    )
                } else {
                    format!("the hole for the core of the thread in {}", part.name)
                }
            });
        }
        // Count wood only where the pilot is at most nominal minus one pitch.
        // For machine threads, probe just inside the crests.
        let radius = if wood {
            self.radius - 0.5 * self.screw.pitch + GAP_WITHIN
        } else {
            self.radius - 0.2 * self.screw.pitch
        };
        let mut whole = 0.;
        for way in ways(AROUND) {
            let mut held: Vec<Stretch> = Vec::new();
            for own in part.lines.upright(way * radius) {
                let Some(own) = own.within(floor, high) else {
                    continue;
                };
                // the grooves of a thread that is there already count along
                match held.last_mut() {
                    Some(last) if own.from - last.to < 1.05 * self.screw.pitch => last.to = own.to,
                    _ => held.push(own),
                }
            }
            whole += held.iter().map(|own| own.length()).sum::<f64>();
        }
        at_least(whole / AROUND as f64, least, || {
            if wood {
                format!(
                    "the thread that holds in {} (use a wood pilot hole about 65–75% of the nominal screw diameter and check the screw reach)",
                    part.name
                )
            } else {
                format!("the thread that holds in {}", part.name)
            }
        })
    }

    /// How much of the thread lies between two heights
    fn overlap(&self, [low, high]: [f64; 2]) -> f64 {
        let [from, to] = self.threaded();
        let own = Stretch { from, to }.within(low, high);
        own.map_or(0., Stretch::length)
    }

    fn anchor_zone(&self, depth: f64) -> Result<Stretch, String> {
        let entry = self.last().layers.last().ok_or("no entry for the anchor")?;
        let to = entry.to;
        Ok(Stretch {
            from: to - depth,
            to,
        })
    }

    fn anchor_holds(&self, hole: f64, depth: f64) -> Verdict {
        let part = self.last();
        let zone = self.anchor_zone(depth)?;
        let radius = hole / 2.;
        let inset = GAP_WITHIN.min(zone.length() / 4.);
        // Leave room for a broken or curved entry edge, but check the full depth.
        for height in zone.heights().chain([zone.from + inset]) {
            for way in ways(AROUND) {
                let wall = part.lines.wall(way, height);
                if wall.is_none_or(|own| (own.from - radius).abs() > GAP_WITHIN) {
                    return Err(format!(
                        "the anchor needs a plain hole of {}, {} deep in {}",
                        mm(hole),
                        mm(depth),
                        part.name
                    ));
                }
            }
        }
        let least = self.screw.least_thread.unwrap_or(depth);
        let overlap = self.overlap([zone.from, zone.to]);
        // For full embedment measure from the entry face even when the cone
        // extends into the bore. An explicit engagement counts only thread.
        let reach = if self.screw.least_thread.is_none()
            && self.screw.is_cone
            && zone.to > self.neck
            && overlap > 0.0
            && self.threaded()[1] >= self.neck - GAP_WITHIN
        {
            zone.to - self.tip.max(zone.from)
        } else {
            overlap
        };
        if reach <= 0. {
            return Err(format!("no thread reaches the anchor in {}", part.name));
        }
        at_least(reach, least, || {
            format!("thread reaching into the anchor in {}", part.name)
        })
    }

    fn insert_holds(&self, zone: [f64; 2], insert: Insert) -> Verdict {
        let part = self.last();
        let [from, to] = zone;
        // the widest and the narrowest place of the hole
        let (mut wide, mut narrow) = (0_f64, f64::INFINITY);
        for height in (Stretch { from, to }).heights() {
            for way in ways(AROUND) {
                let wall = part.lines.wall(way, height);
                let from = wall.map_or(f64::INFINITY, |own| own.from);
                (wide, narrow) = (wide.max(from), narrow.min(from));
            }
        }
        let (hole, deep) = (mm(insert.hole), mm(insert.length));
        if wide > insert.diameter / 2. - 0.1 {
            return Err(format!(
                "the insert finds nothing to hold on to in {}. It needs a hole of {hole}, {deep} deep",
                part.name
            ));
        }
        if narrow < insert.hole / 2. - 0.2 {
            return Err(format!(
                "the hole for the insert in {} is too narrow or ends too early. It needs one of {hole}, {deep} deep",
                part.name
            ));
        }
        let least = self.screw.least_thread.unwrap_or(to - from);
        at_least(self.overlap(zone), least, || {
            format!("the thread that holds in the insert in {}", part.name)
        })
    }

    /// The size of the largest nut that has room between two heights when it may turn, as a share of
    /// the size of this one, with the part that keeps it from being larger
    fn nut_room(&self, zone: Stretch, flat: f64) -> Option<(f64, &'a Key)> {
        // a nut stands with a corner on the way at 0 degrees, and is the same after 60
        let reach = |degrees: f64| flat / trig::sin_cos_degrees(degrees.rem_euclid(60.) - 30.).1;
        let step = 360. / AROUND_NUT as f64;
        let walls: Vec<(f64, (f64, &'a Key))> = (0..AROUND_NUT)
            .filter_map(|k| {
                let degrees = step * (k as f64 + 0.37);
                let own = way(degrees);
                let all = self.parts.iter().flat_map(|part| {
                    zone.heights().filter_map(move |height| {
                        Some((part.lines.wall(own, height)?.from, part.name))
                    })
                });
                Some((degrees, all.min_by(|a, b| a.0.total_cmp(&b.0))?))
            })
            .collect();
        // half a degree moves a corner by less than what a facet takes
        let turns = (0..120).map(|k| f64::from(k) / 2.);
        let rooms = turns.filter_map(|turn| {
            let shares = walls
                .iter()
                .map(|&(degrees, (radius, name))| (radius / reach(degrees - turn), name));
            shares.min_by(|a, b| a.0.total_cmp(&b.0))
        });
        rooms.max_by(|a, b| a.0.total_cmp(&b.0))
    }

    fn nut_holds(&self, zone: [f64; 2], nut: Nut) -> Verdict {
        let part = self.last();
        let [from, to] = zone;
        let flat = nut.flats / 2.;
        if let Some((radius, name)) = self.narrowest(from, to)
            && radius < flat - GAP_WITHIN
        {
            return Err(format!(
                "{name} leaves {} for the nut across its flats, and it has {}",
                mm(2. * radius),
                mm(nut.flats)
            ));
        }
        let wide = corners(nut.flats);
        if let Some((share, name)) = self.nut_room(Stretch { from, to }, flat)
            && share * wide < wide - 2. * GAP_WITHIN
        {
            return Err(format!(
                "{name} leaves {} for the nut across its corners, however it turns, and it has {}",
                mm(share * wide),
                mm(wide)
            ));
        }
        let seat = self.seat(&part.lines, [self.radius, flat], to + SKIN);
        if seat < LEAST_SEAT {
            let share = (seat * 100.).round();
            return Err(format!(
                "only {share}% of the nut has a face of {} to pull on",
                part.name
            ));
        }
        let least = self.screw.least_thread.unwrap_or(to - from);
        at_least(self.overlap(zone), least, || {
            "the thread that holds in the nut".into()
        })
    }

    /// The first material on the axis below the head, with how thick it is there and its part
    fn end_of_hole(&self) -> Option<(f64, f64, &'a Key)> {
        let mut found: Option<(f64, f64, &Key)> = None;
        for part in &self.parts {
            let below = part.lines.upright(v2(0., 0.));
            let first = below
                .iter()
                .rev()
                .find_map(|own| own.within(f64::NEG_INFINITY, self.neck));
            if let Some(own) = first
                && found.is_none_or(|(highest, ..)| own.to > highest)
            {
                found = Some((own.to, own.length(), part.name));
            }
        }
        found
    }

    /// The highest material beside the axis below the head, including beyond the required tip room
    fn jam(&self) -> Option<(f64, &'a Key)> {
        // A sloped tip needs less room than the full pilot.
        let mut found: Option<(f64, &Key)> = None;
        let pilot = self.pilot_floor();
        for part in &self.parts {
            for radius in [0.4 * pilot, 0.8 * pilot] {
                for way in ways(AROUND / 4) {
                    let all = part.lines.upright(way * radius);
                    let own = all
                        .iter()
                        .rev()
                        .filter_map(|own| own.within(f64::NEG_INFINITY, self.neck))
                        .find(|own| own.from < self.tip || own.length() > SKIN);
                    if let Some(own) = own
                        && found.is_none_or(|(highest, _)| own.to > highest)
                    {
                        found = Some((own.to, part.name));
                    }
                }
            }
        }
        found
    }

    /// Whether the hole goes on behind the tip of the screw
    fn tip_has_room(&self) -> Verdict {
        let least = self.screw.tip_room.unwrap_or(self.screw.pitch);
        let end = self.end_of_hole().map(|(end, _, name)| (end, name));
        let nearest = [end, self.jam()].into_iter().flatten();
        match nearest.max_by(|a, b| a.0.total_cmp(&b.0)) {
            None => Ok(()),
            Some((end, name)) => at_least(self.tip - end, least, || {
                format!("the room between the tip of the screw and {name}")
            }),
        }
    }

    /// The thinnest material around the axis at some heights of a part, outward from a radius. `most`
    /// is how far off the axis the wall of the hole may start
    fn thinnest(&self, lines: &Lines, layers: &[Stretch], [from, most]: [f64; 2]) -> Option<f64> {
        let size = |way: V2, height: f64| {
            let wall = lines.wall(way, height).filter(|own| own.from <= most)?;
            Some(wall.to - wall.from.max(from))
        };
        let step = 360. / AROUND as f64;
        let mut found: Option<(f64, f64, f64)> = None;
        for height in layers.iter().flat_map(|own| own.heights()) {
            for k in 0..AROUND {
                let degrees = step * (k as f64 + 0.37);
                if let Some(own) = size(way(degrees), height)
                    && found.is_none_or(|(least, ..)| own < least)
                {
                    found = Some((own, degrees, height));
                }
            }
        }
        let (mut thin, mut degrees, height) = found?;
        for part in 1..=6 {
            let finer = step / f64::from(1 << part);
            for next in [degrees - finer, degrees + finer] {
                if let Some(own) = size(way(next), height).filter(|own| *own < thin) {
                    (thin, degrees) = (own, next);
                }
            }
        }
        Some(thin)
    }

    /// Whether the hole of a thread is open on one side along more than half of its depth. `most` is
    /// how far off the axis its wall may start
    fn is_open(&self, lines: &Lines, layers: &[Stretch], most: f64) -> bool {
        // how much of the depth is open on each side, and how much there is in all
        let mut open = [0.; AROUND];
        let mut whole = 0.;
        let shares = layers.iter().flat_map(|own| {
            let share = own.length() / HEIGHTS as f64;
            own.heights().map(move |height| (height, share))
        });
        for (height, share) in shares {
            let has_wall = |way| lines.wall(way, height).is_some_and(|own| own.from <= most);
            let missing: Vec<usize> = (0..AROUND)
                .zip(ways(AROUND))
                .filter_map(|(k, way)| (!has_wall(way)).then_some(k))
                .collect();
            // above the part there is no wall on any side
            if missing.len() > 3 * AROUND / 4 {
                continue;
            }
            whole += share;
            missing.into_iter().for_each(|k| open[k] += share);
        }
        open.into_iter().fold(0., f64::max) * 2. > whole
    }

    /// The material around the recess, the shank and the thread
    fn walls_hold(&self) -> Verdict {
        let least = self.least_wall();
        let near = self.near();
        let mut thin: Vec<Thin<'_>> = Vec::new();
        let mut add = |size: Option<f64>, name: &'a Key, what: &'static str, least: f64| {
            thin.extend(size.map(|size| Thin {
                size,
                least,
                name,
                what,
            }));
        };
        let part = self.under_head();
        if self.screw.is_cone {
            let zone = Stretch {
                from: self.neck,
                to: 0.,
            };
            let found = self.thinnest(&part.lines, &[zone], [0., self.head + 0.5]);
            add(found, part.name, "countersink", least);
        } else if let Some(rim) = self.rim(&part.lines) {
            let zone = Stretch {
                from: 0.,
                to: rim.min(self.top),
            };
            let found = self.thinnest(&part.lines, &[zone], [0., self.recess_reach()]);
            add(found, part.name, "counterbore", least);
        }
        let end = self.end_of_hole();
        let end = end.map_or(self.tip, |(end, ..)| end.max(self.tip));
        for part in self.clamped() {
            let layers = part.layers_in(end, self.neck);
            let found = self.thinnest(&part.lines, &layers, [0., near]);
            add(found, part.name, "hole", least);
        }
        let last = self.last();
        match self.screw.hold {
            Hold::Plastic | Hold::Metal | Hold::Wood => {
                let layers = last.layers_in(end, self.neck);
                let found = self.thinnest(&last.lines, &layers, [0., near]);
                add(found, last.name, "thread", least);
                let is_open = self.is_open(&last.lines, &layers, near);
                add(is_open.then_some(0.), last.name, "thread", least);
            }
            Hold::Anchor { hole, depth } => {
                let zone = self.anchor_zone(depth)?;
                let bounds = [hole / 2., hole / 2. + GAP_WITHIN];
                let found = self.thinnest(&last.lines, &[zone], bounds);
                add(found, last.name, "anchor", least);
            }
            Hold::Insert { insert, grip } => {
                let zone = Stretch {
                    from: -grip - insert.length,
                    to: -grip,
                };
                let outer = insert.diameter / 2.;
                let found = self.thinnest(&last.lines, &[zone], [outer, outer]);
                let own = self.screw.least_wall.unwrap_or(insert.wall);
                add(found, last.name, "insert", own);
                let layers = last.layers_in(-grip, self.neck);
                let found = self.thinnest(&last.lines, &layers, [0., near]);
                add(found, last.name, "hole", least);
            }
            // the nut pulls on the face below it, and its pocket carries nothing
            Hold::Nut { grip, .. } => {
                let layers = last.layers_in(end.max(-grip), self.neck);
                let found = self.thinnest(&last.lines, &layers, [0., near]);
                add(found, last.name, "hole", least);
            }
        }
        let spare = |own: &Thin<'_>| own.size - own.least;
        let worst = thin
            .into_iter()
            .min_by(|a, b| spare(a).total_cmp(&spare(b)))
            .ok_or("nothing is around the screw")?;
        at_least(worst.size.max(0.), worst.least, || {
            format!("the material around the {} in {}", worst.what, worst.name)
        })
    }

    /// The material under the head, and below a hole that does not go through
    fn floor_holds(&self) -> Verdict {
        let least = self.least_wall();
        let part = self.under_head();
        let middle = f64::midpoint(self.radius, self.head);
        // how far off the axis the head rests, with the height there. A cone goes deepest at the edge of
        // the hole, where the least is left below it
        let seats: Vec<(f64, f64)> = if self.screw.is_cone {
            let inner = self.radius + 0.2;
            let radii = (0..HEIGHTS).map(|k| k as f64 / (HEIGHTS - 1) as f64);
            let radii = radii.map(|share| inner + (middle - inner) * share);
            radii.map(|radius| (radius, radius - self.head)).collect()
        } else {
            vec![(middle, 0.)]
        };
        let mut worst: Option<(f64, String)> = None;
        for way in ways(AROUND) {
            for &(radius, seat) in &seats {
                let stretches = part.lines.upright(way * radius);
                // what lies far below the head does not carry it, such as the floor of a wider hole
                let carries = |own: &&Stretch| own.from < seat - SKIN && own.to > seat - INSET;
                let Some(own) = stretches.iter().rev().find(carries) else {
                    continue;
                };
                let size = own.to.min(seat) - own.from;
                if worst.as_ref().is_none_or(|(thin, _)| size < *thin) {
                    worst = Some((size, format!("{} under the head", part.name)));
                }
            }
        }
        let last = self.last();
        if let Some((end, size, name)) = self.end_of_hole()
            && name == last.name
            && self.is_closed_at(end)
            && worst.as_ref().is_none_or(|(thin, _)| size < *thin)
        {
            worst = Some((size, format!("{name} below its hole")));
        }
        let (size, place) =
            worst.ok_or_else(|| format!("nothing of {} is under the head", part.name))?;
        at_least(size, least, || format!("the material of {place}"))
    }

    /// Whether the hole in the last part ends in what is on the axis at this height, with its walls all
    /// around right above it. Else the hole goes through, and that is another wall somewhere below
    fn is_closed_at(&self, end: f64) -> bool {
        let widest = match self.screw.hold {
            Hold::Plastic | Hold::Metal | Hold::Wood => 0.,
            Hold::Anchor { hole, .. } => hole / 2.,
            Hold::Insert { insert, .. } => insert.diameter / 2.,
            Hold::Nut { nut, .. } => corners(nut.flats) / 2.,
        };
        let reach = self.near().max(widest + 1.);
        let lines = &self.last().lines;
        let has_wall = |way: &V2| {
            let mut radii = (1..=HEIGHTS).map(|k| reach * k as f64 / HEIGHTS as f64);
            radii.any(|radius| {
                let stretches = lines.upright(*way * radius);
                stretches.iter().any(|own| own.holds(end + SKIN))
            })
        };
        2 * ways(AROUND).filter(has_wall).count() >= AROUND
    }

    /// Whether the tool gets to the head past all parts
    fn tool_fits(&self) -> Verdict {
        let [foot, end] = self.screw.tool_room();
        let options = RoundOptions {
            at: v3(0., 0., foot),
            ..RoundOptions::default()
        };
        let room = k::cylinder(self.screw.tool_diameter() * 0.5, end - foot, options);
        let room = room.and_then(|own| own.moved(Affine::onto(self.frame)));
        let room = room.map_err(text)?;
        for part in &self.parts {
            let shared: Vec<V3> = match room.interference(&part.solid, 0.).map_err(text)? {
                Interference::Clear(_) | Interference::Tight(_) => continue,
                Interference::Touching(at) => vec![at],
                Interference::Unknown(_) => {
                    return Err(format!(
                        "nobody can tell whether {} is in the way of the tool",
                        part.name
                    ));
                }
                Interference::Overlapping(_) => match room.intersect(&part.solid) {
                    Ok(shared) => shared.places().flatten().collect(),
                    Err(_) => vec![
                        room.closest_points(&part.solid)
                            .map_or(self.frame.origin(), |own| own.second),
                    ],
                },
            };
            let up = |p: V3| (p - self.frame.origin()).dot(self.frame.normal().vector());
            let first = shared.into_iter().map(up).min_by(f64::total_cmp);
            // what begins where the room of the tool ends is not in its way
            if let Some(height) = first
                && height - self.top < self.screw.access - GAP_WITHIN
            {
                return Err(format!(
                    "{} blocks the tool {} above the head, and it needs {}",
                    part.name,
                    mm((height - self.top).max(0.)),
                    mm(self.screw.access)
                ));
            }
        }
        Ok(())
    }
}
