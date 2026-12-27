//! Numbers that stay with the things in a model, whatever they are called

use std::collections::BTreeMap;
use std::fmt;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident, $word:literal;)*) => {
        $(
            $(#[$doc])*
            ///
            /// It stays through every change and every new name, and nothing else in the model ever
            /// gets it, also after the thing is gone
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(u32);

            impl From<u32> for $name {
                fn from(number: u32) -> Self {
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
    /// Which part it is, as the one body that its steps make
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
            Self::Body(own) => own.fmt(f),
            Self::Occurrence(own) => own.fmt(f),
            Self::Mate(own) => own.fmt(f),
            Self::Requirement(own) => own.fmt(f),
            Self::Output(own) => own.fmt(f),
        }
    }
}

/// The ids of one kind of thing by its name now
#[derive(Clone, Debug)]
pub(super) struct Numbered<N, I> {
    known: BTreeMap<N, I>,
    /// The number of the next new one. It never goes back, so no id comes twice
    next: u32,
}

impl<N, I> Default for Numbered<N, I> {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            next: 1,
        }
    }
}

impl<N: Ord + Clone, I: Copy + From<u32>> Numbered<N, I> {
    /// The ids for these names: the known ones for those that were there, and new ones for others
    #[must_use]
    pub(super) fn with(&self, names: impl IntoIterator<Item = N>) -> Self {
        let mut next = self.next;
        let known = names.into_iter().map(|name| {
            let id = self.known.get(&name).copied().unwrap_or_else(|| {
                let id = I::from(next);
                next += 1;
                id
            });
            (name, id)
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
        all.find(|own| *own.1 == id).map(|own| own.0)
    }

    pub(super) fn has(&self, id: I) -> bool
    where
        I: PartialEq,
    {
        self.name_of(id).is_some()
    }

    pub(super) fn get(&self, name: &N) -> Option<I> {
        self.known.get(name).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
