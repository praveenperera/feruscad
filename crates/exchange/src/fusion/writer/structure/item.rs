//! The items that this crate adds to a timeline: a cut, a hole through everything, a fillet, a
//! chamfer, a motion of a body and a combination of two
//!
//! An item is a scope with about thirty records around it. Each function here writes one kind of
//! record, field by field, in the form that cleared reference files have

use eyre::Result;

use super::bytes::Writer;
use super::segment::Type;

/// A kind of record, and the kind whose header stands inside of it
#[derive(Debug)]
pub struct Kind {
    guid: &'static str,
    base: &'static str,
    version: u32,
    module: &'static str,
    /// The ancestor that writes the second half of the record
    inner: Option<&'static Kind>,
}

/// The type of a revolution, which the format library writes
pub const REVOLVE: &str = "E3849A15-2FC6-42A0-AF3A-2F1D7273B406";
/// The type of the start of a revolution
pub const REVOLVE_START: &str = "63D2920D-7EC2-49C4-9F08-315197F9E657";

impl Kind {
    /// The type of the records
    pub fn guid(&self) -> &'static str {
        self.guid
    }

    /// The row of the type table
    pub fn row(&self) -> Type {
        Type {
            guid: self.guid.to_owned(),
            base: self.base.to_owned(),
            version: self.version,
            module: self.module.to_owned(),
        }
    }

    /// The row of the kind inside
    pub fn inner(&self) -> Option<Type> {
        self.inner.map(Self::row)
    }
}

