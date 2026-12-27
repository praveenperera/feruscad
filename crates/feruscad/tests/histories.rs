//! What the written history of a solid says about who made its faces, and about files

use std::collections::BTreeSet;
use std::fmt::Write as _;

use feruscad::{
    Color, FileUnit, MeshFile, Point3, Repair, Sampling, Solid, ThinParts, WrittenHistory, mm,
    write_glb, write_history, write_obj, write_stl_text,
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

/// How many steps share each face, the most first
fn owners(solid: &Solid) -> Vec<usize> {
    let file = write_history("row", solid).unwrap();
    assert_eq!(file.nameless_face_count(), 0);
    let faces = &file.graph().parts[0].faces;
    let steps = faces.iter().map(|own| {
        let all: BTreeSet<&str> = own.names.iter().map(|name| &*name.feature).collect();
        all.len()
    });
    let mut out: Vec<usize> = steps.collect();
    out.sort_unstable_by(|a, b| b.cmp(a));
    out
}

#[test]
fn a_face_names_every_step_that_has_a_part_of_it() {
    let row = |sizes: &[[f64; 2]]| {
        let mut x = 0.0;
        let blocks = sizes.iter().map(|&[width, depth]| {
            x += width;
            Solid::block(mm(width), mm(depth), mm(4.0), at(x - width / 2.0, 0.0, 0.0)).unwrap()
        });
        Solid::join_all(&blocks.collect::<Vec<_>>()).unwrap()
    };
    // the four long faces belong to all blocks, and each end to one
    let even = row(&[[10.0, 5.0]; 100]);
    assert_eq!(owners(&even), [100, 100, 100, 100, 1, 1]);
    // blocks of very different width, down to 0.05 mm
    let mixed: Vec<[f64; 2]> = (0..40)
        .map(|i| [[0.05, 5.0], [60.0, 5.0], [0.3, 5.0], [7.0, 5.0]][i % 4])
        .collect();
    assert_eq!(owners(&row(&mixed)), [40, 40, 40, 40, 1, 1]);
    // steps of another depth only share the top and the bottom
    let uneven: Vec<[f64; 2]> = (0..60).map(|i| [3.0, f64::from(5 + i * 5 % 7)]).collect();
    assert_eq!(owners(&row(&uneven))[..3], [60, 60, 1]);
    // a round face goes on over all disks
    let disks: Vec<Solid> = (0..50)
        .map(|i| Solid::cylinder(mm(6.0), mm(2.0), at(0.0, 0.0, 2.0 * f64::from(i))).unwrap())
        .collect();
    assert_eq!(owners(&Solid::join_all(&disks).unwrap()), [50, 1, 1]);
}

/// A block from x = 0 to 10 whose four long faces are strips, `count` on each
fn striped(width: f64, height: f64, count: u32) -> Solid {
    let step = |i: u32| f64::from(i) / f64::from(count);
    let sides: [&dyn Fn(f64) -> [f64; 2]; 4] = [
        &|t| [width * t, 0.0],
        &|t| [width, height * t],
        &|t| [width * (1.0 - t), height],
        &|t| [0.0, height * (1.0 - t)],
    ];
    let ring: Vec<[f64; 2]> = sides
        .iter()
        .flat_map(|side| (0..count).map(move |i| side(step(i))))
        .collect();
    let mut out = String::from("o block\n");
    for x in [0.0, 10.0] {
        for [y, z] in &ring {
            writeln!(out, "v {x} {y} {z}").unwrap();
        }
        writeln!(out, "v {x} {} {}", width / 2.0, height / 2.0).unwrap();
    }
    let n = ring.len();
    let (near, far) = (n + 1, 2 * n + 2);
    for i in 0..n {
        let (a, b) = (i + 1, (i + 1) % n + 1);
        let (c, d) = (a + near, b + near);
        writeln!(out, "f {near} {b} {a}\nf {far} {c} {d}").unwrap();
        writeln!(out, "f {a} {b} {d}\nf {a} {d} {c}").unwrap();
    }
    let file = MeshFile::obj(out.as_bytes(), FileUnit::Millimeter).unwrap();
    file.solid().unwrap()
}

#[test]
fn a_face_keeps_its_step_in_any_number_of_strips() {
    for [width, height] in [[0.15, 4.0], [0.15, 0.15]] {
        for count in [1, 1000] {
            let block = striped(width, height, count);
            assert_eq!(owners(&block), [1; 6], "{width} x {height} in {count}");
        }
    }
}

#[test]
fn a_face_does_not_name_a_step_beside_it() {
    let low = Solid::block(mm(10.0), mm(10.0), mm(4.0), at(0.0, 0.0, 0.0)).unwrap();
    // its top is as high as that of the first, and a gap lies between them
    let apart = Solid::block(mm(10.0), mm(10.0), mm(4.0), at(30.0, 0.0, 0.0)).unwrap();
    let both = Solid::join_all(&[low, apart]).unwrap();
    assert_eq!(owners(&both), [1; 12]);
}

/// The kind and the origin of the first step
fn first(file: &WrittenHistory) -> (String, String) {
    let json: serde_json::Value = serde_json::from_str(file.text()).unwrap();
    let own = &json["parts"][0]["features"][0];
    let text = |key: &str| own[key].as_str().unwrap().to_owned();
    (text("kind"), text("origin"))
}

#[test]
fn a_solid_from_a_mesh_file_is_imported_and_not_authored() {
    let plate = Solid::block(mm(20.0), mm(10.0), mm(4.0), at(0.0, 0.0, 0.0)).unwrap();
    let imported = ("imported".to_owned(), "imported".to_owned());
    let stl = write_stl_text(std::slice::from_ref(&plate), "plate").unwrap();
    let stl = MeshFile::stl(stl.as_bytes(), FileUnit::Millimeter).unwrap();
    let obj = write_obj(&[("plate", plate.clone())]).unwrap();
    let obj = MeshFile::obj(obj.as_bytes(), FileUnit::Millimeter).unwrap();
    let red = plate.painted().with_color(Color::rgb(200, 0, 0));
    let glb = write_glb("plate", red).unwrap();
    let glb = MeshFile::glb(glb.bytes()).unwrap();
    for file in [&stl, &obj, &glb] {
        let own = write_history("plate", &file.solid().unwrap()).unwrap();
        assert_eq!(first(&own), imported);
        let painted = &file.parts()[0].painted().unwrap()[0];
        let own = write_history("plate", &painted.solid()).unwrap();
        assert_eq!(first(&own), imported);
    }
    // a repair changes what the file says, and still nobody here drew it
    let part = &stl.parts()[0];
    let repaired = part.repaired(Repair::standard()).unwrap().solid;
    let rough = part.voxel_repaired(Sampling::cell(mm(1.0)).unwrap(), ThinParts::Refuse);
    for own in [repaired, rough.unwrap()] {
        assert_eq!(first(&write_history("plate", &own).unwrap()), imported);
    }
    // a step on it is ours, and stands on the import
    let hole = Solid::cylinder(mm(2.0), mm(10.0), at(0.0, 0.0, -5.0)).unwrap();
    let drilled = stl.solid().unwrap().cut(&hole).unwrap();
    let file = write_history("plate", &drilled).unwrap();
    let steps = file.graph().parts[0].features.iter();
    let origins: Vec<&str> = steps.map(|own| own.origin).collect();
    assert_eq!(origins, ["imported", "authored", "authored"]);
    assert_eq!(
        first(&write_history("plate", &plate).unwrap()).1,
        "authored"
    );
}
