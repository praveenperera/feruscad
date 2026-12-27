//! Synthetic controls for the offline reader. No Fusion assets are distributed

use cadmpeg_codec_f3d::F3dCodec;
use cadmpeg_ir::{
    codec::write::{EncodeInput, Encoder},
    examples::unit_cube,
};
use serde_json::json;
use std::io::{Cursor, Read, Write};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub fn pack(files: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(vec![]));
    for (name, data) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

pub fn cube() -> Vec<u8> {
    let mut bytes = vec![];
    F3dCodec
        .plan(EncodeInput::new(&unit_cube().unwrap(), None))
        .unwrap()
        .write_to(&mut bytes)
        .unwrap();
    bytes
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn word(to: &mut Vec<u8>, n: u32) {
    to.extend(n.to_le_bytes())
}
fn text(to: &mut Vec<u8>, s: &str, unicode: bool) {
    word(to, s.len().try_into().unwrap());
    if unicode {
        to.extend(wide(s))
    } else {
        to.extend(s.as_bytes())
    }
}
fn local(to: &mut Vec<u8>, id: u64) {
    to.push(1);
    to.extend(id.to_le_bytes());
    to.extend([0, 0]);
}

const GUID: &str = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";

// component path records use centimetres and a row-major 4 by 4 matrix
fn placement(bulk: &mut Vec<u8>, index: u64, role: &str, x: f64) {
    word(bulk, 3);
    bulk.extend(b"256");
    bulk.extend(index.to_le_bytes());
    word(bulk, 0);
    bulk.push(1);
    word(bulk, 1);
    bulk.push(1);
    bulk.extend(100_u64.to_le_bytes());
    bulk.push(1);
    word(bulk, 0);
    text(bulk, "11111111-2222-3333-4444-555555555555", true);
    bulk.push(0);
    text(bulk, GUID, false);
    text(bulk, role, true);
    bulk.push(0);
    word(bulk, 1);
    bulk.extend([0, 0]);
    for v in [
        0., -1., 0., x, 1., 0., 0., 2., 0., 0., 1., 3., 0., 0., 0., 1.,
    ] {
        bulk.extend(v.to_le_bytes());
    }
    word(bulk, 1);
    local(bulk, 7);
    bulk.push(2);
    word(bulk, 1);
    word(bulk, 42);
    for id in [8, 3, 6] {
        local(bulk, id)
    }
}

pub fn assembly(pair: &[u8], block: Option<&[u8]>) -> Vec<u8> {
    let mut template = ZipArchive::new(Cursor::new(pair)).unwrap();
    let mut root = vec![];
    for name in ["Manifest.dat", "FusionAssetName[Active]/Manifest.dat"] {
        let mut bytes = vec![];
        template
            .by_name(name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        root.push((name, bytes));
    }
    let properties = br#"{"docstruct":{"version":"1.0.0","type":"assembly-design","subtype":"synthetic","attributes":{}}}"#;
    let mut props = vec![];
    word(&mut props, properties.len().try_into().unwrap());
    props.extend(properties);
    root.push(("Properties.dat", props));
    root.push(("ComponentReferenceData.json", b"{}".to_vec()));
    let mut meta = vec![];
    text(&mut meta, "Design", false);
    word(&mut meta, 0);
    text(&mut meta, GUID, true);
    word(&mut meta, 1234);
    meta.extend([0; 12]);
    text(&mut meta, "FusionDesignSegmentType", false);
    text(&mut meta, "Fusion", false);
    meta.extend([0; 8]);
    word(&mut meta, 1);
    text(&mut meta, "CE2913AA-CFE0-4F04-9102-24424ED3BCFA", false);
    text(&mut meta, "", false);
    word(&mut meta, 2);
    text(&mut meta, "Component", false);
    word(&mut meta, 2);
    let mut bulk = vec![];
    let mut offsets = Vec::<u8>::new();
    let designs: Vec<_> = ["root.f3d", "pair.f3d", "block.f3d"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            json!({"file-version":1,"targetFileName":name,"displayName":name,
            "lineageUrn":format!("urn:adsk.wipprod:dm.lineage:Item{i}"),
            "versionUrn":format!("urn:adsk.wipprod:fs.file:vf.Item{i}?version=1")})
        })
        .collect();
    let mut refs = vec![];
    for (id, name, x) in [(10_u64, "pair.f3d", 10.), (11, "block.f3d", 20.)] {
        let role = format!("aaaabbbb-cccc-dddd-eeee-ffff000000{id:02}");
        refs.push(
            json!({"from":"root.f3d","relativePath":name,"type":"XREF","properties":[
            {"neutronRole":{"value":role,"dataType":"STRING"}},
            {"neutronData":{"value":role,"dataType":"STRING"}}]}),
        );
        meta.extend(id.to_le_bytes());
        offsets.extend(id.to_le_bytes());
        offsets.extend((bulk.len() as u64).to_le_bytes());
        placement(&mut bulk, id, &role, x);
    }
    word(&mut meta, 0);
    word(&mut meta, 2);
    meta.extend(offsets);
    meta.extend([0; 20]);
    let redirects =
        json!({"name":"RedirectionsStream","schema-version":0,"designs":designs,"references":refs});
    root.push((
        "RedirectionsStream.dat",
        serde_json::to_vec(&redirects).unwrap(),
    ));
    root.push(("FusionAssetName[Active]/Design1/MetaStream.dat", meta));
    root.push(("FusionAssetName[Active]/Design1/BulkStream.dat", bulk));
    let mut files = vec![
        ("Manifest.json", br#"{"root":"root.f3d"}"#.to_vec()),
        (
            "DesignDescription.json",
            br#"{"designDescription":{"designGraphs":[]}}"#.to_vec(),
        ),
        ("pair.f3d", pair.to_vec()),
        ("root.f3d", pack(root)),
    ];
    if let Some(block) = block {
        files.push(("block.f3d", block.to_vec()))
    }
    pack(files)
}
