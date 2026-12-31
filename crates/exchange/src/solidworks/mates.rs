// SPDX-License-Identifier: Apache-2.0
// Adapted from cadmpeg/cadmpeg @ 71c68fb86c24df517affbbd4332b94ee3fc9c56c (Apache-2.0)
// Modified for FerusCAD: writes the records that `cadmpeg-codec-sldprt` reads in `assembly/mates.rs`
// and `assembly/mates/sides.rs`, on the archive of the FerusCAD part writer. Adds angle mates,
// faces in any direction, equations and an unlocked rotation

//! The object streams of an assembly: its configuration, its tree, and the mates between its copies
//!
//! The streams share one count of classes and objects, as in a part. A mate names each of its two
//! faces by the feature that makes the face, and repeats the place of the copy and the geometry of
//! the face in the assembly

use super::archive::{Archive, Object};
use super::author::{self, EPOCH, FIRST_FEATURE, FIRST_SIZE, Stream};
use super::equation;
use super::feature::{self, Face, Head, Stamp, VERSION, head, unit_lead};
use super::graph::Relations;
use super::sketch::{self, Datum};
use crate::relationships::Sense;
use eyre::{Result, ensure};
use feruscad_kernel::{Axis, Placement, Plane, V3};
use std::collections::BTreeMap;

/// The folder that holds the mates in the tree
const FOLDER: (u32, &str) = (23, "Mates");
/// The manager of exploded views
const VIEWS: u32 = 17;
/// The number of an object that has none
const NONE: u32 = u32::MAX;

/// One copy of a part document
pub(super) struct Copy {
    /// Its name in the tree, such as `plate-1`
    pub name: String,
    /// The title of the document, which is its file name without the extension
    pub document: String,
    pub place: Placement,
}

/// A face that a mate holds on to, in the coordinates of its part
#[derive(Clone, Copy)]
pub(super) struct Side {
    /// The copy, by its place in the list
    pub copy: usize,
    pub face: Face,
    pub form: Form,
}

#[derive(Clone, Copy)]
pub(super) enum Form {
    Flat(Plane),
    /// An axis with a radius in mm
    Round(Axis, f64),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Concentric,
    Distance,
    Angle,
    Coincident,
}

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Concentric,
    /// In mm
    Distance(f64),
    /// In degrees
    Angle(f64),
    Coincident,
}

impl Rule {
    /// Readers that go by the mate records alone tell the classes apart only if each stands together
    pub fn kind(self) -> Kind {
        match self {
            Self::Concentric => Kind::Concentric,
            Self::Distance(_) => Kind::Distance,
            Self::Angle(_) => Kind::Angle,
            Self::Coincident => Kind::Coincident,
        }
    }
}

pub(super) struct Mate {
    pub name: String,
    pub rule: Rule,
    pub sense: Sense,
    /// The side that moves and then the one that stays
    pub sides: [Side; 2],
}

pub(super) struct Assembly<'a> {
    pub name: &'a str,
    pub copies: &'a [Copy],
    pub mates: &'a [Mate],
    pub relations: &'a Relations,
}

