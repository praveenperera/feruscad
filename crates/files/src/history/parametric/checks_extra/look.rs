//! Measures the parts around a screw along straight lines from its axis
//!
//! The SDK and a rebuild both ask here, so that they come to one verdict in the same words

use std::fmt;
use std::sync::Arc;

use feruscad_kernel::{
    self as k, Affine, Interference, Plane, Solid, V2, V3,
    lines::{Lines, Stretch, way, ways},
    trig, v2, v3,
};
use feruscad_units::Length;

use super::super::Rebuilt;
use super::super::fits::{GAP_WITHIN, tidy};
use super::super::frame::FrameError;
use super::super::{Key, PlannedPlane};
use super::fastener::{Hold, Insert, Nut, PlannedInstall, SizedScrew, Stock, corners};
use super::text;

/// How far a head may stand out and still count as flush, in mm. A printer cannot do better
const FLUSH: f64 = 0.05;

/// The least material around a screw, in mm: four lines of a nozzle of 0.4 mm
const LEAST_WALL: f64 = 1.6;

/// How many ways around the axis are measured
pub const SCREW_WAYS: usize = 48;

/// How many heights of a stretch are measured
const HEIGHTS: usize = 12;

/// How far from the end of a stretch the first height lies, in mm, as edges are often broken there
const INSET: f64 = 0.5;

/// Just below or above a face, in mm
const SKIN: f64 = 0.05;

/// How many ways around the axis are measured for a nut, which can turn until its corners have room
const AROUND_NUT: usize = 240;

/// The least radius that lets the core of a screw through, in pitches below that of its thread. The
/// core of an external ISO thread lies at 0.613, and the crests of a thread in the hole at 0.541
const CORE: f64 = 0.65;

/// How much of the side of a countersunk head may lie off its countersink and still count as lying
/// on it, as a share of the depth of the head. It tells 90 degrees from 82 and 100 at any size
const OFF_CONE: f64 = 0.03;

/// How many heights of a countersunk head are measured
const CONE_LEVELS: u32 = 64;

/// The share of the face under a head or a nut that has to be there
const LEAST_SEAT: f64 = 0.5;

/// What an answer about a screw looks at
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HardwareAsk {
    /// Whether the head rests on its face, has room, and lies flush in its recess
    Head,
    /// Whether the screw goes freely through the parts that it clamps
    Hole,
    /// How much of the thread holds
    Thread,
    /// The room between the tip and the end of the hole
    Tip,
    /// The material around the screw
    Wall,
    /// The material under the head and below the hole
    Floor,
}

impl HardwareAsk {
    /// The name in reports
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Hole => "hole",
            Self::Thread => "thread",
            Self::Tip => "tip",
            Self::Wall => "wall",
            Self::Floor => "floor",
        }
    }
}

/// Everything that is asked about a screw, in order. The last one is about the way of the tool to its
/// head, which has no name of its own
pub const SCREW_ASKS: [Option<HardwareAsk>; 7] = [
    Some(HardwareAsk::Head),
    Some(HardwareAsk::Hole),
    Some(HardwareAsk::Thread),
    Some(HardwareAsk::Tip),
    Some(HardwareAsk::Wall),
    Some(HardwareAsk::Floor),
    None,
];

/// A length that was measured, with its limit
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrewMeasure {
    /// It has to be as long at least
    AtLeast {
        /// What was measured
        found: Length,
        /// The limit
        limit: Length,
    },
    /// It may be as long at most
    AtMost {
        /// What was measured
        found: Length,
        /// The limit
        limit: Length,
    },
}

/// What came of one look at a screw
#[derive(Clone, Debug, PartialEq)]
pub struct ScrewFinding {
    /// Whether it is as it should be
    pub is_right: bool,
    /// The length that decides it, if one does
    pub measure: Option<ScrewMeasure>,
    /// Where, in the frame of the screw
    pub at: V3,
    /// For a person to read, after the length
    pub text: String,
}

/// Nobody can tell whether a part is in the way of the tool
#[derive(Clone, Debug, PartialEq)]
pub struct ToolUnclear {
    /// The part, or the tool itself
    pub about: String,
    /// Why
    pub why: String,
}

impl fmt::Display for ToolUnclear {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.about, self.why)
    }
}

impl fmt::Display for ScrewFinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.measure {
            Some(ScrewMeasure::AtLeast { found, limit }) => {
                write!(f, "{found} (should be at least {limit}) ")?;
            }
            Some(ScrewMeasure::AtMost { found, limit }) => {
                write!(f, "{found} (should be at most {limit}) ")?;
            }
            None => {}
        }
        f.write_str(&self.text)
    }
}

/// A length that was measured
fn measured(x: f64) -> Length {
    Length::mm(tidy((x * 1e4).round() / 1e4))
}

impl ScrewFinding {
    fn says(is_right: bool, text: String) -> Self {
        Self {
            is_right,
            measure: None,
            at: v3(0., 0., 0.),
            text,
        }
    }

    /// Something that is measured to about 0.02 mm, which facets of curves take up
    fn least(found: f64, least: f64, text: String) -> Self {
        Self {
            measure: Some(ScrewMeasure::AtLeast {
                found: measured(found),
                limit: measured(least),
            }),
            ..Self::says(found >= least - GAP_WITHIN, text)
        }
    }

    fn at(self, at: V3) -> Self {
        Self { at, ..self }
    }

    /// The same with another verdict than its length alone gives
    fn judged(self, is_right: bool) -> Self {
        Self { is_right, ..self }
    }
}

/// A length for a person to read
fn mm(x: f64) -> Length {
    Length::mm(tidy((x * 100.).round() / 100.))
}

/// Heights from one end to the other, off both ends
fn heights(zone: Stretch) -> impl Iterator<Item = f64> {
    let inset = INSET.min(zone.length() / 10.);
    let (low, high) = (zone.from + inset, zone.to - inset);
    (0..HEIGHTS).map(move |k| low + (high - low) * k as f64 / (HEIGHTS - 1) as f64)
}

/// The material that starts the wall of a hole: the first one outward
fn wall_of(lines: &Lines, way: V2, height: f64) -> Option<Stretch> {
    lines.outward(way, height).first().copied()
}

