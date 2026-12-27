//! Formats with a tested subset, which a request has to ask for
//!
//! The default build has no adapter. It only knows what such a file looks like, so it can say why it
//! refuses one instead of guessing at the contents. A build with an adapter still refuses its files
//! until the request sets `experimental`
//!
//! To add a format, put its adapter under `adapters`, give it a feature that turns on `experimental`,
//! and list it in [`ADAPTERS`] and [`FAMILIES`]. An adapter that only reads files gets STEP, GLB, STL
//! and the preview from the session

#[cfg(feature = "experimental")]
use feruscad_exchange::Refusal;
use feruscad_exchange::{Limits, Session};
use serde_json::{Value, json};

use crate::Reply;

#[cfg(feature = "experimental")]
mod session;
#[cfg(feature = "experimental")]
pub(crate) use session::{
    Body, Encoded, Model, Order, Part, Schema, Target, body_id, refused, transfer,
};

/// What a page shows about a format before anyone opens a file
#[cfg(feature = "experimental")]
#[derive(Debug, serde::Serialize)]
pub(crate) struct ExperimentalFormatMeta {
    /// Format of the input
    pub source: &'static str,
    /// Name for people
    pub label: &'static str,
    /// Endings of the input, without a dot
    pub extensions: &'static [&'static str],
    /// Formats that it can become
    pub targets: &'static [&'static str],
    /// Always `experimental`, so nobody takes it for a standard format
    pub stability: &'static str,
    /// What the tests cover
    pub tested_subset: &'static str,
    /// What no conversion carries over
    pub omissions: &'static [&'static str],
    /// The limits in one line
    pub disclaimer: &'static str,
    /// No licensed kernel of the vendor has read or checked the files
    pub unverified_kernel: bool,
}

/// One family of files, from its bytes to solids and back
#[cfg(feature = "experimental")]
pub(crate) trait ExperimentalAdapter: Sync {
    /// Every direction, with `step` as the source of files that it can write
    fn formats(&self) -> &'static [ExperimentalFormatMeta];

    /// The source format of a file, or none if the file belongs to another adapter
    fn recognizes(&self, name: &str, bytes: &[u8]) -> Option<&'static str>;

    /// Reads every body, and says for each one without a solid why there is none
    fn decode(&self, bytes: &[u8]) -> Result<Model, Refusal>;

    /// Writes parts of a STEP file, for an adapter that lists `step` as a source
    fn encode(&self, _: Target, _: &str, _: &[Part<'_>]) -> Result<Encoded, Refusal> {
        Err(Refusal::UnsupportedPair)
    }
}

/// The adapters in this build
#[cfg(feature = "experimental")]
const ADAPTERS: &[&dyn ExperimentalAdapter] = &[
    #[cfg(feature = "experimental-parasolid")]
    &crate::adapters::parasolid::Parasolid,
];

/// Files that some build can read, with their name for people and a test for their contents
type Family = (
    &'static str,
    &'static [&'static str],
    fn(&[u8]) -> Option<Encoding>,
);
const FAMILIES: [Family; 1] = [(
    "Parasolid XT or XB",
    &["x_t", "x_b", "xt", "xb"],
    parasolid_encoding,
)];

/// The form of a Parasolid transmission
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Encoding {
    Text,
    Binary,
}

/// Looks past the optional header at the mark and the first words of a transmission
pub(crate) fn parasolid_encoding(bytes: &[u8]) -> Option<Encoding> {
    // the header of real files ends within a few hundred bytes
    const MOST_HEADER: usize = 16 * 1024;
    const END: &[u8] = b"**END_OF_HEADER";
    let mut start = bytes.trim_ascii_start();
    if start.starts_with(b"**") {
        let head = &start[..start.len().min(MOST_HEADER)];
        let end = head.windows(END.len()).position(|w| w == END)?;
        let line = start[end..].iter().position(|&b| b == b'\n')?;
        start = start[end + line + 1..].trim_ascii_start();
    }
    if start.starts_with(b"PS\0\0") {
        return Some(Encoding::Binary);
    }
    let words = b": TRANSMIT FILE";
    let first = &start[..start.len().min(32)];
    (first.starts_with(b"T") && first.windows(words.len()).any(|w| w == words))
        .then_some(Encoding::Text)
}

/// Whether a file name ends in one of these, whatever its letters are
pub(crate) fn has_extension(name: &str, extensions: &[&str]) -> bool {
    let end = name.rsplit_once('.').map(|(_, end)| end);
    end.is_some_and(|end| extensions.iter().any(|e| e.eq_ignore_ascii_case(end)))
}

/// The directions that a page can offer
#[cfg(feature = "experimental")]
pub(crate) fn formats() -> Vec<&'static ExperimentalFormatMeta> {
    ADAPTERS.iter().flat_map(|a| a.formats()).collect()
}

/// The default build has nothing to offer
#[cfg(not(feature = "experimental"))]
pub(crate) fn formats() -> [(); 0] {
    []
}