impl Assembly<'_> {
    fn copy_id(at: usize) -> u32 {
        FIRST_FEATURE + at as u32
    }

    fn mate_id(&self, at: usize) -> u32 {
        Self::copy_id(self.copies.len() + at)
    }

    /// The three object streams, by their paths in the file
    pub fn streams(&self) -> Result<Vec<Stream>> {
        let next = self.mate_id(self.mates.len());
        ensure!(
            next <= FIRST_SIZE,
            "too many components and mates for their ids"
        );
        let mut archive = Archive::new();
        self.configuration(&mut archive, next);

        // the front plane, the plane's own data object, the origin and the folder. The count starts below two
        let config = archive.next_stream(2);
        sketch::reference_geometry(&mut archive, Stamp::new(EPOCH), next);
        archive.open("moMateGroup_c");
        let (id, name) = FOLDER;
        named(&mut archive, id, name);

        let tree = archive.next_stream(self.mates.len() as u16);
        for (at, mate) in self.mates.iter().enumerate() {
            self.mate(&mut archive, mate, at);
        }
        Ok(vec![
            ("Contents/Config-0", config),
            ("Contents/Config-0-ResolvedFeatures", tree),
            ("Contents/Config-0-MatesList", archive.into_bytes()?),
        ])
    }

    /// The assembly with its copies. The format notes don't describe the fields before the relation manager, so those have the
    /// form that they have in a part
    fn configuration(&self, archive: &mut Archive, next: u32) {
        archive.open("moAssembly_c");
        archive.section(|a| {
            a.words(&[0, VERSION.number]);
            a.named(self.name, 0x4000_0000, 0, 0x100);
            a.u32(1);
            a.u16(self.copies.len() as u16);
            let mut documents = BTreeMap::new();
            for (at, copy) in self.copies.iter().enumerate() {
                write_copy(a, copy, Self::copy_id(at), &mut documents);
            }
            author::settings(a, next);
            a.zeros(24);
        });
        archive.section(|a| {
            a.u32(0);
            a.u16(0);
            a.words(&[next, 0]);
            a.words(&[VERSION.number, 10_000, 0]);
            if self.relations.equations().is_empty() {
                a.open("moRelMgr_c");
                a.zeros(4);
                a.text("");
            } else {
                equation::manager(a, self.relations, &|_, _, _| {});
            }
            author::lights(a);
            author::views(a);
            a.open("moExplViewManager_c");
            named(a, VIEWS, "");
            a.zeros(8);
            a.unset(8);
            a.u16(0);
        });
    }

    fn mate(&self, archive: &mut Archive, mate: &Mate, at: usize) {
        archive.open(match mate.rule {
            Rule::Concentric => "moMateConcentric",
            Rule::Coincident => "moMateCoincident",
            Rule::Distance(_) => "moMateDistanceDim_c",
            Rule::Angle(_) => "moMatePlanarAngleDim_c",
        });
        named(archive, self.mate_id(at), &mate.name);
        archive.zeros(16);
        archive.u16(match mate.sense {
            Sense::Aligned => 1,
            Sense::Opposed => 2,
        });
        archive.byte(1);
        archive.zeros(2);
        archive.u32(2);
        for (place, side) in mate.sides.iter().enumerate() {
            archive.u32(place as u32);
            self.side(archive, side, (2 * at + place) as u32 + 1);
        }
        // no list of picked faces
        archive.zeros(16);
        archive.text("");
        archive.text("");
        let id = FIRST_SIZE + at as u32;
        match mate.rule {
            // the rotation stays free, because the model doesn't lock it
            Rule::Concentric => archive.words(&[0, NONE]),
            Rule::Coincident => {}
            Rule::Distance(gap) => {
                feature::mate_distance(archive, gap / 1000.0, id);
                // not flipped
                archive.words(&[0x0001_0001, 3, 3, 0]);
            }
            Rule::Angle(turn) => {
                feature::mate_angle(archive, turn.to_radians(), id);
                // not flipped
                archive.words(&[24, 1]);
                archive.zeros(14);
                archive.f64s([1.0, -1.0]);
            }
        }
    }

    /// One side of a mate: the copy and the name of its face, and then the geometry in the assembly
    fn side(&self, archive: &mut Archive, side: &Side, entity: u32) {
        let copy = &self.copies[side.copy];
        let component = Self::copy_id(side.copy);
        let (wrapper, reference) = match side.form {
            Form::Flat(_) => ("moPlaneRef_w", "moCompRefPlane_c"),
            Form::Round(..) => ("moCylinderRef_w", "moCompRefCylinder_c"),
        };
        archive.open(wrapper);
        archive.open(reference);
        unit_lead(archive);
        archive.words(&[component, entity, NONE, NONE, 1]);

        archive.open("moFacetedData_c");
        archive.u16(0);
        archive.words(&[entity, NONE, NONE, NONE, 0, component, NONE, 0]);
        archive.text(&side.face.text());
        archive.u32(1);
        archive.text(&format!("{}@{}", copy.name, self.name));
        archive.words(&[0, 1]);
        placement(archive, copy.place);
        archive.words(&[0, VERSION.number, NONE]);
        for byte in [0, 0x8d, 0x27, 0] {
            archive.byte(byte);
        }

        let unnamed = Head {
            name: "",
            family: Head::SKETCH,
            id: NONE,
            parents: &[],
            stamp: Stamp::new(EPOCH),
        };
        match side.form {
            Form::Flat(plane) => {
                let datum = Datum::Turned {
                    through: metres(copy.place.point(plane.origin())),
                    normal: numbers(copy.place.direction(plane.normal()).vector()),
                    x: numbers(copy.place.direction(plane.x()).vector()),
                };
                sketch::reference_plane(archive, &unnamed, datum);
                // the face itself isn't named here
                archive.u16(0);
            }
            Form::Round(axis, radius) => {
                let [x, y, z] = metres(copy.place.point(axis.through));
                let [i, j, k] = numbers(copy.place.direction(axis.direction).vector());
                let cylinder = [x, y, z, i, j, k, radius / 1000.0];
                archive.open("moRefCylinder_c");
                sketch::geometry_head(archive, &unnamed, 0);
                archive.f64s(cylinder);
                archive.words(&[1, 0, entity]);
                archive.zeros(12);
                archive.words(&[(-12_345i32) as u32; 3]);
                archive.words(&[0, VERSION.number]);
                archive.zeros(12);
                // the bounds of the face are left out
                archive.zeros(32);
                archive.f64s(cylinder);
                archive.u16(0);
            }
        }
    }
}