/// The place that far from the axis, at a height
fn beside(way: V2, radius: f64, height: f64) -> V3 {
    v3(way.x * radius, way.y * radius, height)
}

/// A place on the axis
fn on_axis(height: f64) -> V3 {
    v3(0., 0., height)
}

/// Where a part has material on circles around the axis, from below to above. Pieces that overlap are
/// one, such as the ridges of a thread with the material behind them
fn layers_at(lines: &Lines, radii: impl Iterator<Item = f64>) -> Vec<Stretch> {
    let mut all: Vec<Stretch> = radii
        .flat_map(|radius| ways(SCREW_WAYS / 2).map(move |way| way * radius))
        .flat_map(|at| lines.upright(at))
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

/// The layers of a part around its hole. A hole that is wider than usual has them farther out
fn layers_of(lines: &Lines, near: f64, far: f64) -> Vec<Stretch> {
    // limit the pitch on both sides of the usual hole so thin walls enter the sample
    let radii = |from: f64, to: f64| {
        let steps = ((to - from) / 0.25).ceil().max(1.) as u32;
        (1..=steps).map(move |k| from + (to - from) * f64::from(k) / f64::from(steps))
    };
    let close = layers_at(lines, std::iter::once(0.).chain(radii(0., near)));
    std::iter::once(close)
        .chain(radii(near, far).map(|radius| layers_at(lines, std::iter::once(radius))))
        .find(|own| !own.is_empty())
        .unwrap_or_default()
}

/// A length at a place of a part
#[derive(Clone, Copy)]
struct Spot<'a> {
    size: f64,
    at: V3,
    part: &'a str,
}

impl<'a> Spot<'a> {
    /// The first one of the smallest
    fn least(all: impl IntoIterator<Item = Self>) -> Option<Self> {
        all.into_iter().min_by(|a, b| a.size.total_cmp(&b.size))
    }

    /// The first one of the largest
    fn most(all: impl IntoIterator<Item = Self>) -> Option<Self> {
        all.into_iter().min_by(|a, b| b.size.total_cmp(&a.size))
    }
}

/// A part of the design around the screw
struct Around<'a> {
    name: &'a str,
    solid: Arc<Solid>,
    lines: Lines,
    /// Where it has material close to the hole, from below to above. A thin lid has a short one, and a
    /// hollow part has one for each of its walls
    layers: Vec<Stretch>,
}

impl<'a> Around<'a> {
    /// What of its layers lies between two heights, less what is thinner than a skin
    fn layers_in(&self, low: f64, high: f64) -> Vec<Stretch> {
        let own = self.layers.iter().filter_map(|own| own.within(low, high));
        own.filter(|own| own.length() > SKIN).collect()
    }

    /// Where its walls start all around the axis at some heights
    fn walls(&self, at: impl Iterator<Item = f64>) -> impl Iterator<Item = Spot<'a>> {
        at.flat_map(|height| ways(SCREW_WAYS).map(move |way| (way, height)))
            .filter_map(|(way, height)| self.wall(way, height))
    }

    fn wall(&self, way: V2, height: f64) -> Option<Spot<'a>> {
        let wall = wall_of(&self.lines, way, height)?;
        Some(Spot {
            size: wall.from,
            at: beside(way, wall.from, height),
            part: self.name,
        })
    }

    /// The narrowest place around the axis at some heights
    fn narrowest(&self, zones: &[Stretch]) -> Option<Spot<'a>> {
        Spot::least(self.walls(zones.iter().copied().flat_map(heights)))
    }

    /// How much of a flat ring around the axis has material right below or above a height
    fn seat(&self, ring: [f64; 2], height: f64) -> f64 {
        let radii = [0.3, 0.6, 0.9].map(|share| ring[0] + (ring[1] - ring[0]) * share);
        let places = radii
            .into_iter()
            .flat_map(|radius| ways(SCREW_WAYS).map(move |way| way * radius));
        let count = places
            .filter(|at| self.lines.upright(*at).iter().any(|own| own.holds(height)))
            .count();
        count as f64 / (radii.len() * SCREW_WAYS) as f64
    }
}

/// Everything about one screw in its own frame: the axis is z, the head is up, and it is measured
/// from zero
pub struct ScrewLook<'a> {
    screw: SizedScrew,
    /// The way of the head from where the screw is measured, with that as its origin
    frame: Plane,
    /// Every part that is there while the screw goes in. Those of the stack come first, from the head
    /// to the thread
    parts: Vec<Around<'a>>,
    /// How many parts the screw holds together
    stack: usize,
}

impl Rebuilt {
    pub(super) fn fastener(&self, own: &PlannedInstall) -> Result<(), String> {
        let parameters = self.model().parameters();
        let screw = SizedScrew::of(own, parameters)?;
        let facing = PlannedPlane::facing(own.at.clone(), own.into.reversed());
        let frame = facing.resolve(parameters).map_err(|e| match e {
            FrameError::Formula(why) => why.to_string(),
            FrameError::Shape(why) => why.to_string(),
        })?;
        let look = ScrewLook::new(
            screw,
            frame,
            self.wholes(&own.stack)?,
            self.wholes(&own.around)?,
        )?;
        for ask in SCREW_ASKS {
            k::check_budget().map_err(text)?;
            if let Some(found) = look.found(ask).map_err(text)?
                && !found.is_right
            {
                return Err(found.to_string());
            }
        }
        Ok(())
    }

    fn wholes<'a>(&self, names: &'a [Key]) -> Result<Vec<(&'a str, Arc<Solid>)>, String> {
        let own = |name: &'a Key| Ok((name.as_str(), self.whole(name)?.solid));
        names.iter().map(own).collect()
    }
}

