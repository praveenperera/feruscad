//! Numbers that stay with the things in a model, whatever they are called

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroU32;

use thiserror::Error;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident, $word:literal;)*) => {
        $(
            $(#[$doc])*
            ///
            /// It stays through every change and every new name, and nothing else in the model ever
            /// gets it, also after the thing is gone
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(NonZeroU32);

            impl $name {
                /// The number behind it, which is only unique among the ids of this kind in one model
                pub fn number(self) -> NonZeroU32 {
                    self.0
                }
            }

            impl From<$name> for NonZeroU32 {
                fn from(own: $name) -> Self {
                    own.0
                }
            }

            impl From<NonZeroU32> for $name {
                fn from(number: NonZeroU32) -> Self {
                    Self(number)
                }
            }

            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(f, concat!($word, "-{}"), self.0)
                }
            }
        )*
    };
}

ids! {
    /// Which parameter it is
    ParamId, "param";
    /// Which sketch it is
    SketchId, "sketch";
    /// Which step it is
    FeatureId, "feature";
    /// Which part it is, whatever bodies it has
    PartId, "part";
    /// Which body of a part it is
    BodyId, "body";
    /// Which copy of a part it is
    OccurrenceId, "occurrence";
    /// Which mate it is
    MateId, "mate";
    /// Which requirement it is
    RequirementId, "requirement";
    /// Which file it is that a model gives
    OutputId, "output";
}

/// What something is about
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "each is the id of one kind of thing")]
pub enum ItemId {
    /// All of the model
    Model,
    Param(ParamId),
    Sketch(SketchId),
    Feature(FeatureId),
    Part(PartId),
    Body(BodyId),
    Occurrence(OccurrenceId),
    Mate(MateId),
    Requirement(RequirementId),
    Output(OutputId),
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model => f.write_str("model"),
            Self::Param(own) => own.fmt(f),
            Self::Sketch(own) => own.fmt(f),
            Self::Feature(own) => own.fmt(f),
            Self::Part(own) => own.fmt(f),
            Self::Body(own) => own.fmt(f),
            Self::Occurrence(own) => own.fmt(f),
            Self::Mate(own) => own.fmt(f),
            Self::Requirement(own) => own.fmt(f),
            Self::Output(own) => own.fmt(f),
        }
    }
}

// Clones and renames carry the same allocation. Independent edits of a snapshot
// get different allocations even when they draw the same number.
type Lineage = std::sync::Arc<()>;

/// The ids of one kind of thing by its name now
#[derive(Clone, Debug)]
pub(super) struct Numbered<N, I> {
    known: BTreeMap<N, (I, Lineage)>,
    /// The number of the next new one. It never goes back, so no id comes twice
    next: NonZeroU32,
}

impl<N, I> Default for Numbered<N, I> {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            next: NonZeroU32::MIN,
        }
    }
}

impl<N: Ord + Clone, I: Copy + From<NonZeroU32>> Numbered<N, I> {
    fn allocate(next: &mut NonZeroU32) -> I {
        let id = I::from(*next);
        *next = next
            .checked_add(1)
            .expect("a model never has that many ids");
        id
    }

    /// The ids for these names: the known ones for those that were there, and new ones for others
    #[must_use]
    pub(super) fn with(&self, names: impl IntoIterator<Item = N>) -> Self {
        let mut next = self.next;
        let known = names.into_iter().map(|name| {
            let binding = self
                .known
                .get(&name)
                .cloned()
                .unwrap_or_else(|| (Self::allocate(&mut next), Lineage::default()));
            (name, binding)
        });
        Self {
            known: known.collect(),
            next,
        }
    }

    /// The same with another name for one of them, which keeps its id
    #[must_use]
    pub(super) fn renamed(mut self, from: &N, to: N) -> Self {
        if let Some(id) = self.known.remove(from) {
            self.known.insert(to, id);
        }
        self
    }

    /// What the thing with an id is called now
    pub(super) fn name_of(&self, id: I) -> Option<&N>
    where
        I: PartialEq,
    {
        let mut all = self.known.iter();
        all.find_map(|(name, (own, _))| (*own == id).then_some(name))
    }

    pub(super) fn has(&self, id: I) -> bool
    where
        I: PartialEq,
    {
        self.name_of(id).is_some()
    }

    pub(super) fn get(&self, name: &N) -> Option<I> {
        self.known.get(name).map(|(id, _)| *id)
    }

    pub(super) fn shares_any_lineage_with(&self, other: &Self) -> bool {
        let live: BTreeSet<_> = self
            .known
            .values()
            .map(|(_, lineage)| Lineage::as_ptr(lineage))
            .collect();
        other
            .known
            .values()
            .any(|(_, lineage)| live.contains(&Lineage::as_ptr(lineage)))
    }

