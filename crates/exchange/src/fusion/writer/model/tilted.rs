//! Extrusions that sizes tilt, which no sketch on a level plane can hold as they are
//!
//! A round one can turn around its middle instead, and a rectangular one can grow along the axis that
//! it tilts around

use eyre::{Result, eyre};
use feruscad_files::parametric::{Key, PlannedLoop, PlannedSketch};
use feruscad_kernel::{Direction, FaceName, Placement, Plane, V2, v3};

use super::super::recipe::{Curve, Part, Sketch};
use super::Translation;
use super::grow::{Drawn, Grown, Reached, Travel};
use super::outline::plain;
use super::place::{
    Axes, Extent, Extents, Frame, LEANS, Laid, Leaf, Shift, Spin, Spindle, Way, along, plus,
};
use super::turned::{Taper, laying};

/// A rectangle by its sides along two directions
struct Block {
    /// Its first and last place along the axis that it tilts around
    long: [Shift; 2],
    /// The same square to that axis
    wide: [Shift; 2],
    /// The walls of the source at both ends of the way along the axis
    ends: [FaceName; 2],
}

/// A rectangle in a plane square to the way that an extrusion goes along
struct Bar {
    /// Its sides in the axes of that plane, each by where it starts and ends
    sides: [[Shift; 2]; 2],
    /// How far the extrusion goes
    far: Shift,
    /// The walls of the source where it starts and ends
    ends: [FaceName; 2],
}

/// Whether the source reverses an outline to number its walls
pub(super) fn is_clockwise(drawn: Drawn<'_>, names: &[Key]) -> Result<bool> {
    let place = |name: &Key| {
        let mut places = drawn.state.places.iter();
        let found = places.find(|(own, _)| own == name).map(|(_, at)| *at);
        found.ok_or_else(|| eyre!("there is no point {name}"))
    };
    let corners = names.iter().map(place).collect::<Result<Vec<V2>>>()?;
    Ok(is_reversed(&corners))
}

/// Whether some corners go around clockwise
pub(super) fn is_reversed(corners: &[V2]) -> bool {
    let next = corners.iter().cycle().skip(1);
    corners
        .iter()
        .zip(next)
        .map(|(a, b)| a.cross(*b))
        .sum::<f64>()
        < 0.0
}

