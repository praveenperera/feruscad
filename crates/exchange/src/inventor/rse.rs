//! The RSe database inside the compound file: segments, their record tables and the registry
//!
//! Each type reads a stream completely or fails, and writes back the bytes it was read from

pub mod bulk;
pub mod meta;
pub mod registry;

use std::io::{Read as _, Write as _};

use eyre::{Result, ensure};
use flate2::{Compression, bufread::ZlibDecoder, write::ZlibEncoder};

use super::bytes::{Reader, Writer};

/// The revision, minor and major number of the program that saved something, with five bytes of unknown use
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(pub [u8; 8]);

impl Version {
    /// The number that selects the grammar of the records of a segment
    pub const fn major(self) -> u8 {
        self.0[2]
    }
}

// readback expects the single zlib member emitted by this writer
fn unpack(r: &mut Reader<'_>) -> Result<Vec<u8>> {
    ensure!(r.u8()? == 1, "expected zlib compression");
    let packed = r.rest();
    let mut decoder = ZlibDecoder::new(packed);
    let mut body = Vec::new();
    decoder.read_to_end(&mut body)?;
    ensure!(
        decoder.total_in() as usize == packed.len(),
        "bytes follow the packed body"
    );
    Ok(body)
}

fn pack(w: &mut Writer, body: &[u8]) {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    let packed = encoder
        .write_all(body)
        .and_then(|()| encoder.finish())
        .expect("writing to memory does not fail");
    w.u8(1).put(&packed);
}
