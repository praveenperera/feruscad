//! The binary token stream that ShapeManager stores a solid in, with four-byte numbers

use super::bytes::Writer;

/// First bytes of a stream with four-byte numbers
pub const MAGIC: &[u8] = b"ASM BinaryFile4";

/// One value of a record
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// A whole number
    Long(i32),
    /// Enumeration field (for example an open knot vector)
    Enum(i32),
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
            Token::Enum(value) => drop(w.u8(0x15).i32(*value)),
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
pub(super) fn words(words: &[&str]) -> Vec<Token> {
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

// each board rolls one complete state back. Keep the body at row one, and
// give all other records private slots so an edge can never change owners
pub(super) fn history(active: Vec<Vec<Token>>, prior: Vec<Vec<Vec<Token>>>) -> Vec<u8> {
    const NONE: i32 = -1;
    let mut next = active.len() as i32 + 1;
    let mut live: Vec<i32> = (1..next).collect();
    let mut boards = Vec::new();
    let mut archive = Vec::new();
    for older in prior.into_iter().rev() {
        let mut changes = Vec::new();
        let mut slots = vec![0];
        for (index, _) in older.iter().enumerate() {
            let old = live.get(index).copied().unwrap_or(NONE);
            changes.push([next, old]);
            slots.push(if old == NONE { next } else { old });
            next += 1;
        }
        changes.extend(live.iter().skip(older.len()).map(|&old| [NONE, old]));
        for token in older.into_iter().flatten() {
            archive.push(match token {
                Token::Ref(n) if n > 0 => Token::Ref(slots[n as usize]),
                other => other,
            });
        }
        live = slots.split_off(1);
        boards.push(changes);
    }
    let mut tokens: Vec<_> = active.into_iter().flatten().collect();
    let plain = |tokens: &mut Vec<Token>, values: &[i32]| {
        tokens.extend(values.iter().map(|value| Token::Long(*value)));
    };
    let refs = |tokens: &mut Vec<Token>, values: &[i32]| {
        tokens.extend(values.iter().map(|value| Token::Ref(*value)));
    };
    let newest = 2 + boards.len() as i32;
    tokens.extend(words(&["Begin", "of", "ASM", "History", "Data"]));
    tokens.push(Token::Name("history_stream".into()));
    // nobody has explained the fourth number, so it only counts the records
    plain(&mut tokens, &[newest, newest, 0, next - 1]);
    refs(&mut tokens, &[NONE, 0, 1, NONE]);
    tokens.push(Token::End);
    // the newest node is the first and the oldest is the second, whatever lies between
    let node = |at: usize| match at {
        0 => 0,
        at if at == boards.len() => 1,
        at => at as i32 + 1,
    };
    for at in [0, boards.len()].into_iter().chain(1..boards.len()) {
        tokens.push(Token::Name("delta_state".into()));
        plain(&mut tokens, &[newest - at as i32, 1, 0]);
        let before = at.checked_sub(1).map_or(NONE, node);
        let after = if at == boards.len() {
            NONE
        } else {
            node(at + 1)
        };
        refs(&mut tokens, &[before, after, node(at), NONE, 0]);
        tokens.push(Token::Bool(false));
        if let Some(changes) = boards.get(at) {
            plain(&mut tokens, &[1]);
            refs(&mut tokens, &[node(at)]);
            plain(&mut tokens, &[2]);
            for change in changes {
                plain(&mut tokens, &[1]);
                refs(&mut tokens, change);
            }
            // no further change
            plain(&mut tokens, &[0]);
        }
        // no further list of changes, and the end of the state
        plain(&mut tokens, &[0, 0]);
        tokens.push(Token::End);
    }
    tokens.extend(words(&["End", "of", "ASM", "History", "Section"]));
    tokens.extend(archive);
    file(&tokens, 5)
}
