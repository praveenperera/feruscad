//! What every kind of document has around its segments: the registry, the database and the compound file

use std::collections::BTreeMap;

use eyre::Result;

use super::{
    bytes::{Id, Writer},
    document::{Container, Item, Segment},
    lineage::Table,
    links::Links,
    properties,
    records::Drawn,
    rse::{
        Version,
        bulk::{Bulk, Record},
        meta::{Block, Meta, Section, TypeEntry},
        registry::{Counts, Entry, Node, Object, Registry},
    },
};

/// The version of records that FerusCAD writes, as Inventor 2021 does
pub const VERSION: Version = Version([0, 0, 25, 0, 0, 0, 0, 0]);

/// Last identifier of the metadata, which all nine segments of the control part share
pub const TERMINAL: Id = Id::hex("a4e64497d111d88d00082998bedddc09");
/// First identifier of the records, which all nine segments of the control part share
pub const PREFIX: Id = Id::hex("9ec22ba4d411e80160002db3ee29fbb0");
/// Third number of the metadata head in eight of the nine segments, all but the one with the solid
const HEAD_STATE: u32 = 16;
/// The same number where the solid is
const BREP_HEAD_STATE: u32 = 80;

/// What a file calls itself towards other files
///
/// An assembly finds a part by both identifiers. The database, `UFRxDoc` and the property sets all repeat them
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    /// Stays the same over the life of the file
    pub document: Id,
    /// Changes with each save
    pub revision: Id,
}

impl Identity {
    /// Pair a stable document identifier with a content-derived revision identifier
    pub fn for_part(document: [u8; 32], revision: [u8; 32]) -> Self {
        let mut doc = [0; 16];
        let mut rev = [0; 16];
        doc.copy_from_slice(&document[..16]);
        rev.copy_from_slice(&revision[..16]);
        Self {
            document: Id(doc),
            revision: Id(rev),
        }
    }

    /// An identity that depends on nothing but the text, so that the same input writes the same file
    pub fn named(text: &str) -> Self {
        let id = |salt: u64| {
            // FNV-1a is enough, since the file key already includes a digest
            let half = |salt: u64| {
                text.bytes()
                    .fold(0xcbf2_9ce4_8422_2325 ^ salt, |hash, byte| {
                        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                    })
            };
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&half(salt).to_le_bytes());
            bytes[8..].copy_from_slice(&half(salt + 1).to_le_bytes());
            Id(bytes)
        };
        Self {
            document: id(1),
            revision: id(3),
        }
    }

    /// Identifier of the `index`th segment
    fn segment(&self, index: usize) -> Id {
        let mut id = self.document;
        id.0[15] ^= index as u8 + 1;
        id
    }
}

/// Kind of a document
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An `.ipt` file
    Part,
    /// An `.iam` file
    Assembly,
}

impl Kind {
    /// The class that marks the compound file and the document's subtype, in stored order
    pub const fn class(self) -> Id {
        match self {
            Self::Part => Id::hex("90b4294db249d01193c37e0706000000"),
            Self::Assembly => Id::hex("e1810fe6b349d01193c37e0706000000"),
        }
    }
}

/// One segment before it gets its tables
pub struct Draft {
    /// Name that other segments use
    pub name: &'static str,
    /// Family from the registry
    pub kind: &'static str,
    /// What follows the letter in the names of both streams
    pub token: &'static str,
    /// All records, and the records of other segments that they point at
    pub drawn: Drawn,
}

/// Counts and lists that grow over all segments of a document
#[derive(Default)]
struct Shared {
    /// Records of each class up to here
    totals: BTreeMap<Id, u32>,
    /// Classes that nodes lead to, and classes that they start from
    keys: [Vec<Id>; 2],
}

fn place(list: &mut Vec<Id>, id: Id) -> u16 {
    let known = list.iter().position(|other| *other == id);
    known.unwrap_or_else(|| {
        list.push(id);
        list.len() - 1
    }) as u16
}

