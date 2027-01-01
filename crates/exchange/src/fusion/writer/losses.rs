//! Which losses that other writers have do not happen here
//!
//! The list of losses says for every target what a fixed boundary would no longer follow. This writer
//! keeps some of these forms as sketches

use std::collections::BTreeSet;

use feruscad_files::parametric::{ItemId, Key, ParametricModel};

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
    /// A worm, or a plain solid, a motion or a combination in a recipe of solid operations
    Solid,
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
            "meshed_worm" | "worm" | "stock" | "surface_stock" | "surface_motion"
            | "surface_boolean" | "tool_list" => Self::Solid,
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
    /// Whether a complete history avoids all of them
    pub fn are_avoidable(all: &[Transfer]) -> bool {
        all.iter().all(|loss| Kept::of(loss.reason).is_some())
    }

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

    /// Adds the sizes that the sections of lofts in a part only have as numbers. The corners of many
    /// sections can follow from a formula that no model keeps, and no sketch can then follow what it
    /// is made of. A note about the whole model can only mean a part with a loft
    pub fn with_lost_sizes(mut self, model: &ParametricModel, part: &Key) -> Self {
        let mut all = self.avoided.iter().chain(&self.certain);
        let has_loft = all.any(|loss| loss.reason == "loft");
        let own = model.part_id(part).map(ItemId::Part);
        let notes = model.transfers().into_iter().filter(|note| {
            note.is_lost_size() && (Some(note.of) == own || (note.of == ItemId::Model && has_loft))
        });
        self.certain.extend(notes.map(|note| {
            let origin = note.origin.into();
            evidence(
                part.as_str(),
                "sections",
                origin,
                Outcome::Fixed,
                "lost_sizes",
            )
            .detail(note.why)
        }));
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
