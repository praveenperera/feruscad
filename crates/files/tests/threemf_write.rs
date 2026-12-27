//! Independent package checks and model readback

use std::io::{Cursor, Read, Write};

use feruscad_files::{
    ThreeMfObject, ThreeMfWriteError, read_threemf, read_threemf_scene, threemf_name, write_threemf,
};
use feruscad_kernel::{Affine, BoxPosition, Color, ORIGIN, Painted, block, v3};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

fn part() -> Painted {
    block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted()
}

fn model(shape: &Painted, places: &[Affine]) -> Vec<u8> {
    write_threemf(&[ThreeMfObject {
        name: "A & \"B\" <左>",
        shape,
        places,
    }])
    .unwrap()
}

fn entry(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> String {
    let mut xml = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
    xml
}

#[test]
fn one_nominal_solid_has_only_the_three_core_entries() {
    let data = model(&part(), &[Affine::IDENTITY]);
    let mut zip = ZipArchive::new(Cursor::new(data.as_slice())).unwrap();
    assert_eq!(zip.len(), 3);
    assert!(
        entry(&mut zip, "[Content_Types].xml")
            .contains("application/vnd.ms-package.3dmanufacturing-3dmodel+xml")
    );
    assert!(entry(&mut zip, "_rels/.rels").contains(r#"Target="/3D/3dmodel.model""#));
    let xml = entry(&mut zip, "3D/3dmodel.model");
    assert!(xml.contains(r#"unit="millimeter""#));
    assert!(xml.contains("http://schemas.microsoft.com/3dmanufacturing/core/2015/02"));
    for unwanted in [
        "metadata",
        "slicer",
        "plate",
        "printer",
        "extruder",
        "basematerials",
    ] {
        assert!(!xml.contains(unwanted));
    }
    let file = read_threemf(&data).unwrap();
    assert_eq!(file.skipped, 0);
    assert_eq!(file.parts.len(), 1);
    let p = &file.parts[0];
    assert_eq!(p.name, "A & \"B\" <左>");
    assert_eq!(p.mesh.mesh().triangles().len(), 12);
    assert_eq!(p.mesh.mesh().volume(), 6.);
    assert_eq!(p.mesh.mesh().bounds().unwrap().high, v3(1., 2., 3.));
    assert_eq!(p.slot, None);
    assert_eq!(p.color, None);
}

#[test]
fn rotated_copies_share_one_colored_mesh_and_repeat_exactly() {
    let red: Color = "#FF0000".parse().unwrap();
    let blue: Color = "#0000FF".parse().unwrap();
    let colors = [Some(red), Some(blue)].repeat(6);
    let shape = part()
        .solid()
        .to_mesh()
        .to_painted(&colors)
        .unwrap()
        .remove(0);
    let turn = Affine::turn_z(90.).then(Affine::shift(v3(8., 9., 10.)));
    let places = [Affine::IDENTITY, turn];
    let data = model(&shape, &places);
    assert_eq!(data, model(&shape, &places));
    let xml = entry(
        &mut ZipArchive::new(Cursor::new(data.as_slice())).unwrap(),
        "3D/3dmodel.model",
    );
    assert_eq!(xml.matches("<object ").count(), 1);
    assert_eq!(xml.matches("<base ").count(), 2);
    assert_eq!(xml.matches(r#"pid="1" p1="#).count(), 12);
    assert_eq!(xml.matches(r#"<item objectid="2""#).count(), 2);
    let file = read_threemf(&data).unwrap();
    assert_eq!(file.parts.len(), 2);
    for p in &file.parts {
        assert_eq!(p.mesh.colors(), shape.triangle_colors().as_slice());
        assert_eq!(p.mesh.mesh().volume(), 6.);
    }
    let bounds = file.parts[1].mesh.mesh().bounds().unwrap();
    assert_eq!(bounds.low, v3(6., 9., 10.));
    assert_eq!(bounds.high, v3(8., 10., 13.));
    let scene = read_threemf_scene(&data).unwrap();
    assert_eq!(scene.instances[0].definition, scene.instances[1].definition);
    assert!(std::ptr::eq(
        scene.instances[0].mesh.mesh(),
        scene.instances[1].mesh.mesh()
    ));
    assert_eq!(scene.instances[1].place, turn);
    assert!(!scene.metadata);
}

#[test]
fn component_paths_use_the_source_unit_and_skip_supports() {
    let data = model(&part(), &[Affine::IDENTITY]);
    let xml = entry(
        &mut ZipArchive::new(Cursor::new(data.as_slice())).unwrap(),
        "3D/3dmodel.model",
    );
    let (start, _) = xml.split_once("</resources>").unwrap();
    let mesh = start
        .split_once("<mesh>")
        .unwrap()
        .1
        .split_once("</mesh>")
        .unwrap()
        .0;
    let xml = format!(
        r#"{}<object id="3" type="support"><components><component objectid="2" transform="1 0 0 0 1 0 0 0 1 0 1 0"/></components></object>
    <object id="4" type="support"><mesh>{mesh}</mesh></object>
    </resources><build><item objectid="3" transform="1 0 0 0 1 0 0 0 1 2 0 0"/><item objectid="4"/></build></model>"#,
        start.replace("millimeter", "inch")
    );
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("3D/3dmodel.model", xml.as_str()),
        ("Metadata/profile.config", "unused"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let file = read_threemf_scene(&zip.finish().unwrap().into_inner()).unwrap();
    assert_eq!(file.millimeters_per_unit, 25.4);
    assert_eq!(file.skipped, 1);
    assert!(file.metadata);
    assert_eq!(file.instances.len(), 1);
    assert_eq!(file.instances[0].place.origin, v3(50.8, 25.4, 0.));
    assert_eq!(file.instances[0].mesh.mesh().bounds().unwrap().high.x, 25.4);
}

#[test]
fn direct_writer_requires_a_prepared_label() {
    let shape = part();
    let write = |name| {
        write_threemf(&[ThreeMfObject {
            name,
            shape: &shape,
            places: &[Affine::IDENTITY],
        }])
    };
    let label = "  left\nright  ";
    assert!(matches!(write(label), Err(ThreeMfWriteError::Name)));
    let clean = threemf_name(label);
    let output = write(&clean).unwrap();
    assert_eq!(read_threemf(&output).unwrap().parts[0].name, "left_right");
}

#[test]
fn core_properties_follow_the_object_color_coverage() {
    let red = Some("#AA2200".parse().unwrap());
    let gray = Some("#C8C8C8".parse().unwrap());
    for colors in [vec![None; 12], vec![red; 12], [red, None].repeat(6)] {
        let shape = part()
            .solid()
            .to_mesh()
            .to_painted(&colors)
            .unwrap()
            .remove(0);
        let data = model(&shape, &[Affine::IDENTITY]);
        let xml = entry(
            &mut ZipArchive::new(Cursor::new(data.as_slice())).unwrap(),
            "3D/3dmodel.model",
        );
        let object = xml
            .split_once("<object ")
            .unwrap()
            .1
            .split_once('>')
            .unwrap()
            .0;
        let file = read_threemf(&data).unwrap();
        let count = colors.iter().flatten().count();
        let expected: Vec<_> = colors
            .into_iter()
            .map(|c| if count > 0 { c.or(gray) } else { c })
            .collect();
        assert_eq!(file.parts[0].mesh.colors(), expected);
        assert_eq!(
            xml.matches("<base ").count(),
            if count == 12 {
                1
            } else if count == 0 {
                0
            } else {
                2
            }
        );
        if count == 0 {
            assert!(!xml.contains("pid=") && !xml.contains("pindex="));
        } else {
            assert!(
                object.contains(r#"pid="1""#) && object.contains("pindex="),
                "{object}"
            );
            assert_eq!(xml.contains("#C8C8C8"), count < 12);
        }
    }
}
