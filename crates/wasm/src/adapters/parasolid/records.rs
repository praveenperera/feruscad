//! What a file says, before it is text or bytes
//!
//! [`crate::adapters::parasolid::nodes`] makes these values once for both forms, so the two cannot describe different
//! solids. A new kind of value does not compile until both forms can write it

use crate::adapters::parasolid::geometry::Vector;

/// The binary representation of an unset real is reserved in both forms
pub(crate) const UNSET: f64 = -3.141_58e13;

/// The published record layout that a file says it follows
///
/// Attribute definitions gained a field name pointer in V13006
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Schema {
    /// Version 12006 with narrow names
    V12006,
    /// Version 13006 with narrow and wide names
    #[default]
    V13006,
}

impl Schema {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::V12006 => "SCH_1200000_12006",
            Self::V13006 => "SCH_1300000_13006",
        }
    }

    /// The sentence that names the release which made the file
    pub(crate) fn modeller(self) -> &'static str {
        match self {
            Self::V12006 => ": TRANSMIT FILE created by modeller version 1200000",
            Self::V13006 => ": TRANSMIT FILE created by modeller version 1300000",
        }
    }
}

/// The kinds of records, by their number in the format
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u16)]
pub(crate) enum Kind {
    Assembly = 10,
    Instance = 11,
    Body = 12,
    Shell = 13,
    Face = 14,
    Loop = 15,
    Edge = 16,
    Fin = 17,
    Vertex = 18,
    Region = 19,
    Point = 29,
    Line = 30,
    Circle = 31,
    Ellipse = 32,
    Controls = 45,
    Plane = 50,
    Cylinder = 51,
    Cone = 52,
    Sphere = 53,
    Torus = 54,
    List = 70,
    Parts = 74,
    AttributeId = 79,
    AttributeDefinition = 80,
    Attribute = 81,
    Reals = 83,
    Characters = 84,
    WideCharacters = 98,
    Transform = 100,
    BSurface = 124,
    NurbsSurface = 126,
    Multiplicities = 127,
    Knots = 128,
    BCurve = 134,
    NurbsCurve = 136,
}

/// The number of a record, by which others point at it
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Index(u32);

impl Index {
    /// Points at nothing
    pub(crate) const NONE: Self = Self(0);
    /// The highest that the two halves of a number in the binary form can hold
    pub(crate) const HIGHEST: u32 = 32_767 * 32_768 - 1;

    /// None above the highest
    pub(crate) fn new(n: usize) -> Option<Self> {
        let n = u32::try_from(n).ok()?;
        (n <= Self::HIGHEST).then_some(Self(n))
    }

    pub(crate) fn number(self) -> u32 {
        self.0
    }
}

/// A value of a record, by the type that the format gives it
///
/// The text form writes the first four alike, and the binary form gives each its own width
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    Kind(Kind),
    /// How many values the open end of a record has
    Length(u32),
    Pointer(Index),
    Int(u32),
    Byte(u8),
    Short(u16),
    Logical(bool),
    Character(u8),
    Mark(Mark),
    Real(f64),
    /// A real number that is not set
    Unset,
}

/// The single letters of the format
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Forward,
    Reversed,
    Solid,
    Void,
}

impl Mark {
    pub(crate) fn sense(is_forward: bool) -> Self {
        if is_forward {
            Self::Forward
        } else {
            Self::Reversed
        }
    }

    pub(crate) fn letter(self) -> u8 {
        match self {
            Self::Forward => b'+',
            Self::Reversed => b'-',
            Self::Solid => b'S',
            Self::Void => b'V',
        }
    }
}

/// The values of all records, one after the other
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Records(pub(crate) Vec<Value>);

impl Records {
    fn push(&mut self, value: Value) -> &mut Self {
        self.0.push(value);
        self
    }

    pub(crate) fn start(&mut self, kind: Kind, own: Index) -> &mut Self {
        self.push(Value::Kind(kind)).pointer(own)
    }

    /// A record whose last field repeats
    pub(crate) fn start_open(&mut self, kind: Kind, length: u32, own: Index) -> &mut Self {
        self.push(Value::Kind(kind)).push(Value::Length(length));
        self.pointer(own)
    }

    pub(crate) fn pointer(&mut self, to: Index) -> &mut Self {
        self.push(Value::Pointer(to))
    }

    /// Pointers at nothing
    pub(crate) fn none(&mut self, count: usize) -> &mut Self {
        for _ in 0..count {
            self.pointer(Index::NONE);
        }
        self
    }

    pub(crate) fn int(&mut self, n: u32) -> &mut Self {
        self.push(Value::Int(n))
    }

    pub(crate) fn short(&mut self, n: u16) -> &mut Self {
        self.push(Value::Short(n))
    }

    pub(crate) fn logical(&mut self, value: bool) -> &mut Self {
        self.push(Value::Logical(value))
    }

    pub(crate) fn byte(&mut self, n: u8) -> &mut Self {
        self.push(Value::Byte(n))
    }

    pub(crate) fn characters(&mut self, text: &str) {
        self.0.extend(text.bytes().map(Value::Character));
    }

    pub(crate) fn mark(&mut self, mark: Mark) -> &mut Self {
        self.push(Value::Mark(mark))
    }

    pub(crate) fn unset(&mut self) -> &mut Self {
        self.push(Value::Unset)
    }

    pub(crate) fn real(&mut self, x: f64) -> &mut Self {
        // no reader needs a zero with a sign
        self.push(Value::Real(if x == 0.0 { 0.0 } else { x }))
    }

    pub(crate) fn vector(&mut self, v: Vector) -> &mut Self {
        for c in v {
            self.real(c);
        }
        self
    }
}

/// The readable header shared by both encodings
pub(crate) fn header(schema: Schema, format: &str) -> String {
    let filled = |s: &str| format!("{s:*<80}\n");
    [
        filled("**ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"),
        filled("**PARASOLID !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~0123456789"),
        format!("**PART1;APPL=FerusCAD;FORMAT={format};GUISE=transmit;\n"),
        format!("**PART2;SCH={};USFLD_SIZE=0;\n", schema.name()),
        "**PART3;STATUS=unverified by a licensed Parasolid kernel;\n".into(),
        filled("**END_OF_HEADER"),
    ]
    .concat()
}
