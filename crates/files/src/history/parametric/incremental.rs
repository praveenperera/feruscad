//! Reuse completed work based on the inputs read by each rebuild stage.

use std::collections::{BTreeMap, BTreeSet};

use super::{Checker, Formula, Key, Parameters, ParametricModel, RebuildError, Rebuilt, Status};

/// Work performed by [ParametricModel::rebuild_from], in the new model's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RebuildReport {
    /// Parts built from their definitions.
    pub rebuilt_parts: Vec<Key>,
    /// Parts copied from the previous build, sharing their solids.
    pub reused_parts: Vec<Key>,
    /// Whether placements were computed again, including any mate solve.
    pub solved_mates: bool,
    /// Requirements passed to the verdict evaluator. Outside checks retain the
    /// current model's status, just as in a full rebuild.
    pub rechecked_requirements: Vec<Key>,
    /// Measurements or failures copied from the previous build.
    pub reused_requirements: Vec<Key>,
}

struct Inputs<'a> {
    old: &'a Parameters,
    new: &'a Parameters,
}

impl Inputs<'_> {
    /// Whether a name without a size of its own stands for the same letters, font or outlines. None
    /// for one that has a size.
    fn same_content(&self, key: &Key) -> Option<bool> {
        let [old, new] = [self.old, self.new].map(|own| (own.content(key), own.drawing(key)));
        let is_size = old == (None, None) && new == (None, None);
        (!is_size).then_some(old == new)
    }

    // Choices and printer rules lower to equations. No geometry or mate reads
    // the calibration directly, so unrelated calibration edits are harmless.
    fn unchanged(&self, key: &Key) -> bool {
        self.same_content(key).unwrap_or_else(|| {
            matches!((self.old.value(key), self.new.value(key)), (Ok(a), Ok(b))
                if a.dimension == b.dimension && a.value.to_bits() == b.value.to_bits())
        })
    }

    fn check_unchanged(&self, name: &Key, check: &super::Check) -> bool {
        self.old.is_fit_of(name) == self.new.is_fit_of(name)
            && self.old.is_keeps_clear(name) == self.new.is_keeps_clear(name)
            && check.parameters().iter().all(|key| {
                if let Some(is_same) = self.same_content(key) {
                    return is_same;
                }
                // Rounding slack can change even when cancellation leaves the
                // resolved quantity unchanged.
                let f = Formula::of(key);
                matches!((self.old.worked(&f), self.new.worked(&f)), (Ok(a), Ok(b))
                    if a.value.dimension == b.value.dimension
                    && a.value.value.to_bits() == b.value.value.to_bits()
                    && a.largest.to_bits() == b.largest.to_bits())
            })
    }
}

impl ParametricModel {
    /// Rebuild with the same semantics as [Self::rebuild], sharing unchanged
    /// parts, placements and computed verdicts with an immutable prior build.
    /// The models need not have the same parts or requirement order.
    pub fn rebuild_from(
        &self,
        previous: &Rebuilt,
    ) -> Result<(Rebuilt, RebuildReport), RebuildError> {
        let old = previous.model();
        let inputs = Inputs {
            old: old.parameters(),
            new: self.parameters(),
        };
        let mut report = RebuildReport::default();
        let prior_parts: BTreeMap<_, _> = old
            .parts()
            .iter()
            .zip(previous.parts())
            .map(|(plan, part)| (&plan.name, (plan, part)))
            .collect();
        let mut parts = Vec::with_capacity(self.parts().len());
        let mut reused = BTreeSet::new();
        for plan in self.parts() {
            if let Some(&(before, part)) = prior_parts.get(&plan.name)
                && before == plan
                && plan.parameters().iter().all(|key| inputs.unchanged(key))
            {
                parts.push(part.clone());
                reused.insert(&plan.name);
                report.reused_parts.push(plan.name.clone());
            } else {
                parts.push(plan.built(inputs.new)?);
                report.rebuilt_parts.push(plan.name.clone());
            }
        }

        let prior_places: BTreeMap<_, _> = previous.placed().iter().map(|p| (&p.name, p)).collect();
        let same_part = |name: &Key| {
            prior_places
                .get(name)
                .is_some_and(|p| reused.contains(&previous.parts()[p.part].name))
        };
        // PlacedPart stores a part index. Even implicit occurrences must be
        // regenerated when the part list changes order.
        let same_indices = self
            .parts()
            .iter()
            .map(|p| &p.name)
            .eq(old.parts().iter().map(|p| &p.name));
        let placed = if same_indices
            && self
                .parts()
                .iter()
                .zip(old.parts())
                .all(|(a, b)| (a.place.is_none() && b.place.is_none()) || reused.contains(&a.name))
            && self.occurrences() == old.occurrences()
            && self.mates() == old.mates()
            && self.mates().iter().all(|mate| {
                same_part(&mate.stays.of)
                    && same_part(&mate.moves.of)
                    && mate
                        .sizes()
                        .iter()
                        .all(|s| s.formula.parameters().iter().all(|k| inputs.unchanged(k)))
            }) {
            previous.placed.clone()
        } else {
            report.solved_mates = true;
            self.placed(&parts)?
        };
        let mut built = self.finish_assembly(parts, placed)?;
        report.solved_mates |= !self.nested_occurrences().is_empty();
        // Compare final poses after the entire solve, including moves
        // propagated along mate chains and occurrences rebound to other parts.
        let stable: BTreeSet<_> = built
            .placed
            .iter()
            .filter(|p| {
                let name = &built.parts[p.part].name;
                reused.contains(name)
                    && prior_places.get(&p.name).is_some_and(|before| {
                        before.place == p.place && previous.parts()[before.part].name == *name
                    })
            })
            .map(|p| &p.name)
            .collect();

        let prior_checks: BTreeMap<_, _> = old
            .requirements()
            .map(|(req, status)| (&req.name, (req, status)))
            .collect();
        for (row, (req, current)) in self.requirements().enumerate() {
            if *current == Status::Declared {
                continue;
            }
            if let Some(&(before, status)) = prior_checks.get(&req.name)
                && before == req
                && matches!(
                    status,
                    Status::Measured
                        | Status::Failed {
                            by: Checker::Rebuild,
                            ..
                        }
                )
                && inputs.check_unchanged(&req.name, &req.check)
                // another class of a fit can have the same gap
                && old.is_held_slide(before) == self.is_held_slide(req)
                && req
                    .check
                    .geometry()
                    .is_none_or(|(part, _)| reused.contains(part))
                && req
                    .check
                    .placed()
                    .into_iter()
                    .all(|name| stable.contains(name))
            {
                built.model.status[row] = status.clone();
                report.reused_requirements.push(req.name.clone());
            } else {
                if let Some(status) = built.verdict(row) {
                    built.model.status[row] = status;
                }
                report.rechecked_requirements.push(req.name.clone());
            }
        }
        Ok((built, report))
    }
}
