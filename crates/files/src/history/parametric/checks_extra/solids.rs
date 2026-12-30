//! Comparisons of what solids measure, with tools that are there for nothing else

use std::sync::{Arc, OnceLock};

use feruscad_kernel::{self as k, Bounds, Solid};
use feruscad_units::Dimension;

use super::super::frame::FrameError;
use super::super::rebuild::is_allowed;
use super::super::{
    FirstWork, Formula, Key, Limit, ModelError, Parameters, PlannedBody, PlannedTransform, Rebuilt,
    RebuiltPart, Sized,
};
use super::{body_sizes, text};

/// Measures and solids in one another. A project file holds no more, as its text would nest too deep
const MOST_NESTED: usize = 24;

/// A solid that is measured
#[derive(Clone, Debug, PartialEq)]
pub enum SolidTerm {
    /// All bodies of a part where they were made, however the assembly places it. It goes by the name
    /// of the placed part
    Part(Key),
    /// A solid that is only there to measure another one
    Tool(Box<PlannedBody>),
    /// What two solids share. Without anything the check fails
    Common(Box<[Self; 2]>),
    /// The same solid elsewhere
    Moved(Box<Self>, PlannedTransform),
}

/// An axis of the box around a solid
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxAxis {
    /// To the right
    X,
    /// To the back
    Y,
    /// Up
    Z,
}

impl BoxAxis {
    fn of(self, at: k::V3) -> f64 {
        match self {
            Self::X => at.x,
            Self::Y => at.y,
            Self::Z => at.z,
        }
    }
}

/// One side of a comparison
#[derive(Clone, Debug, PartialEq)]
pub enum SolidMeasure {
    /// A size that needs no solid
    Size(Formula),
    /// Of the facets
    Volume(SolidTerm),
    /// The lowest coordinate
    Low(SolidTerm, BoxAxis),
    /// The highest coordinate
    High(SolidTerm, BoxAxis),
    /// Both together
    Sum(Box<[Self; 2]>),
    /// The first without the second
    Difference(Box<[Self; 2]>),
}

/// What a solid measures, compared with another measure or a size
#[derive(Clone, Debug, PartialEq)]
pub struct SolidCompare {
    /// What is measured
    pub left: SolidMeasure,
    /// How it compares
    pub limit: Limit,
    /// With this
    pub right: SolidMeasure,
}

impl SolidTerm {
    fn visit<'a>(&'a self, see: &mut impl FnMut(&'a Self)) {
        see(self);
        match self {
            Self::Part(_) | Self::Tool(_) => {}
            Self::Common(both) => both.iter().for_each(|own| own.visit(see)),
            Self::Moved(own, _) => own.visit(see),
        }
    }

    fn nested(&self) -> usize {
        match self {
            Self::Part(_) | Self::Tool(_) => 1,
            Self::Common(both) => 1 + both[0].nested().max(both[1].nested()),
            Self::Moved(own, _) => 1 + own.nested(),
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Part(_) => Vec::new(),
            Self::Tool(body) => body.formulas_mut(),
            Self::Common(both) => both.iter_mut().flat_map(Self::formulas_mut).collect(),
            Self::Moved(own, by) => {
                let mut all = own.formulas_mut();
                all.extend(by.formulas_mut());
                all
            }
        }
    }
}

impl SolidMeasure {
    fn terms(&self) -> Vec<&SolidTerm> {
        match self {
            Self::Size(_) => Vec::new(),
            Self::Volume(own) | Self::Low(own, _) | Self::High(own, _) => {
                let mut all = Vec::new();
                own.visit(&mut |own| all.push(own));
                all
            }
            Self::Sum(both) | Self::Difference(both) => both.iter().flat_map(Self::terms).collect(),
        }
    }

    fn nested(&self) -> usize {
        match self {
            Self::Size(_) => 1,
            Self::Volume(own) | Self::Low(own, _) | Self::High(own, _) => 1 + own.nested(),
            Self::Sum(both) | Self::Difference(both) => 1 + both[0].nested().max(both[1].nested()),
        }
    }

    fn sizes(&self) -> Vec<&Formula> {
        match self {
            Self::Size(own) => vec![own],
            Self::Volume(_) | Self::Low(..) | Self::High(..) => Vec::new(),
            Self::Sum(both) | Self::Difference(both) => both.iter().flat_map(Self::sizes).collect(),
        }
    }

