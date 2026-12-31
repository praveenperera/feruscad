//! Draws the loops of a sketch as curves with rules that keep their form when a size changes

use std::f64::consts::TAU;

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{
    Formula, Key, PlannedLoop, PlannedProfile2d, PlannedSegment2d, PlannedSketch,
};
use feruscad_kernel::{V2, v2};

use super::super::formula::{Extreme, Formula as Expr, Function, Kind, Sign};
use super::super::recipe::{Along, Curve, CurveId, Part, PointId, Rule, Sketch};
use super::super::solve::middle_of;
use super::place::{Laid, Shift};
use super::{Drawing, SPECK, Translation};

/// Draws the arc through three places of a sketch
pub fn arc_through(sketch: &mut Sketch, [first, middle, last]: [PointId; 3]) -> Result<()> {
    let [a, b, c] = [first, middle, last].map(|own| sketch.place(own));
    let [x, y] = middle_of([a, b, c]);
    ensure!(x.is_finite() && y.is_finite(), "an arc has no middle");
    let center = sketch.point(x, y);
    let bend = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
    let (start, end) = if bend > 0.0 {
        (first, last)
    } else {
        (last, first)
    };
    let arc = sketch.curve(Curve::Arc { center, start, end });
    sketch.rules([Rule::Coincident(Part::Point(middle), Part::Curve(arc))]);
    Ok(())
}

/// A turn, in degrees
const TURN: f64 = 360.0;

/// The outline inside of a computed profile that only wraps one
pub fn plain(own: &PlannedLoop) -> &PlannedLoop {
    match own {
        PlannedLoop::Profile2d(profile) => match &**profile {
            PlannedProfile2d::Loop(inner) => plain(inner),
            _ => own,
        },
        _ => own,
    }
}

/// All loops of a sketch, the outline first
pub fn loops(sketch: &PlannedSketch) -> impl Iterator<Item = &PlannedLoop> {
    [sketch.outline()]
        .into_iter()
        .chain(sketch.holes())
        .map(plain)
}

/// Whether a native cut can take the region of a sketch away. Any other region needs a tool
pub fn is_one_simple_loop(sketch: &PlannedSketch) -> bool {
    sketch.holes().is_empty()
        && loops(sketch).all(|own| {
            matches!(
                own,
                PlannedLoop::Polygon(_)
                    | PlannedLoop::UnorientedPolygon(_)
                    | PlannedLoop::Circle { .. }
            )
        })
}

/// Where the outline of the source lies in the file, and what the names of its sizes start with
#[derive(Clone, Copy)]
pub(super) struct Sheet<'a> {
    pub laid: &'a Laid,
    pub step: &'a Key,
}

/// A place in the sketch of the file
#[derive(Clone)]
struct Spot {
    at: [Shift; 2],
    now: V2,
}

/// A place of a path
#[derive(Clone)]
struct Stop {
    /// Where the source draws it. No turn of the body changes this, so the form of a path shows best
    /// here
    source: [Shift; 2],
    spot: Spot,
}

impl Stop {
    /// Whether both are the same place, whatever the sizes are
    fn is_always_at(&self, other: &Self) -> Result<bool> {
        let [x, y] = [0, 1].map(|i| self.source[i].is_always(&other.source[i]));
        Ok(x? && y?)
    }

    /// The way from here to another place, in the source
    fn way_to(&self, other: &Self) -> Result<[Shift; 2]> {
        let [x, y] = [0, 1].map(|i| other.source[i].minus(&self.source[i]));
        Ok([x?, y?])
    }
}

/// A piece of a path, from where the one before it ends
struct Leg {
    /// What the names of its sizes start with
    name: String,
    /// A place on the way, for an arc
    through: Option<Stop>,
    to: Stop,
}

