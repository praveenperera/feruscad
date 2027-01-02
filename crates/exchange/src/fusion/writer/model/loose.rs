//! Sketches of the source whose rules leave their points ways to move

use feruscad_files::parametric::{Key, SketchState};

use crate::{Origin, Outcome, Transfer};

/// A sketch whose first guesses decide where its points are, and not only its rules
pub(in super::super) struct Loose {
    pub(super) step: Key,
    /// In how many ways the points can move, which is never 0
    pub(super) freedom: usize,
}

impl Loose {
    pub(super) fn all(states: &[SketchState]) -> Vec<Self> {
        let loose = states.iter().filter(|own| own.freedom > 0);
        loose
            .map(|own| Self {
                step: own.feature.clone(),
                freedom: own.freedom,
            })
            .collect()
    }

    pub fn transfer(&self) -> Transfer {
        super::super::evidence(
            self.step.as_str(),
            "sketch",
            Origin::Generated,
            Outcome::Unsupported,
            "under_constrained_sketch",
        )
        .detail(format!("{} degrees of freedom", self.freedom))
    }
}
