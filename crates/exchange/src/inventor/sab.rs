//! The binary token stream that ShapeManager stores a solid in, with four-byte numbers

use super::bytes::Writer;

/// First bytes of a stream with four-byte numbers
pub const MAGIC: &[u8] = b"ASM BinaryFile4";

/// One value of a record
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// A whole number
    Long(i32),
    /// A plain float
    Double(f64),
    /// A short text
    Text(String),
    /// A text that names a class
    Name(String),
    /// A text that comes before the name of a class
    Base(String),
    /// A flag
    Bool(bool),
    /// Number of a record, and -1 for none
    Ref(i32),
    /// A place in centimetres
    Position([f64; 3]),
    /// A direction, or a length with a direction
    Vector([f64; 3]),
    /// End of a record
    End,
}

/// Writes tokens one after the other
pub fn write(tokens: &[Token]) -> Vec<u8> {
    let mut w = Writer::default();
    for token in tokens {
        let mut short = |tag: u8, text: &str| {
            w.u8(tag)
                .u8(u8::try_from(text.len()).expect("short texts are below 256 bytes"))
                .put(text.as_bytes());
        };
        match token {
            Token::Text(text) => short(0x07, text),
            Token::Name(text) => short(0x0d, text),
            Token::Base(text) => short(0x0e, text),
            Token::Long(value) => drop(w.u8(0x04).i32(*value)),
            Token::Double(value) => drop(w.u8(0x06).f64(*value)),
            Token::Bool(value) => drop(w.u8(if *value { 0x0a } else { 0x0b })),
            Token::Ref(value) => drop(w.u8(0x0c).i32(*value)),
            Token::End => drop(w.u8(0x11)),
            Token::Position(p) => drop(w.u8(0x13).f64(p[0]).f64(p[1]).f64(p[2])),
            Token::Vector(v) => drop(w.u8(0x14).f64(v[0]).f64(v[1]).f64(v[2])),
        }
    }
    w.into_bytes()
}

/// A name of several words, of which all but the last are stored as bases
fn words(words: &[&str]) -> Vec<Token> {
    let (last, first) = words.split_last().expect("a name has a word");
    let first = first.iter().map(|word| Token::Base((*word).into()));
    first.chain([Token::Name((*last).into())]).collect()
}

/// Puts the head before all records, and the end after them
pub fn file(records: &[Token], flags: u32) -> Vec<u8> {
    let mut head = Writer::default();
    // record count, which may stay unwritten, then the number of the first record that belongs to a body
    head.put(MAGIC).u32(22600).u32(0).u32(2).u32(flags);
    let version = "226.0.3.65535";
    let mut tokens = vec![
        Token::Text("FerusCAD".into()),
        Token::Text(format!("ASM {version} NT")),
        Token::Text("Thu Jan 01 00:00:00 1970".into()),
        Token::Double(super::records::CM),
        Token::Double(1e-6),
        Token::Double(1e-10),
        Token::Name("asmheader".into()),
        Token::Ref(-1),
        Token::Long(-1),
        Token::Text(version.into()),
        Token::End,
    ];
    tokens.extend_from_slice(records);
    tokens.extend(words(&["End", "of", "ASM", "data"]));
    head.put(&write(&tokens));
    head.into_bytes()
}
