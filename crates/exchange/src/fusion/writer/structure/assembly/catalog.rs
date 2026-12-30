//! The two segments that list all components and occurrences again: the table of components with
//! their versions, and the tree that a person sees

use std::collections::BTreeMap;

use eyre::{OptionExt, Result, bail, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::package::Package;
use super::super::segment::{Segment, Type};
use super::base::Host;
use super::records::Into;
use super::texts::Renamed;

/// The table that finds all aspects by the key of their record
const TABLE: u64 = 0;
/// The list of all components
const COMPONENTS: u64 = 1;
/// The component of the whole design
pub const ROOT: u64 = 2;
/// The aspects of a component
const COMPONENT_ASPECTS: u64 = 3;
/// Ties the component to its occurrences
const LINK: u64 = 4;
/// The list of all occurrences
const INSTANCES: u64 = 5;
/// The occurrence of the whole design
const INSTANCE: u64 = 6;
/// The aspects of an occurrence
const INSTANCE_ASPECTS: u64 = 7;

const COMPONENT_LIST: usize = 48;
const INSTANCE_LIST: usize = 26;
const LINK_LIST: usize = 10 + 15 + 4;
const TABLE_LIST: usize = 18;

/// Types whose records only differ in blank bytes between the version that the format library
/// writes and the newer one. Only files of the newer one have several components
const NEWER: [(&str, u32); 5] = [
    ("D956D02C-2806-4E57-8B2E-EFA323A5C2B8", 1),
    ("F01D16CF-95D5-4239-A488-00448AC88023", 1),
    ("96E1B59A-1989-4493-AA92-67E6072135F6", 1),
    ("596618BE-CD74-4BC9-A627-2DA799696C2D", 1),
    ("F3E2665C-F3E1-4BA7-8676-8B90579B56D3", 2),
];

/// What the table of components notes about a version of an occurrence
const ASPECTS: [&str; 6] = [
    "Appearance",
    "Geometry",
    "PhysicalMaterial",
    "Properties",
    "StructureChange",
    "Transform",
];

/// The record of a component or an occurrence in the table, and the one with its aspects
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// The component or occurrence
    pub own: u64,
    aspects: u64,
}

/// The table of components of a design
#[derive(Clone, Debug)]
pub struct Catalog {
    segment: Segment,
    path: String,
    /// All aspects by the key of what they are about
    aspects: BTreeMap<String, u64>,
    components: Vec<u64>,
    instances: Vec<u64>,
}

fn key(id: u64) -> String {
    format!("1_{id}")
}

/// A reference into another segment
fn across(out: &mut Writer, id: u64, into: Into) -> &mut Writer {
    out.u8(1).u64(id).raw(&[0, 1]).u32(into as u32)
}

/// Changes a list of references that starts at a place
fn list_with(body: &[u8], at: usize, change: impl FnOnce(&mut Vec<u64>)) -> Result<Vec<u8>> {
    let mut r = Reader::at(body, at);
    let ids = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a list has a gap"));
    let mut ids = ids.collect::<Result<Vec<_>>>()?;
    change(&mut ids);
    let mut out = Writer(body[..at].to_vec());
    out.count(ids.len())?;
    for id in ids {
        out.reference(id);
    }
    out.raw(r.rest());
    Ok(out.0)
}

/// Reads the table of aspects, and says where its rows end
fn table(segment: &Segment) -> Result<(BTreeMap<String, u64>, usize)> {
    let mut r = Reader::at(&segment.get(TABLE)?.body, TABLE_LIST);
    let rows = (0..r.count(15)?).map(|_| {
        let id = r
            .reference()?
            .ok_or_eyre("the table of aspects has a gap")?;
        Ok((r.utf16()?, id))
    });
    let rows = rows.collect::<Result<_>>()?;
    Ok((rows, r.position()))
}

/// The aspects of an entry with a new key
fn aspects(body: &[u8], old: &str, new: &str) -> Result<Vec<u8>> {
    let mut end = Writer::default();
    end.utf16(old)?;
    let own = body.strip_suffix(end.0.as_slice());
    let mut out = Writer(own.ok_or_eyre("aspects have another key")?.to_vec());
    out.utf16(new)?;
    Ok(out.0)
}

impl Catalog {
    /// Opens the table of a design without solids
    pub fn open(package: &Package) -> Result<Self> {
        let (path, mut segment) = Segment::of(package, "ACT")?;
        for (kind, version) in NEWER {
            segment.set_version(kind, version)?;
        }
        let instance = segment.get_mut(INSTANCE)?;
        ensure!(
            instance.body.pop() == Some(0),
            "the occurrence of the design has another end"
        );

        let (mut known, _) = table(&segment)?;
        let solids: BTreeMap<_, _> = known
            .iter()
            .filter(|(key, _)| key.starts_with("0_"))
            .map(|(key, id)| (key.clone(), *id))
            .collect();
        known.retain(|key, _| !solids.contains_key(key));
        let mut catalog = Self {
            segment,
            path,
            aspects: known,
            components: Vec::new(),
            instances: Vec::new(),
        };
        catalog.put_table()?;
        catalog.segment.remove(&solids.into_values().collect());
        Ok(catalog)
    }