    /// Shared allocations claim their live ids first, regardless of number or path.
    /// Below `previous.next`, unmatched items adopt an unclaimed live id at the
    /// same path or get a fresh id. At or above `previous.next`, they keep their
    /// number unless `allow_path_above_next` lets them adopt a live id by path.
    /// Numbers freed at or above the counter can go to other new items.
    pub(super) fn reconcile(
        &mut self,
        previous: &Self,
        allow_path_above_next: bool,
        item: fn(I) -> ItemId,
        changes: &mut BTreeMap<ItemId, ItemId>,
    ) where
        I: Ord + Into<NonZeroU32>,
    {
        self.next = self.next.max(previous.next);
        // Reserve all shared allocations before looking at paths. A rename
        // can leave its old path occupied by a different item.
        let mut live: BTreeMap<_, _> = previous
            .known
            .values()
            .map(|(id, lineage)| (Lineage::as_ptr(lineage), *id))
            .collect();
        let mut claimed = BTreeSet::new();
        let mut unmatched = Vec::new();
        let mut available = BTreeSet::new();
        let mut adopt = |id: &mut I, target: I| {
            if *id != target {
                // A fresh source may have numbered an existing item above
                // the project counter. Its unused number can go to a new item.
                if (*id).into() >= previous.next {
                    available.insert(*id);
                }
                changes.insert(item(*id), item(target));
                *id = target;
            }
        };
        for (name, (id, lineage)) in &mut self.known {
            if let Some(target) = live.remove(&Lineage::as_ptr(lineage)) {
                claimed.insert(target);
                adopt(id, target);
            } else {
                unmatched.push((name, id));
            }
        }

        let mut conflicts = Vec::new();
        for (name, id) in unmatched {
            let below_next = (*id).into() < previous.next;
            if (below_next || allow_path_above_next)
                && let Some(target) = previous.get(name)
                && claimed.insert(target)
            {
                adopt(id, target);
            } else if below_next {
                conflicts.push(id);
            }
        }
        for id in conflicts {
            let fresh = available
                .pop_first()
                .unwrap_or_else(|| Self::allocate(&mut self.next));
            changes.insert(item(*id), item(fresh));
            *id = fresh;
        }
    }

    /// The same with every name replaced, where no two names may become one
    #[must_use]
    pub(super) fn rebound(self, name: impl Fn(N) -> N) -> Self {
        let known = self.known.into_iter().map(|(own, id)| (name(own), id));
        Self {
            known: known.collect(),
            next: self.next,
        }
    }

    pub(super) fn snapshot(&self) -> NumberedSnapshot<N>
    where
        I: Into<NonZeroU32>,
    {
        let entries = self.known.iter();
        NumberedSnapshot {
            entries: entries
                .map(|(name, (id, _))| (name.clone(), (*id).into().get()))
                .collect(),
            next: self.next.get(),
        }
    }

    /// The table that was stored, with new ids for the names that it does not have
    pub(super) fn restored(
        kind: &'static str,
        own: NumberedSnapshot<N>,
        names: Vec<N>,
    ) -> Result<Self, IdTableError>
    where
        N: ItemPath,
    {
        let next = NonZeroU32::new(own.next).filter(|next| next.get() <= MOST_NEXT);
        let next = next.ok_or(IdTableError::Next {
            kind,
            next: own.next,
        })?;
        let there: BTreeSet<&N> = names.iter().collect();
        let mut taken: BTreeMap<u32, String> = BTreeMap::new();
        let mut known = BTreeMap::new();
        for (name, id) in own.entries {
            let path = name.path();
            let Some(number) = NonZeroU32::new(id).filter(|id| *id < next) else {
                return Err(IdTableError::OutOfRange {
                    kind,
                    name: path,
                    id,
                    next: own.next,
                });
            };
            if !there.contains(&name) {
                return Err(IdTableError::Unknown { kind, name: path });
            }
            if let Some(other) = taken.insert(id, path.clone()) {
                return Err(IdTableError::Shared {
                    kind,
                    id,
                    names: [other, path],
                });
            }
            known.insert(name, (I::from(number), Lineage::default()));
        }
        let missing = names.len() - known.len();
        if missing > (MOST_NEXT - own.next) as usize {
            return Err(IdTableError::Next {
                kind,
                next: own.next,
            });
        }
        Ok(Self { known, next }.with(names))
    }
}

/// The highest `next` that a stored table may have, so that an edited file cannot use up all numbers
const MOST_NEXT: u32 = 1 << 31;

/// The numbers behind the ids of one kind of thing, to store them and to get the same ids back
///
/// It is unchecked. [`ParametricModel::from_parts_with_ids`] looks whether it fits a model
///
/// [`ParametricModel::from_parts_with_ids`]: super::parametric::ParametricModel::from_parts_with_ids
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberedSnapshot<N> {
    /// The id of each thing that is there, by its name
    pub entries: BTreeMap<N, u32>,
    /// The number of the next new thing. All ids below it were given out, also those of things that
    /// are gone
    pub next: u32,
}

impl<N> Default for NumberedSnapshot<N> {
    fn default() -> Self {
        Self {
            entries: BTreeMap::new(),
            next: 1,
        }
    }
}