macro_rules! kinds {
    ($($(#[$doc:meta])* $name:ident = $guid:literal, $base:literal, $version:literal, $module:literal, $inner:expr;)*) => {$(
        $(#[$doc])*
        pub const $name: Kind =
            Kind { guid: $guid, base: $base, version: $version, module: $module, inner: $inner };
    )*};
}

/// What every record that a person can see belongs to
const ITEM: Kind = Kind {
    guid: "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
    base: "98542EB9-A4F2-4137-A808-DBB5B3CD6159",
    version: 1,
    module: "DataModel",
    inner: None,
};

/// What every record that names something belongs to
const NAMED: Kind = Kind {
    guid: "70F5E801-1E8E-436E-8A09-36487F8A2859",
    base: "98542EB9-A4F2-4137-A808-DBB5B3CD6159",
    version: 0,
    module: "EntityTracking",
    inner: None,
};

kinds! {
    /// An extrusion
    CUT = "DD405BC2-D673-44F0-8833-5CB2A1C186C7", "3FED63D9-CDC5-4334-A5C5-6C10271320D5", 8, "Fusion", Some(&ITEM);
    /// A hole
    HOLE = "1C037A07-4A15-43F6-ABFC-BBF61B9038D4", "2EDC2536-D95B-4469-8ACA-DC07124D9C43", 7, "Fusion", Some(&ITEM);
    /// A fillet
    FILLET = "A07D5F17-68CB-464D-9935-BF68E98A865F", "666BFBBC-2150-4C5F-AAF7-09AB3C3D9E47", 3, "Fusion", Some(&ITEM);
    /// Edges with one radius
    FILLET_SET = "4A557CE2-375C-4F69-AA76-2403109F1493", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 10, "Fusion", None;
    /// A chamfer
    CHAMFER = "F757D611-217B-4B72-9C41-B617BDCE43DA", "666BFBBC-2150-4C5F-AAF7-09AB3C3D9E47", 3, "Fusion", Some(&ITEM);
    /// Edges with one size of chamfer
    CHAMFER_SET = "0D383DB2-A6E5-48C7-82D5-ED3DD0C275C5", "D0D7E795-ECF7-48A8-A7A3-F983C5A29F8B", 2, "Fusion", Some(&ITEM);
    /// A motion of a body
    MOVE = "64E40C8E-E564-469C-8690-5C4E77C1B02C", "666BFBBC-2150-4C5F-AAF7-09AB3C3D9E47", 0, "Fusion", Some(&ITEM);
    /// Where a motion puts a body
    TRANSFORM = "84E6245F-1CDC-4FB8-8048-163A85FAD3F0", "E8BDB9D4-2E39-405C-B05E-E2206AD3F125", 3, "Fusion", Some(&ITEM);
    /// A body that uses others up
    COMBINE = "2A94257F-2020-4B19-9A68-103A2672F1B7", "2EDC2536-D95B-4469-8ACA-DC07124D9C43", 1, "Fusion", Some(&ITEM);
    /// The part of a combination that its lasting number names
    OPERATION = "2E3AC990-483D-4A55-8662-C064B976A957", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 5, "Fusion", None;
    /// A group of inputs
    GROUP = "2CA5A1CD-C99B-4C9B-91AF-57989148E841", "F8CD0BB3-2CE6-4236-8C1B-6D0638BF215F", 1, "Fusion", Some(&ITEM);
    /// A body as an input
    BODY = "9716F783-676D-42E0-93F9-EBF273E7C035", "6144EA59-3ACA-4172-9F14-A6531E94D69B", 1, "Fusion", Some(&ITEM);
    /// A drawn region as an input
    REGION = "4BD53E5A-0B3E-45E5-AE8B-02044306485A", "6144EA59-3ACA-4172-9F14-A6531E94D69B", 0, "Fusion", Some(&ITEM);
    /// A point or plane of a sketch as an input
    PLACE = "5A1BF548-241F-46FD-9FB5-E4B05126EB9D", "6144EA59-3ACA-4172-9F14-A6531E94D69B", 1, "Fusion", Some(&ITEM);
    /// An edge as an input
    EDGE = "5662F619-2281-4AD9-93DC-1FCFDA1062E7", "6144EA59-3ACA-4172-9F14-A6531E94D69B", 3, "Fusion", Some(&ITEM);
    /// The curves around a drawn region
    CURVES = "0D57BD2F-D09B-43FC-AD57-1E89A118C453", "70F5E801-1E8E-436E-8A09-36487F8A2859", 1, "Fusion", Some(&NAMED);
    /// The start of an extrusion
    START = "0897AF07-EF1B-42E5-BDD9-1C746A085CBC", "60F291CB-499B-4AB1-B0E5-340368671724", 0, "Fusion", Some(&ITEM);
    /// The settings of a hole
    SETTINGS = "3CDCCC70-F7AD-47C4-9112-38A52DD802D8", "60F291CB-499B-4AB1-B0E5-340368671724", 0, "Fusion", Some(&ITEM);
    /// Where a hole starts
    HOLE_POINT = "69EE2FA7-BCC7-449E-9CA9-976CEFDFED44", "2CA5A1CD-C99B-4C9B-91AF-57989148E841", 3, "Fusion", Some(&ITEM);
    /// The direction of a hole
    HOLE_CARRIER = "F2A7590D-6654-4674-B393-A2AEF4FEC48A", "2CA5A1CD-C99B-4C9B-91AF-57989148E841", 4, "Fusion", Some(&ITEM);
    /// The owner of a size
    OWNER = "D91D429C-1BB5-4640-B49F-69AF14F463E9", "B24D5130-8751-4272-8143-D230D8757873", 0, "Fusion", Some(&ITEM);
    /// The table of what an item made
    MADE = "B7F34D7B-DAC4-41A5-B67D-D672537C3BFA", "CB844AB6-240D-4fc9-9C9F-3679DC896D6F", 2, "Fusion", Some(&ITEM);
    /// The times of a record
    TIMES = "6CCF41D5-40BE-48ED-A834-18F3EAED6C57", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 1, "Fusion", None;
    /// The empty record beside another
    COMPANION = "5FBE538E-139B-46D4-BCAF-CC796D1E1F78", "98542EB9-A4F2-4137-A808-DBB5B3CD6159", 0, "Fusion", None;
    /// How a body or an edge is found again
    RECIPE = "7ACC2A03-0261-4879-A14A-A93D661A5BDC", "70F5E801-1E8E-436E-8A09-36487F8A2859", 3, "EntityTracking", None;
    /// Points at a name
    POINTER = "CB4F4CC2-9D6F-48BA-9B1F-20C1992C9C9C", "5C069ACB-169F-4555-9792-815B4671DDA0", 2, "EntityTracking", None;
    /// A wall that an item made
    WALL = "335CC7BD-BBE5-40AA-9E8C-5EC99D427A3A", "5C069ACB-169F-4555-9792-815B4671DDA0", 0, "EntityTracking", None;
    /// A round face that a fillet made
    ROUND = "4B31DA1B-FCD6-4527-BC3E-BE1FBAF867FE", "5C069ACB-169F-4555-9792-815B4671DDA0", 1, "EntityTracking", None;
    /// The curve that a wall came from
    WALL_CURVE = "2DEE34BE-FA70-4D54-979C-164D86FDA786", "70F5E801-1E8E-436E-8A09-36487F8A2859", 2, "EntityTracking", None;
    /// The name of a point of a sketch
    SKETCH_POINT = "D95DBAC0-238B-4429-A0AD-4AE5BEE79ADF", "70F5E801-1E8E-436E-8A09-36487F8A2859", 0, "EntityTracking", None;
    /// The name of a sketch or a body
    WHOLE = "90055C05-546C-4EE7-B3C9-3DD922AD0C9C", "70F5E801-1E8E-436E-8A09-36487F8A2859", 0, "EntityTracking", None;
    /// A number that stays with an input
    IDENTITY = "C46D3EEB-40E1-43FA-83DC-9CB204335417", "FA85BB02-9D57-4E5E-A3A1-3D150C7ED082", 1, "EntityTracking", None;
    /// The wrapper of a group
    WRAPPER = "2DF7DA30-A4E4-4260-AFD1-D9C7154CB44B", "872045B4-F653-4691-9752-ABC7684834BF", 0, "EntityTracking", None;
    /// Where a point was when it was picked
    POINT_TRACK = "994C518A-A831-400A-B7C7-16DAC55F4F1C", "872045B4-F653-4691-9752-ABC7684834BF", 0, "EntityTracking", None;
    /// Where a plane was when it was picked
    PLANE_TRACK = "CC54ECAD-6DE8-4DE1-803D-BBE0E751975B", "9A171A9A-5599-4872-987C-9B5E8E2A6C9C", 0, "EntityTracking", None;
    /// Where an edge was when it was picked
    EDGE_TRACK = "50AEE8B4-9456-4DD7-847D-6F6C909BBB9D", "518AD6D6-763A-472C-9F19-9CFF03E8DC45", 0, "EntityTracking", None;
}

/// The values of a record, and where the header of the kind inside goes
#[derive(Debug, Default)]
pub struct Draft {
    /// The values without any header
    pub values: Writer,
    /// The place of the second header
    pub inner: Option<usize>,
}

impl Draft {
    fn start() -> Self {
        let mut draft = Self::default();
        draft.values.zeros(10);
        draft
    }

    fn inner(&mut self) -> &mut Writer {
        self.inner = Some(self.values.0.len());
        &mut self.values
    }
}

/// When a record was made and how long that took, as the file states it for the first solid
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    /// Microseconds of the origin
    pub origin: u64,
    /// Microseconds of the items
    pub item: u64,
    /// A counter that grows with each change
    pub epoch: u32,
    /// How long the work took
    pub seconds: f64,
}

/// What all records of an item share
#[derive(Clone, Debug)]
pub struct Shared {
    /// The scope of the item
    pub scope: u64,
    /// The list of all records that items own
    pub owned: u64,
    /// The time
    pub clock: Clock,
    /// The identity of the design
    pub asset: String,
    /// The identity of the component that holds the body
    pub context: String,
}

/// The two records that stand beside most others: one with times and one that is empty
#[derive(Clone, Copy, Debug)]
pub struct Beside {
    /// The one with times
    pub times: u64,
    /// The empty one
    pub companion: u64,
}

impl Shared {
    fn cost(&self, out: &mut Writer) {
        let Clock { epoch, seconds, .. } = self.clock;
        out.u32(epoch).f64(seconds).u32(epoch);
    }

    /// The end of a record that belongs to an item
    fn end(&self, draft: &mut Draft, beside: Beside) {
        let out = &mut draft.values;
        self.cost(out);
        out.reference(beside.companion)
            .raw(&[1, 0, 0])
            .reference(beside.times)
            .u8(0);
        out.reference(self.scope);
        draft.inner().zeros(8).reference(self.owned);
    }
}

/// How the tail of a scope is filled
#[derive(Clone, Debug)]
pub struct Tail {
    /// The state of the solid after the item
    pub state: u32,
    /// The state before it
    pub before: u32,
    /// The kind of the item in words
    pub family: &'static str,
    /// Its number among the items of its kind
    pub ordinal: u32,
    /// The table of what the item made
    pub made: u64,
}

fn scope_end(
    draft: &mut Draft,
    shared: &Shared,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<()> {
    let out = &mut draft.values;
    out.utf16("00000000-0000-0000-0000-000000000000")?
        .zeros(3)
        .count(refs.len())?;
    for &id in refs {
        out.reference(id);
    }
    // two texts that a person could give are empty
    out.u32(tail.state)
        .utf16(tail.family)?
        .u32(tail.ordinal)
        .zeros(15)
        .reference(tail.made);
    out.u8(0).u32(tail.before);
    shared.cost(out);
    out.reference(beside.companion)
        .raw(&[1, 0, 0])
        .reference(beside.times)
        .zeros(2);
    draft.inner().zeros(8).reference(shared.owned);
    Ok(())
}

/// The records that a cut names
#[derive(Clone, Copy, Debug)]
pub struct CutParts {
    /// The owner of the way from the sketch to where the cut starts, or nothing for one that starts
    /// on the sketch
    pub offset: Option<u64>,
    /// The owner of its depth
    pub depth: u64,
    /// The owner of its slope
    pub taper: u64,
    /// The record of its start
    pub start: u64,
    /// The group with the drawn region
    pub profile: u64,
    /// The group with the body
    pub body: u64,
}

/// The scope of an extrusion that takes material away along the normal of its sketch
pub fn cut(
    shared: &Shared,
    of: CutParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    // operation 2 is a cut, in the direction of the normal, over a distance on one side
    out.zeros(9).u32(1).u32(0).u32(2).u32(1).u32(2).u8(0).raw(&[
        1,
        u8::from(of.offset.is_some()),
        0,
        0,
        0,
    ]);
    out.f64(0.0).f64(0.0).f64(1.0);
    match of.offset {
        Some(offset) => out.reference(offset),
        None => out.null(),
    };
    out.null()
        .reference(of.depth)
        .reference(of.start)
        .u8(0)
        .reference(of.taper)
        .u8(0);
    out.u32(1).zeros(36);
    out.u32(1)
        .reference(of.profile)
        .u32(0)
        .u32(0)
        .u32(0)
        .u32(1)
        .reference(of.body);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The records that a hole names
#[derive(Clone, Copy, Debug)]
pub struct HoleParts {
    /// The track of the point of the sketch
    pub track: u64,
    /// The lasting number of the hole
    pub identity: u64,
    /// The record with the place
    pub point: u64,
    /// The record with the direction
    pub carrier: u64,
    /// The owner of the diameter
    pub diameter: u64,
    /// The owner of the angle of the tip
    pub tip: u64,
    /// The record with the settings
    pub settings: u64,
    /// The group with the bodies that it goes through
    pub through: u64,
    /// The group with the bodies that it changes
    pub body: u64,
}

/// The name of the value that a hole through everything keeps in case a person gives it a depth
const SPARE_DEPTH: &str = "SavedHoleDepthInNonDistanceExtentsCase";

/// The scope of a plain hole at a point of a sketch through everything
pub fn hole(
    shared: &Shared,
    of: HoleParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(9)
        .u8(1)
        .u32(1)
        .ascii(SPARE_DEPTH)?
        .ascii("IntrinsicMetaTypedouble")?
        .f64(1.0);
    // no thread, an end that is no distance, no standard size with its four names, and no wider top
    out.u32(0).raw(&[1, 1, 1, 0]).u32(1).zeros(16).u32(0);
    // the sketch is on XY and the through hole runs along its normal
    out.u8(1);
    out.u32(0);
    out.u32(1).reference(of.track).u64(of.identity).u32(0);
    out.u32(1)
        .reference(of.point)
        .reference(of.carrier)
        .u8(0)
        .reference(of.diameter);
    out.reference(of.settings).zeros(6).reference(of.tip);
    out.u32(1)
        .reference(of.through)
        .zeros(20)
        .u32(1)
        .reference(of.body);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The scope of a fillet with one set of edges
pub fn fillet(
    shared: &Shared,
    [set, edges]: [u64; 2],
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    draft
        .values
        .u32(1)
        .reference(set)
        .u32(0)
        .raw(&[1, 0, 1])
        .zeros(9)
        .u32(1)
        .reference(edges);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The scope of a chamfer with one set of edges
pub fn chamfer(
    shared: &Shared,
    [set, edges]: [u64; 2],
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(1).raw(&[0, 1]).u32(1).u64(1).raw(&[1, 0]).u32(1);
    out.reference(set).u32(1).reference(edges);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The scope of a motion of one body
pub fn motion(
    shared: &Shared,
    transform: u64,
    body: u64,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(9).u8(1).u32(0).reference(transform);
    out.u32(1).reference(body);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// How a motion states where a body goes: as the rows of one matrix
const FREE_MOTION: u32 = 5;

/// Where a motion puts a body, by the rows of a matrix with lengths in cm
pub fn transform(shared: &Shared, rows: [[f64; 4]; 3], beside: Beside) -> Draft {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(32).u32(FREE_MOTION).u8(0);
    for value in rows.into_iter().flatten().chain([0.0, 0.0, 0.0, 1.0]) {
        out.f64(value);
    }
    out.raw(&[0, 0, 1, 0, 0, 0, 0])
        .reference(shared.scope)
        .zeros(9);
    shared.end(&mut draft, beside);
    draft
}

/// What a combination does with the material of its bodies
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joining {
    /// Keeps that of both
    Join,
    /// Takes that of the tool away
    Cut,
    /// Keeps what both share
    Intersect,
}

impl Joining {
    /// The word that states it
    pub fn word(self) -> u32 {
        match self {
            Self::Join => 0,
            Self::Cut => 1,
            Self::Intersect => 2,
        }
    }
}

/// The records that a combination names
#[derive(Clone, Copy, Debug)]
pub struct CombineParts {
    /// What it does
    pub joining: Joining,
    /// The record of its operation
    pub operation: u64,
    /// The lasting number of the operation
    pub identity: u64,
    /// The group with the tool
    pub tool: u64,
    /// The entry of the tool in the browser, which it takes away
    pub used: u64,
    /// The group with the body that stays
    pub body: u64,
}

/// The scope of a combination that uses one tool up
pub fn combine(
    shared: &Shared,
    of: CombineParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    // it keeps no tool and makes no new component
    out.u32(of.joining.word()).u32(0).u8(0).u8(0);
    out.u32(1).reference(of.operation).u64(of.identity);
    out.u32(1).reference(of.tool).u32(0).u32(0);
    out.u32(1).reference(of.used);
    out.u32(1).reference(of.body);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The record of the operation of a combination
pub fn operation(scope: u64) -> Draft {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(28).u32(3).zeros(14).raw(&[1, 0]);
    out.reference(scope).zeros(7);
    draft
}

/// The set of a chamfer that goes on along smooth edges
pub fn chamfer_set(shared: &Shared, edges: u64, size: u64, times: u64) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.raw(&[1, 0, 0]);
    out.reference(size).null().u32(1);
    out.reference(edges)
        .zeros(2)
        .u32(1)
        .u8(1)
        .zeros(2)
        .reference(times)
        .u8(0)
        .reference(shared.scope);
    draft.inner().zeros(8).reference(shared.owned);
    draft
}

/// The set of a fillet with one radius that goes on along smooth edges
pub fn fillet_set(edges: u64, radius: u64, weight: u64) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.raw(&[0, 0, 1, 0, 0, 1, 0, 0])
        .reference(edges)
        .zeros(23)
        .reference(radius);
    out.u32(0).u32(0).reference(weight).zeros(4);
    draft
}

/// What a group of inputs is for
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The bodies that a hole, a motion or a combination changes
    Drilled,
    /// The bodies that a hole goes through, or the tools of a combination
    Through,
    /// The bodies that a cut changes, or the edges that a fillet or chamfer changes
    Treated,
    /// The regions of a sketch
    Drawn,
}

impl Role {
    fn word(self) -> u32 {
        match self {
            Self::Drilled => 4,
            Self::Through => 5,
            Self::Treated => 8,
            Self::Drawn => 65,
        }
    }
}

/// The name of the lasting number that the tools of a combination state
const OPERATION_NUMBER: &str = "DcFeatureOperationIdFlag";

/// A group of inputs. The tools of a combination also state the lasting number of its operation
pub fn group(
    shared: &Shared,
    members: &[u64],
    role: Role,
    operation: Option<u64>,
    wrapper: u64,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(9);
    match operation {
        Some(number) => out
            .u8(1)
            .u32(1)
            .ascii(OPERATION_NUMBER)?
            .ascii("IntrinsicMetaTypeuint64")?
            .u64(number),
        None => out.u8(0),
    };
    out.count(members.len())?;
    for &id in members {
        out.reference(id);
    }
    out.zeros(2)
        .u32(1)
        .reference(wrapper)
        .u32(0)
        .u32(role.word())
        .zeros(10);
    shared.end(&mut draft, beside);
    Ok(draft)
}

/// How an item names a body
#[derive(Clone, Copy, Debug)]
pub enum BodyUse {
    /// As something that it changes
    Changed,
    /// As something that it goes through, with the record that names the body itself
    Through {
        /// That record
        itself: u64,
    },
    /// As something that it uses up, with the record that names the body itself
    Tool {
        /// That record
        itself: u64,
    },
}

/// A whole body as an input: by the step that made it, and by its entry in the browser
pub fn body(
    shared: &Shared,
    made_by: u64,
    recipe: u64,
    node: u64,
    used: BodyUse,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(1).u64(made_by).u32(33).reference(recipe);
    out.u32(1)
        .utf16(&shared.asset)?
        .utf16(&shared.context)?
        .u32(2)
        .u32(0);
    let (word, kind) = match used {
        BodyUse::Changed => {
            out.u32(0);
            (8, 0)
        }
        BodyUse::Through { itself } => {
            out.u32(1).reference(itself);
            (9, 0)
        }
        BodyUse::Tool { itself } => {
            out.u32(1).reference(itself);
            (9, 2)
        }
    };
    out.u32(1).reference(node).u32(word).u8(kind).zeros(9);
    shared.end(&mut draft, beside);
    Ok(draft)
}

/// How a body is found again: by the step that made it, and its key there
pub fn body_recipe(made_by: u64, key: u32) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(1)
        .u32(3)
        .u32(1)
        .u32(1)
        .ascii(&made_by.to_string())?
        .u32(key)
        .zeros(12);
    out.ascii("body_recipe_data")?.u32(0).u32(u32::MAX);
    Ok(draft)
}

/// A drawn region as an input
pub fn region(
    shared: &Shared,
    curves: u64,
    container: u64,
    identity: u64,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.reference(curves)
        .u32(1)
        .utf16(&shared.asset)?
        .utf16(&container.to_string())?;
    out.u32(1)
        .u32(0)
        .u32(1)
        .reference(identity)
        .u32(0)
        .u32(Role::Drawn.word())
        .zeros(10);
    shared.end(&mut draft, beside);
    Ok(draft)
}

/// The curves around a drawn region without holes
pub fn curves(selection: u64, around: &[u64]) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.reference(selection).u32(1).u32(1).count(around.len())?;
    for &curve in around {
        out.u32(3).u64(curve).zeros(12).u32(1).u32(1).zeros(8);
    }
    out.u8(1).u32(0);
    draft.inner().zeros(8);
    Ok(draft)
}

/// The place of a point of a sketch or its plane, as an input
pub fn place(shared: &Shared, names: u64, track: u64, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.reference(names)
        .u32(1)
        .utf16(&shared.asset)?
        .utf16(&shared.context)?
        .u32(2)
        .u32(0);
    out.u32(1).reference(track).u32(0).u32(33).zeros(10);
    shared.end(&mut draft, beside);
    Ok(draft)
}

/// Names a point of a sketch
pub fn sketch_point(container: u64, tag: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.u64(container).u64(tag);
    draft
}

/// Names a sketch or a body by its record
pub fn whole(record: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.u64(record);
    draft
}

/// Points at a record that names something
pub fn pointer(to: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.reference(to).u8(0);
    draft
}

/// Points at the point of a sketch that a hole stays on
pub fn held_pointer(to: u64) -> Draft {
    let mut draft = Draft::default();
    draft.values.zeros(9).u8(1).u32(0).reference(to).u8(0);
    draft
}

/// Where a point of a sketch was when it was picked, in a sketch that lies on the ground
pub fn point_track(at: [f64; 3], pointer: u64) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    for value in at {
        out.f64(value);
    }
    out.u8(0);
    for place in 0..16 {
        out.f64(if place % 5 == 0 { 1.0 } else { 0.0 });
    }
    out.reference(pointer);
    draft
}

/// Where the plane of a sketch was when it was picked: on the ground
pub fn plane_track() -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u8(0).f64(0.0).f64(0.0).f64(0.0);
    for value in [1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        out.f64(value);
    }
    out.raw(&[1, 0]);
    draft
}

fn reference_end(draft: &mut Draft, shared: &Shared, input: u64, wrapper: u64, beside: Beside) {
    let out = &mut draft.values;
    for _ in 0..3 {
        out.f64(-1.0);
    }
    out.u32(1)
        .reference(input)
        .zeros(2)
        .u32(1)
        .reference(wrapper)
        .u32(0)
        .u32(4)
        .zeros(10);
    shared.end(draft, beside);
}

/// Where a hole starts, by a point of a sketch
pub fn hole_point(
    shared: &Shared,
    at: [f64; 3],
    input: u64,
    wrapper: u64,
    beside: Beside,
) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(0).zeros(17);
    for value in at {
        out.f64(value);
    }
    out.u32(10);
    reference_end(&mut draft, shared, input, wrapper, beside);
    draft
}

