//! Names and colors are attributes. Each part has a chain of them per kind, and one list of the
//! chains, while all parts of a file share one definition per kind

use std::collections::HashMap;

use super::{Index, Kind, Numbers, Records, Run, Schema, whole};
use crate::adapters::parasolid::look::{Color, Name, Spelling};

/// The room for chains in the list of a part, as files of Parasolid have it
const ROOM: usize = 20;

/// What an attribute of the writer can say
#[derive(Clone, Copy)]
pub(super) enum Tag<'a> {
    Name(&'a Name),
    Color(Color),
}

/// The definitions that the writer uses, with the numbers and rules that files of Parasolid give them
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    WideName,
    Color,
}

impl Sort {
    const ALL: [Self; 3] = [Self::Name, Self::WideName, Self::Color];

    fn identifier(self) -> &'static str {
        match self {
            Self::Name => "SDL/TYSA_NAME",
            Self::WideName => "SDL/TYSA_UNAME",
            Self::Color => "SDL/TYSA_COLOUR",
        }
    }

    fn number(self) -> u32 {
        match self {
            Self::Name => 8017,
            Self::WideName => 8038,
            Self::Color => 8001,
        }
    }

    /// What happens to the attribute when its owner is split, merged, moved or changed
    fn actions(self) -> [u8; 8] {
        match self {
            Self::Name | Self::WideName => [0; 8],
            Self::Color => [0, 0, 0, 0, 3, 5, 0, 0],
        }
    }

    /// Whether an owner may have it, in the order assembly, body, instance, shell, face, loop, edge,
    /// vertex, group, surface, curve, point, region and fin
    fn allows(self, owner: usize) -> bool {
        match self {
            Self::Name | Self::WideName => owner < 13,
            Self::Color => matches!(owner, 4 | 6),
        }
    }

    /// The kind of its one field: real numbers, characters or wide characters
    fn field(self) -> u8 {
        match self {
            Self::Name => 3,
            Self::WideName => 10,
            Self::Color => 2,
        }
    }
}

impl Tag<'_> {
    fn sort(self) -> Sort {
        match self {
            Self::Name(Name(Spelling::Narrow(_))) => Sort::Name,
            Self::Name(Name(Spelling::Wide(_))) => Sort::WideName,
            Self::Color(_) => Sort::Color,
        }
    }
}

/// All attributes of one part. An owner has one at most
pub(super) struct Tags<'a> {
    all: Vec<(Index, Tag<'a>)>,
    /// The attribute of each owner
    of: HashMap<Index, Index>,
    attributes: Run,
    values: Run,
    /// The list of the chains and its room, or nothing for a part without attributes
    list: Run,
}

