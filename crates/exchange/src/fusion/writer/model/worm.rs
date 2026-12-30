//! Writes a solid that the source makes from a worm, plain shapes, motions and combinations
//!
//! The worm is a region that a sweep turns around the axis on its way, like a screw thread. A level
//! cut through it is a gear with a single slanted tooth, so its flanks there are involutes

use std::f64::consts::{FRAC_PI_2, PI};

use eyre::{Result, WrapErr, bail, ensure};
use feruscad_files::parametric::{
    Boolean, CardinalAxis, FirstFeature, FirstWork, Formula, Key, ModelParts, Operand, Origin,
    ParametricModel, PlannedBody, PlannedDirection, PlannedPart, PlannedPlane, PlannedTransform,
    RebuiltBody, StepOrigin, SurfaceSolid, WormMember,
};
use feruscad_kernel::trig::{atan, cos, hypot, pow, sin, tan};
use feruscad_kernel::{Affine, Axis, Direction, Placement, Solid, v3};

use super::super::build::{CHORD, FOOT, PRESSURE};
use super::super::formula::{Formula as Expr, Function, Kind};
use super::super::recipe::{Along, Part, Rule, SizeId, Sketch, Source};
use super::super::solve::middle_of;
use super::gear::FIT;
use super::grow::{Chain, Fit, Grown, Milestone, Travel};
use super::outline::arc_through;
use super::place::{Driven, Extent, Extents, Frame, Shift, Span, Spin, is_same_turn};
use super::thread::Stand;
use super::{HALF, Translated, Translation, preflight, with_through_drills};
use crate::Outcome;

/// Degrees in a radian
const RADIAN: f64 = 180.0 / PI;

/// How far an arc may be from the flank that it follows, in mm
const ARC_ERROR: f64 = 0.002;

/// The least arcs that follow a flank, so that a larger worm has enough of them after an edit
const LEAST_ARCS: usize = 4;

/// The most arcs that follow a flank
const MOST_ARCS: usize = 8;

/// A plain body of the source, built again on its own
struct Stock {
    plan: PlannedBody,
    built: RebuiltBody,
}

/// The sizes of a worm in mesh with its wheel, as the source states them
#[derive(Clone, Copy)]
struct Sizes<'a> {
    /// The teeth of the wheel, which only say how far away the worm is
    teeth: &'a Formula,
    module: &'a Formula,
    backlash: &'a Formula,
    diameter: &'a Formula,
    length: &'a Formula,
    thickness: &'a Formula,
}

