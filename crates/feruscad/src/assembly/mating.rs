//! How the mates of an assembly were asked for, so that others can solve them again

use std::sync::atomic::{AtomicU64, Ordering};

use feruscad_kernel::Placement;

use super::{Assembly, Mate};
use crate::digest::{Digested, Digester};
use crate::group::RigidGroup;
use crate::name::Name;
use crate::parametric::{ScopeError, ScopeTag};
use crate::part::Part;
use crate::place::Move;

/// One solution of the mates of an assembly. No two of a process have the same
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MatingId(u64);

impl MatingId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Who chose the place of a part or a rigid group
///
/// It is no part of a digest, which has the place itself
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlacedBy {
    Author,
    /// These mates, which give another place after an edit
    Mates(MatingId),
}

impl PlacedBy {
    /// The same for something in a group that `above` placed. Mates that move the group come last
    pub(crate) fn under(self, above: Self) -> Self {
        match above {
            Self::Author => self,
            Self::Mates(_) => above,
        }
    }
}

/// An assembly as its mates found it, with the mates and what was held
#[derive(Clone, Debug)]
pub(crate) struct Mating {
    id: MatingId,
    /// Groups come before what is in them
    parts: Vec<Mated>,
    /// The groups that mates cannot take apart
    rigid: Vec<Name>,
    held: Vec<String>,
    mates: Vec<Mate>,
}

/// A part of the assembly
#[derive(Clone, Debug)]
pub(crate) struct Mated {
    pub(crate) name: Name,
    /// Where it was before the mates
    pub(crate) start: Placement,
    /// Whether that came from mates of an earlier solution
    pub(crate) was_mated: bool,
    pub(crate) motion: Motion,
}

impl Mated {
    fn is_moved(&self) -> bool {
        self.motion != Motion::Still
    }
}

/// What the mates do with a part
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    /// It is held, or nothing moves it
    Still,
    /// Mates name it as the one that moves
    Mated,
    /// It goes along with this part or group, which mates move
    Carried(String),
}

impl Mating {
    pub(super) fn new(assembly: &Assembly, held: &[&str], mates: &[Mate]) -> Self {
        let nodes = assembly.carried();
        // to hold or to move a part of a rigid group does so with all of that
        let body_of = |name: &str| {
            let node = nodes.iter().find(|own| own.name == name);
            node.map(super::Carried::body)
        };
        let still: Vec<&str> = held.iter().filter_map(|name| body_of(name)).collect();
        let moving: Vec<&str> = mates
            .iter()
            .filter_map(|mate| {
                let [stays, moves] = [&mate.stays, &mate.moves].map(|seat| body_of(&seat.part));
                moves.filter(|_| moves != stays)
            })
            .collect();
        let motion_of = |name: &str, by: &[&str]| {
            let leads = |own: &&&str| still.contains(*own) || moving.contains(*own);
            match by.iter().find(leads) {
                Some(lead) if still.contains(lead) => Motion::Still,
                Some(&lead) if lead == name => Motion::Mated,
                Some(&lead) => Motion::Carried(lead.into()),
                None => Motion::Still,
            }
        };
        let starts = assembly.tree.walk().map(|visited| visited.world);
        let parts = nodes.iter().zip(starts).filter_map(|(node, start)| {
            let mut parts = assembly.parts.iter();
            let part = parts.find(|own| own.name().as_str() == node.name)?;
            Some(Mated {
                name: part.name().clone(),
                start,
                was_mated: part.placed_by() != PlacedBy::Author,
                motion: motion_of(node.name, &node.by),
            })
        });
        Self {
            id: MatingId::next(),
            parts: parts.collect(),
            rigid: assembly
                .rigid
                .iter()
                .map(|own| own.name().clone())
                .collect(),
            held: held.iter().map(|&name| name.into()).collect(),
            mates: mates.to_vec(),
        }
    }

    /// The parts of the assembly, which know from here on whether mates have placed them
    pub(super) fn parts_after(&self, parts: &[Part]) -> Vec<Part> {
        let after = |part: &Part| part.under(self.placed(part.name()));
        parts.iter().map(after).collect()
    }

    /// The same for its rigid groups, which move as a whole
    pub(super) fn groups_after(&self, groups: &[RigidGroup]) -> Vec<RigidGroup> {
        let after = |group: &RigidGroup| {
            let above = group.part_names().map(|name| self.placed(name));
            group
                .clone()
                .under(above.fold(PlacedBy::Author, PlacedBy::under))
        };
        groups.iter().map(after).collect()
    }

    /// What it did to a part
    fn placed(&self, name: &Name) -> PlacedBy {
        match self.part(name) {
            Some(own) if own.is_moved() => PlacedBy::Mates(self.id),
            _ => PlacedBy::Author,
        }
    }

    /// Whether a part has its place from these mates, or is told about as one that others had placed
    pub(crate) fn accounts_for(&self, part: &Part) -> bool {
        let own = self.part(part.name());
        match part.placed_by() {
            PlacedBy::Author => true,
            // a part that joined a group after the mates had moved it is none of those that they moved
            PlacedBy::Mates(by) if by == self.id => own.is_some_and(|own| own.is_moved()),
            PlacedBy::Mates(_) => own.is_some_and(|own| own.was_mated),
        }
    }

    pub(crate) fn parts(&self) -> &[Mated] {
        &self.parts
    }

    pub(crate) fn part(&self, name: &Name) -> Option<&Mated> {
        self.parts.iter().find(|own| own.name == *name)
    }

    pub(crate) fn rigid(&self) -> &[Name] {
        &self.rigid
    }

    pub(crate) fn held(&self) -> &[String] {
        &self.held
    }

    pub(crate) fn mates(&self) -> &[Mate] {
        &self.mates
    }

    /// The scope behind the sizes of all mates
    pub(crate) fn tag(&self) -> ScopeTag {
        ScopeTag::all(self.mates.iter().map(Mate::tag))
    }
}

impl Assembly {
    /// Refuses mates whose parameters are of another scope than those of each other or of the parts
    pub(super) fn check_scopes(&self, mates: &[Mate]) -> Result<(), ScopeError> {
        let sizes = ScopeTag::all(mates.iter().map(Mate::tag));
        if sizes == ScopeTag::Literal {
            return Ok(());
        }
        let parts = self.parts.iter().map(Part::tag);
        sizes.with(ScopeTag::all(parts)).unmixed()
    }
}

impl Digested for Mating {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            id: _,
            parts,
            rigid,
            held,
            mates,
        } = self;
        d.all(&[parts, rigid, held, mates]);
    }
}

impl Digested for Mated {
    fn digest_into(&self, d: &mut Digester) {
        let Self {
            name,
            start,
            was_mated,
            motion,
        } = self;
        d.all(&[name, &Move(start.map()), was_mated]);
        match motion {
            Motion::Still => d.text("still"),
            Motion::Mated => d.text("mated"),
            Motion::Carried(by) => {
                d.text("carried");
                d.text(by);
            }
        }
    }
}
