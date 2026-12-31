//! What a model has to do, and what is known about that

use std::collections::BTreeSet;

use feruscad_kernel::FaceName;
use feruscad_units::{Dimension, Quantity};

use super::sketch::Sized;
use super::{Formula, Key, ModelError, PlannedDirection};
use crate::history::Origin;

/// What a requirement is about
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Purpose {
    /// What the part has to do, such as to let a screw through
    Functional,
    /// How it is made, such as the thinnest wall that prints
    Manufacturing,
}

impl Purpose {
    /// Its name in a feature graph
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Functional => "functional",
            Self::Manufacturing => "manufacturing",
        }
    }
}

/// Which side of a limit is allowed
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    /// The limit or more
    AtLeast,
    /// The limit or less
    AtMost,
    /// A strict lower bound
    Greater,
    /// A strict upper bound
    Less,
    /// Exact equality, as in a scalar guard
    Equal,
    /// Excludes a value, such as zero before a division
    NotEqual,
    /// An inclusive lower bound without measurement slack
    GreaterOrEqual,
    /// An inclusive upper bound without measurement slack
    LessOrEqual,
}

impl Limit {
    /// The sign between a size and its limit
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AtLeast | Self::GreaterOrEqual => ">=",
            Self::AtMost | Self::LessOrEqual => "<=",
            Self::Greater => ">",
            Self::Less => "<",
            Self::Equal => "==",
            Self::NotEqual => "!=",
        }
    }
}

/// A property of the finished solid in the part's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Measurement {
    /// Extent along x.
    SizeX,
    /// Extent along y.
    SizeY,
    /// Extent along z.
    SizeZ,
    /// Volume enclosed by the facets.
    Volume,
}

impl Measurement {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::SizeX => "size along x",
            Self::SizeY => "size along y",
            Self::SizeZ => "size along z",
            Self::Volume => "volume",
        }
    }

    fn dimension(self) -> Dimension {
        match self {
            Self::SizeX | Self::SizeY | Self::SizeZ => Dimension::LENGTH,
            Self::Volume => Dimension::VOLUME,
        }
    }

    pub(super) fn of_part(self, part: &super::RebuiltPart) -> Quantity {
        let value = match self {
            Self::SizeX => part.bounds().size().x,
            Self::SizeY => part.bounds().size().y,
            Self::SizeZ => part.bounds().size().z,
            Self::Volume => part.volume(),
        };
        Quantity::new(value, self.dimension())
    }
}

/// One part that goes into its place in a [`Check::AssemblyOrder`]
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedInsertStep {
    /// The occurrence that goes in, or the part in a model without occurrences
    pub part: Key,
    /// The way that it goes, straight until it is in its place
    pub approach: PlannedDirection,
    /// How far before its place it starts, more than 0
    pub distance: Formula,
}

/// How somebody finds out whether a requirement holds
///
/// [`Clearance`](Self::Clearance), [`RestsOn`](Self::RestsOn) and
/// [`AssemblyOrder`](Self::AssemblyOrder) are about parts at their final places, after all mates are
/// solved. They name occurrences, or parts in a model without occurrences, and all bodies of a part
/// count as one
#[derive(Clone, Debug, PartialEq)]
pub enum Check {
    /// A continuous drive, stop or mesh check.
    Motion(Box<super::MotionCheck>),
    /// Compares two formulas
    Formula {
        /// What has a limit
        left: Formula,
        /// The side that is allowed
        limit: Limit,
        /// The limit
        right: Formula,
    },
    /// Compares a measurement after all features have been applied.
    Measured {
        /// The part to rebuild.
        part: Key,
        /// What to measure.
        measurement: Measurement,
        /// The allowed side of the limit.
        limit: Limit,
        /// A limit in the same dimension, positive for fit and volume requirements
        size: Formula,
    },
    /// Measures a round face of the part that was built
    Diameter {
        /// The part
        part: Key,
        /// The face
        face: FaceName,
        /// The side that is allowed
        limit: Limit,
        /// The limit
        size: Formula,
    },
    /// Measures between two parallel flat faces of the part that was built, such as a wall
    Distance {
        /// The part
        part: Key,
        /// The faces
        between: [FaceName; 2],
        /// The side that is allowed
        limit: Limit,
        /// The limit
        size: Formula,
    },
    /// Measures the gap between two placed parts where they are closest
    Clearance {
        /// The parts, of which the second one can be pulled
        between: [Key; 2],
        /// The gap that they should have, more than `within`
        gap: Formula,
        /// How far the measured gap may be off, more than 0
        within: Formula,
        /// Moves the second part before the gap is measured, for parts that rest on each other
        pulled: Option<[Formula; 3]>,
    },
    /// One placed part lies on another one. They share no material, and it soon meets the other one
    /// on its way down
    RestsOn {
        /// The part that lies on the other one
        upper: Key,
        /// The part below
        lower: Key,
        /// The way that its weight pulls it
        down: PlannedDirection,
        /// How far it may still go that way before they meet, 0 or more
        within: Formula,
    },
    /// Placed parts go together one after the other, and none that is there already is in the way
    ///
    /// A step only tells about its way from where it starts
    AssemblyOrder {
        /// The parts that are there from the start, at least one
        base: Vec<Key>,
        /// The parts that go in, the first one first, at least one. No part is named twice
        steps: Vec<PlannedInsertStep>,
    },
    /// Parts never go together, so no [`AssemblyOrder`](Self::AssemblyOrder) is expected. The
    /// authored reason is held on [`PlannedRequirement::reason`]
    IndependentParts,
    /// Nothing here can tell. A test, a simulation or a person has to say it, for each version anew
    Outside,
}

