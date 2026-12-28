//! Logical stream accounting is independent of physical sector ownership

use crate::Refusal;
use cfb::CompoundFile;
use eyre::{OptionExt, Result, ensure};
use feruscad_kernel::check_budget;
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read, Seek, SeekFrom},
};

pub(super) const TREE: &str = "swxmlcontents/compinstancetree";
pub(super) const FEATURES: &str = "swxmlcontents/features";
pub(super) const KEYWORDS: &str = "swxmlcontents/keywords";

pub(super) struct Allowance(usize);

impl Allowance {
    pub fn new(limit: usize) -> Self {
        Self(limit.min(128 << 20))
    }

    fn charge(&mut self, n: usize) -> Result<()> {
        self.0 = self.0.checked_sub(n).ok_or(Refusal::LimitExceeded)?;
        Ok(())
    }

    pub fn inflate(&mut self, data: &[u8], zlib: bool, out: &mut Vec<u8>) -> Result<()> {
        let mut decoder = Decompress::new(zlib);
        let mut buffer = [0; 16384];
        loop {
            check_budget()?;
            let start = decoder.total_in() as usize;
            let before = decoder.total_out();
            let status = decoder.decompress(&data[start..], &mut buffer, FlushDecompress::None)?;
            let n = (decoder.total_out() - before) as usize;
            self.charge(n)?;
            out.extend_from_slice(&buffer[..n]);
            if status == Status::StreamEnd {
                ensure!(
                    decoder.total_in() as usize == data.len(),
                    "trailing compressed data"
                );
                return Ok(());
            }
            ensure!(
                n != 0 || decoder.total_in() as usize > start,
                "truncated compressed data"
            );
        }
    }
}

pub(super) fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (bytes, rest) = data
        .split_at_checked(n)
        .ok_or_eyre("short SOLIDWORKS record")?;
    *data = rest;
    Ok(bytes)
}

pub(super) fn length(data: &mut &[u8]) -> Result<usize> {
    Ok(u32::from_le_bytes(take(data, 4)?.try_into()?) as usize)
}

struct Member<'a> {
    data: &'a [u8],
    size: usize,
    crc: u32,
}

enum Source<'a> {
    Compound(CompoundFile<Sectors<'a>>),
    Archive(BTreeMap<String, Member<'a>>),
}

// the CFB reader also walks allocation and directory chains before
// opening a logical stream. Keep that work cancellable
struct Sectors<'a> {
    cursor: Cursor<&'a [u8]>,
    read: usize,
}

impl Read for Sectors<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read >= 16384 {
            check_budget().map_err(io::Error::other)?;
            self.read = 0;
        }
        let n = self.cursor.read(buf)?;
        self.read += n;
        Ok(n)
    }
}

impl Seek for Sectors<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(pos)
    }
}

pub(crate) struct Storage<'a> {
    source: Source<'a>,
    pub(super) names: Vec<String>,
}

