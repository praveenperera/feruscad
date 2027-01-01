//! Writes cones, balls and turned sketches as a region that goes all the way around a line
//!
//! Such a sketch lies on the ground of the file, or on a plane above it when sizes drive its level. So
//! a body that stands is drawn lying and then put up by a fixed motion

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{
    Boolean, Formula, Key, PlannedDirection, PlannedLoop, PlannedPlane, PlannedShape,
};
use feruscad_kernel::{Affine, Axis, Direction, FaceName, Placement, Plane, V2, V3, v2, v3};

use super::super::formula::{Extreme, Formula as Expr, Function, Kind, Sign};
use super::super::range::Side;
use super::super::recipe::{BodyId, Curve, CurveId, Part, PointId, Rule, SizeId, Sketch};
use super::grow::{Drawn, Grown, Reached, Travel};
use super::outline::plain;
use super::place::{
    Extent, Extents, Frame, LEANS, Laid, Leaf, Shift, Span, Spin, Spindle, Way, along,
    is_same_turn, plus, turned,
};
use super::tilted::is_reversed;
use super::{HALF, Outline, SPECK, Translation};

const FULL_TURN: f64 = 360.0;

/// How long the guide is that a sketch turns around, in mm
const GUIDE: f64 = 10.0;

/// Why no plane through the middle of a body can hold its sketch
const NO_BENCH: &str = "parameters tilt each plane through the middle of the body, and a sketch can only lie on one that keeps its direction";

/// Why no block can hold a turned sketch
const UNKNOWN_REACH: &str = "parameters drive the level of the plane of a turned sketch, which does not state how far it goes from its axis";

/// The sizes of a body with straight sides around an axis
pub(super) struct Taper {
    /// The radius where it starts
    pub bottom: Shift,
    /// The radius where it ends
    pub top: Shift,
    /// How far it goes along the axis
    pub height: Shift,
}

/// A plane through the middle of a round body that is level in the file
pub(super) struct Bench {
    pub laid: Laid,
    /// The turn that lays it down
    pub turn: Placement,
}

/// How far a body goes from a place on its axis
pub(super) struct Reach {
    /// The way along the axis, where it is known
    pub along: Option<Span>,
    /// The way away from the axis, where it is known
    pub around: Option<Shift>,
}

/// The line that a sketch turns around, in the axes of its plane
pub(super) struct Lathe<'a> {
    pub from: &'a [Formula; 2],
    pub along: &'a [Formula; 2],
    /// How far it turns, or nothing for a full turn
    pub angle: Option<&'a Formula>,
}

/// A sketch beside the axis that it turns around
struct Section {
    reach: Reach,
    /// How far along the axis its flat sides are that go straight away from it
    faces: Vec<(FaceName, Shift)>,
    /// The signed radial reach and initial direction from the axis to the sketch, where known
    wing: Option<(Shift, Direction)>,
}

/// Fails for a shape that is not a region around a line
pub(super) fn supported(shape: &PlannedShape) -> Result<()> {
    match shape {
        PlannedShape::Cone { .. } | PlannedShape::Sphere { .. } | PlannedShape::Revolve { .. } => {
            Ok(())
        }
        PlannedShape::Torus { .. } => bail!("a torus is unsupported"),
        PlannedShape::Loft { sections } => super::loft::supported(sections),
        PlannedShape::Pipe { .. } => bail!("a pipe is unsupported"),
        PlannedShape::Hull(_) => bail!("a hull is unsupported"),
        PlannedShape::Advanced(_) => bail!("a sweep, bevel or thread is unsupported"),
    }
}

