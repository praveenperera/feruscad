//! Reads what holds the occurrences of a design from its records

mod side;

use std::collections::{BTreeMap, BTreeSet};

use eyre::{OptionExt, Result, bail, ensure};

use super::super::super::joint::Joint as Terms;
use super::super::bytes::Reader;
use super::super::parameter::{self, Parameter};
use super::super::segment::Segment;
use super::super::tables::{Identities, Needs, Table, Timeline};
use super::base::{self, Tables};
use super::graft;
use super::joint::ROLES;
use super::layout::Design;
use super::records::{
    self, Into, OCCUPIED, OCCURRENCE, POSES, Pose, SIDE, motion, read_pose as pose,
};
use side::{Side, size};

pub use super::records::{JOINT, PASTED, PLACED};

/// A design with several components as its records state it
#[derive(Clone, Debug)]
pub struct Stored {
    /// All sizes
    pub sizes: Vec<Parameter>,
    /// The kinds of all steps in their order, without the frames that belong to a joint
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
    /// What it leaves free and what computes it, with the names of its sizes
    pub joint: Terms<String>,
    /// Where the file says that the frames of its sides are now, each in the space of its component
    pub frames: [Pose; 2],
    /// Where the free motions start on both sides
    pub rests: [Pose; 2],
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

/// The root owns the timeline and the body identities of all grafted components.
pub fn step_tables(design: &Segment) -> Result<(Vec<u64>, Identities)> {
    let records = Design::of(design)?;
    let tables = Tables::of(&records, base::root(&records)?)?;
    let mut timeline = Timeline::read(design.get(tables.timeline)?)?;
    let identities = Identities::read(design.get(tables.identities)?)?;
    Ok((std::mem::take(timeline.items()), identities))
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

/// The kinds of all steps without the frames of joints. Each of these is a step right before its
/// joint
fn without(design: &Segment, frames: &[(u64, Vec<u64>)]) -> Result<Vec<String>> {
    let steps = timeline(design)?;
    for (joint, own) in frames {
        let at = steps.iter().position(|step| step == joint);
        let before = &steps[..at.ok_or_eyre("a joint is no step")?];
        ensure!(
            before.ends_with(own),
            "the frames of a joint do not come right before it"
        );
    }
    let used = frames.iter().map(|own| own.1.len()).sum::<usize>();
    let mut kinds = self::steps(design)?;
    kinds.retain(|kind| kind != SIDE);
    ensure!(
        kinds.len() + used == steps.len(),
        "a frame belongs to no joint"
    );
    Ok(kinds)
}

/// Checks that one list has the sketches of all components, as in files from Fusion. A design with a
/// list per component makes Fusion report a fault of its own
fn check_sketches(design: &Design) -> Result<()> {
    let mut sketches = design.all_named("sketch-container")?;
    let mut listed = match design.only_if_any("sketches-root")? {
        Some(all) => design.read(all)?.links("list")?,
        None => Vec::new(),
    };
    sketches.sort_unstable();
    listed.sort_unstable();
    ensure!(
        listed == sketches,
        "the design lists the sketches {listed:?} and has {sketches:?}"
    );
    Ok(())
}

fn check_moves(design: &Design) -> Result<()> {
    for id in design.all_named("move")? {
        let motion = design.read(id)?;
        let transform = motion.link("transform")?;
        let matrix = design.read(transform)?;
        ensure!(
            matrix.link("feature")? == id && matrix.link("owner")? == id,
            "the transform belongs to another Move"
        );
        let groups = motion.links("groups")?;
        let [group] = groups.as_slice() else {
            bail!("a Move needs one body group");
        };
        let selection = design.read(*group)?;
        let picks = selection.links("picks")?;
        let [body] = picks.as_slice() else {
            bail!("a Move needs one body");
        };
        let mut expected = [*body, *group, transform];
        expected.sort_unstable();
        ensure!(
            selection.link("owner")? == id
                && design.name(*body)? == "body"
                && design.read(*body)?.link("owner")? == id
                && motion.links("inputs")? == expected,
            "the Move inputs disagree with its selection"
        );
    }
    Ok(())
}

/// The component of an occurrence
fn component_of(design: &Design, occurrence: u64) -> Result<u64> {
    let mut r = Reader::at(&design.record(occurrence)?.body, 8 + 5);
    r.reference()?.ok_or_eyre("an occurrence has no component")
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
        check_sketches(&records)?;
        check_moves(&records)?;
        let needs = Tables::of(&records, root)?.needs;
        let needs = Needs::read(design.get(needs)?)?;
        ensure!(
            needs.is_consistent(),
            "the halves of the table of needs differ"
        );
        let (places, uses) = Self::places(design)?;
        let mut frames = Vec::new();
        let mut joints = Self::joints(design, (&records, root), &places, &mut frames)?;
        let steps = without(design, &frames)?;
        ensure!(
            uses == joints.len(),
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
            steps,
            occurrences,
        })
    }

    /// Reads the joints by the occurrences that they move. `frames` gets the steps of their frames,
    /// each before its joint
    fn joints(
        design: &Segment,
        (records, root): (&Design, u64),
        places: &[Places],
        frames: &mut Vec<(u64, Vec<u64>)>,
    ) -> Result<BTreeMap<u64, Joint>> {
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
            let own = records::read_joint(&record.body)?;
            ensure!(
                own.sizes.tilts.is_none(),
                "Fusion cannot reliably recompute joint frames from alignAngleX and alignAngleY"
            );
            let relation = design.get(own.relation)?;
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
            let mut read = Vec::with_capacity(2);
            for ((scope, side), at) in own.sides.into_iter().zip(sides).zip(&own.frames) {
                let component = match side {
                    Some(occurrence) => component_of(records, occurrence)?,
                    None => root,
                };
                let side = Side::read(design, scope, component)?;
                ensure!(
                    is_same_pose(&side.at, at),
                    "a joint has a frame elsewhere than its side"
                );
                read.push((scope, side));
            }
            let steps = read.iter().filter(|(_, own)| own.is_step());
            frames.push((record.id, steps.map(|own| own.0).collect()));
            let [(_, first), (_, second)] = read.as_slice() else {
                bail!("a joint has two sides");
            };
            let name =
                |owner, role| Ok::<_, eyre::Report>(size(design, owner, record.id, role)?.name);
            let [x, y, z] = own.sizes.shift;
            let made = Joint {
                with,
                joint: Terms {
                    freedom: relation.freedom,
                    frames: [first.frame.clone(), second.frame.clone()],
                    angle: name(own.sizes.angle, ROLES[0])?,
                    shift: [name(x, ROLES[1])?, name(y, ROLES[2])?, name(z, ROLES[3])?],
                },
                frames: own.frames,
                rests: relation.rests,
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
    fn places(design: &Segment) -> Result<(Vec<Places>, usize)> {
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
            let records::Poses {
                uses: joints,
                way,
                after,
            } = records::read_poses(&record.body)?;
            let Some(number) = way.number else {
                ensure!(
                    uses.replace(joints.len()).is_none(),
                    "the design has two tables of places"
                );
                continue;
            };
            for (step, _) in &after {
                ensure!(steps.contains(step), "{step} is no step");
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
        let aggregate = component_of(design, id)?;
        let mut r = Reader::at(&design.record(id)?.body, 8 + 5);
        r.reference()?;
        r.take(4 + 4 + 1)?;
        let is_grounded = r.u8()? == 1;
        r.take(1 + 4)?;
        pose(&mut r)?;
        r.utf16()?;
        r.utf16()?;
        records::read_across(&mut r, Into::Act)?;
        r.take(1)?;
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