/// The direction of a hole, by the plane of a sketch
pub fn hole_carrier(shared: &Shared, input: u64, wrapper: u64, beside: Beside) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(8)
        .zeros(24)
        .f64(0.0)
        .f64(0.0)
        .f64(1.0)
        .zeros(16)
        .u32(13)
        .u8(0);
    reference_end(&mut draft, shared, input, wrapper, beside);
    draft
}

/// The start of a cut, or the settings of a hole
pub fn start(shared: &Shared, identity: u64, beside: Beside) -> Draft {
    let mut draft = Draft::start();
    draft
        .values
        .reference(shared.scope)
        .u32(1)
        .reference(identity);
    shared.end(&mut draft, beside);
    draft
}

/// The owner of a size
pub fn owner(
    shared: &Shared,
    local: u32,
    ordinal: u32,
    value: f64,
    parameter: u64,
    companion: u64,
) -> Draft {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(8)
        .u32(257)
        .u8(0)
        .reference(shared.scope)
        .u32(local)
        .u8(0)
        .f64(value);
    out.reference(parameter)
        .u32(ordinal)
        .zeros(4)
        .reference(shared.scope)
        .raw(&[1, 0, 0]);
    out.reference(companion).u8(0).reference(shared.scope);
    draft.inner().zeros(8).reference(shared.owned);
    draft
}