impl Translation<'_> {
    /// A body that a shape of the source makes, in a frame
    pub(super) fn shaped<'d>(
        &mut self,
        name: &Key,
        shape: &'d PlannedShape,
        drawn: impl FnOnce(&'d feruscad_files::parametric::PlannedSketch) -> Result<Drawn<'d>>,
        beside: Frame,
    ) -> Result<Grown> {
        match shape {
            PlannedShape::Cone {
                on,
                bottom_radius,
                top_radius,
                height,
            } => {
                let direction = self.facing(on)?;
                let spindle = Spindle {
                    at: self.origin(on, direction)?,
                    direction: Some(direction),
                };
                let taper = Taper {
                    bottom: self.radius(bottom_radius)?,
                    top: self.radius(top_radius)?,
                    height: self.travel(height)?,
                };
                self.tapered(name, &spindle, &taper, beside)
            }
            PlannedShape::Sphere { center, radius } => {
                let at = self.way(center)?;
                let radius = self.travel(radius)?;
                self.ball(name, at, radius, beside)
            }
            PlannedShape::Revolve {
                on,
                sketch,
                axis_origin,
                axis_dir,
                angle,
            } => {
                let is_full = (self.value(angle)? - FULL_TURN).abs() < SPECK;
                ensure!(
                    !is_full || angle.is_fixed(),
                    "the turn by {angle} is a full one now, so the sketch has no ends for it"
                );
                let lathe = Lathe {
                    from: axis_origin,
                    along: axis_dir,
                    angle: (!is_full).then_some(angle),
                };
                self.lathed(drawn(sketch)?, on, &lathe, beside)
            }
            other => {
                supported(other)?;
                bail!("the shape is unsupported")
            }
        }
    }

    /// A radius that may be 0 whatever the sizes are, but not only for now
    fn radius(&mut self, of: &Formula) -> Result<Shift> {
        let own = self.travel(of)?;
        ensure!(
            own.formula().is_none() || own.mm(&self.recipe)?.abs() > SPECK,
            "the radius {of} is 0 now, so the sketch has no line for it"
        );
        Ok(own)
    }

    /// The direction that a plane looks in, which has to be a fixed one
    fn facing(&self, plane: &PlannedPlane) -> Result<Direction> {
        let own = match plane {
            PlannedPlane::Canonical { plane, .. } => {
                return Ok(Plane::named(*plane, 0.0)?.normal());
            }
            PlannedPlane::Facing(plane) => &plane.normal,
            PlannedPlane::Axial { normal, .. } => normal,
        };
        Ok(match own {
            PlannedDirection::Cardinal(axis) => axis.direction(),
            PlannedDirection::Vector([x, y, z]) => {
                Direction::new(v3(self.value(x)?, self.value(y)?, self.value(z)?))?
            }
        })
    }

    /// Lays one of some planes through the middle of a body down. The first one wins whose level no
    /// size changes, and one that needs no motion afterwards goes before others
    fn bench(&self, spindle: &Spindle, leaves: &[Leaf], beside: &Frame) -> Result<Bench> {
        let mut raised = None;
        for turn in [Some(beside.turn), Some(Placement::STILL), None] {
            for leaf in leaves {
                let frame = Frame {
                    driven: beside.driven.clone(),
                    turn: turn.map_or_else(|| laying(leaf.plane), Ok)?,
                };
                let Some(laid) = Laid::beside(&spindle.at, spindle.shown(&frame), leaf, &frame)?
                else {
                    continue;
                };
                let turn = frame.turn;
                if laid.level.is_fixed() {
                    return Ok(Bench { laid, turn });
                }
                raised.get_or_insert(Bench { laid, turn });
            }
        }
        raised.ok_or_eyre(NO_BENCH)
    }

    /// Turns a drawn region around one of its lines and puts the body where a frame has it
    ///
    /// A region on a driven level cannot make a body of its own. It cuts a round block down there,
    /// which holds all of it
    pub(super) fn spun(
        &mut self,
        name: &Key,
        bench: &Bench,
        (sketch, axis): (Sketch, CurveId),
        (at, reach): ([Shift; 2], &Reach),
        beside: &Frame,
    ) -> Result<BodyId> {
        let level = &bench.laid.level;
        let (body, low) = if level.is_fixed() {
            let drawn = self.recipe.sketch(sketch)?;
            (self.recipe.revolve(drawn, axis)?, level.mm(&self.recipe)?)
        } else {
            let body = self.holding(name, at, level, reach)?;
            let level = level.formula().cloned().ok_or_eyre("a level is driven")?;
            let level = self.stated(level, Kind::Length, "level")?;
            let drawn = self.recipe.sketch_at(sketch, Some(level))?;
            self.recipe.turned(body, drawn, axis, Boolean::Common)?;
            (body, 0.0)
        };
        let by = Placement::shift(v3(0.0, 0.0, low))?
            .then(bench.turn.inverse())
            .then(beside.turn);
        self.moved(body, by)?;
        Ok(body)
    }

    /// An upright cylinder that holds a round body whatever its sizes are, with the place on the axis
    /// that the body counts from in its middle
    fn holding(
        &mut self,
        name: &Key,
        at: [Shift; 2],
        level: &Shift,
        reach: &Reach,
    ) -> Result<BodyId> {
        let (Some(along), Some(around)) = (&reach.along, &reach.around) else {
            bail!("{UNKNOWN_REACH}");
        };
        let mut far = Shift::fixed(1.0)?;
        for part in [&along.low, &along.tall, around] {
            let own = part.formula().cloned();
            let own = own.map(|own| Shift::of(own.through(Function::Abs)));
            far = far.plus(&own.transpose()?.unwrap_or_default())?;
        }
        let expr = |own: &Shift| own.formula().cloned().ok_or_eyre("a block has a size");
        let radius = self.generated(expr(&far)?, &format!("{name}_block_radius"))?;
        let height = expr(&far.times(2.0)?)?;
        let height = self.generated(height, &format!("{name}_block_height"))?;
        let mut sketch = Sketch::default();
        let [x, y] = &at;
        let center = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
        let label = format!("{name}_block_middle");
        self.pinned(&mut sketch, Part::Origin, center, [x, y], &label)?;
        let circle = Curve::Circle {
            center,
            radius: self.recipe.length(radius)?,
        };
        let circle = sketch.curve(circle);
        sketch.rules([Rule::Radius(circle, radius)]);
        let start = level.minus(&far)?.formula().cloned();
        let start = start.map(|low| self.stated(low, Kind::Length, "level"));
        let drawn = self.recipe.sketch(sketch)?;
        self.recipe.extrude(drawn, start.transpose()?, height)
    }

    /// Moves a body unless it stays where it is
    fn moved(&mut self, body: BodyId, by: Placement) -> Result<()> {
        let [_, _, _, origin] = by.map().columns();
        if origin.len() > SPECK || !is_same_turn(by, Placement::STILL) {
            self.recipe.motion(body, by)?;
        }
        Ok(())
    }

    /// The place on the axis that a round body counts from
    fn middle(&mut self, sketch: &mut Sketch, laid: &Laid, name: &Key) -> Result<PointId> {
        let [x, y] = &laid.at;
        let point = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
        let name = format!("{name}_middle");
        self.pinned(sketch, Part::Origin, point, [x, y], &name)?;
        Ok(point)
    }

    /// A point at a way from another one, with the way in the axes of the plane
    pub(super) fn beyond(
        &mut self,
        sketch: &mut Sketch,
        laid: &Laid,
        from: PointId,
        way: [Shift; 2],
        name: &str,
    ) -> Result<PointId> {
        let [x, y] = laid.offset(way)?;
        let [left, front] = sketch.place(from);
        let point = sketch.point(left + x.mm(&self.recipe)?, front + y.mm(&self.recipe)?);
        self.pinned(sketch, Part::Point(from), point, [&x, &y], name)?;
        Ok(point)
    }

    /// A cone, a frustum or a cylinder, as its half section around the axis
    pub(super) fn tapered(
        &mut self,
        name: &Key,
        spindle: &Spindle,
        taper: &Taper,
        beside: Frame,
    ) -> Result<Grown> {
        let Taper {
            bottom,
            top,
            height,
        } = taper;
        let Some(axis) = spindle.direction else {
            bail!("a cone has an axis");
        };
        let now = v3(0.0, 0.0, 0.0);
        let leaves = across(axis, &beside)?.into_iter().map(|normal| {
            let x = Direction::new(axis.vector().cross(normal))?;
            Ok(Leaf {
                plane: Plane::new(now, x, Direction::new(normal)?)?,
                beyond: Default::default(),
            })
        });
        let leaves = leaves.collect::<Result<Vec<_>>>()?;
        let own = FaceName::feature(name.as_str());
        let side = height
            .formula()
            .and_then(|own| self.recipe.range(own).side());
        let faces = side.map(|_| [(own.start(), Shift::default()), (own.end(), height.clone())]);
        let along = match side {
            Some(Side::Above) => Span::upward(Shift::default(), height.clone())?,
            Some(Side::Below) => Span::downward(Shift::default(), height.times(-1.0)?)?,
            None => Span::upward(
                height.or(Extreme::Least, &Shift::default())?,
                height.size()?,
            )?,
        };
        let reach = Reach {
            along: Some(along),
            around: Some(widest(bottom, top)?),
        };
        let bench = self.bench(spindle, &leaves, &beside)?;
        let laid = &bench.laid;
        let mut sketch = Sketch::default();
        let start = self.middle(&mut sketch, laid, name)?;
        let none = Shift::default;
        let mut corners = vec![start];
        for (part, way) in [
            (
                "bottom",
                (bottom.formula().is_some()).then(|| [bottom.clone(), none()]),
            ),
            (
                "top",
                (top.formula().is_some()).then(|| [top.clone(), height.clone()]),
            ),
            ("end", Some([none(), height.clone()])),
        ] {
            let Some(way) = way else {
                continue;
            };
            let name = format!("{name}_{part}");
            corners.push(self.beyond(&mut sketch, laid, start, way, &name)?);
        }
        let mut lines = Vec::new();
        for (&start, &end) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            lines.push(sketch.curve(Curve::Line { start, end }));
        }
        let Some(&around) = lines.last() else {
            bail!("a cone has sides");
        };
        let at = laid.at.clone();
        let body = self.spun(name, &bench, (sketch, around), (at, &reach), &beside)?;
        self.grown(body, spindle, reach, faces.into_iter().flatten(), beside)
    }

    /// A ball, as half of a circle around the line between its ends
    fn ball(&mut self, name: &Key, at: Way, radius: Shift, beside: Frame) -> Result<Grown> {
        let spindle = Spindle {
            at,
            direction: None,
        };
        let back = beside.turn.inverse();
        let [x, y, z] = [Direction::X, Direction::Y, Direction::Z];
        let now = v3(0.0, 0.0, 0.0);
        let mut leaves = Vec::new();
        for (x, normal) in [
            (back.direction(x), back.direction(z)),
            (x, z),
            (y, x),
            (z, y),
        ] {
            leaves.push(Leaf {
                plane: Plane::new(now, x, normal)?,
                beyond: Default::default(),
            });
        }
        let bench = self.bench(&spindle, &leaves, &beside)?;
        let mut sketch = Sketch::default();
        let center = self.middle(&mut sketch, &bench.laid, name)?;
        let size = radius.formula().cloned();
        let Some(size) = size else {
            bail!("a ball has a radius");
        };
        let size = self.generated(size, &format!("{name}_radius"))?;
        let line = self.half_disc(&mut sketch, center, size)?;
        let reach = Reach {
            along: Some(Span::beside(&Shift::default(), &Shift::default())?),
            around: Some(radius),
        };
        let at = bench.laid.at.clone();
        let body = self.spun(name, &bench, (sketch, line), (at, &reach), &beside)?;
        self.grown(body, &spindle, reach, [], beside)
    }

    /// The region that turns around the line that this gives into a ball
    pub(super) fn half_disc(
        &self,
        sketch: &mut Sketch,
        center: PointId,
        size: SizeId,
    ) -> Result<CurveId> {
        let far = self.recipe.length(size)?.mm();
        let [x, y] = sketch.place(center);
        let [start, end] = [-far, far].map(|up| sketch.point(x, y + up));
        let round = sketch.curve(Curve::Arc { center, start, end });
        let line = sketch.curve(Curve::Line {
            start: end,
            end: start,
        });
        let [center, start, end] = [center, start, end].map(Part::Point);
        sketch.rules([
            Rule::Plumb(center, start),
            Rule::Plumb(center, end),
            Rule::Radius(round, size),
        ]);
        Ok(line)
    }

    /// A sketch of the source that turns around a line in its plane
    fn lathed(
        &mut self,
        drawn: Drawn<'_>,
        on: &PlannedPlane,
        lathe: &Lathe<'_>,
        beside: Frame,
    ) -> Result<Grown> {
        let Lathe {
            from: [u, v],
            along: [along_x, along_y],
            angle,
        } = lathe;
        if !(along_x.is_fixed() && along_y.is_fixed()) {
            return self.lathed_around(drawn, on, lathe, beside);
        }
        let name = drawn.step;
        let plane = drawn.state.plane;
        let [px, py] = [plane.x(), plane.y()].map(|own| own.vector());
        let axis = Direction::new(px * self.value(along_x)? + py * self.value(along_y)?)?;
        let origin = self.origin(on, plane.normal())?;
        let [u, v] = [self.shift(u)?, self.shift(v)?];
        let from = plus(&along(&u, plane.x())?, &along(&v, plane.y())?)?;
        let spindle = Spindle {
            at: plus(&origin, &from)?,
            direction: Some(axis),
        };
        let [x, y, z] = from.each_ref().map(|own| own.times(-1.0));
        let back = [x?, y?, z?];
        let mut normals = vec![plane.normal().vector()];
        normals.extend(across(axis, &beside)?);
        let mut leaves = Vec::new();
        for normal in normals {
            let turn = around(axis, plane.normal().vector(), normal)?;
            leaves.push(Leaf {
                plane: Plane::new(
                    turn.point(plane.origin()),
                    turn.direction(plane.x()),
                    turn.direction(plane.normal()),
                )?,
                beyond: turned(&back, turn)?,
            });
        }
        let bench = self.bench(&spindle, &leaves, &beside)?;
        let laid = &bench.laid;
        let mut sketch = self.drawing(drawn, laid, &Outline::AsPlanned)?.sketch;
        let at = laid.placed([u.clone(), v.clone()])?;
        let start = {
            let [x, y] = &at;
            let start = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
            self.pinned(
                &mut sketch,
                Part::Origin,
                start,
                [x, y],
                &format!("{name}_axis"),
            )?;
            start
        };
        let own = [px, py].map(|own| Shift::fixed(GUIDE * axis.vector().dot(own)));
        let [x, y] = own;
        let end = format!("{name}_axis_end");
        let end = self.beyond(&mut sketch, laid, start, [x?, y?], &end)?;
        let guide = sketch.guide(Curve::Line { start, end });
        let Section { reach, faces, wing } = self.section(drawn, axis, [u, v])?;
        let body = self.spun(name, &bench, (sketch, guide), (at, &reach), &beside)?;
        if let Some(angle) = angle {
            let (signed, out) =
                wing.ok_or_eyre("the sketch does not state how far it goes from its axis")?;
            let fan = self.fan(
                name,
                &spindle,
                &reach,
                (&signed, [out, axis]),
                angle,
                &beside,
            )?;
            self.recipe.combine(body, fan, Boolean::Common)?;
        }
        self.grown(body, &spindle, reach, faces, beside)
    }

    /// A prism over the angle that a sketch turns by, which holds the whole body within that angle. Its
    /// outline has four straight sides around the axis, each over a quarter of the angle
    fn fan(
        &mut self,
        name: &Key,
        spindle: &Spindle,
        reach: &Reach,
        (signed, [out, axis]): (&Shift, [Direction; 2]),
        angle: &Formula,
        beside: &Frame,
    ) -> Result<BodyId> {
        const SIDES: usize = 4;
        // the middle of a side over 90 degrees is at least 1/sqrt(2) as far away as its ends
        const FAR: f64 = 2.0;
        let Some(along_it) = &reach.along else {
            bail!("the sketch does not state how far it goes along its axis");
        };
        let room = Shift::fixed(1.0)?;
        let plane = Plane::new(v3(0.0, 0.0, 0.0), out, axis)?;
        let leaf = Leaf {
            plane,
            beyond: along(&along_it.low.minus(&room)?, axis)?,
        };
        let mut bench = None;
        for turn in [beside.turn, Placement::STILL, laying(plane)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            if let Some(laid) = Laid::beside(&spindle.at, frame.driven.spin(), &leaf, &frame)? {
                bench = Some(Bench { laid, turn });
                break;
            }
        }
        let Bench { laid, turn } = bench.ok_or_eyre(
            "a rotation that follows parameters tilts a sketch that makes less than a full turn",
        )?;
        // the straight sides on the axis are one line then
        let is_half = (self.value(angle)? - HALF).abs() < SPECK;
        ensure!(
            !is_half || angle.is_fixed(),
            "the turn by {angle} is a half one now, so its two ends lie in one plane"
        );
        let angle = self.expr(angle)?;
        let far = signed.times(FAR)?;
        let mut sketch = Sketch::default();
        let label: Key = format!("{name}_turn").parse()?;
        let middle = self.middle(&mut sketch, &laid, &label)?;
        let mut corners = if is_half { Vec::new() } else { vec![middle] };
        for number in 0..=SIDES {
            let part = Expr::amount(number as f64 / SIDES as f64, Kind::Number)?;
            let own = match number {
                0 => Expr::amount(0.0, Kind::Angle)?,
                SIDES => angle.clone(),
                _ => part.both(Sign::Times, angle.clone()),
            };
            let way = [
                far.scaled(&own.clone().through(Function::Cos))?,
                far.scaled(&own.through(Function::Sin))?,
            ];
            let label = format!("{label}_{}", number + 1);
            corners.push(self.beyond(&mut sketch, &laid, middle, way, &label)?);
        }
        for (&start, &end) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            sketch.curve(Curve::Line { start, end });
        }
        let tall = along_it.tall.plus(&room.times(2.0)?)?;
        let label = format!("{label}_height");
        let Reached { span, tall, .. } = self.reach(&laid, Travel::Along, tall, &label)?;
        let start = span.low.formula().cloned();
        let start = start.map(|low| self.stated(low, Kind::Length, "level"));
        let drawn = self.recipe.sketch(sketch)?;
        let body = self.recipe.extrude(drawn, start.transpose()?, tall)?;
        self.moved(body, turn.inverse().then(beside.turn))?;
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "feature",
                crate::Origin::Generated,
                crate::Outcome::Translated,
                "turn_within_a_prism",
            )
            .detail("The part of a turn is a full one within a prism over the angle"),
        );
        Ok(body)
    }

    /// How a sketch lies around its axis
    fn section(&mut self, drawn: Drawn<'_>, axis: Direction, from: [Shift; 2]) -> Result<Section> {
        let plane = drawn.state.plane;
        let right = Direction::new(axis.vector().cross(plane.normal().vector()))?;
        let [px, py] = [plane.x().vector(), plane.y().vector()];
        let [rx, ry] = [px.dot(right.vector()), py.dot(right.vector())];
        let [ax, ay] = [px.dot(axis.vector()), py.dot(axis.vector())];
        let project = |[u, v]: [Shift; 2]| -> Result<[Shift; 2]> {
            let [du, dv] = [u.minus(&from[0])?, v.minus(&from[1])?];
            Ok([
                du.times(rx)?.plus(&dv.times(ry)?)?,
                du.times(ax)?.plus(&dv.times(ay)?)?,
            ])
        };
        let flat = Laid::flat();
        let mut faces = Vec::new();
        let [across, along] = match plain(drawn.sketch.outline()) {
            PlannedLoop::Circle { center, radius } => {
                let radius = Shift::of(self.expr(radius)?)?;
                match self.stated_place(drawn, &flat, center)? {
                    Some(at) => {
                        let [x, y] = project(at)?;
                        [
                            Some(Span::beside(&x, &radius)?),
                            Some(Span::beside(&y, &radius)?),
                        ]
                    }
                    None => [None, None],
                }
            }
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let mut places = [Vec::new(), Vec::new()];
                let mut levels = Vec::new();
                let mut all_stated = true;
                for name in names {
                    match self.stated_place(drawn, &flat, name)? {
                        Some(at) => {
                            let [x, y] = project(at)?;
                            places[0].push(x);
                            places[1].push(y.clone());
                            levels.push(Some(y));
                        }
                        None => {
                            all_stated = false;
                            levels.push(None);
                        }
                    }
                }
                let now = from.each_ref().map(|own| own.mm(&self.recipe));
                let [u, v] = now;
                let from = v2(u?, v?);
                let beside = |name: &Key| {
                    let mut all = drawn.state.places.iter();
                    let (_, at) = all.find(|(own, _)| own == name)?;
                    let way = *at - from;
                    Some(v2(way.x * rx + way.y * ry, way.x * ax + way.y * ay))
                };
                let corners: Option<Vec<V2>> = names.iter().map(beside).collect();
                let corners = corners.ok_or_eyre("a corner has no solved place")?;
                if let Some(walls) = walls(drawn, &corners) {
                    let next = levels.iter().cycle().skip(1);
                    for ((a, b), wall) in levels.iter().zip(next).zip(walls) {
                        if let (Some(a), Some(b), Some(wall)) = (a, b, wall)
                            && a == b
                        {
                            faces.push((wall, a.clone()));
                        }
                    }
                }
                if all_stated {
                    let [x, y] = places.map(|own| Span::around(&own, &self.recipe));
                    [x?, y?]
                } else {
                    [None, None]
                }
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                ..
            } => match self.stated_place(drawn, &flat, center)? {
                Some(at) => {
                    let [x, y] = project(at)?;
                    let hw = self.shift(width)?.times(0.5)?;
                    let hh = self.shift(height)?.times(0.5)?;
                    let half_across = hw.times(rx.abs())?.plus(&hh.times(ry.abs())?)?;
                    let half_along = hw.times(ax.abs())?.plus(&hh.times(ay.abs())?)?;
                    [
                        Some(Span::beside(&x, &half_across)?),
                        Some(Span::beside(&y, &half_along)?),
                    ]
                }
                None => [None, None],
            },
            PlannedLoop::Profile2d(_) => [None, None],
        };
        let (around, wing) = match across {
            Some(own) => {
                let is_right = own.high.mm(&self.recipe)? > -own.low.mm(&self.recipe)?;
                let out = if is_right { right } else { right.reversed() };
                let neg_low = own.low.times(-1.0)?;
                let (around, signed) = if own.low.is_fixed() && own.high.is_fixed() {
                    let far = if is_right { own.high } else { neg_low };
                    (far.clone(), far)
                } else {
                    let around = widest(&own.high, &neg_low)?;
                    let zero = Expr::amount(0.0, Kind::Length)?;
                    let pos = match own.high.formula() {
                        Some(_) if own.high.is_fixed() && own.high.mm(&self.recipe)? <= 0.0 => {
                            Shift::default()
                        }
                        Some(_) if own.high.is_fixed() => own.high.clone(),
                        Some(high) => Shift::of(high.clone().or(Extreme::Most, zero.clone()))?,
                        None => Shift::default(),
                    };
                    let neg = match own.low.formula() {
                        Some(_) if own.low.is_fixed() && own.low.mm(&self.recipe)? >= 0.0 => {
                            Shift::default()
                        }
                        Some(_) if own.low.is_fixed() => own.low.clone(),
                        Some(low) => Shift::of(low.clone().or(Extreme::Least, zero))?,
                        None => Shift::default(),
                    };
                    let signed = pos.plus(&neg)?;
                    let signed = if is_right {
                        signed
                    } else {
                        signed.times(-1.0)?
                    };
                    (around, signed)
                };
                (Some(around), Some((signed, out)))
            }
            None => (None, None),
        };
        Ok(Section {
            reach: Reach { along, around },
            faces,
            wing,
        })
    }

    /// A body around an axis with what later steps need of it. The faces are given by how far along
    /// the axis they are
    fn grown(
        &mut self,
        body: BodyId,
        spindle: &Spindle,
        reach: Reach,
        faces: impl IntoIterator<Item = (FaceName, Shift)>,
        frame: Frame,
    ) -> Result<Grown> {
        let at = frame.place(&spindle.at)?;
        let mut levels = Vec::new();
        if let Some(up) = spindle.upright(&frame) {
            for (name, along) in faces {
                levels.push((name, at[2].plus(&along.times(up)?)?));
            }
        }
        let extent = match reach {
            Reach {
                along: Some(along),
                around: Some(around),
            } => Extent::around(spindle, &frame, &along, &around)?,
            _ => Extent([None, None, None]),
        };
        Ok(Grown::new(
            body,
            frame,
            levels,
            Extents::of(extent),
            Vec::new(),
        ))
    }
}

