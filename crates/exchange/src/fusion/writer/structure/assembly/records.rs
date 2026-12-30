//! The records that place a component in a design: how it came to be, where it stands, and the joint
//! that computes its place
//!
//! Each function writes one kind of record in the form that cleared reference files have

use eyre::{OptionExt, Result};

use super::super::bytes::Writer;
use super::super::item::{self, Beside, Clock};
use super::super::segment::{Segment, Type};

/// A place in cm as rows of a matrix, whose last row is always the same
pub type Pose = [[f64; 4]; 4];

/// The place of something that did not move
pub const STILL: Pose = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A text that names nothing
pub const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

/// The segment of a file that a reference leads into
#[derive(Clone, Copy, Debug)]
pub enum Into {
    /// The design
    Design = 0,
    /// The table of components and their versions
    Act = 1,
}

/// A row of the type table as this crate states it
type Row = (&'static str, &'static str, u32, &'static str);

/// What every record that a person can see belongs to
const ITEM: &str = "CB844AB6-240D-4fc9-9C9F-3679DC896D6F";

macro_rules! rows {
    ($($(#[$doc:meta])* $name:ident = $guid:literal, $base:literal, $version:literal, $module:literal;)*) => {
        $($(#[$doc])* pub const $name: &str = $guid;)*
        const ROWS: &[Row] = &[$(($guid, $base, $version, $module)),*];
    };
}

rows! {
    /// An occurrence of a component
    OCCURRENCE = "CE2913AA-CFE0-4F04-9102-24424ED3BCFA", "D4CBC599-0FFB-4d32-BF14-A7F0AFA25013", 2, "Component";
    /// The step that made a component
    CREATED = "78B9DEFC-DA1C-4ED0-A395-40890BDAE590", "A2052F46-21B4-4AAA-9AF1-C371F0AB6CAB", 0, "Fusion";
    /// Ties an occurrence to the step that placed it
    OCCUPIED = "2D6E13A1-BBEF-4FB3-9277-00D99F634136", "D0D7E795-ECF7-48A8-A7A3-F983C5A29F8B", 0, "Fusion";
    /// The step that placed the first occurrence of a component
    PLACED = "54F9ACE8-B5B8-4A6E-B582-64F629511DE4", "BADF6309-013D-48F0-9AB0-0C05FB086CF4", 2, "Fusion";
    /// The step that placed another occurrence of a component
    PASTED = "D57B1A22-9D5A-4D7D-A909-E08C579612CA", "54F9ACE8-B5B8-4A6E-B582-64F629511DE4", 1, "Fusion";
    /// Where an occurrence stood after each step
    POSES = "549FBB80-B890-473E-A5C0-415D3D9BF4E6", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 4, "Fusion";
    /// What a step moves
    OPERAND = "2E3AC990-483D-4A55-8662-C064B976A957", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 5, "Fusion";
    /// Leads from a step to the occurrence that it moves
    OPERAND_PATH = "FF415D89-A1DB-44AC-B824-E9A772B86ED4", "70F5E801-1E8E-436E-8A09-36487F8A2859", 1, "EntityTracking";
    /// Names an occurrence, or the design itself
    OPERAND_NAME = "96CBEA21-17E0-4BCB-BA77-04EA87B47934", "70F5E801-1E8E-436E-8A09-36487F8A2859", 4, "EntityTracking";
    /// The step of a joint
    JOINT = "8DFDD543-F823-43AA-BDAF-C638E023F0A0", "9DD3D1F9-3DAB-4230-937F-240074B40CE7", 5, "Fusion";
    /// The relation that a joint keeps
    RELATION = "7F5A0426-1D2A-4DC4-9F06-58631F69D2F5", "b96995c7-216b-4189-a583-c4d39d0da2c8", 6, "Component";
    /// The group that a relation is in
    RELATION_GROUP = "8C188F11-5D1B-4E1C-8E87-AF7214CA3C83", "e7a40f47-69e6-4b3c-8a72-ed2f15ca4969A", 3, "Component";
    /// Ties a joint to the places that it computes
    RELATION_USE = "27B2054B-CA98-495F-B764-2293678E83F2", "65768890-8978-4981-9BCB-2E005E8E67CF", 4, "Fusion";
    /// One side of a joint
    SIDE = "02E8AA49-08B8-439C-A8C7-221BE20143D8", "A2052F46-21B4-4AAA-9AF1-C371F0AB6CAB", 2, "Fusion";
    /// The frame of one side of a joint
    FRAME = "7B6C3C2D-4096-4E6D-B225-699E8C2D9355", "2CA5A1CD-C99B-4C9B-91AF-57989148E841", 14, "Fusion";
    /// The settings of such a frame
    FRAME_SETTINGS = "0F38E3C4-2E39-470B-A4FD-D3187224FB9F", "455A5D29-4748-424C-896E-65F49BEE1F85", 0, "Fusion";
}

/// The kinds that others extend, which no record here has by itself
const ANCESTORS: &[Row] = &[
    ("98542EB9-A4F2-4137-A808-DBB5B3CD6159", "", 0, ""),
    (
        "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
        "98542EB9-A4F2-4137-A808-DBB5B3CD6159",
        1,
        "DataModel",
    ),
    (
        "70F5E801-1E8E-436E-8A09-36487F8A2859",
        "98542EB9-A4F2-4137-A808-DBB5B3CD6159",
        0,
        "EntityTracking",
    ),
    (
        "1DD16F52-2005-43DE-937E-070C5CAB03E3",
        "BADF6309-013D-48F0-9AB0-0C05FB086CF4",
        0,
        "Fusion",
    ),
    (
        "9DD3D1F9-3DAB-4230-937F-240074B40CE7",
        "1DD16F52-2005-43DE-937E-070C5CAB03E3",
        3,
        "Fusion",
    ),
    (
        "2CA5A1CD-C99B-4C9B-91AF-57989148E841",
        "F8CD0BB3-2CE6-4236-8C1B-6D0638BF215F",
        1,
        "Fusion",
    ),
    (
        "F8CD0BB3-2CE6-4236-8C1B-6D0638BF215F",
        "E8BDB9D4-2E39-405C-B05E-E2206AD3F125",
        2,
        "Fusion",
    ),
    (
        "2D8D253B-4D92-4AFF-ABA8-B4162BD0C4F5",
        "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
        0,
        "Fusion",
    ),
    (
        "455A5D29-4748-424C-896E-65F49BEE1F85",
        "2D8D253B-4D92-4AFF-ABA8-B4162BD0C4F5",
        0,
        "Fusion",
    ),
    (
        "6370B480-4C9F-4AF3-A8DD-D364B7AF7275",
        "A0A15D26-1F3B-4120-A3F1-9CDDA189AB74",
        0,
        "Fusion",
    ),
    (
        "A0A15D26-1F3B-4120-A3F1-9CDDA189AB74",
        "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
        2,
        "Fusion",
    ),
    (
        "E8BDB9D4-2E39-405C-B05E-E2206AD3F125",
        "6370B480-4C9F-4AF3-A8DD-D364B7AF7275",
        3,
        "Fusion",
    ),
    (
        "A2052F46-21B4-4AAA-9AF1-C371F0AB6CAB",
        "E8BDB9D4-2E39-405C-B05E-E2206AD3F125",
        4,
        "Fusion",
    ),
    (
        "BADF6309-013D-48F0-9AB0-0C05FB086CF4",
        "A2052F46-21B4-4AAA-9AF1-C371F0AB6CAB",
        0,
        "Fusion",
    ),
    (
        "D0D7E795-ECF7-48A8-A7A3-F983C5A29F8B",
        "A0A15D26-1F3B-4120-A3F1-9CDDA189AB74",
        0,
        "Fusion",
    ),
    (
        "D4CBC599-0FFB-4d32-BF14-A7F0AFA25013",
        "63D6AD42-466A-40B7-9CCD-EB21BC500EF6",
        11,
        "CommonData",
    ),
    (
        "63D6AD42-466A-40B7-9CCD-EB21BC500EF6",
        "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
        0,
        "CommonData",
    ),
    (
        "65768890-8978-4981-9BCB-2E005E8E67CF",
        "98542EB9-A4F2-4137-A808-DBB5B3CD6159",
        0,
        "Fusion",
    ),
    (
        "b96995c7-216b-4189-a583-c4d39d0da2c8",
        "63D6AD42-466A-40B7-9CCD-EB21BC500EF6",
        0,
        "Component",
    ),
    (
        "e7a40f47-69e6-4b3c-8a72-ed2f15ca4969A",
        "63D6AD42-466A-40B7-9CCD-EB21BC500EF6",
        0,
        "Component",
    ),
];

fn row(guid: &str) -> Result<Type> {
    let row = ROWS.iter().chain(ANCESTORS).find(|row| row.0 == guid);
    let &(guid, base, version, module) = row.ok_or_eyre(format!("no row for {guid}"))?;
    Ok(Type {
        guid: guid.to_owned(),
        base: base.to_owned(),
        version,
        module: module.to_owned(),
    })
}

/// The values of a record, and where its second header goes
#[derive(Debug, Default)]
pub struct Draft {
    values: Writer,
    inner: Option<usize>,
}

/// Puts a record of this module into a design, with the rows of all kinds that it extends
pub fn put(segment: &mut Segment, id: u64, guid: &str, draft: Draft) -> Result<()> {
    let own = row(guid)?;
    let mut next = own.base.clone();
    while !next.is_empty() {
        let ancestor = row(&next)?;
        if !segment.has_type(&next) {
            segment.register(&ancestor);
        }
        next = ancestor.base;
    }
    let item = row(ITEM)?;
    let second = draft.inner.map(|at| (&item, at));
    segment.add(id, &own, draft.values.0, second)
}

/// A reference into another segment
pub fn across(out: &mut Writer, id: u64, into: Into) -> &mut Writer {
    out.u8(1).u64(id).raw(&[0, 1]).u32(into as u32).u8(0)
}

/// A place, which a flag replaces when it is no motion
pub fn pose<'a>(out: &'a mut Writer, at: &Pose) -> &'a mut Writer {
    let is_still = *at == STILL;
    out.u8(is_still.into());
    if !is_still {
        rows_of(out, at);
    }
    out
}

fn rows_of<'a>(out: &'a mut Writer, at: &Pose) -> &'a mut Writer {
    for value in at.iter().flatten() {
        out.f64(*value);
    }
    out
}

/// What the records of a step share
#[derive(Clone, Debug)]
pub struct Around {
    /// The list of all records that steps own
    pub owned: u64,
    /// The time
    pub clock: Clock,
    /// The identity of the design
    pub asset: String,
    /// The identity of the component
    pub context: String,
}

impl Draft {
    fn blank(count: usize) -> Self {
        let mut draft = Self::default();
        draft.values.zeros(count);
        draft
    }

    fn cost(&mut self, around: &Around, beside: Beside) -> &mut Writer {
        let Clock { epoch, seconds, .. } = around.clock;
        self.values
            .u32(epoch)
            .f64(seconds)
            .u32(epoch)
            .reference(beside.companion)
            .raw(&[1, 0, 0])
            .reference(beside.times)
    }

    fn owned_by(mut self, owned: u64) -> Self {
        self.inner = Some(self.values.0.len());
        self.values.zeros(8).reference(owned);
        self
    }

    /// The end of a record that belongs to a step
    fn within(mut self, scope: u64, around: &Around, beside: Beside) -> Self {
        self.cost(around, beside).u8(0).reference(scope);
        self.owned_by(around.owned)
    }
}

/// How many bytes of a scope tell nothing before the table of what it made
const QUIET: usize = 15;

/// What comes after the last state that a step does not have
const NO_STATE: u32 = u32::MAX;

/// An occurrence of a component
#[derive(Clone, Debug)]
pub struct Occurrence<'a> {
    /// The component
    pub aggregate: u64,
    /// Whether it stands on the ground of its parent
    pub is_grounded: bool,
    /// Its number among those of its component
    pub number: u32,
    /// How often its component was copied before this copy, or in all for the first occurrence
    pub copies: u32,
    /// Where it was put
    pub first: Pose,
    /// Where it is now
    pub now: Pose,
    /// The identity that all occurrences of the component share
    pub carrier: &'a str,
    /// Its own identity
    pub identity: &'a str,
    /// Its record in the table of components
    pub instance: u64,
    /// The space of names that it is in
    pub space: u64,
}

