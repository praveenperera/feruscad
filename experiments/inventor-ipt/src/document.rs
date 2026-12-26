//! The compound file around the database, and the segments in it

use std::io::{Cursor, Read as _, Write as _};

use cfb::CompoundFile;
use color_eyre::eyre::{Context as _, Result, ensure};
use uuid::Uuid;

use crate::rse::{bulk::Bulk, meta::Meta, registry::Registry};

/// One entry of the compound file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Path from the root, which is `/`
    pub path: String,
    /// Class that a storage is marked with
    pub class: [u8; 16],
    /// Content of a stream, and nothing for a storage
    pub content: Option<Vec<u8>>,
}

/// A compound file in memory
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    /// All entries, each storage before what it holds
    pub items: Vec<Item>,
}

/// A segment with both of its streams
#[derive(Clone, Debug)]
pub struct Segment {
    /// What follows the letter in the names of both streams
    pub token: String,
    /// Family from the registry
    pub kind: String,
    /// Tables
    pub meta: Meta,
    /// Records
    pub bulk: Bulk,
}

const STORAGE: &str = "/RSeStorage";

impl Container {
    /// Reads a file
    pub fn read(file: &[u8]) -> Result<Self> {
        let mut file = CompoundFile::open(Cursor::new(file)).context("not a compound file")?;
        let entries: Vec<_> = file
            .walk()
            .map(|entry| {
                (
                    entry.path().to_string_lossy().into_owned(),
                    *entry.clsid().as_bytes(),
                    entry.is_stream(),
                )
            })
            .collect();
        let items = entries
            .into_iter()
            .map(|(path, class, is_stream)| {
                let content = is_stream
                    .then(|| {
                        let mut content = Vec::new();
                        file.open_stream(&path)?
                            .read_to_end(&mut content)
                            .map(|_| content)
                    })
                    .transpose()?;
                Ok(Item {
                    path,
                    class,
                    content,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self { items })
    }

    /// Writes a file of version 3, which is the one that Inventor uses
    pub fn write(&self) -> Result<Vec<u8>> {
        let mut file =
            CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))?;
        for Item {
            path,
            class,
            content,
        } in &self.items
        {
            if let Some(content) = content {
                file.create_new_stream(path)?.write_all(content)?;
                continue;
            }
            if path != "/" {
                file.create_storage(path)?;
            }
            file.set_storage_clsid(path, Uuid::from_bytes(*class))?;
        }
        file.flush()?;
        Ok(file.into_inner().into_inner())
    }

    /// Content of a stream
    pub fn stream(&self, path: &str) -> Option<&[u8]> {
        self.items
            .iter()
            .find(|item| item.path == path)?
            .content
            .as_deref()
    }

    /// The registry of all segments
    pub fn registry(&self) -> Result<Registry> {
        let stream = self.stream(&format!("{STORAGE}/RSeSegInfo"));
        Registry::read(
            stream.ok_or_else(|| color_eyre::eyre::eyre!("there is no segment registry"))?,
        )
    }

    /// All segments that the registry names, each with both of its streams
    pub fn segments(&self) -> Result<Vec<Segment>> {
        let registry = self.registry()?;
        let prefix = format!("{STORAGE}/M");
        self.items
            .iter()
            .filter_map(|item| Some((item.path.strip_prefix(&prefix)?, item.content.as_deref()?)))
            .map(|(token, stream)| {
                let meta = Meta::read(stream).with_context(|| format!("metadata of {token}"))?;
                let entry = registry
                    .entries
                    .iter()
                    .find(|entry| entry.segment == meta.segment);
                let entry = entry
                    .ok_or_else(|| color_eyre::eyre::eyre!("{token} is not in the registry"))?;
                ensure!(
                    entry.version == meta.version(),
                    "the versions of {token} differ"
                );
                let bulk = self.stream(&format!("{STORAGE}/B{token}"));
                let bulk = bulk.ok_or_else(|| color_eyre::eyre::eyre!("{token} has no records"))?;
                let bulk =
                    Bulk::read(bulk, &meta).with_context(|| format!("records of {token}"))?;
                Ok(Segment {
                    token: token.into(),
                    kind: String::from_utf16_lossy(&entry.kind),
                    meta,
                    bulk,
                })
            })
            .collect()
    }

    /// The same file with this segment in the place of the one with its token
    pub fn with_segment(mut self, segment: &Segment) -> Self {
        for (letter, content) in [('M', segment.meta.write()), ('B', segment.bulk.write())] {
            let path = format!("{STORAGE}/{letter}{}", segment.token);
            if let Some(item) = self.items.iter_mut().find(|item| item.path == path) {
                item.content = Some(content);
            }
        }
        self
    }
}
