//! Writes a loft between parallel sketches as one step for each two neighbors
//!
//! The walls of the source are straight between neighbors. Fusion bends a loft through more than two
//! regions, and no reference file shows a flag against that, so each step has two of them. The first
//! one cuts its form out of a block that always holds it, as only an extrusion or a revolution makes a
//! body here, and the others join theirs

use std::collections::BTreeSet;

use eyre::{OptionExt, Result, bail, ensure};
use feruscad_files::parametric::{
    Boolean, Formula, Key, Origin as SourceOrigin, PlannedLoop, PlannedProfile2d, PlannedSection,
    PlannedSegment2d, PlannedSketch, SketchState,
};
use feruscad_kernel::{FaceName, Placement};

use super::super::formula::{Function, Kind};
use super::super::recipe::{BodyId, Curve, Part, Recipe, Rule, Sketch, SketchId};
use super::body::Chain;
use super::grow::{Drawn, Grown};
use super::outline::plain;
use super::place::{Extent, Extents, Frame, LEANS, Laid, Shift, Span};
use super::turned::laying;
use super::{Outline, SPECK, Translation};
use crate::{Origin, Outcome};

/// The most sections of a loft
const MOST_SECTIONS: usize = 64;

/// The most edges of one section
const MOST_EDGES: usize = 512;

/// The most edges of a section whose corners follow parameters. Each corner then has formulas of its
/// own, and the block around the first span needs one over all of them
const MOST_DRIVEN: usize = 256;

/// The most edges of all sections together. This many over 64 sections make a file of 28 MB, and the
/// reader of this crate refuses one with half as many again
const MOST_IN_ALL: usize = 2048;

/// The most edges of all sections together where parameters move corners. Each such corner needs
/// helping points, and the reader of this crate refuses a file with a quarter more of them over 64
/// sections
const MOST_IN_ALL_DRIVEN: usize = 1536;

/// How far the block goes beyond the sections on each side, in mm
const ROOM: f64 = 1.0;

const NO_AXIS: &str =
    "the circles of a loft are not around one axis for all sizes, so its walls have no exact form";

/// How far a sketch goes along x and y
type Breadth = [Option<Span>; 2];

/// A section with its plane in the file
struct Floor {
    sketch: SketchId,
    level: Shift,
    breadth: Breadth,
}

/// Fails for a loft that is too large or has sections that are no single outline
pub(super) fn supported(sections: &[PlannedSection]) -> Result<()> {
    ensure!(
        sections.len() <= MOST_SECTIONS,
        "a loft has {} sections, and at most {MOST_SECTIONS} are supported",
        sections.len()
    );
    let mut first = None;
    let mut all = 0;
    for (number, section) in (1..).zip(sections) {
        ensure!(
            section.sketch.holes().is_empty(),
            "section {number} of the loft has a hole, which is unsupported"
        );
        match plain(section.sketch.outline()) {
            PlannedLoop::Polygon(points) | PlannedLoop::UnorientedPolygon(points) => {
                all += points.len();
                check_edges(number, points.len(), all, &mut first)?;
            }
            // the path can end where it starts or need one more edge, which the drawing shows
            PlannedLoop::Profile2d(own) => {
                if let PlannedProfile2d::Path { segments, .. } = &**own {
                    check_count(number, segments.len())?;
                }
            }
            PlannedLoop::Circle { .. } | PlannedLoop::RoundedRectangle { .. } => {}
        }
    }
    Ok(())
}

fn check_count(number: usize, own: usize) -> Result<()> {
    ensure!(
        own <= MOST_EDGES,
        "section {number} of the loft has {own} edges, and at most {MOST_EDGES} are supported"
    );
    Ok(())
}

/// Fails for a section with too many edges, or with others than the first one has
fn check_edges(number: usize, own: usize, all: usize, first: &mut Option<usize>) -> Result<()> {
    check_count(number, own)?;
    ensure!(
        all <= MOST_IN_ALL,
        "the sections of the loft have more than {MOST_IN_ALL} edges together, which is unsupported"
    );
    let wanted = *first.get_or_insert(own);
    ensure!(
        own == wanted,
        "section {number} of the loft has {own} edges and the first one has {wanted}, and each edge needs one of its own in the next section"
    );
    Ok(())
}

