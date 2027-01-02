//! Opens Fusion files that are as large as the writer makes them, and refuses forged ones
#![cfg(feature = "fusion")]

use std::io::{Cursor, Read, Write};

use feruscad_exchange::{
    Exchange, ExchangeError,
    FusionEditability::{CheckedFixedSolid, EditableHistory},
    Inputs, Limits, Outcome, Refusal, write_fusion,
};
use feruscad_files::parametric::{
    Formula, HistoryMode, Key, ModelParts, Parameters, ParametricModel, PlannedPart, PlannedSolid,
    PlannedWorm, WormMember,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MIB: usize = 1 << 20;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

/// A longer worm has more spline faces along its flanks. Only the body of one with two threads is stored.
fn worm(length: f64, threads: f64) -> ParametricModel {
    let mm = Formula::mm;
    let mut spec = PlannedWorm::new(
        Formula::number(20.),
        mm(2.),
        mm(0.2),
        [mm(16.), Formula::of(&key("length")), mm(8.)],
    );
    spec.starts = Formula::number(threads).into();
    let solid = PlannedSolid::Worm {
        member: WormMember::MeshedWorm,
        spec: Box::new(spec),
    };
    let part = PlannedPart::from_steps(key("part"), key("thread"), solid, vec![]);
    let parts = ModelParts {
        parameters: Parameters::new(vec![(key("length"), mm(length))]).unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

/// The size of the largest stream of solids after it unpacks
fn largest(bytes: &[u8]) -> usize {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let sizes = (0..archive.len()).filter_map(|index| {
        let own = archive.by_index(index).unwrap();
        let name = own.name().unwrap();
        let solid = name.ends_with(".smb") || name.ends_with(".smbh");
        solid.then(|| usize::try_from(own.size()).unwrap())
    });
    sizes.max().unwrap()
}

#[test]
fn a_large_fixed_worm_opens_with_the_default_limits() {
    // A fixed body stores the flanks only once, so use enough turns for a large stream.
    let rebuilt = worm(360., 2.).rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed).unwrap();
    assert_eq!(out.editability, CheckedFixedSolid);
    assert!(
        out.transfers.iter().any(|item| {
            item.reason == "replay_refused" && item.outcome == Outcome::Unsupported
        })
    );
    let size = largest(&out.bytes);
    assert!(size > 8 * MIB, "a stream of {size} bytes is no test");

    let source = Inputs::new("worm.f3d", &out.bytes);
    let opened = Exchange::open(source, Limits::default()).unwrap();
    assert_eq!(opened.inspect().definitions.known, 1);

    let tight = Limits {
        expanded_bytes: 8 * MIB,
        ..Limits::default()
    };
    refused("worm.f3d", &out.bytes, tight);
}

#[test]
fn an_editable_worm_opens_with_the_default_limits() {
    let rebuilt = worm(60., 1.).rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
    assert_eq!(out.editability, EditableHistory);
    let source = Inputs::new("worm.f3d", &out.bytes);
    let opened = Exchange::open(source, Limits::default()).unwrap();
    assert_eq!(opened.inspect().definitions.known, 1);
}

fn refused(name: &str, bytes: &[u8], limits: Limits) {
    let opened = Exchange::open(Inputs::new(name, bytes), limits);
    let why = opened.map(|_| ()).unwrap_err();
    let is_limit = matches!(
        why,
        ExchangeError::InvalidSource {
            reason: Refusal::LimitExceeded,
            ..
        }
    );
    assert!(is_limit, "{why:?}");
}

/// A file with zeros in place of its solids, so that a small archive unpacks to a lot
fn swollen(bytes: &[u8], size: usize) -> Vec<u8> {
    let mut source = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for index in 0..source.len() {
        let mut own = source.by_index(index).unwrap();
        let name = own.name().unwrap().into_owned();
        let mut data = Vec::new();
        own.read_to_end(&mut data).unwrap();
        if name.ends_with(".smb") {
            data = vec![0; size];
        }
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn a_small_archive_with_a_huge_stream_is_refused() {
    let rebuilt = worm(6., 2.).rebuild().unwrap();
    let out = write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed).unwrap();
    let forged = swollen(&out.bytes, 257 * MIB);
    assert!(forged.len() < MIB);
    let all = Limits {
        expanded_bytes: usize::MAX,
        ..Limits::default()
    };
    for limits in [Limits::default(), all] {
        refused("forged.f3d", &forged, limits);
    }
}
