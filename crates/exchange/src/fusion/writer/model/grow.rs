//! Follows the steps of a body and its tools, and writes each as steps of the file

use eyre::{OptionExt, Result, WrapErr, bail, ensure, eyre};
use feruscad_files::parametric::{
    Boolean, Depth, FirstWork, Formula, Key, Operand, Origin, PlannedDirection, PlannedDrillHead,
    PlannedFeature, PlannedLoop, PlannedPlane, PlannedProfile2d, PlannedRule, PlannedShape,
    PlannedSketch, PlannedTransform, SketchState, Support, Work,
};
use feruscad_kernel::{
    Affine, Axis, Direction, FaceName, Placement, PlaneName, Solid, Surface, v3,
};

use super::super::formula::{Extreme, Formula as Expr, Function, Kind, Sign};
use super::super::range::{Range, Side};
use super::super::recipe::{BodyId, PointId};
use super::body::Chain;
use super::outline::{is_one_simple_loop, plain};
use super::place::{
    Driven, Extent, Extents, Frame, Laid, Shift, Span, Spin, Stack, Way, is_same_turn, moved_level,
};
use super::turned::laying;
use super::{FailedStep, Outline, SPECK, Translation, Unsupported};
use crate::Outcome;

pub(super) enum AxisMotion {
    Fixed,
    Reversible(Expr),
    Turning,
}

/// A body of the source while the file grows with it
pub(super) struct Grown {
    body: BodyId,
    frame: Frame,
    /// The level faces that later sketches can lie on, by their names in the source
    levels: Vec<(FaceName, Cap)>,
    /// Where its material is
    extents: Extents,
    /// The corners of its outline, whose upright edges can be finished until the body moves
    corners: Vec<PointId>,
    fit: Fit,
}

/// How close the body of the file is to that of the source
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) enum Fit {
    /// Both have the same faces and edges
    #[default]
    Exact,
    /// No place of either surface is farther than this from the other one, in mm
    Within(f64),
}

impl Fit {
    /// The fit of a body that both parts make
    fn with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Exact, own) | (own, Self::Exact) => own,
            (Self::Within(a), Self::Within(b)) => Self::Within(a.max(b)),
        }
    }
}

/// A solid that is expected after some steps of the recipe
#[derive(Clone, Debug)]
pub(in super::super) struct Milestone {
    /// How many steps that change a body come before it
    pub after: usize,
    /// Which body it is
    pub body: BodyId,
    /// The stage of the source that has it
    pub stage: usize,
    /// How it looks, in the place that it has in the file
    pub solid: Solid,
    pub fit: Fit,
}

/// A part of a motion that is written in one way
pub(super) enum Motion<'a> {
    /// A shift that follows sizes
    Shift(&'a [Formula; 3]),
    /// A turn around an axis through the origin that follows sizes
    Spin(Direction, &'a Formula),
    /// A motion by fixed amounts
    Fixed(Placement),
}

/// A motion with what the motions after it that follow sizes still do to the body
struct Moving<'a> {
    motion: Motion<'a>,
    left: Driven,
}

/// The sketch of a step with its solved points
#[derive(Clone, Copy)]
pub(super) struct Drawn<'a> {
    /// The step of the source that has it
    pub source: &'a Key,
    /// What the file calls the step that it is for
    pub step: &'a Key,
    pub state: &'a SketchState,
    pub sketch: &'a PlannedSketch,
}

/// How far an extrusion goes
pub(super) struct Reached {
    /// The levels that it lies between
    pub span: Span,
    pub caps: Caps,
    /// The size for how tall it is
    pub tall: super::SizeId,
}

struct Cap {
    level: Shift,
    reversal: Option<Reversal>,
}

impl Cap {
    fn fixed((name, level): (FaceName, Shift)) -> (FaceName, Self) {
        (
            name,
            Self {
                level,
                reversal: None,
            },
        )
    }
}

#[derive(Clone)]
struct Reversal {
    signed: Expr,
    magnitude: super::SizeId,
}

pub(super) struct Caps {
    levels: [Shift; 2],
    reversal: Option<Reversal>,
}

impl Caps {
    pub(super) fn named(
        &self,
        ends: [FaceName; 2],
    ) -> impl Iterator<Item = (FaceName, Shift)> + use<> {
        let fixed = self.reversal.is_none().then(|| self.levels.clone());
        ends.into_iter().zip(fixed.into_iter().flatten())
    }

    fn supports(self, ends: [FaceName; 2]) -> Vec<(FaceName, Cap)> {
        ends.into_iter()
            .zip(self.levels)
            .map(|(name, level)| {
                (
                    name,
                    Cap {
                        level,
                        reversal: self.reversal.clone(),
                    },
                )
            })
            .collect()
    }
}

/// Which way an extrusion goes from its plane
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Travel {
    /// Along the normal
    Along,
    /// Against the normal
    Against,
}

impl<'a> Translation<'a> {
    /// Writes a body up to its last step, in the frame of the body that needs it
    pub(super) fn grow(&mut self, chain: &Chain<'a>, beside: Frame) -> Result<Grown> {
        let Frame {
            driven: mut left,
            turn: beside,
        } = beside;
        let plan = chain.plan();
        let first_step = chain.prefix().saturating_sub(1);
        let mut steps = Vec::new();
        for (index, step) in plan.then.iter().enumerate().skip(first_step) {
            let motions = self
                .motions(step)
                .wrap_err_with(|| FailedStep::at(index, step))?;
            steps.push((index, step, motions));
        }
        let mut moving = Vec::new();
        for (index, step, motions) in steps.into_iter().rev() {
            let mut own = Vec::new();
            for motion in motions.into_iter().rev() {
                let before = self
                    .before(&left, &motion)
                    .wrap_err_with(|| FailedStep::at(index, step))?;
                let left = std::mem::replace(&mut left, before);
                own.push(Moving { motion, left });
            }
            own.reverse();
            moving.push((index, step, own));
        }
        moving.reverse();
        self.recipe
            .next_steps_are(chain.source(plan.first.origin(), 0));
        let mut grown = if chain.prefix() > 0 {
            self.recipe
                .next_steps_are(chain.source(Origin::Generated, first_step));
            self.stored(chain.solid(first_step)?, left)?
        } else {
            let frame = Frame {
                driven: left,
                turn: beside,
            };
            self.first(chain, frame)
                .wrap_err_with(|| plan.first.name.to_string())?
        };
        self.milestone(chain, &grown, first_step)?;
        for (index, step, motions) in moving {
            self.recipe
                .next_steps_are(chain.source(step.origin.into(), index + 1));
            self.step(chain, &mut grown, index, step, &motions)
                .and_then(|()| self.milestone(chain, &grown, index + 1))
                .wrap_err_with(|| FailedStep::at(index, step))?;
        }
        Ok(grown)
    }

