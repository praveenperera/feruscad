//! How the mates of an assembly were asked for, so that others can solve them again

use feruscad_kernel::Placement;

use super::{Assembly, Mate};
use crate::digest::{Digested, Digester};
use crate::name::Name;
use crate::parametric::{ScopeError, ScopeTag};
use crate::part::Part;
use crate::place::Move;

/// An assembly as its mates found it, with the mates and what was held
#[derive(Clone, Debug)]
pub(crate) struct Mating {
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
                was_mated: part.is_placed_by_mates(),
                motion: motion_of(node.name, &node.by),
            })
        });
        Self {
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
        let is_moved = |part: &Part| {
            let own = self.part(part.name());
            own.is_some_and(|own| own.motion != Motion::Still)
        };
        let after = |part: &Part| {
            if is_moved(part) {
                part.placed_by_mates()
            } else {
                part.clone()
            }
        };
        parts.iter().map(after).collect()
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