/// A part of a motion that is written in one way
enum Motion<'a> {
    /// A shift that follows sizes
    Shift(&'a [Formula; 3]),
    /// A turn around an axis through the origin that follows sizes
    Spin(Direction, &'a Formula),
    /// A motion by fixed amounts
    Fixed(Placement),
}

/// A solid of the source with the parts that steps of the file can make
enum Node<'a> {
    Stock(Box<Stock>),
    Worm(Key, Sizes<'a>),
    Moved(Key, Box<Self>, Vec<Motion<'a>>),
    Combined(Box<Self>, Boolean, Box<Self>),
}

/// Reads the solids of a body, each with a name of its own
struct Reader<'a> {
    model: &'a ParametricModel,
    name: &'a Key,
    /// How many solids have a name so far
    count: usize,
}

impl<'a> Reader<'a> {
    fn fresh(&mut self) -> Result<Key> {
        self.count += 1;
        Ok(match self.count {
            1 => self.name.clone(),
            count => format!("{}_{count}", self.name).parse()?,
        })
    }

    fn read(&mut self, own: &'a SurfaceSolid) -> Result<Node<'a>> {
        Ok(match own {
            SurfaceSolid::Stock(own) => Node::Stock(Box::new(self.stock(own)?)),
            SurfaceSolid::Worm {
                member: WormMember::MeshedWorm,
                teeth,
                module,
                backlash,
                diameter,
                length,
                thickness,
            } => {
                let sizes = Sizes {
                    teeth,
                    module,
                    backlash,
                    diameter,
                    length,
                    thickness,
                };
                Node::Worm(self.fresh()?, sizes)
            }
            SurfaceSolid::Moved { base, by } => {
                let mut motions = Vec::new();
                self.flat(by, &mut motions)?;
                Node::Moved(self.name.clone(), Box::new(self.read(base)?), motions)
            }
            SurfaceSolid::Boolean { base, op, tool } => {
                let base = Box::new(self.read(base)?);
                Node::Combined(base, *op, Box::new(self.read(tool)?))
            }
            SurfaceSolid::Worm {
                member: WormMember::Wheel,
                ..
            } => bail!("the wheel of a worm is unsupported"),
            _ => bail!("the surfaces of the body are unsupported"),
        })
    }

    /// A plain body in the form in which the other parts of a model are written
    fn stock(&mut self, own: &Operand) -> Result<Stock> {
        let name = self.fresh()?;
        let work = |work| PlannedBody {
            name: name.clone(),
            first: FirstFeature {
                name: name.clone(),
                work,
            },
            then: Vec::new(),
        };
        let source = match own.clone() {
            Operand::Construction(plan) => *plan,
            Operand::Shape(shape) => work(FirstWork::Shape(shape)),
            Operand::Mechanical(own) => work(FirstWork::Mechanical(own)),
            Operand::Prism { on, sketch, height } => work(FirstWork::Pad {
                on,
                sketch,
                height,
                origin: StepOrigin::Authored,
            }),
        };
        let parts = ModelParts {
            parameters: self.model.parameters().clone(),
            parts: vec![PlannedPart::from_body(name.clone(), source.clone())],
            ..ModelParts::default()
        };
        let alone = ParametricModel::new(name.clone(), parts)?;
        let rebuilt = alone
            .rebuild()
            .wrap_err_with(|| format!("{name} alone makes no body"))?;
        let Some((plan, built)) = rebuilt.extrusions(&name) else {
            bail!("{name} is no single body");
        };
        let plan = with_through_drills(&plan, &source).into_owned();
        preflight(&alone, &plan, &built).map_err(|(_, why)| why)?;
        Ok(Stock {
            plan,
            built: built.into_owned(),
        })
    }

    fn flat(&self, by: &'a PlannedTransform, motions: &mut Vec<Motion<'a>>) -> Result<()> {
        let value =
            |own: &Formula| Ok::<_, eyre::Report>(self.model.parameters().value_of(own)?.value);
        let fixed = match by {
            PlannedTransform::ShapeOp(_) => bail!("shape operations are unsupported"),
            PlannedTransform::Translate(way) => {
                if !way.iter().all(Formula::is_fixed) {
                    motions.push(Motion::Shift(way));
                    return Ok(());
                }
                let [x, y, z] = way;
                Placement::shift(v3(value(x)?, value(y)?, value(z)?))?
            }
            PlannedTransform::RotateAxis { axis, angle } => {
                if !angle.is_fixed() {
                    motions.push(Motion::Spin(axis.direction(), angle));
                    return Ok(());
                }
                let around = Axis {
                    direction: axis.direction(),
                    ..Axis::default()
                };
                Placement::new(Affine::turn(value(angle)?, around))?
            }
            PlannedTransform::Compose(all) => {
                return all.iter().try_for_each(|own| self.flat(own, motions));
            }
        };
        match motions.last_mut() {
            Some(Motion::Fixed(before)) => *before = before.then(fixed),
            _ => motions.push(Motion::Fixed(fixed)),
        }
        Ok(())
    }
}

/// A body of a worm, plain shapes, motions and combinations as a recipe, with the solids that it has
/// to give on the way
pub(in super::super) fn translate(
    model: &ParametricModel,
    name: &Key,
    source: &SurfaceSolid,
    solid: &Solid,
) -> Result<Translated> {
    let mut reader = Reader {
        model,
        name,
        count: 0,
    };
    let node = reader.read(source)?;
    let mut work = Translation::new(model)?;
    let mut grown = work.solid(&node, Frame::default())?;
    work.put_up(&mut grown)?;
    work.milestones.push(Milestone {
        after: work.recipe.item_count(),
        body: grown.body(),
        stage: 0,
        solid: solid.clone(),
        fit: grown.fit(),
    });
    Ok(Translated {
        recipe: work.recipe,
        milestones: work.milestones,
        assumptions: work.assumptions,
    })
}

fn number(of: f64) -> Result<Expr> {
    Expr::amount(of, Kind::Number)
}

/// The angle for a number of radians
fn angle(radians: Expr) -> Result<Expr> {
    Ok(radians * Expr::amount(RADIAN, Kind::Angle)?)
}

/// How far an involute turns away from a line that touches its base circle, in radians
fn unrolled(roll: &Expr) -> Result<Expr> {
    let turned = roll.clone().through(Function::Atan) / Expr::amount(RADIAN, Kind::Angle)?;
    Ok(roll.clone() - turned)
}

/// How many times farther than the base circle an involute is after a roll
fn slanted(roll: &Expr) -> Result<Expr> {
    Ok((number(1.0)? + roll.clone() * roll.clone()).through(Function::Sqrt))
}

/// The flank of a worm in a level cut now, by how far its involute has rolled
#[derive(Clone, Copy)]
struct Flank {
    base: f64,
    /// The angle in radians from the middle of the crest to where the involute starts
    first: f64,
    /// The rolls at the crest and at the root
    ends: [f64; 2],
}

impl Flank {
    fn roll(&self, part: f64) -> f64 {
        let [tip, root] = self.ends;
        (root - tip).mul_add(part, tip)
    }

    /// The angle in radians and the radius of a part of the way in from the crest
    fn spot(&self, part: f64) -> [f64; 2] {
        let roll = self.roll(part);
        [
            self.first - (roll - atan(roll)),
            self.base * hypot(roll, 1.0),
        ]
    }

    fn at(&self, part: f64) -> [f64; 2] {
        let [turn, radius] = self.spot(part);
        [radius * cos(turn), radius * sin(turn)]
    }

    /// How far some arcs through places on the flank are from it at most, in mm
    fn error(&self, arcs: usize) -> f64 {
        const PARTS: usize = 8;
        let part = |of: usize, all: usize| of as f64 / all as f64;
        let errors = (0..arcs).flat_map(|arc| {
            let ends = [0, 1, 2].map(|step| self.at(part(2 * arc + step, 2 * arcs)));
            let [x, y] = middle_of(ends);
            let radius = hypot(ends[0][0] - x, ends[0][1] - y);
            (1..PARTS).map(move |step| {
                let at = self.at(part(PARTS * arc + step, PARTS * arcs));
                (hypot(at[0] - x, at[1] - y) - radius).abs()
            })
        });
        errors.fold(0.0, f64::max)
    }

    fn arcs(&self) -> Result<usize> {
        let found = (LEAST_ARCS..=MOST_ARCS).find(|&arcs| self.error(arcs) < ARC_ERROR);
        let Some(arcs) = found else {
            bail!("{MOST_ARCS} arcs do not follow the flank of the worm within {ARC_ERROR} mm");
        };
        Ok(arcs)
    }
}

/// Two places that mirror each other on the flanks of a section
#[derive(Clone, Copy)]
struct Spot {
    /// The angle of each from the middle of the crest
    turn: SizeId,
    /// How far both are from the axis
    radius: SizeId,
}

impl Translation<'_> {
    /// Fails for a worm that the source does not make either, and gives the flank of any other one
    fn flank_now(&self, own: &Sizes<'_>) -> Result<Flank> {
        for (name, of) in [
            ("module", own.module),
            ("diameter", own.diameter),
            ("length", own.length),
            ("wheel thickness", own.thickness),
        ] {
            let now = self.value(of)?;
            ensure!(
                now > 0.0,
                "the {name} of the worm is {now} mm and has to be above 0"
            );
        }
        let [module, diameter, backlash] =
            [own.module, own.diameter, own.backlash].map(|of| self.value(of));
        let (module, radius, backlash) = (module?, diameter? / 2.0, backlash?);
        ensure!(backlash >= 0.0, "the backlash of the worm is below 0");
        let (outer, inner) = (radius + module, FOOT.mul_add(-module, radius));
        ensure!(
            inner > 0.0,
            "the core of the worm vanishes, as its root is {:.3} mm deep and it rolls at {radius:.3} mm",
            FOOT * module
        );
        let steep = tan(PRESSURE.to_radians()) * 2.0 * radius / module;
        let base = radius / hypot(steep, 1.0);
        ensure!(
            inner > base,
            "the core of the worm is thinner than the circle of {base:.3} mm where its flanks start"
        );
        let roll = |radius: f64| (pow(radius / base, 2.0) - 1.0).sqrt();
        let flank = Flank {
            base,
            first: FRAC_PI_2 - (backlash + 2.0 * CHORD) / module + (steep - atan(steep)),
            ends: [roll(outer), roll(inner)],
        };
        let [[crest, _], [root, _]] = [flank.spot(0.0), flank.spot(1.0)];
        ensure!(crest > 0.0, "the thread of the worm has no crest");
        ensure!(root < PI, "the worm has no space between its threads");
        Ok(flank)
    }

    /// A worm as a body where it meets its wheel, in a frame
    fn worm(&mut self, name: &Key, own: &Sizes<'_>, beside: Frame) -> Result<Grown> {
        let now = self.flank_now(own)?;
        let half = |own: &Formula| own.clone() / 2.0;
        let on = PlannedPlane::facing(
            [
                own.module.clone() * half(own.teeth) + half(own.diameter),
                -half(own.length),
                half(own.thickness),
            ],
            PlannedDirection::Cardinal(CardinalAxis::PosY),
        )
        .with_x(PlannedDirection::Cardinal(CardinalAxis::PosX));
        let found = self.placed_on(&on, beside, |laid| laid.axes.is_up)?;
        let Some((laid, frame)) = found else {
            bail!("a rotation that follows parameters tilts the worm");
        };

        let [module, diameter, length] = [own.module, own.diameter, own.length];
        let [module, diameter, length] =
            [self.expr(module)?, self.expr(diameter)?, self.expr(length)?];
        let tall = Shift::of(length.clone())?;
        let (span, tall) = self.reach(&laid, Travel::Along, tall, &format!("{name}_reach"))?;
        let stand = Stand {
            name,
            low: laid.level.clone(),
            laid,
            tall,
        };

        let rolling = number(0.5)? * diameter.clone();
        let outer = rolling.clone() + module.clone();
        let outer = self.generated(outer, &format!("{name}_outer_radius"))?;
        let inner = rolling.clone() - number(FOOT)? * module.clone();
        let inner = self.generated(inner, &format!("{name}_root_radius"))?;
        let start = self.level(&stand.low)?;
        let (core, corner) = self.thread_core(&stand, inner)?;
        let core = self.recipe.sketch(core)?;
        let body = self.recipe.extrude(core, start.clone(), tall)?;

        let steep = number(tan(PRESSURE.to_radians()))? * diameter.clone() / module.clone();
        let steep = Expr::Size(self.generated(steep, &format!("{name}_steepness"))?);
        let gap = self.expr(own.backlash)? + Expr::amount(2.0 * CHORD, Kind::Length)?;
        let middle = number(FRAC_PI_2)? - gap / module.clone() + unrolled(&steep)?;
        let middle = Expr::Size(self.generated(middle, &format!("{name}_half_turn"))?);
        let base = rolling / slanted(&steep)?;
        let base = Expr::Size(self.generated(base, &format!("{name}_base_radius"))?);
        let spots = self.involute(name, now.arcs()?, [outer, inner], &base, &middle)?;

        let ahead = self.expr(own.thickness)? / diameter + length / module.clone();
        let ahead = self.generated(angle(ahead)?, &format!("{name}_start_turn"))?;
        let outline = self.worm_section(&stand, [outer, inner], ahead, &spots)?;
        let outline = self.recipe.sketch_at(outline, start)?;
        let lead = number(PI)? * module;
        let lead = self.generated(lead, &format!("{name}_lead"))?;
        let twist = Expr::amount(2.0 * HALF, Kind::Angle)? * (Expr::Size(tall) / Expr::Size(lead));
        let twist = self.stated(twist, Kind::Angle, &format!("{name}_twist"))?;
        self.recipe.swept(body, outline, corner, twist)?;
        self.threads.insert(name.clone());
        self.noted_thread(name);
        self.noted_worm(name);

        let far = Shift::of(Expr::Size(outer))?;
        let [x, y] = stand.laid.at.each_ref().map(|own| Span::beside(own, &far));
        let extents = Extents::of(Extent([Some(x?), Some(y?), Some(span)]));
        Ok(Grown::new(body, frame, Vec::new(), extents, Vec::new()).within(FIT))
    }

    /// The outline of a worm that starts at an angle from x toward the wheel
    ///
    /// The worm turns by any angle when its sizes change. So two distances from a corner beside the
    /// worm hold each point, which never change their side, and all arcs follow from three points
    fn worm_section(
        &mut self,
        stand: &Stand<'_>,
        [outer, inner]: [SizeId; 2],
        ahead: SizeId,
        spots: &[Spot],
    ) -> Result<Sketch> {
        let name = stand.name;
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, name)?;
        let beside = Expr::Size(outer) + Expr::amount(1.0, Kind::Length)?;
        let beside = self.generated(beside, &format!("{name}_beside"))?;
        let wide = self.recipe.length(beside)?.mm();
        let [x, y] = sketch.place(hub);
        let corner = sketch.point(x - wide, y - wide);
        let [from, to] = [corner, hub].map(Part::Point);
        sketch.rules([Along::X, Along::Y].map(|along| Rule::Distance(from, to, along, beside)));
        let mut held = |radius: SizeId, turn: Expr, label: &str| {
            let far = Shift::of(Expr::Size(radius))?;
            let [cos, sin] = [Function::Cos, Function::Sin].map(|own| turn.clone().through(own));
            let way = [far.scaled(&cos)?, far.scaled(&sin)?.times(-1.0)?];
            let [right, up] = stand.laid.offset(way)?;
            let point = sketch.point(x + right.mm(&self.recipe)?, y + up.mm(&self.recipe)?);
            for (own, along, axis) in [(right, Along::X, "x"), (up, Along::Y, "y")] {
                let Some(own) = own.formula() else {
                    bail!("a point of the worm stays on its axis");
                };
                let own = Expr::Size(beside) + own.clone();
                let own = self.generated(own, &format!("{name}_{label}_{axis}"))?;
                sketch.rules([Rule::Distance(from, Part::Point(point), along, own)]);
            }
            Ok(point)
        };
        let ahead = Expr::Size(ahead);
        let half = Expr::amount(HALF, Kind::Angle)?;
        let tip = held(outer, ahead.clone(), "crest")?;
        let foot = held(inner, ahead.clone() + half, "root")?;
        let mut sides = [Vec::new(), Vec::new()];
        for (step, &Spot { turn, radius }) in spots.iter().enumerate() {
            let turn = Expr::Size(turn);
            let turns = [ahead.clone() + turn.clone(), ahead.clone() - turn];
            for ((side, turn), label) in sides.iter_mut().zip(turns).zip(["ahead", "behind"]) {
                side.push(held(radius, turn, &format!("{label}_{step}"))?);
            }
        }
        let [ahead, behind] = &sides;
        let last = spots.len() - 1;
        for side in &sides {
            for start in (0..last).step_by(2) {
                arc_through(&mut sketch, [side[start], side[start + 1], side[start + 2]])?;
            }
        }
        arc_through(&mut sketch, [behind[0], tip, ahead[0]])?;
        arc_through(&mut sketch, [ahead[last], foot, behind[last]])?;
        Ok(sketch)
    }

    /// Places on the flanks of a worm, evenly by how far the involute rolls from the crest to the root
    fn involute(
        &mut self,
        name: &Key,
        arcs: usize,
        ends: [SizeId; 2],
        base: &Expr,
        middle: &Expr,
    ) -> Result<Vec<Spot>> {
        let mut rolls = Vec::new();
        for (radius, label) in ends.into_iter().zip(["crest", "root"]) {
            let share = Expr::Size(radius) / base.clone();
            let roll = (share.clone() * share - number(1.0)?).through(Function::Sqrt);
            rolls.push(Expr::Size(
                self.generated(roll, &format!("{name}_{label}_roll"))?,
            ));
        }
        let [tip, root] = [rolls[0].clone(), rolls[1].clone()];
        let last = 2 * arcs;
        let mut spots = Vec::new();
        for step in 0..=last {
            let roll = match step {
                0 => tip.clone(),
                _ if step == last => root.clone(),
                _ => {
                    let part = number(step as f64 / last as f64)?;
                    let roll = tip.clone() - part * (tip.clone() - root.clone());
                    Expr::Size(self.generated(roll, &format!("{name}_flank_roll_{step}"))?)
                }
            };
            let turn = angle(middle.clone() - unrolled(&roll)?)?;
            let turn = self.generated(turn, &format!("{name}_flank_angle_{step}"))?;
            let radius = match step {
                0 => ends[0],
                _ if step == last => ends[1],
                _ => {
                    let radius = base.clone() * slanted(&roll)?;
                    self.generated(radius, &format!("{name}_flank_radius_{step}"))?
                }
            };
            spots.push(Spot { turn, radius });
        }
        Ok(spots)
    }

    fn noted_worm(&mut self, name: &Key) {
        let mut note = |reason, detail: &str| {
            let own = super::super::evidence(
                name.as_str(),
                "worm",
                crate::Origin::Inferred,
                Outcome::Translated,
                reason,
            );
            self.assumptions.push(own.detail(detail));
        };
        note(
            "start_angle_in_section",
            "The section is drawn at the angle at which the thread enters the wheel, so the worm stays in mesh when its sizes change",
        );
        note(
            "worm_limits",
            "The equations assume that the root stays outside of the circle where the flanks start, and that the thread keeps a crest and a space",
        );
    }

    fn noted_motion(&mut self, name: &Key, reason: &'static str, detail: &str) {
        let own = super::super::evidence(
            name.as_str(),
            "motion",
            crate::Origin::Inferred,
            Outcome::Translated,
            reason,
        );
        self.assumptions.push(own.detail(detail));
    }
}

