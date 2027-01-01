//! The named sizes that the sections of a loft only have as numbers
//!
//! The corners of many sections often follow from sizes through a formula that no parameter can have,
//! and then the sections stay as they are when somebody edits these sizes. That belongs to the loft
//! and so to each part that is made of it, wherever the source states the loft

use std::collections::{BTreeMap, BTreeSet};

use super::{IntentKind, ItemId, Key, Lower, Node, Origin, Outcome, Site, Span, Transfer, expand};

/// Where the source states a loft, with the sizes that it lost
type LossyLoft = (Span, Vec<Key>);

#[derive(Default)]
pub(super) struct LostSizes {
    lofts: BTreeMap<Site, LossyLoft>,
    parts: BTreeMap<Key, BTreeSet<LossyLoft>>,
}

impl LostSizes {
    /// What each part lost
    pub(super) fn into_parts(self) -> impl Iterator<Item = (Key, LossyLoft)> {
        let parts = self.parts.into_iter();
        parts.flat_map(|(part, lofts)| lofts.into_iter().map(move |loft| (part.clone(), loft)))
    }
}

/// Whether a loft fills straight walls between drawings on planes, and not a smooth skin
fn joins_sections(loft: &Node) -> bool {
    let sections = loft.arg(0).and_then(Node::items);
    sections.is_some_and(|items| items.iter().any(|own| own.call() == "section"))
}

impl Lower<'_> {
    /// Keeps the sizes that the sections of a loft lost on their way through its arguments
    pub(super) fn note_loft(&mut self, loft: &Node, trail: &expand::Trail) {
        if !joins_sections(loft) {
            return;
        }
        let names: Vec<_> = self.lost_sizes(trail).into_iter().cloned().collect();
        if !names.is_empty() {
            self.lost.lofts.insert(loft.site(), (loft.span, names));
        }
    }

    /// Gives a part the losses of all lofts that it is made of
    pub(super) fn note_lofts_of(&mut self, part: &Node) {
        let Some((_, name)) = part.any_part_raw_and_key() else {
            return;
        };
        if self.lost.lofts.is_empty() || !self.scope.includes(&super::Owner::Part(name.clone())) {
            return;
        }
        let mut made_of = BTreeMap::new();
        part.calls(&mut made_of, &super::Owner::Global);
        let lofts = made_of.keys().filter_map(|site| self.lost.lofts.get(site));
        let lofts: BTreeSet<_> = lofts.cloned().collect();
        if !lofts.is_empty() {
            self.lost.parts.entry(name).or_default().extend(lofts);
        }
    }
}

/// The transfer about a loft in something of the model
pub(super) fn transfer(source: &super::Source, of: ItemId, (loft, names): &LossyLoft) -> Transfer {
    let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
    Transfer {
        what: IntentKind::Equations,
        of,
        origin: Origin::Authored,
        outcome: Outcome::Fixed,
        why: format!(
            "line {}: the sections of a loft only keep the present values of {}",
            source.place(loft.start).line,
            names.join(", ")
        ),
    }
}
