// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: writes the schema 12 file and occurrence records that
// `cadmpeg-codec-inventor` reads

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

/// Another file that a document needs
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Name of the file, which Inventor looks for next to the document and in the folders of the project
    pub path: String,
    /// What the file calls itself
    pub identity: Identity,
}

/// One use of another file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// Name that the user sees
    pub name: String,
    /// Place of the file in the list of targets
    pub target: usize,
    /// Number that the design and the graphics know it by
    pub id: u32,
}

/// All files that a document needs
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    /// Each file once
    pub targets: Vec<Target>,
    /// Each time that one of them is placed
    pub uses: Vec<Use>,
}

impl Links {
    /// Writes the stream
    pub fn write(&self, kind: Kind, identity: Identity) -> Vec<u8> {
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

        w.len(self.targets.len()).text("").u32(0);
        for (index, target) in self.targets.iter().enumerate() {
            let uses = self.uses.iter().filter(|used| used.target == index).count();
            // it belongs to no library
            w.text(&target.path)
                .i32(-1)
                .text("")
                .u16(1)
                .text("")
                .u32(0)
                .u16(0)
                .u16(0);
            w.put(&target.identity.document.0)
                .put(&target.identity.revision.0);
            w.len(index + 1).len(uses).u32(1).u32(1);
        }
        w.u8(0).u32(0).u8(0);

        w.len(self.uses.len());
        for (index, used) in self.uses.iter().enumerate() {
            let target = &self.targets[used.target];
            let number = self.uses[..=index]
                .iter()
                .filter(|other| other.target == used.target)
                .count();
            w.u32(0)
                .len(used.target + 1)
                .u32(used.id)
                .len(index + 1)
                .len(number)
                .text(&used.name);
            w.u32(0).u8(1).u8(0).u8(0);
            // the class of the file, its identity, and its name; the other section holds nothing
            w.u32(3).u32(3);
            w.u8(1)
                .u8(0x15)
                .u32(1)
                .u8(0x15)
                .put(&Kind::Part.class().0)
                .u32(0);
            w.u8(1)
                .u8(0x03)
                .u32(1)
                .u8(0x03)
                .put(&target.identity.document.0)
                .u32(0);
            let stem = target
                .path
                .rsplit_once('.')
                .map_or(target.path.as_str(), |(stem, _)| stem);
            w.u8(1).u8(0x05).u32(1).u8(0x05).text(stem).u32(0);
            w.u32(0).u32(0);
            w.u32(0).u32(0).u32(3).put(&[0; 3]);
        }
        w.into_bytes()
    }
}