    /// The body that the first work of a chain makes
    fn first(&mut self, chain: &Chain<'a>, frame: Frame) -> Result<Grown> {
        let first = &chain.plan().first;
        match &first.work {
            FirstWork::Pad {
                on, sketch, height, ..
            } => {
                let drawn = chain.drawn(&first.name, sketch)?;
                let height = self.travel(height)?;
                self.standing(drawn, on, height, frame)
            }
            FirstWork::Shape(PlannedShape::Loft { sections }) => {
                self.lofted(chain, &first.name, sections, frame)
            }
            FirstWork::Shape(shape) => {
                let drawn = |sketch| chain.drawn(&first.name, sketch);
                self.shaped(&first.name, shape, drawn, frame)
            }
            FirstWork::Mechanical(own) => self.mechanical(&first.name, own, frame),
            FirstWork::Imported(_) => bail!("an imported body has no history"),
        }
    }

    /// What the motions that follow sizes do from before a motion on
    pub(super) fn before(&mut self, left: &Driven, motion: &Motion<'_>) -> Result<Driven> {
        match motion {
            Motion::Shift(by) => left.after_shift(&self.way(by)?),
            Motion::Spin(axis, angle) => left.after_spin(Spin::new(*axis, self.expr(angle)?)),
            Motion::Fixed(by) => left.before(*by),
        }
    }

    /// Puts a body up like the source has it
    pub(super) fn put_up(&mut self, grown: &mut Grown) -> Result<()> {
        if grown.frame.is_upright() {
            return Ok(());
        }
        let up = grown.frame.turn.inverse();
        self.recipe.motion(grown.body, up)?;
        grown.frame.turn = Placement::STILL;
        grown.moved(up)
    }

    /// Notes how a body has to look after the steps so far
    fn milestone(&mut self, chain: &Chain<'_>, grown: &Grown, own: usize) -> Result<()> {
        let solid = chain.solid(own)?.moved(grown.frame.map(&self.recipe)?)?;
        self.milestones.push(Milestone {
            after: self.recipe.item_count(),
            body: grown.body,
            stage: chain.stage_of(own),
            solid,
            fit: grown.fit,
        });
        Ok(())
    }

