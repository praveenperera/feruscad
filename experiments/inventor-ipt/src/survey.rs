//! How much of a real file is understood, and whether it can be built again from its parts

use std::{collections::BTreeSet, fmt};

use color_eyre::eyre::{Result, ensure};

use crate::{bytes::Id, document::Container};

/// Counts for one segment
#[derive(Debug)]
pub struct SegmentCount {
    kind: String,
    version: u8,
    records: usize,
    classes: usize,
    bytes: usize,
    known_records: usize,
    known_bytes: usize,
}

/// The answer for one file, which exists only if every byte came back
#[derive(Debug)]
pub struct Report {
    segments: Vec<SegmentCount>,
}

/// Takes a file apart and builds it again. Fails if any stream then holds other bytes after unpacking
pub fn survey(file: &[u8]) -> Result<Report> {
    let container = Container::read(file)?;
    let segments = container.segments()?;
    let built = segments
        .iter()
        .fold(container.clone(), |container, segment| {
            container.with_segment(segment)
        });
    let again = Container::read(&built.write()?)?;
    for (before, after) in segments.iter().zip(again.segments()?) {
        ensure!(
            before.meta == after.meta && before.bulk == after.bulk,
            "{} came back different",
            before.token
        );
    }
    let packed = |path: &str| {
        segments
            .iter()
            .any(|segment| path.ends_with(&segment.token))
    };
    for item in container.items.iter().filter(|item| !packed(&item.path)) {
        ensure!(
            again.items.contains(item),
            "{} came back different",
            item.path
        );
    }
    let segments = segments
        .into_iter()
        .map(|segment| {
            let known = |id: &Id| KNOWN.iter().any(|known| known == id);
            let records = &segment.bulk.records;
            let bytes = |known_only: bool| {
                records
                    .iter()
                    .filter(|r| !known_only || known(&r.id))
                    .map(|r| r.payload.len())
                    .sum()
            };
            SegmentCount {
                version: segment.meta.version().major(),
                classes: records
                    .iter()
                    .map(|record| record.id)
                    .collect::<BTreeSet<_>>()
                    .len(),
                records: records.len(),
                bytes: bytes(false),
                known_records: records.iter().filter(|record| known(&record.id)).count(),
                known_bytes: bytes(true),
                kind: segment.kind,
            }
        })
        .collect();
    Ok(Report { segments })
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "  every stream came back the same")?;
        for s in &self.segments {
            writeln!(
                f,
                "  {:<26} v{:<3} {:>6} records {:>4} classes {:>9} bytes, published layout for {} records and {} bytes",
                s.kind, s.version, s.records, s.classes, s.bytes, s.known_records, s.known_bytes
            )?;
        }
        Ok(())
    }
}

include!("known_classes.rs");