/// An occurrence of a component
pub fn occurrence(of: &Occurrence) -> Result<Draft> {
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    out.u8(1)
        .u32(1)
        .reference(of.aggregate)
        .u32(of.copies)
        .u32(1)
        .u8(0)
        .u8(of.is_grounded.into())
        .u8(0)
        .u32(of.number);
    pose(out, &of.first).utf16(of.carrier)?.utf16(of.identity)?;
    across(out, of.instance, Into::Act).reference(of.aggregate);
    pose(out, &of.now).zeros(9).reference(of.space);
    Ok(draft)
}

/// The step that made a component
pub fn created(
    around: &Around,
    origin: u64,
    number: u32,
    placed: u64,
    made: u64,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::blank(10);
    draft
        .values
        .reference(origin)
        .utf16(NOBODY)?
        .zeros(3)
        .u32(0)
        .u32(NO_STATE)
        .utf16("CreateComponent")?
        .u32(number)
        .zeros(QUIET)
        .reference(made)
        .u8(0)
        .u32(NO_STATE);
    draft.cost(around, beside).reference(placed).u8(0);
    Ok(draft.owned_by(around.owned))
}

/// Ties an occurrence to the step that placed it
pub fn occupied(owned: u64, occurrence: u64, times: u64, placed: u64) -> Draft {
    let mut draft = Draft::blank(10);
    draft
        .values
        .reference(occurrence)
        .raw(&[1, 0, 0])
        .reference(times)
        .u8(0)
        .reference(placed);
    draft.owned_by(owned)
}

