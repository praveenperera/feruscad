//! The items that this crate adds to a timeline: a cut, a hole through everything, a fillet, a
//! chamfer, a motion of a body, a combination of two and a pattern of a cut around an axis
//!
//! An item is a scope with about thirty records around it. Each function here writes one kind of
//! record, field by field, in the form that cleared reference files have

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use eyre::{OptionExt, Result, ensure};

use super::super::Unsupported;
use super::bytes::{Reader, Writer};
use super::segment::{Record, Segment, Type};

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

/// Where the owner of a size names it
pub const OWNED_SIZE: usize = 37;
/// Where the owner of a count names it
pub const COUNTED_SIZE: usize = 34;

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

/// What every record that says what an item made belongs to
const TRACKED: Kind = Kind {
    guid: "5C069ACB-169F-4555-9792-815B4671DDA0",
    base: "CB844AB6-240D-4fc9-9C9F-3679DC896D6F",
    version: 1,
    module: "EntityTracking",
    inner: None,
};

kinds! {
    /// An extrusion
    CUT = "DD405BC2-D673-44F0-8833-5CB2A1C186C7", "3FED63D9-CDC5-4334-A5C5-6C10271320D5", 8, "Fusion", Some(&ITEM);
    /// A revolution that changes a body
    TURNED = "E3849A15-2FC6-42A0-AF3A-2F1D7273B406", "3FED63D9-CDC5-4334-A5C5-6C10271320D5", 2, "Fusion", Some(&ITEM);
    /// The start of a revolution
    TURNED_START = "63D2920D-7EC2-49C4-9F08-315197F9E657", "60F291CB-499B-4AB1-B0E5-340368671724", 0, "Fusion", Some(&ITEM);
    /// A sweep along a path
    SWEPT = "FCBB1707-4450-46B3-9E65-0F61682EA8CA", "3FED63D9-CDC5-4334-A5C5-6C10271320D5", 6, "Fusion", Some(&ITEM);
    /// The start of a sweep
    SWEPT_START = "B3E4AB56-412B-45EA-85E5-79BE88865B41", "60F291CB-499B-4AB1-B0E5-340368671724", 2, "Fusion", Some(&ITEM);
    /// A wall that a curve made on its way along a path
    SWEPT_WALL = "3A811FA5-5AF2-4A00-8758-104C9D09C5C4", "5C069ACB-169F-4555-9792-815B4671DDA0", 2, "Fusion", Some(&TRACKED);
    /// A round wire that winds around an axis
    COIL = "DB2E4EDC-ADC2-4220-8A0C-011B6FE41C4F", "2EDC2536-D95B-4469-8ACA-DC07124D9C43", 0, "Fusion", Some(&ITEM);
    /// The start of a coil
    COIL_START = "DA1231DE-2417-4F51-9C69-40D808C4E442", "60F291CB-499B-4AB1-B0E5-340368671724", 0, "Fusion", Some(&ITEM);
    /// The frame of a plane, in the version that the format library writes for sketches
    FRAME = "7B6C3C2D-4096-4E6D-B225-699E8C2D9355", "2CA5A1CD-C99B-4C9B-91AF-57989148E841", 14, "Fusion", Some(&ITEM);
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
    /// Copies of an item around an axis
    PATTERN = "11F1A5CE-2B57-4476-8480-6994621493C9", "4F7231DF-25A3-48AB-9327-8D79B19E4B4D", 0, "Fusion", Some(&ITEM);
    /// The inputs of a pattern
    PATTERN_INPUTS = "8DB90DAE-3FF5-4E01-BACC-00AAA3EBB3EF", "E8BDB9D4-2E39-405C-B05E-E2206AD3F125", 1, "Fusion", Some(&ITEM);
    /// How a pattern spreads its copies
    SPREAD = "7493A99D-EDFC-4932-8B75-4120A8FA7875", "3EF91258-FE47-45A5-957D-1295C3679496", 0, "Fusion", None;
    /// One copy of a pattern, or its seed
    COPY = "AD719C1A-11AF-4537-BB41-030A9091D36B", "CB818863-9C9D-432E-858A-4B4B3963F7E0", 0, "Fusion", None;
    /// The owner of a count
    COUNT_OWNER = "A085449A-5144-4B2B-B455-7F7035A40559", "B24D5130-8751-4272-8143-D230D8757873", 1, "Fusion", Some(&ITEM);
    /// The name of a curve of a sketch
    SKETCH_CURVE = "E2CEFD18-D755-4E09-8E7F-953A2F6D43F8", "D95DBAC0-238B-4429-A0AD-4AE5BEE79ADF", 0, "EntityTracking", None;
    /// Where a circle was when it was picked
    CIRCLE_TRACK = "B0B3FA59-C374-444F-B424-24AA5DE41645", "518AD6D6-763A-472C-9F19-9CFF03E8DC45", 0, "EntityTracking", None;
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

/// The records that a cut or addition names
#[derive(Clone, Copy, Debug)]
pub struct RaisedParts {
    /// What happens to the material
    pub op: Joining,
    /// The owner of the way from the sketch to where it starts, or nothing for one that starts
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

/// The records that a turn around an axis names
#[derive(Clone, Copy, Debug)]
pub struct TurnedParts {
    /// What happens to the material
    pub op: Joining,
    /// The owner of the angle
    pub angle: u64,
    /// The group with the axis
    pub axis: u64,
    /// The record of its start
    pub start: u64,
    /// The group with the drawn region
    pub profile: u64,
    /// The group with the body
    pub body: u64,
}

/// What the scope of a revolution states when it makes a body of its own
pub const NEW_BODY: u32 = 4;

/// The scope of a revolution that changes a body
pub fn turned(
    shared: &Shared,
    of: TurnedParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(9).u8(1).u32(0);
    // over an angle on one side, around a line in the plane of the sketch, to something solid
    out.u32(of.op.feature_word())
        .u32(2)
        .raw(&[0, 1, 1, 0, 0])
        .null();
    out.reference(of.angle)
        .reference(of.axis)
        .u8(0)
        .reference(of.start)
        .u8(0);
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

/// The records that a sweep names
#[derive(Clone, Copy, Debug)]
pub struct SweptParts {
    /// What happens to the material
    pub op: Joining,
    /// The owners of its sizes
    pub sizes: SweptSizes,
    /// The group with the path
    pub path: u64,
    /// The record of its start
    pub start: u64,
    /// The group with the drawn region
    pub profile: u64,
    /// The group with the body
    pub body: u64,
}

/// The owners of the sizes of a sweep
#[derive(Clone, Copy, Debug)]
pub struct SweptSizes {
    /// The share of the path that it goes along
    pub along: u64,
    /// The share of the path that it goes the other way
    pub against: u64,
    /// The same for a rail, which it has not
    pub along_rail: u64,
    /// The same for the other way
    pub against_rail: u64,
    /// The angle by which it turns on the way
    pub twist: u64,
    /// The angle by which it gets wider on the way
    pub taper: u64,
}

/// How a sweep chains the edges of its path
const CHAINED: u32 = 3;
/// How a sweep holds its region: square to the path
const SQUARE: u32 = 2;

/// The scope of a sweep that changes a body
pub fn swept(
    shared: &Shared,
    of: SweptParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(9).u8(1).u32(0);
    out.u32(of.op.feature_word())
        .u8(1)
        .u32(CHAINED)
        .zeros(2)
        .raw(&[1, 1, 1])
        .f64(1.0)
        .zeros(16);
    let SweptSizes {
        along,
        against,
        along_rail,
        against_rail,
        twist,
        taper,
    } = of.sizes;
    for size in [against, against_rail, along, along_rail] {
        out.reference(size);
    }
    // no faces and no rail guide it
    out.null().reference(of.path).null();
    out.reference(of.start)
        .reference(taper)
        .reference(twist)
        .u32(SQUARE);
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

/// The start of a sweep
pub fn swept_start(shared: &Shared, identity: u64, beside: Beside) -> Draft {
    let mut draft = Draft::start();
    draft
        .values
        .raw(&[0, 0, 1, 0])
        .reference(shared.scope)
        .u32(1)
        .reference(identity);
    shared.end(&mut draft, beside);
    draft
}

/// Says that a wall came from a curve on its way along a path, by a wall of each
pub fn swept_wall(path: u64, curve: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.u8(0).reference(path).reference(curve).u8(0);
    draft.inner().zeros(9);
    draft
}

/// The records that a coil names
#[derive(Clone, Copy, Debug)]
pub struct CoilParts {
    /// What happens to the material
    pub op: Joining,
    /// The owner of how wide it is between the middles of its wire
    pub across: u64,
    /// The owner of how thick its wire is
    pub wire: u64,
    /// The owner of the angle by which it gets wider
    pub taper: u64,
    /// The owner of the number of its turns
    pub turns: u64,
    /// The owner of how far the middle of its wire goes up
    pub height: u64,
    /// The record of its start
    pub start: u64,
    /// The frame of the plane where it starts
    pub frame: u64,
    /// The group with the body
    pub body: u64,
}

/// How a coil that turns to the right states its hand
const RIGHT_HAND: u8 = 0;
/// How a coil goes up: by a number of turns and a height
const BY_HEIGHT: u32 = 1;
/// Where the wire of a coil is: with its middle on the width of the coil
const CENTERED: u32 = 2;
/// The form of the wire: a round one
const ROUND_WIRE: u32 = 1;

/// The scope of a coil that changes a body. The rows place it in the frame of its plane
pub fn coil(
    shared: &Shared,
    of: CoilParts,
    rows: [[f64; 4]; 3],
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u8(RIGHT_HAND)
        .u32(of.op.feature_word())
        .u32(BY_HEIGHT)
        .reference(of.across)
        .reference(of.height)
        .u8(1)
        // the pitch follows from the height
        .null()
        .reference(of.start)
        .reference(of.frame)
        .u8(0);
    matrix(out, rows);
    out.reference(of.turns)
        .u32(CENTERED)
        .reference(of.wire)
        .u32(ROUND_WIRE)
        .reference(of.taper)
        .zeros(12)
        .u32(1)
        .reference(of.body);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The frame of a plane that lies on the ground or some cm above it
pub fn frame(shared: &Shared, level: f64, plane: u64, wrapper: u64, beside: Beside) -> Draft {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    out.zeros(44).u8(1).zeros(9);
    if level == 0.0 {
        out.u8(1);
    } else {
        out.u8(0);
        matrix(
            out,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, level],
            ],
        );
    }
    out.zeros(35).u32(2).zeros(5);
    input_end(&mut draft, shared, plane, wrapper, beside);
    draft
}

/// The rows of a matrix with the last one, which is the same for all motions
fn matrix(out: &mut Writer, rows: [[f64; 4]; 3]) {
    for value in rows.into_iter().flatten().chain([0.0, 0.0, 0.0, 1.0]) {
        out.f64(value);
    }
}

/// The records that a pattern around an axis names
#[derive(Clone, Copy, Debug)]
pub struct PatternParts {
    /// How it spreads its copies
    pub spread: u64,
    /// The record with its inputs
    pub inputs: u64,
}

/// The scope of a pattern around an axis
pub fn pattern(
    shared: &Shared,
    of: PatternParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.reference(of.spread).reference(of.inputs).zeros(16);
    scope_end(&mut draft, shared, refs, tail, beside)?;
    Ok(draft)
}

/// The inputs of a pattern: the item that it repeats, between two numbers that stay with the body
pub fn pattern_inputs(shared: &Shared, seed: u64, bodies: [u64; 2], beside: Beside) -> Draft {
    let mut draft = Draft::start();
    let [first, second] = bodies;
    for id in [second, seed, first] {
        draft.values.u32(1).reference(id);
    }
    draft.values.reference(shared.scope);
    shared.end(&mut draft, beside);
    draft
}

/// A copy of a pattern with the lasting number that the names of its faces have
#[derive(Clone, Copy, Debug)]
pub struct Copied {
    /// Its record
    pub record: u64,
    /// The lasting number
    pub identity: u64,
}

/// What spreads the copies of a pattern
#[derive(Clone, Debug)]
pub struct SpreadParts {
    /// The owner of the angle from the seed to the last copy
    pub angle: u64,
    /// The axis
    pub axis: u64,
    /// The entry in the browser of the body that the copies change
    pub node: u64,
    /// The record of the seed itself
    pub seed: u64,
    /// All others
    pub copies: Vec<Copied>,
    /// The owner of the number of copies
    pub count: u64,
    /// The group with the seed
    pub group: u64,
}

/// The number of a copy that starts the list, as the seed has 1
const FIRST_COPY: u64 = 2;

/// How a pattern spreads copies of an item that the program works out one by one, to one side of
/// the seed
pub fn spread(scope: u64, of: &SpreadParts) -> Result<Draft> {
    const ONE_BY_ONE: u32 = 2;
    const ITEMS: u32 = 1;
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u8(0)
        .reference(of.angle)
        .reference(of.axis)
        .u32(1)
        .reference(of.node)
        .zeros(8)
        .u32(ONE_BY_ONE)
        .u32(ITEMS)
        .u32(u32::MAX)
        .u8(1);
    out.count(of.copies.len())?;
    for (key, copy) in (FIRST_COPY..).zip(&of.copies) {
        out.u64(key).u64(copy.identity);
    }
    out.count(of.copies.len() + 1)?.reference(of.seed);
    for copy in &of.copies {
        out.reference(copy.record);
    }
    // no copy is left out
    out.reference(of.count)
        .reference(scope)
        .reference(of.group)
        .u32(0);
    Ok(draft)
}

/// What the record that spreads the copies of a pattern names
#[derive(Clone, Copy, Debug)]
pub struct SpreadNames {
    /// The owner of the angle from the seed to the last copy
    pub angle: u64,
    /// The owner of the number of copies
    pub count: u64,
    /// The entry in the browser of the body that the copies change
    pub node: u64,
}

/// Reads what spreads the copies of a pattern
pub fn spread_names(spread: &Record) -> Result<SpreadNames> {
    let link = |r: &mut Reader<'_>| r.reference()?.ok_or_eyre("a pattern names nothing");
    let mut r = Reader::new(&spread.body);
    r.take(10 + 1)?;
    let angle = link(&mut r)?;
    link(&mut r)?;
    r.take(4)?;
    let node = link(&mut r)?;
    r.take(8 + 3 * 4 + 1)?;
    let copies = r.count(16)?;
    r.take(16 * copies)?;
    let all = r.count(11)?;
    ensure!(
        all == copies + 1,
        "a pattern has {all} copies in one list and {copies} in the other"
    );
    r.take(11 * all)?;
    let count = link(&mut r)?;
    Ok(SpreadNames { angle, count, node })
}

/// One copy of a pattern by its number, which is 1 for the seed
pub fn copy(number: u32, spread: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.u32(number).reference(spread);
    draft
}

/// The scope of an extrusion that changes a body along the normal of its sketch
pub fn upright(
    shared: &Shared,
    of: RaisedParts,
    refs: &[u64],
    tail: &Tail,
    beside: Beside,
) -> Result<Draft> {
    let mut draft = Draft::default();
    let out = &mut draft.values;
    // in the direction of the normal, over a distance on one side
    out.zeros(9)
        .u32(1)
        .u32(0)
        .u32(of.op.feature_word())
        .u32(1)
        .u32(2)
        .u8(0)
        .raw(&[1, u8::from(of.offset.is_some()), 0, 0, 0]);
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
    matrix(out, rows);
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

    /// The word that states it for the region of a sketch
    pub fn feature_word(self) -> u32 {
        self.word() + 1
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
    /// The bodies that a hole goes through, the tools of a combination, or the path of a sweep
    Through,
    /// The bodies that a cut changes, or the edges that a fillet or chamfer changes
    Treated,
    /// The regions of a sketch
    Drawn,
    /// The line that a region turns around
    Axis,
}

impl Role {
    fn word(self) -> u32 {
        match self {
            Self::Drilled => 4,
            Self::Through => 5,
            Self::Treated => 8,
            Self::Drawn => 65,
            Self::Axis => 33,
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

/// An item as the input of a pattern, by its lasting number and the entry of the body that it changes
pub fn seed(shared: &Shared, names: u64, node: u64, beside: Beside) -> Result<Draft> {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.reference(names)
        .u32(1)
        .utf16(&shared.asset)?
        .utf16(&shared.context)?
        .u32(2)
        .u32(0);
    out.u32(0).u32(1).reference(node).u32(4).zeros(10);
    shared.end(&mut draft, beside);
    Ok(draft)
}

/// Names a curve of a sketch
pub fn sketch_curve(container: u64, curve: u64) -> Draft {
    let mut draft = Draft::start();
    draft.values.u64(0).u64(container).u64(curve);
    draft
}

/// Where a whole circle was when it was picked, in a sketch that lies parallel to the ground
pub fn circle_track(at: [f64; 3], radius: f64, pointer: u64) -> Draft {
    let [_, _, level] = at;
    let mut draft = Draft::start();
    let out = &mut draft.values;
    for value in at.into_iter().chain([0.0, 0.0, 1.0]).chain([1.0, 0.0, 0.0]) {
        out.f64(value);
    }
    out.f64(radius).f64(0.0).f64(TAU).zeros(4);
    raised(out, level).reference(pointer);
    draft
}

/// The place of a sketch that lies on the ground or on a level above it, as a matrix
fn raised(out: &mut Writer, level: f64) -> &mut Writer {
    for place in 0..16 {
        out.f64(match place {
            11 => level,
            _ if place % 5 == 0 => 1.0,
            _ => 0.0,
        });
    }
    out
}

/// The names around a line that was picked
#[derive(Clone, Copy, Debug)]
pub struct LineNames {
    /// Points at the name of the curve
    pub curve: u64,
    /// Points at the names of its start and its end
    pub ends: [u64; 2],
}

/// Where a line was when it was picked, in a sketch that lies parallel to the ground
pub fn line_track(from: [f64; 3], along: [f64; 3], names: LineNames) -> Draft {
    let [_, _, level] = from;
    let mut draft = Draft::start();
    let out = &mut draft.values;
    for value in from.into_iter().chain(along) {
        out.f64(value);
    }
    let [start, end] = names.ends;
    out.reference(end).u8(0).reference(start);
    if level == 0.0 {
        out.u8(1);
    } else {
        raised(out.u8(0), level);
    }
    out.reference(names.curve);
    draft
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

/// Where a plane was when it was picked, by its origin and the directions of its axes
pub fn placed_plane(at: [f64; 9], pointer: u64) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u8(0);
    for value in at {
        out.f64(value);
    }
    out.u8(1).reference(pointer);
    draft
}

/// Reads what [`placed_plane`] writes, without the pointer
pub fn plane_place(track: &Record) -> Result<[f64; 9]> {
    let mut r = Reader::at(&track.body, 11);
    let mut at = [0.0; 9];
    for value in &mut at {
        *value = r.f64()?;
    }
    Ok(at)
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
    input_end(draft, shared, input, wrapper, beside);
}

/// The end of a record that takes its place from one input
fn input_end(draft: &mut Draft, shared: &Shared, input: u64, wrapper: u64, beside: Beside) {
    let out = &mut draft.values;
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
    let line = Line {
        at: [0.0; 3],
        along: UP,
    };
    carrier(shared, line, Carried::Plane, [input, wrapper], beside)
}

/// The axis of a pattern, by a circle of a sketch around it
pub fn pattern_axis(
    shared: &Shared,
    at: [f64; 3],
    input: u64,
    wrapper: u64,
    beside: Beside,
) -> Draft {
    let line = Line { at, along: UP };
    carrier(shared, line, Carried::Circle, [input, wrapper], beside)
}

/// The direction of a frame, by an axis of its component. The axes count from 1
pub fn axis_direction(
    shared: &Shared,
    axis: u32,
    line: Line,
    [input, wrapper]: [u64; 2],
    beside: Beside,
) -> Draft {
    carrier(shared, line, Carried::Axis(axis), [input, wrapper], beside)
}

/// Straight up over 1 cm
const UP: [f64; 3] = [0.0, 0.0, 1.0];

/// A piece of a straight line in cm
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Where it starts
    pub at: [f64; 3],
    /// How far its end is from there
    pub along: [f64; 3],
}

impl Line {
    fn write(self, out: &mut Writer) {
        for value in self.at.into_iter().chain(self.along) {
            out.f64(value);
        }
    }

    fn read(r: &mut Reader) -> Result<Self> {
        let mut all = [0.0; 6];
        for value in &mut all {
            *value = r.f64()?;
        }
        let [a, b, c, x, y, z] = all;
        Ok(Self {
            at: [a, b, c],
            along: [x, y, z],
        })
    }
}

/// What gives a direction
#[derive(Clone, Copy, Debug)]
enum Carried {
    /// A circle of a sketch
    Circle,
    /// The plane of a sketch
    Plane,
    /// An axis of a component, which count from 1
    Axis(u32),
}

/// What an axis of a component is called where a carrier says what gives its direction
const BY_AXIS: u32 = 7;

impl Carried {
    fn word(self) -> u32 {
        match self {
            Self::Axis(_) => BY_AXIS,
            Self::Circle => 11,
            Self::Plane => 13,
        }
    }

    /// Which corner of the box around the line it starts at
    fn corner(self) -> u32 {
        match self {
            Self::Axis(axis) => axis,
            Self::Circle | Self::Plane => 8,
        }
    }
}

fn carrier(
    shared: &Shared,
    line: Line,
    carried: Carried,
    [input, wrapper]: [u64; 2],
    beside: Beside,
) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    out.u32(carried.corner());
    line.write(out);
    out.zeros(16).u32(carried.word()).u8(0);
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
    owner_end(&mut draft, shared, ordinal, parameter, companion);
    draft
}

/// The owner of a count
pub fn count_owner(
    shared: &Shared,
    local: u32,
    ordinal: u32,
    count: u32,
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
        .u8(1)
        .u32(count);
    owner_end(&mut draft, shared, ordinal, parameter, companion);
    draft
}

fn owner_end(draft: &mut Draft, shared: &Shared, ordinal: u32, parameter: u64, companion: u64) {
    let out = &mut draft.values;
    out.reference(parameter)
        .u32(ordinal)
        .zeros(4)
        .reference(shared.scope)
        .raw(&[1, 0, 0]);
    out.reference(companion).u8(0).reference(shared.scope);
    draft.inner().zeros(8).reference(shared.owned);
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

/// An upright edge by the four parts of the extrusion that made it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeRecipe {
    made_by: u64,
    sides: [String; 2],
    ends: [String; 2],
}

impl EdgeRecipe {
    /// An edge between two flat sides that runs from one end of an extrusion to the other, where
    /// exactly these three faces meet at each end
    ///
    /// The extrusion is given by its lasting number, and the sides counterclockwise from outside and
    /// seen against the direction of the edge
    pub fn new(made_by: u64, sides: [String; 2], ends: [String; 2]) -> Result<Self> {
        let parts: BTreeSet<_> = sides.iter().chain(&ends).collect();
        ensure!(
            parts.len() == 4,
            Unsupported(format!(
                "an edge between {sides:?} from {ends:?} has not four faces around it"
            ))
        );
        Ok(Self {
            made_by,
            sides,
            ends,
        })
    }

    /// The lasting number of the extrusion
    pub fn made_by(&self) -> u64 {
        self.made_by
    }

    /// The sides beside the edge
    pub fn sides(&self) -> &[String; 2] {
        &self.sides
    }
}

/// How the parts of an edge between two sides lie around it. The numbers are places in the list of
/// parts, and what the others stand for is not known
///
/// Fusion 2707.1.38 finds the edge by this row at outward corners of bases with three, four and six
/// sides. No file shows the row of an inward corner or of a corner where more faces meet, so
/// [`EdgeRecipe`] and its callers refuse those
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

/// An edge as an input, with the record that tells where it was or which number stays with it
pub fn edge(
    shared: &Shared,
    role: Role,
    recipe: u64,
    track: u64,
    node: u64,
    beside: Beside,
) -> Result<Draft> {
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
        .u32(role.word())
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

/// Where an edge or an axis was when it was picked. A pointer names an axis
pub fn edge_track(line: Line, pointer: Option<u64>) -> Draft {
    let mut draft = Draft::start();
    let out = &mut draft.values;
    line.write(out);
    out.zeros(3).u8(1);
    match pointer {
        Some(id) => out.reference(id),
        None => out.null(),
    };
    draft
}

/// What an input of a frame states: the geometry, and the record that names what was picked
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Input<T> {
    /// The geometry
    pub geometry: T,
    /// The input that names what was picked
    pub place: u64,
}

fn read_end(r: &mut Reader) -> Result<u64> {
    for _ in 0..3 {
        ensure!(r.f64()? == -1.0, "an input has another tangent");
    }
    ensure!(r.u32()? == 1, "an input was picked by several places");
    r.reference()?.ok_or_eyre("an input was picked nowhere")
}

/// Reads the place in cm of a point that [`hole_point`] writes
pub fn read_point(body: &[u8]) -> Result<Input<[f64; 3]>> {
    let mut r = Reader::at(body, 10 + 4 + 17);
    let geometry = [r.f64()?, r.f64()?, r.f64()?];
    ensure!(r.u32()? == 10, "a point was picked in another way");
    let place = read_end(&mut r)?;
    Ok(Input { geometry, place })
}

/// A direction as its record states it
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisDirection {
    /// The number of the axis
    pub axis: u32,
    /// The piece of the axis that was picked
    pub input: Input<Line>,
}

/// Reads what [`axis_direction`] writes
pub fn read_axis_direction(body: &[u8]) -> Result<AxisDirection> {
    let mut r = Reader::at(body, 10);
    let axis = r.u32()?;
    let geometry = Line::read(&mut r)?;
    r.take(16)?;
    ensure!(
        r.u32()? == BY_AXIS && r.u8()? == 0,
        "a direction does not come from an axis"
    );
    let place = read_end(&mut r)?;
    let input = Input { geometry, place };
    Ok(AxisDirection { axis, input })
}

/// Reads the record that a [`place`] names through a [`whole`]
pub fn read_place(segment: &Segment, id: u64) -> Result<u64> {
    let record = segment.get(id)?;
    ensure!(
        segment.type_of(record).guid == PLACE.guid(),
        "record {id} is no place"
    );
    let names = Reader::at(&record.body, 10).reference()?;
    let names = segment.get(names.ok_or_eyre("a place names nothing")?)?;
    ensure!(
        segment.type_of(names).guid == WHOLE.guid(),
        "a place does not name a whole record"
    );
    Reader::at(&names.body, 10).u64()
}
