//! Writes a compression spring as a round block of its height that a coil cuts out of
//!
//! The coil of Fusion has one pitch from end to end. It takes the place of the turns that move, and
//! the flat ends of the block grind it. The dead turn that the source has at each end is missing

use std::f64::consts::TAU;

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{FirstWork, Formula, Key, PlannedMechanical, PlannedPlane};
use feruscad_kernel::{Placement, Tolerance, trig, v3};

use super::super::build::states;
use super::super::formula::{Formula as Expr, Kind};
use super::super::recipe::{Coil, Recipe, Sketch, Stated, Step};
use super::super::verify::likeness;
use super::grow::{Fit, Grown, Travel};
use super::place::{Extent, Extents, Frame, Laid, Shift, Span};
use super::{HALF, Milestone, SPECK, Translation};
use crate::{Origin, Outcome, Transfer};

/// How far up the wire a coil of one pitch meets the turns of the source that move, as a share of the
/// thickness of the wire. The closed turn and the way into the pitch take the rest
const FUSED: f64 = 0.95;
/// The height that the ends of the source add to its pitches, for both of them
const ENDS: f64 = 2.0 * FUSED;
/// How many pitches the ends of the source take off its turns
const RAMPS: f64 = 0.5;
/// How many turns from its start the source reaches its pitch, and where a line of that pitch would
/// have started
const CLOSED: f64 = 1.5;
const LINE: f64 = 1.25;

/// How far the turns that move may be off the source, and a coil off itself with finer facets, in mm.
/// All are drawn with facets
const NEAR: f64 = 0.02;
/// The places on each turn at which that is measured, and those around the wire there
const PLACES: u32 = 16;
const SIDES: u32 = 6;

/// A spring of the source
pub(super) struct Spring<'a> {
    pub on: &'a PlannedPlane,
    pub wire: &'a Formula,
    pub across: &'a Formula,
    pub turns: &'a Formula,
    pub pitch: &'a Formula,
}

impl<'a> Spring<'a> {
    /// The spring that a part is, if it is one
    pub(super) fn of(own: &'a PlannedMechanical) -> Option<Self> {
        let PlannedMechanical::Spring {
            on,
            wire_diameter,
            coil_diameter,
            turns,
            pitch,
        } = own
        else {
            return None;
        };
        Some(Self {
            on,
            wire: wire_diameter,
            across: coil_diameter,
            turns,
            pitch,
        })
    }

    /// Whether a body starts as a spring
    pub(super) fn starts(work: &FirstWork) -> bool {
        matches!(
            work,
            FirstWork::Mechanical(PlannedMechanical::Spring { .. })
        )
    }
}

fn number(of: f64) -> Result<Expr> {
    Expr::amount(of, Kind::Number)
}