/// The records that a step which places an occurrence names
#[derive(Clone, Copy, Debug)]
pub struct Placing {
    /// The step itself
    pub own: u64,
    /// What ties it to its occurrence
    pub occupied: u64,
    /// The table of what the step made
    pub made: u64,
    /// The scene
    pub scene: u64,
    /// Its number among the steps of its kind
    pub number: u32,
}

/// The step that placed the first occurrence of a component
pub fn placed(
    around: &Around,
    at: &Pose,
    of: Placing,
    [created, origin]: [u64; 2],
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::blank(14);
    let out = &mut draft.values;
    out.reference(of.occupied).u8(1);
    pose(out, at)
        .utf16(NOBODY)?
        .zeros(3)
        .u32(1)
        .reference(of.occupied)
        .u32(NO_STATE)
        .u32(0)
        .u32(of.number)
        .zeros(8)
        .u32(3)
        .reference(of.own)
        .reference(created)
        .reference(origin)
        .zeros(3)
        .reference(of.made)
        .reference(of.scene)
        .u32(NO_STATE);
    draft.cost(around, beside).reference(of.own).u8(0);
    Ok(draft.owned_by(around.owned))
}

/// The step that placed another occurrence of a component, from the operand of the first occurrence
/// and the operand of the design
pub fn pasted(
    around: &Around,
    at: &Pose,
    of: Placing,
    [source, root]: [u64; 2],
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::blank(11);
    let out = &mut draft.values;
    out.reference(source).u8(0);
    rows_of(out, at)
        .reference(root)
        .u32(0)
        .reference(of.occupied)
        .raw(&[1, 0]);
    rows_of(out, at)
        .utf16(NOBODY)?
        .zeros(3)
        .u32(1)
        .reference(of.occupied)
        .u32(NO_STATE)
        .utf16("CopyPaste")?
        .u32(of.number)
        .zeros(QUIET)
        .reference(of.made)
        .reference(of.scene)
        .u32(NO_STATE);
    draft.cost(around, beside).zeros(2);
    Ok(draft.owned_by(around.owned))
}