/// The walls that the source makes of the sides of an outline on their way around the axis, or
/// nothing for a sketch with curves that it splits in its own way. The corners are given by how far
/// from the axis and how far along it they are
///
/// The source counts the sides counterclockwise as seen with the sketch to the right of the axis, and
/// leaves out those on the axis itself
fn walls(drawn: Drawn<'_>, corners: &[V2]) -> Option<Vec<Option<FaceName>>> {
    let mut inner = 0;
    for hole in drawn.sketch.holes() {
        inner += match plain(hole) {
            PlannedLoop::Circle { .. } => 1,
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => names.len(),
            PlannedLoop::RoundedRectangle { .. } | PlannedLoop::Profile2d(_) => return None,
        };
    }
    let across = corners.iter().map(|own| own.x);
    let low = across.clone().fold(f64::INFINITY, f64::min);
    let high = across.fold(f64::NEG_INFINITY, f64::max);
    let is_turned_over = is_reversed(corners) != (low + high < 0.0);
    let next = corners.iter().cycle().skip(1);
    let mut sweeps: Vec<bool> = corners
        .iter()
        .zip(next)
        .map(|(a, b)| a.x.abs() > SPECK || b.x.abs() > SPECK)
        .collect();
    let of = sweeps.iter().filter(|sweeps| **sweeps).count() + inner;
    if is_turned_over {
        sweeps.reverse();
    }
    let own = FaceName::feature(drawn.step.as_str());
    let mut number = 0;
    let mut walls: Vec<Option<FaceName>> = Vec::new();
    for sweeps in sweeps {
        walls.push(sweeps.then(|| own.side(number, of)));
        number += usize::from(sweeps);
    }
    if is_turned_over {
        walls.reverse();
    }
    Some(walls)
}

