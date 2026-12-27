//! `RSeSegInfo`, the list of all segments of a document

use eyre::{Result, ensure};

use super::super::bytes::{Id, Reader, Writer};
use super::Version;

/// One segment as the registry tells of it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Name that the metadata repeats
    pub name: Vec<u16>,
    /// Identifier that the metadata repeats
    pub segment: Id,
    /// Identifier of the revision
    pub revision: Id,
    /// A number of unknown use
    pub value: u32,
    /// Counts of the segment
    pub counts: Counts,
    /// Family of the segment, such as `PmDcSegmentType`
    pub kind: Vec<u16>,
    /// Two numbers of unknown use
    pub kind_state: [u8; 8],
    /// Version of the records
    pub version: Version,
    /// One if nothing in the segment points at another segment
    pub closed: u32,
    /// The segments that this one points at
    pub objects: Vec<Object>,
    /// The records that it points at
    pub nodes: Vec<Node>,
}

/// Six numbers, of which the control part explains three
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Zero, and two numbers of unknown use
    pub unknown: [u32; 3],
    /// Records of the segment
    pub records: u32,
    /// Another number of unknown use, never above the one before
    pub unknown_records: u32,
    /// One more than there are nodes
    pub nodes: u32,
}

/// Another segment that a segment points at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object {
    /// Identifier of the revision
    pub revision: Id,
    /// Zero in every measured object
    pub reserved: [u8; 9],
    /// The other segment
    pub segment: Id,
    /// How many of the nodes lead there
    pub nodes: u32,
    /// One more than there are nodes at the last object, and zero at the others
    pub end: u32,
}

/// A record of another segment that a segment points at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    /// Place of the revision in section 8 of the metadata
    pub revision: u16,
    /// Place of the segment among the objects
    pub object: u16,
    /// Place of the record's class in the first list of the registry
    pub class: u16,
    /// Place of the class that points at it in the second list
    pub holder: u16,
    /// A signed number that looks like a distance between two places in the memory of the writer
    pub stale: [u8; 8],
    /// High half of the record's own number
    pub high: u16,
    /// Zero in every measured node
    pub reserved: u16,
    /// Low half of the record's own number, which is all that the record itself repeats
    pub record: u16,
}

/// The whole stream in the layout of database schema 31
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry {
    /// All segments
    pub entries: Vec<Entry>,
    /// Two numbers of unknown use
    pub state: [u8; 4],
    /// The classes that nodes lead to, and the classes that they start from
    pub keys: [Vec<Id>; 2],
}

impl Registry {
    /// Reads the stream to its last byte
    pub fn read(stream: &[u8]) -> Result<Self> {
        let mut r = Reader::new(stream);
        let count = r.u32()?;
        let entries = (0..count)
            .map(|_| read_entry(&mut r))
            .collect::<Result<_>>()?;
        let state = r.array()?;
        let mut list = || -> Result<Vec<Id>> {
            let count = r.u32()?;
            (0..count).map(|_| r.id()).collect()
        };
        let keys = [list()?, list()?];
        r.finish()?;
        let registry = Self {
            entries,
            state,
            keys,
        };
        ensure!(
            registry.write() == stream,
            "the registry does not write back the same bytes"
        );
        Ok(registry)
    }

    /// Writes the stream
    pub fn write(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.len(self.entries.len());
        for entry in &self.entries {
            write_entry(&mut w, entry);
        }
        w.put(&self.state);
        for list in &self.keys {
            w.len(list.len());
            for key in list {
                w.put(&key.0);
            }
        }
        w.into_bytes()
    }
}

fn write_entry(w: &mut Writer, entry: &Entry) {
    w.utf16(&entry.name)
        .put(&entry.segment.0)
        .put(&entry.revision.0)
        .u32(entry.value);
    w.len(entry.objects.len());
    for value in entry.counts.unknown {
        w.u32(value);
    }
    w.u32(entry.counts.records)
        .u32(entry.counts.unknown_records)
        .u32(entry.counts.nodes);
    w.utf16(&entry.kind)
        .put(&entry.kind_state)
        .put(&entry.version.0)
        .u32(entry.closed);
    for object in &entry.objects {
        w.put(&object.revision.0)
            .put(&object.reserved)
            .put(&object.segment.0)
            .u32(object.nodes)
            .u32(object.end);
    }
    for node in &entry.nodes {
        w.u16(node.revision)
            .u16(node.object)
            .u16(node.class)
            .u16(node.holder)
            .put(&node.stale)
            .u16(node.high)
            .u16(node.reserved)
            .u16(node.record);
    }
}

fn read_entry(r: &mut Reader<'_>) -> Result<Entry> {
    let name = r.utf16()?;
    let segment = r.id()?;
    let revision = r.id()?;
    let value = r.u32()?;
    let objects = r.count()?;
    let counts = Counts {
        unknown: [r.u32()?, r.u32()?, r.u32()?],
        records: r.u32()?,
        unknown_records: r.u32()?,
        nodes: r.u32()?,
    };
    let kind = r.utf16()?;
    let kind_state = r.array()?;
    let version = Version(r.array()?);
    let closed = r.u32()?;
    let objects: Vec<_> = (0..objects)
        .map(|_| {
            Ok(Object {
                revision: r.id()?,
                reserved: r.array()?,
                segment: r.id()?,
                nodes: r.u32()?,
                end: r.u32()?,
            })
        })
        .collect::<Result<_>>()?;
    // only the last object tells how many nodes follow, and tells one more than there are
    let nodes = objects
        .last()
        .map_or(0, |object| object.end.saturating_sub(1));
    ensure!(nodes <= 1_000_000, "{nodes} nodes cannot be right");
    let nodes = (0..nodes)
        .map(|_| {
            Ok(Node {
                revision: r.u16()?,
                object: r.u16()?,
                class: r.u16()?,
                holder: r.u16()?,
                stale: r.array()?,
                high: r.u16()?,
                reserved: r.u16()?,
                record: r.u16()?,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Entry {
        name,
        segment,
        revision,
        value,
        counts,
        kind,
        kind_state,
        version,
        closed,
        objects,
        nodes,
    })
}
