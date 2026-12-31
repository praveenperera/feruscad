//! Cylinders and turned sketches around an axis that sizes turn in a level plane
//!
//! No construction plane has to follow the axis then. It is a line of the sketch that both of its ends
//! place, and the region beside it goes all the way around it

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{PlannedDirection, PlannedLoop, PlannedPlane};
use feruscad_kernel::{Direction, Placement, Plane, v3};

use super::super::formula::{Formula as Expr, Function, Kind, Sign};
use super::super::recipe::{Curve, Part, Sketch};
use super::grow::{AxisMotion, Drawn, Grown};
use super::outline::plain;
use super::place::{Extent, Extents, Frame, Laid, Shift, Span, Way};
use super::turned::{Bench, Lathe, Reach, laying};
use super::{Outline, SPECK, Translation};

/// Why no level plane holds the axis of a cylinder
const LEAVES_EVERY_PLANE: &str = "a plane that tilts with a parameter is unsupported. The ends of the cylinder follow parameters along all three axes, so no plane that keeps its direction holds both";

/// Why no level plane holds a sketch that turns around an axis
const TILTED: &str =
    "parameters tilt the plane of a sketch whose axis they turn, and only one of both can follow";

/// How long the guide is that a sketch turns around, in mm
const GUIDE: f64 = 10.0;

/// The axis of a cylinder in a plane that is level in the file
struct Chord {
    /// Where it starts and where its direction points to
    ends: [[Shift; 2]; 2],
    level: Shift,
    /// The turn that lays the plane down
    turn: Placement,
}