/// Why a step names an operand
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// It copies it
    Copy = 0,
    /// It joins it
    Join = 2,
}

/// What a step moves or copies: an occurrence by its table of places, or the design
pub fn operand(scope: u64, path: u64, poses: Option<u64>, at: &Pose, by: Use) -> Draft {
    let mut draft = Draft::blank(28);
    let out = &mut draft.values;
    out.u32(3).zeros(13);
    match poses {
        Some(id) => out.reference(id),
        None => out.null(),
    };
    pose(out, at)
        .u8(0)
        .reference(scope)
        .reference(path)
        .u32(by as u32)
        .zeros(2);
    draft
}

/// Leads from a step to the name of what it moves
pub fn operand_path(name: u64, by: Use) -> Draft {
    let mut draft = Draft::blank(10);
    let out = &mut draft.values;
    out.u8((by == Use::Join).into()).u32(1).reference(name);
    draft
}

/// Names an occurrence and the component in it, as the design with the identity `context` sees it
pub fn occurrence_name(identity: &str, asset: &str, [child, context]: [&str; 2]) -> Result<Draft> {
    let mut draft = Draft::blank(10);
    let out = &mut draft.values;
    out.u32(1).utf16(identity)?;
    for (id, end) in [(child, 4), (context, 8)] {
        out.utf16(asset)?.utf16(id)?.u32(2).zeros(end);
    }
    Ok(draft)
}