/// The time of the owner of a size
pub fn owner_time(owner: u64, clock: Clock) -> Draft {
    let mut draft = Draft::default();
    draft
        .values
        .zeros(20)
        .reference(owner)
        .u64(clock.item)
        .zeros(8);
    draft
}

/// The times of what a record was made from, and its own
pub fn times(of: &[(u64, u64)], own: (u64, u64)) -> Result<Draft> {
    let mut draft = Draft::start();
    draft.values.zeros(4);
    time_list(&mut draft.values, of, own)?;
    Ok(draft)
}

/// The times of a body that is an input, which also has the name of the body
pub fn body_times(name: &str, at: u64, of: &[(u64, u64)], own: (u64, u64)) -> Result<Draft> {
    let mut draft = Draft::start();
    draft.values.u32(1).utf16(name)?.u64(at);
    time_list(&mut draft.values, of, own)?;
    Ok(draft)
}

fn time_list(out: &mut Writer, of: &[(u64, u64)], own: (u64, u64)) -> Result<()> {
    out.raw(&[1, 1]).count(of.len())?;
    for &(id, time) in of.iter().chain([&own]) {
        out.reference(id).u64(time);
    }
    out.zeros(8);
    Ok(())
}

/// The empty record beside another
pub fn companion() -> Draft {
    let mut draft = Draft::default();
    // a reference to nothing in the long form
    draft.values.zeros(9).u8(1).zeros(12);
    draft
}

