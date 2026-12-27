//! Names of files in a project

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

/// The name of a file in a project, such as `lid/hinge.fcad`
///
/// It stays inside of the folder that somebody unpacks it to, on every system: no `..`, no drive, no
/// `\`, no empty part, and none of the characters and names that Windows keeps for itself
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileName(String);

/// A text that is no [`FileName`]
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{text:?} is no name for a file in a project: {why}")]
pub struct FileNameError {
    /// The start of the text
    pub text: String,
    /// What is wrong with it
    pub why: &'static str,
}

/// Room for the folder of an archive that a name goes into, such as `artifacts/`
const LONGEST_FOLDER: usize = 16;

/// Names that mean a device on Windows, also with an ending
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

impl FileName {
    /// Most bytes of a name
    pub const MOST: usize = 200;

    /// The name as text
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name of an entry of an archive: a name behind one of its folders
    pub(crate) fn of_entry(text: &str) -> Result<Self, FileNameError> {
        Self::within(text, Self::MOST + LONGEST_FOLDER)
    }

    fn within(text: &str, most: usize) -> Result<Self, FileNameError> {
        match fault_of(text, most) {
            None => Ok(Self(text.into())),
            Some(why) => Err(FileNameError {
                text: text.chars().take(80).collect(),
                why,
            }),
        }
    }

    /// The same for two names that one folder cannot hold on every system
    pub(crate) fn folded(&self) -> String {
        self.0.to_lowercase()
    }
}

fn fault_of(text: &str, most: usize) -> Option<&'static str> {
    if text.is_empty() {
        return Some("it is empty");
    }
    if text.len() > most {
        return Some("it is too long");
    }
    if text.starts_with('/') {
        return Some("it starts at the root");
    }
    let is_odd = |c: char| c.is_control() || r#"\:*?"<>|"#.contains(c);
    if text.contains(is_odd) {
        return Some("it has a character that some system does not take");
    }
    text.split('/').find_map(|part| {
        let stem = part.split('.').next().unwrap_or(part).to_ascii_lowercase();
        let is_port = |own: &str| {
            let digit = stem.strip_prefix(own);
            digit.is_some_and(|own| own.len() == 1 && own.as_bytes()[0].is_ascii_digit())
        };
        if part.is_empty() {
            Some("a part of it is empty")
        } else if part == "." || part == ".." {
            Some("it leaves its folder")
        } else if part.ends_with(['.', ' ']) {
            Some("a part of it ends with a dot or a blank")
        } else if DEVICES.contains(&&*stem) || is_port("com") || is_port("lpt") {
            Some("Windows keeps the name for a device")
        } else {
            None
        }
    })
}

impl FromStr for FileName {
    type Err = FileNameError;

    fn from_str(text: &str) -> Result<Self, FileNameError> {
        Self::within(text, Self::MOST)
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for FileName {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for FileName {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        text.parse().map_err(de::Error::custom)
    }
}
