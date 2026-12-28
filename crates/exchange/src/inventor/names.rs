//! The names of faces, edges and corners that a design segment keeps, so that a choice of an edge survives edits
//!
//! A name says what made something, and never where it is. An upright edge of an extrusion is named by the feature, by
//! the corner of the sketch, and by the two side faces between which it lies. The control part has 69 choices of
//! edges, and all of them lead to a name through this table

use std::collections::BTreeMap;

use super::{
    bytes::{Id, Writer},
    class,
    records::{Arena, LIST, Records, Ref, record_head},
};

/// Second number in the lists of makers and of choices
const LISTED: u32 = 0x1000_0000;
/// Two numbers of which each name of the control part has one. 602 of 701 have the first, and nobody has explained them
pub const SHARED: [u32; 2] = [180, 250];
/// Role of an upright side face
const SIDE: u32 = 20;
/// Role of an upright edge
const UPRIGHT: u32 = 18;
/// Role of a corner where the extrusion starts
const NEAR_CORNER: u32 = 1;
/// Role of a corner where the extrusion ends
const FAR_CORNER: u32 = 9;

/// Writes a counted list of plain numbers
pub fn numbers(w: &mut Writer, marker: u16, items: &[u32]) {
    w.u16(marker).u16(0x3000).len(items.len());
    if !items.is_empty() {
        w.len(items.len()).u32(LISTED);
    }
    for item in items {
        w.u32(*item);
    }
}

/// What a name is of
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    Side { feature: u32, line: u32 },
    Corner { feature: u32, point: u32, role: u32 },
    Upright { feature: u32, point: u32 },
}

/// The table while names are added to it
pub struct Names {
    table: Ref,
    keys: BTreeMap<Named, u32>,
    records: Vec<Ref>,
}

impl Names {
    /// Starts an empty table
    pub fn new(arena: &mut Arena) -> Self {
        Self {
            table: arena.reserve(class::NAME_TABLE),
            keys: BTreeMap::new(),
            records: vec![],
        }
    }

    /// The record of the table
    pub const fn table(&self) -> Ref {
        self.table
    }

    /// Key of the edge that an extrusion pulls out of a corner. The lines are the one that starts there and the one
    /// that ends there
    pub fn upright(&mut self, out: &mut Records, feature: u32, point: u32, lines: [u32; 2]) -> u32 {
        let named = Named::Upright { feature, point };
        if let Some(key) = self.keys.get(&named) {
            return *key;
        }
        let corners = [NEAR_CORNER, FAR_CORNER].map(|role| self.corner(out, feature, point, role));
        let faces = lines.map(|line| self.side(out, feature, line));
        let table = self.table.stored();
        self.add(out, named, class::SWEPT_EDGE_NAME, 1, |w| {
            for corner in corners {
                w.u32(table).u32(corner);
            }
            w.u8(1);
            made_by(w, feature);
            w.len(faces.len());
            for (role, face) in faces.into_iter().enumerate() {
                w.u32(table).u32(face).u8(role as u8 + 1);
            }
            made_by(w, feature);
            w.u32(table).u32(faces[0]);
            w.u32(0).u32(point).u32(UPRIGHT).put(&[0; 28]);
        })
    }

    fn side(&mut self, out: &mut Records, feature: u32, line: u32) -> u32 {
        let named = Named::Side { feature, line };
        self.add(out, named, class::FACE_NAME, 5, |w| {
            made_by(w, feature);
            w.u32(0).u32(0).u32(line).u32(SIDE).put(&[0; 28]);
        })
    }

    fn corner(&mut self, out: &mut Records, feature: u32, point: u32, role: u32) -> u32 {
        let named = Named::Corner {
            feature,
            point,
            role,
        };
        let far = role == FAR_CORNER;
        let class = if far {
            class::END_CORNER_NAME
        } else {
            class::START_CORNER_NAME
        };
        self.add(out, named, class, 1, |w| {
            made_by(w, feature);
            w.u32(0).u32(point).u32(role);
            if far {
                w.put(&[0; 24]);
            }
        })
    }

    /// Writes a name unless it is there, and returns its key
    fn add(
        &mut self,
        out: &mut Records,
        named: Named,
        class: Id,
        kind: u32,
        rest: impl FnOnce(&mut Writer),
    ) -> u32 {
        if let Some(key) = self.keys.get(&named) {
            return *key;
        }
        let at = out.arena.reserve(class);
        let mut w = record_head(at);
        w.u32(kind);
        numbers(&mut w, LIST, &[]);
        w.put(&[0; 20]).u32(SHARED[0]).u32(0);
        rest(&mut w);
        out.arena.set(at, w);
        self.records.push(at);
        let key = self.records.len() as u32;
        self.keys.insert(named, key);
        key
    }

    /// Writes the table
    pub fn finish(&self, out: &mut Records) {
        let mut w = record_head(self.table);
        w.u32(0).len(self.records.len()).len(self.records.len());
        for (at, record) in self.records.iter().enumerate() {
            w.len(at + 1).u32(record.stored());
        }
        out.arena.set(self.table, w);
    }
}

fn made_by(w: &mut Writer, feature: u32) {
    numbers(w, LIST, &[feature]);
    w.i32(-1);
}