impl Check {
    pub(super) fn sizes(&self) -> Vec<Sized<'_>> {
        match self {
            Self::Motion(m) => m.sizes(),
            // any kind can be compared with its own kind
            Self::Formula { .. } | Self::IndependentParts | Self::Outside => Vec::new(),
            Self::Measured {
                measurement, size, ..
            } => vec![Sized {
                positive: false,
                label: "limit",
                formula: size,
                dimension: measurement.dimension(),
            }],
            Self::Diameter { size, .. } | Self::Distance { size, .. } => {
                vec![Sized::length("limit", size)]
            }
            Self::Clearance {
                gap,
                within,
                pulled,
                ..
            } => {
                let mut all = vec![Sized::length("gap", gap), Sized::length("within", within)];
                if let Some([x, y, z]) = pulled {
                    all.extend([
                        Sized::length("pulled_x", x),
                        Sized::length("pulled_y", y),
                        Sized::length("pulled_z", z),
                    ]);
                }
                all
            }
            Self::RestsOn { down, within, .. } => {
                let mut all = down.sizes();
                all.push(Sized::length("within", within));
                all
            }
            Self::AssemblyOrder { steps, .. } => steps
                .iter()
                .flat_map(|step| {
                    let distance = Sized::length("distance", &step.distance);
                    step.approach.sizes().into_iter().chain([distance])
                })
                .collect(),
        }
    }

    pub(super) fn formulas(&self) -> Vec<&Formula> {
        match self {
            Self::Formula { left, right, .. } => vec![left, right],
            _ => self.sizes().into_iter().map(|own| own.formula).collect(),
        }
    }

    /// The parameters that its limits and directions name
    pub fn parameters(&self) -> BTreeSet<Key> {
        let formulas = self.formulas().into_iter();
        formulas.flat_map(Formula::parameters).collect()
    }

    pub(super) fn formulas_mut(&mut self) -> Vec<&mut Formula> {
        match self {
            Self::Motion(m) => m.formulas_mut(),
            Self::Formula { left, right, .. } => vec![left, right],
            Self::Measured { size, .. }
            | Self::Diameter { size, .. }
            | Self::Distance { size, .. } => vec![size],
            Self::Clearance {
                gap,
                within,
                pulled,
                ..
            } => [gap, within]
                .into_iter()
                .chain(pulled.iter_mut().flatten())
                .collect(),
            Self::RestsOn { down, within, .. } => {
                let mut all = down.formulas_mut();
                all.push(within);
                all
            }
            Self::AssemblyOrder { steps, .. } => steps
                .iter_mut()
                .flat_map(|step| {
                    let approach = step.approach.formulas_mut();
                    approach.into_iter().chain([&mut step.distance])
                })
                .collect(),
            Self::IndependentParts | Self::Outside => Vec::new(),
        }
    }

    /// The placed parts that it compares, in their order
    pub(super) fn placed(&self) -> Vec<&Key> {
        match self {
            Self::Motion(m) => m.placed(),
            Self::Clearance { between, .. } => between.iter().collect(),
            Self::RestsOn { upper, lower, .. } => vec![upper, lower],
            Self::AssemblyOrder { base, steps } => {
                base.iter().chain(steps.iter().map(|s| &s.part)).collect()
            }
            Self::Formula { .. }
            | Self::Measured { .. }
            | Self::Diameter { .. }
            | Self::Distance { .. }
            | Self::IndependentParts
            | Self::Outside => Vec::new(),
        }
    }

    /// Refuses a part that is compared with itself, and an order without a base or a step
    pub(super) fn check_placed(&self, by: &Key) -> Result<(), ModelError> {
        if let Self::Motion(m) = self {
            m.check(by)?;
        }
        if let Self::AssemblyOrder { base, steps } = self {
            let empty = |what| ModelError::EmptyOrder {
                by: by.clone(),
                what,
            };
            if base.is_empty() {
                return Err(empty("base"));
            }
            if steps.is_empty() {
                return Err(empty("steps"));
            }
        }
        let mut known = BTreeSet::new();
        for name in self.placed() {
            if !known.insert(name) {
                return Err(ModelError::Repeated {
                    by: by.clone(),
                    name: name.clone(),
                });
            }
        }
        Ok(())
    }

    /// An empty face list means the measurement depends on the whole part.
    pub(super) fn geometry(&self) -> Option<(&Key, &[FaceName])> {
        match self {
            Self::Motion(_) => None,
            Self::Measured { part, .. } => Some((part, &[])),
            Self::Diameter { part, face, .. } => Some((part, std::slice::from_ref(face))),
            Self::Distance { part, between, .. } => Some((part, between)),
            Self::Formula { .. }
            | Self::Clearance { .. }
            | Self::RestsOn { .. }
            | Self::AssemblyOrder { .. }
            | Self::IndependentParts
            | Self::Outside => None,
        }
    }
}

