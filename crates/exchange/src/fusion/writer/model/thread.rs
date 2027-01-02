//! Writes a screw thread as a region that a sweep turns around the axis on its way up
//!
//! The region is what a plane square to the axis cuts out of the thread. A small prism inside of the
//! core has an edge on the axis, which is the path of the sweep. Cones slope the ends

use eyre::{OptionExt, Result, ensure};
use feruscad_files::parametric::{
    Boolean, Formula, Key, PlannedMechanical, PlannedPlane, PlannedThreadProfile,
};
use feruscad_kernel::{FaceName, FacePart};

use super::super::formula::{Formula as Expr, Kind};
use super::super::range::Range;
use super::super::recipe::{Along, Curve, Part, PointId, Rule, SizeId, Sketch, Stated};
use super::gear::FIT;
use super::grow::{Grown, Reached, Travel};
use super::outline::arc_through;
use super::place::{Extent, Extents, Frame, Laid, Shift, Span};
use super::{BodyId, HALF, Translation};
use crate::{Origin, Outcome};

/// How many arcs follow each flank
const ARCS: usize = 4;

/// How far the tool for a hole goes out of both ends, as a share of the pitch
const PAST: f64 = 0.01;

/// The angle by which the ends slope, in degrees
const SLOPE: f64 = 45.0;

/// How far a slope stays off the rims of the crest and the root at the ends, in mm. No edges can be
/// told apart where three faces meet in one circle
const ROOM: f64 = 0.015;

/// What a thread is for
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Rod,
    /// The tool that cuts the hole for a rod
    Cutter,
}

/// A thread of the source that stands on the origin
pub(super) struct Thread<'a> {
    of: Use,
    on: &'a PlannedPlane,
    diameter: &'a Formula,
    pitch: &'a Formula,
    length: &'a Formula,
    clearance: &'a Formula,
    is_left: bool,
    profile: &'a PlannedThreadProfile,
}

impl<'a> Thread<'a> {
    /// The thread that a part is, if it is one
    pub(super) fn of(own: &'a PlannedMechanical) -> Option<Self> {
        let of = match own {
            PlannedMechanical::ThreadedRod { .. } => Use::Rod,
            _ => Use::Cutter,
        };
        match own {
            PlannedMechanical::ThreadedRod {
                on,
                diameter,
                pitch,
                length,
                clearance,
                left_hand,
                profile,
            }
            | PlannedMechanical::ThreadCutter {
                on,
                diameter,
                pitch,
                length,
                clearance,
                left_hand,
                profile,
            } => Some(Self {
                of,
                on,
                diameter,
                pitch,
                length,
                clearance,
                is_left: *left_hand,
                profile,
            }),
            PlannedMechanical::Gear(_) | PlannedMechanical::Spring { .. } => None,
        }
    }
}

/// The sizes of a section of a thread
struct Section {
    /// The radius over the crest
    outer: SizeId,
    /// How much lower the root is
    depth: SizeId,
    /// The radius at the root
    inner: SizeId,
    /// The share of the pitch that the crest takes
    crest: Expr,
    /// The share that each flank takes
    flank: Expr,
    /// The angle of the middle of the crest, in degrees
    phase: f64,
}

/// Where a thread stands in the file
pub(super) struct Stand<'a> {
    pub name: &'a Key,
    pub laid: Laid,
    /// The level where it starts
    pub low: Shift,
    /// Its whole length
    pub tall: SizeId,
}

fn number(of: f64) -> Result<Expr> {
    Expr::amount(of, Kind::Number)
}

