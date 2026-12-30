//! Follows the steps of a body and its tools, and writes each as steps of the file

use std::sync::Arc;

use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::{
    Boolean, Depth, FirstWork, Key, Operand, Origin, PlannedBody, PlannedDirection,
    PlannedDrillHead, PlannedFeature, PlannedLoop, PlannedPlane, PlannedRule, PlannedSketch,
    PlannedTransform, RebuiltBody, SketchState, Support, Work,
};
use feruscad_kernel::{Affine, Axis, FaceName, Placement, PlaneName, Solid, v3};

use super::super::formula::{Formula as Expr, Function, Kind, Sign};
use super::super::recipe::{BodyId, PointId, Source};
use super::place::{
    Extent, Extents, Frame, Laid, Shift, Span, Stack, Way, is_same_turn, moved_level, plus,
    turn_of, turned,
};
use super::{FailedStep, Outline, SPECK, Translation};
use crate::Outcome;

/// A body of the source while the file grows with it
pub(super) struct Grown {
    body: BodyId,
    frame: Frame,
    /// The level faces that later sketches can lie on, by their names in the source. Those of a stored
    /// block have none
    levels: Vec<(Option<FaceName>, Shift)>,
    /// Where its material is
    extents: Extents,
    /// The corners of its outline, whose upright edges can be finished until the body moves
    corners: Vec<PointId>,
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
}

/// A part of a motion that is written in one way
enum Motion<'a> {
    /// A shift that follows sizes
    Driven(&'a [feruscad_files::parametric::Formula; 3]),
    /// A motion by fixed amounts
    Fixed(Placement),
}

/// The chain of a body with its solved stages
pub(super) struct Chain<'a> {
    pub plan: &'a PlannedBody,
    pub built: &'a RebuiltBody,
    /// How many steps are stored as one block
    pub prefix: usize,
    /// The step of the part that needs the body as a tool, or nothing for the part itself
    pub stage: Option<usize>,
}

/// The sketch of a step with its solved points
#[derive(Clone, Copy)]
pub(super) struct Drawn<'a> {
    pub step: &'a Key,
    pub state: &'a SketchState,
    pub sketch: &'a PlannedSketch,
}

impl<'a> Chain<'a> {
    fn source(&self, origin: Origin, own: usize) -> Source {
        Source {
            origin,
            stage: self.stage.unwrap_or(own),
        }
    }

    fn drawn(&self, step: &'a Key, sketch: &'a PlannedSketch) -> Result<Drawn<'a>> {
        let mut sketches = self.built.sketches.iter();
        let state = sketches.find(|own| own.feature == *step);
        Ok(Drawn {
            step,
            state: state.ok_or_eyre("its sketch was not solved")?,
            sketch,
        })
    }

    fn solid(&self, stage: usize) -> Result<&Arc<Solid>> {
        let solid = self.built.stage_solid(stage);
        solid.ok_or_eyre("missing intermediate body")
    }
}

/// Which way an extrusion goes from its plane
#[derive(Clone, Copy, PartialEq, Eq)]
enum Travel {
    /// Along the normal
    Along,
    /// Against the normal
    Against,
}