/// Writes a document
pub fn write(
    kind: Kind,
    identity: Identity,
    name: &str,
    subject: &str,
    links: &Links,
    drafts: Vec<Draft>,
) -> Result<Vec<u8>> {
    let mut shared = Shared::default();
    let (entries, segments): (Vec<_>, Vec<_>) = drafts
        .into_iter()
        .enumerate()
        .map(|(index, draft)| segment(identity, index, draft, &mut shared))
        .unzip();
    let registry = Registry {
        entries,
        state: [0; 4],
        keys: shared.keys,
    };
    let mut database = Writer::default();
    database
        .put(&identity.document.0)
        .u32(31)
        .put(&VERSION.0)
        .put(&[0; 8])
        .put(&VERSION.0)
        .put(&[0; 8])
        .text("");
    let mut revisions = Writer::default();
    revisions
        .u32(3)
        .u32(1)
        .put(&identity.revision.0)
        .u32(0)
        .u16(0);

    let nothing = Id([0; 16]);
    let storage = |path: &str, class| Item {
        path: path.into(),
        class,
        content: None,
    };
    let stream = |path: String, content| Item {
        path,
        class: nothing,
        content: Some(content),
    };
    let mut items = vec![
        storage("/", kind.class()),
        storage("/RSeStorage", nothing),
        // the storage of the database repeats the class of the document
        storage("/RSeStorage/V1", kind.class()),
        stream("/RSeStorage/V1/RSeDb".into(), database.into_bytes()),
        stream("/RSeStorage/RSeSegInfo".into(), registry.write()),
        stream(
            "/RSeStorage/RSeDbRevisionInfo".into(),
            revisions.into_bytes(),
        ),
        stream("/UFRxDoc".into(), links.write(kind, identity)),
    ];
    items.extend(
        properties::sets(kind, identity, name, subject)
            .into_iter()
            .map(|(name, set)| stream(format!("/{name}"), set)),
    );
    if kind == Kind::Part {
        // a count of zero in the control part, and nobody has seen it with anything else
        items.push(stream("/Protein".into(), vec![0; 4]));
    }
    for segment in segments {
        items.push(stream(
            format!("/RSeStorage/M{}", segment.token),
            segment.meta.write(),
        ));
        items.push(stream(
            format!("/RSeStorage/B{}", segment.token),
            segment.bulk.write(),
        ));
    }
    Container { items }.write()
}

/// Sections 7, 8 and 10 of the metadata, and the objects and nodes of the registry, which say the same again
struct Outside {
    pairs: Section,
    revisions: Section,
    entries: Section,
    objects: Vec<Object>,
    nodes: Vec<Node>,
}

fn outside(identity: Identity, drawn: &Drawn, keys: &mut [Vec<Id>; 2]) -> Outside {
    let mut objects: Vec<Object> = vec![];
    let mut nodes = vec![];
    for foreign in &drawn.foreign {
        let segment = identity.segment(foreign.segment);
        if objects.last().is_none_or(|last| last.segment != segment) {
            assert!(
                objects.iter().all(|object| object.segment != segment),
                "references to one segment must follow each other"
            );
            objects.push(Object {
                revision: identity.revision,
                reserved: [0; 9],
                segment,
                nodes: 0,
                end: 0,
            });
        }
        let group = (objects.len() - 1) as u16;
        objects.last_mut().expect("one was just added").nodes += 1;
        nodes.push(Node {
            revision: group,
            object: group,
            class: place(&mut keys[0], foreign.class),
            holder: place(&mut keys[1], foreign.holder),
            stale: [0; 8],
            high: (foreign.record >> 16) as u16,
            reserved: 0,
            record: foreign.record as u16,
        });
    }
    if let Some(last) = objects.last_mut() {
        last.end = nodes.len() as u32 + 1;
    }
    let [mut pairs, mut revisions, mut entries] =
        [Writer::default(), Writer::default(), Writer::default()];
    for (group, object) in objects.iter().enumerate() {
        pairs.put(&object.segment.0).put(&object.revision.0);
        revisions
            .put(&object.revision.0)
            .u16(group as u16)
            .u16(object.nodes as u16);
    }
    for node in &nodes {
        entries
            .u16(node.revision)
            .u16(node.high)
            .u16(0)
            .u16(node.record);
    }
    let counted = |count: usize, w: Writer| Section {
        discriminator: count as u32,
        payload: w.into_bytes(),
    };
    Outside {
        pairs: counted(objects.len(), pairs),
        revisions: counted(objects.len(), revisions),
        entries: counted(nodes.len(), entries),
        objects,
        nodes,
    }
}