/// A refusal before any reader sees the file, in the layout of the standard reports
fn closed(code: &str, message: String) -> Reply {
    let report = json!({
        "schema": "feruscad.exchange", "version": 1, "status": "refused", "code": code,
        "source": null, "selection": null, "target": null, "transfers": [], "artifact": null,
        "checks": {"output_readback": "not_run", "design_requirements": "not_run",
            "native_kernel": "not_run"},
    });
    Reply::data(json!({"report": report, "message": message}))
}

/// The experimental half of a worker, which is empty for a standard file
#[derive(Default)]
pub(crate) struct Experimental {
    #[cfg(feature = "experimental")]
    session: Option<session::ExperimentalSession>,
}

impl Experimental {
    /// Forgets the open file, and says whether there was one
    pub(crate) fn close(&mut self) -> bool {
        #[cfg(feature = "experimental")]
        let was_open = self.session.take().is_some();
        #[cfg(not(feature = "experimental"))]
        let was_open = false;
        was_open
    }

    /// Opens or refuses a file of an experimental format. None leaves it to the standard reader
    pub(crate) fn open(
        &mut self,
        name: &str,
        bytes: &[u8],
        is_allowed: bool,
        limits: &Limits,
    ) -> Option<Result<Value, Reply>> {
        let is_step = bytes.trim_ascii_start().starts_with(b"ISO-10303-21");
        let (label, extensions, _) = FAMILIES.iter().find(|(_, extensions, encoding)| {
            encoding(bytes).is_some() || (!is_step && has_extension(name, extensions))
        })?;
        #[cfg(feature = "experimental")]
        if let Some((adapter, source)) = ADAPTERS
            .iter()
            .find_map(|a| Some((*a, a.recognizes(name, bytes)?)))
        {
            if !is_allowed {
                let help = format!(
                    "{label} is an experimental format with a tested subset. Set `experimental` to open it."
                );
                return Some(Err(closed("experimental_disabled", help)));
            }
            let opened = session::ExperimentalSession::open(adapter, source, name, bytes, limits);
            return Some(match opened {
                Ok(session) => {
                    let inventory = session.inventory().clone();
                    self.session = Some(session);
                    Ok(inventory)
                }
                Err(refusal) => Err(refused(Value::Null, None, &refusal)),
            });
        }
        // the default build has no reader to hand these to
        let _ = (is_allowed, limits);
        let end = extensions[0];
        let help = format!(
            "This converter module has no reader for {label}. Give the file its usual ending, such as .{end}, and try again."
        );
        Some(Err(closed("experimental_unavailable", help)))
    }

    /// Keeps a STEP file for the outputs that only adapters write
    pub(crate) fn keep(&mut self, standard: &Session, bytes: &[u8], limits: &Limits) {
        #[cfg(feature = "experimental")]
        if standard.inspect().format == feruscad_exchange::Format::Step {
            let inventory = json!(standard.inspect());
            self.session = Some(session::ExperimentalSession::of_step(
                inventory, bytes, limits,
            ));
        }
        #[cfg(not(feature = "experimental"))]
        let _ = (standard, bytes, limits);
    }

    /// Whether the open file is of an experimental format, or can become one
    #[cfg(feature = "experimental")]
    pub(crate) fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// Plans or converts what the standard session does not
    #[cfg(feature = "experimental")]
    pub(crate) fn run(&mut self, standard: Option<&Session>, order: &Order) -> Reply {
        if let Some(session) = &mut self.session {
            return session.run(order);
        }
        let (source, refusal) = match standard {
            Some(session) => (json!(session.inspect()), Refusal::UnsupportedPair),
            None => (Value::Null, Refusal::WrongSession),
        };
        refused(source, Some(order), &refusal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transmission_shows_in_its_contents_behind_any_header() {
        let text = b"T51 : TRANSMIT FILE created by modeller version 1300000";
        assert_eq!(parasolid_encoding(text), Some(Encoding::Text));
        let mut binary = b"**ABC**\n**PART1;\n**END_OF_HEADER*****\n".to_vec();
        binary.extend(b"PS\0\0\0\x33: TRANSMIT FILE");
        assert_eq!(parasolid_encoding(&binary), Some(Encoding::Binary));
        for other in [
            &b"T"[..],
            b"",
            b"ISO-10303-21;",
            b"**ABC\nPS\0\0",
            b"0\nSECTION",
        ] {
            assert_eq!(parasolid_encoding(other), None);
        }
        assert!(has_extension("Part.X_T", &["x_t"]) && !has_extension("x_t", &["x_t"]));
    }

    #[test]
    #[cfg(not(feature = "experimental"))]
    fn the_default_build_has_no_format_and_names_what_it_refuses() {
        let mut worker = crate::Worker::default();
        let mut ask = |request: Value, input: &[u8]| {
            let reply = worker.dispatch(&serde_json::to_vec(&request).unwrap(), input);
            serde_json::from_slice::<Value>(&reply.json).unwrap()
        };
        let init = ask(json!({"op": "init"}), &[]);
        assert_eq!(init["experimental_formats"], json!([]));
        let text = b"T51 : TRANSMIT FILE created by modeller version 1300000";
        for is_on in [false, true] {
            let request = json!({"op": "open", "name": "a.x_t", "experimental": is_on});
            let data = ask(request, text);
            assert_eq!(data["report"]["code"], "experimental_unavailable");
        }
    }
}
