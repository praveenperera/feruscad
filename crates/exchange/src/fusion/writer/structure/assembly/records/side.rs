//! The records of one side of a joint: a frame in a component
//!
//! A side is the origin of its component, or a frame away from it. Fusion computes such a frame from
//! the inputs that these records name, and shows it in the component

use eyre::{OptionExt, Result, bail, ensure};

use super::super::super::super::joint::Along;
use super::super::super::bytes::Reader;
use super::super::super::item::{self, Beside, Line};
use super::super::layout::key;
use super::{Around, Draft, NO_STATE, NOBODY, Pose, QUIET, pose, read_pose};

/// Something that a person can pick, with the input that names it
#[derive(Clone, Copy, Debug)]
pub struct Picked {
    /// The input of the frame
    pub own: u64,
    /// What names the geometry
    pub place: u64,
}

/// What puts a frame away from the origin of its component
#[derive(Clone, Copy, Debug)]
pub struct Away {
    /// The frame as people see it in the component
    pub shown: u64,
    /// The owners of its offsets along x, y and z and of its angle
    pub sizes: [u64; 4],
    /// The axes of the component that give z and x, for a frame that does not stand like it
    pub axes: Option<[Picked; 2]>,
    /// Whether it is turned over around its x at the end
    pub is_flipped: bool,
}

/// The records of one side of a joint
#[derive(Clone, Copy, Debug)]
pub struct Side {
    /// The scope of the side
    pub scope: u64,
    /// Its frame
    pub frame: u64,
    /// The settings of the frame
    pub settings: u64,
    /// The origin of the component
    pub point: Picked,
    /// What the side is of
    pub of: Of,
}

/// What a side is of
#[derive(Clone, Copy, Debug)]
pub enum Of {
    /// The origin of a component, which people only see as a part of the joint
    Joint {
        /// The step of the joint, which only a side of the design names
        step: Option<u64>,
    },
    /// A frame that is a step of its own
    Away(Away),
}

impl Of {
    fn away(&self) -> Option<&Away> {
        match self {
            Self::Joint { .. } => None,
            Self::Away(away) => Some(away),
        }
    }
}

impl Side {
    /// The inputs of the frame: its point and then its axes
    pub fn inputs(&self) -> Vec<Picked> {
        let axes = self.of.away().and_then(|own| own.axes);
        [self.point]
            .into_iter()
            .chain(axes.into_iter().flatten())
            .collect()
    }

    /// The owners of its sizes
    pub fn sizes(&self) -> &[u64] {
        self.of.away().map_or(&[], |own| &own.sizes)
    }

    /// All records that its scope lists after the frame
    pub fn parts(&self) -> Vec<u64> {
        let axes = self.of.away().and_then(|own| own.axes);
        let axes = axes
            .into_iter()
            .flatten()
            .flat_map(|own| [own.own, own.place]);
        let point = [self.point.own, self.point.place];
        let sizes = self.sizes().iter().copied();
        point.into_iter().chain(sizes).chain(axes).collect()
    }
}

/// One side of a joint. `joint` is the identity of the joint
pub fn side(
    around: &Around,
    of: &Side,
    (joint, number): (&str, u32),
    made: u64,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::blank(11);
    let out = &mut draft.values;
    let (step, identity) = match of.of {
        Of::Joint { step } => {
            out.null();
            // a side of the design names its joint by the record alone
            (step, if step.is_some() { NOBODY } else { joint })
        }
        Of::Away(away) => {
            out.reference(away.shown);
            (None, NOBODY)
        }
    };
    let parts = of.parts();
    out.reference(of.frame)
        .utf16(identity)?
        .zeros(3)
        .count(1 + parts.len())?
        .reference(of.frame);
    for id in parts {
        out.reference(id);
    }
    out.u32(NO_STATE)
        .utf16("JointOrigin")?
        .u32(number)
        .zeros(QUIET)
        .reference(made)
        .u8(0)
        .u32(NO_STATE);
    let out = draft.cost(around, beside);
    match step {
        Some(id) => out.reference(id),
        None => out.null(),
    };
    out.u8(0);
    Ok(draft.owned_by(around.owned))
}