/// The radius that holds both ends of a taper with any sizes
fn widest(bottom: &Shift, top: &Shift) -> Result<Shift> {
    Ok(match (bottom.formula(), top.formula()) {
        (Some(_), None) => bottom.clone(),
        (None, _) => top.clone(),
        (Some(a), Some(b)) if a == b => bottom.clone(),
        (Some(a), Some(b)) => Shift::of(a.clone().or(Extreme::Most, b.clone()))?,
    })
}

/// The directions that a plane through an axis can look in
///
/// A turn that sizes drive leaves one alone, which is its own axis. It comes first, as no other plane
/// stays level then
fn across(axis: Direction, beside: &Frame) -> Result<Vec<V3>> {
    let axis = axis.vector();
    let up = beside.turn.inverse().direction(Direction::Z);
    let base = Plane::facing(v3(0.0, 0.0, 0.0), Direction::new(axis)?)?;
    let all = beside
        .driven
        .spin()
        .map(Spin::axis)
        .into_iter()
        .chain([
            up,
            Direction::X,
            Direction::Y,
            Direction::Z,
            base.x(),
            base.y(),
        ])
        .map(|own| own.vector());
    Ok(all.filter(|own| own.dot(axis).abs() < LEANS).collect())
}

/// The turn around an axis from one direction square to it to another one
fn around(axis: Direction, from: V3, to: V3) -> Result<Placement> {
    let sin = axis.vector().dot(from.cross(to));
    let degrees = feruscad_kernel::trig::atan2(sin, from.dot(to)).to_degrees();
    let around = Axis {
        direction: axis,
        ..Axis::default()
    };
    Ok(Placement::new(Affine::turn(degrees, around))?)
}

/// The turn that lays a plane down with its axes along those of the file
pub(super) fn laying(plane: Plane) -> Result<Placement> {
    Ok(Placement::new(Affine::from_columns(
        plane.x().vector(),
        plane.y().vector(),
        plane.normal().vector(),
        v3(0.0, 0.0, 0.0),
    )?)?
    .inverse())
}