impl Translation<'_> {
    /// A cylinder whose axis turns with sizes, or nothing for any other extrusion
    pub(super) fn swinging(
        &mut self,
        drawn: Drawn<'_>,
        on: &PlannedPlane,
        height: &Shift,
        beside: &Frame,
    ) -> Result<Option<Grown>> {
        let noted = self.assumptions.len();
        let Some((from, way, motion)) = self.swing(on)? else {
            return Ok(None);
        };
        let Some(radius) = self.centered_radius(drawn)? else {
            self.assumptions.truncate(noted);
            return Ok(None);
        };
        let is_whole = self.is_long(height, &way);
        if let AxisMotion::Reversible(_) = motion {
            if !is_whole {
                self.assumptions.truncate(noted);
                return Ok(None);
            }
            // A centered disc is unchanged by reversal. Project the end onto the
            // original normal so the extrusion can follow it through either sign.
            let n = drawn.state.plane.normal().vector();
            let signed = way[0]
                .times(n.x)?
                .plus(&way[1].times(n.y)?)?
                .plus(&way[2].times(n.z)?)?;
            let rod = self.straight(drawn, from, signed, beside.clone())?;
            return Ok(Some(rod.with_reversing_caps()));
        }
        let chord = chord(&from, &way, beside)?.ok_or_eyre(LEAVES_EVERY_PLANE)?;
        self.rod(drawn, chord, (&radius, height, is_whole), beside)
            .map(Some)
    }

    /// The start and the direction of an axis that turns with sizes, or nothing for any other plane,
    /// for which the caller notes the same assumptions again
    fn swing(&mut self, on: &PlannedPlane) -> Result<Option<(Way, Way, AxisMotion)>> {
        let (origin, normal) = match on {
            PlannedPlane::Axial { origin, normal } => (origin.as_ref(), normal.as_ref()),
            PlannedPlane::Facing(plane) => (&plane.origin, &plane.normal),
            PlannedPlane::Canonical { .. } => return Ok(None),
        };
        let PlannedDirection::Vector(vector) = normal else {
            return Ok(None);
        };
        let noted = self.assumptions.len();
        let way = self.way(vector)?;
        let motion = self.axis_motion(&way)?;
        if matches!(motion, AxisMotion::Fixed) {
            self.assumptions.truncate(noted);
            return Ok(None);
        }
        Ok(Some((self.way(origin)?, way, motion)))
    }

    /// Whether the normal of a plane turns with sizes along the axis of a cylinder
    pub(super) fn is_swinging(&mut self, on: &PlannedPlane) -> Result<bool> {
        let noted = self.assumptions.len();
        let swing = self.swing(on)?;
        self.assumptions.truncate(noted);
        Ok(swing.is_some())
    }

    /// The radius of a sketch that is a circle around the origin of its plane
    fn centered_radius(&mut self, drawn: Drawn<'_>) -> Result<Option<Shift>> {
        let PlannedLoop::Circle { center, radius } = plain(drawn.sketch.outline()) else {
            return Ok(None);
        };
        if !drawn.sketch.holes().is_empty() {
            return Ok(None);
        }
        let Some(at) = self.stated_place(drawn, &Laid::flat(), center)? else {
            return Ok(None);
        };
        for own in at {
            if !own.is_always(&Shift::default())? {
                return Ok(None);
            }
        }
        Shift::of(self.expr(radius)?).map(Some)
    }

    /// Whether a height is written as the length of a way, whatever the sizes are
    fn is_long(&self, height: &Shift, way: &Way) -> bool {
        let Some(mut height) = height.formula() else {
            return false;
        };
        while let Expr::Size(id) = height {
            height = self.recipe.named(*id).formula();
        }
        let Expr::Both(root, Sign::Times, unit) = height else {
            return false;
        };
        let Expr::Of(Function::Sqrt, area) = root.as_ref() else {
            return false;
        };
        let Expr::Both(sum, Sign::Over, square) = area.as_ref() else {
            return false;
        };
        if !unit.is_fixed()
            || !matches!(square.as_ref(),Expr::Both(a,Sign::Times,b) if a==unit && b==unit)
            || self.recipe.range(unit).side() != Some(super::Side::Above)
        {
            return false;
        }
        let mut squares = Vec::new();
        if !collect_squares(sum, &mut squares) {
            return false;
        }
        let is_nothing = |own: &Expr| own.cancels_out().unwrap_or(false);
        squares.retain(|own| !is_nothing(own));
        for part in way.iter().filter_map(Shift::formula) {
            if is_nothing(part) {
                continue;
            }
            let is_same = |own: &&Expr| {
                let rest = Expr::clone(own).both(Sign::Minus, part.clone());
                is_nothing(&rest)
            };
            let Some(place) = squares.iter().position(is_same) else {
                return false;
            };
            squares.swap_remove(place);
        }
        squares.is_empty()
    }

    /// Turns the half of a section through the axis around it, in the plane that holds the axis
    fn rod(
        &mut self,
        drawn: Drawn<'_>,
        chord: Chord,
        (radius, height, is_whole): (&Shift, &Shift, bool),
        beside: &Frame,
    ) -> Result<Grown> {
        let name = drawn.step;
        let Chord { ends, level, turn } = chord;
        let [from, to] = ends;
        let from = self.shared(from, &format!("{name}_start"))?;
        let to = self.shared(to, &format!("{name}_end"))?;
        let along = [to[0].minus(&from[0])?, to[1].minus(&from[1])?];
        let long = self.long(&along, &format!("{name}_length"))?;
        let part = |of: &Shift| -> Result<Expr> {
            let own = of.formula().ok_or_eyre("a cylinder has no size")?;
            Ok(own.clone().both(Sign::Over, long.clone()))
        };
        let (to, tall) = if is_whole {
            (to, Shift::of(long.clone())?)
        } else {
            let share = part(height)?;
            let [x, y] = along.each_ref().map(|own| own.scaled(&share));
            (
                [from[0].plus(&x?)?, from[1].plus(&y?)?],
                Shift::clone(height),
            )
        };
        // a quarter turn counterclockwise from the axis
        let share = part(radius)?;
        let side = [
            along[1].times(-1.0)?.scaled(&share)?,
            along[0].scaled(&share)?,
        ];

        let mut sketch = Sketch::default();
        let mut axis = Vec::new();
        for (own, label) in [(&from, "start"), (&to, "end")] {
            let [x, y] = own;
            let point = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
            let label = format!("{name}_{label}_at");
            self.pinned(&mut sketch, Part::Origin, point, [x, y], &label)?;
            axis.push(point);
        }
        let flat = Laid::flat();
        let [start, end] = axis[..] else {
            bail!("an axis has two ends");
        };
        let label = format!("{name}_side");
        let across = self.beyond(&mut sketch, &flat, end, side.clone(), &label)?;
        let back = self.beyond(&mut sketch, &flat, start, side, &label)?;
        let [axis, ..] = sketch.polygon([start, end, across, back]);

        let along = Span::around(&[Shift::default(), tall], &self.recipe)?;
        let reach = Reach {
            along,
            around: Some(radius.clone()),
        };
        let bench = Bench {
            laid: Laid { level, ..flat },
            turn,
        };
        let places = [0, 1].map(|i| [from[i].clone(), to[i].clone()]);
        let [x, y] = places.map(|own| self.reach_around(&own, radius));
        let upright = Span::beside(&bench.laid.level, radius)?;
        let extents = Extents::of(Extent([x?, y?, Some(upright)]));
        let body = self.spun(name, &bench, (sketch, axis), (from, &reach), beside)?;
        Ok(Grown::new(
            body,
            beside.clone(),
            Vec::new(),
            extents.moved(turn.inverse().then(beside.turn))?,
            Vec::new(),
        ))
    }

    /// The way between the outermost of some places and a radius beyond them
    fn reach_around(&self, places: &[Shift], radius: &Shift) -> Result<Option<Span>> {
        let Some(Span { low, high, tall }) = Span::around(places, &self.recipe)? else {
            return Ok(None);
        };
        Ok(Some(Span {
            low: low.minus(radius)?,
            high: high.plus(radius)?,
            tall: tall.plus(&radius.times(2.0)?)?,
        }))
    }

    /// Places with a size for each driven coordinate, which is the one of an earlier place with the
    /// same formula if there is any
    fn shared(&mut self, at: [Shift; 2], name: &str) -> Result<[Shift; 2]> {
        let mut own = |at: Shift, axis: &str| {
            let Some(driven) = at.formula().filter(|own| !own.is_fixed()) else {
                return Ok(at);
            };
            let mut known = self.places.iter();
            let known = known.find(|(own, _)| own == driven).map(|own| own.1);
            let size = match known {
                Some(size) => size,
                None => {
                    let size = self.generated(driven.clone(), &format!("{name}_{axis}"))?;
                    self.places.push((driven.clone(), size));
                    size
                }
            };
            Shift::of(Expr::Size(size))
        };
        let [x, y] = at;
        Ok([own(x, "x")?, own(y, "y")?])
    }

    /// The size for the length of a way in a plane
    fn long(&mut self, way: &[Shift; 2], name: &str) -> Result<Expr> {
        let squares = way.iter().filter_map(|own| own.formula());
        let squares = squares.map(|own| own.clone().both(Sign::Times, own.clone()));
        let sum = squares.reduce(|a, b| a.both(Sign::Plus, b));
        let long = self.recipe.root(sum.ok_or_eyre("an axis has no length")?)?;
        let now = self.recipe.stated(long.clone(), Kind::Length)?.value();
        ensure!(
            now > SPECK,
            "both ends of the axis are in one place now, so it has no direction"
        );
        let long = self.generated(long, name).map(Expr::Size)?;
        self.holds(
            &long,
            super::Range::ABOVE_ZERO,
            name,
            "a direction requires a nonzero axis",
        )?;
        Ok(long)
    }

    /// A sketch that turns all the way around a line in its plane that turns with sizes
    pub(super) fn lathed_around(
        &mut self,
        drawn: Drawn<'_>,
        on: &PlannedPlane,
        lathe: &Lathe<'_>,
        beside: Frame,
    ) -> Result<Grown> {
        let Lathe { from, along, angle } = lathe;
        ensure!(
            angle.is_none(),
            "less than a full turn around an axis that turns with a parameter is unsupported"
        );
        let name = drawn.step;
        let plane = drawn.state.plane;
        let origin = self.origin(on, plane.normal())?;
        let mut found = None;
        for turn in [beside.turn, Placement::STILL, laying(plane)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            let at = frame.place(&origin)?;
            if let Some(laid) = Laid::new(plane, &frame, at, &self.recipe)? {
                found = Some(Bench { laid, turn });
                break;
            }
        }
        let bench = found.ok_or_eyre(TILTED)?;
        let laid = &bench.laid;
        let mut sketch = self.drawing(drawn, laid, &Outline::AsPlanned)?.sketch;
        let at = laid.placed([self.shift(&from[0])?, self.shift(&from[1])?])?;
        let start = sketch.point(at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?);
        let label = format!("{name}_axis");
        self.pinned(&mut sketch, Part::Origin, start, at.each_ref(), &label)?;
        let mut part = |own| {
            let guide = Expr::amount(GUIDE, Kind::Length)?;
            Shift::of(guide.both(Sign::Times, self.expr(own)?))
        };
        let way = [part(&along[0])?, part(&along[1])?];
        let long = self.long(&way, &format!("{name}_axis_length"))?;
        let share = Expr::amount(GUIDE, Kind::Length)?.both(Sign::Over, long);
        let way = [way[0].scaled(&share)?, way[1].scaled(&share)?];
        let end = self.beyond(&mut sketch, laid, start, way, &format!("{label}_end"))?;
        let guide = sketch.guide(Curve::Line { start, end });
        let reach = Reach {
            along: None,
            around: None,
        };
        let body = self.spun(name, &bench, (sketch, guide), (at, &reach), &beside)?;
        Ok(Grown::new(
            body,
            beside,
            Vec::new(),
            Extents::of(Extent([None, None, None])),
            Vec::new(),
        ))
    }
}

