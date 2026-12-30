//! Property sets of a document: its units, its part number, and the identifiers that data management reads

use super::{
    bytes::{Id, Writer},
    package::{Identity, Kind},
};

/// A value of a property
enum Value<'a> {
    Signed(i32),
    Text(&'a str),
    Class(Id),
}

const MODEL: Id = Id::hex("906958bb3eafd31195a900a0c9b6e37a");
const TRACKING: Id = Id::hex("0f3f85324434d1119e930060b03c1ca6");
const CONTROL: Id = Id::hex("30fb61d83631d1119e920060b03c1ca6");
const SUMMARY: Id = Id::hex("39de383d8805144cbb3718f4d5dd31c7");
const DOCUMENT_SUMMARY: Id = Id::hex("0080f58c66dae64a8ff07b58406fb049");
const USER_DEFINED: Id = Id::hex("b8ad299907643e41b3dccb9ad2f564b7");
const MILLIMETRE: i32 = 11269;
const DEGREE: i32 = 11279;
const SECOND: i32 = 11290;
const KILOGRAM: i32 = 11283;
/// Name of the property that holds the name of its set
const SET_NAME: &str = "Property Set Name";
/// The locale that the control part names, English of the United States
const LOCALE: u32 = 0x0409;

/// The streams of all sets, each with its name
pub fn sets(kind: Kind, identity: Identity, name: &str, subject: &str) -> Vec<(String, Vec<u8>)> {
    let document_type = match kind {
        Kind::Part => "Modeling",
        Kind::Assembly => "Assembly",
    };
    let set = |id, title, values: &[(u32, Value<'_>)]| (stream_name(id), write(id, title, values));
    vec![
        set(
            MODEL,
            "_Private Model Information",
            &[
                (8, Value::Signed(MILLIMETRE)),
                (9, Value::Signed(DEGREE)),
                (10, Value::Signed(SECOND)),
                (11, Value::Signed(KILOGRAM)),
                // the control part has these two as well, probably the places after the point of lengths and of angles
                (12, Value::Signed(3)),
                (13, Value::Signed(2)),
            ],
        ),
        set(
            TRACKING,
            "Design Tracking Properties",
            &[
                (5, Value::Text(name)),
                (31, Value::Class(kind.class())),
                (32, Value::Text(document_type)),
            ],
        ),
        set(
            CONTROL,
            "Design Tracking Control",
            &[
                (18, Value::Class(identity.revision)),
                (21, Value::Class(identity.document)),
            ],
        ),
        set(
            SUMMARY,
            "Inventor Summary Information",
            &[
                (3, Value::Text(subject)),
                (6, Value::Text(super::NATIVE_STATUS)),
            ],
        ),
        set(
            DOCUMENT_SUMMARY,
            "Inventor Document Summary Information",
            &[],
        ),
        set(USER_DEFINED, "Inventor User Defined Properties", &[]),
    ]
}

/// The name that OLE gives to the stream of a set: the identifier in letters of 5 bits, from the lowest bit up, with a
/// capital wherever a letter starts on a new byte
fn stream_name(set: Id) -> String {
    let bit = |at: usize| {
        set.0
            .get(at / 8)
            .map_or(0, |byte| usize::from(byte >> (at % 8) & 1))
    };
    let mut name = String::from('\u{5}');
    for place in 0..26 {
        let value = (0..5)
            .map(|offset| bit(place * 5 + offset) << offset)
            .sum::<usize>();
        let letter = b"abcdefghijklmnopqrstuvwxyz012345"[value] as char;
        name.push(if place * 5 % 8 == 0 {
            letter.to_ascii_uppercase()
        } else {
            letter
        });
    }
    name
}

fn write(id: Id, title: &str, values: &[(u32, Value<'_>)]) -> Vec<u8> {
    const HEAD: usize = 28 + 20;
    let code_page = (
        1,
        padded(2, |w| {
            w.u16(1200);
        }),
    );
    let locale = (
        0x8000_0000,
        padded(19, |w| {
            w.u32(LOCALE);
        }),
    );
    let title = (255, padded(31, |w| text(w, title)));
    // the only name that has to be explained, in a list that has no type
    let names = (
        0,
        padded(1, |w| {
            w.u32(255);
            text(w, SET_NAME);
        }),
    );
    let values = values.iter().map(|(at, value)| {
        let value = match value {
            Value::Signed(value) => padded(3, |w| {
                w.i32(*value);
            }),
            Value::Text(value) => padded(31, |w| text(w, value)),
            Value::Class(id) => padded(72, |w| {
                w.put(&id.0);
            }),
        };
        (*at, value)
    });
    let values: Vec<_> = [code_page, locale]
        .into_iter()
        .chain(values)
        .chain([title, names])
        .collect();

    let mut table = Writer::default();
    let mut body = Vec::new();
    let start = 8 + 8 * values.len();
    for (at, value) in &values {
        table.u32(*at).len(start + body.len());
        body.extend_from_slice(value);
    }
    let mut w = Writer::default();
    // the mark for little-endian, version, system and class, then the only section
    w.u16(0xfffe)
        .u16(0)
        .u32(0x0002_0006)
        .put(&[0; 16])
        .u32(1)
        .put(&id.0)
        .len(HEAD);
    w.len(start + body.len())
        .len(values.len())
        .put(&table.into_bytes())
        .put(&body);
    w.into_bytes()
}

fn text(w: &mut Writer, text: &str) {
    w.text(&format!("{text}\0"));
}

fn padded(kind: u32, value: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(kind);
    value(&mut w);
    let mut bytes = w.into_bytes();
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}
