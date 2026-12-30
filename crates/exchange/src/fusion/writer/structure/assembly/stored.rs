//! Reads what holds the occurrences of a design from its records

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, ensure};

use super::super::bytes::Reader;
use super::super::item;
use super::super::parameter::{self, Parameter};
use super::super::segment::Segment;
use super::super::tables::{Needs, Table, Timeline};
use super::base::{self, Tables};
use super::graft;
use super::layout::Design;
use super::records::{OCCUPIED, OCCURRENCE, POSES, Pose, RELATION, STILL};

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
    /// What computes its place, if sizes do
    pub joint: Option<Joint>,
}

/// A joint between an occurrence and the design
#[derive(Clone, Debug)]
pub struct Joint {
    /// The frame of the component and the one of the design
    pub frames: [Pose; 2],
    /// The names of its angle and of its offsets along x, y and z
    pub sizes: [String; 4],
}

/// The number that the format library gives to the steps of a design in their order
pub const TIMELINE: u64 = 207;

fn timeline(design: &Segment) -> Result<Vec<u64>> {
    let records = Design::of(design)?;
    let id = Tables::of(&records, base::root(&records)?)?.timeline;
    ensure!(id == TIMELINE, "the steps of a design are record {id}");
    Ok(std::mem::take(Timeline::read(design.get(id)?)?.items()))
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

fn pose(r: &mut Reader) -> Result<Pose> {
    if r.u8()? == 1 {
        return Ok(STILL);
    }
    let mut at = STILL;
    for value in at.iter_mut().flatten() {
        *value = r.f64()?;
    }
    ensure!(at[3] == STILL[3], "a place has another last row");
    Ok(at)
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
        let mut joints = Self::joints(design)?;
        let mut occurrences = BTreeMap::new();
        let all = design.all_of(OCCURRENCE).into_iter();
        for record in all.filter(|other| other.id != own) {
            let own = Occurrence::read(&records, record.id, joints.remove(&record.id))?;
            occurrences.insert(record.id, own);
        }
        ensure!(joints.is_empty(), "a joint holds no occurrence");
        Self::check_places(design, &occurrences)?;
        Ok(Self {
            sizes: parameter::all(design)?
                .into_iter()
                .map(|own| own.1)
                .collect(),
            steps: steps(design)?,
            occurrences,
        })
    }

    fn joints(design: &Segment) -> Result<BTreeMap<u64, Joint>> {
        let mut joints = BTreeMap::new();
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
            ensure!(
                design.type_of(relation).guid == RELATION,
                "a joint keeps something else"
            );
            let of = Reader::at(&relation.body, 8 + 5).reference()?;
            let of = of.ok_or_eyre("a relation has no occurrence")?;
            let made = Joint {
                frames,
                sizes: [angle, x, y, z],
            };
            ensure!(
                joints.insert(of, made).is_none(),
                "two joints hold occurrence {of}"
            );
        }
        Ok(joints)
    }

    /// Checks that the table of places after each step ends where the occurrence stands
    fn check_places(design: &Segment, occurrences: &BTreeMap<u64, Occurrence>) -> Result<()> {
        // the step that placed an occurrence leads from its table to its record
        let mut left = BTreeMap::new();
        for record in design.all_of(OCCUPIED) {
            let mut r = Reader::at(&record.body, 10);
            let of = r.reference()?.ok_or_eyre("a step placed nothing")?;
            r.take(3)?;
            r.reference()?;
            r.take(1)?;
            let step = r.reference()?.ok_or_eyre("no step placed an occurrence")?;
            let own = occurrences.get(&of).ok_or_eyre("no such occurrence")?;
            ensure!(
                left.insert(step, own).is_none(),
                "{step} placed two occurrences"
            );
        }
        ensure!(
            left.len() == occurrences.len(),
            "a step placed no occurrence"
        );
        let steps: BTreeSet<u64> = timeline(design)?.into_iter().collect();
        for record in design.all_of(POSES) {
            let mut r = Reader::at(&record.body, 14);
            for _ in 0..r.u32()? {
                r.reference()?;
            }
            r.take(5)?;
            if r.u32()? == 0 {
                continue;
            }
            r.take(4 + 16)?;
            r.reference()?;
            r.u32()?;
            let (mut first, mut last) = (None, None);
            for _ in 0..r.u32()? {
                r.take(2)?;
                let step = r.reference()?.ok_or_eyre("a place has no step")?;
                ensure!(steps.contains(&step), "{step} is no step");
                first = first.or(Some(step));
                last = Some(pose(&mut r)?);
            }
            let (first, last) = first
                .zip(last)
                .ok_or_eyre("an occurrence was never placed")?;
            let own = left
                .remove(&first)
                .ok_or_eyre("a place without occurrence")?;
            ensure!(
                is_same_pose(&last, &own.at),
                "a {} stands elsewhere after its last step",
                own.component
            );
        }
        ensure!(left.is_empty(), "an occurrence has no table of places");
        Ok(())
    }
}

impl Occurrence {
    fn read(design: &Design, id: u64, joint: Option<Joint>) -> Result<Self> {
        let mut r = Reader::at(&design.record(id)?.body, 8);
        r.take(5)?;
        let aggregate = r
            .reference()?
            .ok_or_eyre("an occurrence has no component")?;
        r.take(4 + 4 + 3 + 4)?;
        pose(&mut r)?;
        r.utf16()?;
        r.utf16()?;
        r.take(1 + 8 + 7)?;
        r.reference()?;
        let at = pose(&mut r)?;
        Ok(Self {
            component: graft::name(design, aggregate)?,
            at,
            joint,
        })
    }
}
