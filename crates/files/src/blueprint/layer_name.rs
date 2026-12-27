//! Names of layers in DXF and SVG files

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// Most bytes of a name. Fits a 60-byte part and 60-byte body joined with a dot, with room left for
/// `--holes` inside DXF's 255-character symbol limit
const MOST_BYTES: usize = 128;

/// What the layer for the holes of another one has at the end. No name that somebody chooses may end
/// like this, so the two can never be the same
const HOLES: &str = "--holes";

/// The name of a layer: letters, digits, `-`, `_` and `.`, up to 128 bytes
///
/// A DXF file has a list of forbidden characters, and the `id` of an SVG element has no blanks. A
/// name like this is the same in both, and no program has to quote it
///
/// A name that ends in `--holes` is refused, in upper case too. It belongs to the holes of the layer
/// whose name comes before that
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayerName(String);

/// Why a text is no name for a layer
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum LayerNameError {
    /// Nothing, or more than 128 bytes
    #[error("the name of a layer has 1 to 128 bytes")]
    BadLength,
    /// A blank or a sign that one of the files does not allow
    #[error("the name of a layer has only letters, digits, dashes, underscores and dots")]
    BadCharacter,
    /// The end that is kept for the layers of holes
    #[error("a name that ends in {HOLES} is that of the holes of another layer")]
    Reserved,
}

// DXF writes letters outside of ASCII as four hexadecimal digits
fn allowed(c: char) -> bool {
    (c.is_alphanumeric() && c <= '\u{ffff}') || "-_.".contains(c)
}

impl FromStr for LayerName {
    type Err = LayerNameError;

    fn from_str(name: &str) -> Result<Self, LayerNameError> {
        if name.is_empty() || name.len() > MOST_BYTES {
            return Err(LayerNameError::BadLength);
        }
        if !name.chars().all(allowed) {
            return Err(LayerNameError::BadCharacter);
        }
        let own = Self(name.into());
        if own.folded().ends_with(HOLES) {
            return Err(LayerNameError::Reserved);
        }
        Ok(own)
    }
}

impl LayerName {
    /// Recover a file layer, including a generated hole layer from a previous export
    pub fn from_file(name: &str) -> Result<Self, LayerNameError> {
        if let Some((base, suffix)) = name.split_at_checked(name.len().saturating_sub(HOLES.len()))
            && suffix.eq_ignore_ascii_case(HOLES)
        {
            return Ok(base.parse::<Self>()?.for_holes());
        }
        name.parse()
    }

    /// Replace unsupported characters with underscores and fit a label to the byte limit
    ///
    /// An empty label or ambiguous hole suffix still needs a name from the caller
    pub fn from_label(label: &str) -> Result<Self, LayerNameError> {
        let cleaned = label.replace(|c| !allowed(c), "_");
        Self::from_file(&cleaned[..cleaned.floor_char_boundary(MOST_BYTES)])
    }

    /// The text of the name
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name of the layer for the holes of this one, which no other layer can have. It may be a
    /// little longer than the limit
    pub(crate) fn for_holes(&self) -> Self {
        Self(format!("{self}{HOLES}"))
    }

    /// The same for names that a DXF reader takes for one
    pub(super) fn folded(&self) -> String {
        self.0.to_lowercase()
    }
}

impl fmt::Display for LayerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