impl<'a> Tags<'a> {
    pub(super) fn new(all: Vec<(Index, Tag<'a>)>, numbers: &mut Numbers) -> Self {
        let attributes = numbers.run(all.len());
        Self {
            of: (all.iter().enumerate())
                .map(|(i, &(owner, _))| (owner, attributes.at(i)))
                .collect(),
            attributes,
            values: numbers.run(all.len()),
            list: numbers.run(if all.is_empty() { 0 } else { 2 }),
            all,
        }
    }

    /// The first attribute of an entity, if it has one
    pub(super) fn of(&self, owner: Index) -> Index {
        self.of.get(&owner).copied().unwrap_or(Index::NONE)
    }

    pub(super) fn count(&self) -> u32 {
        whole(self.all.len())
    }

    /// The list of the chains of the part
    pub(super) fn chains(&self) -> Index {
        self.list.head()
    }

    /// The places of the attributes of a kind among those of the part
    fn places(&self, sort: Sort) -> Vec<usize> {
        let own = self.all.iter().enumerate();
        own.filter(|(_, (_, tag))| tag.sort() == sort)
            .map(|(i, _)| i)
            .collect()
    }

    /// The attributes, with numbers that follow the `highest` one of the shape
    pub(super) fn write(
        &self,
        out: &mut Records,
        part: Index,
        highest: u32,
        definitions: &Definitions,
    ) {
        if self.all.is_empty() {
            return;
        }
        let mut heads = Vec::new();
        for sort in Sort::ALL {
            let places = self.places(sort);
            heads.extend(places.first().map(|&i| self.attributes.at(i)));
            let at = |k: usize| {
                let place = places.get(k);
                place.map_or(Index::NONE, |&i| self.attributes.at(i))
            };
            for (k, &i) in places.iter().enumerate() {
                let (owner, tag) = self.all[i];
                out.start_open(Kind::Attribute, 1, self.attributes.at(i))
                    .int(highest + 1 + whole(i))
                    .pointer(definitions.of(sort))
                    .pointer(owner)
                    .none(2)
                    .pointer(at(k + 1))
                    .pointer(k.checked_sub(1).map_or(Index::NONE, at))
                    .pointer(self.values.at(i));
                value(out, tag, self.values.at(i));
            }
        }
        out.start(Kind::List, self.list.at(0))
            .int(0)
            .pointer(part)
            .none(2)
            .int(4)
            .int(whole(heads.len()))
            .int(whole(ROOM))
            .int(0)
            .pointer(self.list.at(1))
            .pointer(self.list.at(1))
            .int(1)
            .logical(false);
        out.start_open(Kind::Parts, whole(ROOM), self.list.at(1))
            .int(whole(heads.len()))
            .none(1);
        for &head in &heads {
            out.pointer(head);
        }
        out.none(ROOM - heads.len());
    }
}

fn value(out: &mut Records, tag: Tag<'_>, own: Index) {
    match tag {
        Tag::Name(Name(Spelling::Narrow(text))) => {
            out.start_open(Kind::Characters, whole(text.len()), own);
            out.characters(text);
        }
        Tag::Name(Name(Spelling::Wide(text))) => {
            out.start_open(Kind::WideCharacters, whole(text.len()), own);
            for &c in text {
                out.short(c);
            }
        }
        Tag::Color(color) => {
            out.start_open(Kind::Reals, 3, own).vector(color.shares());
        }
    }
}

/// The definitions of a file: those that any of its parts uses
pub(super) struct Definitions(Vec<(Sort, Run)>);

impl Definitions {
    pub(super) fn new<'a>(
        parts: impl Iterator<Item = &'a Tags<'a>> + Clone,
        numbers: &mut Numbers,
    ) -> Self {
        let is_used = |sort| {
            let mut all = parts.clone().flat_map(|t| &t.all);
            all.any(|(_, tag)| tag.sort() == sort)
        };
        let used = Sort::ALL.into_iter().filter(|&sort| is_used(sort));
        Self(used.map(|sort| (sort, numbers.run(2))).collect())
    }

    fn of(&self, sort: Sort) -> Index {
        let own = self.0.iter().find(|(s, _)| *s == sort);
        own.expect("`Definitions::new` has all that a part uses")
            .1
            .head()
    }

    /// Whether a name has characters that the older schema lacks
    pub(super) fn has_wide_names(&self) -> bool {
        self.0.iter().any(|(sort, _)| *sort == Sort::WideName)
    }

    pub(super) fn write(&self, out: &mut Records, schema: Schema) {
        for &(sort, own) in &self.0 {
            let identifier = sort.identifier();
            out.start_open(Kind::AttributeId, whole(identifier.len()), own.at(1));
            out.characters(identifier);
            out.start_open(Kind::AttributeDefinition, 1, own.head())
                .none(1)
                .pointer(own.at(1))
                .int(sort.number());
            for action in sort.actions() {
                out.byte(action);
            }
            if schema == Schema::V13006 {
                out.none(1);
            }
            for owner in 0..14 {
                out.logical(sort.allows(owner));
            }
            out.byte(sort.field());
        }
    }
}

/// The start that bodies and assemblies share. `highest` is the highest number of an entity of the
/// shape alone
pub(super) fn part_header(
    out: &mut Records,
    own: Index,
    highest: u32,
    reference: Index,
    tags: &Tags<'_>,
    construction_fields: usize,
) {
    out.int(highest + tags.count())
        .pointer(tags.of(own))
        .pointer(tags.chains())
        .none(construction_fields)
        .real(1000.)
        .real(1e-8)
        .pointer(reference)
        .none(2)
        .byte(1)
        .none(1);
}
