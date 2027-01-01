//! Sorts the rules of a sketch by the step of a search that can check them first

use std::collections::BTreeMap;

use super::super::recipe::{Part, Rule};

/// A curve or point whose match the search picks. All curves come before the points
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pick {
    Curve(usize),
    Point(usize),
}

impl Pick {
    /// The last one that a rule needs, or nothing for a rule about the origin alone
    pub(super) fn last_of(rule: Rule) -> Option<Self> {
        let picks = rule.parts().into_iter().filter_map(|part| match part {
            Part::Origin => None,
            Part::Curve(own) => Some(Self::Curve(own.index())),
            Part::Point(own) => Some(Self::Point(own.index())),
        });
        picks.max()
    }
}

/// Some rules by the last pick that each one needs
pub(super) fn by_last_pick<T: Copy>(
    all: impl Iterator<Item = T>,
    rule: impl Fn(T) -> Rule,
) -> BTreeMap<Option<Pick>, Vec<T>> {
    let mut by_pick: BTreeMap<_, Vec<T>> = BTreeMap::new();
    for own in all {
        by_pick
            .entry(Pick::last_of(rule(own)))
            .or_default()
            .push(own);
    }
    by_pick
}
