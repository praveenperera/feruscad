// SPDX-License-Identifier: Apache-2.0
//
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified by FerusCAD: the layouts that cadmpeg decodes from joint relations are written here, and
// read back into the joint kinds of this crate

//! What a joint keeps and which motions it leaves
//!
//! A relation has six slots: the turns around x, y and z and the slides along them. A filled slot
//! is a motion that the joint leaves, and each has a value that starts at 0

use eyre::{OptionExt, Result, bail, ensure};

use super::super::super::bytes::{Reader, Writer};
use super::{Draft, Pose, RELATION, SLIDE_VALUE, TURN_VALUE, path, pose};
use crate::parametric::JointKind;

/// How many motions a relation has room for
const SLOTS: usize = 6;

/// What the value of a motion that nothing limits says about its limits
const NO_LIMITS: u32 = 3;

/// One way in which a joint lets its sides move
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// A slide along x
    SlideX,
    /// A slide along y
    SlideY,
    /// A slide along z
    SlideZ,
    /// A turn around z
    TurnZ,
}

impl Motion {
    /// All motions that a joint leaves, in the order of their values
    pub fn of(kind: JointKind) -> &'static [Self] {
        match kind {
            JointKind::Rigid => &[],
            JointKind::Revolute => &[Self::TurnZ],
            JointKind::Slider => &[Self::SlideZ],
            JointKind::Cylindrical => &[Self::SlideZ, Self::TurnZ],
            JointKind::Planar => &[Self::SlideX, Self::SlideY, Self::TurnZ],
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::TurnZ => 2,
            Self::SlideX => 3,
            Self::SlideY => 4,
            Self::SlideZ => 5,
        }
    }

    fn code(self) -> u32 {
        match self {
            Self::TurnZ => 2,
            Self::SlideX => 6,
            Self::SlideY => 7,
            Self::SlideZ => 8,
        }
    }

    /// The kind of the record with its value
    pub fn value_kind(self) -> &'static str {
        match self {
            Self::TurnZ => TURN_VALUE,
            Self::SlideX | Self::SlideY | Self::SlideZ => SLIDE_VALUE,
        }
    }
}

/// The number of a kind of joint in a relation
fn code(kind: JointKind) -> u32 {
    match kind {
        JointKind::Rigid => 0,
        JointKind::Revolute => 1,
        JointKind::Slider => 2,
        JointKind::Cylindrical => 4,
        JointKind::Planar => 7,
    }
}

fn kind_of(number: u32) -> Result<JointKind> {
    use JointKind::{Cylindrical, Planar, Revolute, Rigid, Slider};
    let mut all = [Rigid, Revolute, Slider, Cylindrical, Planar].into_iter();
    all.find(|own| code(*own) == number).ok_or_eyre(format!(
        "{number} is no kind of joint that this crate writes"
    ))
}

/// The motion in each slot
fn slots(kind: JointKind) -> [Option<Motion>; SLOTS] {
    let mut slots = [None; SLOTS];
    for own in Motion::of(kind) {
        slots[own.slot()] = Some(*own);
    }
    slots
}

/// An occurrence that a joint holds
#[derive(Clone, Copy, Debug)]
pub struct Partner {
    /// Its record
    pub occurrence: u64,
    /// Its number in the table of components
    pub number: u32,
    /// Its number among the joints that it is in
    pub run: u32,
}

/// One side of a relation. A side without a partner is the design
#[derive(Clone, Copy, Debug)]
pub struct Connector {
    /// The occurrence on this side
    pub partner: Option<Partner>,
    /// Where the free motions start, in the space of this side
    pub rest: Pose,
}

/// What a relation, its group and its use share
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    /// What the joint leaves free
    pub kind: JointKind,
    /// The number of the joint in the design
    pub ordinal: u32,
    /// The root in the table of components and in the design
    pub links: [u64; 2],
}

/// The relation between two occurrences, or one and the design, that a joint keeps
pub fn relation(own: u64, of: Kept, sides: &[Connector; 2], list: u64) -> Result<Draft> {
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    let mut partners: Vec<Partner> = sides.iter().filter_map(|side| side.partner).collect();
    partners.sort_by_key(|own| own.occurrence);
    out.u8(1).count(partners.len())?;
    for partner in partners {
        out.reference(partner.occurrence).u32(partner.run);
    }
    out.u8(0);
    for slot in slots(of.kind) {
        match slot {
            None => out.u32(0),
            Some(motion) => out
                .u32(1)
                .reference(own)
                .zeros(12 + 3 * 8)
                .u32(motion.code()),
        };
    }
    out.u32(code(of.kind))
        .u8(0)
        .u32(of.ordinal)
        .u8(0)
        .count(sides.len())?;
    for side in sides {
        pose(out, &side.rest).u32(0);
        path(out, side.partner.map(|own| own.number), of.links)?;
    }
    out.zeros(5).reference(list);
    Ok(draft)
}

