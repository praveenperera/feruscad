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
    links.int(parts.len());
    links.put([0; 8]);
    for (i, (file, _, _)) in parts.iter().enumerate() {
        links.text(file);
        links.put([0; 54]);
        links.int(i + 1);
        links.int(1);
        links.int(1);
        links.int(1);
    }
    links.put([0; 6]);
    links.int(parts.len());
    for (i, (file, name, rows)) in parts.iter().enumerate() {
        let id = i + 1;
        for value in [0, id, id, id, 1] {
            links.int(value)
        }
        links.text(name);
        links.put([0; 76]);
        links.text(file);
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
    let mut meta = Bytes::default();
    meta.int(25);
    meta.put(b"RSe Meta Stream Version 8");
    meta.put([0; 18]);
    meta.text("PmGraphicsSegment");
    meta.put([0; 36]);
    let mut table = Bytes(vec![0; 14]);
    for n in [1, asm.0.len() | 0x80000000, 8, 0, 4, 0, 4, 1] {
        table.int(n);
    }
    table.put([0; 28]);
    meta.packed(&table.0);
    let mut bulk = Bytes(vec![0; 17]);
    let mut record = Bytes::default();
    record.int(256);
    record.put(&asm.0);
    record.int(asm.0.len());
    record.put([0, 255, 255, 255, 255]);
    bulk.packed(&record.0);
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(vec![])).unwrap();
    file.create_storage("/RSeStorage").unwrap();
    for (path, bytes) in [
        ("/UFRxDoc", links),
        ("/RSeStorage/M0", meta),
        ("/RSeStorage/B0", bulk),
    ] {
        file.create_stream(path)
            .unwrap()
            .write_all(&bytes.0)
            .unwrap();
    }
    file.into_inner().into_inner()
}
