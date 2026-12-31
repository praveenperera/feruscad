//! A single order supplies the obstacles for insertion, driving and service.
use super::super::{PlannedDirection, PlannedPlane, fits::Whole, frame::FrameError};
use super::fastener::Screw;
use super::{
    Formula, Key, ModelError, PlannedBody, PlannedInstall, PlannedScrew, Rebuilt, ScrewHold,
    ScrewRules, Sized, body_sizes, solids::check_tool, text,
};
use feruscad_kernel::{self as k, Affine, Axis, Direction, Motion, PartMove, Plane, Solid, v3};
use feruscad_units::Dimension;
use std::sync::Arc;

/// Every step starts outside the projected span of the installed parts.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedProcedure {
    /// Obstacles that remain throughout.
    pub base: Vec<Key>,
    /// Insertions in order.
    pub steps: Vec<ProcedureStep>,
    /// Optional permutation of the inserted parts.
    pub removal: Option<Vec<Key>>,
}

/// One straight insertion, with optional tool access.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcedureStep {
    /// Placed part that goes in.
    pub part: Key,
    /// Minimum stroke.
    pub distance: Formula,
    /// How the part goes in.
    pub insertion: Insertion,
}

/// A driven part moves along the installation axis.
#[derive(Clone, Debug, PartialEq)]
pub enum Insertion {
    /// Slide along this direction.
    Slide {
        /// Insertion direction.
        way: PlannedDirection,
        /// Parts allowing the final overlap during insertion or removal.
        pressed: Vec<Key>,
    },
    /// Insert and drive a modeled fastener.
    Driven(Box<PlannedDriver>),
}

/// Access at a particular step. The order alone determines the obstacles.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedDriver {
    /// Installation without an independent list of obstacles.
    pub install: DriverInstall,
    /// Additional handle sweep.
    pub handle: Option<PlannedHandle>,
}

/// A procedure supplies all obstacles from the order itself.
#[derive(Clone, Debug, PartialEq)]
pub struct DriverInstall {
    /// Modeled fastener.
    pub screw: PlannedScrew,
    /// Head position.
    pub at: [Formula; 3],
    /// Installation axis.
    pub into: PlannedDirection,
    /// Parts from the seat through the thread owner.
    pub stack: Vec<Key>,
    /// How the screw meets the last part.
    pub engagement: Engagement,
    /// Installation limits.
    pub rules: ScrewRules,
}

/// Only a direct thread in plastic, metal or wood can allow overlap.
#[derive(Clone, Debug, PartialEq)]
pub enum Engagement {
    /// No overlap allowance.
    Clear(ScrewHold),
    /// Direct fit in plastic.
    Plastic,
    /// Direct fit in wood.
    Wood,
    /// Direct fit in metal.
    Metal,
}

impl Engagement {
    /// Apply an explicit press fit to a compatible thread owner.
    pub fn engage(&mut self) -> Result<(), &'static str> {
        *self = match self {
            Self::Clear(ScrewHold::Plastic) | Self::Plastic => Self::Plastic,
            Self::Clear(ScrewHold::Wood) | Self::Wood => Self::Wood,
            Self::Clear(ScrewHold::Metal) | Self::Metal => Self::Metal,
            _ => return Err("the stack has no direct thread fit"),
        };
        Ok(())
    }

    /// Whether the thread may overlap the last stack part.
    pub fn threaded(&self) -> bool {
        !matches!(self, Self::Clear(_))
    }
}

impl DriverInstall {
    /// The corresponding standalone installation, without extra obstacles.
    pub fn standalone(&self) -> PlannedInstall {
        PlannedInstall {
            screw: self.screw.clone(),
            at: self.at.clone(),
            into: self.into.clone(),
            stack: self.stack.clone(),
            around: Vec::new(),
            rules: self.rules.clone(),
            hold: match &self.engagement {
                Engagement::Clear(hold) => hold.clone(),
                Engagement::Plastic => ScrewHold::Plastic,
                Engagement::Wood => ScrewHold::Wood,
                Engagement::Metal => ScrewHold::Metal,
            },
        }
    }

    fn sizes(&self) -> Vec<Sized<'_>> {
        let hold = match &self.engagement {
            Engagement::Clear(h) => Some(h),
            _ => None,
        };
        PlannedInstall::sizes_of(&self.screw, &self.at, &self.into, hold, &self.rules)
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let hold = match &mut self.engagement {
            Engagement::Clear(h) => Some(h),
            _ => None,
        };
        PlannedInstall::formulas_mut_of(
            &mut self.screw,
            &mut self.at,
            &mut self.into,
            hold,
            &mut self.rules,
        )
    }
}