    /// Whether every solid in it is measured in the same way. None without a solid
    fn dimension(&self) -> Result<Option<Dimension>, &'static str> {
        match self {
            Self::Size(_) => Ok(None),
            Self::Volume(_) => Ok(Some(Dimension::VOLUME)),
            Self::Low(..) | Self::High(..) => Ok(Some(Dimension::LENGTH)),
            Self::Sum(both) | Self::Difference(both) => {
                let [a, b] = both.as_ref();
                one_kind(a.dimension()?, b.dimension()?)
            }
        }
    }

    fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Size(own) => vec![own],
            Self::Volume(own) | Self::Low(own, _) | Self::High(own, _) => own.formulas_mut(),
            Self::Sum(both) | Self::Difference(both) => {
                both.iter_mut().flat_map(Self::formulas_mut).collect()
            }
        }
    }
}

fn one_kind(a: Option<Dimension>, b: Option<Dimension>) -> Result<Option<Dimension>, &'static str> {
    match (a, b) {
        (Some(a), Some(b)) if a != b => Err("a volume is compared with a length"),
        (a, b) => Ok(a.or(b)),
    }
}

/// A solid that only a check has comes from its own sizes, and not from a file
pub(super) fn check_tool(body: &PlannedBody, by: &Key) -> Result<(), ModelError> {
    match body.first.work {
        FirstWork::Imported(_) => Err(ModelError::ImportedTool(by.clone())),
        _ => Ok(()),
    }
}

impl SolidCompare {
    fn terms(&self) -> impl Iterator<Item = &SolidTerm> {
        self.left.terms().into_iter().chain(self.right.terms())
    }

    /// Every placed part that it measures
    pub fn parts(&self) -> impl Iterator<Item = &Key> {
        self.terms().filter_map(|own| match own {
            SolidTerm::Part(name) => Some(name),
            _ => None,
        })
    }

    pub(super) fn tools(&self) -> impl Iterator<Item = &PlannedBody> {
        self.terms().filter_map(|own| match own {
            SolidTerm::Tool(body) => Some(body.as_ref()),
            _ => None,
        })
    }

    fn dimension(&self) -> Result<Dimension, &'static str> {
        one_kind(self.left.dimension()?, self.right.dimension()?)?
            .ok_or("a measure needs a solid on one of its sides")
    }

    /// Whether a project file can hold it
    pub fn is_flat_enough(&self) -> bool {
        self.left.nested().max(self.right.nested()) <= MOST_NESTED
    }

    pub(super) fn check(&self, by: &Key) -> Result<(), ModelError> {
        let bad = |why| ModelError::InvalidShape {
            feature: by.clone(),
            why,
        };
        if !self.is_flat_enough() {
            return Err(bad("its measures and solids are nested too deep"));
        }
        for own in self.terms() {
            match own {
                SolidTerm::Moved(_, motion) => motion.check_rigid(by)?,
                SolidTerm::Tool(body) => check_tool(body, by)?,
                _ => {}
            }
        }
        self.dimension().map(|_| ()).map_err(bad)
    }

    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        // without one kind for both sides the check is refused before anybody asks for a value
        let dimension = self.dimension().unwrap_or(Dimension::NONE);
        let compared = self.left.sizes().into_iter().chain(self.right.sizes());
        let mut all: Vec<_> = compared
            .map(|own| Sized {
                dimension,
                ..Sized::length("limit", own)
            })
            .collect();
        for own in self.terms() {
            match own {
                SolidTerm::Tool(body) => all.extend(body_sizes(body)),
                SolidTerm::Moved(_, motion) => all.extend(motion.sizes()),
                SolidTerm::Part(_) | SolidTerm::Common(_) => {}
            }
        }
        all
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        let mut all = self.left.formulas_mut();
        all.extend(self.right.formulas_mut());
        all
    }
}

/// A part where it was made
struct Modeled<'a> {
    name: &'a Key,
    part: &'a RebuiltPart,
    /// All bodies as one, for the first who needs that. Its volume and its box do not
    whole: OnceLock<Result<Arc<Solid>, String>>,
}

impl Modeled<'_> {
    fn whole(&self) -> Result<Arc<Solid>, String> {
        let join = || match self.part.single_body() {
            Some(body) => Ok(Arc::clone(&body.solid)),
            None => {
                let bodies = self.part.bodies().map(|own| own.solid.as_ref());
                let whole = Solid::join_all(&bodies.collect::<Vec<_>>());
                whole
                    .map(Arc::new)
                    .map_err(|e| format!("{}: {e}", self.name))
            }
        };
        self.whole.get_or_init(join).clone()
    }
}

