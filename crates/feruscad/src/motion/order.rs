//! The order in which parts go together, as something that a design has to hold

use std::sync::Arc;

mod tool;

use feruscad_kernel::{self as kernel, Motion as Sweep, MotionError, PartMove};
use feruscad_units::Length;

use super::play::is_pressed;
use super::rough;
use crate::digest::{Digested, Digester};
use crate::fault::{Fault, FaultCode, Result};
use crate::group::RigidGroup;
use crate::name::Name;
use crate::part::Part;
use crate::place::Direction;
use crate::report::{Answer, AnswerKey, Basis, Detail, Subject, Verdict};
use crate::require::{PartFit, Requirement};
use crate::text::{tidy, way_text};

/// How deep a part may go into one that it slides along, in mm. The facets of round faces that touch
/// reach into each other by about half as much
const DEEP: f64 = 0.02;

/// How much deeper than in its place a pressed part may be on the way there, as a share. A ball in
/// what two parts share is found to within a tenth
const PRESSED: f64 = 1.25;

/// A stop that shows this soon after the first contact began there, in mm. After a longer way the
/// part slid along the other one first
const HEAD_ON: f64 = 0.1;

/// One part that goes into its place in an [`AssemblyOrder`]
///
/// It starts `distance` before its place, and goes straight along `approach_direction` until it is
/// there. A lid that comes from above has the approach direction `-Direction::Z`
#[derive(Clone, Debug, PartialEq)]
pub struct InsertStep {
    part_name: Name,
    approach_direction: Direction,
    distance: Length,
    tool: Option<Box<tool::Tool>>,
}

/// The order in which the parts of a design go together, one after the other
///
/// The base is there from the start. Each step then slides one part into its place, while all parts
/// that are there already stay where they are. The design proves for the whole way of each step that
/// the part hits none of them, so nothing slips through a thin wall. Parts may slide along each other,
/// and two that a [`press`](PartFit::press) fit holds may be as deep in each other as they are in the
/// end
///
/// ```
/// # use feruscad::{AssemblyOrder, Direction, InsertStep, Part, Point3, Requirement, Solid, mm};
/// # let slab = |z| Solid::block(mm(20.0), mm(20.0), mm(4.0), Point3::new(mm(0.0), mm(0.0), mm(z)));
/// # let part = |name, z| Part::new(name, &slab(z)?);
/// # let (base, inner, lid) = (part("base", 0.0)?, part("inner", 4.0)?, part("lid", 8.0)?);
/// let down = |part| InsertStep::new(part, -Direction::Z, mm(30.0));
/// let order = AssemblyOrder::new(&[&base], vec![down(&inner)?, down(&lid)?])?;
/// let rule: Requirement = order.into();
/// # assert_eq!(rule.part(), None);
/// # Ok::<(), feruscad::Fault>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct AssemblyOrder {
    base: Vec<Name>,
    steps: Vec<InsertStep>,
    removal: Option<Vec<usize>>,
}

/// A part of the design with its solid in its place
#[derive(Clone)]
struct Placed<'a> {
    name: &'a Name,
    solid: Arc<kernel::Solid>,
}

/// A portion of the moving part with one penetration limit against an obstacle
struct Region {
    solid: Arc<kernel::Solid>,
    deep: f64,
}

/// What a step ran into
struct Blocked<'a> {
    by: &'a Name,
    /// Signed distance from the seat, negative during insertion and positive during removal
    at: f64,
    place: kernel::V3,
}

enum Stroke {
    Insert { start: f64, end: f64 },
    Remove { distance: f64 },
}

/// Why nobody knows whether a step works
enum Missed {
    Motion(MotionError),
    Part(Fault),
}

impl From<MotionError> for Missed {
    fn from(e: MotionError) -> Self {
        Self::Motion(e)
    }
}

impl From<Fault> for Missed {
    fn from(e: Fault) -> Self {
        Self::Part(e)
    }
}

