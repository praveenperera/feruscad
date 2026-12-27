use feruscad_files::{RoundFaces, StepChild, StepGroup, StepPart, StepSchema, write_step};
use feruscad_kernel::{BoxPosition, Color, ORIGIN, Placement, block, v3};

pub const MOTOR: &str = include_str!("../../../feruscad/tests/samples/motor.step");

pub fn incomplete() -> String {
    MOTOR.replacen("CYLINDRICAL_SURFACE", "OFFSET_SURFACE", 1)
}

pub fn boxes(copies: usize) -> String {
    let part = block(v3(1., 2., 3.), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .painted()
        .with_color(Color {
            red: 255,
            green: 0,
            blue: 0,
        });
    let places = (0..copies)
        .map(|i| Placement::shift(v3(i as f64 * 10., 0., 0.)).unwrap())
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