/// Why stored ids are not those of a model
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum IdTableError {
    /// The number of the next new thing is 0, or so high that hardly any is left
    #[error("the next {kind} id cannot be {next}")]
    Next {
        /// The kind of thing
        kind: &'static str,
        /// The number
        next: u32,
    },
    /// An id that no model can have given out
    #[error("the {kind} {name} has the id {id}, and ids go from 1 to below {next}")]
    OutOfRange {
        /// The kind of thing
        kind: &'static str,
        /// The thing
        name: String,
        /// Its id
        id: u32,
        /// The number of the next new thing
        next: u32,
    },
    /// Two things with one id
    #[error("{} and {} have the same {kind} id {id}", .names[0], .names[1])]
    Shared {
        /// The kind of thing
        kind: &'static str,
        /// The id
        id: u32,
        /// The things
        names: [String; 2],
    },
    /// One thing with two ids
    #[error("the {kind} {name} has two ids")]
    Twice {
        /// The kind of thing
        kind: &'static str,
        /// The thing
        name: String,
    },
    /// An id for something that is not in the model
    #[error("there is an id for the {kind} {name}, which is not in the model")]
    Unknown {
        /// The kind of thing
        kind: &'static str,
        /// The thing
        name: String,
    },
}

/// A name that says where a thing is in a model
pub(super) trait ItemPath {
    /// Such as `hole of plate in bracket`
    fn path(&self) -> String;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table<const N: usize>(entries: [(&'static str, u32); N], next: u32) -> Stored {
        let entries = entries.into_iter().collect();
        NumberedSnapshot { entries, next }
    }

    type Stored = NumberedSnapshot<&'static str>;

    impl ItemPath for &str {
        fn path(&self) -> String {
            (*self).into()
        }
    }

    fn restored(
        own: Stored,
        names: &[&'static str],
    ) -> Result<Numbered<&'static str, ParamId>, IdTableError> {
        Numbered::restored("param", own, names.to_vec())
    }

    #[test]
    fn a_stored_table_comes_back_with_its_retired_ids() {
        let first: Numbered<&str, ParamId> = Numbered::default().with(["a", "b", "c"]);
        let now = first.with(["a", "c"]).with(["a", "c", "d"]);
        let stored = now.snapshot();
        assert_eq!(stored, table([("a", 1), ("c", 3), ("d", 4)], 5));
        let back = restored(stored.clone(), &["a", "c", "d"]).unwrap();
        assert_eq!(back.snapshot(), stored);
        // a thing without a stored id gets a new one
        let more = restored(stored, &["a", "b", "c", "d"]).unwrap();
        assert_eq!(more.get(&"b").unwrap().to_string(), "param-5");
    }

    #[test]
    fn a_stale_table_cannot_reissue_a_retired_number_even_under_its_old_name() {
        let first: Numbered<&str, ParamId> = Numbered::default().with(["a", "b"]);
        let later = first.with(["a", "c"]);
        let mut incoming = restored(first.snapshot(), &["a", "b"]).unwrap();
        let mut changes = BTreeMap::new();
        incoming.reconcile(&later, true, ItemId::Param, &mut changes);
        assert_eq!(incoming.snapshot(), table([("a", 1), ("b", 4)], 5));
        assert_eq!(changes.len(), 1);
    }

    #[test]
    fn filling_missing_entries_must_leave_a_readable_counter() {
        let result = restored(table([], MOST_NEXT), &["a"]);
        assert!(matches!(result, Err(IdTableError::Next { .. })));
        let full = restored(table([], MOST_NEXT - 1), &["a"]).unwrap();
        let full = full.snapshot();
        assert_eq!(full.next, MOST_NEXT);
        assert!(restored(full, &["a"]).is_ok());
    }

    #[test]
    fn a_table_that_no_model_can_have_is_refused() {
        let refused = |own, names: &[&'static str]| restored(own, names).unwrap_err();
        for (id, next) in [(0, 2), (2, 2), (3, 2)] {
            let why = refused(table([("a", id)], next), &["a"]);
            assert!(matches!(why, IdTableError::OutOfRange { .. }), "{why}");
        }
        for next in [0, MOST_NEXT + 1, u32::MAX] {
            let why = refused(table([], next), &["a"]);
            assert_eq!(
                why,
                IdTableError::Next {
                    kind: "param",
                    next
                }
            );
        }
        let why = refused(table([("a", 1), ("b", 1)], 2), &["a", "b"]);
        assert!(matches!(why, IdTableError::Shared { id: 1, .. }), "{why}");
        let why = refused(table([("a", 1), ("b", 2)], 3), &["a"]);
        assert!(matches!(why, IdTableError::Unknown { .. }), "{why}");
    }

    #[test]
    fn an_id_stays_with_a_new_name_and_never_comes_back() {
        let first: Numbered<&str, ParamId> = Numbered::default().with(["width", "wall"]);
        let wall = first.get(&"wall").unwrap();
        assert_eq!(wall.to_string(), "param-2");
        let renamed = first.renamed(&"wall", "shell");
        assert_eq!(
            (renamed.get(&"shell"), renamed.get(&"wall")),
            (Some(wall), None)
        );
        // the name is free again, and a new thing with it is another thing
        let gone = renamed.with(["width"]);
        let again = gone.with(["width", "shell"]);
        assert_eq!(again.get(&"shell").unwrap().to_string(), "param-3");
    }
}