impl<'a> ScrewLook<'a> {
    /// Prepares the parts for a screw in this frame. The stack goes from the part under its head to
    /// the one that holds its thread, which may be the same, and the others are all that may be in
    /// its way
    pub fn new(
        screw: SizedScrew,
        frame: Plane,
        stack: Vec<(&'a str, Arc<Solid>)>,
        around: Vec<(&'a str, Arc<Solid>)>,
    ) -> Result<Self, String> {
        if stack.is_empty() {
            return Err("a screw needs a part under its head".into());
        }
        let count = stack.len();
        let mut look = Self {
            screw,
            frame,
            parts: Vec::new(),
            stack: count,
        };
        // everything around the rim of a recess
        let far = look.recess_reach() + look.head();
        let past = match screw.hold {
            Hold::Anchor { depth, .. } => screw.length + depth,
            Hold::Nut { nut, grip } => grip + nut.height,
            Hold::Insert { insert, grip } => grip + insert.length,
            Hold::Cut(_) => 0.,
        };
        for (row, (name, solid)) in stack.into_iter().chain(around).enumerate() {
            let mut high = look.top() + 1.;
            if screw.is_cone() && row == 0 {
                // the head may lie deep below its face, where the mouth of the countersink is
                let up = |p: &V3| (*p - frame.origin()).dot(frame.normal().vector());
                high = solid.points().iter().map(up).fold(high, f64::max);
            }
            // a blind anchor bore has material near the axis only at its floor
            let anchor = match screw.hold {
                Hold::Anchor { hole, .. } if row + 1 == count => Some(hole / 2.),
                _ => None,
            };
            let reach = anchor.map_or(far, |radius| far.max(radius + 1.));
            let lines = Lines::new(&solid, frame, [look.tip().min(-past) - 1., high], reach);
            // sample beyond a small chamfer as well, so it does not lower the entry face
            let layers = if let Some(radius) = anchor {
                layers_at(&lines, [radius + SKIN, radius + INSET].into_iter())
            } else if row < count {
                layers_of(&lines, look.near(), far)
            } else {
                Vec::new()
            };
            look.parts.push(Around {
                name,
                solid,
                lines,
                layers,
            });
        }
        Ok(look)
    }

    /// What comes of a question, or none where it does not come up
    pub fn found(&self, ask: Option<HardwareAsk>) -> Result<Option<ScrewFinding>, ToolUnclear> {
        Ok(match ask {
            Some(HardwareAsk::Head) if self.screw.is_cone() => Some(self.cone()),
            Some(HardwareAsk::Head) => Some(self.flat_head()),
            Some(HardwareAsk::Hole) => self.hole(),
            Some(HardwareAsk::Thread) => Some(self.thread()),
            Some(HardwareAsk::Tip) => Some(self.end()),
            Some(HardwareAsk::Wall) => Some(self.wall()),
            Some(HardwareAsk::Floor) => Some(self.floor()),
            None => Some(self.tool()?),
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

    /// The radius of the head
    fn head(&self) -> f64 {
        self.screw.head.diameter / 2.
    }

    /// The top of the head
    fn top(&self) -> f64 {
        self.screw.head_top()
    }

    /// Where the shank starts
    fn neck(&self) -> f64 {
        -self.screw.head_depth()
    }

    /// Where the screw ends
    fn tip(&self) -> f64 {
        -self.screw.length
    }

    /// Where the thread of the screw is
    fn threaded(&self) -> Stretch {
        Stretch {
            from: self.tip(),
            to: (self.tip() + self.screw.thread).min(self.neck()),
        }
    }

    /// The least material around the screw
    fn least_wall(&self) -> f64 {
        self.screw.least_wall.unwrap_or(LEAST_WALL)
    }

    /// How far off the axis the wall of a hole for the shank or the thread may start, which is a
    /// little more than the coarsest clearance hole of its size has
    fn near(&self) -> f64 {
        self.screw.radius() + self.screw.pitch().max(1.)
    }

    /// How far off the axis the wall of a recess may start. Beyond it is something beside the head
    fn recess_reach(&self) -> f64 {
        self.screw.recess() / 2. + self.head()
    }

    /// The narrowest place around the axis at some heights, over all parts that are there
    fn narrowest(&self, zone: Stretch) -> Option<Spot<'a>> {
        Spot::least(self.parts.iter().filter_map(|part| part.narrowest(&[zone])))
    }

    /// A head with a flat face below it
    fn flat_head(&self) -> ScrewFinding {
        let part = self.under_head();
        let (head, top) = (self.head(), self.top());
        let seat = part.seat([self.screw.radius(), head], -SKIN);
        if seat < LEAST_SEAT {
            let share = (seat * 100.).round();
            let text = format!(
                "only {share}% of its head has a face of {} below it to rest on",
                part.name
            );
            return ScrewFinding::says(false, text);
        }
        if let Some(narrow) = self.narrowest(Stretch { from: 0., to: top })
            && narrow.size < head - GAP_WITHIN
        {
            let text = format!(
                "the head is {} wide, and {} leaves less room for it. Make the counterbore wider",
                mm(2. * head),
                narrow.part
            );
            return ScrewFinding::least(2. * narrow.size, 2. * head, text).at(narrow.at);
        }
        let Some(rim) = self.rim() else {
            let text = format!(
                "the head rests on a face of {} and stands {} above it",
                part.name,
                mm(top)
            );
            return ScrewFinding::says(true, text);
        };
        let out = top - rim.size;
        if out <= FLUSH {
            let text = "deep counterbore, so the head does not stand out".into();
            return ScrewFinding::least(rim.size, top, text)
                .judged(true)
                .at(rim.at);
        }
        let text = format!(
            "deep counterbore, so the head stands {} out of {}",
            mm(out),
            part.name
        );
        if self.screw.may_stand_out {
            let text = format!("{} {text}, as it may", mm(rim.size));
            return ScrewFinding::says(true, text).at(rim.at);
        }
        ScrewFinding::least(rim.size, top, text)
            .judged(false)
            .at(rim.at)
    }

    /// The lowest rim of a recess around the head, in height above its foot. None when the head lies
    /// on a face with no walls around it
    fn rim(&self) -> Option<Spot<'a>> {
        let part = self.under_head();
        let rims: Vec<Spot<'a>> = ways(SCREW_WAYS)
            .filter_map(|way| {
                let wall =
                    wall_of(&part.lines, way, SKIN).filter(|own| own.from < self.recess_reach())?;
                let off = wall.from + SKIN.min(wall.length() / 2.);
                let stretches = part.lines.upright(way * off);
                let high = stretches.iter().find(|own| own.holds(SKIN))?.to;
                Some(Spot {
                    size: high,
                    at: beside(way, off, high),
                    part: part.name,
                })
            })
            .collect();
        // a wall on one side only is something beside the head
        (4 * rims.len() >= 3 * SCREW_WAYS)
            .then(|| Spot::least(rims))
            .flatten()
    }

    /// A head that is a cone of 90 degrees
    fn cone(&self) -> ScrewFinding {
        let part = self.under_head();
        let (head, deep) = (self.head(), -self.neck());
        let step = deep / f64::from(CONE_LEVELS);
        let levels = || (0..CONE_LEVELS).map(|k| -step * (f64::from(k) + 0.5));
        // only the seat can let the head stand out. Other parts must clear the cone as placed
        let blocked = self.parts[1..]
            .iter()
            .flat_map(|other| other.walls(levels()))
            .find(|wall| wall.size < head + wall.at.z - GAP_WITHIN);
        if let Some(wall) = blocked {
            let text = format!(
                "{} leaves less room for the countersunk head. Make room for the cone there",
                wall.part
            );
            return ScrewFinding::least(2. * wall.size, 2. * (head + wall.at.z), text).at(wall.at);
        }
        let gone = || {
            let text = format!(
                "{} has no countersink below its head, which goes into the part",
                part.name
            );
            ScrewFinding::says(false, text)
        };
        // how far the cone has to rise to have room at a place, which is negative where it has some
        let rise = |way: V2, height: f64| {
            let wall = part.wall(way, height)?;
            Some((head + height - wall.size, way, wall.at))
        };
        let higher = |a: &(f64, V2, V3), b: &(f64, V2, V3)| b.0.total_cmp(&a.0);
        let near: Vec<_> = ways(SCREW_WAYS)
            .flat_map(|way| levels().filter_map(move |height| rise(way, height)))
            .collect();
        let Some(mut highest) = near.iter().copied().min_by(higher) else {
            return gone();
        };
        // closer to the edge that the cone rests on
        for round in 1..=8 {
            let finer = step / f64::from(1 << round);
            let (_, way, V3 { z, .. }) = highest;
            let next = [z - finer, z + finer].into_iter();
            let next = next.filter(|own| *own < 0. && *own > -deep);
            let all = std::iter::once(highest).chain(next.filter_map(|own| rise(way, own)));
            highest = all.min_by(higher).unwrap_or(highest);
        }
        let (up, _, at) = highest;
        if up < -0.5 {
            let text = format!(
                "the head sinks {} deeper into {} than the design has it. Make the countersink {} wide where the head has its top",
                mm(-up),
                part.name,
                mm(2. * head)
            );
            return ScrewFinding::says(false, text).at(at);
        }
        let Some(face) = self.face() else {
            return gone();
        };
        let out = up - face;
        let mouth = Spot::least(part.walls(std::iter::once(face - 0.01)));
        let mouth = mouth.map_or(String::new(), |own| {
            format!(
                " and {} at the mouth of the countersink in {}",
                mm(2. * own.size),
                part.name
            )
        });
        let sizes = format!("with {} across the head{mouth}", mm(2. * head));
        let is_flush = out <= FLUSH;
        if !is_flush && !self.screw.may_stand_out {
            let text = format!("is how far the head stands out, {sizes}. Make that deeper");
            return ScrewFinding {
                measure: Some(ScrewMeasure::AtMost {
                    found: measured(out),
                    limit: measured(FLUSH),
                }),
                ..ScrewFinding::says(false, text).at(at)
            };
        }
        // a cone with another angle touches along an edge only
        let touching = near.iter().filter(|own| up - own.0 <= OFF_CONE * deep);
        let rows = f64::from(CONE_LEVELS) * SCREW_WAYS as f64;
        if (touching.count() as f64 / rows) < 0.35 {
            let text = format!(
                "the countersink in {} does not lie on the sides of the head, {sizes}. For ISO 10642 it has 90 degrees",
                part.name
            );
            return ScrewFinding::says(false, text).at(at);
        }
        let text = if is_flush {
            format!("the head lies flush or lower, {sizes}")
        } else {
            format!("the head stands {} out, as it may, {sizes}", mm(out))
        };
        ScrewFinding::says(true, text).at(at)
    }

    /// The lowest place of the face around a countersunk head
    fn face(&self) -> Option<f64> {
        ways(SCREW_WAYS)
            .filter_map(|way| {
                // the wall of a deeper seat goes straight up from the edge of the head
                let stretches = self.under_head().lines.upright(way * (self.head() + 0.2));
                let below = stretches.iter().filter(|own| own.from < self.neck() / 2.);
                below.map(|own| own.to).max_by(f64::total_cmp)
            })
            .min_by(f64::total_cmp)
    }

    /// Whether the screw goes freely through all parts that it clamps
    fn hole(&self) -> Option<ScrewFinding> {
        let (last, neck) = (self.last(), self.neck());
        // the last part is also clamped ahead of the nut or a recessed insert
        let behind = match self.screw.hold {
            Hold::Nut { grip, .. } if -grip < neck => Some(last.layers_in(-grip, neck)),
            Hold::Insert { grip, .. } => {
                Some(last.layers_in(-grip, neck)).filter(|own| !own.is_empty())
            }
            Hold::Nut { .. } | Hold::Anchor { .. } | Hold::Cut(_) => None,
        };
        let through = self.clamped().iter();
        let through = through.map(|part| (part, part.layers_in(self.tip(), neck)));
        let mut narrow = Vec::new();
        for (part, mut layers) in through.chain(behind.map(|layers| (last, layers))) {
            // a lid that is no thicker than a countersunk head has only the wall around that
            if layers.is_empty() && self.screw.is_cone() && part.name == self.under_head().name {
                layers = part.layers_in(neck, self.top());
            }
            let Some(own) = part.narrowest(&layers) else {
                let text = format!("the screw does not go through {}", part.name);
                return Some(ScrewFinding::says(false, text));
            };
            narrow.push(own);
        }
        let Spot { size, at, part } = Spot::least(narrow)?;
        let radius = self.screw.radius();
        let text = if size >= radius - GAP_WITHIN / 2. {
            format!("is the narrowest hole that it clamps through, in {part}")
        } else {
            format!(
                "is the hole in {part}, so the thread holds on to it and does not clamp. Make it a clearance hole"
            )
        };
        Some(ScrewFinding::least(2. * size, 2. * radius, text).at(at))
    }

    fn thread(&self) -> ScrewFinding {
        let below = |grip: f64, length: f64| Stretch {
            from: -grip - length,
            to: -grip,
        };
        match self.screw.hold {
            Hold::Cut(stock) => self.cut_thread(stock),
            Hold::Anchor { hole, depth } => self.in_anchor(hole, depth),
            Hold::Insert { insert, grip } => self.in_insert(below(grip, insert.length), insert),
            Hold::Nut { nut, grip } => self.in_nut(below(grip, nut.height), nut),
        }
    }

    /// The least radius of a hole that lets the screw in. Wood can compress around a narrower pilot
    /// than a machine thread allows
    fn pilot_floor(&self) -> f64 {
        if matches!(self.screw.hold, Hold::Cut(Stock::Wood)) {
            0.60 * self.screw.radius()
        } else {
            self.screw.radius() - CORE * self.screw.pitch()
        }
    }

    /// The thread that a hole in the last part has or gets
    fn cut_thread(&self, stock: Stock) -> ScrewFinding {
        let part = self.last();
        let (radius, pitch) = (self.screw.radius(), self.screw.pitch());
        let is_wood = stock == Stock::Wood;
        let (times, what) = match stock {
            Stock::Plastic => (1.5, "in plastic"),
            Stock::Metal => (1., "in metal"),
            Stock::Wood => (2., "in wood"),
        };
        let least = self.screw.least_thread.unwrap_or(times * 2. * radius);
        let Stretch {
            from: low,
            to: high,
        } = self.threaded();
        let floor = self.end_of_hole().map_or(low, |(end, _)| end.size.max(low));
        let pilot = self.pilot_floor();
        let hole = Length::mm(2. * radius - pitch);
        if let Some(narrow) = part.narrowest(&part.layers_in(floor, high))
            && narrow.size < pilot - GAP_WITHIN
        {
            let text = if is_wood {
                format!(
                    "is too narrow in {}. Use a wood pilot hole about 65–75% of the nominal screw diameter",
                    part.name
                )
            } else {
                format!(
                    "is the narrowest place of the hole {what} in {}, which the core of the screw does not get through. Make it a hole of {hole}",
                    part.name
                )
            };
            return ScrewFinding::least(2. * narrow.size, 2. * pilot, text).at(narrow.at);
        }
        // count wood only where the pilot is at most nominal minus one pitch. For machine threads,
        // probe just inside the crests
        let probe = if is_wood {
            radius - 0.5 * pitch + GAP_WITHIN
        } else {
            radius - 0.2 * pitch
        };
        let mut whole = 0.;
        for way in ways(SCREW_WAYS) {
            let mut held: Vec<Stretch> = Vec::new();
            let stretches = part.lines.upright(way * probe);
            for own in stretches.iter().filter_map(|own| own.within(floor, high)) {
                // the grooves of a thread that is there already count along
                match held.last_mut() {
                    Some(last) if own.from - last.to < 1.05 * pitch => last.to = own.to,
                    _ => held.push(own),
                }
            }
            whole += held.iter().map(|own| own.length()).sum::<f64>();
        }
        let engaged = whole / SCREW_WAYS as f64;
        let text = if engaged >= least - GAP_WITHIN {
            format!("of thread hold {what} in {}", part.name)
        } else if is_wood {
            format!(
                "of thread hold in {}. Use a wood pilot hole about 65–75% of the nominal screw diameter and check the screw reach",
                part.name
            )
        } else {
            format!(
                "of thread hold {what} in {}. Take a longer screw or a deeper hole of {hole}",
                part.name
            )
        };
        ScrewFinding::least(engaged, least, text).at(on_axis((floor + high) / 2.))
    }

    /// How much of the thread lies in a zone
    fn overlap(&self, zone: Stretch) -> f64 {
        let own = self.threaded().within(zone.from, zone.to);
        own.map_or(0., Stretch::length)
    }

    fn anchor_zone(&self, depth: f64) -> Option<Stretch> {
        let to = self.last().layers.last()?.to;
        Some(Stretch {
            from: to - depth,
            to,
        })
    }

    fn in_anchor(&self, hole: f64, depth: f64) -> ScrewFinding {
        let part = self.last();
        let missing = || {
            let (hole, depth) = (Length::mm(hole), Length::mm(depth));
            let text = format!(
                "the anchor needs a plain hole of {hole}, {depth} deep in {}",
                part.name
            );
            ScrewFinding::says(false, text)
        };
        let Some(zone) = self.anchor_zone(depth) else {
            return missing();
        };
        let radius = hole / 2.;
        let inset = GAP_WITHIN.min(zone.length() / 4.);
        // leave room for a broken or curved entry edge, but check the full depth
        for height in heights(zone).chain([zone.from + inset]) {
            for way in ways(SCREW_WAYS) {
                let wall = wall_of(&part.lines, way, height);
                if wall.is_none_or(|own| (own.from - radius).abs() > GAP_WITHIN) {
                    return missing().at(beside(way, radius, height));
                }
            }
        }
        let text = format!(
            "of screw thread reach into the anchor in {}. Pull-out strength depends on the anchor rating and substrate",
            part.name
        );
        let overlap = self.overlap(zone);
        // for full embedment measure from the entry face even when the cone extends into the bore. An
        // explicit engagement counts only thread
        let reach = if self.screw.least_thread.is_none()
            && self.screw.is_cone()
            && zone.to > self.neck()
            && overlap > 0.
            && self.threaded().to >= self.neck() - GAP_WITHIN
        {
            zone.to - self.tip().max(zone.from)
        } else {
            overlap
        };
        let least = self.screw.least_thread.unwrap_or(depth);
        let found = ScrewFinding::least(reach, least, text).at(on_axis(zone.to));
        // even a requested overlap smaller than the sampling tolerance needs thread
        let is_right = found.is_right && reach > 0.;
        found.judged(is_right)
    }

    fn in_insert(&self, zone: Stretch, insert: Insert) -> ScrewFinding {
        let part = self.last();
        let middle = on_axis(f64::midpoint(zone.from, zone.to));
        // the widest and the narrowest place of the hole
        let (mut wide, mut narrow) = (0_f64, f64::INFINITY);
        for height in heights(zone) {
            for way in ways(SCREW_WAYS) {
                let wall = wall_of(&part.lines, way, height);
                let from = wall.map_or(f64::INFINITY, |own| own.from);
                (wide, narrow) = (wide.max(from), narrow.min(from));
            }
        }
        let (right, long) = (Length::mm(insert.hole), Length::mm(insert.length));
        if wide > insert.diameter / 2. - 0.1 {
            let text = format!(
                "the insert finds nothing to hold on to in {}. It needs a hole of {right}, {long} deep",
                part.name
            );
            return ScrewFinding::says(false, text).at(middle);
        }
        if narrow < insert.hole / 2. - 0.2 {
            let text = format!(
                "the hole for the insert in {} is only {} wide or ends too early. It needs one of {right}, {long} deep",
                part.name,
                mm(2. * narrow)
            );
            return ScrewFinding::says(false, text).at(middle);
        }
        let least = self.screw.least_thread.unwrap_or(zone.length());
        let text = format!(
            "of thread hold in the insert in {}, which is {long} long",
            part.name
        );
        ScrewFinding::least(self.overlap(zone), least, text).at(middle)
    }

    /// The size of the largest nut that has room between two heights when it may turn, as a share of
    /// the size of this one, with the part and the place that keep it from being larger
    fn nut_room(&self, zone: Stretch, flat: f64) -> Option<Spot<'a>> {
        // a nut stands with a corner on the way at 0 degrees, and is the same after 60
        let reach = |degrees: f64| flat / trig::sin_cos_degrees(degrees.rem_euclid(60.) - 30.).1;
        let step = 360. / AROUND_NUT as f64;
        let walls: Vec<(f64, Spot<'a>)> = (0..AROUND_NUT)
            .filter_map(|k| {
                let degrees = step * (k as f64 + 0.37);
                let own = way(degrees);
                let all = self.parts.iter();
                let all = all.flat_map(|part| heights(zone).filter_map(|at| part.wall(own, at)));
                Some((degrees, Spot::least(all)?))
            })
            .collect();
        // half a degree moves a corner by less than what a facet takes
        let turns = (0..120).map(|k| f64::from(k) / 2.);
        let rooms = turns.filter_map(|turn| {
            Spot::least(walls.iter().map(|&(degrees, wall)| Spot {
                size: wall.size / reach(degrees - turn),
                ..wall
            }))
        });
        rooms.max_by(|a, b| a.size.total_cmp(&b.size))
    }

    fn in_nut(&self, zone: Stretch, nut: Nut) -> ScrewFinding {
        let part = self.last();
        let (flat, wide) = (nut.flats / 2., corners(nut.flats));
        if let Some(Spot { size, at, part }) = self.narrowest(zone)
            && size < flat - GAP_WITHIN
        {
            let text = format!(
                "is all the room that {part} leaves for the nut across its flats. Make its pocket wider"
            );
            return ScrewFinding::least(2. * size, 2. * flat, text).at(at);
        }
        if let Some(Spot { size, at, part }) = self.nut_room(zone, flat)
            && size * wide < wide - 2. * GAP_WITHIN
        {
            let text = format!(
                "is all the room that {part} leaves for the nut across its corners, however it turns. Make its pocket a hexagon, or wider"
            );
            return ScrewFinding::least(size * wide, wide, text).at(at);
        }
        let seat = part.seat([self.screw.radius(), flat], zone.to + SKIN);
        if seat < LEAST_SEAT {
            let share = (seat * 100.).round();
            let text = format!(
                "only {share}% of the nut has a face of {} to pull on",
                part.name
            );
            return ScrewFinding::says(false, text).at(on_axis(zone.to));
        }
        let least = self.screw.least_thread.unwrap_or(zone.length());
        let text = format!(
            "of thread hold in the nut, which is {} high",
            mm(zone.length())
        );
        let middle = on_axis(f64::midpoint(zone.from, zone.to));
        ScrewFinding::least(self.overlap(zone), least, text).at(middle)
    }

    /// The first material on the axis below the head by its height, and how thick it is there
    fn end_of_hole(&self) -> Option<(Spot<'a>, f64)> {
        let ends = self.parts.iter().filter_map(|part| {
            let on_the_axis = part.lines.upright(v2(0., 0.));
            let mut below = on_the_axis.iter().rev();
            let own = below.find_map(|own| own.within(f64::NEG_INFINITY, self.neck()))?;
            let end = Spot {
                size: own.to,
                at: on_axis(own.to),
                part: part.name,
            };
            Some((end, own.length()))
        });
        ends.min_by(|(a, _), (b, _)| b.size.total_cmp(&a.size))
    }

    /// The highest material beside the axis below the head, including beyond the required tip room
    fn jam(&self) -> Option<Spot<'a>> {
        // a sloped tip needs less room than the full pilot
        let radii = [0.4, 0.8].map(|share| share * self.pilot_floor());
        let places = move || {
            let all = radii.into_iter();
            all.flat_map(|radius| ways(SCREW_WAYS / 4).map(move |way| (way, radius)))
        };
        let all = self
            .parts
            .iter()
            .flat_map(|part| places().map(move |place| (part, place)));
        Spot::most(all.filter_map(|(part, (way, radius))| {
            let stretches = part.lines.upright(way * radius);
            let mut below = stretches
                .iter()
                .rev()
                .filter_map(|own| own.within(f64::NEG_INFINITY, self.neck()));
            let own = below.find(|own| own.from < self.tip() || own.length() > SKIN)?;
            Some(Spot {
                size: own.to,
                at: beside(way, radius, own.to),
                part: part.name,
            })
        }))
    }

    /// Whether the hole goes on behind the tip of the screw
    fn end(&self) -> ScrewFinding {
        let least = self.screw.tip_room.unwrap_or(self.screw.pitch());
        let bottom = self.end_of_hole().map(|(end, _)| end);
        let jam = self
            .jam()
            .filter(|jam| bottom.is_none_or(|end| jam.size > end.size));
        let Some(Spot { size, at, part }) = jam.or(bottom) else {
            return ScrewFinding::says(true, "nothing is in the way of its tip".into());
        };
        let left = self.tip() - size;
        let text = if jam.is_some() && left < 0. {
            format!(
                "are left between its tip and {part}, so it stops before it clamps. The hole gets too narrow for the screw {} below where the screw is measured from. Make it wider there, or take a shorter screw",
                mm(-size)
            )
        } else if left >= least - GAP_WITHIN {
            format!("are left between its tip and {part}")
        } else {
            format!(
                "are left between its tip and {part}, so it stops before it clamps. The hole ends {} below where the screw is measured from. Make it deeper, or take a shorter screw",
                mm(-size)
            )
        };
        ScrewFinding::least(left, least, text).at(at)
    }

    /// The thinnest material around the axis at some heights, outward from a radius. `most` is how far
    /// off the axis the wall of the hole may start
    fn thinnest(
        &self,
        part: &Around<'a>,
        zones: &[Stretch],
        [radius, most]: [f64; 2],
    ) -> Option<Spot<'a>> {
        let size = |degrees: f64, height: f64| {
            let wall = wall_of(&part.lines, way(degrees), height).filter(|own| own.from <= most)?;
            Some((wall.to - wall.from.max(radius), degrees, height))
        };
        let thinner = |a: &(f64, f64, f64), b: &(f64, f64, f64)| a.0.total_cmp(&b.0);
        let step = 360. / SCREW_WAYS as f64;
        let found = zones.iter().copied().flat_map(heights).flat_map(|height| {
            (0..SCREW_WAYS).filter_map(move |k| size(step * (k as f64 + 0.37), height))
        });
        let mut found = found.min_by(thinner)?;
        for round in 1..=6 {
            let finer = step / f64::from(1 << round);
            let (_, degrees, height) = found;
            let beside = [degrees - finer, degrees + finer].map(|next| size(next, height));
            let all = std::iter::once(found).chain(beside.into_iter().flatten());
            found = all.min_by(thinner)?;
        }
        let (size, degrees, height) = found;
        Some(Spot {
            size,
            at: beside(way(degrees), radius.max(self.screw.radius()), height),
            part: part.name,
        })
    }

    /// A side where the hole of a thread is open along more than half of its depth, as a place without
    /// material. `most` is how far off the axis its wall may start
    fn opening(&self, part: &Around<'a>, zones: &[Stretch], most: f64) -> Option<Spot<'a>> {
        // how much of the depth is open on each side, and how much there is in all
        let mut open = [0.; SCREW_WAYS];
        let mut last = None;
        let mut whole = 0.;
        for (height, share) in zones.iter().flat_map(|&own| {
            heights(own).map(move |height| (height, own.length() / HEIGHTS as f64))
        }) {
            let has_wall =
                |way| wall_of(&part.lines, way, height).is_some_and(|own| own.from <= most);
            let missing: Vec<usize> = ways(SCREW_WAYS)
                .enumerate()
                .filter_map(|(k, way)| (!has_wall(way)).then_some(k))
                .collect();
            // above the part there is no wall on any side
            if missing.len() > 3 * SCREW_WAYS / 4 {
                continue;
            }
            whole += share;
            last = Some(height);
            missing.into_iter().for_each(|k| open[k] += share);
        }
        let (way, widest) = ways(SCREW_WAYS)
            .zip(open)
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        (2. * widest > whole).then_some(Spot {
            size: 0.,
            at: beside(way, self.screw.radius(), last?),
            part: part.name,
        })
    }

    /// The material around the recess, the shank and the thread
    fn wall(&self) -> ScrewFinding {
        let (least, near, neck) = (self.least_wall(), self.near(), self.neck());
        let hole = |part: &Around<'a>, low: f64, what: &'static str| {
            let layers = part.layers_in(low, neck);
            (self.thinnest(part, &layers, [0., near]), least, what)
        };
        let part = self.under_head();
        let recess = if self.screw.is_cone() {
            let zone = Stretch { from: neck, to: 0. };
            let found = self.thinnest(part, &[zone], [0., self.head() + 0.5]);
            (found, least, "countersink")
        } else {
            let zone = self.rim().map(|rim| Stretch {
                from: 0.,
                to: rim.size.min(self.top()),
            });
            let found = zone.and_then(|own| self.thinnest(part, &[own], [0., self.recess_reach()]));
            (found, least, "counterbore")
        };
        let end = self.end_of_hole();
        let end = end.map_or(self.tip(), |(end, _)| end.size.max(self.tip()));
        let mut all = vec![recess];
        all.extend(self.clamped().iter().map(|part| hole(part, end, "hole")));
        let last = self.last();
        match self.screw.hold {
            Hold::Cut(_) => {
                let open = self.opening(last, &last.layers_in(end, neck), near);
                all.extend([hole(last, end, "thread"), (open, least, "thread")]);
            }
            Hold::Anchor { hole, depth } => {
                let zone = self.anchor_zone(depth);
                let bounds = [hole / 2., hole / 2. + GAP_WITHIN];
                let found = zone.and_then(|own| self.thinnest(last, &[own], bounds));
                all.push((found, least, "anchor"));
            }
            Hold::Insert { insert, grip } => {
                let zone = Stretch {
                    from: -grip - insert.length,
                    to: -grip,
                };
                let found = self.thinnest(last, &[zone], [insert.diameter / 2.; 2]);
                let own = self.screw.least_wall.unwrap_or(insert.wall);
                all.extend([(found, own, "insert"), hole(last, -grip, "hole")]);
            }
            // the nut pulls on the face below it, and its pocket carries nothing
            Hold::Nut { grip, .. } => all.push(hole(last, end.max(-grip), "hole")),
        }
        let found = all.into_iter();
        let found = found.filter_map(|(thin, least, what)| Some((thin?, least, what)));
        let spare = |(thin, least, _): &(Spot<'a>, f64, &str)| thin.size - least;
        let worst = found.min_by(|a, b| spare(a).total_cmp(&spare(b)));
        let Some((Spot { size, at, part }, least, what)) = worst else {
            return ScrewFinding::says(false, "nothing is around the screw".into());
        };
        let text = format!("of material around the {what} in {part}");
        ScrewFinding::least(size.max(0.), least, text).at(at)
    }

    /// The material under the head, and below a hole that does not go through
    fn floor(&self) -> ScrewFinding {
        let part = self.under_head();
        let (radius, head) = (self.screw.radius(), self.head());
        let middle = f64::midpoint(radius, head);
        // how far off the axis the head rests, with the height there. A cone goes deepest at the edge of
        // the hole, where the least is left below it
        let seats: Vec<(f64, f64)> = if self.screw.is_cone() {
            let inner = radius + 0.2;
            let shares = (0..HEIGHTS).map(|k| k as f64 / (HEIGHTS - 1) as f64);
            let radii = shares.map(|share| inner + (middle - inner) * share);
            radii.map(|radius| (radius, radius - head)).collect()
        } else {
            vec![(middle, 0.)]
        };
        let places = ways(SCREW_WAYS).flat_map(|way| seats.iter().map(move |&own| (way, own)));
        let under = Spot::least(places.filter_map(|(way, (radius, seat))| {
            let stretches = part.lines.upright(way * radius);
            // what lies far below the head does not carry it, such as the floor of a wider hole
            let carries = |own: &&Stretch| own.from < seat - SKIN && own.to > seat - INSET;
            let own = stretches.iter().rev().find(carries)?;
            Some(Spot {
                size: own.to.min(seat) - own.from,
                at: beside(way, radius, own.from),
                part: part.name,
            })
        }));
        let below = self
            .end_of_hole()
            .filter(|(end, _)| end.part == self.last().name && self.is_closed_at(end.size))
            .map(|(end, size)| Spot { size, ..end });
        let both = [(under, "under its head"), (below, "below its hole")];
        let worst = both
            .into_iter()
            .filter_map(|(thin, what)| Some((thin?, what)))
            .min_by(|(a, _), (b, _)| a.size.total_cmp(&b.size));
        let Some((Spot { size, at, part }, what)) = worst else {
            let text = format!("nothing of {} is under its head", part.name);
            return ScrewFinding::says(false, text);
        };
        ScrewFinding::least(size, self.least_wall(), format!("of {part} {what}")).at(at)
    }

    /// Whether the hole in the last part ends in what is on the axis at this height, with its walls all
    /// around right above it. Else the hole goes through, and that is another wall somewhere below
    fn is_closed_at(&self, end: f64) -> bool {
        let widest = match self.screw.hold {
            Hold::Cut(_) => 0.,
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
        2 * ways(SCREW_WAYS).filter(has_wall).count() >= SCREW_WAYS
    }

    /// Where a part gets into the way of the tool first, in height above where the screw is measured
    fn in_the_way(&self, room: &Solid, part: &Around<'a>) -> Result<Option<Spot<'a>>, ToolUnclear> {
        let unclear = |why: String| ToolUnclear {
            about: part.name.into(),
            why,
        };
        let shared: Vec<V3> = match room.interference(&part.solid, 0.) {
            Ok(Interference::Clear(_) | Interference::Tight(_)) => return Ok(None),
            Ok(Interference::Touching(at)) => vec![at],
            Ok(Interference::Unknown(_)) => {
                let why = "nobody can tell whether it is in the way of the tool";
                return Err(unclear(why.into()));
            }
            Ok(Interference::Overlapping(_)) => match room.intersect(&part.solid) {
                Ok(shared) => shared.places().flatten().collect(),
                Err(_) => {
                    let closest = room.closest_points(&part.solid);
                    vec![closest.map_or(self.frame.origin(), |own| own.second)]
                }
            },
            Err(e) => return Err(unclear(e.to_string())),
        };
        let own = |p: V3| {
            let p = p - self.frame.origin();
            v3(
                p.dot(self.frame.x().vector()),
                p.dot(self.frame.y().vector()),
                p.dot(self.frame.normal().vector()),
            )
        };
        let first = Spot::least(shared.into_iter().map(own).map(|at| Spot {
            size: at.z,
            at,
            part: part.name,
        }));
        // what begins where the room of the tool ends is not in its way
        Ok(first.filter(|own| own.size - self.top() < self.screw.access - GAP_WITHIN))
    }

    /// Whether the tool gets to the head past all parts
    fn tool(&self) -> Result<ScrewFinding, ToolUnclear> {
        let (wide, access) = (mm(self.screw.tool_diameter()), self.screw.access);
        let room = self.screw.tool_room();
        let room = room.and_then(|own| own.moved(Affine::onto(self.frame)));
        let room = room.map_err(|e| ToolUnclear {
            about: "the room for the tool".into(),
            why: e.to_string(),
        })?;
        let mut blocked = Vec::new();
        for part in &self.parts {
            blocked.extend(self.in_the_way(&room, part)?);
        }
        blocked.sort_by(|a, b| a.size.total_cmp(&b.size));
        let Some((first, others)) = blocked.split_first() else {
            let access = Length::mm(access);
            let text = format!(
                "the way to its head is free for a tool of {wide}, up to {access} above it"
            );
            return Ok(ScrewFinding::says(true, text));
        };
        let others: Vec<&str> = others.iter().map(|own| own.part).collect();
        let more = if others.is_empty() {
            String::new()
        } else {
            format!(", and then {}", others.join(", "))
        };
        let name = first.part;
        let text = format!(
            "of room above its head, then {name} blocks the tool of {wide}{more}. Open a way for it, or put {name} on later"
        );
        let free = (first.size - self.top()).max(0.);
        Ok(ScrewFinding::least(free, access, text)
            .judged(false)
            .at(first.at))
    }
}