    fn motions(&self, step: &'a PlannedFeature) -> Result<Vec<Motion<'a>>> {
        let Work::Move(by) = &step.work else {
            return Ok(Vec::new());
        };
        let mut parts = Vec::new();
        self.flat(by, &mut parts)?;
        let mut motions: Vec<Motion<'a>> = Vec::new();
        for part in parts {
            match (motions.last_mut(), part) {
                (Some(Motion::Fixed(before)), Motion::Fixed(by)) => *before = before.then(by),
                (_, part) => motions.push(part),
            }
        }
        Ok(motions)
    }

    pub(super) fn flat(&self, by: &'a PlannedTransform, parts: &mut Vec<Motion<'a>>) -> Result<()> {
        match by {
            PlannedTransform::ShapeOp(_) => {
                bail!(Unsupported("shape operations are unsupported".into()))
            }
            PlannedTransform::Translate(by) if by.iter().all(|own| own.is_fixed()) => {
                let [x, y, z] = [
                    self.value(&by[0])?,
                    self.value(&by[1])?,
                    self.value(&by[2])?,
                ];
                parts.push(Motion::Fixed(Placement::shift(v3(x, y, z))?));
            }
            PlannedTransform::Translate(by) => parts.push(Motion::Shift(by)),
            PlannedTransform::RotateAxis { axis, angle } => {
                if !angle.is_fixed() {
                    parts.push(Motion::Spin(axis.direction(), angle));
                    return Ok(());
                }
                let around = Axis {
                    direction: axis.direction(),
                    ..Axis::default()
                };
                let turn = Affine::turn(self.value(angle)?, around);
                parts.push(Motion::Fixed(Placement::new(turn)?));
            }
            PlannedTransform::Compose(all) => {
                for own in all {
                    self.flat(own, parts)?;
                }
            }
        }
        Ok(())
    }

    /// Three lengths of the source as formulas of the recipe
    pub(super) fn way(&mut self, of: &[Formula; 3]) -> Result<Way> {
        let [x, y, z] = of;
        Ok([self.shift(x)?, self.shift(y)?, self.shift(z)?])
    }

    fn keeps_direction(&mut self, way: &PlannedDirection) -> Result<bool> {
        let PlannedDirection::Vector(way) = way else {
            return Ok(true);
        };
        let way = self.way(way)?;
        match self.axis_motion(&way)? {
            AxisMotion::Fixed => Ok(true),
            AxisMotion::Turning => Ok(false),
            AxisMotion::Reversible(lead) => bail!(Unsupported(format!(
                "nothing in the source keeps {} on one side of 0, where the plane turns around",
                self.recipe.words(&lead)
            ))),
        }
    }

    pub(super) fn axis_motion(&self, way: &Way) -> Result<AxisMotion> {
        let mut parts = Vec::new();
        for part in way {
            if let Some(part) = part.formula()
                && !part.cancels_out()?
            {
                parts.push(part.clone());
            }
        }
        let Some(lead) = parts.first().cloned() else {
            return Ok(AxisMotion::Fixed);
        };
        if !Expr::are_multiples(parts)? {
            return Ok(AxisMotion::Turning);
        }
        if self.recipe.sided(&lead).is_some() {
            Ok(AxisMotion::Fixed)
        } else {
            Ok(AxisMotion::Reversible(lead))
        }
    }

    /// The origin of a plane in the source. Its direction has to be a fixed one
    pub(super) fn origin(&mut self, plane: &PlannedPlane, normal: Direction) -> Result<Way> {
        let (origin, is_fixed) = match plane {
            PlannedPlane::Canonical { offset, .. } => {
                let offset = match offset {
                    Some(offset) => self.shift(offset)?,
                    None => Shift::default(),
                };
                let n = normal.vector();
                let way = [offset.times(n.x)?, offset.times(n.y)?, offset.times(n.z)?];
                (way, true)
            }
            PlannedPlane::Facing(plane) => {
                let mut is_fixed = self.keeps_direction(&plane.normal)?;
                if let Some(x) = &plane.x {
                    is_fixed &= self.keeps_direction(x)?;
                }
                (self.way(&plane.origin)?, is_fixed)
            }
            PlannedPlane::Axial { origin, normal } => {
                (self.way(origin)?, self.keeps_direction(normal)?)
            }
        };
        ensure!(
            is_fixed,
            Unsupported(
                "a plane that tilts with a parameter is unsupported, as no reference shows one"
                    .into()
            )
        );
        Ok(origin)
    }

    /// Where a level support of a body lies in the file, or nothing for one that is not level there
    pub(super) fn laid(
        &mut self,
        grown: &Grown,
        on: &Support,
        state: &SketchState,
    ) -> Result<Option<Laid>> {
        let frame = &grown.frame;
        let mut flip = None;
        let at = match on {
            Support::Plane(plane) => {
                let origin = self.origin(plane, state.plane.normal())?;
                frame.place(&origin)?
            }
            Support::Face(face) | Support::FaceOffset { face, .. } => {
                self.refuse_thread_wall(face)?;
                let normal = frame.turn.map().vector(state.plane.normal().vector());
                let cap = grown
                    .cap(face)
                    .ok_or_else(|| eyre!("support must be a level cap, which {face} is not"))?;
                if let Some(reversal) = &cap.reversal {
                    let magnitude = Expr::Size(reversal.magnitude);
                    self.holds(
                        &magnitude,
                        Range::ABOVE_ZERO,
                        state.feature.as_str(),
                        "an extrusion that supports a face must have nonzero height",
                    )?;
                    let signed = reversal.signed.clone();
                    let forward = self.recipe.stated(signed.clone(), Kind::Length)?.value() > 0.0;
                    let relative = if forward { signed } else { signed.negated() };
                    let factor = relative.both(Sign::Over, magnitude);
                    flip = Some(Expr::Size(
                        self.generated(factor, &format!("{}_orientation", state.feature))?,
                    ));
                }
                let level = match on {
                    Support::FaceOffset { offset, .. } => {
                        let distance = self.shift(offset)?.times(normal.z)?;
                        let distance = match &flip {
                            Some(factor) => distance.scaled(factor)?,
                            None => distance,
                        };
                        cap.level.plus(&distance)?
                    }
                    _ => cap.level.clone(),
                };
                // such a sketch counts from the place of the plane that is closest to the origin
                let [x, y, _] = frame.place(&Way::default())?;
                [x, y, level]
            }
        };
        let mut laid = match on {
            Support::Plane(_) => Laid::new(state.plane, frame, at, &self.recipe)?,
            _ => Laid::on_cap(state.plane, frame, at, &self.recipe)?,
        };
        if let Some(laid) = &mut laid {
            laid.flip = flip;
        }
        Ok(laid)
    }

    /// A body that one extrusion makes on a plane of its own, turned like in a frame if that lays
    /// the plane down
    fn standing(
        &mut self,
        drawn: Drawn<'_>,
        on: &PlannedPlane,
        height: Shift,
        beside: Frame,
    ) -> Result<Grown> {
        if let Some(rod) = self.swinging(drawn, on, &height, &beside)? {
            return Ok(rod);
        }
        let origin = self.origin(on, drawn.state.plane.normal())?;
        self.straight(drawn, origin, height, beside)
    }

    pub(super) fn straight(
        &mut self,
        drawn: Drawn<'_>,
        origin: Way,
        height: Shift,
        beside: Frame,
    ) -> Result<Grown> {
        let plane = drawn.state.plane;
        for turn in [beside.turn, Placement::STILL, laying(plane)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            let at = frame.place(&origin)?;
            if let Some(laid) = Laid::new(plane, &frame, at, &self.recipe)? {
                return self.extruded(drawn, height, &laid, frame);
            }
        }
        self.tilted(drawn, &origin, &height, beside)?.ok_or_else(|| Unsupported(
            "a rotation that follows parameters tilts the sketch. Only a circle, or a rectangle with sides along the axis of the rotation, can tilt".into(),
        ).into())
    }

    fn extruded(
        &mut self,
        drawn: Drawn<'_>,
        height: Shift,
        laid: &Laid,
        frame: Frame,
    ) -> Result<Grown> {
        let name = drawn.step;
        let label = format!("{name}_height");
        let Reached { span, caps, tall } = self.reach(laid, Travel::Along, height, &label)?;
        let level = match span.low.formula() {
            Some(low) => Some(self.stated(low.clone(), Kind::Length, "level")?),
            None => None,
        };
        let drawing = self.drawing(drawn, laid, &Outline::AsPlanned)?;
        let corners = drawing.corners;
        let base = self.recipe.sketch(drawing.sketch)?;
        let body = self.recipe.extrude(base, level, tall)?;
        let pad = FaceName::feature(name.as_str());
        let [x, y] = self.outline_extent(drawn, laid)?;
        Ok(Grown {
            body,
            frame,
            levels: caps.supports([pad.start(), pad.end()]),
            extents: Extents::of(Extent([x, y, Some(span)])),
            corners,
            fit: Fit::Exact,
        })
    }

    /// How far a sketch goes along x and y of the file, where its rules state it
    pub(super) fn outline_extent(
        &mut self,
        drawn: Drawn<'_>,
        laid: &Laid,
    ) -> Result<[Option<Span>; 2]> {
        match plain(drawn.sketch.outline()) {
            PlannedLoop::Circle { center, radius } => {
                let radius = Shift::of(self.expr(radius)?)?;
                let Some([x, y]) = self.stated_place(drawn, laid, center)? else {
                    return Ok([None, None]);
                };
                let [x, y] = [x, y].map(|own| Span::beside(&own, &radius));
                Ok([Some(x?), Some(y?)])
            }
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let mut places = [Vec::new(), Vec::new()];
                for name in names {
                    let Some([x, y]) = self.stated_place(drawn, laid, name)? else {
                        return Ok([None, None]);
                    };
                    places[0].push(x);
                    places[1].push(y);
                }
                let [x, y] = places.map(|own| Span::around(&own, &self.recipe));
                Ok([x?, y?])
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                ..
            } => {
                if laid.spin.is_some() {
                    return Ok([None, None]);
                }
                let Some([x, y]) = self.stated_place(drawn, laid, center)? else {
                    return Ok([None, None]);
                };
                let [wide, deep] = if laid.axes.is_swapped {
                    [height, width]
                } else {
                    [width, height]
                };
                let mut beside = |middle: Shift, size| {
                    Span::beside(&middle, &self.shift(size)?.times(0.5)?).map(Some)
                };
                Ok([beside(x, wide)?, beside(y, deep)?])
            }
            PlannedLoop::Profile2d(_) => Ok([None, None]),
        }
    }