impl InsertStep {
    /// Slides a part into its place from `distance` before it, the way that `approach_direction`
    /// points
    pub fn new(part: &Part, approach_direction: Direction, distance: Length) -> Result<Self> {
        let is_distance = distance.in_mm() > 0.0 && distance.in_mm() <= kernel::REACH;
        if !is_distance {
            let reason = "a part comes from more than 0 mm and at most 1 km away";
            return Err(bad(FaultCode::OutOfRange, part.name(), reason));
        }
        Ok(Self {
            part_name: part.name().clone(),
            approach_direction,
            distance,
            tool: None,
        })
    }

    /// The name of the part that goes in
    pub fn part_name(&self) -> &Name {
        &self.part_name
    }

    /// The way that it goes until it is in its place
    pub fn approach_direction(&self) -> Direction {
        self.approach_direction
    }

    /// How far before its place it starts
    pub fn distance(&self) -> Length {
        self.distance
    }
}

impl AssemblyOrder {
    /// Starts from the parts in `base`, and puts in one part with each step
    ///
    /// Each part is named once, and there is a part to start from and one that goes in. The answer
    /// names the parts of the design that the order leaves out
    pub fn new(base: &[&Part], steps: Vec<InsertStep>) -> Result<Self> {
        let few = |reason| Err(Fault::new(FaultCode::BadCount, "assembly order", reason));
        if base.is_empty() {
            return few("it has no base, so the first part has nothing to go into");
        }
        if steps.is_empty() {
            return few("it has no steps, so there is nothing to put together");
        }
        let base = base.iter().map(|p| p.name().clone()).collect();
        let order = Self {
            base,
            steps,
            removal: None,
        };
        let names: Vec<&Name> = order.names().collect();
        for (i, name) in names.iter().enumerate() {
            if names[..i].contains(name) {
                let reason = "the assembly order names it twice";
                return Err(bad(FaultCode::NameTaken, name, reason));
            }
        }
        Ok(order)
    }

    /// Also requires every inserted part to come out, in the given order, leaving the base
    ///
    /// Each part follows its insertion line back until it clears all remaining parts.
    /// A tool must have room with those parts in place, too
    pub fn with_removal(mut self, parts: &[&Part]) -> Result<Self> {
        let mut removal = Vec::with_capacity(parts.len());
        for part in parts {
            let name = part.name();
            let index = self
                .steps
                .iter()
                .position(|s| s.part_name() == name)
                .ok_or_else(|| {
                    bad(
                        FaultCode::UnknownPart,
                        name,
                        "only inserted parts can come out",
                    )
                })?;
            if removal.contains(&index) {
                return Err(bad(FaultCode::NameTaken, name, "it comes out twice"));
            }
            removal.push(index);
        }
        if removal.len() != self.steps.len() {
            return Err(Fault::new(
                FaultCode::BadCount,
                "removal",
                "name each inserted part once",
            ));
        }
        self.removal = Some(removal);
        Ok(self)
    }

    /// The names of the parts that are there from the start
    pub fn base(&self) -> &[Name] {
        &self.base
    }

    /// The parts that go in, the first one first
    pub fn steps(&self) -> &[InsertStep] {
        &self.steps
    }

    /// The original insertion requirement before adding a removal order.
    pub fn insertion_only(&self) -> Self {
        Self {
            removal: None,
            ..self.clone()
        }
    }

    /// Inserted parts in their requested service order, if any.
    pub fn removal(&self) -> Option<impl Iterator<Item = &Name>> {
        self.removal
            .as_ref()
            .map(|order| order.iter().map(|&i| self.steps[i].part_name()))
    }

    fn full_strokes(&self) -> bool {
        self.removal.is_some() || self.steps.iter().any(|s| s.tool.is_some())
    }

