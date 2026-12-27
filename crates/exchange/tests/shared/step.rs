use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
use feruscad_kernel::{BoxPosition, Color, ORIGIN, Placement, block, v3};

pub const MOTOR: &str = include_str!("../../../feruscad/tests/samples/motor.step");

pub fn incomplete() -> String {
    MOTOR.replacen("CYLINDRICAL_SURFACE", "OFFSET_SURFACE", 1)
}

pub fn boxes(copies: usize) -> String {
    boxes_at((0..copies).map(|i| v3(i as f64 * 10., 0., 0.)))
}

pub fn boxes_at(offsets: impl IntoIterator<Item = feruscad_kernel::V3>) -> String {
    let part = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted()
        .with_color(Color {
            red: 255,
            green: 0,
            blue: 0,
        });
    let places = offsets
        .into_iter()
        .map(|offset| Placement::shift(offset).unwrap())
        .collect();
    let group = StepGroup {
        name: "assembly".parse().unwrap(),
        children: vec![StepChild::Part(StepPart {
            name: "block".parse().unwrap(),
            shape: &part,
            places,
        })],
    };
    write_step(&group, RoundFaces::Exact, StepSchema::Ap242)
        .unwrap()
        .into_text()
}