/// How a frame says that it comes from a point and axes
const BY_POINT: u32 = 20;

/// The frame of one side of a joint, in the version that the frames of sketches have
pub fn frame(around: &Around, of: &Side, at: &Pose, wrapper: u64, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::blank(44);
    let out = &mut draft.values;
    let is_flipped = of.of.away().is_some_and(|own| own.is_flipped);
    out.u8(1)
        .reference(of.settings)
        .zeros(7)
        .u8(is_flipped.into());
    pose(out, at)
        .zeros(35)
        .u32(BY_POINT)
        .u8(0)
        .count(of.sizes().len())?;
    for &id in of.sizes() {
        out.reference(id);
    }
    let inputs = of.inputs();
    out.count(inputs.len())?;
    for own in inputs {
        out.reference(own.own);
    }
    out.zeros(2)
        .u32(1)
        .reference(wrapper)
        .u32(0)
        .u32(4)
        .zeros(10);
    Ok(draft.within(of.scope, around, beside))
}

/// The settings of a frame, which say what gives it
pub fn frame_settings(of: &Side) -> Draft {
    let mut draft = Draft::blank(12);
    let away = of.of.away();
    let has_axes = away.is_some_and(|own| own.axes.is_some());
    for own in [away.is_some(), has_axes, has_axes] {
        draft.values.u8(own.into());
    }
    draft.inner = Some(draft.values.0.len());
    draft.values.zeros(8).reference(of.frame);
    draft
}

/// A frame as people see it in its component. `list` has all of these
pub fn shown(own: u64, at: &Pose, list: u64) -> Result<Draft> {
    let mut draft = Draft::blank(9);
    let out = &mut draft.values;
    out.u8(1)
        .u32(1)
        .ascii("EntityGenesis")?
        .ascii("IntrinsicMetaTypeuint64")?
        .u64(0)
        .u8(1);
    pose(out, at).utf16(&key(own))?;
    out.raw(&[0, 1]).zeros(10).u8(1).zeros(8).u8(1).zeros(12);
    for _ in 0..2 {
        out.raw(&1.0_f32.to_le_bytes());
    }
    out.zeros(5).reference(list);
    Ok(draft)
}

/// Where a point of a component was when it was picked
pub fn point_track(pointer: u64) -> item::Draft {
    let mut draft = item::Draft::default();
    draft.values.zeros(10 + 3 * 8);
    // no motion follows
    draft.values.u8(1).reference(pointer);
    draft
}

/// The number by which a direction names an axis of its component
pub fn axis_number(axis: Along) -> u32 {
    match axis {
        Along::X => 1,
        Along::Y => 2,
        Along::Z => 3,
    }
}

/// The piece of an axis that a component shows, from the record of the axis
pub fn read_axis(body: &[u8]) -> Result<Line> {
    let mut r = Reader::at(body, 9);
    if r.u8()? == 1 {
        for _ in 0..r.count(1)? {
            r.ascii()?;
            r.ascii()?;
            r.u64()?;
        }
    }
    let mut three = || Ok::<_, eyre::Report>([r.f64()?, r.f64()?, r.f64()?]);
    let (origin, way) = (three()?, three()?);
    let (start, end) = (r.f64()?, r.f64()?);
    ensure!(origin == [0.0; 3], "an axis does not go through the origin");
    Ok(Line {
        at: way.map(|own| own * start),
        along: way.map(|own| own * (end - start)),
    })
}

/// A side as its record states it
#[derive(Clone, Debug)]
pub struct SideRead {
    /// The frame as people see it, for a side that is a step of its own
    pub shown: Option<u64>,
    /// Its frame
    pub frame: u64,
    /// All of its records after the frame
    pub parts: Vec<u64>,
}