    fn placed<'a>(&self, parts: &'a [Part]) -> Result<Vec<Placed<'a>>> {
        self.names()
            .map(|name| {
                let part = parts.iter().find(|p| p.name() == name).ok_or_else(|| {
                    bad(FaultCode::UnknownPart, name, "the design has no such part")
                })?;
                Ok(Placed {
                    name: part.name(),
                    solid: part.placed_whole()?,
                })
            })
            .collect()
    }

    pub(crate) fn short_strokes(&self, parts: &[Part]) -> Option<Vec<String>> {
        if self.full_strokes() {
            return Some(Vec::new());
        }
        let all = self.placed(parts).ok()?;
        Some(
            self.steps
                .iter()
                .enumerate()
                .filter_map(|(i, step)| {
                    let (there, coming) = all.split_at(self.base.len() + i);
                    (step.outside(&coming[0], there) > step.distance.in_mm())
                        .then(|| step.part_name.to_string())
                })
                .collect(),
        )
    }

    /// All parts that it names, in the order in which they are there
    pub(crate) fn names(&self) -> impl Iterator<Item = &Name> {
        self.base
            .iter()
            .chain(self.steps.iter().map(|s| &s.part_name))
    }

    pub(crate) fn key(&self) -> AnswerKey {
        AnswerKey {
            subject: Subject::AssemblyOrder,
            parts: self.names().cloned().collect(),
            detail: self.removal.as_ref().map(|order| {
                Detail::Removal(
                    order
                        .iter()
                        .map(|&i| self.steps[i].part_name.clone())
                        .collect(),
                )
            }),
        }
    }

    pub(crate) fn check_bound(&self, group: &RigidGroup) -> Result<()> {
        let members = group.member_names();
        if members.len() > 1 {
            for step in self.steps() {
                let name = step.part_name();
                if members.contains(&name.as_str()) {
                    let reason = format!(
                        "the insertion moves {name} alone, but rigid group {} must move together",
                        group.name()
                    );
                    return Err(bad(FaultCode::Torn, name, &reason));
                }
            }
            let in_base = |name: &str| self.base().iter().any(|part| part.as_str() == name);
            if let Some(own) = self
                .base()
                .iter()
                .find(|part| members.contains(&part.as_str()))
                && let Some(other) = members.iter().find(|name| !in_base(name))
            {
                let reason = format!(
                    "the base includes {own} without {other}, but rigid group {} must stay together",
                    group.name()
                );
                return Err(bad(FaultCode::Torn, own, &reason));
            }
        }
        Ok(())
    }

    /// The answer for a design that has all of its parts. It is about the first step that does not
    /// work, as those after it have nothing to go into
    pub(crate) fn answer(&self, parts: &[Part], fits: &[PartFit]) -> Answer {
        let is_left_out = |p: &&Part| !self.names().any(|n| n == p.name());
        let left_out: Vec<&str> = parts
            .iter()
            .filter(is_left_out)
            .map(|p| p.name().as_str())
            .collect();
        let complete = self.full_strokes();
        if complete && !left_out.is_empty() {
            return self.key().apply(Answer::new(
                Subject::AssemblyOrder,
                Verdict::NotClear,
                format!(
                    "the order leaves out possible obstacles: {}",
                    left_out.join(", ")
                ),
            ));
        }
        let mut answer = self.key().apply(self.judged(parts, fits, complete));
        if !left_out.is_empty() {
            answer.text += &format!(". Not in the order: {}", left_out.join(", "));
        }
        answer.assumptions.push(
            "each part goes straight from its start into its place, and those that are there stay where they are".into(),
        );
        if self.steps.iter().any(|s| s.tool.is_some()) {
            answer.assumptions.push(
                "each driven tool reaches its seated head in one straight stroke and turns without hands, torque or helical follow".into(),
            );
        }
        if self.removal.is_some() {
            answer.assumptions.push(
                "each removed part leaves straight out along the reverse of its approach".into(),
            );
        }
        let is_split = |p: &&Part| self.names().any(|n| n == p.name()) && !p.seams().is_empty();
        for part in parts.iter().filter(is_split) {
            answer.assumptions.push(format!(
                "the pieces of {} are together before it goes in",
                part.name()
            ));
        }
        answer
    }

    fn judged(&self, parts: &[Part], fits: &[PartFit], complete: bool) -> Answer {
        let unclear = |text: String| Answer::new(Subject::AssemblyOrder, Verdict::NotClear, text);
        let all = match self.placed(parts) {
            Ok(all) => all,
            Err(e) => return unclear(e.to_string()),
        };
        let mut starts = Vec::new();
        for (i, step) in self.steps.iter().enumerate() {
            let (there, coming) = all.split_at(self.base.len() + i);
            let coming = &coming[0];
            let (number, name) = (i + 1, &step.part_name);
            if let Some(tool) = &step.tool
                && let Err(fault) = tool.check_screw(coming, there)
            {
                return unclear(format!("step {number}, {name}: {fault}"));
            }
            let distance = if complete {
                step.outside(coming, there)
            } else {
                step.distance.in_mm()
            };
            match step.hits(
                coming,
                there,
                fits,
                Stroke::Insert {
                    start: distance,
                    end: 0.0,
                },
            ) {
                Ok(None) => {}
                Ok(Some(hit)) => {
                    let advice = if self.base.contains(hit.by)
                        && parts
                            .iter()
                            .any(|p| p.name() == hit.by && p.role() == crate::PartRole::Reference)
                    {
                        format!(
                            "It hits the fixed reference obstacle {}. Try another approach direction",
                            hit.by
                        )
                    } else {
                        format!(
                            "Put {name} in before {}, or let it come another way",
                            hit.by
                        )
                    };
                    return Answer {
                        measured: Some(Length::mm(tidy(rough(-hit.at))).into()),
                        place: Some(hit.place.into()),
                        ..Answer::new(
                            Subject::AssemblyOrder,
                            Verdict::Fails(Basis::Bounded),
                            format!(
                                "step {number} does not work: {name} goes toward {} and meets {} that far before its place. {advice}",
                                way_text(step.approach_direction.0),
                                hit.by
                            ),
                        )
                    };
                }
                Err(Missed::Motion(MotionError::Unproven { second, value, .. })) => {
                    return unclear(format!(
                        "nothing is known of step {number} from {} before the place of {name} on, as it stays too close to {second} for too long. Leave a wider gap between them",
                        Length::mm(rough(-value))
                    ));
                }
                Err(Missed::Motion(e)) => {
                    let fault = Fault::of_motion::<Length>(e, Length::ZERO);
                    return unclear(format!("step {number}, {name}: {fault}"));
                }
                Err(Missed::Part(e)) => return unclear(format!("step {number}, {name}: {e}")),
            }
            if let Some(tool) = &step.tool
                && let Some(answer) = tool.obstruction(coming, there, &format!("step {number}"))
            {
                return answer;
            }
            if !complete && let Some(told) = step.shut_in(coming, there, fits) {
                starts.push(format!("step {number}, {name} {told}"));
            }
        }
        if let Some(removal) = &self.removal {
            let mut remaining = all;
            for (i, &index) in removal.iter().enumerate() {
                let step = &self.steps[index];
                let name = step.part_name();
                let pos = remaining
                    .iter()
                    .position(|p| p.name == name)
                    .expect("each part comes out once");
                let part = remaining.remove(pos);
                let phase = format!("removal step {}", i + 1);
                if let Some(tool) = &step.tool {
                    if let Err(fault) = tool.check_stack(&remaining) {
                        return unclear(format!("{phase}, {name}: {fault}"));
                    }
                    if let Some(answer) = tool.obstruction(&part, &remaining, &phase) {
                        return answer;
                    }
                }
                let distance = step.outside(&part, &remaining);
                match step.hits(&part, &remaining, fits, Stroke::Remove { distance }) {
                    Ok(None) => {}
                    Ok(Some(hit)) => {
                        return Answer {
                            measured: Some(Length::mm(tidy(rough(hit.at))).into()),
                            place: Some(hit.place.into()),
                            ..Answer::new(
                                Subject::AssemblyOrder,
                                Verdict::Fails(Basis::Bounded),
                                format!(
                                    "{phase}, {name} cannot come out past {}. Distance is from its seat",
                                    hit.by
                                ),
                            )
                        };
                    }
                    Err(Missed::Motion(e)) => {
                        return unclear(format!(
                            "{phase}, {name}: {}",
                            Fault::of_motion::<Length>(e, Length::ZERO)
                        ));
                    }
                    Err(Missed::Part(e)) => return unclear(format!("{phase}, {name}: {e}")),
                }
            }
        }
        let count = self.steps.len();
        let steps = if count == 1 { "step" } else { "steps" };
        if starts.is_empty() {
            let mut text = format!("nothing is in the way of its {count} {steps}");
            for step in &self.steps {
                if let Some(tool) = &step.tool {
                    text += &format!(". {} for {}", tool.scope(), step.part_name);
                }
            }
            if let Some(removal) = &self.removal {
                let names = removal
                    .iter()
                    .map(|&i| self.steps[i].part_name.as_str())
                    .collect::<Vec<_>>();
                text += &format!(". Removal clear in order {}", names.join(", "));
            }
            Answer::new(Subject::AssemblyOrder, Verdict::Holds(Basis::Bounded), text)
        } else {
            let text = format!(
                "nothing is in the way of its {count} {steps} from where they start. Nobody knows how a part gets there: {}. Give it a longer distance",
                starts.join(". ")
            );
            Answer::warning(Subject::AssemblyOrder, Verdict::Holds(Basis::Bounded), text)
        }
    }
}

