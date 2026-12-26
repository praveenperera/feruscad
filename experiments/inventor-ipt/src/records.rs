//! Records of a design segment, and the heads and parameters that parts and assemblies store in the same way

use crate::{
    bytes::{Id, Writer},
    class,
};

/// Millimetres in the centimetre that Inventor stores
pub const CM: f64 = 10.0;
/// Marks a list of records with two counts
pub const LIST: u16 = 2;
/// Marks a list of records with one count
pub const ARRAY: u16 = 8;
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

/// Records of one segment that is being written
#[derive(Default)]
pub struct Arena {
    records: Vec<(Id, Option<Vec<u8>>)>,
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

    /// All records with their classes
    pub fn finish(self) -> Vec<(Id, Vec<u8>)> {
        let written = |(index, (class, payload)): (usize, (Id, Option<Vec<u8>>))| {
            (
                class,
                payload.unwrap_or_else(|| {
                    panic!("record {} of class {class:?} was never written", index + 1)
                }),
            )
        };
        self.records.into_iter().enumerate().map(written).collect()
    }
}

/// A value in the unit of the graph
#[derive(Clone, Copy)]
pub enum Amount {
    /// Millimetres
    Length(f64),
    /// Radians
    Angle(f64),
}

struct Units {
    /// Unit of a parameter and unit of the number typed for it
    length: [Ref; 2],
    angle: [Ref; 2],
}

impl Units {
    fn new(arena: &mut Arena) -> Self {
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
        Self {
            length: [unit(class::LENGTH, 1.0), unit(class::METRE, 0.001)],
            angle: [unit(class::ANGLE, 1.0), unit(class::DEGREE, 1.0)],
        }
    }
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
    units: Units,
    parameters: Vec<(String, Ref)>,
}

impl Records {
    /// Starts a segment whose table is already numbered
    pub fn new(mut arena: Arena, table: Ref) -> Self {
        let units = Units::new(&mut arena);
        Self {
            arena,
            table,
            units,
            parameters: Vec::new(),
        }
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

    /// Adds a record whose head has two stamps
    pub fn add(&mut self, class: Id, flags: u32, rest: impl FnOnce(&mut Writer)) -> Ref {
        let at = self.arena.reserve(class);
        let mut w = self.head(at, Ref::NULL, flags);
        w.i32(-1).i32(-1);
        rest(&mut w);
        self.arena.set(at, w);
        at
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

    /// Adds a parameter with a plain number as its formula
    pub fn parameter(&mut self, name: &str, amount: Amount) -> Ref {
        let ([unit, typed], value) = match amount {
            Amount::Length(mm) => (self.units.length, mm / CM),
            Amount::Angle(radians) => (self.units.angle, radians),
        };
        let formula = self.arena.reserve(class::NUMBER);
        let mut w = record_head(formula);
        w.u32(typed.0).f64(value).u16(0).u32(0);
        self.arena.set(formula, w);
        let at = self.add(class::PARAMETER, 0x0003_4200, |w| {
            w.text(name)
                .u32(0)
                .u32(unit.0)
                .u32(formula.0)
                .f64(value)
                .f64(value)
                .u16(0)
                .u16(0xffff);
        });
        self.parameters.push((name.into(), at));
        at
    }

    /// A parameter that the feature needs and the graph does not speak of
    pub fn implied(&mut self, amount: Amount) -> Ref {
        let name = format!("d{}", self.parameters.len());
        self.parameter(&name, amount)
    }

    /// Adds a yes or a no
    pub fn flag(&mut self, value: bool) -> Ref {
        self.add(class::FLAG, 0x0802_4200, |w| {
            w.u32(0).u32(0).u8(value.into());
        })
    }

    /// Adds a choice from a list of kinds
    pub fn choice(&mut self, class: Id, kind: u16, value: u16) -> Ref {
        self.add(class, 0x0002_0200, |w| {
            w.u16(kind).u16(value);
        })
    }

    /// The `at`th parameter
    pub fn given(&self, at: usize) -> Ref {
        self.parameters[at].1
    }

    /// Writes the table of all parameters, and returns all records
    pub fn finish(mut self, owner: Ref) -> Vec<(Id, Vec<u8>)> {
        let mut w = record_head(self.table);
        w.u32(0).u32(0x0001_0000).u32(owner.stored());
        refs(
            &mut w,
            LIST,
            &self
                .parameters
                .iter()
                .map(|(_, at)| *at)
                .collect::<Vec<_>>(),
        );
        w.u16(MAP)
            .u16(0x3000)
            .len(self.parameters.len())
            .u32(0)
            .u32(0);
        for (name, at) in &self.parameters {
            w.text(name).u32(at.stored());
        }
        self.arena.set(self.table, w);
        self.arena.finish()
    }
}