/// Reads what [`side`] writes, up to its number
pub fn read_side(body: &[u8]) -> Result<SideRead> {
    let mut r = Reader::at(body, 11);
    let shown = r.reference()?;
    let frame = r.reference()?.ok_or_eyre("a side has no frame")?;
    let identity = r.utf16()?;
    ensure!(
        shown.is_none() || identity == NOBODY,
        "a frame of its own names a joint"
    );
    r.take(3)?;
    let mut parts = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a side has a gap"));
    ensure!(
        parts.next().transpose()? == Some(frame),
        "a side does not start with its frame"
    );
    let parts = parts.collect::<Result<_>>()?;
    ensure!(
        r.u32()? == NO_STATE && r.utf16()? == "JointOrigin",
        "a side has another form"
    );
    Ok(SideRead {
        shown,
        frame,
        parts,
    })
}

/// A frame as its record states it
#[derive(Clone, Debug)]
pub struct FrameRead {
    /// Its settings
    pub settings: u64,
    /// Whether it is turned over at the end
    pub is_flipped: bool,
    /// Where it was when the file was written
    pub at: Pose,
    /// The owners of its sizes
    pub sizes: Vec<u64>,
    /// Its inputs
    pub inputs: Vec<u64>,
    /// The scope that it belongs to
    pub scope: u64,
}

/// Reads what [`frame`] writes
pub fn read_frame(body: &[u8]) -> Result<FrameRead> {
    let mut r = Reader::at(body, 44);
    ensure!(r.u8()? == 1, "a frame has another form");
    let settings = r.reference()?.ok_or_eyre("a frame has no settings")?;
    ensure!(r.take(7)? == [0; 7], "something else moves a frame");
    let is_flipped = match r.u8()? {
        0 => false,
        1 => true,
        other => bail!("{other} does not tell whether a frame is turned over"),
    };
    let at = read_pose(&mut r)?;
    ensure!(r.take(35)? == [0; 35], "a frame has other inputs");
    ensure!(r.u32()? == BY_POINT, "a frame comes from something else");
    ensure!(r.u8()? == 0, "a frame has another form");
    let all = |r: &mut Reader| {
        let count = r.count(11)?;
        let all = (0..count).map(|_| r.reference()?.ok_or_eyre("a frame has a gap"));
        all.collect::<Result<Vec<_>>>()
    };
    let (sizes, inputs) = (all(&mut r)?, all(&mut r)?);
    r.take(2 + 4)?;
    r.reference()?;
    r.take(4 + 4 + 10)?;
    // the time and the two records beside it
    r.take(4 + 8 + 4)?;
    r.reference()?;
    r.take(3)?;
    r.reference()?;
    r.take(1)?;
    Ok(FrameRead {
        settings,
        is_flipped,
        at,
        sizes,
        inputs,
        scope: r.reference()?.ok_or_eyre("a frame is in no scope")?,
    })
}

/// Which inputs a frame takes from people, as its settings say: its point, its z and its x
pub fn read_settings(body: &[u8]) -> Result<[bool; 3]> {
    let mut r = Reader::at(body, 12);
    let mut flag = || match r.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        other => bail!("{other} is no setting of a frame"),
    };
    Ok([flag()?, flag()?, flag()?])
}

/// Reads the place and the list of what [`shown`] writes
pub fn read_shown(own: u64, body: &[u8]) -> Result<(Pose, u64)> {
    let mut r = Reader::at(body, 9 + 1 + 4);
    r.ascii()?;
    r.ascii()?;
    r.take(8 + 1)?;
    let at = read_pose(&mut r)?;
    ensure!(
        r.utf16()? == key(own),
        "a frame has the name of another one"
    );
    r.take(2 + 10 + 1 + 8 + 1 + 12 + 4 + 4 + 5)?;
    let list = r.reference()?.ok_or_eyre("a frame is in no list")?;
    ensure!(r.left() == 0, "a frame goes on after its list");
    Ok((at, list))
}
