//! Small solids and damaged copies of their files, with sizes that a person can check

use std::io::{Cursor, Read, Write};

use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema, read_fcstd, write_step,
};
use feruscad_kernel::{
    Affine, BoxPosition, ORIGIN, Painted, Placement, RoundOptions, block, cylinder, v3,
};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// Volume of the drilled block in mm³
pub const DRILLED: f64 = 3200. - 90. * std::f64::consts::PI;

/// A red block of 20 x 16 x 10 mm with a hole of 6 mm through it from top to bottom
pub fn drilled() -> Painted {
    let hole = cylinder(
        3.,
        14.,
        RoundOptions {
            at: v3(8., 8., -2.),
            ..RoundOptions::default()
        },
    )
    .unwrap();
    block(v3(20., 16., 10.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .cut(&hole)
        .unwrap()
        .painted()
        .with_color("#ff0000".parse().unwrap())
}

pub fn step_of(name: &str, shape: &Painted, places: Vec<Placement>) -> String {
    let group = StepGroup {
        name: "assembly".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: name.parse().unwrap(),
            shape,
            places,
        })],
    };
    write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
        .unwrap()
        .into_text()
}

/// The block at the origin and a copy that is turned by 90 degrees and moved to x = 34 to 50
pub fn pair() -> String {
    let turned = Affine {
        x: v3(0., 1., 0.),
        y: v3(-1., 0., 0.),
        ..Affine::shift(v3(50., 0., 0.))
    };
    let places = vec![Placement::STILL, Placement::new(turned).unwrap()];
    step_of("bracket", &drilled(), places)
}

/// Replaces one plane of an IGES file with an entity that the reader does not support
pub fn with_unsupported_plane(iges: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(iges).unwrap();
    let mut entry = 0;
    let mut row = None;
    let lines = text.lines().map(|line| {
        let section = line.as_bytes()[72];
        if section == b'D' && line.starts_with("     190") && entry < 2 {
            entry += 1;
            row.get_or_insert_with(|| line[8..16].trim().parse::<u32>().unwrap());
            return format!("     140{}", &line[8..]);
        }
        if section == b'P' && row == line[73..80].trim().parse().ok() {
            assert!(line.starts_with("190,"), "{line}");
            return format!("140,{}", &line[4..]);
        }
        line.to_owned()
    });
    let lines: Vec<_> = lines.collect();
    assert_eq!(entry, 2);
    (lines.join("\n") + "\n").into_bytes()
}

pub fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().into_owned(), data)
        })
        .collect()
}

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        archive
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

/// One object of a hand-made FreeCAD document
pub struct Object {
    pub name: &'static str,
    pub kind: &'static str,
    pub shape: Shape,
    pub members: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub enum Shape {
    /// A block that somebody saved
    Saved,
    /// An empty cache, as before a recompute
    Empty,
    /// A reference to a file that is not in the archive
    Absent,
    None,
}

/// A document whose saved shapes are all the shape in `sample`
pub fn document(sample: &[u8], objects: &[Object]) -> Vec<u8> {
    let shape = unzip(sample)
        .into_iter()
        .find(|(name, _)| name.ends_with(".brp"))
        .unwrap()
        .1;
    let mut heads = String::new();
    let mut data = String::new();
    for own in objects {
        heads += &format!("<Object type=\"{}\" name=\"{}\"/>", own.kind, own.name);
        data += &format!("<Object name=\"{}\"><Properties>", own.name);
        let file = match own.shape {
            Shape::Saved => Some("saved.brp"),
            Shape::Empty => Some("empty.brp"),
            Shape::Absent => Some("absent.brp"),
            Shape::None => None,
        };
        if let Some(file) = file {
            data += &format!("<Property name=\"Shape\"><Part file=\"{file}\"/></Property>");
        }
        if !own.members.is_empty() {
            data += "<Property name=\"Group\"><LinkList>";
            for member in own.members {
                data += &format!("<Link value=\"{member}\"/>");
            }
            data += "</LinkList></Property>";
        }
        data += "</Properties></Object>";
    }
    let xml =
        format!("<Document><Objects>{heads}</Objects><ObjectData>{data}</ObjectData></Document>");
    let bytes = zip(&[
        ("Document.xml", xml.as_bytes()),
        ("saved.brp", &shape),
        ("empty.brp", b""),
    ]);
    assert_eq!(read_fcstd(&bytes).unwrap().objects.len(), objects.len());
    bytes
}
