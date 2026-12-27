//! Field widths, line folding and escape sequences

use super::{ReadError as Error, Result};
use crate::adapters::parasolid::records::UNSET;
use feruscad_kernel::{V3, v3};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    Narrow,
    Wide,
    Modern,
    Embedded,
}

pub(super) struct Input<'a> {
    data: Cow<'a, [u8]>,
    at: usize,
    binary: bool,
    escapes: bool,
    pub layout: Layout,
    /// See [`Stream`](super::records::Stream)
    pub local_tolerances: usize,
}

impl<'a> Input<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<(Self, String)> {
        if bytes.len() > 32 * 1024 * 1024 {
            return Err(Error::Limit);
        }
        let mut bytes = bytes.trim_ascii_start();
        if bytes.starts_with(b"**") {
            let header = b"**END_OF_HEADER";
            let pos = bytes
                .windows(header.len())
                .position(|p| p == header)
                .ok_or(Error::Header)?;
            let line = &bytes[pos..];
            let end = line.iter().position(|&b| b == b'\n').ok_or(Error::Header)?;
            bytes = line[end + 1..].trim_ascii_start();
        }
        let data = if let Some(raw) = bytes.strip_prefix(b"PS\0\0") {
            Cow::Borrowed(raw)
        } else if let Some(raw) = bytes.strip_prefix(b"T") {
            let mut flat = Vec::with_capacity(raw.len());
            for line in raw.split(|&c| c == b'\n') {
                flat.extend_from_slice(line.trim_ascii_end());
            }
            Cow::Owned(flat)
        } else {
            return Err(Error::Header);
        };
        let mut s = Self {
            binary: matches!(data, Cow::Borrowed(_)),
            data,
            at: 0,
            escapes: false,
            layout: Layout::Narrow,
            local_tolerances: 0,
        };
        let n = s.short()? as usize;
        let version = s
            .take(n)?
            .strip_prefix(b": TRANSMIT FILE created by modeller version ")
            .ok_or(Error::Header)?;
        let version = std::str::from_utf8(version)
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or(Error::Header)?;
        s.escapes = version >= 1_201_000;
        let n = s.count()?;
        if n > 80 {
            return Err(Error::Header);
        }
        let schema = std::str::from_utf8(s.take(n)?)
            .map_err(|_| Error::Header)?
            .to_owned();
        let parts: Vec<_> = schema.split('_').collect();
        if parts
            .iter()
            .skip(1)
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(Error::Header);
        }
        s.layout = match parts.as_slice() {
            ["SCH", _, "12006"] => Layout::Narrow,
            ["SCH", _, "13006"] => Layout::Wide,
            ["SCH", _, "38101"] => Layout::Modern,
            ["SCH", _, _, "13006"] => {
                s.short()?;
                Layout::Embedded
            }
            _ => return Err(Error::Header),
        };
        if s.int()? != 0 {
            return Err(Error::Header);
        }
        Ok((s, schema))
    }

    pub fn bad(&self) -> Error {
        Error::Malformed(self.at)
    }
    pub fn done(&self) -> bool {
        self.at == self.data.len()
    }
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let start = self.at;
        if n > self.data.len() - start {
            return Err(self.bad());
        }
        self.at += n;
        Ok(&self.data[start..self.at])
    }
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("fixed width"))
    }
    pub fn raw(&mut self) -> Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }
    fn number<T: std::str::FromStr>(&mut self) -> Result<T> {
        let tail = &self.data[self.at..];
        let n = tail.iter().take(64).take_while(|&&b| b != b' ').count();
        if n == 64 {
            return Err(self.bad());
        }
        let v = std::str::from_utf8(&tail[..n])
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| self.bad())?;
        self.at += n + usize::from(n < tail.len());
        Ok(v)
    }
    pub fn short(&mut self) -> Result<u16> {
        if self.binary {
            Ok(u16::from_be_bytes(self.bytes()?))
        } else {
            self.number()
        }
    }
    pub fn byte(&mut self) -> Result<u8> {
        if self.binary {
            self.raw()
        } else {
            self.number()
        }
    }
    pub fn int(&mut self) -> Result<i32> {
        if self.binary {
            Ok(i32::from_be_bytes(self.bytes()?))
        } else {
            self.number()
        }
    }
    pub fn count(&mut self) -> Result<usize> {
        let n = self.int()?;
        if !(0..=1_000_000).contains(&n) {
            return Err(Error::Limit);
        }
        Ok(n as usize)
    }
    pub fn pointer(&mut self) -> Result<u32> {
        if !self.binary {
            return self.number();
        }
        let low = i32::from(i16::from_be_bytes(self.bytes()?));
        let high = if low < 0 {
            i32::from(i16::from_be_bytes(self.bytes()?))
        } else {
            0
        };
        if high < 0 || low == 0 || low == -32768 {
            return Err(self.bad());
        }
        Ok((high * 32767 + low.abs() - 1) as u32)
    }
    pub fn skip(&mut self, n: usize) -> Result<()> {
        for _ in 0..n {
            self.pointer()?;
        }
        Ok(())
    }
    pub fn logical(&mut self) -> Result<bool> {
        match (self.binary, self.raw()?) {
            (true, 0) | (false, b'F') => Ok(false),
            (true, 1) | (false, b'T') => Ok(true),
            _ => Err(self.bad()),
        }
    }
    pub fn sense(&mut self) -> Result<bool> {
        match self.raw()? {
            b'+' => Ok(true),
            b'-' => Ok(false),
            _ => Err(self.bad()),
        }
    }
    fn unset(&mut self) -> bool {
        if !self.binary && self.data.get(self.at) == Some(&b'?') {
            self.at += 1;
            true
        } else {
            false
        }
    }
    pub fn real(&mut self) -> Result<f64> {
        let x = if self.binary {
            f64::from_be_bytes(self.bytes()?)
        } else if self.unset() {
            UNSET
        } else {
            self.number()?
        };
        if !x.is_finite() {
            return Err(self.bad());
        }
        Ok(x)
    }
    pub fn vector(&mut self) -> Result<V3> {
        if self.unset() {
            return Ok(v3(UNSET, UNSET, UNSET));
        }
        Ok(v3(self.real()?, self.real()?, self.real()?))
    }
    pub fn interval(&mut self) -> Result<()> {
        if !self.unset() {
            self.real()?;
            self.real()?;
        }
        Ok(())
    }
    pub fn chars(&mut self, n: usize) -> Result<Vec<u8>> {
        if self.binary || !self.escapes {
            return Ok(self.take(n)?.to_vec());
        }
        let mut bytes = Vec::new();
        while bytes.len() < n {
            match self.raw()? {
                b'\\' => match self.raw()? {
                    b'9' if n - bytes.len() >= 9 => bytes.extend([b' '; 9]),
                    b'0' => bytes.push(0),
                    b'r' => bytes.push(b'\r'),
                    b'n' => bytes.push(b'\n'),
                    b'\\' => bytes.push(b'\\'),
                    _ => return Err(self.bad()),
                },
                c => bytes.push(c),
            }
        }
        Ok(bytes)
    }

    fn label(&mut self) -> Result<()> {
        let n = self.byte()? as usize;
        self.take(n)?;
        Ok(())
    }
    fn field(&mut self) -> Result<()> {
        self.label()?;
        let class = self.short()?;
        let count = self.pointer()?;
        if class == 0 {
            self.label()?;
        }
        if count == 1 {
            self.logical()?;
        }
        Ok(())
    }

    // accept only the record extensions handled by the decoder
    pub fn description(&mut self, kind: u16) -> Result<bool> {
        let count = self.byte()?;
        if count == 255 {
            return Ok(false);
        }
        let expected = match kind {
            41 => 3,
            38 => 12,
            10 => 21,
            12 => 36,
            19 => 9,
            70 => 11,
            74 => 4,
            80 => 7,
            100 => 10,
            176 => 6,
            204 => 2,
            _ => return Err(Error::Unsupported(kind)),
        };
        if count != expected {
            return Err(self.bad());
        }
        if matches!(kind, 176 | 204) {
            self.label()?;
            self.label()?;
            for _ in 0..count {
                self.field()?;
            }
        } else {
            let mut fields = 0u8;
            loop {
                match self.raw()? {
                    b'C' => fields += 1,
                    b'D' => (),
                    b'I' | b'A' => {
                        self.field()?;
                        fields += 1;
                    }
                    b'Z' if fields == count => break,
                    _ => return Err(self.bad()),
                }
                if fields > count {
                    return Err(self.bad());
                }
            }
        }
        Ok(true)
    }
}