/// The wrapper of a group
pub fn wrapper() -> Draft {
    let mut draft = Draft::start();
    draft.values.raw(&[1, 1, 0]);
    draft
}

/// A number that stays with something that was picked
pub fn identity(shared: &Shared, number: u32, names: Option<u64>) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(number)
        .u32(0)
        .utf16(&shared.asset)?
        .utf16(&shared.context)?
        .u32(2)
        .u32(0);
    match names {
        Some(id) => out.reference(id),
        None => out.null(),
    };
    Ok(draft)
}

/// The table of what an item made, by keys that count from `first`
pub fn made(entries: &[u64], first: u64) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.count(entries.len())?;
    let mut next = first;
    for &entry in entries {
        out.reference(entry).u64(next);
        next += 1;
    }
    out.u64(next);
    draft.inner().zeros(9);
    Ok(draft)
}

/// Says that a wall came from a curve
pub fn wall_of(curve: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.reference(curve).u8(0);
    draft
}

/// The curves of a drawn loop that end where another one starts, and start where it ends
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Neighbors {
    /// Those at its start
    pub before: Vec<u64>,
    /// Those at its end
    pub after: Vec<u64>,
}

/// The curve that a wall came from, with the curves that it meets
pub fn wall_curve(curve: u64, beside: &Neighbors) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(1)
        .u32(0)
        .u32(1)
        .u32(3)
        .u64(curve)
        .zeros(8)
        .u32(1)
        .u32(1)
        .u32(1)
        .zeros(8);
    for side in [&beside.before, &beside.after] {
        out.count(side.len())?;
        for &other in side {
            out.u64(other);
        }
    }
    Ok(draft)
}