impl Translation<'_> {
    /// A thread as a body, in a frame
    pub(super) fn threaded(
        &mut self,
        name: &Key,
        own: &Thread<'_>,
        beside: Frame,
    ) -> Result<Grown> {
        let found = self.placed_on(own.on, beside, |laid| laid.axes.is_up)?;
        let (laid, frame) =
            found.ok_or_eyre("a rotation that follows parameters tilts the thread")?;

        let pitch = self.expr(own.pitch)?;
        let past = Shift::of(number(PAST)? * pitch.clone())?;
        let length = self.travel(own.length)?;
        let (low, tall) = match own.of {
            Use::Rod => (laid.level.clone(), length.clone()),
            Use::Cutter => (laid.level.minus(&past)?, length.plus(&past.times(2.0)?)?),
        };
        let base = Laid {
            level: low.clone(),
            ..laid.clone()
        };
        let label = format!("{name}_reach");
        let Reached { span, tall, .. } = self.reach(&base, Travel::Along, tall, &label)?;
        let section = self.thread_section(name, own, &pitch)?;
        let stand = Stand {
            name,
            laid,
            low,
            tall,
        };

        let body = self.helical(&stand, section.inner, pitch, own.is_left, |work| {
            work.thread_outline(&stand, &section)
        })?;
        if own.profile.lead_in {
            match own.of {
                Use::Rod => self.sloped(&stand, body, &section)?,
                Use::Cutter => self.widened(&stand, body, &section, &past)?,
            }
        }

        let outer = Shift::of(Expr::Size(section.outer))?;
        let far = match own.of {
            Use::Cutter if own.profile.lead_in => outer.plus(&past)?,
            _ => outer,
        };
        let [x, y] = stand.laid.at.each_ref().map(|own| Span::beside(own, &far));
        let own = FaceName::feature(name.as_str());
        let levels = vec![
            (own.start(), span.low.clone()),
            (own.end(), span.high.clone()),
        ];
        let extents = Extents::of(Extent([Some(x?), Some(y?), Some(span)]));
        Ok(Grown::new(body, frame, levels, extents, Vec::new()).within(FIT))
    }

    /// The path of a thread and the sweep that follows it for the full height.
    pub(super) fn helical(
        &mut self,
        stand: &Stand<'_>,
        inner: SizeId,
        pitch: Expr,
        left: bool,
        outline: impl FnOnce(&mut Self) -> Result<Sketch>,
    ) -> Result<BodyId> {
        let name = stand.name;
        let start = self.level(&stand.low)?;
        let (core, corner) = self.thread_core(stand, inner)?;
        let core = self.recipe.sketch(core)?;
        let body = self.recipe.extrude(core, start.clone(), stand.tall)?;
        let outline = outline(self)?;
        let outline = self.recipe.sketch_at(outline, start)?;
        let turns = Expr::Size(stand.tall) / pitch;
        let twist = Expr::amount(2.0 * HALF, Kind::Angle)? * turns;
        let twist = if left { twist.negated() } else { twist };
        let twist = self.stated(twist, Kind::Angle, &format!("{name}_twist"))?;
        self.recipe.swept(body, outline, corner, twist)?;
        self.threads.insert(name.clone());
        self.noted_thread(name);
        Ok(body)
    }

    pub(super) fn level(&mut self, own: &Shift) -> Result<Option<Stated>> {
        let own = own.formula().cloned();
        own.map(|own| self.stated(own, Kind::Length, "level"))
            .transpose()
    }

    fn thread_section(&mut self, name: &Key, own: &Thread<'_>, pitch: &Expr) -> Result<Section> {
        let half = |own: Expr| Ok::<_, eyre::Report>(number(0.5)? * own);
        let mut outer = half(self.expr(own.diameter)?)?;
        if let Some(gap) = self.shift(own.clearance)?.formula() {
            let gap = half(gap.clone())?;
            outer = match own.of {
                Use::Rod => outer - gap,
                Use::Cutter => outer + gap,
            };
        }
        let outer = self.generated(outer, &format!("{name}_outer_radius"))?;
        let crest = self.expr(&own.profile.crest)?;
        let root = self.expr(&own.profile.root)?;
        let flank = half(number(1.0)? - crest.clone() - root)?;
        let depth = match &own.profile.depth {
            Some(depth) => self.expr(depth)?,
            // the flanks of an ISO thread meet at 60 degrees
            None => number(3f64.sqrt())? * flank.clone() * pitch.clone(),
        };
        let depth = self.generated(depth, &format!("{name}_ridge"))?;
        let inner = Expr::Size(outer) - Expr::Size(depth);
        let inner = self.generated(inner, &format!("{name}_root_radius"))?;
        let why = "a thread leaves a core inside of its ridge";
        for size in [outer, depth, inner] {
            self.holds(&Expr::Size(size), Range::ABOVE_ZERO, name.as_str(), why)?;
        }
        // the crest of the rod is over x where it starts, and the tool starts a little below
        let phase = match own.of {
            Use::Rod => 0.0,
            Use::Cutter if own.is_left => 2.0 * HALF * PAST,
            Use::Cutter => -2.0 * HALF * PAST,
        };
        Ok(Section {
            outer,
            depth,
            inner,
            crest,
            flank,
            phase,
        })
    }

    /// A square inside of the core with a corner on the axis
    fn thread_core(&mut self, stand: &Stand<'_>, inner: SizeId) -> Result<(Sketch, PointId)> {
        let name = stand.name;
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, name)?;
        let side = number(0.5)? * Expr::Size(inner);
        let side = self.generated(side, &format!("{name}_core"))?;
        let wide = self.recipe.length(side)?.mm();
        let [x, y] = sketch.place(hub);
        let others = [[wide, 0.0], [wide, wide], [0.0, wide]];
        let [b, c, d] = others.map(|[right, up]| sketch.point(x + right, y + up));
        let [ab, bc, cd, da] = sketch.polygon([hub, b, c, d]);
        let [origin, right, front] = [hub, b, d].map(Part::Point);
        sketch.rules([
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
            Rule::Distance(origin, right, Along::X, side),
            Rule::Distance(origin, front, Along::Y, side),
        ]);
        Ok((sketch, hub))
    }

    /// What a level plane cuts out of the thread: an arc over the crest, one over the root, and
    /// flanks that come closer to the axis evenly with each angle
    fn thread_outline(&mut self, stand: &Stand<'_>, section: &Section) -> Result<Sketch> {
        let name = stand.name;
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, name)?;
        let ahead = section.phase.to_radians();
        let (sin, cos) = feruscad_kernel::trig::sin_cos(ahead);
        let outer = Shift::of(Expr::Size(section.outer))?;
        let way = stand.laid.offset([outer.times(cos)?, outer.times(sin)?])?;
        let by = [way[0].mm(&self.recipe)?, way[1].mm(&self.recipe)?];
        let [x, y] = sketch.place(hub);
        let tip = sketch.point(x + by[0], y + by[1]);
        let label = format!("{name}_crest");
        self.pinned(
            &mut sketch,
            Part::Point(hub),
            tip,
            [&way[0], &way[1]],
            &label,
        )?;
        let axis = sketch.guide(Curve::Line {
            start: hub,
            end: tip,
        });
        let ahead = feruscad_kernel::trig::atan2(by[1], by[0]);

        let mut sides = [Vec::new(), Vec::new()];
        for step in 0..=2 * ARCS {
            let part = step as f64 / (2 * ARCS) as f64;
            let turn = number(0.5)? * section.crest.clone() + number(part)? * section.flank.clone();
            let turn = Expr::amount(2.0 * HALF, Kind::Angle)? * turn;
            let turn = self.generated(turn, &format!("{name}_flank_angle_{step}"))?;
            let radius = match step {
                0 => section.outer,
                _ if step == 2 * ARCS => section.inner,
                _ => {
                    let radius =
                        Expr::Size(section.outer) - number(part)? * Expr::Size(section.depth);
                    self.generated(radius, &format!("{name}_flank_radius_{step}"))?
                }
            };
            let angle = self.recipe.angle(turn)?.to_radians();
            let far = self.recipe.length(radius)?.mm();
            for (side, is_ahead) in sides.iter_mut().zip([true, false]) {
                let own = if is_ahead {
                    ahead + angle
                } else {
                    ahead - angle
                };
                let (sin, cos) = feruscad_kernel::trig::sin_cos(own);
                let at = sketch.point(far.mul_add(cos, x), far.mul_add(sin, y));
                let ray = sketch.guide(Curve::Line {
                    start: hub,
                    end: at,
                });
                let [from, to] = if is_ahead { [axis, ray] } else { [ray, axis] };
                sketch.rules([Rule::Angle(from, to, turn)]);
                // the arcs around the axis hold the ends of the other side
                if is_ahead || !(step == 0 || step == 2 * ARCS) {
                    let ends = [hub, at].map(Part::Point);
                    sketch.rules([Rule::Distance(ends[0], ends[1], Along::Shortest, radius)]);
                }
                side.push(at);
            }
        }
        let [ahead, behind] = sides;
        for side in [&ahead, &behind] {
            for start in (0..2 * ARCS).step_by(2) {
                arc_through(&mut sketch, [side[start], side[start + 1], side[start + 2]])?;
            }
        }
        for (start, end) in [(behind[0], ahead[0]), (ahead[2 * ARCS], behind[2 * ARCS])] {
            sketch.curve(Curve::Arc {
                center: hub,
                start,
                end,
            });
        }
        Ok(sketch)
    }

    /// Keeps what is in two cones that each reach the root at one end. Both go on past the ends, so
    /// that only the sweep makes the flat faces there
    fn sloped(&mut self, stand: &Stand<'_>, body: BodyId, section: &Section) -> Result<()> {
        let name = stand.name;
        let inner = Expr::Size(section.inner);
        let half = number(0.5)? * inner.clone();
        let room = Expr::amount(ROOM, Kind::Length)?;
        let tall = Expr::Size(stand.tall);
        let start = stand.low.minus(&Shift::of(half.clone())?)?;
        let start = self.level(&start)?;
        let reach = tall.clone() + inner.clone();
        let reach = self.generated(reach, &format!("{name}_slope_reach"))?;
        let wide = tall + number(1.5)? * inner + room.clone();
        let low = half + room;
        for (radius, label, lean) in [(low, "low", SLOPE), (wide, "high", -SLOPE)] {
            let radius = self.generated(radius, &format!("{name}_{label}_slope"))?;
            self.cone(
                stand,
                body,
                (start.clone(), reach, lean),
                radius,
                Boolean::Common,
            )?;
        }
        Ok(())
    }

    /// Adds a cone at each end that is a little wider there than the crest
    fn widened(
        &mut self,
        stand: &Stand<'_>,
        body: BodyId,
        section: &Section,
        past: &Shift,
    ) -> Result<()> {
        let name = stand.name;
        let past = past.formula().cloned().ok_or_eyre("a pitch is 0")?;
        let room = Expr::amount(ROOM, Kind::Length)?;
        let deep = Expr::Size(section.depth) + past.clone() + room.clone() + room.clone();
        let deep = self.generated(deep, &format!("{name}_mouth_depth"))?;
        let wide = Expr::Size(section.outer) + past + room.clone();
        let wide = self.generated(wide, &format!("{name}_mouth_radius"))?;
        let low = self.level(&stand.low)?;
        let narrow = Expr::Size(section.inner) - room;
        let narrow = self.generated(narrow, &format!("{name}_mouth_core"))?;
        let far = Shift::of(Expr::Size(stand.tall) - Expr::Size(deep))?;
        let high = self.level(&stand.low.plus(&far)?)?;
        for (start, radius, lean) in [(low, wide, -SLOPE), (high, narrow, SLOPE)] {
            self.cone(stand, body, (start, deep, lean), radius, Boolean::Join)?;
        }
        Ok(())
    }

    fn cone(
        &mut self,
        stand: &Stand<'_>,
        body: BodyId,
        (start, tall, lean): (Option<Stated>, SizeId, f64),
        radius: SizeId,
        op: Boolean,
    ) -> Result<()> {
        let mut sketch = Sketch::default();
        let hub = self.hub(&mut sketch, &stand.laid, stand.name)?;
        self.ringed(&mut sketch, hub, radius, Sketch::curve)?;
        let sketch = self.recipe.sketch(sketch)?;
        let slope = Expr::amount(lean.abs(), Kind::Angle)?;
        let slope = if lean < 0.0 { slope.negated() } else { slope };
        let slope = self.recipe.stated(slope, Kind::Angle)?;
        self.recipe
            .raised(body, sketch, (start, tall, Some(slope)), op)
    }

    /// Refuses a face that the sweep of a thread makes, other than its two ends
    ///
    /// No reference file shows how Fusion tells the walls of a sweep of several arcs apart
    pub(super) fn refuse_thread_wall(&self, face: &FaceName) -> Result<()> {
        let is_end = matches!(face.selection(), FacePart::Start | FacePart::End);
        let name = face.feature_name();
        ensure!(
            is_end || !self.threads.iter().any(|own| own.as_str() == name),
            "a step refers to a wall of the thread {name}, and Fusion was not seen to name such walls yet"
        );
        Ok(())
    }

    fn noted_thread(&mut self, name: &Key) {
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "thread_form",
                Origin::Generated,
                Outcome::Approximated,
                "flanks_as_arcs",
            )
            .detail(format!(
                "Arcs follow the flanks in the section of the thread. The thread is within {FIT} mm of the source now"
            )),
        );
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "thread_form",
                Origin::Inferred,
                Outcome::Translated,
                "twist_direction",
            )
            .detail(
                "A twist above 0 turns counterclockwise as seen from the end of the path. Autodesk Fusion 2707.1.38 kept the hand of right-handed and left-handed threads and worms when it computed them again",
            ),
        );
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "thread_form",
                Origin::Inferred,
                Outcome::Translated,
                "stored_flanks",
            )
            .detail(
                "The flanks are stored as free-form faces in the form that reference files have. Autodesk Fusion 2707.1.38 showed them on opening files with threads and worms, and made them again after edits of the sizes",
            ),
        );
    }
}
