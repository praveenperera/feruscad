//! What every kind of document has around its segments: the registry, the database and the compound file

use color_eyre::eyre::Result;

use crate::{
    bytes::{Id, Writer},
    document::{Container, Item, Segment},
    links::Links,
    properties,
    rse::{
        Packing, Version,
        bulk::{Bulk, Record},
        meta::{Block, Meta, Section, TypeEntry},
        registry::{Entry, Registry},
    },
};

/// The version of records that this trial writes, as Inventor 2021 does
pub const VERSION: Version = Version([0, 0, 25, 0, 0, 0, 0, 0]);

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
    /// An identity that depends on nothing but the text, so that the same input writes the same file
    pub fn named(text: &str) -> Self {
        let id = |salt: u64| {
            // FNV-1a is enough, since this only has to tell the files of one trial apart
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
    /// All records with their classes
    pub records: Vec<(Id, Vec<u8>)>,
    /// A record of another segment that this one points at
    pub foreign: Option<Foreign>,
}

/// A record of another segment
pub struct Foreign {
    /// Place of the segment in the document
    pub segment: usize,
    /// Low half of the record's number there
    pub record: u16,
}

/// Writes a document
pub fn write(
    kind: Kind,
    identity: Identity,
    name: &str,
    links: &Links,
    drafts: Vec<Draft>,
) -> Result<Vec<u8>> {
    let segments: Vec<_> = drafts
        .into_iter()
        .enumerate()
        .map(|(index, draft)| segment(identity, index, draft))
        .collect();
    let entries = segments.iter().map(|segment| Entry {
        name: segment.meta.name.clone(),
        segment: segment.meta.segment,
        revision: identity.revision,
        value: 0,
        state: [0; 24],
        kind: segment.kind.encode_utf16().collect(),
        kind_state: [0; 8],
        version: segment.meta.version(),
        last: 0,
        objects: vec![],
        nodes: vec![],
    });
    let registry = Registry {
        entries: entries.collect(),
        state: [0; 4],
        keys: [vec![], vec![]],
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

    let storage = |path: &str, class| Item {
        path: path.into(),
        class,
        content: None,
    };
    let stream = |path: String, content| Item {
        path,
        class: [0; 16],
        content: Some(content),
    };
    let mut items = vec![
        storage("/", kind.class().0),
        storage("/RSeStorage", [0; 16]),
        storage("/RSeStorage/V1", [0; 16]),
        stream("/RSeStorage/V1/RSeDb".into(), database.into_bytes()),
        stream("/RSeStorage/RSeSegInfo".into(), registry.write()),
        stream(
            "/RSeStorage/RSeDbRevisionInfo".into(),
            revisions.into_bytes(),
        ),
        stream("/UFRxDoc".into(), links.write(kind, identity)),
    ];
    items.extend(
        properties::sets(kind, identity, name)
            .into_iter()
            .map(|(name, set)| stream(format!("/{name}"), set)),
    );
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

/// Sections 7, 8 and 10, which lead to a record of another segment
fn foreign(identity: Identity, foreign: Option<Foreign>) -> [Section; 3] {
    let Some(Foreign { segment, record }) = foreign else {
        return Default::default();
    };
    let section = |w: Writer| Section {
        discriminator: 1,
        payload: w.into_bytes(),
    };
    let [mut pairs, mut revisions, mut entries] =
        [Writer::default(), Writer::default(), Writer::default()];
    pairs
        .put(&identity.segment(segment).0)
        .put(&identity.revision.0);
    revisions.put(&identity.revision.0).u16(0).u16(1);
    entries.u32(0).u16(0).u16(record);
    [section(pairs), section(revisions), section(entries)]
}

fn segment(identity: Identity, index: usize, draft: Draft) -> Segment {
    let id = identity.segment(index);
    let mut types: Vec<TypeEntry> = Vec::new();
    let mut blocks = Vec::new();
    let mut stored = Vec::new();
    for (block, (id, payload)) in draft.records.into_iter().enumerate() {
        let type_index = types
            .iter()
            .position(|entry| entry.id == id)
            .unwrap_or_else(|| {
                types.push(TypeEntry {
                    id,
                    opaque: [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                });
                types.len() - 1
            });
        blocks.push(Block {
            stored: true,
            len: payload.len() as u32,
        });
        stored.push(Record {
            block,
            type_index,
            id,
            payload,
            repeats_len: true,
            trailer: vec![0],
        });
    }
    let mut header = Writer::default();
    header.u16(8).put(&[0; 8]).put(&VERSION.0);
    let mut body_header = Writer::default();
    // the first number is one more than there are records in every real file
    body_header.len(blocks.len() + 1).put(&[0; 10]);
    let [pairs, revisions, entries] = foreign(identity, draft.foreign);
    let indexes = (0..types.len() as u16).flat_map(u16::to_le_bytes).collect();
    let meta = Meta {
        marker: b"RSe Meta Stream Version 8".to_vec(),
        header: header.into_bytes().try_into().expect("18 bytes"),
        name: draft.name.encode_utf16().collect(),
        segment: id,
        state: [0; 12],
        times: [Vec::new(), Vec::new()],
        packing: Packing::Zlib,
        body_header: body_header.into_bytes().try_into().expect("14 bytes"),
        blocks,
        section2: vec![],
        section3: vec![],
        types,
        reverse: [
            Section {
                discriminator: 0,
                payload: indexes,
            },
            Section {
                discriminator: 1,
                payload: Vec::new(),
            },
            pairs,
            revisions,
            Section::default(),
            entries,
            Section {
                discriminator: 18,
                payload: vec![0; 72],
            },
        ],
        terminal: id,
    };
    let bulk = Bulk {
        prefix: id.0,
        envelope: 4,
        packing: Packing::Zlib,
        records: stored,
        trailer: vec![0xff; 4],
    };
    Segment {
        token: draft.token.into(),
        kind: draft.kind.into(),
        meta,
        bulk,
    }
}
