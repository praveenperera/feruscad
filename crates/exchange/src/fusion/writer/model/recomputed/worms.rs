//! Worms with plain shapes, as regions that a sweep turns on its way along the axis

use super::super::super::verify::close;
use super::super::gear::FIT;
use super::*;
use crate::{FusionEditability, FusionExportError};
use feruscad_files::parametric::{SurfaceSolid, WormMember};

const SIZES: [(&str, f64); 7] = [
    ("module", 2.),
    ("diameter", 16.),
    ("length", 22.),
    ("thickness", 8.),
    ("play", 0.2),
    ("aside", 5.),
    ("wide", 11.),
];

fn drive(member: WormMember) -> SurfaceSolid {
    SurfaceSolid::Worm {
        member,
        teeth: of("teeth"),
        module: of("module"),
        backlash: of("play"),
        diameter: of("diameter"),
        length: of("length"),
        thickness: of("thickness"),
    }
}

fn worm() -> SurfaceSolid {
    drive(WormMember::MeshedWorm)
}

fn moved(base: SurfaceSolid, by: Vec<PlannedTransform>) -> SurfaceSolid {
    SurfaceSolid::Moved {
        base: Box::new(base),
        by: PlannedTransform::Compose(by),
    }
}

fn combined(base: SurfaceSolid, op: Boolean, tool: SurfaceSolid) -> SurfaceSolid {
    SurfaceSolid::Boolean {
        base: Box::new(base),
        op,
        tool: Box::new(tool),
    }
}

fn shift(x: Formula, y: Formula, z: Formula) -> PlannedTransform {
    PlannedTransform::Translate([x, y, z])
}

fn turn(axis: CardinalAxis, angle: Formula) -> PlannedTransform {
    PlannedTransform::RotateAxis { axis, angle }
}

/// A prism between two levels of y around a place on the axis of the worm
fn prism(sketch: PlannedSketch, from: Formula, height: Formula) -> SurfaceSolid {
    let far = of("module") * of("teeth") / 2. + of("diameter") / 2.;
    let cardinal = PlannedDirection::Cardinal;
    let on = PlannedPlane::facing(
        [far, from, of("thickness") / 2.],
        cardinal(CardinalAxis::PosY),
    );
    SurfaceSolid::Stock(Box::new(Operand::Prism {
        on: on.with_x(cardinal(CardinalAxis::PosX)),
        sketch,
        height,
    }))
}

fn alone(solid: SurfaceSolid) -> ParametricModel {
    let mut sizes = SIZES.map(|(name, own)| (key(name), mm(own))).to_vec();
    sizes.push((key("teeth"), Formula::number(20.)));
    sizes.push((key("lean"), Formula::degrees(25.)));
    let part = PlannedPart::wave2e(
        key("part"),
        key("screw"),
        PlannedPart::surface_solid(Box::new(solid)),
        vec![],
    );
    let parts = ModelParts {
        parameters: Parameters::new(sizes).unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

/// Replays the one recipe with each value, and writes the file for the sizes of now
fn assert_worm(label: &str, model: &ParametricModel, edits: &[(&str, &[f64])]) {
    let rebuilt = model.rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::AllowFixed);
    let file = file.unwrap_or_else(|why| panic!("{label}: {why:#?}"));
    assert_eq!(file.editability, FusionEditability::EditableHistory);
    let mut wrong = Vec::new();
    for (name, values) in edits {
        for &value in *values {
            let [source, file] = after(model, name, value);
            if let Err(why) = close(&source, &file, FIT) {
                wrong.push(format!("{name} = {value}: {why:#}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{label}: {wrong:#?}");
}

const EDITS: &[(&str, &[f64])] = &[
    ("module", &[1.6, 2.4]),
    ("diameter", &[13., 21.]),
    ("length", &[15., 27.]),
    ("thickness", &[5., 12.]),
    ("play", &[0., 0.5]),
    ("teeth", &[24.]),
];

#[test]
fn worms_follow_their_sizes() {
    assert_worm("worm", &alone(worm()), EDITS);
}

#[test]
fn worms_with_shafts_and_cuts_follow_their_sizes() {
    let shaft = prism(
        circle(4.),
        -of("length") / 2. - mm(6.),
        of("length") + mm(12.),
    );
    let flat = prism(square(24.), of("length") / 2. - mm(4.), mm(12.));
    let solid = combined(combined(worm(), Boolean::Join, shaft), Boolean::Cut, flat);
    let edits: &[(&str, &[f64])] = &[("module", &[2.3]), ("length", &[19.])];
    assert_worm("shaft", &alone(solid), edits);
}

#[test]
fn moved_worms_follow_their_sizes() {
    let upright = moved(
        worm(),
        vec![
            shift(of("aside"), -of("aside"), mm(3.)),
            turn(CardinalAxis::PosX, Formula::degrees(90.)),
            shift(mm(0.), of("aside"), mm(1.)),
        ],
    );
    let edits: &[(&str, &[f64])] = &[("aside", &[-3., 9.]), ("module", &[2.2])];
    assert_worm("upright", &alone(upright), edits);
    let spun = moved(worm(), vec![turn(CardinalAxis::PosY, of("lean"))]);
    assert_worm("spun", &alone(spun), &[("lean", &[10., 70.])]);
}

fn refusal(solid: SurfaceSolid) -> Vec<crate::Transfer> {
    let model = alone(solid);
    let rebuilt = model.rebuild().unwrap();
    match crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => reasons,
        other => panic!("{:?}", other.map(|own| own.editability)),
    }
}

#[test]
fn a_driven_turn_across_the_axis_is_refused() {
    let reasons = refusal(moved(worm(), vec![turn(CardinalAxis::PosX, of("lean"))]));
    let words = "a rotation that follows parameters tilts the worm";
    let is_named = |own: &crate::Transfer| {
        let text = own.consequence.as_deref();
        own.reason == "replay_refused" && text.is_some_and(|own| own.contains(words))
    };
    assert!(reasons.iter().any(is_named), "{reasons:#?}");
}

#[test]
fn a_wheel_is_refused_by_its_name() {
    let reasons = refusal(combined(
        drive(WormMember::Wheel),
        Boolean::Join,
        prism(circle(4.), mm(0.), mm(4.)),
    ));
    let names: Vec<_> = reasons.iter().map(|own| own.reason).collect();
    assert!(names.contains(&"worm_wheel"), "{names:?}");
    assert!(!names.contains(&"unknown_kernel_shape"), "{names:?}");
}