impl Leg {
    /// Whether another arc goes on along the circle of this one, whatever the sizes are
    fn goes_on(&self, from: &Stop, next: &Self) -> Result<bool> {
        let (Some(on), Some(beyond)) = (&self.through, &next.through) else {
            return Ok(false);
        };
        let places = [from, on, &self.to, beyond, &next.to];
        let [a, b, c, d, e] = places.map(|own| own.spot.now);
        let Some(center) = middle_between([a, b, c]) else {
            return Ok(false);
        };
        let radius = (a - center).len();
        let is_beside = |at: V2| ((at - center).len() - radius).abs() < SPECK;
        let turn = |from: V2, to: V2| (from - center).cross(to - center);
        let way = (b - a).cross(c - b).signum();
        // each part is less than half a turn, and all of them together are less than a whole one
        let parts = [(a, b), (b, c), (c, d), (d, e)];
        let is_short = parts.iter().all(|&(from, to)| turn(from, to) * way > SPECK);
        if !is_beside(d) || !is_beside(e) || !is_short || !is_partial(center, way, &parts) {
            return Ok(false);
        }
        is_always_alike(places)
    }
}

/// Whether some turns around a center make up less than a whole one
fn is_partial(center: V2, way: f64, parts: &[(V2, V2)]) -> bool {
    let angle = |&(from, to): &(V2, V2)| {
        let (from, to) = (from - center, to - center);
        feruscad_kernel::trig::atan2(from.cross(to) * way, from.dot(to))
    };
    parts.iter().map(angle).sum::<f64>() < TAU - SPECK
}

/// Whether the form between some places stays the same for all sizes, which only move and scale it
fn is_always_alike(places: [&Stop; 5]) -> Result<bool> {
    let [first, others @ ..] = places;
    let mut ways = Vec::new();
    for other in others {
        let way = first.way_to(other)?;
        ways.extend(way.iter().filter_map(Shift::formula).cloned());
    }
    Expr::are_multiples(ways)
}

/// The pieces of a path with one arc in place of several along one circle. The engine makes one wall
/// of these too
fn joined(home: &Stop, legs: Vec<Leg>) -> Result<Vec<Leg>> {
    let mut all: Vec<Leg> = Vec::new();
    for leg in legs {
        let from = all.iter().nth_back(1).map_or(home, |own| &own.to);
        let goes_on = match all.last() {
            Some(last) => last.goes_on(from, &leg)?,
            None => false,
        };
        match all.last_mut() {
            Some(last) if goes_on => {
                last.through = Some(std::mem::replace(&mut last.to, leg.to));
            }
            _ => all.push(leg),
        }
    }
    Ok(all)
}

/// The middle of the circle through three places
fn middle_between([from, through, to]: [V2; 3]) -> Option<V2> {
    let (a, b) = (through - from, to - from);
    let twice = 2.0 * a.cross(b);
    let (aa, bb) = (a.dot(a), b.dot(b));
    let way = v2(b.y * aa - a.y * bb, a.x * bb - b.x * aa);
    (twice.abs() > SPECK).then(|| from + way * (1.0 / twice))
}