/// The motions of a relation as its group and its use state them
fn values(out: &mut Writer, kind: JointKind) {
    for slot in slots(kind) {
        match slot {
            None => out.u32(0),
            Some(motion) => out
                .u32(1)
                .u8(0)
                .u32(0)
                .f64(std::f64::consts::PI)
                .u32(NO_LIMITS)
                .u32(motion.code())
                .f64(0.0),
        };
    }
}

/// The group of a relation, with the records of the values of its motions
pub fn relation_group(relation: u64, of: Kept, children: &[u64], list: u64) -> Result<Draft> {
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    out.u8(1).u32(1).reference(relation).u32(0).u8(0);
    out.count(children.len())?;
    for child in children {
        out.reference(*child);
    }
    out.zeros(4);
    values(out, of.kind);
    out.u8(0).u32(of.ordinal).u8(1).u32(0);
    path(out, None, of.links)?;
    out.reference(relation).u8(0).reference(list);
    Ok(draft)
}

/// Ties a joint to the table of places of the design
pub fn relation_use(kind: JointKind, joint: u64, group: u64, poses: u64) -> Draft {
    let mut draft = Draft::blank(10);
    let out = &mut draft.values;
    out.u32(1).u8(1).zeros(7);
    values(out, kind);
    out.u8(0)
        .reference(joint)
        .reference(joint)
        .reference(group)
        .reference(poses)
        .u32(0);
    draft
}

/// The value of a motion as the design shows it. `number` counts such values in the design
pub fn value(motion: Motion, group: u64, number: u32) -> Result<Draft> {
    let (room, text) = match motion {
        Motion::TurnZ => (160, "0.00 deg"),
        Motion::SlideX | Motion::SlideY | Motion::SlideZ => (143, "0.00 mm"),
    };
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    out.u8(1).u32(1).u32(1).zeros(7).u32(number).zeros(room);
    out.raw(&1.0_f32.to_le_bytes()).zeros(26);
    for own in [1.0, 0.0, -0.0, -0.0, 1.0] {
        out.f64(own);
    }
    out.zeros(12).utf16(text)?.zeros(24).reference(group);
    for own in [0.5_f32, 0.5, 0.5, 1.0] {
        out.raw(&own.to_le_bytes());
    }
    out.u8(1).u8(0).reference(group);
    Ok(draft)
}

/// A relation as its record states it
#[derive(Clone, Debug)]
pub struct Read {
    /// What it leaves free
    pub kind: JointKind,
    /// The number of its joint
    pub ordinal: u32,
    /// The occurrences on its sides by their numbers in the table of components
    pub numbers: [Option<u32>; 2],
    /// Where the free motions start on both sides
    pub rests: [Pose; 2],
    /// The records of the occurrences that it names
    pub occurrences: Vec<u64>,
}

/// Reads what [`relation`] writes
pub fn read(kind: &str, body: &[u8]) -> Result<Read> {
    ensure!(kind == RELATION, "a joint keeps something else");
    let mut r = Reader::at(body, 8 + 1);
    let mut occurrences = Vec::new();
    for _ in 0..r.count(15)? {
        let of = r.reference()?;
        occurrences.push(of.ok_or_eyre("a relation has no occurrence")?);
        r.u32()?;
    }
    r.u8()?;
    let mut motions = [None; SLOTS];
    for slot in &mut motions {
        match r.u32()? {
            0 => {}
            1 => {
                r.reference()?;
                r.take(12 + 3 * 8)?;
                *slot = Some(r.u32()?);
            }
            count => bail!("a relation has {count} motions in one slot"),
        }
    }
    let kind = kind_of(r.u32()?)?;
    ensure!(
        motions == slots(kind).map(|own| own.map(Motion::code)),
        "a {kind} joint has other motions"
    );
    r.u8()?;
    let ordinal = r.u32()?;
    r.u8()?;
    ensure!(r.u32()? == 2, "a relation has no two sides");
    let mut side = || {
        let rest = super::read_pose(&mut r)?;
        r.take(4 + 1)?;
        let number = match r.u32()? {
            0 => None,
            1 => Some(r.u32()?),
            count => bail!("the way to an occurrence has {count} steps"),
        };
        r.take(16)?;
        r.reference()?;
        Ok((number, rest))
    };
    let (first, second) = (side()?, side()?);
    Ok(Read {
        kind,
        ordinal,
        numbers: [first.0, second.0],
        rests: [first.1, second.1],
        occurrences,
    })
}