    /// The place of a point along x and y of the file, or nothing for one that only follows from
    /// others that sizes drive
    pub(super) fn stated_place(
        &mut self,
        drawn: Drawn<'_>,
        laid: &Laid,
        name: &Key,
    ) -> Result<Option<[Shift; 2]>> {
        if let Some(([x, y], read)) = followed(drawn, name) {
            self.kept.keep(drawn.source, read);
            return self.in_file(laid, [&x, &y]).map(Some);
        }
        if !drawn.sketch.rules().iter().all(is_fixed_rule) {
            return Ok(None);
        }
        let mut places = drawn.state.places.iter();
        let Some((_, at)) = places.find(|(own, _)| own == name) else {
            return Ok(None);
        };
        self.kept.keep(drawn.source, drawn.sketch.rules());
        laid.placed([Shift::fixed(at.x)?, Shift::fixed(at.y)?])
            .map(Some)
    }

    /// The levels that an extrusion reaches
    ///
    /// One that can go to both sides of its plane starts at the lower end of the two
    pub(super) fn reach(
        &mut self,
        laid: &Laid,
        travel: Travel,
        far: Shift,
        name: &str,
    ) -> Result<Reached> {
        let far = match &laid.flip {
            Some(flip) => far.scaled(flip)?,
            None => far,
        };
        let far = far.formula().ok_or_eyre("an extrusion goes nowhere")?;
        let is_up = (travel == Travel::Along) == laid.axes.is_up;
        let level = laid.level.clone();
        let Some(own) = self.recipe.sided(far) else {
            let tall = self.generated(far.clone().through(Function::Abs), name)?;
            let way = Shift::of(far.clone())?.times(if is_up { 1.0 } else { -1.0 })?;
            let low = level.plus(&way.or(Extreme::Least, &Shift::default())?)?;
            return Ok(Reached {
                span: Span::upward(low, Shift::of(Expr::Size(tall))?)?,
                caps: Caps {
                    levels: [level.clone(), level.plus(&way)?],
                    reversal: Some(Reversal {
                        signed: far.clone(),
                        magnitude: tall,
                    }),
                },
                tall,
            });
        };
        let is_up = is_up == (own.side() == Side::Above);
        let tall = self.generated(own.into_size(), name)?;
        let long = Shift::of(Expr::Size(tall))?;
        let (span, far) = if is_up {
            let span = Span::upward(level, long)?;
            let far = span.high.clone();
            (span, far)
        } else {
            let span = Span::downward(level, long)?;
            let far = span.low.clone();
            (span, far)
        };
        Ok(Reached {
            span,
            caps: Caps {
                levels: [laid.level.clone(), far],
                reversal: None,
            },
            tall,
        })
    }

    /// A block of fixed sizes in place of some first steps. No size of the source drives it
    fn stored(&mut self, base: &Solid, driven: Driven) -> Result<Grown> {
        let frame = Frame {
            driven,
            turn: Placement::STILL,
        };
        ensure!(
            !frame.driven.is_spinning(),
            "a stored block cannot follow a rotation that parameters drive"
        );
        let shift = frame.place(&Way::default())?;
        let topology = base.topology()?;
        let (body, height, corners) = self.block(base, &shift)?;
        let tall = Shift::of(Expr::Size(height))?;
        let span = Span::upward(shift[2].clone(), tall)?;
        let mut levels = Vec::new();
        for face in topology.faces() {
            let Surface::Flat { outward, .. } = face.surface() else {
                continue;
            };
            let level = match outward.vector().z {
                up if up > 0.5 => &span.high,
                up if up < -0.5 => &span.low,
                _ => continue,
            };
            let names = topology.names_of(face)?;
            levels.extend(
                names
                    .into_iter()
                    .map(|name| Cap::fixed((name, level.clone()))),
            );
        }
        let size = base.bounds().size();
        let [x, y] = [(&shift[0], size.x), (&shift[1], size.y)]
            .map(|(low, size)| Span::upward(low.clone(), Shift::fixed(size)?));
        Ok(Grown {
            body,
            frame,
            levels,
            extents: Extents::of(Extent([Some(x?), Some(y?), Some(span)])),
            corners,
            fit: Fit::Exact,
        })
    }

