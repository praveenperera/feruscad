//! `RSeSegInfo`, the list of all segments of a document

use color_eyre::eyre::{Result, ensure};

use super::Version;
use crate::bytes::{Id, Reader, Writer};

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
    /// Six numbers of unknown use
    pub state: [u8; 24],
    /// Family of the segment, such as `PmDcSegmentType`
    pub kind: Vec<u16>,
    /// Two numbers of unknown use
    pub kind_state: [u8; 8],
    /// Version of the records
    pub version: Version,
    /// A number of unknown use
    pub last: u32,
    /// Objects and what is known of them: 49 bytes each
    pub objects: Vec<[u8; OBJECT]>,
    /// Nodes of unknown use: 22 bytes each
    pub nodes: Vec<[u8; NODE]>,
}

const OBJECT: usize = 16 + 9 + 16 + 4 + 4;
const NODE: usize = 4 + 2 * 2 + 6 * 2 + 2;

/// The whole stream in the layout of database schema 31
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registry {
    /// All segments
    pub entries: Vec<Entry>,
    /// Two numbers of unknown use
    pub state: [u8; 4],
    /// Two lists of identifiers of unknown use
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
            w.utf16(&entry.name)
                .put(&entry.segment.0)
                .put(&entry.revision.0)
                .u32(entry.value);
            w.len(entry.objects.len())
                .put(&entry.state)
                .utf16(&entry.kind);
            w.put(&entry.kind_state)
                .put(&entry.version.0)
                .u32(entry.last);
            for part in entry.objects.iter().map(|object| object.as_slice()) {
                w.put(part);
            }
            for node in &entry.nodes {
                w.put(node);
            }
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

fn read_entry(r: &mut Reader<'_>) -> Result<Entry> {
    let name = r.utf16()?;
    let segment = r.id()?;
    let revision = r.id()?;
    let value = r.u32()?;
    let objects = r.count()?;
    let state = r.array()?;
    let kind = r.utf16()?;
    let kind_state = r.array()?;
    let version = Version(r.array()?);
    let last = r.u32()?;
    let objects: Vec<[u8; OBJECT]> = (0..objects).map(|_| r.array()).collect::<Result<_>>()?;
    // only the last object tells how many nodes follow, and tells one more than there are
    let nodes = objects.last().map_or(0, |object| {
        u32::from_le_bytes(object[OBJECT - 4..].try_into().expect("four bytes")).saturating_sub(1)
    });
    ensure!(nodes <= 1_000_000, "{nodes} nodes cannot be right");
    let nodes = (0..nodes).map(|_| r.array()).collect::<Result<_>>()?;
    Ok(Entry {
        name,
        segment,
        revision,
        value,
        state,
        kind,
        kind_state,
        version,
        last,
        objects,
        nodes,
    })
}