/// The solids that several comparisons need, each made once
struct Made<'a> {
    parameters: &'a Parameters,
    parts: Vec<Modeled<'a>>,
    tools: Vec<(&'a PlannedBody, Arc<Solid>)>,
}

impl<'a> Made<'a> {
    fn of(built: &'a Rebuilt, all: &'a [SolidCompare]) -> Result<Self, String> {
        let mut made = Self {
            parameters: built.model().parameters(),
            parts: Vec::new(),
            tools: Vec::new(),
        };
        for name in all.iter().flat_map(SolidCompare::parts) {
            if made.part(name).is_err() {
                let placed = built.placed().iter().find(|own| own.name == *name);
                let placed = placed.ok_or_else(|| format!("no placed part {name}"))?;
                made.parts.push(Modeled {
                    name,
                    part: &built.parts()[placed.part],
                    whole: OnceLock::new(),
                });
            }
        }
        for body in all.iter().flat_map(SolidCompare::tools) {
            if !made.tools.iter().any(|(own, _)| *own == body) {
                let solid = body.built("a measure", made.parameters).map_err(text)?;
                made.tools.push((body, solid.solid));
            }
        }
        Ok(made)
    }

    fn part(&self, name: &Key) -> Result<&Modeled<'a>, String> {
        let own = self.parts.iter().find(|own| own.name == name);
        own.ok_or_else(|| format!("no placed part {name}"))
    }

    fn solid(&self, term: &SolidTerm) -> Result<Arc<Solid>, String> {
        match term {
            SolidTerm::Part(name) => self.part(name)?.whole(),
            SolidTerm::Tool(body) => {
                let own = self.tools.iter().find(|(own, _)| **own == **body);
                let own = own.ok_or_else(|| format!("nobody made {}", body.name))?;
                Ok(Arc::clone(&own.1))
            }
            SolidTerm::Common(both) => {
                let [a, b] = both.as_ref();
                let shared = self.solid(a)?.intersect(self.solid(b)?.as_ref());
                shared.map(Arc::new).map_err(text)
            }
            SolidTerm::Moved(own, by) => {
                let by = by.resolve(self.parameters).map_err(|e| match e {
                    FrameError::Formula(why) => why.to_string(),
                    FrameError::Shape(why) => why.to_string(),
                })?;
                let moved = self.solid(own)?.moved(by.map());
                moved.map(Arc::new).map_err(text)
            }
        }
    }

    /// The volume of all bodies of a part, also where they share some of it
    fn volume(&self, term: &SolidTerm) -> Result<f64, String> {
        match term {
            SolidTerm::Part(name) => Ok(self.part(name)?.part.volume()),
            _ => self.solid(term).map(|own| own.volume()),
        }
    }

    fn bounds(&self, term: &SolidTerm) -> Result<Bounds, String> {
        match term {
            SolidTerm::Part(name) => Ok(self.part(name)?.part.bounds()),
            _ => self.solid(term).map(|own| own.bounds()),
        }
    }

    fn value(&self, measure: &SolidMeasure, dimension: Dimension) -> Result<f64, String> {
        Ok(match measure {
            SolidMeasure::Size(own) => self.parameters.as_kind(own, dimension).map_err(text)?,
            SolidMeasure::Volume(own) => self.volume(own)?,
            SolidMeasure::Low(own, axis) => axis.of(self.bounds(own)?.low),
            SolidMeasure::High(own, axis) => axis.of(self.bounds(own)?.high),
            SolidMeasure::Sum(both) => {
                self.value(&both[0], dimension)? + self.value(&both[1], dimension)?
            }
            SolidMeasure::Difference(both) => {
                self.value(&both[0], dimension)? - self.value(&both[1], dimension)?
            }
        })
    }

    fn holds(&self, own: &SolidCompare) -> Result<(), String> {
        k::check_budget().map_err(text)?;
        let dimension = own.dimension()?;
        let unit = if dimension == Dimension::VOLUME {
            "mm³"
        } else {
            "mm"
        };
        let left = self.value(&own.left, dimension)?;
        let right = self.value(&own.right, dimension)?;
        if is_allowed(left, own.limit, right, 0.) {
            Ok(())
        } else {
            let sign = own.limit.as_str();
            Err(format!(
                "measured {left} {unit}, expected {sign} {right} {unit}"
            ))
        }
    }
}

impl Rebuilt {
    pub(super) fn compare_solids(&self, all: &[SolidCompare]) -> Result<(), String> {
        let made = Made::of(self, all)?;
        k::in_parallel(all, |own| made.holds(own))
            .into_iter()
            .collect()
    }
}