impl InsertStep {
    fn outside(&self, coming: &Placed<'_>, there: &[Placed<'_>]) -> f64 {
        self.distance
            .in_mm()
            .max(outside(&coming.solid, there, -self.approach_direction))
    }

    /// Why nothing is known about the way to the start, if other parts are still around it and one
    /// of them is in the way there
    fn shut_in(
        &self,
        coming: &Placed<'_>,
        there: &[Placed<'_>],
        fits: &[PartFit],
    ) -> Option<String> {
        let (start, out) = (self.distance.in_mm(), self.outside(coming, there));
        if out <= start {
            return None;
        }
        let begins = format!("begins only {} before its place", self.distance);
        match self.hits(
            coming,
            there,
            fits,
            Stroke::Insert {
                start: out,
                end: start,
            },
        ) {
            Ok(None) => None,
            Ok(Some(hit)) => Some(format!("{begins}, and {} is in the way there", hit.by)),
            Err(_) => Some(format!("{begins}, between parts that are there already")),
        }
    }

    /// The parts of the moving solid that have different penetration limits
    fn regions(
        &self,
        coming: &Placed<'_>,
        other: &Placed<'_>,
        fits: &[PartFit],
    ) -> Result<impl Iterator<Item = Region>> {
        let normal = |solid| Region { solid, deep: DEEP };
        let pressed = |solid: Arc<kernel::Solid>| Region {
            deep: depth_in_place(&solid, &other.solid),
            solid,
        };
        let (first, thread) = match (&self.tool, is_pressed(fits, [coming.name, other.name])) {
            (_, false) => (normal(Arc::clone(&coming.solid)), None),
            (None, true) => (pressed(Arc::clone(&coming.solid)), None),
            (Some(tool), true) => {
                let [head, thread] = tool.split_thread(coming, other)?;
                (normal(Arc::new(head)), Some(pressed(Arc::new(thread))))
            }
        };
        Ok(std::iter::once(first).chain(thread))
    }

    /// Search forward in travel order so an early obstacle takes precedence over later ones
    fn hits<'a>(
        &self,
        coming: &Placed<'_>,
        there: &'a [Placed<'_>],
        fits: &[PartFit],
        stroke: Stroke,
    ) -> std::result::Result<Option<Blocked<'a>>, Missed> {
        let (along, from, to) = match stroke {
            Stroke::Insert { start, end } => (self.approach_direction, -start, -end),
            Stroke::Remove { distance } => (-self.approach_direction, 0.0, distance),
        };
        let slide = PartMove::Slide {
            along: along.0,
            ratio: 1.0,
        };
        let name = coming.name.as_str();
        let mut first: Option<Blocked<'_>> = None;
        let mut unproven: Option<(f64, MotionError)> = None;
        for other in there {
            for Region { solid, deep } in self.regions(coming, other, fits)? {
                // a later pair only matters where it is in the way sooner. That can show up to `HEAD_ON` after the first
                // contact of the pair before it, as a sink counts from the contact that began it
                let known = first.as_ref().map(|f| f.at);
                if known.is_some_and(|at| at <= from) {
                    break;
                }
                let until = known.map_or(to, |at| to.min(at + HEAD_ON));
                let by = other.name.as_str();
                let sweep = Sweep::new(from, until)?
                    .with_part(name, solid, &[slide])?
                    .with_part(by, Arc::clone(&other.solid), &[])?;
                let sink = match sweep.sinks(name, by, deep) {
                    // Another part may still block the way before the proof runs out.
                    Err(error @ MotionError::Unproven { value, .. }) => {
                        if unproven.as_ref().is_none_or(|(at, _)| value < *at) {
                            unproven = Some((value, error));
                        }
                        continue;
                    }
                    sink => sink?,
                };
                let Some(sink) = sink else { continue };
                // the sink shows a little after the contact that begins it
                let contact = sweep
                    .collisions()
                    .ok()
                    .and_then(|all| all.into_iter().next());
                let hit = contact
                    .filter(|c| (0.0..=HEAD_ON).contains(&(sink.value - c.value)))
                    .unwrap_or(sink);
                if known.is_none_or(|at| hit.value < at) {
                    first = Some(Blocked {
                        by: other.name,
                        at: hit.value,
                        place: hit.place,
                    });
                }
            }
        }
        if let Some((value, error)) = unproven
            && first.as_ref().is_none_or(|hit| value < hit.at)
        {
            return Err(error.into());
        }
        Ok(first)
    }
}

