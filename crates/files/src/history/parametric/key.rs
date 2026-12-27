//! Names inside a parametric model

use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// The name of a parameter, a point, a feature, a part or a requirement
///
/// It starts with a letter and goes on with letters, digits and `_`, up to 60 of them, so a formula
/// can hold it without quotes
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

/// A text that is no [`Key`]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0:?} is no name: it starts with a letter and has up to 60 letters, digits and _")]
pub struct KeyError(String);

impl Key {
    /// Most characters of a name
    pub const MOST: usize = 60;

    /// The name as text
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Key {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, KeyError> {
        let starts_well = text.starts_with(|c: char| c.is_ascii_alphabetic());
        let goes_on_well = text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if starts_well && goes_on_well && text.len() <= Self::MOST {
            Ok(Self(text.into()))
        } else {
            Err(KeyError(text.chars().take(Self::MOST).collect()))
        }
    }
}

impl Borrow<str> for Key {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
