//! Writes an MFC `CArchive`, the object stream that holds the feature tree
//!
//! A class is written by name once and by number after that. Objects refer to earlier objects by number, and classes and
//! objects share one count. A body has no length, so a reader needs the exact layout of every class, and one wrong byte
//! makes the rest of the stream unreadable

use std::collections::BTreeMap;

use eyre::{Result, ensure, eyre};

const NEW_CLASS: u16 = 0xffff;
const CLASS_BIT: u16 = 0x8000;
/// Numbers from here on need a longer form, which small parts never reach
const LONG_FROM: u16 = 0x7fff;
const TEXT_MARK: [u8; 3] = [0xff, 0xfe, 0xff];

/// The number of an object in one archive
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Object(u16);

/// The numbers that are taken before the first byte is written
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Numbers {
    classes: BTreeMap<String, u16>,
    next: u16,
}

impl Numbers {
    /// Reads a table with a line `next N` and then one line `N class` for each class
    pub fn parse(table: &str) -> Result<Self> {
        let mut lines = table.lines();
        let next = lines
            .next()
            .and_then(|line| line.strip_prefix("next "))
            .ok_or_else(|| eyre!("no next number"))?;
        let next = next.parse()?;
        let mut classes = BTreeMap::new();
        for line in lines {
            let (number, class) = line
                .split_once(' ')
                .ok_or_else(|| eyre!("not a class line: {line}"))?;
            let number = number.parse()?;
            ensure!(number < next, "class {class} is numbered after the end");
            ensure!(
                classes.insert(class.to_owned(), number).is_none(),
                "class {class} is listed twice"
            );
        }
        Ok(Self { classes, next })
    }

    /// The object `number`, which must have been counted
    pub fn object(&self, number: u16) -> Result<Object> {
        ensure!(number < self.next, "object {number} is not written yet");
        ensure!(
            !self.classes.values().any(|class| *class == number),
            "number {number} is a class"
        );
        Ok(Object(number))
    }
}

/// An archive that grows at its end
#[derive(Debug, Clone)]
pub struct Archive {
    bytes: Vec<u8>,
    numbers: Numbers,
}

impl Archive {
    /// Continues the archive `bytes`
    pub fn new(bytes: Vec<u8>, numbers: Numbers) -> Self {
        Self { bytes, numbers }
    }

    /// Opens an object of `class`, which the archive names if it is new
    ///
    /// # Panics
    ///
    /// Panics if the archive holds more objects than short numbers can name, which takes thousands of features
    pub fn open(&mut self, class: &str) -> Object {
        if let Some(number) = self.numbers.classes.get(class).copied() {
            self.u16(CLASS_BIT | number);
        } else {
            let number = self.count();
            self.numbers.classes.insert(class.to_owned(), number);
            self.u16(NEW_CLASS);
            self.u16(1);
            self.u16(u16::try_from(class.len()).expect("class names are short"));
            self.bytes.extend(class.as_bytes());
        }
        Object(self.count())
    }

    fn count(&mut self) -> u16 {
        let number = self.numbers.next;
        assert!(
            number < LONG_FROM,
            "the archive holds more objects than its short numbers can name"
        );
        self.numbers.next += 1;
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
    ///
    /// # Panics
    ///
    /// Panics if the text has more than 254 units, where another length form starts
    pub fn text(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        let len = u8::try_from(units.len())
            .ok()
            .filter(|len| *len < 0xff)
            .expect("names are short");
        self.bytes.extend(TEXT_MARK);
        self.bytes.push(len);
        self.bytes
            .extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
    }

    /// Writes fixed bytes, given as hex with `*` for repeats: `ff*4 0*16 01`
    ///
    /// # Panics
    ///
    /// Panics if the pattern is not hex, which is a mistake in this crate
    pub fn raw(&mut self, pattern: &'static str) {
        for item in pattern.split_whitespace() {
            let (byte, times) = item.split_once('*').unwrap_or((item, "1"));
            let byte = u8::from_str_radix(byte, 16).expect("a pattern holds hex bytes");
            let times: usize = times.parse().expect("a pattern repeats a number of times");
            self.bytes.extend(std::iter::repeat_n(byte, times));
        }
    }

    /// The finished stream
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}