fn outside(solid: &kernel::Solid, there: &[Placed<'_>], back: Direction) -> f64 {
    let along = |p: &kernel::V3| p.dot(back.0.vector());
    let low = solid
        .points()
        .iter()
        .map(along)
        .fold(f64::INFINITY, f64::min);
    let points = there.iter().flat_map(|p| p.solid.points());
    let high = points.map(along).fold(f64::NEG_INFINITY, f64::max);
    high - low
}

/// How deep two pressed parts may be in each other on the way, by how deep they are in the end
fn depth_in_place(one: &kernel::Solid, other: &kernel::Solid) -> f64 {
    let shared = one.intersect(other).ok();
    let ball = shared.and_then(|s| s.widest_ball_within(f64::INFINITY));
    ball.map_or(DEEP, |b| {
        (2.0 * b.radius * PRESSED).clamp(DEEP, kernel::REACH)
    })
}

fn bad(code: FaultCode, name: &Name, reason: &str) -> Fault {
    Fault::new(code, format!("part {name}"), reason)
}

impl Digested for InsertStep {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            part_name,
            approach_direction,
            distance,
            tool,
        } = self;
        d.all(&[part_name, approach_direction, distance]);
        d.added("tool", tool.as_deref());
    }
}

impl Digested for AssemblyOrder {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            base,
            steps,
            removal,
        } = self;
        d.all(&[base, steps]);
        d.added("removal", removal.as_ref());
    }
}

