//! The outer file: a ZIP archive with changed signatures, names with swapped nibbles and padding between the records
//!
//! The layout is described by the cadmpeg project in `docs/formats/sldprt.md` (CC-BY-4.0) and was checked here against
//! real files

use std::io::{Read, Write};

use eyre::{Result, bail, ensure, eyre};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

/// Version needed 2.0, flags 6, method deflate: the same in every local and central record
const MARKER: [u8; 6] = [0x14, 0, 6, 0, 8, 0];
const LOCAL_LEN: usize = 30;
const CENTRAL_LEN: usize = 46;
const ROOT_LEN: usize = 22;
/// Offsets inside the archive count from here
const ORIGIN: usize = 8;

/// The three signatures of one file, in place of the `PK` signatures of ZIP
///
/// They belong to the file id. The rule between them isn't known, so a new file can only take over all four together
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    file_id: [u8; 4],
    local: [u8; 4],
    central: [u8; 4],
    root: [u8; 4],
}

/// One named stream
#[derive(Debug, Clone, PartialEq, Eq)]
struct Member {
    name: String,
    /// The bytes before this member that belong to no record
    padding: Vec<u8>,
    time_date: [u8; 4],
    internal: u16,
    data: Vec<u8>,
}

/// What to do with the padding of the file that a container was read from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Padding {
    /// Repeat it, as in every file that SOLIDWORKS saves
    Keep,
    /// Leave it out, which gives the plainest archive that the layout allows
    Drop,
}

/// A part or assembly file as its streams
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    identity: Identity,
    members: Vec<Member>,
    /// Bytes between the last member and the central directory
    before_directory: Vec<u8>,
    /// Bytes between the directory and its root, and after the root
    around_root: (Vec<u8>, Vec<u8>),
}

fn u16_at(bytes: &[u8], at: usize) -> Result<u16> {
    let word = bytes
        .get(at..at + 2)
        .ok_or_else(|| eyre!("the file ends at {at}"))?;
    Ok(u16::from_le_bytes(word.try_into()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(four(bytes, at)?))
}

fn four(bytes: &[u8], at: usize) -> Result<[u8; 4]> {
    let word = bytes
        .get(at..at + 4)
        .ok_or_else(|| eyre!("the file ends at {at}"))?;
    Ok(word.try_into()?)
}

fn swap_nibbles(name: &[u8]) -> Vec<u8> {
    name.iter().map(|byte| byte.rotate_left(4)).collect()
}

struct Found {
    at: usize,
    end: usize,
    member: Member,
}

/// The member whose marker stands at `marker`, if all its checks pass
fn member_at(bytes: &[u8], marker: usize, from: usize) -> Option<Found> {
    let at = marker.checked_sub(4).filter(|at| *at >= from)?;
    let packed = usize::try_from(u32_at(bytes, at + 18).ok()?).ok()?;
    let plain = usize::try_from(u32_at(bytes, at + 22).ok()?).ok()?;
    let name_len = usize::from(u16_at(bytes, at + 26).ok()?);
    if name_len == 0 || u16_at(bytes, at + 28).ok()? != 0 {
        return None;
    }
    let start = at + LOCAL_LEN + name_len;
    let end = start.checked_add(packed)?;
    let name = String::from_utf8(swap_nibbles(bytes.get(at + LOCAL_LEN..start)?)).ok()?;
    let mut decoder = DeflateDecoder::new(bytes.get(start..end)?);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data).ok()?;
    let whole = usize::try_from(decoder.total_in()).ok()? == packed && data.len() == plain;
    if !whole || crc32fast::hash(&data) != u32_at(bytes, at + 14).ok()? {
        return None;
    }
    let member = Member {
        name,
        padding: bytes[from..at].to_vec(),
        time_date: four(bytes, at + 10).ok()?,
        internal: 0,
        data,
    };
    Some(Found { at, end, member })
}

