//! Parts at their places, and the mates that hold them there

mod couplings;
mod nested;
pub use couplings::*;
pub use nested::*;

use feruscad_kernel::{FaceName, Placement};
use feruscad_units::Dimension;

use super::sketch::Sized;
use super::{Formula, Key};

/// A part at one place of an assembly. A part can be there several times
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    /// Its own name
    pub name: Key,
    /// The part
    pub part: Key,
    /// Where it goes, or where it starts from when mates move it
    pub place: Placement,
    /// Whether it stands still. One occurrence that a mate names has to
    pub is_held: bool,
}

/// A face of a part at one of its places
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OccurrenceFace {
    /// The occurrence
    pub of: Key,
    /// The face of its part
    pub face: FaceName,
}

/// What a mate asks of two faces
#[derive(Clone, Debug, PartialEq)]
pub enum PlannedMateRule {
    /// Flat faces lie in one plane
    Coincident,
    /// Round faces share an axis
    Concentric,
    /// Flat faces keep a gap
    Distance(Formula),
    /// Flat faces keep an angle
    Angle(Formula),
}

/// A mate between two occurrences, which holds again after every rebuild
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedMate {
    /// Its name
    pub name: Key,
    /// The face that stays
    pub stays: OccurrenceFace,
    /// The face that moves to it
    pub moves: OccurrenceFace,
    /// How they go together
    pub rule: PlannedMateRule,
}

impl PlannedMate {
    pub(crate) fn sizes(&self) -> Vec<Sized<'_>> {
        match &self.rule {
            PlannedMateRule::Coincident | PlannedMateRule::Concentric => Vec::new(),
            PlannedMateRule::Distance(gap) => vec![Sized::length("gap", gap)],
            PlannedMateRule::Angle(angle) => vec![Sized {
                positive: false,
                label: "angle",
                formula: angle,
                dimension: Dimension::ANGLE,
            }],
        }
    }

    pub(super) fn formula_mut(&mut self) -> Option<&mut Formula> {
        match &mut self.rule {
            PlannedMateRule::Coincident | PlannedMateRule::Concentric => None,
            PlannedMateRule::Distance(own) | PlannedMateRule::Angle(own) => Some(own),
        }
    }

    /// Its kind in a feature graph
    pub(crate) fn kind(&self) -> &'static str {
        match self.rule {
            PlannedMateRule::Coincident => "coincident",
            PlannedMateRule::Concentric => "concentric",
            PlannedMateRule::Distance(_) => "distance",
            PlannedMateRule::Angle(_) => "angle",
        }
    }
}
