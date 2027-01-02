//! Texts that somebody else wrote, as a message or a terminal may show them

use std::fmt::{self, Write as _};
use std::ops::Deref;

use serde::Serialize;

/// All that Unicode lists as `Default_Ignorable_Code_Point`, marks for the direction of text, line breaks and other control
/// characters, private characters, and those that are none. Each pair has its first and its last
const HIDDEN: [(u32, u32); 21] = [
    (0x0, 0x1f),
    (0x7f, 0x9f),
    (0xad, 0xad),
    (0x34f, 0x34f),
    (0x61c, 0x61c),
    (0x115f, 0x1160),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x200b, 0x200f),
    (0x2028, 0x202e),
    (0x2060, 0x206f),
    (0x3164, 0x3164),
    (0xe000, 0xf8ff),
    (0xfdd0, 0xfdef),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xffff),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    // behind it are only tags, more marks for the character before them, and private ones
    (0xe0000, 0x0010_ffff),
];

/// Whether nobody sees this character, or it breaks the line
pub fn is_hidden(own: char) -> bool {
    let code = u32::from(own);
    HIDDEN
        .iter()
        .any(|(low, high)| (*low..=*high).contains(&code))
}

/// Shows a text in one line, with the code in place of each character that nobody sees. A terminal obeys none of them
#[derive(Clone, Copy)]
pub struct Shown<T>(pub T);

impl<T: fmt::Display> fmt::Display for Shown<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(Codes(f), "{}", self.0)
    }
}

struct Codes<'a, 'b>(&'a mut fmt::Formatter<'b>);

impl fmt::Write for Codes<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        text.chars().try_for_each(|own| {
            if is_hidden(own) {
                write!(self.0, "{}", own.escape_unicode())
            } else {
                self.0.write_char(own)
            }
        })
    }
}

/// A text from a file or a program that somebody else wrote
///
/// As a message it is [`Shown`], and JSON has it as it is. Code that needs the text itself takes it as a `str`
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ForeignText(String);

impl ForeignText {
    /// The text itself, which no message may show
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ForeignText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Shown(&self.0))
    }
}

impl fmt::Debug for ForeignText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Shown(format_args!("{:?}", self.0)))
    }
}

impl Deref for ForeignText {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl<T: Into<String>> From<T> for ForeignText {
    fn from(text: T) -> Self {
        Self(text.into())
    }
}

impl PartialEq<str> for ForeignText {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ForeignText {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foreign_text_is_one_line_in_messages_and_whole_in_json() {
        let raw = "a\u{1b}[31m\u{200b} é\r\nwrote \"b\"";
        let own = ForeignText::from(raw);
        assert_eq!(
            own.to_string(),
            "a\\u{1b}[31m\\u{200b} é\\u{d}\\u{a}wrote \"b\""
        );
        assert_eq!(
            format!("{own:?}"),
            r#""a\u{1b}[31m\u{200b} é\r\nwrote \"b\"""#
        );
        assert_eq!(serde_json::to_value(&own).unwrap(), raw);
        assert_eq!(&*own, raw);
    }
}
