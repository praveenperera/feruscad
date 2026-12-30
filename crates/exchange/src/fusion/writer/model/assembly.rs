//! Where the parts of an assembly go, as formulas of the sizes that all of them share

use eyre::{OptionExt, Result, WrapErr, bail, ensure};
use feruscad_files::parametric::{
    Depth, FirstWork, Formula, Key, Operand, ParametricModel, PlannedBody, PlannedDirection,
    PlannedFeature, PlannedLoop, PlannedPart, PlannedPlane, PlannedShape, PlannedSketch,
    PlannedTransform, RebuiltBody, Support, Work,
};
use feruscad_kernel::{
    Affine, Axis, Direction, FaceName, FacePart, MateGeometry, Placement, Plane, V3, trig, v3,
};

use super::super::formula::{Formula as Expr, Kind, Sign};
use super::super::recipe::{Recipe, Stated};
use super::Translation;
use super::grow::{Drawn, Motion};
use super::outline::{loops, plain};
use super::place::{Laid, is_same_turn, turn_of};

pub(in super::super) use super::place::{
    Driven, Frame, LEANS, Shift, Spin, Way, along, plus, turned,
};

/// The place of one part as a joint between two frames, or a fixed one
#[derive(Clone, Debug)]
pub(in super::super) enum Place {
    /// No size moves it
    Fixed(Placement),
    /// Sizes move it
    Driven(Box<Joint>),
}

/// A frame of the assembly that a frame of the part follows at three lengths and an angle
#[derive(Clone, Debug)]
pub(in super::super) struct Joint {
    /// The frame of the assembly, which no size changes
    pub base: Placement,
    /// The frame of the part, which has the axis of the turn as its z
    pub seat: Placement,
    /// How far the part turns around z of the base
    pub angle: Stated,
    /// How far the part goes along the axes of the base
    pub shift: [Stated; 3],
}

/// Where a part is whose frame `seat` follows the frame `base` at an angle in degrees and three
/// lengths in mm
pub(in super::super) fn joined(
    [seat, base]: [Placement; 2],
    degrees: f64,
    [x, y, z]: [f64; 3],
) -> Result<Placement> {
    let own = Affine::turn_z(degrees).then(Affine::shift(v3(x, y, z)));
    Ok(seat.inverse().then(Placement::new(own)?).then(base))
}

impl Joint {
    /// Where the part is for an angle in degrees and three lengths in mm
    pub fn at(&self, degrees: f64, shift: [f64; 3]) -> Result<Placement> {
        joined([self.seat, self.base], degrees, shift)
    }

    /// Where the part is now
    pub fn now(&self) -> Result<Placement> {
        self.at(self.angle.value(), self.shift.each_ref().map(Stated::value))
    }
}

impl Place {
    /// Where the part is now
    pub fn now(&self) -> Result<Placement> {
        match self {
            Self::Fixed(place) => Ok(*place),
            Self::Driven(joint) => joint.now(),
        }
    }
}

/// A parameter that has no equation in the file, with the reason
pub(in super::super) type Omitted = (Key, String);

/// The parameters of a model as sizes of their own, and the places of its parts
pub(in super::super) struct Shared {
    /// The sizes, each once
    pub recipe: Recipe,
    /// Parameters that nothing in the file can use
    pub omitted: Vec<Omitted>,
}

/// All parameters of a model that the file can compute
pub(in super::super) fn parameters(model: &ParametricModel) -> Result<Shared> {
    let mut work = Translation::new(model)?;
    let mut omitted = Vec::new();
    for (name, _) in model.parameters().formulas() {
        let own = feruscad_files::parametric::Formula::of(name);
        if let Err(error) = work.expr(&own) {
            omitted.push((name.clone(), format!("{error:#}")));
        }
    }
    Ok(Shared {
        recipe: work.recipe,
        omitted,
    })
}

/// The size of an angle and of three lengths of a joint. It adds the sizes that they need to the
/// recipe
pub(in super::super) fn stated(
    model: &ParametricModel,
    recipe: &mut Recipe,
    name: &Key,
    (angle, shift): (Expr, Way),
) -> Result<(Stated, [Stated; 3])> {
    within(model, recipe, |work| work.joint_sizes(name, angle, shift))
}

/// A length of the source as a formula
pub(in super::super) fn length(
    model: &ParametricModel,
    recipe: &mut Recipe,
    own: &Formula,
) -> Result<Shift> {
    within(model, recipe, |work| work.shift(own))
}