impl Translation<'_> {
    /// An extrusion that sizes tilt, or nothing for one of another form
    pub(super) fn tilted(
        &mut self,
        drawn: Drawn<'_>,
        origin: &Way,
        height: &Shift,
        beside: Frame,
    ) -> Result<Option<Grown>> {
        if let Some((spindle, taper)) = self.post(drawn, origin, height)? {
            return self.tapered(drawn.step, &spindle, &taper, beside).map(Some);
        }
        self.bar(drawn, origin, height, beside)
    }

    /// The middle of an extruded circle
    fn post(
        &mut self,
        drawn: Drawn<'_>,
        origin: &Way,
        height: &Shift,
    ) -> Result<Option<(Spindle, Taper)>> {
        let Some(PlannedLoop::Circle { center, radius }) = only_loop(drawn.sketch) else {
            return Ok(None);
        };
        let plane = drawn.state.plane;
        let Some([u, v]) = self.stated_place(drawn, &Laid::flat(), center)? else {
            return Ok(None);
        };
        let from = plus(&along(&u, plane.x())?, &along(&v, plane.y())?)?;
        let radius = Shift::of(self.expr(radius)?)?;
        let spindle = Spindle {
            at: plus(origin, &from)?,
            direction: Some(plane.normal()),
        };
        let taper = Taper {
            bottom: radius.clone(),
            top: radius,
            height: height.clone(),
        };
        Ok(Some((spindle, taper)))
    }

    /// A rectangle with sides along the axis of the tilt, drawn from its end and extruded along it
    fn bar(
        &mut self,
        drawn: Drawn<'_>,
        origin: &Way,
        height: &Shift,
        beside: Frame,
    ) -> Result<Option<Grown>> {
        let normal = drawn.state.plane.normal();
        let Some(axis) = beside.driven.spin().map(Spin::axis) else {
            return Ok(None);
        };
        if axis.vector().dot(normal.vector()).abs() > LEANS {
            return Ok(None);
        }
        let Some(Block { long, wide, ends }) = self.rectangle(drawn, axis)? else {
            return Ok(None);
        };
        let across = Direction::new(normal.vector().cross(axis.vector()))?;
        let end = Plane::new(v3(0.0, 0.0, 0.0), across, axis)?;
        let leaf = Leaf {
            plane: end,
            beyond: along(&long[0], axis)?,
        };
        for turn in [beside.turn, Placement::STILL, laying(end)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            if let Some(laid) = Laid::beside(origin, frame.driven.spin(), &leaf, &frame)? {
                let bar = Bar {
                    sides: [wide, [Shift::default(), height.clone()]],
                    far: long[1].minus(&long[0])?,
                    ends,
                };
                return self.barred(drawn, &laid, bar, frame).map(Some);
            }
        }
        Ok(None)
    }

    fn barred(
        &mut self,
        drawn: Drawn<'_>,
        laid: &Laid,
        Bar { sides, far, ends }: Bar,
        frame: Frame,
    ) -> Result<Grown> {
        let [[left, right], [low, high]] = sides;
        let name = drawn.step;
        let mut sketch = Sketch::default();
        let first = laid.placed([left.clone(), low.clone()])?;
        let start = sketch.point(first[0].mm(&self.recipe)?, first[1].mm(&self.recipe)?);
        let [x, y] = &first;
        let label = format!("{name}_start");
        self.pinned(&mut sketch, Part::Origin, start, [x, y], &label)?;
        let (wide, tall) = (right.minus(&left)?, high.minus(&low)?);
        let none = Shift::default;
        let mut corners = vec![start];
        for (number, way) in [[wide.clone(), none()], [wide, tall.clone()], [none(), tall]]
            .into_iter()
            .enumerate()
        {
            let label = format!("{name}_corner_{}", number + 2);
            corners.push(self.beyond(&mut sketch, laid, start, way, &label)?);
        }
        for (&start, &end) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            sketch.curve(Curve::Line { start, end });
        }
        let label = format!("{name}_length");
        let Reached { span, far, tall } = self.reach(laid, Travel::Along, far, &label)?;
        let level = span.low.formula().cloned();
        let level = level.map(|low| self.stated(low, super::Kind::Length, "level"));
        let base = self.recipe.sketch(sketch)?;
        let body = self.recipe.extrude(base, level.transpose()?, tall)?;
        let [first, last] = ends;
        let levels = vec![(first, laid.level.clone()), (last, far)];
        let extents = Extents::of(Extent([None, None, Some(span)]));
        Ok(Grown::new(body, frame, levels, extents, corners))
    }

    /// The sides of a rectangle with two of them along an axis, whatever the sizes are
    fn rectangle(&mut self, drawn: Drawn<'_>, axis: Direction) -> Result<Option<Block>> {
        let Some(PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names)) =
            only_loop(drawn.sketch)
        else {
            return Ok(None);
        };
        let plane = drawn.state.plane;
        let along_it = Plane::new(v3(0.0, 0.0, 0.0), axis, plane.normal())?;
        let Some(axes) = Axes::of(plane, laying(along_it)?) else {
            return Ok(None);
        };
        let laid = Laid {
            axes,
            ..Laid::flat()
        };
        let mut corners = Vec::new();
        for name in names {
            let Some(corner) = self.stated_place(drawn, &laid, name)? else {
                return Ok(None);
            };
            corners.push(corner);
        }
        let Ok(mut corners) = <[[Shift; 2]; 4]>::try_from(corners) else {
            return Ok(None);
        };
        // the walls at the ends of the way along the axis, by where they start in the outline
        let mut walls = [3, 1];
        if corners[0][1] != corners[1][1] {
            corners.rotate_left(1);
            walls = walls.map(|wall| (wall + 1) % 4);
        }
        let own = FaceName::feature(drawn.step.as_str());
        let is_reversed = is_clockwise(drawn, names)?;
        let ends = walls.map(|wall| own.side(if is_reversed { 3 - wall } else { wall }, 4));
        let [[a, c], [b, c2], [b2, d], [a2, d2]] = corners;
        let is_square = a == a2 && b == b2 && c == c2 && d == d2;
        Ok(is_square.then_some(Block {
            long: [a, b],
            wide: [c, d],
            ends,
        }))
    }
}

/// The outline of a sketch without anything in it
fn only_loop(sketch: &PlannedSketch) -> Option<&PlannedLoop> {
    sketch.holes().is_empty().then(|| plain(sketch.outline()))
}
