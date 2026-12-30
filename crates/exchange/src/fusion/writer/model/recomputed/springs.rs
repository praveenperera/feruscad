//! Changes sizes of a spring, and compares its height and its turns with a rebuild of the source

use super::*;
use feruscad_files::parametric::PlannedMechanical;
use feruscad_kernel::{V3, v3};

const UP: V3 = v3(0., 0., 1.);
const BACK: V3 = v3(0., 1., 0.);

const WIRE: f64 = 1.2;

/// A spring from its wire, width, turns and pitch
fn spring(on: PlannedPlane, [wire, across, turns, pitch]: [Formula; 4]) -> FirstFeature {
    FirstFeature {
        name: key("coil"),
        work: FirstWork::Mechanical(PlannedMechanical::Spring {
            on,
            wire_diameter: wire,
            coil_diameter: across,
            turns,
            pitch,
        }),
    }
}

fn part(first: FirstFeature, then: Vec<PlannedTransform>) -> ParametricModel {
    let steps = then.into_iter().enumerate().map(|(i, by)| PlannedFeature {
        name: key(&format!("motion_{i}")),
        work: Work::Move(by),
        origin: StepOrigin::Authored,
    });
    let sizes = [
        ("wire", mm(WIRE)),
        ("outer", mm(12.)),
        ("turns", Formula::number(6.)),
        ("tall", mm(20.)),
        ("up", mm(5.)),
    ];
    let sizes = sizes.map(|(name, value)| (key(name), value));
    let parts = ModelParts {
        parameters: Parameters::new(sizes.to_vec()).unwrap(),
        parts: vec![PlannedPart::single(key("part"), first, steps.collect())],
        ..Default::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

/// A spring that is as tall as an input says
fn driven(on: PlannedPlane) -> FirstFeature {
    let ends = Formula::number(1.9) * of("wire");
    let pitch = (of("tall") - ends) / (of("turns") - Formula::number(0.5));
    let across = of("outer") - of("wire");
    spring(on, [of("wire"), across, of("turns"), pitch])
}

/// Compares the outlines along an axis and beside it. Both are drawn with facets, which the sides show
fn assert_outline(label: &str, [source, file]: &[Solid; 2], axis: V3) {
    let (a, b) = (source.bounds(), file.bounds());
    for (own, other) in [(a.low, b.low), (a.high, b.high)] {
        let off = own - other;
        let along = off.dot(axis);
        assert!(
            along.abs() < 1e-6 && (off - axis * along).len() < 0.1,
            "{label}: {a:?} and {b:?}"
        );
    }
}

#[test]
fn free_length_drives_height_and_pitch() {
    let model = part(driven(PlannedPlane::xy()), vec![]);
    for (name, values) in [
        ("tall", [14., 28.]),
        ("wire", [0.8, 1.6]),
        ("outer", [9., 20.]),
        ("turns", [4., 9.5]),
    ] {
        for value in values {
            let both = after(&model, name, value);
            let label = format!("{name} = {value}");
            assert_outline(&label, &both, UP);
            let tall = if name == "tall" { value } else { 20. };
            assert!((both[1].bounds().size().z - tall).abs() < 1e-6, "{label}");
        }
    }
}

#[test]
fn turns_stay_on_the_source_when_the_pitch_changes() {
    let model = part(driven(PlannedPlane::xy()), vec![]);
    let [_, file] = after(&model, "tall", 28.);
    // along a line beside the axis, the wire comes back after each pitch
    let pitch = (28. - 1.9 * WIRE) / 5.5;
    let middle = 0.5 * (12. - WIRE);
    let inside = |z: f64| file.contains(v3(middle, 0., z));
    let steps = 2800;
    let mut starts = vec![];
    for i in 1..steps {
        let z = 28. * f64::from(i) / f64::from(steps);
        if inside(z) && !inside(z - 28. / f64::from(steps)) {
            starts.push(z);
        }
    }
    let gaps: Vec<_> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.len() >= 4, "{starts:?}");
    let rest = &gaps[1..];
    assert!(
        rest.iter().all(|gap| (gap - pitch).abs() < 0.03),
        "{gaps:?}"
    );
}

#[test]
fn a_driven_way_along_the_axis_carries_the_coil() {
    let turn = PlannedTransform::RotateAxis {
        axis: CardinalAxis::PosX,
        angle: Formula::degrees(90.),
    };
    let along = PlannedTransform::Translate([mm(3.), -of("up"), mm(2.)]);
    let model = part(driven(PlannedPlane::xy()), vec![turn, along]);
    for value in [2., 9.] {
        let both = after(&model, "up", value);
        assert_outline("up", &both, BACK);
        assert!((both[1].bounds().high.y + value).abs() < 1e-6);
    }
    let both = after(&model, "tall", 26.);
    assert_outline("tall", &both, BACK);
}

#[test]
fn a_driven_way_across_the_axis_is_refused() {
    let across = PlannedTransform::Translate([of("up"), mm(0.), mm(0.)]);
    let model = part(driven(PlannedPlane::xy()), vec![across]);
    let built = model.rebuild().unwrap();
    let why = crate::write_fusion(&built, &key("part"), HistoryMode::Strict).unwrap_err();
    let why = format!("{why:?}");
    assert!(
        why.contains("moves the axis of the spring sideways"),
        "{why}"
    );
}
