//! Independent schema 12 links and masked graphics matrices in a synthetic IAM

use flate2::{Compression, write::ZlibEncoder};
use std::io::{Cursor, Write};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn put(&mut self, data: impl AsRef<[u8]>) {
        self.0.extend_from_slice(data.as_ref());
    }
    fn int(&mut self, n: usize) {
        self.put((n as u32).to_le_bytes());
    }
    fn text(&mut self, s: &str) {
        self.int(s.encode_utf16().count());
        for c in s.encode_utf16() {
            self.put(c.to_le_bytes());
        }
    }
    fn packed(&mut self, data: &[u8]) {
        let mut encoder = ZlibEncoder::new(vec![1], Compression::fast());
        encoder.write_all(data).unwrap();
        self.put(encoder.finish().unwrap());
    }
}

pub type Matrix = [[f64; 4]; 3];
pub const IDENTITY: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

pub fn assembly(parts: &[(&str, &str, Matrix)]) -> Vec<u8> {
    let mut asm = Bytes::default();
    let mut links = Bytes(vec![12, 0, 24, 0]);
    links.put([0; 232]);
    let mut targets = vec![];
    for &(file, _, _) in parts {
        if !targets.contains(&file) {
            targets.push(file);
        }
    }
    links.int(targets.len());
    links.put([0; 8]);
    for (i, file) in targets.iter().enumerate() {
        links.text(file);
        links.put([0; 54]);
        links.int(i + 1);
        links.int(parts.iter().filter(|p| p.0 == *file).count());
        links.int(1);
        links.int(1);
    }
    links.put([0; 6]);
    links.int(parts.len());
    for (i, (file, name, rows)) in parts.iter().enumerate() {
        let id = i + 1;
        let target = targets.iter().position(|t| t == file).unwrap() + 1;
        for value in [0, target, id, id, 1] {
            links.int(value)
        }
        links.text(name);
        links.put([0; 76]);
        links.text(file.rsplit_once('.').unwrap().0);
        links.put([0; 27]);
        asm.put([0; 14]);
        asm.put([1]);
        let mut ones = 0x8000u16;
        let mut zeros = 0x7000u16;
        let mut explicit = Bytes::default();
        for (j, &n) in rows.iter().flatten().enumerate() {
            match n {
                1. => ones |= 1 << j,
                0. => zeros |= 1 << j,
                -1. => {
                    ones |= 1 << j;
                    zeros |= 1 << j;
                }
                _ => explicit.put(n.to_le_bytes()),
            }
        }
        asm.put(ones.to_le_bytes());
        asm.put(zeros.to_le_bytes());
        asm.put(explicit.0);
        asm.put([0, 7]);
        asm.int(id);
        asm.text("GRx");
        asm.put([1, 0]);
        asm.int(id);
        asm.int(0);
        asm.int(id);
    }
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("/RSeStorage").unwrap();
    let mut registry = Bytes::default();
    registry.int(2);
    for (token, name, kind, payload) in [
        (0, "AmGraphicsSegment", "AmGRxSegmentType", asm.0),
        (1, "AmDcSegment", "AmDcSegmentType", vec![0; 16]),
    ] {
        let id = [token + 1; 16];
        let version = [0, 0, 25, 0, 0, 0, 0, 0];
        registry.text(name);
        registry.put(id);
        registry.put([0; 48]);
        registry.text(kind);
        registry.put([0; 8]);
        registry.put(version);
        registry.int(0);

        let mut meta = Bytes::default();
        meta.int(25);
        meta.put(b"RSe Meta Stream Version 8");
        meta.put([0; 10]);
        meta.put(version);
        meta.text(name);
        meta.put(id);
        meta.put([0; 20]);
        let mut table = Bytes(vec![0; 14]);
        for n in [1, payload.len() | 0x80000000, 8, 0, 4, 0, 4, 1] {
            table.int(n);
        }
        table.put([0; 28]);
        meta.packed(&table.0);
        let mut bulk = Bytes(vec![0; 17]);
        let mut record = Bytes::default();
        record.int(256);
        record.put(&payload);
        record.int(payload.len());
        record.put([0, 255, 255, 255, 255]);
        bulk.packed(&record.0);
        for (prefix, bytes) in [("M", meta), ("B", bulk)] {
            file.create_stream(format!("/RSeStorage/{prefix}{token}"))
                .unwrap()
                .write_all(&bytes.0)
                .unwrap();
        }
    }
    registry.put([0; 12]);
    for (path, bytes) in [("/UFRxDoc", links), ("/RSeStorage/RSeSegInfo", registry)] {
        file.create_stream(path)
            .unwrap()
            .write_all(&bytes.0)
            .unwrap();
    }
    file.into_inner().into_inner()
}
