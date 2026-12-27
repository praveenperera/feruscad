//! What tells the parts of a STEP file and their copies apart, whatever they are called

use std::collections::HashSet;
use std::fmt::{self, Display};
use std::str::FromStr;
use std::sync::Arc;

use thiserror::Error;

/// What a STEP file calls a part or one of its copies, to find it again in a later version
///
/// Names of parts are for people, and several parts can have the same. This text comes from the
/// `id` fields of the file. Where those are empty, too long or say the same twice, the number of the
/// record is in it, which holds for this one file only
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StepId(Arc<str>);

/// Why a text cannot tell a part of a STEP file from the others
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error(
    "an id has 1 to {} bytes and no control characters",
    StepId::MOST_BYTES
)]
pub struct BadStepId;

impl StepId {
    /// Most bytes that count as an id. A file can have a million copies, and each keeps its text
    pub const MOST_BYTES: usize = 250;

    /// The text
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The part that one copy gets when only that copy changes, so that it does not pass for the
    /// part of the others
    #[must_use]
    pub fn changed_at(&self, copy: &Self) -> Self {
        Self(format!("{self}@{copy}").into())
    }
}

impl FromStr for StepId {
    type Err = BadStepId;

    /// Leaves out blanks around the text
    fn from_str(text: &str) -> Result<Self, BadStepId> {
        said(text).map(|text| Self(text.into())).ok_or(BadStepId)
    }
}

impl Display for StepId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The text of an `id` field without the blanks around it, or nothing for one that says nothing
pub(super) fn said(text: &str) -> Option<&str> {
    let text = text.trim();
    let is_good = !text.is_empty() && text.len() <= StepId::MOST_BYTES;
    (is_good && !text.chars().any(char::is_control)).then_some(text)
}

/// Gives each text once
#[derive(Default)]
pub(super) struct StepIds {
    used: HashSet<Arc<str>>,
}

impl StepIds {
    /// The text itself, or with something behind it that nothing else has
    pub(super) fn only(&mut self, text: &str, other: impl Display) -> StepId {
        let mut own = said(text).unwrap_or_default().to_owned();
        if own.is_empty() || self.used.contains(own.as_str()) {
            own = format!("{own}#{other}");
        }
        while self.used.contains(own.as_str()) {
            own.push('+');
        }
        let own: Arc<str> = own.into();
        self.used.insert(Arc::clone(&own));
        StepId(own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_is_there_twice_or_empty_gets_the_number_of_its_record() {
        let mut ids = StepIds::default();
        let long = "x".repeat(StepId::MOST_BYTES + 1);
        let all = [
            ("P-100", 4),
            ("P-100", 9),
            ("  ", 12),
            ("P-100", 9),
            (&long, 15),
        ];
        let all = all.map(|(text, record)| ids.only(text, record).to_string());
        assert_eq!(all, ["P-100", "P-100#9", "#12", "P-100#9+", "#15"]);
        assert_eq!(long.parse::<StepId>(), Err(BadStepId));
        assert_eq!(" P-1 ".parse::<StepId>().unwrap().as_str(), "P-1");
    }
}