impl Translation<'_> {
    /// Draws a loop and gives the corners that it has between two curves
    pub(super) fn draw(
        &mut self,
        drawing: &mut Drawing,
        sheet: Sheet<'_>,
        own: &PlannedLoop,
    ) -> Result<Vec<PointId>> {
        match plain(own) {
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let corners = names.iter().map(|name| drawing.point(name));
                let corners = corners.collect::<Result<Vec<_>>>()?;
                polygon(drawing, &corners);
                Ok(corners)
            }
            PlannedLoop::Circle { center, radius } => {
                let size = self.size(radius, &format!("{}_radius", sheet.step))?;
                self.circle(drawing, center, size)?;
                Ok(Vec::new())
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                radius,
            } => {
                let center = drawing.point(center)?;
                self.rounded(drawing, sheet, center, [width, height, radius])
            }
            PlannedLoop::Profile2d(profile) => match &**profile {
                PlannedProfile2d::Path {
                    start, segments, ..
                } => self.path(drawing, sheet, start, segments),
                PlannedProfile2d::Slot { from, to, width } => {
                    self.slot(drawing, sheet, [from, to], width)
                }
                PlannedProfile2d::RegularPolygon {
                    center,
                    radius,
                    sides,
                    rotation,
                } => self.regular(drawing, sheet, center, [radius, sides, rotation]),
                PlannedProfile2d::Ellipse { .. } => bail!("an ellipse is unsupported"),
                PlannedProfile2d::Boolean { .. } => {
                    bail!("a profile that combines two others is unsupported")
                }
                PlannedProfile2d::Offset { .. } => {
                    bail!("a profile that is offset from another one is unsupported")
                }
                PlannedProfile2d::Loop(_) => bail!("a profile wraps itself"),
            },
        }
    }

    /// Half of a length of the source as a size
    fn half(&mut self, of: &Formula, name: &str) -> Result<super::SizeId> {
        let two = Expr::amount(2.0, Kind::Number)?;
        let half = self.expr(of)?.both(Sign::Over, two);
        self.generated(half, name)
    }

    /// Four sides at half the width and height from the center, and four arcs whose centers are
    /// square to the ends of the sides
    fn rounded(
        &mut self,
        drawing: &mut Drawing,
        Sheet { laid, step }: Sheet<'_>,
        center: PointId,
        [width, height, radius]: [&Formula; 3],
    ) -> Result<Vec<PointId>> {
        let [x, y] = [self.value(width)? / 2.0, self.value(height)? / 2.0];
        let round = self.value(radius)?;
        let is_sharp = round.abs() < SPECK;
        ensure!(
            !is_sharp || radius.is_fixed(),
            "the radius {radius} of the corners is 0 now, so the sketch has no arc for it"
        );
        let half_width = self.half(width, &format!("{step}_half_width"))?;
        let half_height = self.half(height, &format!("{step}_half_height"))?;
        let middle = drawing.sketch.place(center);
        // where a place beside the center lies in the file
        let beside = |this: &Self, at: V2| -> Result<[f64; 2]> {
            let [zero, own] = [v2(0.0, 0.0), at].map(|at| laid.solved(at, &this.recipe));
            let (zero, own) = (zero?, own?);
            Ok([0, 1].map(|i| middle[i] + own[i] - zero[i]))
        };
        // the sides in the direction of the source, each with its ends and whether it runs along x
        let (u, v) = (x - round, y - round);
        let sides = [
            ([v2(-u, -y), v2(u, -y)], true),
            ([v2(x, -v), v2(x, v)], false),
            ([v2(u, y), v2(-u, y)], true),
            ([v2(-x, v), v2(-x, -v)], false),
        ];
        let mut ends = Vec::new();
        for ([from, to], _) in sides {
            let mut drawn = |at| -> Result<PointId> {
                let [x, y] = beside(self, at)?;
                Ok(drawing.sketch.point(x, y))
            };
            let start = drawn(from)?;
            ends.push([start, if is_sharp { start } else { drawn(to)? }]);
        }
        if is_sharp {
            // a sharp corner is the end of one side and the start of the next
            let starts: Vec<_> = ends.iter().map(|ends| ends[0]).collect();
            for (i, side) in ends.iter_mut().enumerate() {
                side[1] = starts[(i + 1) % 4];
            }
        }
        let is_level = |is_along_x: bool| is_along_x != laid.axes.is_swapped;
        for (&[start, end], (_, is_along_x)) in ends.iter().zip(sides) {
            let side = drawing.sketch.curve(Curve::Line { start, end });
            drawing.lines.push(([start, end], side));
            let along = drawing.aligned([start, end], is_level(is_along_x));
            let far = if is_along_x { half_height } else { half_width };
            let middle = Part::Point(center);
            drawing.sketch.rules([
                along,
                Rule::Distance(Part::Curve(side), middle, Along::Shortest, far),
            ]);
        }
        if is_sharp {
            return Ok(ends.iter().map(|ends| ends[0]).collect());
        }
        let size = self.size(radius, &format!("{step}_radius"))?;
        for (i, at) in [v2(u, -v), v2(u, v), v2(-u, v), v2(-u, -v)]
            .into_iter()
            .enumerate()
        {
            let [x, y] = beside(self, at)?;
            let middle = drawing.sketch.point(x, y);
            let (start, end) = (ends[i][1], ends[(i + 1) % 4][0]);
            let arc = arc(drawing, laid, middle, [start, end]);
            let starts_below = i % 2 == 0;
            let square = drawing.aligned([middle, start], is_level(!starts_below));
            let level = drawing.aligned([middle, end], is_level(starts_below));
            drawing
                .sketch
                .rules([square, level, Rule::Radius(arc, size)]);
        }
        Ok(Vec::new())
    }

    /// A place of the source in the file
    fn spot(&mut self, laid: &Laid, [x, y]: [&Formula; 2]) -> Result<Spot> {
        let at = self.in_file(laid, [x, y])?;
        let now = v2(at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?);
        Ok(Spot { at, now })
    }

    fn stop(&mut self, laid: &Laid, [x, y]: [&Formula; 2]) -> Result<Stop> {
        Ok(Stop {
            source: [self.shift(x)?, self.shift(y)?],
            spot: self.spot(laid, [x, y])?,
        })
    }

    /// A point that keeps its place
    fn stopped(&mut self, drawing: &mut Drawing, spot: &Spot, name: &str) -> Result<PointId> {
        let [x, y] = &spot.at;
        let point = drawing.sketch.point(spot.now.x, spot.now.y);
        self.pinned(&mut drawing.sketch, Part::Origin, point, [x, y], name)?;
        Ok(point)
    }

    /// Lines and arcs from place to place, with a last line if the path does not end where it starts
    fn path(
        &mut self,
        drawing: &mut Drawing,
        Sheet { laid, step }: Sheet<'_>,
        start: &[Formula; 2],
        segments: &[PlannedSegment2d],
    ) -> Result<Vec<PointId>> {
        let mut home = self.stop(laid, start.each_ref())?;
        let legs = segments.iter().enumerate().map(|(index, segment)| {
            let (PlannedSegment2d::LineTo { x, y } | PlannedSegment2d::ArcTo { x, y, .. }) =
                segment;
            let through = match segment {
                PlannedSegment2d::LineTo { .. } => None,
                PlannedSegment2d::ArcTo { through, .. } => {
                    Some(self.stop(laid, through.each_ref())?)
                }
            };
            Ok(Leg {
                name: format!("{step}_stop_{}", index + 1),
                through,
                to: self.stop(laid, [x, y])?,
            })
        });
        let mut legs = legs.collect::<Result<Vec<_>>>()?;
        if let [first, .., last] = legs.as_slice()
            && last.to.is_always_at(&home)?
            && let Some(before) = legs.iter().nth_back(1)
            && last.goes_on(&before.to, first)?
        {
            // the path starts in the middle of an arc
            home = first.to.clone();
            legs.rotate_left(1);
        }
        let legs = joined(&home, legs)?;

        let first = self.stopped(drawing, &home.spot, &format!("{step}_start"))?;
        let mut corners = vec![first];
        let (mut before, mut last) = (&home, first);
        for (index, Leg { name, through, to }) in legs.iter().enumerate() {
            let is_last = index + 1 == legs.len();
            let end = if is_last && to.is_always_at(&home)? {
                first
            } else {
                ensure!(
                    !is_last || (to.spot.now - home.spot.now).len() >= SPECK,
                    "the path ends at its start now, but other sizes can take the two apart"
                );
                let end = self.stopped(drawing, &to.spot, name)?;
                corners.push(end);
                end
            };
            match through {
                None => side(drawing, [last, end]),
                Some(through) => {
                    self.check_bend([before, through, to], name)?;
                    let places = [before, through, to].map(|own| own.spot.now);
                    let on = self.stopped(drawing, &through.spot, &format!("{name}_through"))?;
                    bent(drawing, [last, on, end], places)?;
                }
            }
            (before, last) = (to, end);
        }
        if last != first {
            side(drawing, [last, first]);
        }
        Ok(corners)
    }

    /// Fails unless an arc bends to the same side for any sizes
    ///
    /// The arc of a sketch goes around its middle in one direction. When its places come to lie the
    /// other way around, Fusion keeps the shape from before without a word
    fn check_bend(&self, stops: [&Stop; 3], name: &str) -> Result<()> {
        let [from, through, to] = stops;
        let ways = [from.way_to(through)?, from.way_to(to)?];
        let zero = Expr::amount(0.0, Kind::Length)?;
        let expr = |own: &Shift| own.formula().cloned().unwrap_or(zero.clone());
        // sizes only move and scale such an arc, and nothing mirrors it
        let all = ways.iter().flatten().map(expr).collect();
        if Expr::are_multiples(all)? {
            return Ok(());
        }
        let [[ax, ay], [bx, by]] = ways.each_ref().map(|own| own.each_ref().map(expr));
        let bend = ax.both(Sign::Times, by) - ay.both(Sign::Times, bx);
        ensure!(
            self.recipe.range(&bend).side().is_some(),
            "nothing in the source keeps the middle point of the arc {name} on one side of its chord"
        );
        Ok(())
    }

    /// Two sides beside the way between two centers, and an arc around each center
    fn slot(
        &mut self,
        drawing: &mut Drawing,
        Sheet { laid, step }: Sheet<'_>,
        ends: [&[Formula; 2]; 2],
        width: &Formula,
    ) -> Result<Vec<PointId>> {
        let [first, last] = ends.map(|at| self.spot(laid, at.each_ref()));
        let mut centers = Vec::new();
        for (name, spot) in ["from", "to"].into_iter().zip(self.apart([first?, last?])?) {
            let center = self.stopped(drawing, &spot, &format!("{step}_{name}"))?;
            centers.push((center, spot.now));
        }
        let [(a, from), (b, to)] = centers[..] else {
            bail!("a slot has two ends");
        };
        let radius = self.half(width, &format!("{step}_half_width"))?;
        let way = to - from;
        let side_way = way.left() * (self.recipe.length(radius)?.mm() / way.len());
        let mut at = |place: V2| drawing.sketch.point(place.x, place.y);
        // counterclockwise in the file, whatever the plane of the source does
        let [p, q, r, s] = [
            from - side_way,
            to - side_way,
            to + side_way,
            from + side_way,
        ]
        .map(&mut at);
        side(drawing, [p, q]);
        side(drawing, [r, s]);
        let axis = drawing.helper([a, b]);
        for (center, ends) in [(b, [q, r]), (a, [s, p])] {
            let [start, end] = ends;
            let arc = drawing.sketch.curve(Curve::Arc { center, start, end });
            let chord = drawing.helper(ends);
            drawing.sketch.rules([
                Rule::Perpendicular(axis, chord),
                Rule::Coincident(Part::Point(center), Part::Curve(chord)),
                Rule::Radius(arc, radius),
            ]);
        }
        Ok(Vec::new())
    }

    /// The centers of a slot in an order that keeps the way from the first to the second one from
    /// turning around, as Fusion would mirror the ends of the slot then
    fn apart(&self, [from, to]: [Spot; 2]) -> Result<[Spot; 2]> {
        let ways = [0, 1].map(|axis| to.at[axis].minus(&from.at[axis]));
        for way in &ways {
            let own = way.as_ref().ok().and_then(Shift::formula);
            if own.is_some_and(|own| self.recipe.range(own).side().is_some()) {
                return Ok([from, to]);
            }
        }
        let [is_plumb, is_level] = [0, 1].map(|axis| to.at[axis].is_always(&from.at[axis]));
        let axis = match (is_plumb?, is_level?) {
            (false, true) => 0,
            (true, false) => 1,
            _ => bail!(
                "nothing in the source keeps the way between the two ends of a slot from turning around"
            ),
        };
        let end = |which: Extreme| -> Result<Spot> {
            let mut at = from.at.clone();
            at[axis] = from.at[axis].or(which, &to.at[axis])?;
            let now = v2(at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?);
            Ok(Spot { at, now })
        };
        Ok([end(Extreme::Least)?, end(Extreme::Most)?])
    }

    /// Corners around a center, of which the first one is above it before the rotation
    fn regular(
        &mut self,
        drawing: &mut Drawing,
        Sheet { laid, step }: Sheet<'_>,
        center: &[Formula; 2],
        [radius, sides, rotation]: [&Formula; 3],
    ) -> Result<Vec<PointId>> {
        ensure!(
            sides.is_fixed(),
            "the number of sides {sides} follows parameters, and a sketch has a fixed number of lines"
        );
        let count = self.value(sides)?.round();
        let spot = self.spot(laid, center.each_ref())?;
        let middle = self.stopped(drawing, &spot, &format!("{step}_center"))?;
        let far = self.shift(radius)?;
        let rotation = self.expr(rotation)?;
        let mut corners = Vec::new();
        let mut angle = 0.0;
        while corners.len() < count as usize {
            let turn = rotation
                .clone()
                .both(Sign::Plus, Expr::amount(angle, Kind::Angle)?);
            let along = [
                far.scaled(&turn.clone().through(Function::Sin))?
                    .times(-1.0)?,
                far.scaled(&turn.through(Function::Cos))?,
            ];
            let [x, y] = laid.offset(along)?;
            let corner = drawing.sketch.point(
                spot.now.x + x.mm(&self.recipe)?,
                spot.now.y + y.mm(&self.recipe)?,
            );
            let name = format!("{step}_corner_{}", corners.len() + 1);
            let sketch = &mut drawing.sketch;
            self.pinned(sketch, Part::Point(middle), corner, [&x, &y], &name)?;
            corners.push(corner);
            angle += TURN / count;
        }
        polygon(drawing, &corners);
        Ok(corners)
    }
}