/// The axis from a place along a way, in the first plane that is level in the file with any sizes and
/// holds both of its ends
fn chord(from: &Way, way: &Way, beside: &Frame) -> Result<Option<Chord>> {
    let to = [
        reached(&from[0], &way[0])?,
        reached(&from[1], &way[1])?,
        reached(&from[2], &way[2])?,
    ];
    let middle = v3(0.0, 0.0, 0.0);
    for turn in [
        beside.turn,
        Placement::STILL,
        laying(Plane::new(middle, Direction::Y, Direction::X)?)?,
        laying(Plane::new(middle, Direction::Z, Direction::Y)?)?,
    ] {
        let frame = Frame {
            driven: beside.driven.clone(),
            turn,
        };
        let [[x, y, level], [far_x, far_y, end]] = [frame.place(from)?, frame.place(&to)?];
        if end.is_always(&level)? {
            return Ok(Some(Chord {
                ends: [[x, y], [far_x, far_y]],
                level,
                turn,
            }));
        }
    }
    Ok(None)
}

/// The end of a way, which is mostly written as the end without the start
fn reached(from: &Shift, way: &Shift) -> Result<Shift> {
    if let Some(Expr::Both(end, Sign::Minus, start)) = way.formula() {
        let end = Shift::of(Expr::clone(end))?;
        if Shift::of(Expr::clone(start))? == *from {
            return Ok(end);
        }
    }
    from.plus(way)
}

/// Takes the sides of a sum of squares, or fails for any other formula
fn collect_squares<'f>(sum: &'f Expr, all: &mut Vec<&'f Expr>) -> bool {
    match sum {
        Expr::Both(a, Sign::Plus, b) => collect_squares(a, all) && collect_squares(b, all),
        Expr::Both(a, Sign::Times, b) if a == b => {
            all.push(a);
            true
        }
        _ => false,
    }
}