/// An edge by the parts of the extrusion that made it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeRecipe {
    /// The lasting number of the extrusion
    pub made_by: u64,
    /// The sides beside the edge, counterclockwise from outside and seen against its direction
    pub sides: [String; 2],
    /// The ends of the extrusion where it starts and ends
    pub ends: [String; 2],
}

/// How the parts of an edge between two sides lie around it. The numbers are places in the list of
/// parts, and what the others stand for is not known. The reference file has the same row for its
/// edge between two sides
const EDGE_ORDER: [i32; 29] = [
    -1, -1, 2, 0, -1, 1, -1, 2, -1, 3, 1, -1, 0, -1, 2, -1, 0, 0, -1, 3, 1, -1, 3, -1, 0, -1, 0, 0,
    -1,
];

/// The record of an [`EdgeRecipe`]
pub fn edge_recipe(edge: &EdgeRecipe) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(1).u32(3).count(4)?;
    for token in edge.sides.iter().chain(&edge.ends) {
        out.u32(1).ascii(token)?.u32(0).u32(1).u64(edge.made_by);
    }
    out.u32(0).ascii("edge_recipe_data")?;
    for value in EDGE_ORDER {
        out.u32(value.cast_unsigned());
    }
    Ok(draft)
}

/// An edge as an input
pub fn edge(shared: &Shared, recipe: u64, track: u64, node: u64, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.zeros(2)
        .reference(recipe)
        .u32(1)
        .utf16(&shared.asset)?
        .utf16(&shared.context)?
        .u32(2);
    out.u32(0)
        .u32(1)
        .reference(track)
        .u32(1)
        .reference(node)
        .u32(8)
        .zeros(10);
    // an edge has no cost of its own
    out.u32(shared.clock.epoch).f64(0.0).u32(shared.clock.epoch);
    out.reference(beside.companion)
        .raw(&[1, 0, 0])
        .reference(beside.times)
        .u8(0);
    out.reference(shared.scope);
    draft.inner().zeros(8).reference(shared.owned);
    Ok(draft)
}

/// Where an edge was when it was picked
pub fn edge_track(from: [f64; 3], along: [f64; 3]) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    for value in from.into_iter().chain(along) {
        out.f64(value);
    }
    out.zeros(3).raw(&[1, 0]);
    draft
}