    fn step(
        &mut self,
        chain: &Chain<'a>,
        grown: &mut Grown,
        index: usize,
        step: &'a PlannedFeature,
        motions: &[Moving<'_>],
    ) -> Result<()> {
        match &step.work {
            Work::Move(_) => {
                for motion in motions {
                    self.go(grown, &step.name, motion)?;
                }
            }
            Work::Pattern(own) => self.repeated(&step.name, own, chain.built(), grown)?,
            Work::Pad { on, sketch, height } => {
                let drawn = chain.drawn(&step.name, sketch)?;
                let height = self.travel(height)?;
                let frame = grown.frame.clone();
                let tool = match on {
                    Support::Plane(plane) => self.standing(drawn, plane, height, frame)?,
                    Support::Face(_) | Support::FaceOffset { .. } => {
                        let laid = self.laid(grown, on, drawn.state)?;
                        let laid = laid.ok_or_eyre("the pad stands on a face that is not level")?;
                        ensure!(
                            laid.flip.is_none(),
                            "a pad on a reversing face is unsupported"
                        );
                        self.extruded(drawn, height, &laid, frame)?
                    }
                };
                self.combined(grown, tool, Boolean::Join)?;
            }
            Work::Boolean { op, tool } => {
                let frame = grown.frame.clone();
                let tool = match tool {
                    Operand::Prism { on, sketch, height } => {
                        let drawn = chain.drawn(&step.name, sketch)?;
                        let height = self.travel(height)?;
                        self.standing(drawn, on, height, frame)?
                    }
                    Operand::Construction(plan) => {
                        let own = chain.tool(&step.name, index, plan)?;
                        let outer = chain.source(step.origin.into(), index + 1);
                        let tool = self.grow(&own, frame)?;
                        self.recipe.next_steps_are(outer);
                        tool
                    }
                    Operand::Shape(PlannedShape::Loft { sections }) => {
                        self.lofted(chain, &step.name, sections, frame)?
                    }
                    Operand::Shape(shape) => {
                        let drawn = |sketch| chain.drawn(&step.name, sketch);
                        self.shaped(&step.name, shape, drawn, frame)?
                    }
                    Operand::Mechanical(own) => self.mechanical(&step.name, own, frame)?,
                };
                self.combined(grown, tool, *op)?;
            }
            Work::Pocket { on, sketch, depth } => {
                let drawn = chain.drawn(&step.name, sketch)?;
                self.pocket(grown, chain.solid(index)?, drawn, on, depth)?;
            }
            Work::Round { edges, radius } => {
                let corners = self.corners(chain, grown, edges, index)?;
                let radius = self.size(radius, &format!("{}_radius", step.name))?;
                self.recipe.fillet(grown.body, corners, radius)?;
            }
            Work::Chamfer { edges, size } => {
                let corners = self.corners(chain, grown, edges, index)?;
                let size = self.size(size, &format!("{}_size", step.name))?;
                self.recipe.chamfer(grown.body, corners, size)?;
            }
        }
        Ok(())
    }

    fn go(&mut self, grown: &mut Grown, name: &Key, moving: &Moving<'_>) -> Result<()> {
        // the places before a motion that follows sizes have had it from the start
        let (reason, detail) = match &moving.motion {
            Motion::Fixed(by) => {
                self.put_up(grown)?;
                self.recipe.motion(grown.body, *by)?;
                grown.frame.driven = moving.left.clone();
                return grown.moved(*by);
            }
            Motion::Shift(_) => (
                "translation_in_sketch_positions",
                "The translation follows parameters, so the sketches before it are drawn at its end",
            ),
            Motion::Spin(..) => (
                "rotation_in_sketch_positions",
                "The rotation follows parameters, so the sketches before it are drawn turned",
            ),
        };
        grown.frame.driven = moving.left.clone();
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "motion",
                crate::Origin::Inferred,
                Outcome::Translated,
                reason,
            )
            .detail(detail),
        );
        Ok(())
    }

    /// Uses a tool up on a body
    fn combined(&mut self, grown: &mut Grown, mut tool: Grown, op: Boolean) -> Result<()> {
        if !is_same_turn(grown.frame.turn, tool.frame.turn) {
            self.put_up(grown)?;
            self.put_up(&mut tool)?;
        }
        self.recipe.combine(grown.body, tool.body, op)?;
        if op == Boolean::Join {
            grown.extents.join(tool.extents);
        }
        grown.levels.extend(tool.levels);
        grown.fit = grown.fit.with(tool.fit);
        Ok(())
    }

    fn pocket(
        &mut self,
        grown: &mut Grown,
        stock: &Solid,
        drawn: Drawn<'_>,
        on: &Support,
        depth: &Depth,
    ) -> Result<()> {
        if let Support::Plane(plane) = on
            && self.is_swinging(plane)?
        {
            return self.slanted(grown, drawn, on, depth);
        }
        let state = drawn.state;
        let mut laid = self.laid(grown, on, state)?;
        if laid.is_none() && matches!(on, Support::Plane(_)) {
            self.put_up(grown)?;
            laid = self.laid(grown, on, state)?;
        }
        let Some(laid) = laid else {
            return self.slanted(grown, drawn, on, depth);
        };
        if laid.flip.is_some() {
            let sketch = drawn.sketch;
            let aligned = sketch.rules().iter().all(|rule| {
                matches!(
                    rule,
                    PlannedRule::At { .. }
                        | PlannedRule::Coordinates { .. }
                        | PlannedRule::Horizontal { .. }
                        | PlannedRule::Vertical { .. }
                        | PlannedRule::Distance { .. }
                )
            });
            let supported = match plain(sketch.outline()) {
                PlannedLoop::Circle { .. }
                | PlannedLoop::Polygon(_)
                | PlannedLoop::UnorientedPolygon(_) => true,
                PlannedLoop::Profile2d(profile) => {
                    matches!(**profile, PlannedProfile2d::RegularPolygon { .. })
                }
                PlannedLoop::RoundedRectangle { .. } => false,
            };
            ensure!(
                aligned && sketch.holes().is_empty() && supported,
                "this pocket cannot follow a reversing face"
            );
        }
        let bounds = stock.moved(grown.frame.map(&self.recipe)?)?.bounds();
        let shaft = Shaft {
            drawn,
            laid: &laid,
            room: [bounds.low.z, bounds.high.z],
        };
        match depth {
            Depth::Through => self.onward(grown, &shaft),
            Depth::Blind(far) => {
                let far = self.travel(far)?;
                self.blind(grown, &shaft, far)
            }
            Depth::AlongNormal(far) => {
                let far = self.travel(far)?;
                self.taken(grown, &shaft, Travel::Along, far)
            }
            Depth::Drill { depth, head } => {
                let far = match depth {
                    Some(far) => {
                        let far = self.shift(far)?;
                        self.blind(grown, &shaft, far.clone())?;
                        Some(far)
                    }
                    None => {
                        self.through(grown, &shaft)?;
                        None
                    }
                };
                self.head(grown, &shaft, head, far)
            }
        }
    }

    /// A pocket that enters the body at an angle, as a second body that is cut away
    fn slanted(
        &mut self,
        grown: &mut Grown,
        drawn: Drawn<'_>,
        on: &Support,
        depth: &Depth,
    ) -> Result<()> {
        let Support::Plane(plane) = on else {
            bail!("the pocket starts on a face that is not level");
        };
        let height = match depth {
            Depth::AlongNormal(far) => self.travel(far)?,
            Depth::Blind(far) => self.travel(far)?.times(-1.0)?,
            Depth::Through | Depth::Drill { .. } => bail!(
                "a drill or a pocket through everything that enters the body at an angle is unsupported"
            ),
        };
        let tool = self.standing(drawn, plane, height, grown.frame.clone())?;
        self.combined(grown, tool, Boolean::Cut)
    }

    /// A pocket that ends inside of the body
    fn blind(&mut self, grown: &mut Grown, shaft: &Shaft<'_>, far: Shift) -> Result<()> {
        let level = shaft.laid.level.mm(&self.recipe)?;
        let deep = far.mm(&self.recipe)?;
        let [low, high] = shaft.room;
        let is_out = if shaft.laid.axes.is_up {
            level - deep <= low + SPECK
        } else {
            level + deep >= high - SPECK
        };
        ensure!(
            !is_out,
            "a blind pocket reaches or passes the opposite face"
        );
        self.taken(grown, shaft, Travel::Against, far)
    }

    /// Takes the region of a sketch away over a distance
    fn taken(
        &mut self,
        grown: &mut Grown,
        shaft: &Shaft<'_>,
        travel: Travel,
        far: Shift,
    ) -> Result<()> {
        let name = format!("{}_depth", shaft.drawn.step);
        let Reached { span, caps, tall } = self.reach(shaft.laid, travel, far, &name)?;
        self.cut(grown, shaft, &Outline::AsPlanned, &span.low, tall, None)?;
        let floor = FaceName::feature(shaft.drawn.step.as_str()).end();
        if caps.reversal.is_none() {
            let [_, far] = caps.levels;
            grown.levels.push(Cap::fixed((floor, far)));
        }
        Ok(())
    }

    fn cut(
        &mut self,
        grown: &mut Grown,
        shaft: &Shaft<'_>,
        outline: &Outline,
        low: &Shift,
        depth: super::SizeId,
        lean: Option<Expr>,
    ) -> Result<()> {
        let drawing = self.drawing(shaft.drawn, shaft.laid, outline)?;
        let drawn = self.recipe.sketch(drawing.sketch)?;
        let start = low.formula().cloned();
        let start = start.map(|low| self.stated(low, Kind::Length, "level"));
        let lean = lean.map(|lean| self.stated(lean, Kind::Angle, "angle"));
        let (start, lean) = (start.transpose()?, lean.transpose()?);
        if matches!(outline, Outline::AsPlanned) && !is_one_simple_loop(shaft.drawn.sketch) {
            let tool = self.recipe.extrude(drawn, start, depth)?;
            self.assumptions.push(
                super::super::evidence(
                    shaft.drawn.step.as_str(),
                    "feature",
                    crate::Origin::Generated,
                    Outcome::Translated,
                    "pocket_as_combined_body",
                )
                .detail("The pocket is a body of its own that is cut away"),
            );
            return self.recipe.combine(grown.body, tool, Boolean::Cut);
        }
        self.recipe.pocket(grown.body, drawn, start, depth, lean)
    }

    /// Goes through everything on both sides of the plane, as a drill does
    fn through(&mut self, grown: &mut Grown, shaft: &Shaft<'_>) -> Result<()> {
        let stack = grown.stack()?;
        if is_round(shaft.drawn.sketch)
            && let Some(limits) = stack.stays_above_ground(&self.declared)
        {
            return self.bored(grown, shaft, limits);
        }
        let around = stack.around()?;
        self.spanned(grown, shaft, around, Held::Low)
    }

    /// Goes from the plane against its normal through everything, and leaves what is behind the plane
    fn onward(&mut self, grown: &mut Grown, shaft: &Shaft<'_>) -> Result<()> {
        let stack = grown.stack()?;
        let Laid { axes, level, .. } = shaft.laid;
        if shaft.laid.flip.is_some() {
            let stock = stack.around()?;
            let below = level.minus(&stock.low)?;
            let above = stock.high.minus(level)?;
            let depth = below.or(Extreme::Most, &above)?.plus(&Shift::fixed(AIR)?)?;
            let name = format!("{}_depth", shaft.drawn.step);
            let Reached { span, tall, .. } =
                self.reach(shaft.laid, Travel::Against, depth, &name)?;
            return self.cut(grown, shaft, &Outline::AsPlanned, &span.low, tall, None);
        }
        let is_round = is_round(shaft.drawn.sketch);
        let is_on_end = stack.only().is_some_and(|own| {
            let end = if axes.is_up { &own.high } else { &own.low };
            end == level
        });
        if is_round
            && is_on_end
            && let Some(limits) = stack.stays_above_ground(&self.declared)
        {
            return self.bored(grown, shaft, limits);
        }
        let (ahead, held) = if axes.is_up {
            (stack.below(level)?, Held::High)
        } else {
            (stack.above(level)?, Held::Low)
        };
        self.spanned(grown, shaft, ahead, held)
    }

    /// A native hole, which goes up from the ground through everything
    fn bored(
        &mut self,
        grown: &Grown,
        shaft: &Shaft<'_>,
        limits: Vec<super::SizeId>,
    ) -> Result<()> {
        let PlannedLoop::Circle { center, radius } = plain(shaft.drawn.sketch.outline()) else {
            bail!("only a round pocket can be a hole");
        };
        let diameter = self.diameter(shaft.drawn.step, radius)?;
        let drawing = self.drawing(shaft.drawn, shaft.laid, &Outline::Center)?;
        let point = drawing.point(center)?;
        let drawn = self.recipe.sketch(drawing.sketch)?;
        self.recipe.hole(grown.body, drawn, point, diameter)?;
        for id in limits {
            self.hole_limit(id);
        }
        Ok(())
    }

    /// Takes the region of a sketch away between two levels. A cut that sizes can bring to nothing
    /// goes on from the end that is held over a little air
    fn spanned(
        &mut self,
        grown: &mut Grown,
        shaft: &Shaft<'_>,
        span: Span,
        held: Held,
    ) -> Result<()> {
        let tall = span.tall.formula().ok_or_eyre("the cut has no depth")?;
        let is_kept = self.recipe.range(tall).side() == Some(Side::Above);
        let span = if is_kept {
            span
        } else {
            let tall = span.tall.or(Extreme::Most, &Shift::fixed(AIR)?)?;
            match held {
                Held::Low => Span::upward(span.low, tall)?,
                Held::High => Span::downward(span.high, tall)?,
            }
        };
        let tall = span.tall.formula().ok_or_eyre("the cut has no depth")?;
        let depth = self.generated(tall.clone(), &format!("{}_depth", shaft.drawn.step))?;
        self.cut(grown, shaft, &Outline::AsPlanned, &span.low, depth, None)
    }

    fn diameter(&mut self, step: &Key, radius: &Formula) -> Result<super::SizeId> {
        let twice = Expr::amount(2.0, Kind::Number)?;
        let diameter = self.expr(radius)?.both(Sign::Times, twice);
        self.generated(diameter, &format!("{step}_diameter"))
    }

    /// The widening where a drill enters, as a second cut around the same center
    fn head(
        &mut self,
        grown: &mut Grown,
        shaft: &Shaft<'_>,
        head: &PlannedDrillHead,
        far: Option<Shift>,
    ) -> Result<()> {
        let step = shaft.drawn.step;
        let PlannedLoop::Circle { radius: shank, .. } = plain(shaft.drawn.sketch.outline()) else {
            bail!("only a round hole has a head");
        };
        let detail = match head {
            PlannedDrillHead::Plain => return Ok(()),
            PlannedDrillHead::Counterbore { radius, depth } => {
                let radius = self.expr(radius)?;
                let depth = self.shift(depth)?;
                let name = format!("{step}_head_depth");
                let Reached { span, tall, .. } =
                    self.reach(shaft.laid, Travel::Against, depth, &name)?;
                let outline = Outline::Round(radius);
                self.cut(grown, shaft, &outline, &span.low, tall, None)?;
                "The counterbore is a concentric cut"
            }
            PlannedDrillHead::Countersink { radius, angle } => {
                // the cone goes on to half the radius of the hole, where nothing is left to cut
                let half = Expr::amount(2.0, Kind::Number)?;
                let inner = self.expr(shank)?.both(Sign::Over, half.clone());
                let radius = self.expr(radius)?;
                let lean = self.expr(angle)?.both(Sign::Over, half);
                let deep = radius.clone().both(Sign::Minus, inner.clone());
                let deep = deep.both(Sign::Over, lean.clone().through(Function::Tan));
                let deep = Shift::of(deep)?;
                if let Some(far) = far {
                    ensure!(
                        deep.mm(&self.recipe)? < far.mm(&self.recipe)? - SPECK,
                        "the cone of the countersink reaches the floor of the hole"
                    );
                }
                let name = format!("{step}_head_depth");
                let Reached { span, tall, .. } =
                    self.reach(shaft.laid, Travel::Against, deep, &name)?;
                let (wide, lean) = if let Some(flip) = &shaft.laid.flip {
                    let up = if shaft.laid.axes.is_up {
                        flip.clone()
                    } else {
                        flip.clone().negated()
                    };
                    let sum = inner.clone().both(Sign::Plus, radius.clone());
                    let delta = inner
                        .both(Sign::Minus, radius)
                        .both(Sign::Times, up.clone());
                    let wide = sum
                        .both(Sign::Plus, delta)
                        .both(Sign::Over, Expr::amount(2.0, Kind::Number)?);
                    (wide, lean.both(Sign::Times, up))
                } else if shaft.laid.axes.is_up {
                    (inner, lean)
                } else {
                    (radius, lean.negated())
                };
                let outline = Outline::Round(wide);
                self.cut(grown, shaft, &outline, &span.low, tall, Some(lean))?;
                "The countersink is a concentric cut with a taper"
            }
        };
        self.assumptions.push(
            super::super::evidence(
                step.as_str(),
                "drill_head",
                crate::Origin::Inferred,
                Outcome::Translated,
                "head_as_concentric_cut",
            )
            .detail(detail),
        );
        Ok(())
    }
}

