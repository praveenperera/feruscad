//! Reads what holds the occurrences of a design from its records

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::super::bytes::Reader;
use super::super::item;
use super::super::parameter::{self, Parameter};
use super::super::segment::Segment;
use super::super::tables::{Needs, Table, Timeline};
use super::base::{self, Tables};
use super::graft;
use super::layout::Design;
use super::records::motion;
use super::records::{OCCUPIED, OCCURRENCE, POSES, Pose, STILL, read_pose as pose};
use crate::parametric::JointKind;

pub use super::records::{JOINT, PASTED, PLACED};

/// A design with several components as its records state it
#[derive(Clone, Debug)]
pub struct Stored {
    /// All sizes
    pub sizes: Vec<Parameter>,
    /// The kinds of all steps in their order
    pub steps: Vec<String>,
    /// The occurrences by their records
    pub occurrences: BTreeMap<u64, Occurrence>,
}

/// An occurrence as its records state it
#[derive(Clone, Debug)]
pub struct Occurrence {
    /// The name of its component
    pub component: String,
    /// Where it stands
    pub at: Pose,
    /// Whether it is grounded, so that no joint moves it
    pub is_grounded: bool,
    /// The joint that moved it
    pub joint: Option<Joint>,
}

/// The other side of a joint
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    /// The design, whose frame is the second one
    Design,
    /// Another occurrence
    Occurrence {
        /// Its record
        record: u64,
        /// Whether its frame is the first one
        is_first: bool,
    },
}

/// A joint that moved an occurrence
#[derive(Clone, Debug)]
pub struct Joint {
    /// What it holds the occurrence to
    pub with: With,
    /// What it leaves free
    pub kind: JointKind,
    /// The frames of its sides, each in the space of its component
    pub frames: [Pose; 2],
    /// Where the free motions start on both sides
    pub rests: [Pose; 2],
    /// The names of its angle and of its offsets along x, y and z
    pub sizes: [String; 4],
}

/// The record that lists the steps of a design
pub fn timeline_record(design: &Segment) -> Result<u64> {
    let records = Design::of(design)?;
    Ok(Tables::of(&records, base::root(&records)?)?.timeline)
}

/// The steps of a design in their order
fn timeline(design: &Segment) -> Result<Vec<u64>> {
    let record = design.get(timeline_record(design)?)?;
    Ok(std::mem::take(Timeline::read(record)?.items()))
}

/// The places of an occurrence in their order
struct Places {
    /// The record of the occurrence
    record: u64,
    /// Its number in the table of components
    number: u32,
    /// The joints that moved it
    joints: Vec<u64>,
    /// Where it stands after the last step
    last: Pose,
}

/// The kinds of all steps of a design in their order
pub fn steps(design: &Segment) -> Result<Vec<String>> {
    let kind = |id: &u64| Ok(design.type_of(design.get(*id)?).guid.clone());
    timeline(design)?.iter().map(kind).collect()
}

/// Whether two places are the same but for the rounding of a few steps
fn is_same_pose(a: &Pose, b: &Pose) -> bool {
    const SPECK: f64 = 1e-9;
    let mut all = a.iter().flatten().zip(b.iter().flatten());
    all.all(|(a, b)| (a - b).abs() <= SPECK * a.abs().max(1.0))
}

impl Stored {
    /// Reads the design of an assembly
    pub fn read(design: &Segment) -> Result<Self> {
        let records = Design::of(design)?;
        let root = base::root(&records)?;
        let own = records.read(root)?.link("occurrence")?;
        let needs = Tables::of(&records, root)?.needs;
        let needs = Needs::read(design.get(needs)?)?;
        ensure!(
            needs.is_consistent(),
            "the halves of the table of needs differ"
        );
        let (places, uses) = Self::places(design)?;
        let mut joints = Self::joints(design, &places)?;
        ensure!(
            usize::try_from(uses)? == joints.len(),
            "the design uses {uses} of {} joints",
            joints.len()
        );
        let mut occurrences = BTreeMap::new();
        let all = design.all_of(OCCURRENCE).into_iter();
        for record in all.filter(|other| other.id != own) {
            let own = Occurrence::read(&records, record.id, joints.remove(&record.id))?;
            occurrences.insert(record.id, own);
        }
        ensure!(joints.is_empty(), "a joint holds no occurrence");
        ensure!(
            places.len() == occurrences.len(),
            "an occurrence has no table of places"
        );
        for own in &places {
            let found = occurrences.get(&own.record);
            let found = found.ok_or_eyre("no such occurrence")?;
            ensure!(
                is_same_pose(&own.last, &found.at),
                "a {} stands elsewhere after its last step",
                found.component
            );
        }
        Ok(Self {
            sizes: parameter::all(design)?
                .into_iter()
                .map(|own| own.1)
                .collect(),
            steps: steps(design)?,
            occurrences,
        })
    }