/// An angle of the source as a formula
pub(in super::super) fn angle(
    model: &ParametricModel,
    recipe: &mut Recipe,
    own: &Formula,
) -> Result<Expr> {
    within(model, recipe, |work| work.expr(own))
}

/// Works on a recipe that already has sizes. It stays as it was after a failure
fn within<'a, T>(
    model: &'a ParametricModel,
    recipe: &mut Recipe,
    by: impl FnOnce(&mut Translation<'a>) -> Result<T>,
) -> Result<T> {
    let mut work = Translation::new(model)?;
    work.recipe = recipe.clone();
    let made = by(&mut work)?;
    *recipe = work.recipe;
    Ok(made)
}

/// The place of a part under a frame of its occurrence. It adds the sizes that it needs to the
/// recipe
pub(in super::super) fn place(
    model: &ParametricModel,
    recipe: &mut Recipe,
    part: &PlannedPart,
    occurrence: (&Key, Placement),
) -> Result<Place> {
    within(model, recipe, |work| {
        work.placed(part.place.as_ref(), occurrence)
    })
}

impl<'a> Translation<'a> {
    fn placed(
        &mut self,
        by: Option<&'a PlannedTransform>,
        (name, beyond): (&Key, Placement),
    ) -> Result<Place> {
        let mut motions = Vec::new();
        if let Some(by) = by {
            self.flat(by, &mut motions)?;
        }
        let (mut driven, mut fixed) = (Driven::default(), beyond);
        for motion in motions.iter().rev() {
            driven = self
                .before(&driven, motion)
                .wrap_err_with(|| format!("the place of {name}"))?;
            if let Motion::Fixed(by) = motion {
                fixed = by.then(fixed);
            }
        }
        let shift = Frame {
            driven: driven.clone(),
            turn: Placement::STILL,
        }
        .place(&Way::default())?;
        if !driven.is_spinning() && shift.iter().all(Shift::is_fixed) {
            let [x, y, z] = shift.each_ref().map(|own| own.mm(&self.recipe));
            let driven = Placement::shift(v3(x?, y?, z?))?;
            return Ok(Place::Fixed(driven.then(fixed)));
        }

        // the fixed turn comes first and the fixed shift last, so that the origin of the part goes
        // to a place and an angle that the file can state
        let turn = turn_of(fixed)?;
        let [_, _, _, far] = fixed.map().columns();
        let far = [far.x, far.y, far.z].map(Shift::fixed);
        let [x, y, z] = far;
        let shift = plus(&turned(&shift, turn)?, &[x?, y?, z?])?;
        let spin = driven.spin().map(|spin| {
            let axis = turn.map().vector(spin.axis().vector());
            let angle = spin.around(spin.axis().vector());
            let angle = angle.ok_or_eyre("a turn has no axis")?;
            Ok::<_, eyre::Report>(Spin::new(Direction::new(axis)?, angle))
        });
        let (base, angle) = match spin.transpose()? {
            None => (Placement::STILL, None),
            Some(spin) => {
                let (base, angle) = upright(&spin)?;
                (base, Some(angle))
            }
        };
        let (seat, ahead) = match level_turn(turn) {
            Some(degrees) if is_same_turn(base, Placement::STILL) => (Placement::STILL, degrees),
            _ => (base.then(turn.inverse()), 0.0),
        };
        let angle = turned_ahead(angle, ahead)?;
        let shift = turned(&shift, base.inverse())?;
        let (angle, shift) = self.joint_sizes(name, angle, shift)?;
        Ok(Place::Driven(Box::new(Joint {
            base,
            seat,
            angle,
            shift,
        })))
    }

    fn joint_sizes(
        &mut self,
        name: &Key,
        angle: Expr,
        [x, y, z]: Way,
    ) -> Result<(Stated, [Stated; 3])> {
        let mut length = |own: Shift, axis: &str| {
            let own = own.formula().cloned();
            let own = own.map_or_else(|| Expr::amount(0.0, Kind::Length), Ok)?;
            self.stated(own, Kind::Length, &format!("{name}_{axis}"))
        };
        let shift = [length(x, "x")?, length(y, "y")?, length(z, "z")?];
        let angle = self.stated(angle, Kind::Angle, &format!("{name}_angle"))?;
        Ok((angle, shift))
    }
}

