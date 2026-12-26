//! The RSe database inside the compound file: segments, their record tables and the registry
//!
//! Each type reads a stream completely or fails, and writes back the bytes it was read from

pub mod bulk;
pub mod meta;
pub mod registry;

use std::io::{Read as _, Write as _};

use color_eyre::eyre::{Result, bail, ensure};
use flate2::{Compression, bufread::ZlibDecoder, write::ZlibEncoder};
use ruzstd::{
    decoding::StreamingDecoder,
    encoding::{CompressionLevel, compress_to_vec},
};

use crate::bytes::{Reader, Writer};

/// The revision, minor and major number of the program that saved something, with five bytes of unknown use
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(pub [u8; 8]);

impl Version {
    /// The number that selects the grammar of the records of a segment
    pub const fn major(self) -> u8 {
        self.0[2]
    }
}

/// How a body is packed, which a byte in front of it tells
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packing {
    /// One zlib member, in files of older releases
    Zlib,
    /// One Zstandard frame, in files of newer releases
    Zstd,
}

impl Packing {
    fn read(r: &mut Reader<'_>) -> Result<(Self, Vec<u8>)> {
        let packing = match r.u8()? {
            1 => Self::Zlib,
            2 => Self::Zstd,
            other => bail!("unknown compression method {other}"),
        };
        Ok((packing, packing.unpack(r.rest())?))
    }

    fn unpack(self, packed: &[u8]) -> Result<Vec<u8>> {
        let mut body = Vec::new();
        let rest = match self {
            Self::Zlib => {
                let mut decoder = ZlibDecoder::new(packed);
                decoder.read_to_end(&mut body)?;
                packed.len() - decoder.total_in() as usize
            }
            Self::Zstd => {
                let mut decoder = StreamingDecoder::new(packed)?;
                decoder.read_to_end(&mut body)?;
                decoder.into_inner().len()
            }
        };
        ensure!(rest == 0, "{rest} bytes follow the packed body");
        Ok(body)
    }

    fn write(self, w: &mut Writer, body: &[u8]) {
        match self {
            Self::Zlib => {
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
                let packed = encoder
                    .write_all(body)
                    .and_then(|()| encoder.finish())
                    .expect("writing to memory does not fail");
                w.u8(1).put(&packed);
            }
            Self::Zstd => {
                w.u8(2)
                    .put(&compress_to_vec(body, CompressionLevel::Fastest));
            }
        }
    }
}
