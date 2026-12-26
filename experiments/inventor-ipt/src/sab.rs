//! The binary token stream that ShapeManager stores a solid in, with four-byte numbers

use color_eyre::eyre::{Result, bail, ensure};

use crate::bytes::{Reader, Writer};

/// Length of the magic, the version, the two counts and the flags
pub const FIXED_HEAD: usize = 31;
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
    /// A choice
    Enum(i32),
    /// Start of a nested construction
    Open,
    /// End of a nested construction
    Close,
    /// End of a record
    End,
}

/// Reads all tokens up to the end
pub fn read(bytes: &[u8]) -> Result<Vec<Token>> {
    let mut r = Reader::new(bytes);
    let mut tokens = Vec::new();
    while r.position() < bytes.len() {
        tokens.push(read_token(&mut r)?);
    }
    ensure!(
        write(&tokens) == bytes,
        "the tokens do not write back the same bytes"
    );
    Ok(tokens)
}

fn read_token(r: &mut Reader<'_>) -> Result<Token> {
    let at = r.position();
    let tag = r.u8()?;
    let mut short = || -> Result<String> {
        let len = r.u8()?;
        Ok(String::from_utf8(r.take(len.into())?.to_vec())?)
    };
    Ok(match tag {
        0x04 => Token::Long(r.u32()?.cast_signed()),
        0x06 => Token::Double(f64::from_le_bytes(r.array()?)),
        0x07 => Token::Text(short()?),
        0x0a => Token::Bool(true),
        0x0b => Token::Bool(false),
        0x0c => Token::Ref(r.u32()?.cast_signed()),
        0x0d => Token::Name(short()?),
        0x0e => Token::Base(short()?),
        0x0f => Token::Open,
        0x10 => Token::Close,
        0x11 => Token::End,
        0x13 => Token::Position(triple(r)?),
        0x14 => Token::Vector(triple(r)?),
        0x15 => Token::Enum(r.u32()?.cast_signed()),
        other => bail!("tag {other:#04x} at {at} is not part of this trial"),
    })
}

fn triple(r: &mut Reader<'_>) -> Result<[f64; 3]> {
    Ok([
        f64::from_le_bytes(r.array()?),
        f64::from_le_bytes(r.array()?),
        f64::from_le_bytes(r.array()?),
    ])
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
            Token::Open => drop(w.u8(0x0f)),
            Token::Close => drop(w.u8(0x10)),
            Token::End => drop(w.u8(0x11)),
            Token::Position(p) => drop(w.u8(0x13).f64(p[0]).f64(p[1]).f64(p[2])),
            Token::Vector(v) => drop(w.u8(0x14).f64(v[0]).f64(v[1]).f64(v[2])),
            Token::Enum(value) => drop(w.u8(0x15).i32(*value)),
        }
    }
    w.into_bytes()
}