/// A vector without negative zeros, which no other program writes
fn numbers(v: V3) -> [f64; 3] {
    [v.x + 0.0, v.y + 0.0, v.z + 0.0]
}

fn metres(v: V3) -> [f64; 3] {
    numbers(v).map(|value| value / 1000.0)
}

/// The head of a feature that no other one is a parent of
fn named(archive: &mut Archive, id: u32, name: &str) {
    head(
        archive,
        &Head {
            name,
            family: Head::SKETCH,
            id,
            parents: &[],
            stamp: Stamp::new(EPOCH),
        },
    );
}

/// One copy: a feature, its place and configuration, and the document that it shows
///
/// Copies of one document share the two objects with its path and its title
fn write_copy<'a>(
    archive: &mut Archive,
    copy: &'a Copy,
    id: u32,
    documents: &mut BTreeMap<&'a str, [Object; 2]>,
) {
    let object = archive.open("moReference_c");
    named(archive, id, &copy.name);
    // the notes name these two fields, and give no layout for what stands around them
    placement(archive, copy.place);
    archive.text("Default");

    archive.open("moExtFeature_c");
    let title = copy.document.as_str();
    if let Some(names) = documents.get(title) {
        names.iter().for_each(|name| archive.refer(*name));
    } else {
        let names = [format!("{title}.SLDPRT"), title.to_owned()].map(|text| {
            let name = archive.open("moCStringHandle_c");
            archive.text(&text);
            name
        });
        documents.insert(title, names);
    }
    archive.byte(3);
    archive.zeros(2);
    archive.u32(EPOCH);
    for _ in 0..3 {
        archive.text("");
    }
    archive.byte(0);
    archive.text("");
    archive.unset(4);
    archive.byte(0);
    archive.u32(0);
    archive.open("moCStringHandle_c");
    archive.text(&copy.name);
    archive.refer(object);
    // it is no item of a pattern
    archive.words(&[NONE, 0]);
    archive.text("");
    archive.text("");
    archive.zeros(36);
    archive.unset(4);
}

/// A place as a flag, the images of the three axes if the copy is turned, the origin in metres and the scale
fn placement(archive: &mut Archive, place: Placement) {
    let map = place.map();
    let axes = [map.x, map.y, map.z].map(numbers);
    if axes == [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] {
        archive.byte(0);
    } else {
        archive.byte(1);
        axes.into_iter().for_each(|axis| archive.f64s(axis));
    }
    archive.f64s(metres(map.origin));
    archive.f64s([1.0]);
    archive.byte(0);
}
