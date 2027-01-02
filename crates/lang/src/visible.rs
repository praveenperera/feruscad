//! Characters that nobody sees, which come along when a text is copied from a page

use feruscad::visible::{Shown, is_hidden};

/// Why somebody who reads a text in one line does not see what it holds
pub(crate) enum Unseen {
    /// This character shows nothing, or breaks the line. The place counts from 1
    Hidden { place: usize, character: char },
    /// It has only blanks
    Blank,
}

/// Looks for what does not show in one line of text. A text without characters hides nothing, and a font may still lack some of
/// them
pub(crate) fn unseen(text: &str) -> Option<Unseen> {
    let mut places = (1..).zip(text.chars());
    if let Some((place, character)) = places.find(|(_, own)| is_hidden(*own)) {
        return Some(Unseen::Hidden { place, character });
    }
    // the braille pattern without dots is a blank that Unicode does not count as one
    let is_blank = |own: char| own.is_whitespace() || own == '\u{2800}';
    (!text.is_empty() && text.chars().all(is_blank)).then_some(Unseen::Blank)
}

/// A text with the code in place of each character that nobody sees, so that a message shows it and a terminal obeys none
pub fn with_codes(text: &str) -> String {
    Shown(text).to_string()
}

/// JSON with an escape in place of each such character, which changes nothing for a program that reads it
pub fn with_json_codes(json: &str) -> String {
    let mut out = String::new();
    for own in json.chars() {
        // JSON has escapes for the first 32 already, and breaks between its lines are no part of a text
        if own >= ' ' && is_hidden(own) {
            let units = own.encode_utf16(&mut [0; 2]).to_vec();
            out.extend(units.iter().map(|unit| format!("\\u{unit:04x}")));
        } else {
            out.push(own);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Unseen, unseen, with_codes, with_json_codes};

    fn told(text: &str) -> String {
        match unseen(text) {
            Some(Unseen::Hidden { place, character }) => {
                format!("{place} {:04X}", u32::from(character))
            }
            Some(Unseen::Blank) => "blank".into(),
            None => "seen".into(),
        }
    }

    #[test]
    fn a_character_that_nobody_sees_is_found_with_its_place() {
        for (text, wanted) in [
            ("My name", "seen"),
            ("Øé-1.5/2 \"£\" 名前", "seen"),
            ("", "seen"),
            ("  ", "blank"),
            ("\u{2003}\u{a0}\u{2800}", "blank"),
            ("a\nb", "2 000A"),
            ("\u{1b}[31m", "1 001B"),
            ("so\u{ad}ft", "3 00AD"),
            ("\u{115f}", "1 115F"),
            ("ab\u{200b}", "3 200B"),
            ("\u{202e}left", "1 202E"),
            ("a\u{fe0f}", "2 FE0F"),
            ("\u{feff}a", "1 FEFF"),
            // beyond the first plane, and the tags that hide whole sentences
            ("😀", "seen"),
            ("a\u{e0041}", "2 E0041"),
            ("\u{10ffff}", "1 10FFFF"),
        ] {
            assert_eq!(told(text), wanted, "{text:?}");
        }
    }

    #[test]
    fn a_message_has_the_code_in_its_place() {
        let text = with_codes("a=\u{1b}[31m\u{200b} é");
        assert_eq!(text, "a=\\u{1b}[31m\\u{200b} é");
    }

    #[test]
    fn json_has_an_escape_in_its_place() {
        let json = with_json_codes("{\"a\":\"\u{9b}é\u{202e}\u{e0041}\"}\n");
        assert_eq!(json, "{\"a\":\"\\u009bé\\u202e\\udb40\\udc41\"}\n");
    }
}