impl<'a> Chain<'a> {
    /// The sections of a step with their solved points, which the rebuild lists one after the other
    fn sections(&self, step: &'a Key, sections: &'a [PlannedSection]) -> Result<Vec<Drawn<'a>>> {
        let states = self
            .built()
            .sketches
            .iter()
            .filter(|own| own.feature == *step);
        let states: Vec<_> = states.collect();
        ensure!(
            states.len() == sections.len(),
            "{} of {} sections of a loft were solved",
            states.len(),
            sections.len()
        );
        let drawn = sections.iter().zip(states).map(|(section, state)| Drawn {
            source: step,
            step,
            state,
            sketch: &section.sketch,
        });
        Ok(drawn.collect())
    }
}

impl<'a> Translation<'a> {
    /// A body with straight walls from section to section
    pub(super) fn lofted(
        &mut self,
        chain: &Chain<'a>,
        name: &'a Key,
        sections: &'a [PlannedSection],
        beside: Frame,
    ) -> Result<Grown> {
        supported(sections)?;
        let solved = chain.sections(name, sections)?;
        let states: Vec<&SketchState> = solved.iter().map(|own| own.state).collect();
        let (frame, planes) = self.stacked(sections, &states, beside)?;
        let mut floors = Vec::new();
        let mut middle = None;
        let (mut edges, mut all, mut is_driven) = (None, 0, false);
        for (number, ((section, own), laid)) in (1..).zip(sections.iter().zip(&solved).zip(&planes))
        {
            let step: Key = format!("{name}_section_{number}").parse()?;
            let drawn = Drawn {
                step: &step,
                ..*own
            };
            self.check_sides(number, &section.sketch)?;
            let sketch = self.drawing(drawn, laid, &Outline::AsPlanned)?.sketch;
            let own = edges_of(number, &sketch)?;
            all += own;
            check_edges(number, own, all, &mut edges)?;
            if let PlannedLoop::Circle { center, .. } = plain(section.sketch.outline()) {
                // the engine divides the rim between two cones in another way for each of them
                ensure!(
                    sections.len() == 2,
                    "a loft goes through more than two circles, which is unsupported"
                );
                let own = self.stated_place(drawn, laid, center)?;
                let own = own.ok_or_eyre(NO_AXIS)?;
                let [x, y] = middle.get_or_insert_with(|| own.clone());
                ensure!(x.is_always(&own[0])? && y.is_always(&own[1])?, NO_AXIS);
            }
            let moves = follows_sizes(&sketch, &self.recipe);
            is_driven |= moves;
            ensure!(
                own <= MOST_DRIVEN || !moves,
                "section {number} of the loft has {own} edges that follow parameters, and at most {MOST_DRIVEN} are supported"
            );
            ensure!(
                all <= MOST_IN_ALL_DRIVEN || !is_driven,
                "parameters move corners of the loft and its sections have more than {MOST_IN_ALL_DRIVEN} edges together, which is unsupported"
            );
            let level = laid.level.formula().cloned();
            let level = level.map(|own| self.stated(own, Kind::Length, "level"));
            floors.push(Floor {
                sketch: self.recipe.sketch_at(sketch, level.transpose()?)?,
                level: laid.level.clone(),
                breadth: self.breadth(drawn, laid)?,
            });
        }
        self.filled(name, &floors, frame)
    }