/// Names the design itself
pub fn design_name(asset: &str, context: &str) -> Result<Draft> {
    let mut draft = Draft::blank(14);
    let out = &mut draft.values;
    out.utf16(NOBODY)?.zeros(4).u32(1).zeros(4);
    out.utf16(asset)?.utf16(context)?.u32(2).zeros(8);
    Ok(draft)
}

/// Where an occurrence stood after each step that moved it, or the table of the design itself
///
/// `links` are the root in the table of components and in the design, `uses` what computes a place
pub fn poses(
    number: Option<u32>,
    after: &[(u64, Pose)],
    links: [u64; 2],
    uses: &[u64],
) -> Result<Draft> {
    let mut draft = Draft::blank(14);
    let out = &mut draft.values;
    out.count(uses.len())?;
    for &id in uses {
        out.reference(id);
    }
    out.u32(0);
    path(out, number, links)?;
    out.u32(match after.len() {
        0 => NO_STATE,
        count => u32::try_from(count - 1)?,
    });
    out.count(after.len())?;
    for (step, at) in after {
        out.raw(&[1, 0]).reference(*step);
        pose(out, at);
    }
    Ok(draft)
}

/// The way to an occurrence by its number in the table of components, or to the design
fn path(out: &mut Writer, number: Option<u32>, [catalog, aggregate]: [u64; 2]) -> Result<()> {
    out.u8(3).count(number.iter().len())?;
    if let Some(number) = number {
        out.u32(number);
    }
    across(out, catalog, Into::Act).reference(aggregate);
    Ok(())
}

/// The records and values of one side of a joint
#[derive(Clone, Copy, Debug)]
pub struct Side {
    /// The scope of the side
    pub scope: u64,
    /// Its frame
    pub frame: u64,
    /// The settings of the frame
    pub settings: u64,
    /// The point that the frame stands on
    pub point: u64,
    /// The input that names this point
    pub place: u64,
}

/// One side of a joint. The side of the component names its joint
pub fn side(
    around: &Around,
    of: Side,
    (identity, number): (&str, u32),
    made: u64,
    joint: Option<u64>,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::blank(12);
    draft
        .values
        .reference(of.frame)
        .utf16(identity)?
        .zeros(3)
        .u32(3)
        .reference(of.frame)
        .reference(of.point)
        .reference(of.place)
        .u32(NO_STATE)
        .utf16("JointOrigin")?
        .u32(number)
        .zeros(QUIET)
        .reference(made)
        .u8(0)
        .u32(NO_STATE);
    let out = draft.cost(around, beside);
    match joint {
        Some(id) => out.reference(id),
        None => out.null(),
    };
    out.u8(0);
    Ok(draft.owned_by(around.owned))
}