/// The least depth of a cut that has nothing left to take away, in mm
const AIR: f64 = 1.0;

/// The end of a cut that stays where it is for any depth
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    Low,
    High,
}

/// The region that a drill or pocket takes away, and where it starts
struct Shaft<'a> {
    drawn: Drawn<'a>,
    laid: &'a Laid,
    /// The levels of the material now, in mm
    room: [f64; 2],
}

impl Grown {
    pub(super) fn new(
        body: BodyId,
        frame: Frame,
        levels: Vec<(FaceName, Shift)>,
        extents: Extents,
        corners: Vec<PointId>,
    ) -> Self {
        Self {
            body,
            frame,
            levels: levels.into_iter().map(Cap::fixed).collect(),
            extents,
            corners,
            fit: Fit::Exact,
        }
    }

    /// The same body as one that only comes close to the source
    pub(super) fn within(mut self, mm: f64) -> Self {
        self.fit = self.fit.with(Fit::Within(mm));
        self
    }

    pub(super) fn fit(&self) -> Fit {
        self.fit
    }

    pub(super) fn body(&self) -> BodyId {
        self.body
    }

    /// Takes in material with its level faces
    pub(super) fn gains(
        &mut self,
        own: Extent,
        levels: impl IntoIterator<Item = (FaceName, Shift)>,
    ) {
        self.extents.join(Extents::of(own));
        self.levels.extend(levels.into_iter().map(Cap::fixed));
    }