/// Something that a model has to keep to
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedRequirement {
    /// Its name
    pub name: Key,
    /// What it is about
    pub purpose: Purpose,
    /// Why it is there, in the words of a person
    pub reason: String,
    /// How to find out
    pub check: Check,
}

/// Who answered a requirement
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checker {
    /// A rebuild that measured it
    Rebuild,
    /// Somebody or something outside, by name
    Outside(String),
}

impl Checker {
    /// Where its word comes from
    pub fn origin(&self) -> Origin {
        match self {
            Self::Rebuild => Origin::Generated,
            Self::Outside(_) => Origin::Authored,
        }
    }
}

/// What is known about a requirement for the model as it is now
///
/// Nothing here verifies a design. Only the check of the SDK gives a verified design, from the design
/// itself, and it takes no answer from here. There is no way to take a verdict along to another model: every change makes all of them
/// [`Invalidated`](Self::Invalidated)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Authored intent with no question to answer
    Declared,
    /// Nobody looked yet
    Unchecked,
    /// The last rebuild measured it, and it holds
    Measured,
    /// Somebody outside says that it holds. That is worth as much as their word, and it stays open
    Claimed {
        /// Who says so
        by: String,
    },
    /// It does not hold
    Failed {
        /// Who found out
        by: Checker,
        /// What is wrong
        reason: String,
    },
    /// There was a verdict, and then the model changed. It says nothing about the model of now
    Invalidated {
        /// Whether the answer was that it holds
        held_before: bool,
        /// Who had said so
        by: Checker,
        /// The first change after the verdict
        by_change: String,
    },
}

impl Status {
    pub(super) fn initial(check: &Check) -> Self {
        match check {
            Check::IndependentParts => Self::Declared,
            _ => Self::Unchecked,
        }
    }

    /// Whether a check still needs a successful measurement. Declarations require no check.
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Declared | Self::Measured)
    }

    /// Who answered it for the model as it is now
    pub fn answered_by(&self) -> Option<Checker> {
        match self {
            Self::Measured => Some(Checker::Rebuild),
            Self::Claimed { by } => Some(Checker::Outside(by.clone())),
            Self::Failed { by, .. } => Some(by.clone()),
            Self::Declared | Self::Unchecked | Self::Invalidated { .. } => None,
        }
    }

    pub(super) fn after(self, change: &str) -> Self {
        let (held_before, by) = match self {
            Self::Measured => (true, Checker::Rebuild),
            Self::Claimed { by } => (true, Checker::Outside(by)),
            Self::Failed { by, .. } => (false, by),
            Self::Declared | Self::Unchecked | Self::Invalidated { .. } => return self,
        };
        Self::Invalidated {
            held_before,
            by,
            by_change: change.into(),
        }
    }

    /// Its name in a feature graph
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Unchecked => "unchecked",
            Self::Measured => "measured",
            Self::Claimed { .. } => "claimed",
            Self::Failed { .. } => "failed",
            Self::Invalidated { .. } => "invalidated",
        }
    }
}