impl<'a> Translation<'a> {
    /// Writes a solid in the frame of the body that needs it
    fn solid(&mut self, node: &'a Node<'a>, beside: Frame) -> Result<Grown> {
        match node {
            Node::Stock(own) => {
                let chain = Chain {
                    plan: &own.plan,
                    built: &own.built,
                    prefix: 0,
                    stage: Some(0),
                };
                self.grow(&chain, beside)
            }
            Node::Worm(name, sizes) => {
                self.recipe.next_steps_are(AUTHORED);
                self.worm(name, sizes, beside)
                    .wrap_err_with(|| name.to_string())
            }
            Node::Moved(name, base, motions) => self.carried(name, base, motions, beside),
            Node::Combined(base, op, tool) => {
                let mut grown = self.solid(base, beside)?;
                let mut tool = self.solid(tool, grown.frame().clone())?;
                self.recipe.next_steps_are(AUTHORED);
                if !is_same_turn(grown.frame().turn, tool.frame().turn) {
                    self.put_up(&mut grown)?;
                    self.put_up(&mut tool)?;
                }
                self.recipe.combine(grown.body(), tool.body(), *op)?;
                Ok(alike(grown, tool.fit()))
            }
        }
    }

    /// Writes a solid and moves it. What follows sizes is in the places of all sketches before it, and
    /// each other motion is a step of its own
    fn carried(
        &mut self,
        name: &Key,
        base: &'a Node<'a>,
        motions: &[Motion<'a>],
        beside: Frame,
    ) -> Result<Grown> {
        let Frame {
            driven: mut left,
            turn,
        } = beside;
        let mut moving: Vec<(&Motion<'a>, Driven)> = Vec::new();
        for motion in motions.iter().rev() {
            let before = match motion {
                Motion::Shift(by) => left.after_shift(&self.way(by)?)?,
                Motion::Spin(axis, angle) => {
                    left.after_spin(Spin::new(*axis, self.expr(angle)?))?
                }
                Motion::Fixed(by) => left.before(*by)?,
            };
            moving.push((motion, std::mem::replace(&mut left, before)));
        }
        let mut grown = self.solid(base, Frame { driven: left, turn })?;
        self.recipe.next_steps_are(AUTHORED);
        for (motion, driven) in moving.into_iter().rev() {
            match motion {
                Motion::Fixed(by) => {
                    self.put_up(&mut grown)?;
                    self.recipe.motion(grown.body(), *by)?;
                }
                Motion::Shift(_) => self.noted_motion(
                    name,
                    "translation_in_sketch_positions",
                    "The translation follows parameters, so the sketches before it are drawn at its end",
                ),
                Motion::Spin(..) => self.noted_motion(
                    name,
                    "rotation_in_sketch_positions",
                    "The rotation follows parameters, so the sketches before it are drawn turned",
                ),
            }
            let turn = grown.frame().turn;
            grown = placed(&grown, Frame { driven, turn }, grown.fit());
        }
        Ok(grown)
    }
}

/// The steps that the source states itself
const AUTHORED: Source = Source {
    origin: Origin::Authored,
    stage: 0,
};

/// The same body with a frame and a fit, for solids that no later sketch lies on
fn placed(own: &Grown, frame: Frame, fit: Fit) -> Grown {
    let nowhere = Extents::of(Extent([None, None, None]));
    let own = Grown::new(own.body(), frame, Vec::new(), nowhere, Vec::new());
    match fit {
        Fit::Exact => own,
        Fit::Within(mm) => own.within(mm),
    }
}

/// The body with a fit no closer than that of a tool that it used up
fn alike(own: Grown, tool: Fit) -> Grown {
    match tool {
        Fit::Exact => own,
        Fit::Within(mm) => own.within(mm),
    }
}