impl Container {
    /// Reads a file of SOLIDWORKS 2015 or later
    pub fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.get(4..8) == Some(&[0, 0, 0, 4]),
            "not a SOLIDWORKS file of 2015 or later"
        );
        let mut members: Vec<Member> = Vec::new();
        let mut local = None;
        let mut end = ORIGIN;
        let mut from = ORIGIN;
        while let Some(step) = bytes[from..]
            .windows(MARKER.len())
            .position(|window| window == MARKER)
        {
            from += step + 1;
            let Some(found) = member_at(bytes, from - 1, end) else {
                continue;
            };
            let token = four(bytes, found.at)?;
            ensure!(
                *local.get_or_insert(token) == token,
                "the members have different signatures"
            );
            members.push(found.member);
            end = found.end;
            from = end;
        }
        let local = local.ok_or_else(|| eyre!("the file holds no streams"))?;
        let count = u16::try_from(members.len())?;

        // padding records look like the root, but only the real one gives the place of the directory
        let root = (end..=bytes.len().saturating_sub(ROOT_LEN))
            .rev()
            .find(|at| is_root(bytes, *at, end, count))
            .ok_or_else(|| eyre!("the file has no directory root"))?;
        let directory = usize::try_from(u32_at(bytes, root + 16)?)? + ORIGIN;
        let central = four(bytes, directory)?;
        let mut at = directory;
        for member in &mut members {
            ensure!(
                four(bytes, at)? == central,
                "the directory has different signatures"
            );
            let name_len = usize::from(u16_at(bytes, at + 28)?);
            let name = bytes.get(at + CENTRAL_LEN..at + CENTRAL_LEN + name_len);
            let name = name.ok_or_else(|| eyre!("the directory ends early"))?;
            ensure!(
                swap_nibbles(name) == member.name.as_bytes(),
                "the directory has another order"
            );
            member.internal = u16_at(bytes, at + 36)?;
            at += CENTRAL_LEN + name_len;
        }
        Ok(Self {
            identity: Identity {
                file_id: four(bytes, 0)?,
                local,
                central,
                root: four(bytes, root)?,
            },
            members,
            before_directory: bytes[end..directory].to_vec(),
            around_root: (bytes[at..root].to_vec(), bytes[root + ROOT_LEN..].to_vec()),
        })
    }

    /// The names of the streams in file order
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(|member| member.name.as_str())
    }

    /// The bytes of the stream `name`
    pub fn stream(&self, name: &str) -> Result<&[u8]> {
        let member = self.members.iter().find(|member| member.name == name);
        Ok(&member
            .ok_or_else(|| eyre!("the file has no stream {name}"))?
            .data)
    }

    /// Replaces the bytes of the stream `name`, which must exist
    pub fn replace(&mut self, name: &str, data: Vec<u8>) -> Result<()> {
        let member = self.members.iter_mut().find(|member| member.name == name);
        member
            .ok_or_else(|| eyre!("the file has no stream {name}"))?
            .data = data;
        Ok(())
    }

    /// Removes the stream `name`, which must exist
    pub fn remove(&mut self, name: &str) -> Result<()> {
        let Some(at) = self.members.iter().position(|member| member.name == name) else {
            bail!("the file has no stream {name}")
        };
        self.members.remove(at);
        Ok(())
    }

    /// The bytes of the file
    pub fn write(&self, padding: Padding) -> Result<Vec<u8>> {
        let kept = |bytes: &[u8]| {
            if padding == Padding::Keep {
                bytes.to_vec()
            } else {
                Vec::new()
            }
        };
        let mut out = self.identity.file_id.to_vec();
        out.extend([0, 0, 0, 4]);
        let mut directory = Vec::new();
        for member in &self.members {
            out.extend(kept(&member.padding));
            let offset = u32::try_from(out.len() - ORIGIN)?;
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&member.data)?;
            let packed = encoder.finish()?;
            let name = swap_nibbles(member.name.as_bytes());

            let mut fields = MARKER.to_vec();
            fields.extend(member.time_date);
            fields.extend(crc32fast::hash(&member.data).to_le_bytes());
            fields.extend(u32::try_from(packed.len())?.to_le_bytes());
            fields.extend(u32::try_from(member.data.len())?.to_le_bytes());
            fields.extend(u16::try_from(name.len())?.to_le_bytes());
            fields.extend([0; 2]);

            out.extend(self.identity.local);
            out.extend(&fields);
            out.extend(&name);
            out.extend(&packed);

            directory.extend(self.identity.central);
            directory.extend([0; 2]);
            directory.extend(&fields);
            directory.extend([0; 4]);
            directory.extend(member.internal.to_le_bytes());
            directory.extend([0; 4]);
            directory.extend(offset.to_le_bytes());
            directory.extend(&name);
        }
        out.extend(kept(&self.before_directory));
        let start = u32::try_from(out.len() - ORIGIN)?;
        directory.extend(kept(&self.around_root.0));
        let count = u16::try_from(self.members.len())?;
        out.extend(&directory);
        out.extend(self.identity.root);
        out.extend([0; 4]);
        out.extend(count.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(u32::try_from(directory.len())?.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0; 2]);
        out.extend(kept(&self.around_root.1));
        Ok(out)
    }
}

fn is_root(bytes: &[u8], at: usize, end: usize, count: u16) -> bool {
    let field = |offset| u16_at(bytes, at + offset).ok();
    let directory = u32_at(bytes, at + 16)
        .ok()
        .and_then(|offset| usize::try_from(offset).ok());
    let size = u32_at(bytes, at + 12)
        .ok()
        .and_then(|size| usize::try_from(size).ok());
    let place = directory
        .and_then(|offset| offset.checked_add(ORIGIN))
        .filter(|start| *start >= end);
    let zeros = [4, 6, 20].iter().all(|offset| field(*offset) == Some(0));
    zeros
        && field(8) == Some(count)
        && field(10) == Some(count)
        && place
            .zip(size)
            .is_some_and(|(start, size)| start.checked_add(size) == Some(at))
}
