//! Little-endian reading and writing of the primitive values that every stream is made of

use std::fmt::Write as _;

use eyre::{Result, bail, ensure};
use uuid::Uuid;

/// A 16-byte class or object identifier, kept in stored order
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub [u8; 16]);

impl Id {
    /// Reads the 32 hex digits of a stored identifier
    pub const fn hex(text: &str) -> Self {
        let text = text.as_bytes();
        assert!(text.len() == 32, "an identifier has 32 hex digits");
        let mut id = [0; 16];
        let mut at = 0;
        while at < 16 {
            id[at] = nibble(text[at * 2]) << 4 | nibble(text[at * 2 + 1]);
            at += 1;
        }
        Self(id)
    }

    /// The identifier that a compound file shows for these stored bytes. Its first three fields are little-endian, so
    /// the bytes must never be taken as they are
    pub const fn to_uuid(self) -> Uuid {
        Uuid::from_bytes_le(self.0)
    }

    /// The bytes that a compound file stores for an identifier
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid.to_bytes_le())
    }
}

const fn nibble(digit: u8) -> u8 {
    match digit {
        b'0'..=b'9' => digit - b'0',
        b'a'..=b'f' => digit - b'a' + 10,
        _ => panic!("not a lower-case hex digit"),
    }
}

impl std::fmt::Debug for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

/// Bytes as lower-case hex digits
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Reads values one after the other and never past the end
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// Starts at the first byte
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// Offset of the next byte
    pub const fn position(&self) -> usize {
        self.at
    }

    /// The next `len` bytes
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let Some(end) = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
        else {
            bail!(
                "{len} bytes at {} go past the end at {}",
                self.at,
                self.bytes.len()
            );
        };
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    /// All bytes that are left
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = &self.bytes[self.at..];
        self.at = self.bytes.len();
        rest
    }

    /// A fixed number of bytes
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into()?)
    }

    /// An identifier
    pub fn id(&mut self) -> Result<Id> {
        self.array().map(Id)
    }

    /// One byte
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    /// Two bytes
    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    /// Four bytes
    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    /// Four bytes that count or measure something later in the stream
    pub fn count(&mut self) -> Result<usize> {
        Ok(self.u32()? as usize)
    }

    /// A counted UTF-16 text, kept as code units since names may hold unpaired surrogates
    pub fn utf16(&mut self) -> Result<Vec<u16>> {
        let count = self.count()?;
        Ok(self
            .take(count * 2)?
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect())
    }

    /// Fails unless every byte was read
    pub fn finish(self) -> Result<()> {
        let left = self.bytes.len() - self.at;
        ensure!(left == 0, "{left} bytes are left at {}", self.at);
        Ok(())
    }
}

/// Appends values to a growing stream
#[derive(Default)]
pub struct Writer(Vec<u8>);

impl Writer {
    /// Leave room for an identifier derived from the completed records
    pub fn reserve_id(&mut self) -> std::ops::Range<usize> {
        let start = self.0.len();
        self.put(&[0; 16]);
        start..self.0.len()
    }

    /// Appends bytes as they are
    pub fn put(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// One byte
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.put(&[value])
    }

    /// Two bytes
    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.put(&value.to_le_bytes())
    }

    /// Four bytes
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.put(&value.to_le_bytes())
    }

    /// Four bytes with a sign
    pub fn i32(&mut self, value: i32) -> &mut Self {
        self.put(&value.to_le_bytes())
    }

    /// Eight bytes of a float
    pub fn f64(&mut self, value: f64) -> &mut Self {
        self.put(&value.to_le_bytes())
    }

    /// The count or the size of something in memory
    pub fn len(&mut self, value: usize) -> &mut Self {
        self.u32(u32::try_from(value).expect("a segment is far smaller than 4 GiB"))
    }

    /// A counted UTF-16 text
    pub fn utf16(&mut self, text: &[u16]) -> &mut Self {
        self.len(text.len());
        for unit in text {
            self.u16(*unit);
        }
        self
    }

    /// A counted UTF-16 text from a Rust string
    pub fn text(&mut self, text: &str) -> &mut Self {
        self.utf16(&text.encode_utf16().collect::<Vec<_>>())
    }

    /// The finished stream
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}