fn side(drawing: &mut Drawing, ends: [PointId; 2]) {
    let [start, end] = ends;
    let line = drawing.sketch.curve(Curve::Line { start, end });
    drawing.lines.push((ends, line));
}

/// The lines from each point to the next, and from the last to the first
fn polygon(drawing: &mut Drawing, corners: &[PointId]) {
    let next = corners.iter().cycle().skip(1);
    for (&start, &end) in corners.iter().zip(next) {
        side(drawing, [start, end]);
    }
}

/// An arc between points that the source has counterclockwise
fn arc(drawing: &mut Drawing, laid: &Laid, center: PointId, [start, end]: [PointId; 2]) -> CurveId {
    let (start, end) = if laid.axes.is_mirrored() {
        (end, start)
    } else {
        (start, end)
    };
    drawing.sketch.curve(Curve::Arc { center, start, end })
}

/// An arc between two points through one on the way, given where they are now
fn bent(
    drawing: &mut Drawing,
    [start, on, end]: [PointId; 3],
    [from, through, to]: [V2; 3],
) -> Result<()> {
    let center = middle_between([from, through, to]);
    let center = center.ok_or_eyre("the points of an arc lie on a line")?;
    let center = drawing.sketch.point(center.x, center.y);
    let (start, end) = if (through - from).cross(to - from) > 0.0 {
        (start, end)
    } else {
        (end, start)
    };
    let arc = drawing.sketch.curve(Curve::Arc { center, start, end });
    drawing
        .sketch
        .rules([Rule::Coincident(Part::Point(on), Part::Curve(arc))]);
    Ok(())
}