    pub(super) fn frame(&self) -> &Frame {
        &self.frame
    }

    pub(super) fn corners(&self) -> &[PointId] {
        &self.corners
    }

    fn stack(&self) -> Result<Stack> {
        let own = self.extents.stack();
        own.ok_or_eyre("the sketch of a turned body does not state how far it now goes up and down")
    }

    /// Follows a fixed motion of the file
    fn moved(&mut self, by: Placement) -> Result<()> {
        let mut levels = Vec::new();
        for (name, cap) in &self.levels {
            if let Some(level) = moved_level(&cap.level, by)? {
                levels.push((
                    name.clone(),
                    Cap {
                        level,
                        reversal: cap.reversal.clone(),
                    },
                ));
            }
        }
        self.levels = levels;
        self.extents = self.extents.moved(by)?;
        self.corners.clear();
        Ok(())
    }

    /// The level of a face of an earlier step
    fn cap(&self, face: &FaceName) -> Option<&Cap> {
        let mut levels = self.levels.iter();
        let found = levels.find(|(name, _)| name == face);
        found.map(|(_, level)| level)
    }
}

/// Whether a sketch is a circle without anything in it
fn is_round(sketch: &PlannedSketch) -> bool {
    sketch.holes().is_empty() && matches!(plain(sketch.outline()), PlannedLoop::Circle { .. })
}