impl<'a> Translation<'a> {
    /// Writes a body up to its last step, in the frame of the body that needs it
    pub(super) fn grow(&mut self, chain: &Chain<'a>, beside: Frame) -> Result<Grown> {
        let Frame {
            shift: mut after,
            turn: beside,
        } = beside;
        let plan = chain.plan;
        let first_step = chain.prefix.saturating_sub(1);
        let mut steps = Vec::new();
        for (index, step) in plan.then.iter().enumerate().skip(first_step) {
            let motions = self
                .motions(step)
                .wrap_err_with(|| FailedStep::at(index, step))?;
            steps.push((index, step, motions));
        }
        for (_, _, motions) in steps.iter().rev() {
            for motion in motions.iter().rev() {
                after = match motion {
                    Motion::Driven(by) => plus(&after, &self.way(by)?)?,
                    Motion::Fixed(by) => turned(&after, turn_of(*by)?.inverse())?,
                };
            }
        }
        self.recipe
            .next_steps_are(chain.source(plan.first.origin(), 0));
        let mut grown = if chain.prefix > 0 {
            self.recipe
                .next_steps_are(chain.source(Origin::Generated, first_step));
            self.stored(chain.solid(first_step)?, after)?
        } else {
            let FirstWork::Pad {
                on, sketch, height, ..
            } = &plan.first.work
            else {
                bail!("{} needs a pad on a datum plane", plan.first.name);
            };
            let drawn = chain.drawn(&plan.first.name, sketch)?;
            let frame = Frame {
                shift: after,
                turn: beside,
            };
            let height = self.travel(height)?;
            self.standing(drawn, on, height, frame)
                .wrap_err_with(|| plan.first.name.to_string())?
        };
        self.milestone(chain, &grown, first_step)?;
        for (index, step, motions) in steps {
            self.recipe
                .next_steps_are(chain.source(step.origin.into(), index + 1));
            self.step(chain, &mut grown, index, step, &motions)
                .and_then(|()| self.milestone(chain, &grown, index + 1))
                .wrap_err_with(|| FailedStep::at(index, step))?;
        }
        Ok(grown)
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
            stage: chain.stage.unwrap_or(own),
            solid,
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

    fn flat(&self, by: &'a PlannedTransform, parts: &mut Vec<Motion<'a>>) -> Result<()> {
        match by {
            PlannedTransform::ShapeOp(_) => bail!("shape operations are unsupported"),
            PlannedTransform::Translate(by) if by.iter().all(|own| own.is_fixed()) => {
                let [x, y, z] = [
                    self.value(&by[0])?,
                    self.value(&by[1])?,
                    self.value(&by[2])?,
                ];
                parts.push(Motion::Fixed(Placement::shift(v3(x, y, z))?));
            }
            PlannedTransform::Translate(by) => parts.push(Motion::Driven(by)),
            PlannedTransform::RotateAxis { axis, angle } => {
                ensure!(
                    angle.is_fixed(),
                    "a rotation that follows {angle} is unsupported, as no reference shows one"
                );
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
    pub(super) fn way(&mut self, of: &[feruscad_files::parametric::Formula; 3]) -> Result<Way> {
        let [x, y, z] = of;
        Ok([self.shift(x)?, self.shift(y)?, self.shift(z)?])
    }

    /// The origin of a plane in the source. Its direction has to be a fixed one
    fn origin(&mut self, plane: &PlannedPlane, state: &SketchState) -> Result<Way> {
        let is_fixed = |way: &PlannedDirection| way.is_fixed();
        let (origin, is_fixed) = match plane {
            PlannedPlane::Canonical { offset, .. } => {
                let offset = match offset {
                    Some(offset) => self.shift(offset)?,
                    None => Shift::default(),
                };
                let n = state.plane.normal().vector();
                let way = [offset.times(n.x)?, offset.times(n.y)?, offset.times(n.z)?];
                (way, true)
            }
            PlannedPlane::Facing(plane) => {
                let is_fixed = is_fixed(&plane.normal) && plane.x.as_ref().is_none_or(is_fixed);
                (self.way(&plane.origin)?, is_fixed)
            }
            PlannedPlane::Axial { origin, normal } => (self.way(origin)?, is_fixed(normal)),
        };
        ensure!(
            is_fixed,
            "a plane that tilts with a parameter is unsupported, as no reference shows one"
        );
        Ok(origin)
    }

    /// Where a level support of a body lies in the file, or nothing for one that is not level there
    fn laid(&mut self, grown: &Grown, on: &Support, state: &SketchState) -> Result<Option<Laid>> {
        let frame = &grown.frame;
        let at = match on {
            Support::Plane(plane) => {
                let origin = self.origin(plane, state)?;
                frame.place(&origin)?
            }
            Support::Face(face) | Support::FaceOffset { face, .. } => {
                let normal = frame.turn.map().vector(state.plane.normal().vector());
                let Some(level) = grown.level(face, frame, state, on, self)? else {
                    bail!("support must be a level cap of an earlier feature");
                };
                let level = match on {
                    Support::FaceOffset { offset, .. } => {
                        level.plus(&self.shift(offset)?.times(normal.z)?)?
                    }
                    _ => level,
                };
                // such a sketch counts from the place of the plane that is closest to the origin
                let [x, y, _] = turned(&frame.shift, frame.turn)?;
                [x, y, level]
            }
        };
        Laid::new(state.plane, frame, at, &self.recipe)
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
        let origin = self.origin(on, drawn.state)?;
        let plane = drawn.state.plane;
        let own = Placement::new(Affine::from_columns(
            plane.x().vector(),
            plane.y().vector(),
            plane.normal().vector(),
            v3(0.0, 0.0, 0.0),
        )?)?
        .inverse();
        for turn in [beside.turn, Placement::STILL, own] {
            let frame = Frame {
                shift: beside.shift.clone(),
                turn,
            };
            let at = frame.place(&origin)?;
            if let Some(laid) = Laid::new(plane, &frame, at, &self.recipe)? {
                return self.extruded(drawn, height, &laid, frame);
            }
        }
        bail!("no turn lays the plane of the sketch down")
    }

    fn extruded(
        &mut self,
        drawn: Drawn<'_>,
        height: Shift,
        laid: &Laid,
        frame: Frame,
    ) -> Result<Grown> {
        let Drawn {
            step: name, sketch, ..
        } = drawn;
        let (span, height) = self.reach(laid, Travel::Along, height, &format!("{name}_height"))?;
        let level = match span.low.formula() {
            Some(low) => Some(self.recipe.stated(low.clone(), Kind::Length)?),
            None => None,
        };
        let drawing = self.drawing(drawn, laid, &Outline::AsPlanned)?;
        let corners = match sketch.outline() {
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let corners = names.iter().map(|name| drawing.point(name));
                corners.collect::<Result<_, _>>()?
            }
            _ => Vec::new(),
        };
        let base = self.recipe.sketch(drawing.sketch)?;
        let body = self.recipe.extrude(base, level, height)?;
        let pad = FaceName::feature(name.as_str());
        let far = span.far_from(&laid.level).clone();
        let [x, y] = self.outline_extent(drawn, laid)?;
        Ok(Grown {
            body,
            frame,
            levels: vec![
                (Some(pad.start()), laid.level.clone()),
                (Some(pad.end()), far),
            ],
            extents: Extents::of(Extent([x, y, Some(span)])),
            corners,
        })
    }

    /// How far a sketch goes along x and y of the file, where its rules state it
    fn outline_extent(&mut self, drawn: Drawn<'_>, laid: &Laid) -> Result<[Option<Span>; 2]> {
        match drawn.sketch.outline() {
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
            PlannedLoop::Profile2d(_) | PlannedLoop::RoundedRectangle { .. } => Ok([None, None]),
        }
    }

    /// The place of a point along x and y of the file, or nothing for one that only follows from
    /// others that sizes drive
    fn stated_place(
        &mut self,
        drawn: Drawn<'_>,
        laid: &Laid,
        name: &Key,
    ) -> Result<Option<[Shift; 2]>> {
        let rules = drawn.sketch.rules();
        let stated = rules.iter().find_map(|rule| match rule {
            PlannedRule::At { point, x, y } | PlannedRule::Coordinates { point, x, y } => {
                (point == name).then_some([x, y])
            }
            _ => None,
        });
        if let Some([x, y]) = stated {
            return self.in_file(laid, [x, y]).map(Some);
        }
        if !rules.iter().all(is_fixed_rule) {
            return Ok(None);
        }
        let mut places = drawn.state.places.iter();
        let Some((_, at)) = places.find(|(own, _)| own == name) else {
            return Ok(None);
        };
        laid.placed([Shift::fixed(at.x)?, Shift::fixed(at.y)?])
            .map(Some)
    }

    /// The levels that an extrusion reaches, and the size for how far it goes
    fn reach(
        &mut self,
        laid: &Laid,
        travel: Travel,
        far: Shift,
        name: &str,
    ) -> Result<(Span, super::SizeId)> {
        let is_back = far.mm(&self.recipe)? < 0.0;
        let far = if is_back { far.times(-1.0)? } else { far };
        let far = far.formula().ok_or_eyre("an extrusion goes nowhere")?;
        let size = self.generated(far.clone(), name)?;
        let tall = Shift::of(Expr::Size(size))?;
        let is_up = (travel == Travel::Along) == (laid.axes.is_up != is_back);
        let level = laid.level.clone();
        let span = if is_up {
            Span::upward(level, tall)?
        } else {
            Span::downward(level, tall)?
        };
        Ok((span, size))
    }

    /// A block of fixed sizes in place of some first steps. No size of the source drives it
    fn stored(&mut self, base: &Solid, shift: Way) -> Result<Grown> {
        let (body, height, corners) = self.block(base, &shift)?;
        let tall = Shift::of(Expr::Size(height))?;
        let span = Span::upward(shift[2].clone(), tall)?;
        let size = base.bounds().size();
        let [x, y] = [(&shift[0], size.x), (&shift[1], size.y)]
            .map(|(low, size)| Span::upward(low.clone(), Shift::fixed(size)?));
        Ok(Grown {
            body,
            frame: Frame {
                shift,
                turn: Placement::STILL,
            },
            levels: vec![(None, span.low.clone()), (None, span.high.clone())],
            extents: Extents::of(Extent([Some(x?), Some(y?), Some(span)])),
            corners,
        })
    }

    fn step(
        &mut self,
        chain: &Chain<'a>,
        grown: &mut Grown,
        index: usize,
        step: &'a PlannedFeature,
        motions: &[Motion<'_>],
    ) -> Result<()> {
        match &step.work {
            Work::Move(_) => {
                for motion in motions {
                    self.go(grown, &step.name, motion)?;
                }
            }
            Work::Pattern(_) => bail!("pattern history is unsupported"),
            Work::Pad { on, sketch, height } => {
                let drawn = chain.drawn(&step.name, sketch)?;
                let height = self.travel(height)?;
                let frame = grown.frame.clone();
                let tool = match on {
                    Support::Plane(plane) => self.standing(drawn, plane, height, frame)?,
                    Support::Face(_) | Support::FaceOffset { .. } => {
                        let laid = self.laid(grown, on, drawn.state)?;
                        let laid = laid.ok_or_eyre("the pad stands on a face that is not level")?;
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
                        let built = chain.built.tool(&step.name);
                        let own = Chain {
                            plan,
                            built: built.ok_or_eyre("the tool was not rebuilt")?,
                            prefix: 0,
                            stage: Some(chain.stage.unwrap_or(index + 1)),
                        };
                        let outer = chain.source(step.origin.into(), index + 1);
                        let tool = self.grow(&own, frame)?;
                        self.recipe.next_steps_are(outer);
                        tool
                    }
                    Operand::Shape(_) | Operand::Mechanical(_) => {
                        bail!("{}", op.extrusion_limit())
                    }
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

    fn go(&mut self, grown: &mut Grown, name: &Key, motion: &Motion<'_>) -> Result<()> {
        match motion {
            Motion::Driven(by) => {
                // the places before the motion have had it from the start
                let by = self.way(by)?;
                let back = [by[0].times(-1.0)?, by[1].times(-1.0)?, by[2].times(-1.0)?];
                grown.frame.shift = plus(&grown.frame.shift, &back)?;
                self.assumptions.push(
                    super::super::evidence(
                        name.as_str(),
                        "motion",
                        crate::Origin::Inferred,
                        Outcome::Translated,
                        "translation_in_sketch_positions",
                    )
                    .detail(
                        "The translation follows parameters, so the sketches before it are drawn at its end",
                    ),
                );
            }
            Motion::Fixed(by) => {
                self.put_up(grown)?;
                self.recipe.motion(grown.body, *by)?;
                grown.frame.shift = turned(&grown.frame.shift, turn_of(*by)?)?;
                grown.moved(*by)?;
            }
        }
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
        let state = drawn.state;
        ensure!(
            drawn.sketch.holes().is_empty(),
            "a pocket with an island is not written"
        );
        if self.laid(grown, on, state)?.is_none() && matches!(on, Support::Plane(_)) {
            self.put_up(grown)?;
        }
        let Some(laid) = self.laid(grown, on, state)? else {
            return self.slanted(grown, drawn, on, depth);
        };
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
        let (span, depth) = self.reach(shaft.laid, travel, far, &name)?;
        let end = span.far_from(&shaft.laid.level).clone();
        self.cut(grown, shaft, &Outline::AsPlanned, &span.low, depth, None)?;
        let floor = FaceName::feature(shaft.drawn.step.as_str()).end();
        grown.levels.push((Some(floor), end));
        Ok(())
    }

    fn cut(
        &mut self,
        grown: &Grown,
        shaft: &Shaft<'_>,
        outline: &Outline,
        low: &Shift,
        depth: super::SizeId,
        lean: Option<Expr>,
    ) -> Result<()> {
        let drawing = self.drawing(shaft.drawn, shaft.laid, outline)?;
        let drawn = self.recipe.sketch(drawing.sketch)?;
        let start = low.formula().cloned();
        let start = start.map(|low| self.recipe.stated(low, Kind::Length));
        let lean = lean.map(|lean| self.recipe.stated(lean, Kind::Angle));
        let (start, lean) = (start.transpose()?, lean.transpose()?);
        self.recipe.pocket(grown.body, drawn, start, depth, lean)
    }

    /// Goes through everything on both sides of the plane, as a drill does
    fn through(&mut self, grown: &Grown, shaft: &Shaft<'_>) -> Result<()> {
        let stack = grown.stack()?;
        if stack.stays_above_ground() {
            return self.bored(grown, shaft);
        }
        let around = stack.around()?;
        self.spanned(grown, shaft, &around)
    }

    /// Goes from the plane against its normal through everything, and leaves what is behind the plane
    fn onward(&mut self, grown: &Grown, shaft: &Shaft<'_>) -> Result<()> {
        let stack = grown.stack()?;
        let Laid { axes, level, .. } = shaft.laid;
        let is_round = matches!(shaft.drawn.sketch.outline(), PlannedLoop::Circle { .. });
        let is_on_end = stack.only().is_some_and(|own| {
            let end = if axes.is_up { &own.high } else { &own.low };
            end == level
        });
        if is_round && is_on_end && stack.stays_above_ground() {
            return self.bored(grown, shaft);
        }
        let ahead = if axes.is_up {
            stack.below(level)?
        } else {
            stack.above(level)?
        };
        self.spanned(grown, shaft, &ahead)
    }

    /// A native hole, which goes up from the ground through everything
    fn bored(&mut self, grown: &Grown, shaft: &Shaft<'_>) -> Result<()> {
        let PlannedLoop::Circle { center, radius } = shaft.drawn.sketch.outline() else {
            bail!("only a round pocket can be a hole");
        };
        let diameter = self.diameter(shaft.drawn.step, radius)?;
        let drawing = self.drawing(shaft.drawn, shaft.laid, &Outline::Center)?;
        let point = drawing.point(center)?;
        let drawn = self.recipe.sketch(drawing.sketch)?;
        self.recipe.hole(grown.body, drawn, point, diameter)
    }

    /// Takes the region of a sketch away between two levels
    fn spanned(&mut self, grown: &Grown, shaft: &Shaft<'_>, span: &Span) -> Result<()> {
        let tall = span.tall.formula().ok_or_eyre("the cut has no depth")?;
        let depth = self.generated(tall.clone(), &format!("{}_depth", shaft.drawn.step))?;
        self.cut(grown, shaft, &Outline::AsPlanned, &span.low, depth, None)
    }

    fn diameter(
        &mut self,
        step: &Key,
        radius: &feruscad_files::parametric::Formula,
    ) -> Result<super::SizeId> {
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
        let PlannedLoop::Circle { radius: shank, .. } = shaft.drawn.sketch.outline() else {
            bail!("only a round hole has a head");
        };
        let detail = match head {
            PlannedDrillHead::Plain => return Ok(()),
            PlannedDrillHead::Counterbore { radius, depth } => {
                let radius = self.expr(radius)?;
                let depth = self.shift(depth)?;
                let name = format!("{step}_head_depth");
                let (span, depth) = self.reach(shaft.laid, Travel::Against, depth, &name)?;
                self.cut(
                    grown,
                    shaft,
                    &Outline::Round(radius),
                    &span.low,
                    depth,
                    None,
                )?;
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
                let (span, depth) = self.reach(shaft.laid, Travel::Against, deep, &name)?;
                let (wide, lean) = if shaft.laid.axes.is_up {
                    (inner, lean)
                } else {
                    (radius, lean.negated())
                };
                let outline = Outline::Round(wide);
                self.cut(grown, shaft, &outline, &span.low, depth, Some(lean))?;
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

/// The region that a drill or pocket takes away, and where it starts
struct Shaft<'a> {
    drawn: Drawn<'a>,
    laid: &'a Laid,
    /// The levels of the material now, in mm
    room: [f64; 2],
}

impl Grown {
    pub(super) fn body(&self) -> BodyId {
        self.body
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
        for (name, level) in &self.levels {
            if let Some(level) = moved_level(level, by)? {
                levels.push((name.clone(), level));
            }
        }
        self.levels = levels;
        self.extents = self.extents.moved(by)?;
        self.corners.clear();
        Ok(())
    }

    /// The level of a face, by its name or else by its place now
    fn level(
        &self,
        face: &FaceName,
        frame: &Frame,
        state: &SketchState,
        on: &Support,
        work: &mut Translation<'_>,
    ) -> Result<Option<Shift>> {
        if let Some((_, level)) = self
            .levels
            .iter()
            .find(|(name, _)| name.as_ref() == Some(face))
        {
            return Ok(Some(level.clone()));
        }
        let mut now = frame.map(&work.recipe)?.point(state.plane.origin()).z;
        if let Support::FaceOffset { offset, .. } = on {
            now -= work.value(offset)? * frame.turn.map().vector(state.plane.normal().vector()).z;
        }
        let mut found: Vec<Shift> = Vec::new();
        for (_, level) in &self.levels {
            if (level.mm(&work.recipe)? - now).abs() < SPECK && !found.contains(level) {
                found.push(level.clone());
            }
        }
        Ok(match found.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        })
    }
}

/// Whether no size drives a rule of a sketch
fn is_fixed_rule(rule: &PlannedRule) -> bool {
    match rule {
        PlannedRule::At { x, y, .. } | PlannedRule::Coordinates { x, y, .. } => {
            x.is_fixed() && y.is_fixed()
        }
        PlannedRule::Distance { length, .. } => length.is_fixed(),
        PlannedRule::Angle { angle, .. } => angle.is_fixed(),
        PlannedRule::Horizontal { .. }
        | PlannedRule::Vertical { .. }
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