/// The angle in degrees of a turn around z, or nothing for a turn around another axis
fn level_turn(turn: Placement) -> Option<f64> {
    let [x, _, z, _] = turn.map().columns();
    if (z - Direction::Z.vector()).len() > LEANS {
        return None;
    }
    // whole angles come back as they were
    const STEPS: f64 = 1e9;
    let degrees = trig::atan2(x.y, x.x).to_degrees();
    Some((degrees * STEPS).round() / STEPS)
}

/// An angle after a fixed one
fn turned_ahead(angle: Option<Expr>, degrees: f64) -> Result<Expr> {
    let fixed = Expr::amount(degrees.abs(), Kind::Angle)?;
    let sign = if degrees < 0.0 {
        Sign::Minus
    } else {
        Sign::Plus
    };
    Ok(match angle {
        None if degrees < 0.0 => fixed.negated(),
        None => fixed,
        Some(own) if degrees == 0.0 => own,
        Some(own) => own.both(sign, fixed),
    })
}

/// A frame with the axis of a turn as its z, and the angle around that. A turn around an axis of
/// the assembly gets these axes in another order, so that the frame has no rounding
fn upright(spin: &Spin) -> Result<(Placement, Expr)> {
    let [x, y, z] = [Direction::X, Direction::Y, Direction::Z].map(|own| own.vector());
    for (own, columns) in [(z, [x, y, z]), (x, [y, z, x]), (y, [z, x, y])] {
        if let Some(angle) = spin.around(own) {
            return Ok((frame(columns)?, angle));
        }
    }
    let up = spin.axis().vector();
    let beside = if up.x.abs() < 0.9 { x } else { y };
    let across = Direction::new(up.cross(beside))?.vector();
    let angle = spin.around(up).ok_or_eyre("a turn has no axis")?;
    Ok((frame([across, up.cross(across), up])?, angle))
}

fn frame([x, y, z]: [V3; 3]) -> Result<Placement> {
    let origin = v3(0.0, 0.0, 0.0);
    Ok(Placement::new(Affine::from_columns(x, y, z, origin)?)?)
}

/// How far in mm the formulas of a face may be from the face of the solid
const SPECK: f64 = 1e-6;

/// A face that a mate names, in the space of its part. No size turns it
#[derive(Clone, Debug)]
pub(in super::super) enum Datum {
    /// A flat face
    Plane {
        /// Out of the material
        normal: Direction,
        /// Some place on it
        at: Way,
    },
    /// The axis of a round face
    Axis {
        /// The way in which the mates of the source count it
        direction: Direction,
        /// Some place on it
        at: Way,
    },
}

impl Datum {
    /// A face at a place that no size changes
    pub fn fixed(face: MateGeometry) -> Result<Self> {
        let at = |own: V3| {
            let [x, y, z] = [own.x, own.y, own.z].map(Shift::fixed);
            Ok::<_, eyre::Report>([x?, y?, z?])
        };
        Ok(match face {
            MateGeometry::Flat(plane) => Self::Plane {
                normal: plane.normal(),
                at: at(plane.origin())?,
            },
            MateGeometry::Line(axis) => Self::Axis {
                direction: axis.direction,
                at: at(axis.through)?,
            },
            MateGeometry::Point(_) => bail!("a corner is no face"),
        })
    }

    /// The normal of a plane or the direction of an axis
    pub fn direction(&self) -> Direction {
        match self {
            Self::Plane { normal, .. } => *normal,
            Self::Axis { direction, .. } => *direction,
        }
    }

    /// Some place on it
    pub fn at(&self) -> &Way {
        match self {
            Self::Plane { at, .. } | Self::Axis { at, .. } => at,
        }
    }

    /// Whether no size moves it. A plane can still slide in itself
    pub fn is_fixed(&self) -> Result<bool> {
        let along = self.direction().vector();
        Ok(match self {
            Self::Plane { at, .. } => part_along(at, along)?.is_fixed(),
            Self::Axis { at, .. } => {
                let across = [Direction::X, Direction::Y, Direction::Z].map(|own| {
                    let own = own.vector();
                    part_along(at, own - along * along.dot(own))
                });
                let [x, y, z] = across;
                [x?, y?, z?].iter().all(Shift::is_fixed)
            }
        })
    }

    /// The same face after a fixed motion
    pub fn moved(&self, by: Placement) -> Result<Self> {
        let [_, _, _, far] = by.map().columns();
        let [x, y, z] = [far.x, far.y, far.z].map(Shift::fixed);
        let at = plus(&turned(self.at(), by)?, &[x?, y?, z?])?;
        Ok(self.with(by.direction(self.direction()), at))
    }

