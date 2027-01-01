//! Which losses that other writers have do not happen here
//!
//! The list of losses says for every target what a fixed boundary would no longer follow. This writer
//! keeps some of these forms as sketches

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{self, IntentKind, ParametricModel};

use super::evidence;
use crate::{Outcome, Transfer};

/// The reason of a transfer that tells of a feature inside a stored body
pub const STORED_BODY: &str = "stored_body";

/// A form that sketches keep, alone, turned around an axis, repeated on a circle or swept
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    /// An outline of lines, arcs and circles, by any of the ways to state one
    Outline,
    /// An operand that is a shape, which has a loss of its own that names the shape
    Operand,
    /// A solid that a sketch makes on its way around an axis
    Turned,
    /// Straight walls between parallel sketches
    Lofted,
    /// Copies around an axis
    Ring,
    /// A gear with involute teeth, which one sketch per tooth space cuts
    Gear,
    /// A stated way in which teeth differ from the usual ones
    Tooth,
    /// A thread that a sketch cuts along an edge
    Thread,
}

impl Kept {
    /// The form that the reason of a loss names, or nothing for one that no sketch here keeps
    fn of(reason: &str) -> Option<Self> {
        Some(match reason {
            "computed_profile_2d" | "profile_loop" | "path" | "slot" | "regular_polygon" => {
                Self::Outline
            }
            "shape" | "shape_operand" | "mechanical" | "mechanical_operand" => Self::Operand,
            "cone" | "sphere" | "revolve" => Self::Turned,
            "loft" => Self::Lofted,
            "pattern" | "ring_pattern" => Self::Ring,
            "external_gear" | "internal_gear" | "planetary_sun" | "planetary_planet"
            | "planetary_ring" => Self::Gear,
            "pressure_angle" | "backlash" | "root_clearance" | "tip_cut" | "undercut"
            | "profile_shift" | "gives_way" => Self::Tooth,
            "threaded_rod" | "thread_cutter" => Self::Thread,
            _ => return None,
        })
    }
}

/// Losses by whether a complete history avoids them
#[derive(Clone, Debug, Default)]
pub struct Losses {
    /// Those of forms that no history here can keep
    pub certain: Vec<Transfer>,
    /// Those of forms that only a stored body loses
    avoided: Vec<Transfer>,
}

impl Losses {
    pub fn of(all: Vec<Transfer>) -> Self {
        let is_kept = |loss: &Transfer| Kept::of(loss.reason).is_some();
        // a form that is built from others is only as good as all of them
        let refused: BTreeSet<String> = all
            .iter()
            .filter(|loss| !is_kept(loss))
            .map(|loss| loss.item.clone())
            .collect();
        let (avoided, certain) = all
            .into_iter()
            .partition(|loss| is_kept(loss) && !refused.contains(&loss.item));
        Self { certain, avoided }
    }

    /// Adds the sizes that the model only has as numbers. The sections of a loft can have hundreds of
    /// corners from a formula that no model keeps, and no sketch can then follow what it is made of
    pub fn with_lost_sizes(mut self, model: &ParametricModel) -> Self {
        let lofts = self.avoided.iter().chain(&self.certain);
        let lofts: BTreeMap<_, _> = lofts
            .filter(|loss| loss.reason == "loft")
            .map(|loss| (loss.item.clone(), loss.origin))
            .collect();
        let lost: Vec<_> = (model.transfers().into_iter())
            .filter(|note| {
                note.what == IntentKind::Equations && note.outcome == parametric::Outcome::Fixed
            })
            .map(|note| note.why)
            .collect();
        for (item, origin) in lofts {
            self.certain.extend(lost.iter().map(|why| {
                evidence(&item, "sections", origin, Outcome::Fixed, "lost_sizes").detail(why)
            }));
        }
        self
    }

    /// The losses of an export with these transfers, which name every stored feature
    pub fn after(self, transfers: &[Transfer]) -> Vec<Transfer> {
        let stored: BTreeSet<&str> = transfers
            .iter()
            .filter(|own| own.reason == STORED_BODY)
            .map(|own| own.item.as_str())
            .collect();
        let Self { certain, avoided } = self;
        let happened = avoided
            .into_iter()
            .filter(|loss| stored.contains(loss.item.as_str()));
        certain.into_iter().chain(happened).collect()
    }
}
