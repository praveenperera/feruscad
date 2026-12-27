//! How much of an archive is read

/// How large an archive and what is in it may be
///
/// A project beyond them is neither saved nor opened, so what was saved can always be opened again
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Most bytes of the archive itself
    pub archive_bytes: u64,
    /// Most bytes of all entries together after unpacking
    pub unpacked_bytes: u64,
    /// Most bytes of one entry after unpacking
    pub entry_bytes: u64,
    /// Most bytes of an entry with JSON, which takes several times as much memory once it is read
    pub json_bytes: u64,
    /// Most entries, with those of folders
    pub entries: usize,
    /// How many times larger than in the archive an entry may get. Entries up to
    /// [`FREE_BYTES`](Self::FREE_BYTES) may grow more
    pub growth: u64,
}

impl Limits {
    /// Entries up to this size can get any number of times larger, as they cannot fill the memory
    pub const FREE_BYTES: u64 = 1 << 20;

    /// 512 MiB for the archive and for an entry, 1 GiB for all of them, 32 MiB of JSON, 4096 entries
    /// that get up to 200 times larger
    pub const STANDARD: Self = Self {
        archive_bytes: 512 << 20,
        unpacked_bytes: 1 << 30,
        entry_bytes: 512 << 20,
        json_bytes: 32 << 20,
        entries: 4096,
        growth: 200,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::STANDARD
    }
}
