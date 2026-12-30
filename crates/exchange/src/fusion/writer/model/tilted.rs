//! Extrusions that sizes tilt, which no sketch on a level plane can hold as they are
//!
//! A round one can turn around its middle instead, and a rectangular one can grow along the axis that
//! it tilts around

use eyre::Result;
use feruscad_files::parametric::{PlannedLoop, PlannedSketch};
use feruscad_kernel::{Direction, FaceName, Placement, Plane, v3};

use super::super::recipe::{Curve, Part, Sketch};
use super::Translation;
use super::grow::{Drawn, Grown, Sides, Travel};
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
    /// The names of the faces at its first and last place
    ends: [FaceName; 2],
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
                let far = long[1].minus(&long[0])?;
                let sides = [wide, [Shift::default(), height.clone()]];
                return self
                    .barred(drawn, &laid, sides, (far, ends), frame)
                    .map(Some);
            }
        }
        Ok(None)
    }

    fn barred(
        &mut self,
        drawn: Drawn<'_>,
        laid: &Laid,
        [[left, right], [low, high]]: [[Shift; 2]; 2],
        (far, [start_face, end_face]): (Shift, [FaceName; 2]),
        frame: Frame,
    ) -> Result<Grown> {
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
        let (span, length) = self.reach(laid, Travel::Along, far, &label)?;
        let level = span.low.formula().cloned();
        let level = level.map(|low| self.stated(low, super::Kind::Length, "level"));
        let base = self.recipe.sketch(sketch)?;
        let body = self.recipe.extrude(base, level.transpose()?, length)?;
        let levels = vec![
            (start_face, laid.level.clone()),
            (end_face, span.far_from(&laid.level).clone()),
        ];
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
        let Some(sides) = Sides::of(drawn, names) else {
            return Ok(None);
        };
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
        let first = usize::from(corners[0][1] != corners[1][1]);
        corners.rotate_left(first);
        let [[a, c], [b, c2], [b2, d], [a2, d2]] = corners;
        let is_square = a == a2 && b == b2 && c == c2 && d == d2;
        // the sides square to the axis are the last and the second one from the corner at its start
        let [Some(near_end), Some(far_end)] = [3, 1].map(|line| sides.name((first + line) % 4))
        else {
            return Ok(None);
        };
        Ok(is_square.then_some(Block {
            long: [a, b],
            wide: [c, d],
            ends: [near_end, far_end],
        }))
    }
}

/// The outline of a sketch without anything in it
fn only_loop(sketch: &PlannedSketch) -> Option<&PlannedLoop> {
    sketch.holes().is_empty().then(|| plain(sketch.outline()))
}
