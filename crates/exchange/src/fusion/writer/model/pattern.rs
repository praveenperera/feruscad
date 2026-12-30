//! Writes round tools on a circle as one cut or addition that the file repeats around its middle

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{
    Boolean, Formula, Key, Operand, PatternLayout, PatternOp, PlannedLoop, PlannedPattern,
    PlannedPlane, PlannedShape, PlannedSketch, RebuiltBody,
};
use feruscad_kernel::{FaceName, Plane, PlaneName};

use super::super::defect;
use super::super::formula::{Extreme, Formula as Expr, Function, Kind, Sign};
use super::super::range::Side;
use super::super::recipe::{Curve, CurveId, Part, PointId, Rule, Sketch, Stated};
use super::grow::{Drawn, Grown, Travel};
use super::outline::{is_one_simple_loop, plain};
use super::place::{Extent, Laid, Leaf, Shift, Span, Way};
use super::{SPECK, Translation};
use crate::Outcome;

const FULL_TURN: f64 = 360.0;

/// The radius of the circle that only shows the axis of a pattern, in mm
const AXIS_RADIUS: f64 = 1.0;

/// Something round that looks the same after a turn around an upright line
enum Round<'a> {
    Ball {
        center: &'a [Formula; 3],
        radius: &'a Formula,
    },
    Post {
        on: &'a PlannedPlane,
        sketch: &'a PlannedSketch,
        center: &'a Key,
        radius: &'a Formula,
        height: &'a Formula,
    },
}

/// A circle with round tools on it
struct Ring<'a> {
    op: Boolean,
    round: Round<'a>,
    count: &'a Formula,
    radius: &'a Formula,
    start: &'a Formula,
    step: &'a Formula,
}

impl<'a> Ring<'a> {
    fn of(pattern: &'a PlannedPattern) -> Result<Self> {
        let PatternLayout::Ring {
            count,
            radius,
            start_angle,
            step_angle,
        } = &*pattern.layout
        else {
            bail!("pattern history is unsupported");
        };
        let (op, tool) = match &pattern.op {
            PatternOp::Cut(tool) => (Boolean::Cut, tool),
            PatternOp::Join(tool) => (Boolean::Join, tool),
            PatternOp::Body => bail!("copies of a whole body on a ring are unsupported"),
        };
        let round = match tool {
            Operand::Shape(PlannedShape::Sphere { center, radius }) => {
                Some(Round::Ball { center, radius })
            }
            Operand::Prism { on, sketch, height } if is_one_simple_loop(sketch) => {
                match plain(sketch.outline()) {
                    PlannedLoop::Circle { center, radius } => Some(Round::Post {
                        on,
                        sketch,
                        center,
                        radius,
                        height,
                    }),
                    _ => None,
                }
            }
            _ => None,
        };
        Ok(Self {
            op,
            round: round.ok_or_eyre(
                "copies on a ring do not turn, but a circular pattern of Fusion turns each one. Only balls and upright cylinders look the same",
            )?,
            count,
            radius,
            start: start_angle,
            step: step_angle,
        })
    }
}

/// Fails for a pattern that the file would repeat in another way
pub(super) fn supported(pattern: &PlannedPattern) -> Result<()> {
    Ring::of(pattern).map(drop)
}

/// How a pattern goes around
struct Spread {
    /// The angle of the first copy
    start: Expr,
    count: Stated,
    /// The angle from the first copy to the last one, or nothing for a full turn
    turn: Option<Stated>,
}

/// The middle of a ring and the tool at its first place
struct Seed {
    sketch: Sketch,
    hub: [Shift; 2],
    middle: PointId,
    ring: CurveId,
    far: Shift,
}