    fn put_table(&mut self) -> Result<()> {
        let end = table(&self.segment)?.1;
        let record = self.segment.get_mut(TABLE)?;
        let mut out = Writer(record.body[..TABLE_LIST].to_vec());
        out.count(self.aspects.len())?;
        for (key, &id) in &self.aspects {
            out.reference(id).utf16(key)?;
        }
        out.raw(&record.body[end..]);
        record.replace(out.0)
    }

    /// Takes two numbers for a component or an occurrence
    pub fn reserve(&mut self) -> Entry {
        Entry {
            own: self.segment.reserve(),
            aspects: self.segment.reserve(),
        }
    }

    /// Takes the number of what ties a component to its occurrences
    pub fn reserve_link(&mut self) -> u64 {
        self.segment.reserve()
    }

    fn like(&mut self, id: u64, record: u64, body: Vec<u8>) -> Result<()> {
        let kind = self.segment.type_of(self.segment.get(record)?).clone();
        self.segment.add(id, &kind, body, None)
    }

    fn note(
        &mut self,
        entry: Entry,
        (part, record, old): (&Segment, u64, &str),
        renamed: &Renamed,
    ) -> Result<()> {
        let new = key(entry.own);
        let mut body = aspects(&part.get(record)?.body, old, &new)?;
        renamed.apply(&mut body)?;
        self.like(entry.aspects, COMPONENT_ASPECTS, body)?;
        self.aspects.insert(new, entry.aspects);
        Ok(())
    }

    /// Adds a component with the solids of its part
    pub fn component(&mut self, part: &Segment, of: Component, renamed: &Renamed) -> Result<()> {
        let mut out = Writer::default();
        out.zeros(10).reference(of.link).utf16(&key(of.entry.own))?;
        across(&mut out, of.aggregate, Into::Design)
            .utf16(of.name)?
            .u8(0);
        self.like(of.entry.own, ROOT, out.0)?;
        let mut out = Writer::default();
        across(out.zeros(10), of.children, Into::Design);
        out.u32(0).u32(0).reference(of.entry.own);
        self.like(of.link, LINK, out.0)?;
        self.note(of.entry, (part, COMPONENT_ASPECTS, &key(ROOT)), renamed)?;
        self.components.push(of.entry.own);

        for (old, id) in table(part)?.0 {
            let Some(number) = old.strip_prefix("0_") else {
                continue;
            };
            let new = super::layout::key(number.parse::<u64>()? + of.shift);
            let mut body = aspects(&part.get(id)?.body, &old, &new)?;
            renamed.apply(&mut body)?;
            let own = self.segment.reserve();
            self.like(own, COMPONENT_ASPECTS, body)?;
            self.aspects.insert(new, own);
        }
        Ok(())
    }

    /// Adds an occurrence of a component, and gives its number in the design
    pub fn instance(
        &mut self,
        part: &Segment,
        entry: Entry,
        [component, occurrence]: [u64; 2],
        renamed: &Renamed,
    ) -> Result<u32> {
        self.instances.push(entry.own);
        let number = u32::try_from(self.instances.len())?;
        let mut out = Writer::default();
        out.zeros(11).count(ASPECTS.len())?;
        for aspect in ASPECTS {
            out.ascii(aspect)?;
        }
        out.u8(0).reference(entry.own).u8(0).reference(component);
        out.utf16(&key(entry.own))?.u8(0);
        across(&mut out, occurrence, Into::Design)
            .u32(number)
            .reference(component)
            .reference(LINK);
        self.like(entry.own, INSTANCE, out.0)?;
        self.note(entry, (part, INSTANCE_ASPECTS, &key(INSTANCE)), renamed)?;
        Ok(number)
    }

    /// The occurrence with a number that [`Self::instance`] gave
    pub fn instance_at(&self, number: u32) -> Result<u64> {
        let place = usize::try_from(number)?.checked_sub(1);
        let own = place.and_then(|place| self.instances.get(place));
        own.copied().ok_or_eyre("no such occurrence")
    }