/// Handle in screw coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedHandle {
    /// Editable construction.
    pub shape: PlannedBody,
    /// Signed swing about local +Z.
    pub turn: Formula,
}

impl PlannedProcedure {
    /// Apply a fit to every step that sweeps against the other part, in either direction.
    pub fn press(&mut self, pair: &[Key; 2]) -> Result<bool, &'static str> {
        let mut changed = false;
        for [moving, other] in [pair.each_ref(), [&pair[1], &pair[0]]] {
            let Some(i) = self.steps.iter().position(|s| &s.part == moving) else {
                continue;
            };
            let present = self.base.contains(other)
                || self.steps[..i].iter().any(|s| &s.part == other)
                || self.removal.as_ref().is_some_and(|order| {
                    order.iter().position(|p| p == other) > order.iter().position(|p| p == moving)
                });
            if !present {
                continue;
            }
            match &mut self.steps[i].insertion {
                Insertion::Slide { pressed, .. } => {
                    if !pressed.contains(other) {
                        pressed.push(other.clone());
                        changed = true;
                    }
                }
                Insertion::Driven(d) => {
                    if d.install.stack.last() != Some(other) {
                        return Err("only the thread owner can engage the screw");
                    }
                    changed |= !d.install.engagement.threaded();
                    d.install.engagement.engage()?;
                }
            }
        }
        Ok(changed)
    }

    pub(super) fn placed(&self) -> Vec<&Key> {
        self.base
            .iter()
            .chain(self.steps.iter().map(|s| &s.part))
            .collect()
    }

    pub(super) fn tools(&self) -> Vec<&PlannedBody> {
        self.steps
            .iter()
            .filter_map(|s| match &s.insertion {
                Insertion::Driven(d) => Some(&d.handle.as_ref()?.shape),
                Insertion::Slide { .. } => None,
            })
            .collect()
    }

    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: by.clone(),
            why,
        };
        if self.base.is_empty() || self.steps.is_empty() {
            return Err(bad("a procedure requires a base and steps"));
        }
        if let Some(order) = &self.removal
            && (order.len() != self.steps.len()
                || !self.steps.iter().all(|s| order.contains(&s.part)))
        {
            return Err(bad("remove each inserted part once"));
        }
        let placed = self.placed();
        for step in &self.steps {
            match &step.insertion {
                Insertion::Slide { pressed, .. } => {
                    for (i, name) in pressed.iter().enumerate() {
                        if name == &step.part || !placed.contains(&name) {
                            return Err(bad("a press fit needs another part of the order"));
                        }
                        if pressed[..i].contains(name) {
                            return Err(bad("a step repeats a press fit"));
                        }
                    }
                }
                Insertion::Driven(driver) => {
                    let install = &driver.install;
                    install.standalone().check(by)?;
                    if install
                        .stack
                        .iter()
                        .enumerate()
                        .any(|(i, p)| install.stack[..i].contains(p))
                    {
                        return Err(bad("the stack repeats a part"));
                    }
                    if let Some(handle) = &driver.handle {
                        check_tool(&handle.shape, by)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        let mut all = Vec::new();
        for step in &self.steps {
            all.push(Sized::positive("stroke", &step.distance));
            match &step.insertion {
                Insertion::Slide { way, .. } => all.extend(way.sizes()),
                Insertion::Driven(driver) => {
                    all.extend(driver.install.sizes());
                    if let Some(h) = &driver.handle {
                        all.push(Sized::angle("turn", &h.turn));
                        all.extend(body_sizes(&h.shape));
                    }
                }
            }
        }
        all
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = Vec::new();
        for step in &mut self.steps {
            all.push(&mut step.distance);
            match &mut step.insertion {
                Insertion::Slide { way, .. } => all.extend(way.formulas_mut()),
                Insertion::Driven(driver) => {
                    all.extend(driver.install.formulas_mut());
                    if let Some(h) = &mut driver.handle {
                        all.push(&mut h.turn);
                        all.extend(h.shape.formulas_mut());
                    }
                }
            }
        }
        all
    }

    pub(super) fn judge(&self, built: &Rebuilt) -> Result<(), String> {
        if self.base.len() + self.steps.len() != built.placed().len() {
            return Err("the order leaves out possible obstacles".into());
        }
        let mut there = self
            .base
            .iter()
            .map(|p| built.whole(p))
            .collect::<Result<Vec<_>, _>>()?;
        for (i, step) in self.steps.iter().enumerate() {
            let part = built.whole(&step.part)?;
            step.sweep(built, &part, &there, false)
                .map_err(|e| format!("step {}, {}: {e}", i + 1, step.part))?;
            there.push(part);
        }
        if let Some(order) = &self.removal {
            for (i, name) in order.iter().enumerate() {
                let step = self
                    .steps
                    .iter()
                    .find(|s| s.part == *name)
                    .ok_or("unknown removal step")?;
                let index = there
                    .iter()
                    .position(|p| p.name == name)
                    .ok_or("missing part")?;
                let part = there.remove(index);
                step.sweep(built, &part, &there, true)
                    .map_err(|e| format!("removal step {}, {name}: {e}", i + 1))?;
            }
        }
        Ok(())
    }
}

fn outside(shape: &Solid, obstacles: &[&Whole<'_>], back: Direction) -> f64 {
    let along = |p: &k::V3| p.dot(back.vector());
    let low = shape
        .points()
        .iter()
        .map(along)
        .fold(f64::INFINITY, f64::min);
    obstacles
        .iter()
        .flat_map(|p| p.solid.points())
        .map(along)
        .fold(f64::NEG_INFINITY, f64::max)
        - low
}

impl ProcedureStep {
    fn sweep(
        &self,
        built: &Rebuilt,
        part: &Whole<'_>,
        installed: &[Whole<'_>],
        removing: bool,
    ) -> Result<(), String> {
        let mut there: Vec<_> = installed.iter().collect();
        let drive = match &self.insertion {
            Insertion::Slide { .. } => None,
            Insertion::Driven(driver) => Some(Driver::resolve(built, driver, part, &there)?),
        };
        let back = match &self.insertion {
            Insertion::Slide { way, .. } => built.direction(way)?.reversed(),
            Insertion::Driven(driver) => built.direction(&driver.install.into)?.reversed(),
        };
        let distance = built.length(&self.distance)?;
        if !(distance > 0. && distance <= k::REACH) {
            return Err("invalid stroke".into());
        }
        let end = distance.max(outside(&part.solid, &there, back));
        let (from, to, along) = if removing {
            (0., end, back)
        } else {
            (-end, 0., back.reversed())
        };
        if removing && let Some(d) = &drive {
            d.access(built, part, &mut there)?;
        }
        let mut unproven = None;
        for other in &there {
            let mut sweep = |shape: Arc<Solid>, depth| {
                let a = part.name.as_str();
                let b = other.name.as_str();
                let motion = Motion::new(from, to)
                    .and_then(|m| m.with_part(a, shape, &[PartMove::Slide { along, ratio: 1. }]))
                    .and_then(|m| m.with_part(b, Arc::clone(&other.solid), &[]))
                    .map_err(text)?;
                match motion.sinks(a, b, depth) {
                    Ok(Some(_)) => return Err(format!("it meets {b}")),
                    Ok(None) => {}
                    Err(e @ k::MotionError::Unproven { .. }) => {
                        unproven.get_or_insert(e);
                    }
                    Err(e) => return Err(text(e)),
                }
                Ok(())
            };
            const DEEP: f64 = 0.02;
            let pressed_depth = |solid: &Solid| {
                solid
                    .intersect(&other.solid)
                    .ok()
                    .and_then(|s| s.widest_ball_within(f64::INFINITY))
                    .map_or(DEEP, |ball| (2. * ball.radius * 1.25).clamp(DEEP, k::REACH))
            };
            if let Some(d) = &drive
                && d.plan.install.engagement.threaded()
                && d.plan.install.stack.last() == Some(other.name)
            {
                let end = d.axis.through + back.vector() * (d.screw.thread - d.screw.length);
                let halves = Plane::facing(end, back)
                    .and_then(|plane| part.solid.halved(plane))
                    .map_err(text)?;
                sweep(Arc::new(halves.front.ok_or("missing screw head")?), DEEP)?;
                let thread = halves.back.ok_or("missing screw thread")?;
                let depth = pressed_depth(&thread);
                sweep(Arc::new(thread), depth)?;
            } else if let Insertion::Slide { pressed, .. } = &self.insertion
                && pressed.contains(other.name)
            {
                sweep(Arc::clone(&part.solid), pressed_depth(&part.solid))?;
            } else {
                sweep(Arc::clone(&part.solid), DEEP)?;
            }
        }
        if let Some(e) = unproven {
            return Err(text(e));
        }
        if !removing && let Some(d) = &drive {
            d.access(built, part, &mut there)?;
        }
        Ok(())
    }
}

struct Driver<'a> {
    plan: &'a PlannedDriver,
    screw: Screw,
    axis: Axis,
    place: Affine,
}

impl<'a> Driver<'a> {
    fn resolve(
        built: &Rebuilt,
        plan: &'a PlannedDriver,
        part: &Whole<'_>,
        there: &[&Whole<'_>],
    ) -> Result<Self, String> {
        let parameters = built.model().parameters();
        let install = &plan.install;
        for name in &install.stack {
            if !there.iter().any(|p| p.name == name) {
                return Err(format!("stack part {name} is absent"));
            }
        }
        let screw = Screw::of(&install.standalone(), parameters)?;
        let frame = PlannedPlane::facing(install.at.clone(), install.into.reversed())
            .resolve(parameters)
            .map_err(|e| match e {
                FrameError::Formula(e) => text(e),
                FrameError::Shape(e) => text(e),
            })?;
        let axis = Axis {
            through: frame.origin(),
            direction: frame.normal(),
        };
        let place = Affine::onto(frame);
        let expected = screw
            .solid(&install.screw)
            .and_then(|s| s.moved(place))
            .map_err(text)?;
        if !super::super::output::matches_solid(&part.solid, &expected) {
            return Err("the screw differs from the specified installation".into());
        }
        Ok(Self {
            plan,
            screw,
            axis,
            place,
        })
    }

    fn access<'b, 'c>(
        &self,
        built: &Rebuilt,
        part: &'b Whole<'c>,
        there: &mut Vec<&'b Whole<'c>>,
    ) -> Result<(), String> {
        let back = self.axis.direction;
        let sweep = |phase, solid: Solid, motion, end, obstacles: &[&Whole<'_>]| {
            let solid = Arc::new(solid);
            let mut unresolved = None;
            for p in obstacles {
                let result = Motion::new(0., end)
                    .and_then(|m| m.with_part("tool envelope", Arc::clone(&solid), &[motion]))
                    .and_then(|m| m.with_part(p.name.as_str(), Arc::clone(&p.solid), &[]))
                    .and_then(|m| m.check_gap(0.));
                match result {
                    Ok(()) => {}
                    Err(e @ (k::MotionError::Collision(_) | k::MotionError::TooClose(_))) => {
                        return Err(format!("{} blocks the {phase}: {e}", p.name));
                    }
                    Err(e) => {
                        unresolved.get_or_insert((p.name, e));
                    }
                }
            }
            if let Some((name, e)) = unresolved {
                return Err(format!(
                    "clearance for the {phase} past {name} is unproven: {e}"
                ));
            }
            Ok::<_, String>(())
        };
        let slide = |phase, solid: Solid, obstacles: &[&Whole<'_>]| {
            let end = outside(&solid, obstacles, back).max(0.) + 1.;
            sweep(
                phase,
                solid,
                PartMove::Slide {
                    along: back,
                    ratio: 1.,
                },
                end,
                obstacles,
            )
        };
        let [foot, top] = self.screw.tool_room();
        let opts = k::RoundOptions {
            at: v3(0., 0., foot),
            ..Default::default()
        };
        let room = k::cylinder(self.screw.tool_diameter() * 0.5, top - foot, opts)
            .and_then(|s| s.moved(self.place))
            .map_err(text)?;
        slide("tool approach", room, there)?;
        if let Some(h) = &self.plan.handle {
            let params = built.model().parameters();
            let turn = params.as_kind(&h.turn, Dimension::ANGLE).map_err(text)?;
            if !(turn.abs() > 0. && turn.abs() <= 360.) {
                return Err("invalid handle turn".into());
            }
            let shape = h.shape.built("handle", params).map_err(text)?.solid;
            let start = shape.moved(self.place).map_err(text)?;
            let end = start.moved(Affine::turn(turn, self.axis)).map_err(text)?;
            there.push(part);
            slide("handle approach", start.clone(), there)?;
            sweep(
                "handle swing",
                start,
                PartMove::Turn {
                    around: self.axis,
                    ratio: 1.,
                },
                turn,
                there,
            )?;
            slide("handle withdrawal", end, there)?;
            there.pop();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parametric::CardinalAxis;

    #[test]
    fn a_slide_can_press_against_each_other_part_only_once() {
        let key = |name: &str| name.parse::<Key>().unwrap();
        let order = |pressed| PlannedProcedure {
            base: vec![key("ring")],
            steps: vec![ProcedureStep {
                part: key("pin"),
                distance: Formula::mm(10.),
                insertion: Insertion::Slide {
                    way: PlannedDirection::Cardinal(CardinalAxis::NegZ),
                    pressed,
                },
            }],
            removal: None,
        };
        let by = key("order");
        order(vec![key("ring")]).check(&by).unwrap();
        for pressed in [
            vec![key("unknown")],
            vec![key("pin")],
            vec![key("ring"), key("ring")],
        ] {
            assert!(matches!(order(pressed).check(&by),
                Err(ModelError::InvalidShape { feature, .. }) if feature == by));
        }
    }
}