    fn with(&self, along: Direction, at: Way) -> Self {
        match self {
            Self::Plane { .. } => Self::Plane { normal: along, at },
            Self::Axis { .. } => Self::Axis {
                direction: along,
                at,
            },
        }
    }

    /// The same face as the solid has it, or nothing if the solid has it elsewhere now
    fn facing(&self, face: MateGeometry, recipe: &Recipe) -> Result<Option<Self>> {
        let now = now(self.at(), recipe)?;
        let own = self.direction().vector();
        let (along, far) = match (self, face) {
            (Self::Plane { .. }, MateGeometry::Flat(plane)) => {
                let normal = plane.normal();
                (normal, normal.vector().dot(now - plane.origin()).abs())
            }
            (Self::Axis { .. }, MateGeometry::Line(axis)) => {
                let across = axis.direction.vector().cross(now - axis.through);
                (axis.direction, across.len())
            }
            _ => return Ok(None),
        };
        let leans = own.cross(along.vector()).len();
        Ok((leans <= SPECK && far <= SPECK).then(|| self.with(along, self.at().clone())))
    }

    /// Whether both are the same face for all sizes
    fn is_always(&self, other: &Self) -> Result<bool> {
        let [x, y, z] = [0, 1, 2].map(|i| self.at()[i].minus(&other.at()[i]));
        let apart = self.with(self.direction(), [x?, y?, z?]);
        let along = self.direction().vector();
        let parts = match self {
            Self::Plane { .. } => vec![along],
            Self::Axis { .. } => [Direction::X, Direction::Y, Direction::Z]
                .map(|own| own.vector() - along * along.dot(own.vector()))
                .to_vec(),
        };
        for part in parts {
            if !part_along(apart.at(), part)?.is_always(&Shift::default())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// How far a way goes along a vector, times the length of the vector
pub(in super::super) fn part_along(way: &Way, vector: V3) -> Result<Shift> {
    let [x, y, z] = way;
    x.times(vector.x)?
        .plus(&y.times(vector.y)?)?
        .plus(&z.times(vector.z)?)
}

/// Where a way ends with the sizes of now, in mm
pub(in super::super) fn now(way: &Way, recipe: &Recipe) -> Result<V3> {
    let [x, y, z] = way.each_ref().map(|own| own.mm(recipe));
    Ok(v3(x?, y?, z?))
}

/// The face of a part that a mate names, as its steps make it
pub(in super::super) fn datum(
    model: &ParametricModel,
    recipe: &mut Recipe,
    (plan, built): (&PlannedBody, &RebuiltBody),
    face: &FaceName,
) -> Result<Datum> {
    let last = plan.then.len();
    within(model, recipe, |work| {
        work.mated_face(&Steps { plan, built }, last, face)
    })
}

/// The face of a solid that a mate names, as it is now
pub(in super::super) fn face_now(built: &RebuiltBody, face: &FaceName) -> Result<MateGeometry> {
    let faces = built.solid.choose_named(face)?;
    Ok(built.solid.mate_faces(&faces)?)
}

/// The steps of a body or of a tool
struct Steps<'s> {
    plan: &'s PlannedBody,
    built: &'s RebuiltBody,
}

/// A sketch that a step sweeps along the normal of its plane
struct Prism<'s> {
    plane: Plane,
    origin: Way,
    drawn: Drawn<'s>,
    /// How far it goes along the normal, if a face is there
    far: Option<Shift>,
}

impl<'s> Steps<'s> {
    fn drawn(&self, step: &'s Key, sketch: &'s PlannedSketch) -> Result<Drawn<'s>> {
        let mut sketches = self.built.sketches.iter();
        let state = sketches.find(|own| own.feature == *step);
        Ok(Drawn {
            step,
            state: state.ok_or_eyre("its sketch was not solved")?,
            sketch,
        })
    }

    /// How many steps are done when a step has made its faces
    fn maker(&self, name: &str) -> Option<usize> {
        if self.plan.first.name.as_str() == name {
            return Some(0);
        }
        let mut then = self.plan.then.iter();
        then.position(|own| own.name.as_str() == name)
            .map(|at| at + 1)
    }
}