impl<'a> Translation<'a> {
    pub(super) fn repeated(
        &mut self,
        name: &'a Key,
        pattern: &'a PlannedPattern,
        built: &'a RebuiltBody,
        grown: &mut Grown,
    ) -> Result<()> {
        let ring = Ring::of(pattern)?;
        self.put_up(grown)?;
        let spread = self.spread(name, &ring)?;
        let frame = grown.frame().clone();
        let around = match ring.round {
            Round::Ball { center, radius } => {
                let at = self.way(center)?;
                let [x, y, level] = frame.place(&at)?;
                let mut seed = self.seed(name, grown, &ring, &spread, [x, y])?;
                let radius = self.travel(radius)?;
                let size = radius
                    .formula()
                    .cloned()
                    .ok_or_else(|| defect("a ball has a radius"))?;
                let size = self.generated(size, &format!("{name}_radius"))?;
                let line = self.half_disc(&mut seed.sketch, seed.middle, size)?;
                let extent = seed.extent(&radius, Span::beside(&level, &radius)?)?;
                let level = level.formula().cloned();
                let level = level.map(|level| self.stated(level, Kind::Length, "level"));
                let drawn = self.recipe.sketch_at(seed.sketch, level.transpose()?)?;
                self.recipe.turned(grown.body(), drawn, line, ring.op)?;
                if ring.op == Boolean::Join {
                    grown.gains(extent, []);
                }
                seed.ring
            }
            Round::Post {
                on,
                sketch,
                center,
                radius,
                height,
            } => {
                let mut sketches = built.sketches.iter();
                let state = sketches.find(|own| own.feature == *name);
                let drawn = Drawn {
                    step: name,
                    state: state.ok_or_else(|| defect("its sketch was not solved"))?,
                    sketch,
                };
                let plane = drawn.state.plane;
                let origin = self.origin(on, plane.normal())?;
                let at = frame.place(&origin)?;
                let laid = Laid::new(plane, &frame, at, &self.recipe)?
                    .ok_or_eyre("only an upright cylinder can be repeated on a ring")?;
                let hub = self
                    .stated_place(drawn, &laid, center)?
                    .ok_or_eyre("the sketch does not state where the middle of the ring is")?;
                let mut seed = self.seed(name, grown, &ring, &spread, hub)?;
                let radius = self.travel(radius)?;
                let size = radius
                    .formula()
                    .cloned()
                    .ok_or_else(|| defect("a circle has a radius"))?;
                let size = self.generated(size, &format!("{name}_radius"))?;
                let circle = Curve::Circle {
                    center: seed.middle,
                    radius: self.recipe.length(size)?,
                };
                let circle = seed.sketch.curve(circle);
                seed.sketch.rules([Rule::Radius(circle, size)]);
                let height = self.travel(height)?;
                let label = format!("{name}_height");
                let (span, depth) = self.reach(&laid, Travel::Along, height, &label)?;
                let extent = seed.extent(&radius, span.clone())?;
                let start = span.low.formula().cloned();
                let start = start.map(|low| self.stated(low, Kind::Length, "level"));
                let start = start.transpose()?;
                let drawn = self.recipe.sketch(seed.sketch)?;
                self.recipe
                    .raised(grown.body(), drawn, (start, depth, None), ring.op)?;
                if ring.op == Boolean::Join {
                    let own = FaceName::feature(name.as_str());
                    let faces = [
                        (own.start(), laid.level.clone()),
                        (own.end(), span.far_from(&laid.level).clone()),
                    ];
                    grown.gains(extent, faces);
                }
                seed.ring
            }
        };
        if !ring.count.is_fixed() || spread.count.count()?.get() > 1 {
            self.recipe.around(around, spread.count, spread.turn)?;
        }
        Ok(())
    }