impl Translation<'_> {
    /// A spring as a body, in a frame
    pub(super) fn sprung(&mut self, name: &Key, own: &Spring<'_>, beside: Frame) -> Result<Grown> {
        let found = self.placed_on(own.on, beside, |laid| laid.axes.is_up)?;
        let (laid, frame) =
            found.ok_or_eyre("a rotation that follows parameters tilts the spring")?;
        ensure!(
            laid.spin.is_none(),
            "a rotation that follows parameters turns the spring, and a coil of Fusion keeps the direction in which it starts"
        );
        if !laid.at.iter().all(Shift::is_fixed) {
            bail!(
                "a shift that follows parameters moves the axis of the spring sideways, and a coil of Fusion keeps the place of its axis. Only shifts along the axis can follow parameters"
            );
        }

        let across = self.size(own.across, &format!("{name}_coil_diameter"))?;
        let wire = self.size(own.wire, &format!("{name}_wire_diameter"))?;
        let pitch = self.size(own.pitch, &format!("{name}_pitch"))?;
        let turns = self.expr(own.turns)?;
        let ends = number(ENDS)? * Expr::Size(wire);
        let tall = ends + (turns - number(RAMPS)?) * Expr::Size(pitch);
        let tall = Shift::of(tall)?;
        let (span, height) = self.reach(&laid, Travel::Along, tall, &format!("{name}_height"))?;
        let turns = Expr::Size(height) / Expr::Size(pitch);
        let turns = self.stated(turns, Kind::Number, &format!("{name}_revolutions"))?;
        ensure!(
            turns.value() >= 1.0,
            "the spring is {:.2} turns high at its pitch, and a coil without dead turns needs at least 1",
            turns.value()
        );

        // half of the wire is left between the coil and the wall of the block
        let half = number(0.5)? * Expr::Size(across);
        let radius = self.generated(half + Expr::Size(wire), &format!("{name}_block_radius"))?;
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &laid, name)?;
        self.ringed(&mut sketch, hub, radius, Sketch::curve)?;
        let at = sketch.place(hub);
        let level = laid.level.formula().cloned();
        let level = level.map(|own| self.stated(own, Kind::Length, "level"));
        let level = level.transpose()?;
        // the format library only extrudes sketches on the ground, so a coil above it has a second one
        let raised = match &level {
            Some(level) => {
                let plane = Some(level.clone());
                Some(self.recipe.sketch_at(sketch.clone(), plane)?)
            }
            None => None,
        };
        let ground = self.recipe.sketch(sketch)?;
        let body = self.recipe.extrude(ground, level, height)?;
        let sketch = raised.unwrap_or(ground);
        let coil = Coil {
            at,
            from: self.phase(&laid, wire, pitch)?,
            across,
            wire,
            height,
            turns,
        };
        self.recipe.coil(body, sketch, coil)?;

        let outer = number(0.5)? * (Expr::Size(across) + Expr::Size(wire));
        let outer = Shift::of(outer)?;
        let [x, y] = laid.at.each_ref().map(|own| Span::beside(own, &outer));
        let extents = Extents::of(Extent([Some(x?), Some(y?), Some(span)]));
        Ok(Grown::new(body, frame, Vec::new(), extents, Vec::new()))
    }

    /// The angle at which a coil has to start for its turns to lie on those of the source now
    fn phase(&self, laid: &Laid, wire: super::SizeId, pitch: super::SizeId) -> Result<f64> {
        let [wire, pitch] = [wire, pitch].map(|size| self.recipe.length(size));
        let share = LINE - FUSED * wire?.mm() / pitch?.mm();
        let (sin, cos) = trig::sin_cos(share * TAU);
        let [x, y] = laid.axes.turned([cos, sin], |own: f64| Ok(-own))?;
        Ok(trig::atan2(y, x) / TAU * 2.0 * HALF)
    }
}

/// How the coil of a file differs from the spring of the source, measured on their solids
#[derive(Clone, Copy, Debug)]
struct Gap {
    /// The volumes of the source and of the file, in mm³
    volumes: [f64; 2],
    /// How far their outlines are apart as seen from above, in mm
    outline: f64,
    /// How far the turns that move are apart, in mm
    turns: f64,
}

/// Measures the coil of a file against the spring of the source, and expects it from then on
///
/// Fails when they differ in more than the dead turns. Only motions come after a spring, and each has
/// to put the source where the file has the coil
pub(super) fn settled(
    name: &Key,
    recipe: &Recipe,
    milestones: &mut [Milestone],
) -> Result<Vec<Transfer>> {
    let mut items = recipe.items().map(|(step, _)| step);
    let Some(Step::Coil { sketch, coil, .. }) = items.next() else {
        bail!("a spring starts with a coil");
    };
    let level = recipe.plane_of(*sketch).map_or(0.0, Stated::value);
    let built = states(recipe, Tolerance::STANDARD)?;
    let mut moved = vec![Placement::STILL; 2];
    for step in items {
        let Step::Move { by, .. } = step else {
            bail!("only motions come after a spring");
        };
        moved.push(moved[moved.len() - 1].then(*by));
    }

    let mut first = None;
    let mut gap = None;
    for milestone in milestones {
        let solid = built.states().get(milestone.after);
        let solid = solid.and_then(|all| all.get(milestone.body.index()));
        let solid = solid.ok_or_eyre("a coil was not built")?;
        let by = moved
            .get(milestone.after)
            .ok_or_eyre("a motion is missing")?;
        let source = milestone.solid.moved(by.inverse().map())?;
        match &first {
            None => {
                let still = solid.moved(by.inverse().map())?;
                gap = Some(measured(recipe, coil, level, [&source, &still])?);
                first = Some(source);
            }
            Some(first) => drop(likeness(first, &source)?),
        }
        milestone.solid = solid.clone();
        // finer facets split the wire into other pieces
        milestone.fit = Fit::Within(NEAR);
    }
    Ok(notes(name, gap.ok_or_eyre("a spring has no solid")?))
}