impl Translation<'_> {
    /// A face after some steps as formulas. The solid tells which of the faces that a step makes it
    /// is, and which way it looks
    fn mated_face(&mut self, of: &Steps<'_>, stage: usize, face: &FaceName) -> Result<Datum> {
        let solid = of.built.stage_solid(stage);
        let solid = solid.ok_or_eyre("missing intermediate body")?;
        let seen = solid.mate_faces(&solid.choose_named(face)?)?;
        let (made, all) = match of.maker(face.feature_name()) {
            Some(made) if made <= stage => (made, self.faces_of(of, made, face)?),
            _ => self.tool_faces(of, stage, face)?,
        };
        let mut found: Option<Datum> = None;
        let mut refused = None;
        for own in all {
            let own = own.and_then(|own| self.after(of, (made, stage), own));
            let own = match own {
                Ok(own) => own,
                Err(why) => {
                    refused.get_or_insert(why);
                    continue;
                }
            };
            let Some(own) = own.facing(seen, &self.recipe)? else {
                continue;
            };
            if let Some(old) = &found {
                ensure!(
                    old.is_always(&own)?,
                    "{face} can be one of two faces that sizes move apart"
                );
                continue;
            }
            found = Some(own);
        }
        match (found, refused) {
            (Some(own), _) => Ok(own),
            (None, Some(why)) => Err(why.wrap_err(format!("{face} does not follow its sizes"))),
            (None, None) => bail!("no step states where {face} is"),
        }
    }

    /// Looks for a face in the tools that the steps use up
    fn tool_faces(
        &mut self,
        of: &Steps<'_>,
        stage: usize,
        face: &FaceName,
    ) -> Result<(usize, Vec<Result<Datum>>)> {
        for (index, step) in of.plan.then.iter().enumerate().take(stage) {
            let Work::Boolean {
                tool: Operand::Construction(plan),
                ..
            } = &step.work
            else {
                continue;
            };
            let built = of.built.tool(&step.name);
            let own = Steps {
                plan,
                built: built.ok_or_eyre("the tool was not rebuilt")?,
            };
            if own.maker(face.feature_name()).is_some() {
                let found = self.mated_face(&own, plan.then.len(), face);
                return Ok((index + 1, vec![found]));
            }
        }
        bail!("no step makes {face}")
    }

    /// The face after the motions of later steps
    fn after(
        &mut self,
        of: &Steps<'_>,
        (made, stage): (usize, usize),
        mut own: Datum,
    ) -> Result<Datum> {
        for step in &of.plan.then[made..stage] {
            let Work::Move(by) = &step.work else {
                continue;
            };
            own = self
                .carried(own, by)
                .wrap_err_with(|| step.name.to_string())?;
        }
        Ok(own)
    }

    fn carried(&mut self, own: Datum, by: &PlannedTransform) -> Result<Datum> {
        match by {
            PlannedTransform::Compose(all) => {
                all.iter().try_fold(own, |own, by| self.carried(own, by))
            }
            PlannedTransform::Translate(by) => {
                let at = plus(own.at(), &self.way(by)?)?;
                Ok(own.with(own.direction(), at))
            }
            PlannedTransform::RotateAxis { axis, angle } => {
                let around = axis.direction();
                if angle.is_fixed() {
                    let around = Axis {
                        direction: around,
                        ..Default::default()
                    };
                    let turn = Affine::turn(self.value(angle)?, around);
                    return own.moved(Placement::new(turn)?);
                }
                let leans = around.vector().cross(own.direction().vector()).len();
                ensure!(leans < LEANS, "a parameter turns it");
                let spin = Spin::new(around, self.expr(angle)?);
                let turned = Frame {
                    driven: Driven::default().after_spin(spin)?,
                    turn: Placement::STILL,
                };
                let at = turned.place(own.at())?;
                Ok(own.with(own.direction(), at))
            }
            PlannedTransform::ShapeOp(_) => bail!("a shape operation changes it"),
        }
    }

    /// The faces that a step makes, right after it. Those that cannot be stated say why
    fn faces_of(
        &mut self,
        of: &Steps<'_>,
        made: usize,
        face: &FaceName,
    ) -> Result<Vec<Result<Datum>>> {
        let part = face.selection();
        let (name, prism) = if made == 0 {
            let first = &of.plan.first;
            let prism = match &first.work {
                FirstWork::Pad {
                    on, sketch, height, ..
                } => self.standing_prism(of.drawn(&first.name, sketch)?, on, height)?,
                FirstWork::Shape(own) => return self.shape_faces(own),
                FirstWork::Mechanical(_) => bail!("the faces of a machine part have no formulas"),
                FirstWork::Imported(_) => bail!("an imported body has no history"),
            };
            (&first.name, prism)
        } else {
            let step: &PlannedFeature = &of.plan.then[made - 1];
            let prism = match &step.work {
                Work::Pad { on, sketch, height } => {
                    let drawn = of.drawn(&step.name, sketch)?;
                    let origin = self.support(of, made - 1, on, drawn.state.plane)?;
                    Prism {
                        plane: drawn.state.plane,
                        origin,
                        drawn,
                        far: Some(self.travel(height)?),
                    }
                }
                Work::Pocket { on, sketch, depth } => {
                    let drawn = of.drawn(&step.name, sketch)?;
                    let origin = self.support(of, made - 1, on, drawn.state.plane)?;
                    let far = match depth {
                        Depth::Blind(far) => Some(self.travel(far)?.times(-1.0)?),
                        Depth::AlongNormal(far) => Some(self.travel(far)?),
                        Depth::Drill {
                            depth: Some(far), ..
                        } => Some(self.shift(far)?.times(-1.0)?),
                        Depth::Drill { depth: None, .. } | Depth::Through => None,
                    };
                    Prism {
                        plane: drawn.state.plane,
                        origin,
                        drawn,
                        far,
                    }
                }
                Work::Boolean {
                    tool: Operand::Prism { on, sketch, height },
                    ..
                } => self.standing_prism(of.drawn(&step.name, sketch)?, on, height)?,
                Work::Boolean {
                    tool: Operand::Shape(own),
                    ..
                } => return self.shape_faces(own),
                Work::Boolean { .. } => bail!("the faces of this tool have no formulas"),
                Work::Pattern(_) => bail!("the faces of a pattern have no formulas"),
                Work::Round { .. } | Work::Chamfer { .. } => {
                    bail!("the faces of finished edges have no formulas")
                }
                Work::Move(_) => bail!("a motion makes no face"),
            };
            (&step.name, prism)
        };
        self.prism_faces(&prism, part)
            .wrap_err_with(|| name.to_string())
    }

    fn standing_prism<'s>(
        &mut self,
        drawn: Drawn<'s>,
        on: &PlannedPlane,
        height: &Formula,
    ) -> Result<Prism<'s>> {
        let plane = drawn.state.plane;
        Ok(Prism {
            plane,
            origin: self.origin(on, plane.normal())?,
            drawn,
            far: Some(self.travel(height)?),
        })
    }

    /// The origin of a sketch on a support after some steps
    fn support(&mut self, of: &Steps<'_>, stage: usize, on: &Support, plane: Plane) -> Result<Way> {
        let (face, offset) = match on {
            Support::Plane(own) => return self.origin(own, plane.normal()),
            Support::Face(face) => (face, None),
            Support::FaceOffset { face, offset } => (face, Some(offset)),
        };
        let under = self.mated_face(of, stage, face)?;
        // such a sketch counts from the place of the plane that is closest to the origin
        let normal = under.direction();
        let mut level = part_along(under.at(), normal.vector())?;
        if let Some(offset) = offset {
            level = level.plus(&self.shift(offset)?)?;
        }
        along(&level, normal)
    }

    /// The flat ends of a cone, and its axis
    fn shape_faces(&mut self, own: &PlannedShape) -> Result<Vec<Result<Datum>>> {
        let PlannedShape::Cone { on, height, .. } = own else {
            bail!("the faces of this shape have no formulas");
        };
        let normal = self.looks(on)?;
        let origin = self.origin(on, normal)?;
        let high = along(&self.travel(height)?, normal)?;
        Ok(vec![
            Ok(Datum::Plane {
                normal,
                at: origin.clone(),
            }),
            Ok(Datum::Plane {
                normal,
                at: plus(&origin, &high)?,
            }),
            Ok(Datum::Axis {
                direction: normal,
                at: origin,
            }),
        ])
    }

    /// The direction of a plane with the sizes of now
    fn looks(&self, plane: &PlannedPlane) -> Result<Direction> {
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

    /// The faces of a prism that a name can stand for
    fn prism_faces(&mut self, of: &Prism<'_>, part: FacePart) -> Result<Vec<Result<Datum>>> {
        let normal = of.plane.normal();
        let mut found = Vec::new();
        if matches!(part, FacePart::Start | FacePart::All) {
            found.push(Ok(Datum::Plane {
                normal,
                at: of.origin.clone(),
            }));
        }
        if matches!(part, FacePart::End | FacePart::All)
            && let Some(far) = &of.far
        {
            found.push(Ok(Datum::Plane {
                normal,
                at: plus(&of.origin, &along(far, normal)?)?,
            }));
        }
        let wanted = match part {
            FacePart::Start | FacePart::End => return Ok(found),
            FacePart::Side { n, of } => Some((n, of)),
            FacePart::All => None,
        };
        let mut sides = Vec::new();
        let mut are_counted = true;
        for own in loops(of.drawn.sketch) {
            are_counted &= matches!(own, PlannedLoop::Polygon(_) | PlannedLoop::Circle { .. });
            sides.extend(self.walls(of, own)?);
        }
        if let Some((n, count)) = wanted
            && are_counted
            && count == sides.len()
        {
            found.extend(sides.into_iter().nth(n));
        } else {
            found.extend(sides);
        }
        Ok(found)
    }

    /// The walls over a loop of a sketch, in its order
    fn walls(&mut self, of: &Prism<'_>, own: &PlannedLoop) -> Result<Vec<Result<Datum>>> {
        Ok(match plain(own) {
            PlannedLoop::Circle { center, .. } => {
                let at = self.drawn_place(of, center);
                vec![at.and_then(|at| {
                    Ok(Datum::Axis {
                        direction: of.plane.normal(),
                        at: of.placed(&at)?,
                    })
                })]
            }
            PlannedLoop::Polygon(names) | PlannedLoop::UnorientedPolygon(names) => {
                let next = names.iter().cycle().skip(1);
                let ends = names.iter().zip(next);
                ends.map(|(from, to)| self.wall(of, [from, to])).collect()
            }
            PlannedLoop::RoundedRectangle {
                center,
                width,
                height,
                ..
            } => {
                let at = self.drawn_place(of, center)?;
                let half = [
                    self.shift(width)?.times(0.5)?,
                    self.shift(height)?.times(0.5)?,
                ];
                let mut walls = Vec::with_capacity(4);
                for axis in [0, 1] {
                    for sign in [-1.0, 1.0] {
                        let mut on = at.clone();
                        on[axis] = on[axis].plus(&half[axis].times(sign)?)?;
                        let normal = [of.plane.x(), of.plane.y()][axis];
                        walls.push(Ok(Datum::Plane {
                            normal,
                            at: of.placed(&on)?,
                        }));
                    }
                }
                walls
            }
            PlannedLoop::Profile2d(_) => bail!("the walls of a computed drawing have no formulas"),
        })
    }

    /// The place of a point in its sketch
    fn drawn_place(&mut self, of: &Prism<'_>, name: &Key) -> Result<[Shift; 2]> {
        let at = self.stated_place(of.drawn, &Laid::flat(), name)?;
        at.ok_or_eyre(format!(
            "only the solved sketch tells where its point {name} is"
        ))
    }

    /// The wall over a line, which has to keep its direction
    fn wall(&mut self, of: &Prism<'_>, [from, to]: [&Key; 2]) -> Result<Datum> {
        let [start, end] = [self.drawn_place(of, from)?, self.drawn_place(of, to)?];
        let run = [end[0].minus(&start[0])?, end[1].minus(&start[1])?];
        let [x, y] = [run[0].mm(&self.recipe)?, run[1].mm(&self.recipe)?];
        let still = Shift::default();
        let normal = if run[1].is_always(&still)? {
            of.plane.y().vector()
        } else if run[0].is_always(&still)? {
            of.plane.x().vector()
        } else {
            let keeps =
                run[0].is_always(&Shift::fixed(x)?)? && run[1].is_always(&Shift::fixed(y)?)?;
            ensure!(
                keeps,
                "a parameter turns the wall from {from} to {to} of its sketch"
            );
            of.plane.x().vector() * y - of.plane.y().vector() * x
        };
        Ok(Datum::Plane {
            normal: Direction::new(normal)?,
            at: of.placed(&start)?,
        })
    }
}

impl Prism<'_> {
    /// The place in the part of a place in the sketch
    fn placed(&self, [x, y]: &[Shift; 2]) -> Result<Way> {
        let on = plus(&along(x, self.plane.x())?, &along(y, self.plane.y())?)?;
        plus(&self.origin, &on)
    }
}
