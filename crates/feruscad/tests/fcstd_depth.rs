//! FreeCAD pocket lengths and attachment to the moving face of a pad

use feruscad::{Direction, Drawing, Drill, Loop, Point2, Point3, Solid, mm, write_fcstd};
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn pad() -> Solid {
    let points =
        [[0., 0.], [60., 0.], [60., 40.], [0., 40.]].map(|[x, y]| Point2::new(mm(x), mm(y)));
    Drawing::from(Loop::polygon(&points).unwrap())
        .extrude(mm(10.))
        .unwrap()
}

fn document(part: &Solid) -> String {
    let file = write_fcstd("plate", part).unwrap();
    assert_eq!(file.bodies()[0].inferred_through_pockets, 0);
    let mut archive = ZipArchive::new(Cursor::new(file.bytes())).unwrap();
    let mut xml = String::new();
    archive
        .by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn pocket(xml: &str) -> &str {
    xml.split_once("<Object name=\"Pocket\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0
}

fn mouth() -> Point3 {
    Point3::new(mm(10.), mm(20.), mm(10.))
}

#[test]
fn blind_depth_stays_fixed_when_the_pad_grows() {
    for depth in [11., 10., 5.] {
        let drill = Drill::blind(mouth(), -Direction::Z, mm(3.), mm(depth));
        let xml = document(&pad().drill(drill).unwrap());
        let pocket = pocket(&xml);
        assert!(
            pocket.contains(
                "name=\"Type\" type=\"App::PropertyEnumeration\">\n<Integer value=\"0\"/>"
            ),
            "{pocket}"
        );
        assert!(pocket.contains(&format!(
            "name=\"Length\" type=\"App::PropertyLength\">\n<Float value=\"{depth}\"/>"
        )));
        assert!(
            pocket
                .contains("name=\"Midplane\" type=\"App::PropertyBool\">\n<Bool value=\"false\"/>")
        );
        assert!(xml.contains("path=\".Placement.Base.z\" expression=\"0 mm + Pad.Length\""));
    }
}

#[test]
fn fixed_cutter_from_a_face_keeps_the_length_beyond_the_stock() {
    let start = Point3::new(mm(10.), mm(20.), mm(0.));
    let cutter = Solid::cylinder(mm(3.), mm(12.), start).unwrap();
    let xml = document(&pad().cut(&cutter).unwrap());
    let pocket = pocket(&xml);
    assert!(
        pocket.contains("name=\"Type\" type=\"App::PropertyEnumeration\">\n<Integer value=\"0\"/>")
    );
    assert!(
        pocket.contains("name=\"Length\" type=\"App::PropertyLength\">\n<Float value=\"12\"/>")
    );
    assert!(!xml.contains("Pad.Length"));
}

#[test]
fn through_hole_grows_with_the_pad() {
    let drill = Drill::through(mouth(), -Direction::Z, mm(3.));
    let xml = document(&pad().drill(drill).unwrap());
    let pocket = pocket(&xml);
    assert!(
        pocket.contains("name=\"Type\" type=\"App::PropertyEnumeration\">\n<Integer value=\"1\"/>"),
        "{pocket}"
    );
    assert!(
        pocket.contains("name=\"Midplane\" type=\"App::PropertyBool\">\n<Bool value=\"true\"/>")
    );
}

#[test]
fn upward_pocket_floor_follows_the_pad_below_a_taller_boss() {
    let cylinder = |x, z, height| {
        Solid::cylinder(mm(3.), mm(height), Point3::new(mm(x), mm(20.), mm(z))).unwrap()
    };
    let stock = pad().join(&cylinder(45., 10., 5.)).unwrap();
    let part = stock.cut(&cylinder(10., 5., 7.)).unwrap();
    let xml = document(&part);
    let sketch = xml
        .split_once("<Object name=\"Sketch002\"")
        .unwrap()
        .1
        .split_once("</Object>")
        .unwrap()
        .0;
    assert!(
        sketch.contains("path=\".Placement.Base.z\" expression=\"-5 mm + Pad.Length\""),
        "{sketch}"
    );
    assert!(
        pocket(&xml)
            .contains("name=\"Length\" type=\"App::PropertyLength\">\n<Float value=\"7\"/>")
    );
}