/// A coordinate of a point that follows from what rules state
struct Known<'a> {
    point: &'a Key,
    place: Formula,
    /// The rules that lead to it from another point, or state it
    by: Vec<&'a PlannedRule>,
    from: Option<&'a Key>,
}

/// The coordinates of a point as far as they follow from places that rules state, over lines along the
/// axes of the sketch, with the rules that they follow from
fn followed<'a>(drawn: Drawn<'a>, name: &Key) -> Option<([Formula; 2], Vec<&'a PlannedRule>)> {
    let rules = drawn.sketch.rules();
    let is_along = |rule: &PlannedRule, axis: usize, ends: [&Key; 2]| match rule {
        PlannedRule::Horizontal { a, b } => axis == 0 && ([a, b] == ends || [b, a] == ends),
        PlannedRule::Vertical { a, b } => axis == 1 && ([a, b] == ends || [b, a] == ends),
        _ => false,
    };
    let now = |of: &Key, axis: usize| {
        let mut places = drawn.state.places.iter();
        let (_, at) = places.find(|(own, _)| own == of)?;
        Some([at.x, at.y][axis])
    };
    let mut known: [Vec<Known<'a>>; 2] = Default::default();
    for rule in rules {
        if let PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } = rule {
            for (known, place) in known.iter_mut().zip([x, y]) {
                known.push(Known {
                    point,
                    place: place.clone(),
                    by: vec![rule],
                    from: None,
                });
            }
        }
    }
    // each round finds a place or is the last one
    loop {
        let mut found = Vec::new();
        for rule in rules {
            let (along, [a, b], length) = match rule {
                PlannedRule::Horizontal { a, b } => ([None, Some(vec![rule])], [a, b], None),
                PlannedRule::Vertical { a, b } => ([Some(vec![rule]), None], [a, b], None),
                PlannedRule::Distance { a, b, length } => {
                    let runs = |axis| {
                        let line = rules.iter().find(|own| is_along(own, axis, [a, b]))?;
                        Some(vec![rule, line])
                    };
                    ([runs(0), runs(1)], [a, b], Some(length))
                }
                _ => continue,
            };
            for (axis, by) in along.iter().enumerate() {
                let Some(by) = by else { continue };
                for (from, to) in [(a, b), (b, a)] {
                    let (Some(start), None) =
                        (known_at(&known[axis], from), known_at(&known[axis], to))
                    else {
                        continue;
                    };
                    let (Some(here), Some(there)) = (now(from, axis), now(to, axis)) else {
                        continue;
                    };
                    let start = start.place.clone();
                    let place = match length {
                        None => start,
                        Some(length) if there < here => start - length.clone(),
                        Some(length) => start + length.clone(),
                    };
                    let own = Known {
                        point: to,
                        place,
                        by: by.clone(),
                        from: Some(from),
                    };
                    found.push((axis, own));
                }
            }
        }
        if found.is_empty() {
            break;
        }
        for (axis, own) in found {
            if known_at(&known[axis], own.point).is_none() {
                known[axis].push(own);
            }
        }
    }
    let [x, y] = known.each_ref().map(|all| known_at(all, name));
    let places = [x?.place.clone(), y?.place.clone()];
    let mut read = Vec::new();
    for all in &known {
        let mut next = Some(name);
        while let Some(own) = next.and_then(|point| known_at(all, point)) {
            read.extend(&own.by);
            next = own.from;
        }
    }
    Some((places, read))
}

fn known_at<'k, 'a>(all: &'k [Known<'a>], point: &Key) -> Option<&'k Known<'a>> {
    all.iter().find(|own| own.point == point)
}

/// Whether no size drives a rule of a sketch
fn is_fixed_rule(rule: &PlannedRule) -> bool {
    match rule {
        PlannedRule::At { x, y, .. } | PlannedRule::Coordinates { x, y, .. } => {
            x.is_fixed() && y.is_fixed()
        }
        PlannedRule::Distance { length, .. } => length.is_fixed(),
        PlannedRule::DistanceX { offset, .. } | PlannedRule::DistanceY { offset, .. } => {
            offset.is_fixed()
        }
        PlannedRule::PointOnCircle { radius, .. }
        | PlannedRule::TangentLineCircle { radius, .. } => radius.is_fixed(),
        PlannedRule::Angle { angle, .. } => angle.is_fixed(),
        PlannedRule::Horizontal { .. }
        | PlannedRule::Vertical { .. }
        | PlannedRule::Parallel { .. }
        | PlannedRule::Perpendicular { .. }
        | PlannedRule::Midpoint { .. }
        | PlannedRule::Symmetric { .. }
        | PlannedRule::OnLine { .. }
        | PlannedRule::EqualLength { .. } => true,
    }
}

/// Whether the first pad lies on the ground itself
pub(super) fn is_grounded(work: &FirstWork) -> bool {
    matches!(
        work,
        FirstWork::Pad {
            on: PlannedPlane::Canonical {
                plane: PlaneName::Xy,
                offset: None,
            },
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::{Formula, PlannedRule, is_fixed_rule};

    #[test]
    fn offsets_and_radii_keep_their_drivers() {
        let key = |name: &str| name.parse().unwrap();
        for (size, fixed) in [(Formula::mm(4.), true), (Formula::of(&key("width")), false)] {
            for rule in [
                PlannedRule::DistanceX {
                    a: key("a"),
                    b: key("b"),
                    offset: size.clone(),
                },
                PlannedRule::DistanceY {
                    a: key("a"),
                    b: key("b"),
                    offset: size.clone(),
                },
                PlannedRule::PointOnCircle {
                    point: key("a"),
                    center: key("c"),
                    radius: size.clone(),
                },
                PlannedRule::TangentLineCircle {
                    a: key("a"),
                    b: key("b"),
                    center: key("c"),
                    radius: size,
                },
            ] {
                assert_eq!(is_fixed_rule(&rule), fixed, "{rule:?}");
            }
        }
    }
}
