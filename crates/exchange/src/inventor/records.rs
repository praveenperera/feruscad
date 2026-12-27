//! Records of a design segment, and the heads and parameters that parts and assemblies store in the same way

use super::{
    bytes::{Id, Writer},
    class,
};

/// Millimetres in the centimetre that Inventor stores
pub const CM: f64 = 10.0;
/// Marks a list of records with two counts
pub const LIST: u16 = 2;
/// Marks a list of pairs
pub const MAP: u16 = 6;

/// Number of a record, counted from one
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ref(u32);

impl Ref {
    /// Points at nothing
    pub const NULL: Self = Self(0);

    /// The number without any bit
    pub const fn number(self) -> u32 {
        self.0
    }

    /// The reference as stored, with the bit that Inventor sets on the ones inside a segment
    pub const fn stored(self) -> u32 {
        if self.0 == 0 { 0 } else { self.0 | 1 << 31 }
    }
}

/// A record of another segment that a segment points at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Foreign {
    /// Place of the segment in the document
    pub segment: usize,
    /// The record's own number there
    pub record: u32,
    /// Class of that record
    pub class: Id,
    /// Class of the record that points at it
    pub holder: Id,
}

/// All records of a segment once they are written
#[derive(Clone, Debug, Default)]
pub struct Drawn {
    /// Each record with its class
    pub records: Vec<(Id, Vec<u8>)>,
    /// The records of other segments that they point at
    pub foreign: Vec<Foreign>,
}

/// Records of one segment that is being written
#[derive(Default)]
pub struct Arena {
    records: Vec<(Id, Option<Vec<u8>>)>,
    foreign: Vec<Foreign>,
}

impl Arena {
    /// Takes the next number, for records that point at each other
    pub fn reserve(&mut self, class: Id) -> Ref {
        self.records.push((class, None));
        Ref(self.records.len() as u32)
    }

    /// Fills a reserved record
    pub fn set(&mut self, at: Ref, payload: Writer) {
        let slot = &mut self.records[at.0 as usize - 1].1;
        assert!(slot.is_none(), "{at:?} is written twice");
        *slot = Some(payload.into_bytes());
    }

    /// Lists a record of another segment, and returns the number that stands for it in a payload
    pub fn outside(&mut self, foreign: Foreign) -> u32 {
        self.foreign.push(foreign);
        self.foreign.len() as u32
    }

    /// All records with their classes
    pub fn finish(self) -> Drawn {
        let written = |(index, (class, payload)): (usize, (Id, Option<Vec<u8>>))| {
            (
                class,
                payload.unwrap_or_else(|| {
                    panic!("record {} of class {class:?} was never written", index + 1)
                }),
            )
        };
        Drawn {
            records: self.records.into_iter().enumerate().map(written).collect(),
            foreign: self.foreign,
        }
    }
}

fn units(arena: &mut Arena) {
    let mut unit = |class, magnitude: f64| {
        let (unit, base) = (arena.reserve(class::UNIT), arena.reserve(class));
        let mut w = record_head(base);
        w.f64(magnitude).f64(1.0);
        arena.set(base, w);
        let mut w = record_head(unit);
        // one unit above the line, none below it, shown, and not derived from another
        w.u16(3)
            .u16(0x3000)
            .u32(1)
            .u16(0)
            .u16(0)
            .u32(base.0)
            .u16(3)
            .u16(0x3000)
            .u32(0)
            .u8(1)
            .u32(0);
        arena.set(unit, w);
        unit
    };
    unit(class::LENGTH, 1.0);
    unit(class::METRE, 0.001);
}

/// Head of the smallest records: a zero and the low half of the record's number
pub fn record_head(at: Ref) -> Writer {
    let mut w = Writer::default();
    w.u32(0).u16(at.0 as u16);
    w
}

/// A counted list of references
pub fn refs(w: &mut Writer, marker: u16, items: &[Ref]) {
    w.u16(marker).u16(0x3000).len(items.len());
    match (marker, items.len()) {
        (_, 0) => {}
        (LIST, count) => {
            w.len(count).u32(0);
        }
        _ => {
            w.u32(0);
        }
    }
    for item in items {
        w.u32(item.stored());
    }
}

/// The records of a design segment while it is written
pub struct Records {
    /// All records
    pub arena: Arena,
    /// The record that holds all parameters by name, and that most heads point at
    pub table: Ref,
}

impl Records {
    /// Starts a segment whose table is already numbered
    pub fn new(mut arena: Arena, table: Ref) -> Self {
        units(&mut arena);
        Self { arena, table }
    }

    /// Head of most records. The number of the record also serves as the one that names refer to
    pub fn head(&self, at: Ref, next: Ref, flags: u32) -> Writer {
        let mut w = record_head(at);
        w.u32(next.stored())
            .u32(flags)
            .u32(self.table.stored())
            .u32(at.0);
        w
    }

    /// Fills the record that names another one in the browser
    pub fn label(
        &mut self,
        at: Ref,
        owner: Ref,
        participants: &[Ref],
        name: &str,
        class: Option<Id>,
    ) {
        let mut w = record_head(at);
        w.u32(0)
            .u32(0)
            .u32(owner.stored())
            .u32(0)
            .u32(0)
            .u32(owner.0);
        refs(&mut w, LIST, participants);
        w.text(name).put(&class.map_or([0; 16], |class| class.0));
        self.arena.set(at, w);
    }

    /// Writes the table of all parameters, and returns all records
    pub fn finish(mut self, owner: Ref) -> Drawn {
        let mut w = record_head(self.table);
        w.u32(0).u32(0x0001_0000).u32(owner.stored());
        refs(&mut w, LIST, &[]);
        w.u16(MAP).u16(0x3000).u32(0).u32(0).u32(0);
        self.arena.set(self.table, w);
        self.arena.finish()
    }
}