fn measured(
    recipe: &Recipe,
    coil: &Coil,
    level: f64,
    [source, still]: [&feruscad_kernel::Solid; 2],
) -> Result<Gap> {
    let (a, b) = (source.bounds(), still.bounds());
    for (own, other) in [(a.low.z, b.low.z), (a.high.z, b.high.z)] {
        ensure!(
            (own - other).abs() < SPECK,
            "the coil ends at {other} mm and the spring at {own} mm"
        );
    }
    let sides = [
        (a.low.x, b.low.x),
        (a.low.y, b.low.y),
        (a.high.x, b.high.x),
        (a.high.y, b.high.y),
    ];
    let outline = sides.map(|(own, other)| (own - other).abs());
    let outline = outline.into_iter().fold(0.0, f64::max);

    let [across, wire, height] =
        [coil.across, coil.wire, coil.height].map(|size| recipe.length(size).map(|own| own.mm()));
    let (across, wire, height) = (across?, wire?, height?);
    let count = coil.turns.value();
    let pitch = height / count;
    // the source reaches its pitch this many turns after the coil starts, and leaves it as many
    // before the end
    let ramp = CLOSED - LINE + FUSED * wire / pitch;
    let [low, high] = [ramp, count - ramp];
    let nearby = source.nearby();
    let steps = ((high - low).max(0.0) * f64::from(PLACES)).ceil();
    let lean = trig::atan2(pitch, TAU * 0.5 * across);
    let (rise, run) = trig::sin_cos(lean);
    let mut turns = 0.0_f64;
    let mut place = 0.0;
    while high > low && place <= steps {
        let turn = low + (high - low) * place / steps;
        let (sin, cos) = trig::sin_cos((coil.from / HALF).mul_add(0.5, turn) * TAU);
        let out = v3(cos, sin, 0.0);
        // square to the wire and to the way out
        let up = v3(rise * sin, -rise * cos, run);
        let middle = v3(coil.at[0], coil.at[1], pitch.mul_add(turn, level)) + out * (0.5 * across);
        for side in 0..SIDES {
            let (sin, cos) = trig::sin_cos(f64::from(side) / f64::from(SIDES) * TAU);
            let at = middle + (out * cos + up * sin) * (0.5 * wire);
            turns = turns.max(nearby.nearest(at).distance_to(at));
        }
        place += 1.0;
    }
    ensure!(
        turns < NEAR,
        "the turns of the coil are {turns:.4} mm off those of the spring"
    );
    Ok(Gap {
        volumes: [source.volume(), still.volume()],
        outline,
        turns,
    })
}

fn notes(name: &Key, gap: Gap) -> Vec<Transfer> {
    let [source, file] = gap.volumes;
    let share = 100.0 * (file - source) / source;
    let note = |origin, outcome, reason, detail: String| {
        super::super::evidence(name.as_str(), "spring_form", origin, outcome, reason).detail(detail)
    };
    vec![
        note(
            Origin::Generated,
            Outcome::Approximated,
            "dead_turns",
            format!(
                "The coil has one pitch from end to end, and lacks the closed turn that the source has at each end. The height is that of the source, and the turns that move are within {:.4} mm of it now. The outline from above is within {:.4} mm, and the volume is {file:.3} mm³ and not {source:.3} mm³ ({share:+.1} %)",
                gap.turns, gap.outline
            ),
        ),
        note(
            Origin::Inferred,
            Outcome::Translated,
            "start_of_wire",
            "The coil starts at the angle that puts its turns on those of the source now. An edit of the wire or the pitch keeps that angle, so the whole spring can stand turned around its axis from the one of the source then".to_owned(),
        ),
        note(
            Origin::Inferred,
            Outcome::Translated,
            "stored_coil",
            "The coil is stored in the form that reference files have for a coil that cuts, with the word for an intersection. No file of this writer with a coil was opened in Fusion, so compute the design again and compare the height after opening it".to_owned(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{CLOSED, ENDS, FUSED, LINE, RAMPS};
    use feruscad_kernel::{
        CompressionSpec, Hand, SpringEnds, SpringRise, SpringShape, SpringWire, Tolerance,
        compression_spring,
    };

    #[test]
    fn height_of_the_engine_follows_from_wire_pitch_and_turns() {
        for (wire, coil, turns, pitch) in [(1.0, 9.0, 4.0, 3.0), (0.6, 5.0, 7.5, 1.1)] {
            let spring = compression_spring(&CompressionSpec {
                wire: SpringWire::Round(wire),
                coil,
                shape: SpringShape::Even,
                turns,
                rise: SpringRise::Pitch(pitch),
                ends: SpringEnds::ClosedGround,
                hand: Hand::Right,
                tolerance: Tolerance::STANDARD,
            })
            .unwrap();
            let height = ENDS * wire + (turns - RAMPS) * pitch;
            assert!((spring.free_length() - height).abs() < 1e-9);
        }
        assert!((2.0 * (CLOSED - LINE) - RAMPS).abs() < 1e-12);
        assert!((ENDS - 2.0 * FUSED).abs() < 1e-12);
    }
}
