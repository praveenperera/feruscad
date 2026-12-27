//! Names and colors, which stay beside the shape

use crate::adapters::parasolid::solid::Fault;

/// Most characters of a name
pub(super) const MOST_CHARACTERS: usize = 255;

/// The name of a part, a group or one placed copy
///
/// The format keeps names in ASCII apart from those with other characters, so each name is of one
/// kind from the start
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name(pub(crate) Spelling);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Spelling {
    /// Printable ASCII, which both schemas have
    Narrow(String),
    /// One number of 16 bits per character, which only [`Schema::V13006`](crate::adapters::parasolid::Schema::V13006) has
    Wide(Vec<u16>),
}

impl Name {
    /// Takes 1 to 255 characters that are not all blank, without control characters
    ///
    /// Characters above U+FFFF need surrogate pairs and cannot be written
    pub fn new(text: &str) -> Result<Self, Fault> {
        let count = text.chars().count();
        if text.trim().is_empty() || count > MOST_CHARACTERS || text.chars().any(char::is_control) {
            return Err(Fault::Name);
        }
        if text.is_ascii() {
            return Ok(Self(Spelling::Narrow(text.into())));
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.len() != count {
            return Err(Fault::Name);
        }
        Ok(Self(Spelling::Wide(wide)))
    }
}

/// The color of a face, as red, green and blue from 0 to 1
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color([f64; 3]);

impl Color {
    /// Takes three shares from 0 to 1
    pub fn new(shares: [f64; 3]) -> Result<Self, Fault> {
        let is_color = shares.iter().all(|s| (0.0..=1.0).contains(s));
        is_color.then_some(Self(shares)).ok_or(Fault::Color)
    }

    /// Its three shares
    pub fn shares(self) -> [f64; 3] {
        self.0
    }
}
