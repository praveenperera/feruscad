//! Little-endian numbers, texts and references

use eyre::{OptionExt, Result, bail};

/// Reads values from the front of some bytes
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// Starts at the first byte
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    /// Starts at a byte further on
    pub fn at(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    /// Where the next value starts
    pub fn position(&self) -> usize {
        self.at
    }

    /// How many bytes are left
    pub fn left(&self) -> usize {
        self.bytes.len().saturating_sub(self.at)
    }

    /// The next bytes
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(count);
        let taken = end.and_then(|end| self.bytes.get(self.at..end));
        let taken = taken.ok_or_eyre("the bytes end too early")?;
        self.at += count;
        Ok(taken)
    }

    /// All bytes that are left
    pub fn rest(&mut self) -> &'a [u8] {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        self.at = self.bytes.len();
        rest
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into()?)
    }

    /// One byte
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    /// Four bytes
    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// Eight bytes
    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// Eight bytes with a sign
    pub fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    /// A number with a fraction
    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    /// A count of things that take at least `least` bytes each, so that a false count is found here
    pub fn count(&mut self, least: usize) -> Result<usize> {
        let count = self.u32()? as usize;
        if count.saturating_mul(least) > self.left() {
            bail!("{count} entries do not fit into {} bytes", self.left());
        }
        Ok(count)
    }

    /// An ASCII text after its length
    pub fn ascii(&mut self) -> Result<String> {
        let count = self.count(1)?;
        let text = std::str::from_utf8(self.take(count)?)?;
        if !text.is_ascii() {
            bail!("{text:?} is not ASCII");
        }
        Ok(text.to_owned())
    }

    /// A UTF-16 text after its number of units
    pub fn utf16(&mut self) -> Result<String> {
        let count = self.count(2)?;
        let units = self.take(2 * count)?.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|&u| u16::from_le_bytes(u)).collect();
        Ok(String::from_utf16(&units)?)
    }

    /// A plain reference inside one segment, or nothing for a null one
    pub fn reference(&mut self) -> Result<Option<u64>> {
        match self.u8()? {
            0 => Ok(None),
            1 => {
                let id = self.u64()?;
                if self.take(2)? != [0, 0] {
                    bail!("the reference to {id} is not a plain one");
                }
                Ok(Some(id))
            }
            other => bail!("{other} starts no reference"),
        }
    }
}

/// Writes values at the end of some bytes
#[derive(Clone, Debug, Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    /// Bytes as they are
    pub fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// So many zero bytes
    pub fn zeros(&mut self, count: usize) -> &mut Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }

    /// One byte
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.raw(&[value])
    }

    /// Four bytes
    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.raw(&value.to_le_bytes())
    }

    /// Eight bytes
    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.raw(&value.to_le_bytes())
    }

    /// Eight bytes with a sign
    pub fn i64(&mut self, value: i64) -> &mut Self {
        self.raw(&value.to_le_bytes())
    }

    /// A number with a fraction
    pub fn f64(&mut self, value: f64) -> &mut Self {
        self.raw(&value.to_le_bytes())
    }

    /// The number of things that follow
    pub fn count(&mut self, count: usize) -> Result<&mut Self> {
        Ok(self.u32(u32::try_from(count)?))
    }

    /// An ASCII text after its length
    pub fn ascii(&mut self, text: &str) -> Result<&mut Self> {
        Ok(self.count(text.len())?.raw(text.as_bytes()))
    }

    /// A UTF-16 text after its number of units
    pub fn utf16(&mut self, text: &str) -> Result<&mut Self> {
        self.count(text.encode_utf16().count())?;
        for unit in text.encode_utf16() {
            self.raw(&unit.to_le_bytes());
        }
        Ok(self)
    }

    /// A plain reference inside one segment
    pub fn reference(&mut self, id: u64) -> &mut Self {
        self.u8(1).u64(id).zeros(2)
    }

    /// The reference to nothing
    pub fn null(&mut self) -> &mut Self {
        self.u8(0)
    }
}
