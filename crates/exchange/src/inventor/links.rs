//! `UFRxDoc`, the stream that tells which files a document is made of
//!
//! This is the layout of schema 12, which Inventor 2018 and 2021 both wrote

use super::{
    bytes::Writer,
    package::{Identity, Kind, VERSION},
};

/// The versions of the 24 parts of the stream, which are the same in real files of 2018 and 2021
const PARTS: [u16; 24] = [
    31, 21, 13, 21, 2, 3, 5, 3, 1, 5, 1, 2, 7, 2, 3, 7, 0, 2, 3, 0, 1, 0, 1, 0,
];
const SCHEMA: u16 = 12;

pub fn write(kind: Kind, identity: Identity) -> Vec<u8> {
    let mut w = Writer::default();
    w.u16(SCHEMA).u16(PARTS.len() as u16);
    for version in PARTS {
        w.u16(version);
    }
    // version and time of this save and of the one before, a remark, and the same of the first save and its origin
    let save = |w: &mut Writer| {
        w.put(&VERSION.0).put(&[0; 8]);
    };
    save(&mut w);
    save(&mut w);
    w.text("");
    save(&mut w);
    save(&mut w);
    w.put(&identity.revision.0)
        .u32(0)
        .put(&identity.document.0)
        .text("")
        .u16(0);
    // no levels of detail, no pairs, no active level, no views, and the state of the view that is shown
    w.u32(0).u32(0).u16(0).u16(0).text("").put(&[0; 4]).u16(0);
    w.u32(0)
        .u16(0)
        .u16(1)
        .u32(0)
        .u32(0)
        .put(&kind.class().0)
        .put(&kind.class().0)
        .u32(0);

    w.u32(0).text("").u32(0).u8(0).u32(0).u8(0).u32(0);
    w.into_bytes()
}