impl<'a> Storage<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Option<Self>> {
        check_budget()?;
        if bytes.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
            ensure!(bytes.len().is_multiple_of(512), "short compound sector");
            let file = CompoundFile::open_strict(Sectors {
                cursor: Cursor::new(bytes),
                read: 0,
            })?;
            let sector = match file.version() {
                cfb::Version::V3 => 512,
                cfb::Version::V4 => 4096,
            };
            ensure!(bytes.len().is_multiple_of(sector), "truncated sector");
            let mut names = Vec::new();
            for folder in ["contents", "swxmlcontents"] {
                if !file.is_storage(folder) {
                    continue;
                }
                for entry in file.read_storage(folder)? {
                    check_budget()?;
                    ensure!(names.len() < 16384, Refusal::LimitExceeded);
                    if entry.is_stream() {
                        names.push(format!("{folder}/{}", entry.name().to_ascii_lowercase()));
                    }
                }
            }
            Ok(Some(Self {
                source: Source::Compound(file),
                names,
            }))
        } else if bytes.get(4..8) == Some(&[0, 0, 0, 4]) {
            let entries = directory(bytes)?;
            let names = entries.keys().cloned().collect();
            Ok(Some(Self {
                source: Source::Archive(entries),
                names,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn has(&self, path: &str) -> bool {
        self.names.iter().any(|s| s == path)
    }

    pub fn read(&mut self, path: &str, allowance: &mut Allowance) -> Result<Vec<u8>> {
        check_budget()?;
        let mut out = Vec::new();
        match &mut self.source {
            Source::Compound(file) => {
                let mut stream = file.open_stream(path)?;
                let size = usize::try_from(stream.len()).map_err(|_| Refusal::LimitExceeded)?;
                allowance.charge(size)?;
                let mut buf = [0; 16384];
                while out.len() < size {
                    check_budget()?;
                    let n = stream.read(&mut buf)?;
                    ensure!(n != 0 && n <= size - out.len(), "short compound stream");
                    out.extend_from_slice(&buf[..n]);
                }
            }
            Source::Archive(entries) => {
                let member = entries.get(path).ok_or_eyre("missing archive member")?;
                allowance.charge(member.data.len())?;
                allowance.inflate(member.data, false, &mut out)?;
                let mut crc = Crc::new();
                crc.update(&out);
                ensure!(
                    out.len() == member.size && crc.sum() == member.crc,
                    "bad archive size or checksum"
                );
            }
        }
        Ok(out)
    }
}

const MARKER: &[u8] = &[20, 0, 6, 0, 8, 0];

// version 4 uses ZIP offsets relative to byte eight, substituted signatures,
// nibble-swapped names and cache copies outside the central directory
fn directory(bytes: &[u8]) -> Result<BTreeMap<String, Member<'_>>> {
    let data = &bytes[8..];
    let mut found = None;
    for (at, h) in data.windows(22).enumerate() {
        if at.is_multiple_of(16384) {
            check_budget()?;
        }
        if h[4..8] != [0; 4] || h[8..10] != h[10..12] || h[20..] != [0; 2] {
            continue;
        }
        let count = u16::from_le_bytes(h[8..10].try_into()?) as usize;
        if count == 0 {
            continue;
        }
        let mut fields = &h[12..];
        let size = length(&mut fields)?;
        let start = length(&mut fields)?;
        if start.checked_add(size) == Some(at)
            && size >= 46 * count
            && data[start + 6..].starts_with(MARKER)
        {
            ensure!(
                found.replace((start, at, count)).is_none(),
                "ambiguous archive directory"
            );
        }
    }
    let (start, at, count) = found.ok_or_eyre("missing archive directory")?;
    ensure!(count <= 16384, Refusal::LimitExceeded);
    let mut directory = &data[start..at];
    let mut entries = BTreeMap::new();
    let mut ranges = Vec::new();
    for _ in 0..count {
        check_budget()?;
        let header = take(&mut directory, 46)?;
        ensure!(
            header[6..].starts_with(MARKER) && header[30..36] == [0; 6],
            "invalid archive header"
        );
        let mut fields = &header[16..];
        let crc = length(&mut fields)? as u32;
        let packed = length(&mut fields)?;
        let size = length(&mut fields)?;
        let len = length(&mut fields)?;
        ensure!((1..=1024).contains(&len), "invalid archive name length");
        let name = take(&mut directory, len)?;
        let offset = length(&mut &header[42..])?;
        let mut local = data[..start]
            .get(offset..)
            .ok_or_eyre("bad archive offset")?;
        take(&mut local, 4)?;
        ensure!(
            take(&mut local, 26)? == &header[6..32] && take(&mut local, len)? == name,
            "mismatched archive entry"
        );
        let data = take(&mut local, packed)?;
        ranges.push((offset, start - local.len()));
        let name = String::from_utf8(
            name.iter()
                .map(|c| c.rotate_left(4).to_ascii_lowercase())
                .collect(),
        )?;
        ensure!(
            entries.insert(name, Member { data, size, crc }).is_none(),
            "duplicate archive member"
        );
    }
    ranges.sort_unstable();
    ensure!(
        ranges.windows(2).all(|w| w[0].1 <= w[1].0),
        "overlapping archive entries"
    );
    // cache padding can follow the last directory entry
    ensure!(
        !directory.get(6..).is_some_and(|s| s.starts_with(MARKER)),
        "excess archive entries"
    );
    Ok(entries)
}