    fn joints(design: &Segment, places: &[Places]) -> Result<BTreeMap<u64, Joint>> {
        let by_number = |number: Option<u32>| {
            let Some(number) = number else {
                return Ok(None);
            };
            let mut all = places.iter();
            let own = all.find(|own| own.number == number);
            let own = own.ok_or_eyre(format!("a joint names occurrence {number}"))?;
            Ok::<_, eyre::Report>(Some(own.record))
        };
        let mut joints = BTreeMap::new();
        let mut ordinals = BTreeSet::new();
        for record in design.all_of(JOINT) {
            let mut r = Reader::at(&record.body, 22);
            let mut frames = [STILL; 2];
            for frame in &mut frames {
                r.reference()?.ok_or_eyre("a joint has no side")?;
                r.take(6)?;
                *frame = pose(&mut r)?;
                r.utf16()?;
            }
            let size = |r: &mut Reader| {
                let owner = r.reference()?.ok_or_eyre("a joint has no size")?;
                let own = &design.get(owner)?.body;
                let own = Reader::at(own, item::OWNED_SIZE).reference()?;
                let own = Parameter::read(design, own.ok_or_eyre("an owner has no size")?)?;
                ensure!(own.owner == Some(owner), "{} has another owner", own.name);
                Ok::<_, eyre::Report>(own.name)
            };
            // the angle comes first, and the offset along z before the other two
            r.u32()?;
            let angle = size(&mut r)?;
            r.take(2)?;
            let [z, x, y] = [size(&mut r)?, size(&mut r)?, size(&mut r)?];
            r.take(2 + 4)?;
            for _ in 0..r.u32()? {
                r.reference()?;
            }
            let relation = r.reference()?.ok_or_eyre("a joint keeps no relation")?;
            let relation = design.get(relation)?;
            let relation = motion::read(&design.type_of(relation).guid, &relation.body)?;
            ensure!(
                ordinals.insert(relation.ordinal),
                "two joints have the number {}",
                relation.ordinal
            );
            let [first, second] = relation.numbers.map(by_number);
            let sides = [first?, second?];
            let mut named: Vec<u64> = sides.into_iter().flatten().collect();
            named.sort_unstable();
            ensure!(
                named == relation.occurrences,
                "a relation names other occurrences than its sides"
            );
            let mut moved = places.iter().filter(|own| own.joints.contains(&record.id));
            let (Some(moved), None) = (moved.next(), moved.next()) else {
                bail!("a joint does not move exactly one occurrence");
            };
            let with = match sides {
                [Some(own), None] if own == moved.record => With::Design,
                [Some(own), Some(other)] if own == moved.record => With::Occurrence {
                    record: other,
                    is_first: false,
                },
                [Some(other), Some(own)] if own == moved.record => With::Occurrence {
                    record: other,
                    is_first: true,
                },
                _ => bail!("a joint moves an occurrence that it does not hold"),
            };
            let made = Joint {
                with,
                kind: relation.kind,
                frames,
                rests: relation.rests,
                sizes: [angle, x, y, z],
            };
            ensure!(
                joints.insert(moved.record, made).is_none(),
                "two joints move occurrence {}",
                moved.record
            );
        }
        Ok(joints)
    }

    /// Reads the tables of places after each step, and how many joints that of the design uses
    fn places(design: &Segment) -> Result<(Vec<Places>, u32)> {
        // the step that placed an occurrence leads from its table to its record
        let mut placed = BTreeMap::new();
        for record in design.all_of(OCCUPIED) {
            let mut r = Reader::at(&record.body, 10);
            let of = r.reference()?.ok_or_eyre("a step placed nothing")?;
            r.take(3)?;
            r.reference()?;
            r.take(1)?;
            let step = r.reference()?.ok_or_eyre("no step placed an occurrence")?;
            ensure!(
                placed.insert(step, of).is_none(),
                "{step} placed two occurrences"
            );
        }
        let steps: BTreeSet<u64> = timeline(design)?.into_iter().collect();
        let mut all = Vec::with_capacity(placed.len());
        let mut uses = None;
        for record in design.all_of(POSES) {
            let mut r = Reader::at(&record.body, 14);
            let joints = r.u32()?;
            for _ in 0..joints {
                r.reference()?;
            }
            r.take(5)?;
            if r.u32()? == 0 {
                ensure!(
                    uses.replace(joints).is_none(),
                    "the design has two tables of places"
                );
                continue;
            }
            let number = r.u32()?;
            r.take(16)?;
            r.reference()?;
            r.u32()?;
            let mut after = Vec::new();
            for _ in 0..r.u32()? {
                r.take(2)?;
                let step = r.reference()?.ok_or_eyre("a place has no step")?;
                ensure!(steps.contains(&step), "{step} is no step");
                after.push((step, pose(&mut r)?));
            }
            let (Some(first), Some(last)) = (after.first(), after.last()) else {
                bail!("an occurrence was never placed");
            };
            let own = placed.remove(&first.0);
            all.push(Places {
                record: own.ok_or_eyre("a place without occurrence")?,
                number,
                joints: after.iter().skip(1).map(|own| own.0).collect(),
                last: last.1,
            });
        }
        ensure!(placed.is_empty(), "an occurrence has no table of places");
        Ok((all, uses.ok_or_eyre("the design has no table of places")?))
    }
}

impl Occurrence {
    fn read(design: &Design, id: u64, joint: Option<Joint>) -> Result<Self> {
        let mut r = Reader::at(&design.record(id)?.body, 8);
        r.take(5)?;
        let aggregate = r
            .reference()?
            .ok_or_eyre("an occurrence has no component")?;
        r.take(4 + 4 + 1)?;
        let is_grounded = r.u8()? == 1;
        r.take(1 + 4)?;
        pose(&mut r)?;
        r.utf16()?;
        r.utf16()?;
        r.take(1 + 8 + 7)?;
        r.reference()?;
        let at = pose(&mut r)?;
        Ok(Self {
            component: graft::name(design, aggregate)?,
            at,
            is_grounded,
            joint,
        })
    }
}
