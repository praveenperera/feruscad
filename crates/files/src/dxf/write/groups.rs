//! Codes and values, each on a line of its own

use std::fmt::{Display, Write};

use feruscad_kernel::V2;

/// Decimals of a length in mm. Programs that join the ends of curves allow for far more
const LENGTH_SCALE: f64 = 1e9;

/// Decimals of angles, bends and ratios. The end of an arc with a radius of 1 km is then off by less
/// than a length is rounded
const RATIO_SCALE: f64 = 1e12;

/// The text of a file or a part of it
#[derive(Debug, Default)]
pub(super) struct Groups(String);

impl Groups {
    /// Any value that is a line of plain letters
    pub(super) fn text(&mut self, code: u16, value: impl Display) {
        writeln!(self.0, "{code:>3}\n{value}").expect("a string takes everything");
    }

    pub(super) fn count(&mut self, code: u16, value: usize) {
        self.text(code, value);
    }

    /// The number of an object, by which others refer to it
    pub(super) fn handle(&mut self, code: u16, handle: u32) {
        self.text(code, format_args!("{handle:X}"));
    }

    /// A name or a comment of one line. Files of this version have letters outside of ASCII as
    /// `\U+` and four hexadecimal digits
    pub(super) fn name(&mut self, code: u16, name: &str) {
        let mut out = String::with_capacity(name.len());
        for c in name.chars() {
            if c.is_ascii() {
                out.push(c);
            } else {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(out, "\\U+{unit:04X}").expect("a string takes everything");
                }
            }
        }
        self.text(code, out);
    }

    /// A length in mm
    pub(super) fn length(&mut self, code: u16, value: f64) {
        self.real(code, rounded(value, LENGTH_SCALE));
    }

    /// A bend, a ratio or another number without a unit
    pub(super) fn ratio(&mut self, code: u16, value: f64) {
        self.real(code, rounded(value, RATIO_SCALE));
    }

    /// An angle from zero up to below a whole turn, in the unit of that turn
    pub(super) fn turn(&mut self, code: u16, angle: f64, whole: f64) {
        let angle = rounded(angle.rem_euclid(whole), RATIO_SCALE);
        // a tiny angle below zero rounds to the whole turn
        self.real(code, if angle >= whole { 0.0 } else { angle });
    }

    /// A point with x and y
    pub(super) fn flat_point(&mut self, code: u16, at: V2) {
        self.length(code, at.x);
        self.length(code + 10, at.y);
    }

    /// A point at height zero
    pub(super) fn point(&mut self, code: u16, at: V2) {
        self.flat_point(code, at);
        self.length(code + 20, 0.0);
    }

    /// The direction that a flat entity faces, which is up
    pub(super) fn upward(&mut self) {
        self.all("210 0.0\n220 0.0\n230 1.0");
    }

    /// Fixed parts of a file, with a code and its value on every line. A code alone has an
    /// empty value
    pub(super) fn all(&mut self, pairs: &str) {
        for pair in pairs.lines() {
            let (code, value) = pair.split_once(' ').unwrap_or((pair, ""));
            writeln!(self.0, "{code:>3}\n{value}").expect("a string takes everything");
        }
    }

    /// Adds everything of another part
    pub(super) fn append(&mut self, other: &Self) {
        self.0.push_str(&other.0);
    }

    pub(super) fn into_text(self) -> String {
        self.0
    }

    /// Always with a point, as some programs take a number without one for a whole one. Rust writes
    /// numbers of any size without an exponent
    fn real(&mut self, code: u16, value: f64) {
        debug_assert!(value.is_finite(), "{value} is no number for a file");
        let text = value.to_string();
        let end = if text.contains('.') { "" } else { ".0" };
        self.text(code, format_args!("{text}{end}"));
    }
}

/// Adding zero turns -0 into 0
fn rounded(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale + 0.0
}
