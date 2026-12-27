//! What tells the parts of a STEP file and their copies apart, whatever they are called

use std::collections::HashSet;
use std::fmt::{self, Display, Write as _};
use std::str::FromStr;
use std::sync::Arc;

use sha2::{Digest as _, Sha256};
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
    ///
    /// It is `part@copy`. Where that has more than [`MOST_BYTES`](Self::MOST_BYTES), its start is
    /// followed by `~` and a digest of all of it, which is the same every time
    #[must_use]
    pub fn changed_at(&self, copy: &Self) -> Self {
        Self(fitted(format!("{self}@{copy}")).into())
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

/// A text that was put together from ids, short enough to be one. The digest in a cut one keeps it
/// apart from others with the same start
pub(super) fn fitted(text: String) -> String {
    /// Bytes of the digest, which are two signs each
    const DIGEST: usize = 16;
    if text.len() <= StepId::MOST_BYTES {
        return text;
    }
    let digest = Sha256::digest(&text);
    let kept = text.floor_char_boundary(StepId::MOST_BYTES - 1 - 2 * DIGEST);
    let mut out = format!("{}~", &text[..kept]);
    for byte in &digest[..DIGEST] {
        // writing to a string cannot fail
        let _ = write!(out, "{byte:02x}");
    }
    out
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
            own = fitted(format!("{own}#{other}"));
        }
        while self.used.contains(own.as_str()) {
            own = fitted(format!("{own}+"));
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

    fn id(text: &str) -> StepId {
        text.parse().unwrap()
    }

    #[test]
    fn a_changed_copy_of_a_part_with_a_long_id_still_has_an_id() {
        // up to the limit it is both texts
        let (part, copy) = ("p".repeat(200), "c".repeat(49));
        let whole = id(&part).changed_at(&id(&copy));
        assert_eq!(whole.as_str(), format!("{part}@{copy}"));
        assert_eq!(whole.as_str().len(), StepId::MOST_BYTES);

        let copy = "c".repeat(100);
        let long = id(&part).changed_at(&id(&copy));
        assert_eq!(long.as_str().len(), StepId::MOST_BYTES);
        assert!(long.as_str().starts_with(&format!("{part}@cccc")), "{long}");
        assert_eq!(long.as_str().parse(), Ok(long.clone()));
        assert_eq!(long, id(&part).changed_at(&id(&copy)));
        // the part that is cut off still tells two copies apart
        let other = id(&part).changed_at(&id(&format!("{}d", "c".repeat(99))));
        assert_eq!(other.as_str()[..216], long.as_str()[..216]);
        assert_ne!(other, long);

        // no sign is cut in two, wherever the limit falls
        for lead in ["", "x", "xx"] {
            let part = format!("{lead}{}", "\u{20ac}".repeat(80));
            let cut = id(&part).changed_at(&id(&copy));
            let (kept, _) = cut.as_str().rsplit_once('~').unwrap();
            assert!(part.starts_with(kept) && kept.len() > 214, "{cut}");
            assert_eq!(cut.as_str().parse(), Ok(cut.clone()));
        }
    }

    #[test]
    fn a_long_id_that_is_there_often_gets_another_id_each_time() {
        let mut ids = StepIds::default();
        let long = "x".repeat(StepId::MOST_BYTES);
        let all: HashSet<StepId> = (0..5).map(|_| ids.only(&long, 7)).collect();
        assert_eq!(all.len(), 5);
        assert!(all.contains(&id(&long)));
        for own in &all {
            assert_eq!(own.as_str().parse().as_ref(), Ok(own));
        }
    }
}