    /// Joins the solids between all neighbors
    fn filled(&mut self, name: &Key, floors: &[Floor], frame: Frame) -> Result<Grown> {
        let [first, .., last] = floors else {
            bail!("a loft needs two sections");
        };
        self.check_order(name, floors)?;
        let body = self.around(name, &floors[..2])?;
        for (index, pair) in floors.windows(2).enumerate() {
            let op = if index == 0 {
                Boolean::Common
            } else {
                Boolean::Join
            };
            let ends = [pair[0].sketch, pair[1].sketch];
            self.recipe.lofted(body, ends, op)?;
        }
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "feature",
                Origin::Generated,
                Outcome::Translated,
                "loft_between_neighbors",
            )
            .detail("Each two neighboring sections have a loft of their own, the first one within a block, so that all walls stay straight"),
        );
        self.assumptions.push(
            super::super::evidence(
                name.as_str(),
                "edges",
                Origin::Inferred,
                Outcome::Translated,
                "loft_edge_order",
            )
            .detail("The walls join the edges that fit best with the sizes of now. Fusion finds them itself when it computes the loft again, and an edit that turns a section by half an edge or more can join others"),
        );
        let own = FaceName::feature(name.as_str());
        let [x, y] = [0, 1].map(|axis| self.widest(floors, axis));
        let z = Span::around(&[first.level.clone(), last.level.clone()], &self.recipe)?;
        Ok(Grown::new(
            body,
            frame,
            vec![
                (own.start(), first.level.clone()),
                (own.end(), last.level.clone()),
            ],
            Extents::of(Extent([x?, y?, z])),
            Vec::new(),
        ))
    }

    /// Fails unless each section lies beyond the one before, as the lofts would otherwise fill what
    /// the source leaves open
    fn check_order(&mut self, name: &Key, floors: &[Floor]) -> Result<()> {
        let levels = floors.iter().map(|own| own.level.mm(&self.recipe));
        let levels = levels.collect::<Result<Vec<_>>>()?;
        let steps: Vec<f64> = levels.windows(2).map(|pair| pair[1] - pair[0]).collect();
        let is_onward = |way: f64| steps.iter().all(|step| step * way > SPECK);
        ensure!(
            is_onward(1.0) || is_onward(-1.0),
            "the sections of a loft do not lie one behind the other, which is unsupported"
        );
        let mut is_sure = true;
        for pair in floors.windows(2) {
            let step = pair[1].level.minus(&pair[0].level)?;
            is_sure &= step
                .formula()
                .is_none_or(|own| self.recipe.sided(own).is_some());
        }
        if !is_sure {
            self.assumptions.push(
                super::super::evidence(
                    name.as_str(),
                    "sections",
                    Origin::Inferred,
                    Outcome::Translated,
                    "loft_section_order",
                )
                .detail("Nothing in the source keeps each section on its side of the one before, and the loft only holds there"),
            );
        }
        Ok(())
    }

    /// The first turn that has all sections level in the file, and where they lie then
    fn stacked(
        &mut self,
        sections: &[PlannedSection],
        states: &[&SketchState],
        beside: Frame,
    ) -> Result<(Frame, Vec<Laid>)> {
        let plane = states.first().ok_or_eyre("a loft has no section")?.plane;
        let normal = plane.normal().vector();
        let mut origins = Vec::new();
        for (number, (section, state)) in (1..).zip(sections.iter().zip(states)) {
            let own = state.plane.normal();
            ensure!(
                normal.cross(own.vector()).len() < LEANS,
                "section {number} of the loft is not parallel to the first one, which is unsupported"
            );
            origins.push(self.origin(&section.on, own)?);
        }
        for turn in [beside.turn, Placement::STILL, laying(plane)?] {
            let frame = Frame {
                driven: beside.driven.clone(),
                turn,
            };
            let mut planes = Vec::new();
            for (state, origin) in states.iter().zip(&origins) {
                let at = frame.place(origin)?;
                planes.extend(Laid::new(state.plane, &frame, at, &self.recipe)?);
            }
            if planes.len() == states.len() {
                return Ok((frame, planes));
            }
        }
        bail!(
            "the axes of the planes of a loft do not run along each other, or a rotation that follows parameters tilts them"
        )
    }

    /// Fails for a section that has other sides than straight ones and is no circle, or too many
    fn check_sides(&self, number: usize, sketch: &PlannedSketch) -> Result<()> {
        let is_straight = match plain(sketch.outline()) {
            PlannedLoop::Polygon(_)
            | PlannedLoop::UnorientedPolygon(_)
            | PlannedLoop::Circle { .. } => true,
            PlannedLoop::RoundedRectangle { radius, .. } => {
                radius.is_fixed() && self.value(radius)?.abs() < SPECK
            }
            PlannedLoop::Profile2d(own) => match &**own {
                PlannedProfile2d::Path { segments, .. } => {
                    let mut all = segments.iter();
                    all.all(|own| matches!(own, PlannedSegment2d::LineTo { .. }))
                }
                PlannedProfile2d::RegularPolygon { sides, .. } => {
                    let sides = self.value(sides)?;
                    ensure!(
                        sides < MOST_EDGES as f64 + 0.5,
                        "section {number} of the loft has {sides} edges, and at most {MOST_EDGES} are supported"
                    );
                    true
                }
                _ => false,
            },
        };
        ensure!(
            is_straight,
            "section {number} of the loft is neither a circle nor a loop of straight sides, which is unsupported"
        );
        Ok(())
    }

    /// How far a section goes along x and y of the file, where it states that
    fn breadth(&mut self, drawn: Drawn<'_>, laid: &Laid) -> Result<Breadth> {
        let PlannedLoop::Profile2d(own) = plain(drawn.sketch.outline()) else {
            return self.outline_extent(drawn, laid);
        };
        match &**own {
            PlannedProfile2d::RegularPolygon { center, radius, .. } => {
                let [x, y] = self.in_file(laid, center.each_ref())?;
                let radius = self.shift(radius)?;
                let far = radius.formula().cloned();
                let far = far.map(|own| Shift::of(own.through(Function::Abs)));
                let far = far.transpose()?.unwrap_or_default();
                Ok([Some(Span::beside(&x, &far)?), Some(Span::beside(&y, &far)?)])
            }
            PlannedProfile2d::Path {
                start, segments, ..
            } => {
                let mut stops: Vec<[&Formula; 2]> = vec![start.each_ref()];
                stops.extend(segments.iter().map(|own| match own {
                    PlannedSegment2d::LineTo { x, y } | PlannedSegment2d::ArcTo { x, y, .. } => {
                        [x, y]
                    }
                }));
                let mut places = [Vec::new(), Vec::new()];
                for stop in stops {
                    let [x, y] = self.in_file(laid, stop)?;
                    places[0].push(x);
                    places[1].push(y);
                }
                let [x, y] = places.map(|own| Span::around(&own, &self.recipe));
                Ok([x?, y?])
            }
            _ => Ok([None, None]),
        }
    }

    /// The way along an axis that holds some sections, or nothing if one does not state its own
    fn widest(&self, floors: &[Floor], axis: usize) -> Result<Option<Span>> {
        let mut ends = Vec::new();
        for floor in floors {
            let Some(own) = &floor.breadth[axis] else {
                return Ok(None);
            };
            ends.extend([own.low.clone(), own.high.clone()]);
        }
        Span::around(&ends, &self.recipe)
    }

    /// An upright block that holds two sections and all between them whatever the sizes are
    fn around(&mut self, name: &Key, floors: &[Floor]) -> Result<BodyId> {
        const UNKNOWN: &str = "parameters drive the first two sections of a loft, whose rules do not state how far they go along x and y";
        let x = self.widest(floors, 0)?.ok_or_eyre(UNKNOWN)?;
        let y = self.widest(floors, 1)?.ok_or_eyre(UNKNOWN)?;
        let levels: Vec<Shift> = floors.iter().map(|own| own.level.clone()).collect();
        let z = Span::around(&levels, &self.recipe)?.ok_or_eyre(UNKNOWN)?;
        let room = Shift::fixed(ROOM)?;
        let mut sketch = Sketch::default();
        let mut corners = Vec::new();
        for (end, at) in [
            ("low", [x.low.minus(&room)?, y.low.minus(&room)?]),
            ("high", [x.high.plus(&room)?, y.high.plus(&room)?]),
        ] {
            let [left, front] = [at[0].mm(&self.recipe)?, at[1].mm(&self.recipe)?];
            let point = sketch.point(left, front);
            let label = format!("{name}_block_{end}");
            self.pinned(&mut sketch, Part::Origin, point, at.each_ref(), &label)?;
            corners.push(point);
        }
        let [a, c] = corners[..] else {
            bail!("a block has two opposite corners");
        };
        let ([left, front], [right, back]) = (sketch.place(a), sketch.place(c));
        let b = sketch.point(right, front);
        let d = sketch.point(left, back);
        let [ab, bc, cd, da] = sketch.polygon([a, b, c, d]);
        sketch.rules([
            Rule::Horizontal(ab),
            Rule::Vertical(bc),
            Rule::Horizontal(cd),
            Rule::Vertical(da),
        ]);
        let start = z.low.minus(&room)?.formula().cloned();
        let start = start.map(|own| self.stated(own, Kind::Length, "level"));
        let tall = z.high.minus(&z.low)?.plus(&room.times(2.0)?)?;
        let tall = tall.formula().cloned().ok_or_eyre("a block has a height")?;
        let tall = self.generated(tall, &format!("{name}_block_height"))?;
        let drawn = self.recipe.sketch(sketch)?;
        self.recipe.extrude(drawn, start.transpose()?, tall)
    }
}

/// Whether a size of the source moves anything in a sketch. Sizes that only the file has can follow
/// others
fn follows_sizes(sketch: &Sketch, recipe: &Recipe) -> bool {
    let mut left: Vec<_> = sketch.all_rules().iter().filter_map(Rule::size).collect();
    let mut seen = BTreeSet::new();
    while let Some(size) = left.pop() {
        let own = recipe.named(size);
        if own.origin() != SourceOrigin::Generated {
            return true;
        }
        if seen.insert(size) {
            left.extend(own.formula().sizes());
        }
    }
    false
}

/// How many sides a section has. A circle has one
fn edges_of(number: usize, sketch: &Sketch) -> Result<usize> {
    let sides = sketch.curves().filter(|(id, _)| !sketch.is_guide(*id));
    let sides: Vec<Curve> = sides.map(|(_, curve)| curve).collect();
    ensure!(!sides.is_empty(), "section {number} of the loft is empty");
    Ok(sides.len())
}
