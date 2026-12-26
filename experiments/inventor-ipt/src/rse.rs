//! The RSe database inside the compound file: segments, their record tables and the registry
//!
//! Each type reads a stream completely or fails, and writes back the bytes it was read from

pub mod bulk;
pub mod meta;
pub mod registry;

use std::io::{Read as _, Write as _};

use color_eyre::eyre::{Result, bail, ensure};
use flate2::{Compression, bufread::ZlibDecoder, write::ZlibEncoder};

/// The revision, minor and major number of the program that saved something, with five bytes of unknown use
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(pub [u8; 8]);

impl Version {
    /// The number that selects the grammar of the records of a segment
    pub const fn major(self) -> u8 {
        self.0[2]
    }
}

fn inflate(method: u8, packed: &[u8]) -> Result<Vec<u8>> {
    match method {
        1 => {
            let mut decoder = ZlibDecoder::new(packed);
            let mut body = Vec::new();
            decoder.read_to_end(&mut body)?;
            ensure!(
                decoder.total_in() == packed.len() as u64,
                "bytes follow the zlib member"
            );
            Ok(body)
        }
        2 => bail!("Zstandard bodies are not part of this trial"),
        _ => bail!("unknown compression method {method}"),
    }
}

fn deflate(body: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(body)
        .and_then(|()| encoder.finish())
        .expect("writing to memory does not fail")
}