    /// Fills all lists and puts the table back
    pub fn close(mut self, name: &str, host: &Host, package: &mut Package) -> Result<()> {
        self.put_table()?;
        let components = self.segment.get_mut(COMPONENTS)?;
        let body = list_with(&components.body, COMPONENT_LIST, |ids| {
            ids.extend(&self.components);
        })?;
        components.replace(body)?;

        let list = self.segment.get_mut(INSTANCES)?;
        let mut out = Writer(list.body[..INSTANCE_LIST].to_vec());
        let all: Vec<u64> = std::iter::once(INSTANCE)
            .chain(self.instances.clone())
            .collect();
        let count = u32::try_from(all.len())?;
        out.u32(count);
        for (number, &id) in (0..).zip(&all) {
            out.u32(number).reference(id);
        }
        out.u32(count).ascii("ACTInstancesRoot")?.u32(count);
        for id in all {
            out.reference(id);
        }
        out.u8(0);
        list.replace(out.0)?;

        let mut out = Writer::default();
        across(out.zeros(10), host.children, Into::Design).u32(0);
        ensure!(out.0.len() == LINK_LIST, "the list of occurrences moved");
        out.count(self.instances.len())?;
        for &id in &self.instances {
            out.reference(id);
        }
        out.reference(ROOT);
        self.segment.get_mut(LINK)?.replace(out.0)?;
        let mut out = Writer::default();
        out.zeros(10).reference(LINK).utf16(&key(ROOT))?;
        across(&mut out, host.component, Into::Design)
            .utf16(name)?
            .reference(INSTANCE);
        self.segment.get_mut(ROOT)?.replace(out.0)?;
        self.segment.put(package, &self.path)
    }
}

/// The records of a component that others name
#[derive(Clone, Copy, Debug)]
pub struct Component<'a> {
    /// Its records in the table
    pub entry: Entry,
    /// What ties it to its occurrences
    pub link: u64,
    /// The component in the design
    pub aggregate: u64,
    /// Its list of occurrences in the design
    pub children: u64,
    /// What the numbers of its own records grew by
    pub shift: u64,
    /// Its name
    pub name: &'a str,
}

/// An occurrence in the tree
#[derive(Clone, Copy, Debug)]
pub struct Node {
    /// Its component in the design, with the occurrences in it and what it shows beside solids
    pub shown: [u64; 3],
    /// The occurrence in the design
    pub occurrence: u64,
    /// The occurrence in the table of components
    pub instance: u64,
    /// Which occurrence of its component it is, from 0
    pub copy: u32,
}

/// The tree with the entry of the whole design, which holds all others
const TREE: u64 = 0;
const DESIGN_NODE: u64 = 1;
const TREE_LIST: usize = 46;
const NODE_LIST: usize = 161;
/// How long the name of a record and its entry are
const PAIR: usize = 15 + 11;

/// Adds occurrences to the tree
pub fn show(package: &mut Package, nodes: &[Node], host: &Host) -> Result<()> {
    let (path, mut segment) = Segment::of(package, "Browser")?;
    let kind: Type = segment.type_of(segment.get(DESIGN_NODE)?).clone();
    let mut made = Vec::with_capacity(nodes.len());
    for (place, node) in (1..).zip(nodes) {
        let id = segment.reserve();
        let [aggregate, children, planes] = node.shown;
        let mut out = Writer::default();
        let copy = node.copy;
        out.zeros(8).u8(1).u32(4);
        for (own, count) in [
            (aggregate, place),
            (children, copy),
            (planes, copy),
            (node.occurrence, 0),
        ] {
            across(&mut out, own, Into::Design).u32(count);
        }
        out.zeros(2);
        across(&mut out, node.instance, Into::Act).u8(1).u32(3);
        for own in node.shown {
            across(&mut out, own, Into::Design);
        }
        out.u32(2).u32(0).u8(0);
        across(&mut out, node.occurrence, Into::Design);
        out.u32(1).u32(0).u32(1).reference(1).u32(1).zeros(15);
        ensure!(
            out.0.len() == 222,
            "an entry of the tree has {} bytes",
            out.0.len()
        );
        segment.add(id, &kind, out.0, None)?;
        made.push((node.occurrence, id));
    }
    let root = segment.get_mut(DESIGN_NODE)?;
    let body = list_with(&root.body, NODE_LIST, |ids| {
        ids.extend(made.iter().map(|own| own.1));
    })?;
    root.replace(body)?;

    let tree = segment.get_mut(TREE)?;
    let mut r = Reader::at(&tree.body, TREE_LIST);
    let count = r.count(PAIR)?;
    r.take(PAIR * count)?;
    let end = r.position();
    let mut out = Writer(tree.body[..TREE_LIST].to_vec());
    out.count(count + made.len())?;
    out.raw(&tree.body[TREE_LIST + 4..end]);
    for (occurrence, id) in made {
        across(&mut out, occurrence, Into::Design).reference(id);
    }
    out.raw(&tree.body[end..]);
    tree.replace(out.0)?;
    let first = Reader::at(&segment.get(TREE)?.body, 4 + 4 + 20 + 2 + 1).u64()?;
    if first != host.occurrence {
        bail!("the tree starts at record {first}");
    }
    segment.put(package, &path)
}