/// Section 6 of a segment that was saved once, as the two smallest segments of the control part have it
fn single_revision(identity: Identity, last: u32) -> Section {
    let mut w = Writer::default();
    w.put(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
        .u32(last)
        .u16(1)
        .put(&identity.revision.0)
        .u32(0)
        .u16(1)
        .u32(0)
        .u16(1);
    Section {
        discriminator: 1,
        payload: w.into_bytes(),
    }
}

fn segment(
    identity: Identity,
    index: usize,
    draft: Draft,
    shared: &mut Shared,
) -> (Entry, Segment) {
    let id = identity.segment(index);
    let outside = outside(identity, &draft.drawn, &mut shared.keys);
    let mut used: Vec<Id> = vec![];
    let mut blocks = Vec::new();
    let mut stored = Vec::new();
    for (block, (class, payload)) in draft.drawn.records.into_iter().enumerate() {
        blocks.push(Block {
            stored: true,
            len: payload.len() as u32,
        });
        *shared.totals.entry(class).or_default() += 1;
        stored.push(Record {
            block,
            type_index: place(&mut used, class).into(),
            id: class,
            payload,
            repeats_len: true,
            trailer: vec![0],
        });
    }
    let table = Table::of(&used);
    let (discriminator, payload) = table.discriminator_and_payload();
    let types = table.entries.iter().map(|entry| TypeEntry {
        id: entry.class,
        revision: entry.revision,
        bases: entry.bases.len() as u32,
        reserved: 0,
        total: shared.totals.get(&entry.class).copied().unwrap_or(0),
    });
    let records = blocks.len() as u32;
    let mut header = Writer::default();
    header.u16(8).put(&[0; 8]).put(&VERSION.0);
    let mut body_header = Writer::default();
    // one group of saves, and a last number that nobody has explained
    body_header
        .u32(records)
        .u16(1)
        .u32(outside.nodes.len() as u32 + 1)
        .u32(0);
    let solid = draft.kind == "PmBrepSegmentType";
    let meta = Meta {
        marker: b"RSe Meta Stream Version 8".to_vec(),
        header: header.into_bytes().try_into().expect("18 bytes"),
        name: draft.name.encode_utf16().collect(),
        segment: id,
        state: [records, 0, if solid { BREP_HEAD_STATE } else { HEAD_STATE }],
        times: [Vec::new(), Vec::new()],
        body_header: body_header.into_bytes().try_into().expect("14 bytes"),
        blocks,
        // the first revision, before which no number was given
        section2: vec![[0; 10]],
        section3: vec![],
        types: types.collect(),
        reverse: [
            Section {
                discriminator,
                payload,
            },
            single_revision(identity, records),
            outside.pairs,
            outside.revisions,
            Section::default(),
            outside.entries,
            Section {
                discriminator: 18,
                payload: vec![0; 72],
            },
        ],
        terminal: TERMINAL,
    };
    let mut trailer = Writer::default();
    trailer.i32(-1).u16(1).u32(1).u32(0);
    let bulk = Bulk {
        prefix: PREFIX.0,
        envelope: 4,
        records: stored,
        trailer: trailer.into_bytes(),
    };
    let entry = Entry {
        name: meta.name.clone(),
        segment: id,
        revision: identity.revision,
        value: 0,
        counts: Counts {
            unknown: [0; 3],
            records,
            unknown_records: 0,
            nodes: outside.nodes.len() as u32 + 1,
        },
        kind: draft.kind.encode_utf16().collect(),
        kind_state: [0; 8],
        version: meta.version(),
        closed: u32::from(outside.nodes.is_empty()),
        objects: outside.objects,
        nodes: outside.nodes,
    };
    let segment = Segment {
        token: draft.token.into(),
        kind: draft.kind.into(),
        meta,
        bulk,
    };
    (entry, segment)
}
