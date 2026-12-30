//! Which losses that other writers have do not happen here
//!
//! The list of losses says for every target what a fixed boundary would no longer follow. This writer
//! keeps some of these forms as sketches

use std::collections::BTreeSet;

use crate::Transfer;

/// The forms that sketches keep, alone, turned around an axis, repeated on a circle or swept
const KEPT: [&str; 32] = [
    "computed_profile_2d",
    "profile_loop",
    "path",
    "slot",
    "regular_polygon",
    "shape",
    "shape_operand",
    "cone",
    "sphere",
    "revolve",
    "pattern",
    "ring_pattern",
    "mechanical",
    "mechanical_operand",
    "external_gear",
    "internal_gear",
    "planetary_sun",
    "planetary_planet",
    "planetary_ring",
    "pressure_angle",
    "backlash",
    "root_clearance",
    "tip_cut",
    "undercut",
    "profile_shift",
    "gives_way",
    "threaded_rod",
    "thread_cutter",
    "meshed_worm",
    "surface_stock",
    "surface_motion",
    "surface_boolean",
];

/// Losses by whether a complete history avoids them
#[derive(Clone, Debug, Default)]
pub struct Losses {
    /// Those of forms that no history here can keep
    pub certain: Vec<Transfer>,
    /// Those of forms that only a stored body loses
    pub avoided: Vec<Transfer>,
}

impl Losses {
    pub fn of(all: Vec<Transfer>) -> Self {
        let is_kept = |loss: &Transfer| KEPT.contains(&loss.reason);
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

    /// The losses of an export with these transfers, which name every stored feature
    pub fn after(self, transfers: &[Transfer]) -> Vec<Transfer> {
        let stored: BTreeSet<&str> = transfers
            .iter()
            .filter(|own| own.reason == "stored_body")
            .map(|own| own.item.as_str())
            .collect();
        let Self { certain, avoided } = self;
        let happened = avoided
            .into_iter()
            .filter(|loss| stored.contains(loss.item.as_str()));
        certain.into_iter().chain(happened).collect()
    }
}