impl From<AssemblyOrder> for Requirement {
    fn from(order: AssemblyOrder) -> Self {
        Self::of_order(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_placement_leaves_short_strokes_unknown() {
        let solid = crate::Solid::block(
            crate::mm(1.),
            crate::mm(1.),
            crate::mm(1.),
            crate::Point3::ORIGIN,
        )
        .unwrap();
        let base = Part::new("base", &solid).unwrap();
        let pin = Part::new("pin", &solid).unwrap();
        let step = InsertStep::new(&pin, Direction::Z, crate::mm(5.)).unwrap();
        let order = AssemblyOrder::new(&[&base], vec![step]).unwrap();
        assert_eq!(order.short_strokes(&[base]), None);
    }

    #[test]
    fn parts_pressed_at_the_size_of_the_world_go_no_deeper_than_the_engine_takes() {
        let cube = |side: f64| {
            let size = kernel::v3(side, side, side);
            kernel::block(size, kernel::BoxPosition::Center(kernel::v3(0.0, 0.0, 0.0))).unwrap()
        };
        let deep = |side| depth_in_place(&cube(side), &cube(side));
        assert!((deep(10.0) - 10.0 * PRESSED).abs() < 1.5);
        assert_eq!(deep(1.8 * kernel::REACH), kernel::REACH);
    }
}