/// The frame of one side of a joint, in the version that the frames of sketches have
pub fn frame(around: &Around, of: Side, at: &Pose, wrapper: u64, beside: Beside) -> Draft {
    let mut draft = Draft::blank(44);
    let out = &mut draft.values;
    out.u8(1).reference(of.settings).zeros(8);
    pose(out, at)
        .zeros(35)
        .u32(20)
        .zeros(5)
        .u32(1)
        .reference(of.point)
        .zeros(2)
        .u32(1)
        .reference(wrapper)
        .u32(0)
        .u32(4)
        .zeros(10);
    draft.within(of.scope, around, beside)
}

/// The settings of a frame that nobody changed
pub fn frame_settings(frame: u64) -> Draft {
    let mut draft = Draft::blank(15);
    draft.inner = Some(draft.values.0.len());
    draft.values.zeros(8).reference(frame);
    draft
}

/// Where a point of a component was when it was picked
pub fn point_track(pointer: u64) -> item::Draft {
    let mut draft = item::Draft::default();
    draft.values.zeros(10 + 3 * 8);
    // no motion follows
    draft.values.u8(1).reference(pointer);
    draft
}

/// The values of a joint and the records that it names
#[derive(Clone, Debug)]
pub struct Joint<'a> {
    /// The scopes of its sides, first the one of the component
    pub sides: [u64; 2],
    /// The frames of the sides, each in the space of its component
    pub frames: [Pose; 2],
    /// The identities of the sides and of the joint
    pub identities: [&'a str; 3],
    /// The owners of its angle and its offsets along x, y and z
    pub sizes: [u64; 4],
    /// The operands of the sides
    pub operands: [u64; 2],
    /// The relation that it keeps
    pub relation: u64,
    /// The table of what it made
    pub made: u64,
    /// The scene
    pub scene: u64,
    /// Its number among the joints
    pub number: u32,
}

/// The step of a joint that holds a component in the frame of the design
pub fn joint(around: &Around, of: &Joint, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::blank(22);
    let out = &mut draft.values;
    for ((side, frame), identity) in of.sides.iter().zip(&of.frames).zip(of.identities) {
        out.reference(*side).zeros(6);
        pose(out, frame).utf16(identity)?;
    }
    let [angle, x, y, z] = of.sizes;
    out.u32(0).reference(angle).zeros(2);
    out.reference(z).reference(x).reference(y).zeros(2);
    out.u32(0).count(of.operands.len())?;
    for id in of.operands {
        out.reference(id);
    }
    out.reference(of.relation)
        .utf16(of.identities[2])?
        .zeros(3)
        .count(of.sizes.len())?;
    for id in of.sizes {
        out.reference(id);
    }
    out.u32(NO_STATE)
        .utf16("Assemble")?
        .u32(of.number)
        .zeros(QUIET)
        .reference(of.made)
        .reference(of.scene)
        .u32(NO_STATE);
    draft.cost(around, beside).zeros(2);
    Ok(draft.owned_by(around.owned))
}

/// The relation between an occurrence and the design that a joint keeps
pub fn relation(
    occurrence: u64,
    number: u32,
    frames: &[Pose; 2],
    links: [u64; 2],
    list: u64,
) -> Result<Draft> {
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    out.u8(1).u32(1).reference(occurrence).u32(1).zeros(30);
    out.u32(1).u8(0).u32(2);
    for (number, frame) in [Some(number), None].into_iter().zip(frames) {
        pose(out, frame).u32(0);
        path(out, number, links)?;
    }
    out.zeros(5).reference(list);
    Ok(draft)
}

/// The group of a relation
pub fn relation_group(relation: u64, links: [u64; 2], list: u64) -> Result<Draft> {
    let mut draft = Draft::blank(8);
    let out = &mut draft.values;
    out.u8(1).u32(1).reference(relation).zeros(38);
    out.u32(1).u8(1).u32(0);
    path(out, None, links)?;
    out.reference(relation).u8(0).reference(list);
    Ok(draft)
}

/// Ties a joint to the table of places of the design
pub fn relation_use(joint: u64, group: u64, poses: u64) -> Draft {
    let mut draft = Draft::blank(10);
    draft
        .values
        .u32(1)
        .u8(1)
        .zeros(32)
        .reference(joint)
        .reference(joint)
        .reference(group)
        .reference(poses)
        .u32(0);
    draft
}