    fn spread(&mut self, name: &Key, ring: &Ring<'_>) -> Result<Spread> {
        let (count, step) = (self.expr(ring.count)?, self.expr(ring.step)?);
        let start = self.expr(ring.start)?;
        let is_even = match &step {
            Expr::Both(turn, Sign::Over, gaps) => **gaps == count && is_full(turn)?,
            _ => false,
        };
        let all = step.clone().both(Sign::Times, count.clone());
        let is_even = is_even || (all.is_fixed() && is_full(&all)?);
        let many = self.stated(count.clone(), Kind::Number, "count")?;
        if is_even {
            return Ok(Spread {
                start,
                count: many,
                turn: None,
            });
        }
        let one = Expr::amount(1.0, Kind::Number)?;
        let gaps = count.both(Sign::Minus, one.clone());
        // a pattern of one copy still needs an angle
        let angle = step
            .clone()
            .both(Sign::Times, gaps.clone().or(Extreme::Most, one));
        let way = step.clone().both(Sign::Times, gaps.clone());
        // the copies are the same when they are counted from the other end
        let (start, turn) = match self.recipe.side(&step) {
            Some(Side::Above) => (start, angle),
            Some(Side::Below) => (start.both(Sign::Plus, way), angle.negated()),
            None => {
                let none = Expr::amount(0.0, Kind::Angle)?;
                let one = Expr::amount(1.0, Kind::Number)?;
                let turn = step.clone().through(Function::Abs);
                (
                    start.both(Sign::Plus, way.or(Extreme::Least, none)),
                    turn.both(Sign::Times, gaps.or(Extreme::Most, one)),
                )
            }
        };
        let words = self.recipe.words(&turn);
        let is_fixed = turn.is_fixed();
        let turn = self.stated(turn, Kind::Angle, "angle")?;
        ensure!(
            turn.value() < FULL_TURN - SPECK,
            "the copies go around more than once"
        );
        if !is_fixed
            && !self
                .recipe
                .range(turn.formula())
                .is_inside(-FULL_TURN, FULL_TURN)
        {
            self.assumptions.push(
                super::super::evidence(
                    name.as_str(),
                    "pattern",
                    crate::Origin::Inferred,
                    Outcome::Translated,
                    "pattern_within_a_turn",
                )
                .detail(format!(
                    "The pattern assumes that {words} stays below a full turn"
                )),
            );
        }
        Ok(Spread {
            start,
            count: many,
            turn: Some(turn),
        })
    }

    /// Draws the circle of a ring, and the place of its first tool on it
    fn seed(
        &mut self,
        name: &Key,
        grown: &Grown,
        ring: &Ring<'_>,
        spread: &Spread,
        hub: [Shift; 2],
    ) -> Result<Seed> {
        let frame = grown.frame();
        let leaf = Leaf {
            plane: Plane::named(PlaneName::Xy, 0.0)?,
            beyond: Way::default(),
        };
        let laid = Laid::beside(&Way::default(), frame.driven.spin(), &leaf, frame)?
            .ok_or_eyre("a rotation that follows parameters tilts the ring")?;
        // a radius below 0 puts the copies on the other side
        let far = self.travel(ring.radius)?;
        let far = match far.formula().cloned() {
            Some(own) => Shift::of(Expr::Size(
                self.generated(own, &format!("{name}_ring_radius"))?,
            ))?,
            None => far,
        };
        let mut sketch = Sketch::default();
        let [x, y] = &hub;
        let center = sketch.point(x.mm(&self.recipe)?, y.mm(&self.recipe)?);
        self.pinned(
            &mut sketch,
            Part::Origin,
            center,
            [x, y],
            &format!("{name}_ring"),
        )?;
        let size = self.generated(
            Expr::amount(AXIS_RADIUS, Kind::Length)?,
            &format!("{name}_axis_radius"),
        )?;
        let circle = self.ringed(&mut sketch, center, size, Sketch::guide)?;
        let [cos, sin] =
            [Function::Cos, Function::Sin].map(|own| spread.start.clone().through(own));
        let way = [far.scaled(&cos)?, far.scaled(&sin)?];
        let middle = self.beyond(&mut sketch, &laid, center, way, &format!("{name}_first"))?;
        Ok(Seed {
            sketch,
            hub,
            middle,
            ring: circle,
            far,
        })
    }
}

impl Seed {
    /// The box around all copies
    fn extent(&self, radius: &Shift, span: Span) -> Result<Extent> {
        let far = self.far.size()?.plus(radius)?;
        let [x, y] = self.hub.each_ref().map(|own| Span::beside(own, &far));
        Ok(Extent([Some(x?), Some(y?), Some(span)]))
    }
}

/// Whether an angle is a full turn to either side whatever the sizes are
fn is_full(angle: &Expr) -> Result<bool> {
    if !angle.is_fixed() {
        return Ok(false);
    }
    let none = |_| unreachable!("a fixed formula names no size");
    let (value, _) = angle.value(&none)?;
    Ok((value.abs() - FULL_TURN).abs() < SPECK)
}
