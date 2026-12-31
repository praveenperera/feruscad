//! The records that place a component in a design: how it came to be, where it stands, and the joint
//! that computes its place
//!
//! Each function writes one kind of record in the form that cleared reference files have

pub mod motion;
pub mod side;

use eyre::{OptionExt, Result, bail, ensure};

use super::super::bytes::{Reader, Writer};
use super::super::item::{Beside, Clock};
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    /// The value of a slide that a joint leaves
    SLIDE_VALUE = "86773490-37A9-48F9-BCF1-70D521A03F1D", "855F0A64-6286-4FFC-B918-BC394F600107", 0, "Component";
    /// The value of a turn that a joint leaves
    TURN_VALUE = "6D029C3E-BAD8-4DAF-A7A3-7CEC6D1F9A52", "855F0A64-6286-4FFC-B918-BC394F600107", 0, "Component";
    /// One side of a joint
    SIDE = "02E8AA49-08B8-439C-A8C7-221BE20143D8", "A2052F46-21B4-4AAA-9AF1-C371F0AB6CAB", 2, "Fusion";
    /// The frame of one side of a joint
    FRAME = "7B6C3C2D-4096-4E6D-B225-699E8C2D9355", "2CA5A1CD-C99B-4C9B-91AF-57989148E841", 14, "Fusion";
    /// The frame of a side as people see it in the component
    JOINT_ORIGIN = "5A17222C-CC0A-46A6-A9D6-08134C55BB44", "1E5F6CE7-7544-4DE1-8C7B-6BACF6DC8E40", 3, "Component";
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
        "834C9DEF-4C39-4587-A08D-A5BD1267B7B4",
        "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
        2,
        "DataModel",
    ),
    (
        "A7AEA631-985B-4DD1-8CE2-DE2C-14B54081",
        "834C9DEF-4C39-4587-A08D-A5BD1267B7B4",
        0,
        "CommonData",
    ),
    (
        "F405DA34-6952-47F3-9C43-ABE392459FFF",
        "A7AEA631-985B-4DD1-8CE2-DE2C-14B54081",
        2,
        "Geometry",
    ),
    (
        "8E9D588C-28EF-43C4-B9A6-AA5430A68D4B",
        "F405DA34-6952-47F3-9C43-ABE392459FFF",
        2,
        "Geometry",
    ),
    (
        "1E5F6CE7-7544-4DE1-8C7B-6BACF6DC8E40",
        "8E9D588C-28EF-43C4-B9A6-AA5430A68D4B",
        5,
        "Geometry",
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
    (
        "855F0A64-6286-4FFC-B918-BC394F600107",
        "63D6AD42-466A-40B7-9CCD-EB21BC500EF6",
        1,
        "Dimension",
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
    out.u8(1).u64(id).raw(&[0, 1]).u32(into as u32)
}

/// Reads what [`across`] writes
pub fn read_across(r: &mut Reader, into: Into) -> Result<u64> {
    ensure!(r.u8()? == 1, "a reference to another segment is null");
    let id = r.u64()?;
    ensure!(r.take(2)? == [0, 1], "{id} is in the same segment");
    ensure!(r.u32()? == into as u32, "{id} is in another segment");
    Ok(id)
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

/// Reads what [`pose`] writes
pub fn read_pose(r: &mut Reader) -> Result<Pose> {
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
    across(out, of.instance, Into::Act)
        .u8(0)
        .reference(of.aggregate);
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
    Way { number, links }.write(out)?;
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

/// A table of places as its record states it
#[derive(Clone, Debug, PartialEq)]
pub struct Poses {
    /// What computes a place
    pub uses: Vec<u64>,
    /// The occurrence, or the design
    pub way: Way,
    /// The steps that moved it, with the place after each
    pub after: Vec<(u64, Pose)>,
}

/// Reads what [`poses`] writes
pub fn read_poses(body: &[u8]) -> Result<Poses> {
    let mut r = Reader::at(body, 14);
    let uses = (0..r.count(11)?).map(|_| r.reference()?.ok_or_eyre("a use has no record"));
    let uses = uses.collect::<Result<_>>()?;
    ensure!(r.u32()? == 0, "a table of places has another form");
    let way = Way::read(&mut r)?;
    let current = r.u32()?;
    let after = (0..r.count(14)?).map(|_| {
        ensure!(r.take(2)? == [1, 0], "a place has another form");
        let step = r.reference()?.ok_or_eyre("a place has no step")?;
        Ok((step, read_pose(&mut r)?))
    });
    let after: Vec<_> = after.collect::<Result<_>>()?;
    let last = match after.len() {
        0 => NO_STATE,
        count => u32::try_from(count - 1)?,
    };
    ensure!(current == last, "a table does not stand at its last place");
    ensure!(r.left() == 0, "a table of places goes on after its places");
    Ok(Poses { uses, way, after })
}

/// The way to an occurrence, or to the design
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way {
    /// The number of the occurrence in the table of components
    pub number: Option<u32>,
    /// The root in the table of components and in the design
    pub links: [u64; 2],
}

impl Way {
    fn write(&self, out: &mut Writer) -> Result<()> {
        out.u8(3).count(self.number.iter().len())?;
        if let Some(number) = self.number {
            out.u32(number);
        }
        let [catalog, aggregate] = self.links;
        across(out, catalog, Into::Act).reference(aggregate);
        Ok(())
    }

    fn read(r: &mut Reader) -> Result<Self> {
        ensure!(r.u8()? == 3, "the way to an occurrence has another form");
        let number = match r.u32()? {
            0 => None,
            1 => Some(r.u32()?),
            count => bail!("the way to an occurrence has {count} steps"),
        };
        let catalog = read_across(r, Into::Act)?;
        let aggregate = r.reference()?;
        let aggregate = aggregate.ok_or_eyre("the way to an occurrence starts nowhere")?;
        Ok(Self {
            number,
            links: [catalog, aggregate],
        })
    }
}

/// The owners of the sizes of a joint
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// The angles around x and y. Joints of older files have none
    pub tilts: Option<[u64; 2]>,
    /// The angle around z
    pub angle: u64,
    /// The offsets along x, y and z
    pub shift: [u64; 3],
}

impl Sizes {
    /// All owners as a joint lists them
    pub fn in_order(&self) -> Vec<u64> {
        let tilts = self.tilts.into_iter().flatten();
        tilts.chain([self.angle]).chain(self.shift).collect()
    }
}

/// The values of a joint and the records that it names
#[derive(Clone, Debug)]
pub struct Joint<'a> {
    /// The scopes of its sides
    pub sides: [u64; 2],
    /// The frames of the sides, each in the space of its component
    pub frames: [Pose; 2],
    /// The identities of the sides and of the joint
    pub identities: [&'a str; 3],
    /// The owners of its sizes
    pub sizes: Sizes,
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

/// The step of a joint
pub fn joint(around: &Around, of: &Joint, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::blank(22);
    let out = &mut draft.values;
    for ((side, frame), identity) in of.sides.iter().zip(&of.frames).zip(of.identities) {
        out.reference(*side).zeros(6);
        pose(out, frame).utf16(identity)?;
    }
    let [x, y, z] = of.sizes.shift;
    out.u32(0).reference(of.sizes.angle);
    match of.sizes.tilts {
        Some([around_x, around_y]) => out.reference(around_x).reference(around_y),
        None => out.null().null(),
    };
    out.reference(z).reference(x).reference(y).zeros(2);
    out.u32(0).count(of.operands.len())?;
    for id in of.operands {
        out.reference(id);
    }
    let sizes = of.sizes.in_order();
    out.reference(of.relation)
        .utf16(of.identities[2])?
        .zeros(3)
        .count(sizes.len())?;
    for id in sizes {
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

/// A joint as its record states it
#[derive(Clone, Debug)]
pub struct JointRead {
    /// The scopes of its sides
    pub sides: [u64; 2],
    /// The frames of the sides, each in the space of its component
    pub frames: [Pose; 2],
    /// The owners of its sizes
    pub sizes: Sizes,
    /// The relation that it keeps
    pub relation: u64,
}

/// Reads what [`joint`] writes, up to the relation
pub fn read_joint(body: &[u8]) -> Result<JointRead> {
    let mut r = Reader::at(body, 22);
    let mut side = || {
        let scope = r.reference()?.ok_or_eyre("a joint has no side")?;
        ensure!(r.take(6)? == [0; 6], "a side of a joint is turned over");
        let frame = read_pose(&mut r)?;
        r.utf16()?;
        Ok::<_, eyre::Report>((scope, frame))
    };
    let (first, second) = (side()?, side()?);
    let size = |r: &mut Reader| r.reference()?.ok_or_eyre("a joint has no size");
    // the angle around z comes first, and the offset along z before the other two
    r.u32()?;
    let angle = size(&mut r)?;
    let tilts = match [r.reference()?, r.reference()?] {
        [Some(x), Some(y)] => Some([x, y]),
        [None, None] => None,
        _ => bail!("a joint only has one of its angles around x and y"),
    };
    let [z, x, y] = [size(&mut r)?, size(&mut r)?, size(&mut r)?];
    r.take(2 + 4)?;
    for _ in 0..r.count(1)? {
        r.reference()?;
    }
    let relation = r.reference()?.ok_or_eyre("a joint keeps no relation")?;
    Ok(JointRead {
        sides: [first.0, second.0],
        frames: [first.1, second.1],
        sizes: Sizes {
            tilts,
            angle,
            shift: [x, y, z],
        },
        relation,
    })
}

#[cfg(test)]
mod tests;
