//! Archives as somebody else would write them

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use feruscad_project::Digest;
use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The files of an archive by name
pub(crate) type Files = BTreeMap<String, Vec<u8>>;

pub(crate) fn unzipped(bytes: &[u8]) -> Files {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let rows = 0..archive.len();
    rows.map(|row| {
        let mut entry = archive.by_index(row).unwrap();
        let mut own = Vec::new();
        entry.read_to_end(&mut own).unwrap();
        (entry.name().unwrap().into_owned(), own)
    })
    .collect()
}

/// The archive that a usual zip program would make of the files
pub(crate) fn zipped(files: &Files) -> Vec<u8> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, own) in files {
        archive.start_file(name.as_str(), options).unwrap();
        archive.write_all(own).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// Takes one text for another one, which has to be there once
#[track_caller]
pub(crate) fn swap(files: &mut Files, name: &str, from: &str, to: &str) {
    let own = files.get_mut(name).unwrap_or_else(|| panic!("no {name}"));
    let text = String::from_utf8(own.clone()).unwrap();
    assert_eq!(text.matches(from).count(), 1, "{from} in {name}");
    *own = text.replace(from, to).into_bytes();
}

/// Writes the digest of a changed file into the list too, as somebody who wants to deceive would
pub(crate) fn relist(files: &mut Files, name: &str) {
    let mut list: Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    let own = &files[name];
    let members = list["members"].as_array_mut().unwrap();
    let member = members.iter_mut().find(|m| m["path"] == name).unwrap();
    member["bytes"] = own.len().into();
    member["sha256"] = Digest::of(own).to_string().into();
    let list = serde_json::to_vec(&list).unwrap();
    files.insert("manifest.json".into(), list);
}
