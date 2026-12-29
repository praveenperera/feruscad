//! The executable sketch syntax uses the same solver as the editable model.

use super::model::{around, errors};
use feruscad_lang::source::Source;

const TRIANGLE: &str = "let drawing = sketch_polygon(
    near: [(0mm,0mm),(10mm,0mm),(10mm,5mm)],
    rules: [pin_at(0,(0mm,0mm)), horizontal(0,1), perpendicular(0,1,1,2),
            sketch_distance(0,1,10mm), sketch_distance(1,2,5mm)],
    outline: [0,1,2])?
dbg(drawing.area())";

fn execute(source: &Source) -> feruscad_lang::Outcome {
    feruscad_lang::capture::run(&feruscad_lang::Job {
        source,
        sizes: &[],
        printer: feruscad::Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap()
}

#[test]
fn sketch_point_indices_are_local() {
    let triangle = Source::new("triangle.fcad", around(TRIANGLE));
    let result = execute(&triangle);
    assert!(errors(&result).is_empty());
    assert!(result.log[0].1.contains("25"));
    let source = Source::new(
        "missing.fcad",
        around(&TRIANGLE.replace("0,1,2]", "0,1,3]")),
    );
    let result = execute(&source);
    assert!(
        errors(&result)
            .iter()
            .any(|e| e.render(&source).contains("no point 3"))
    );
}

#[test]
fn coincident_and_symmetric_points_move_from_a_shared_guess() {
    let source = Source::new(
        "midpoint.fcad",
        around(
            "let drawing = sketch_polygon(
            near: [(0mm,0mm),(10mm,0mm),(0mm,0mm),(0mm,0mm),(0mm,5mm)],
            rules: [pin_at(0,(0mm,0mm)), pin_at(1,(10mm,0mm)), symmetric(0,1,2),
                    coincident(2,3), pin_at(4,(0mm,5mm))],
            outline: [0,3,4])?
        dbg(drawing.area())",
        ),
    );
    let result = execute(&source);
    assert!(errors(&result).is_empty(), "{:?}", errors(&result));
    assert!(result.log[0].1.contains("12.5"), "{:?}", result.log);
}
