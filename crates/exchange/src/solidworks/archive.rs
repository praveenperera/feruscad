// SPDX-License-Identifier: Apache-2.0
// Assembly record layouts adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c
// Modified for FerusCAD to encode angular mate parameters in the SOLIDWORKS archive.
// Upstream codec: cadmpeg-codec-sldprt by the cadmpeg contributors.

//! Writes an MFC `CArchive`, the object stream that holds the feature tree
//!
//! A class is written by name once and by number after that. Objects refer to earlier objects by number, and classes and
//! objects share one count. A body has no length, so a reader needs the exact layout of every class, and one wrong byte
//! makes the rest of the stream unreadable

use std::collections::BTreeMap;

const NEW_CLASS: u16 = 0xffff;
const CLASS_BIT: u16 = 0x8000;
/// Numbers from here on need a longer form, which small parts never reach
const LONG_FROM: u16 = 0x7fff;
const TEXT_MARK: [u8; 3] = [0xff, 0xfe, 0xff];

/// The number of an object in one archive
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Object(u16);

/// What a parameter object holds
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    /// A length
    Metres(f64),
    /// An angle
    Radians(f64),
    /// A whole number of things
    Count(u32),
}

/// An archive that grows at its end
#[derive(Debug, Clone)]
pub struct Archive {
    bytes: Vec<u8>,
    classes: BTreeMap<String, u16>,
    /// The handles of the dimensions that are written, by the id of the dimension
    pub dimensions: BTreeMap<u32, Object>,
    next: u16,
}

impl Archive {
    /// Opens an object of `class`, which the archive names if it is new
    pub fn open(&mut self, class: &str) -> Object {
        if let Some(number) = self.classes.get(class).copied() {
            self.u16(CLASS_BIT | number);
        } else {
            let number = self.count();
            self.classes.insert(class.to_owned(), number);
            self.u16(NEW_CLASS);
            self.u16(1);
            self.u16(u16::try_from(class.len()).expect("class names are short"));
            self.bytes.extend(class.as_bytes());
        }
        Object(self.count())
    }

    fn count(&mut self) -> u16 {
        let number = self.next;
        self.next = number.saturating_add(1);
        number
    }

    /// Refers to an object that was written before
    pub fn refer(&mut self, object: Object) {
        self.u16(object.0);
    }

    /// Writes a little-endian number
    pub fn u16(&mut self, value: u16) {
        self.bytes.extend(value.to_le_bytes());
    }

    /// Writes a little-endian number
    pub fn u32(&mut self, value: u32) {
        self.bytes.extend(value.to_le_bytes());
    }

    /// Writes little-endian numbers
    pub fn f64s<const N: usize>(&mut self, values: [f64; N]) {
        self.bytes
            .extend(values.iter().flat_map(|value| value.to_le_bytes()));
    }

    /// Writes a `CString` in UTF-16
    pub fn text(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let len = u8::try_from(units.len()).unwrap_or(255);
        if len == 255 {
            self.next = LONG_FROM;
        }
        self.bytes.extend(TEXT_MARK);
        self.bytes.push(len);
        self.bytes
            .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    }

    /// The finished stream
    pub fn into_bytes(self) -> eyre::Result<Vec<u8>> {
        eyre::ensure!(
            self.next < LONG_FROM,
            "archive needs long strings or object references"
        );
        Ok(self.bytes)
    }
}

impl Archive {
    pub fn new() -> Self {
        Self {
            bytes: Vec::new(),
            classes: BTreeMap::new(),
            dimensions: BTreeMap::new(),
            next: 2,
        }
    }

    /// Ends a stream and starts the next one, which goes on with the count of classes and objects and holds `items`
    pub fn next_stream(&mut self, items: u16) -> Vec<u8> {
        let ended = std::mem::take(&mut self.bytes);
        self.u32(self.next.into());
        self.u16(items);
        ended
    }

    pub fn section<T>(&mut self, write: impl FnOnce(&mut Self) -> T) -> T {
        let at = self.bytes.len();
        self.u32(0);
        let result = write(self);
        let size = u32::try_from(self.bytes.len() - at - 4).expect("small configuration");
        self.bytes[at..at + 4].copy_from_slice(&size.to_le_bytes());
        result
    }

    pub fn byte(&mut self, value: u8) {
        self.bytes.push(value);
    }
    pub fn zeros(&mut self, count: usize) {
        self.bytes.resize(self.bytes.len() + count, 0);
    }
    pub fn unset(&mut self, count: usize) {
        self.bytes.resize(self.bytes.len() + count, 255);
    }
    pub fn words(&mut self, values: &[u32]) {
        for &word in values {
            self.u32(word);
        }
    }
    pub fn named(&mut self, name: &str, family: u32, id: u32, flags: u32) {
        self.open("moNodeName_c");
        self.text(name);
        self.words(&[0, family, id, flags]);
        self.text("");
    }

    pub fn parameter(&mut self, name: &str, value: Value, id: u32) {
        self.open(match value {
            Value::Metres(_) => "moLengthParameter_c",
            Value::Radians(_) => "moAngleParameter_c",
            Value::Count(_) => "moIntegerParameter_c",
        });
        self.named(name, 0x4000_0000, u32::MAX, 0);
        self.u16(0);
        match value {
            Value::Metres(number) | Value::Radians(number) => self.f64s([number]),
            Value::Count(count) => self.u32(count),
        }
        self.zeros(3);
        self.u32(id);
        self.zeros(16);
    }
}
