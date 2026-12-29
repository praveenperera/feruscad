//! Edit both threads and their clearance without rerunning the Rust builder.

use feruscad::{Check, Formula, Key, ParametricCapture, ParametricModel, Printer, Status, mm};
use feruscad_models::{Model, Screw};

const USUAL: [f64; 4] = [12.0, 1.75, 30.0, 0.4];
const RANGES: [(&str, f64, f64); 4] = [
    ("diameter", 8.0, 20.0),
    ("pitch", 1.5, 3.0),
    ("length", 25.0, 100.0),
    ("clearance", 0.3, 0.8),
];

fn screw([diameter, pitch, length, clearance]: [f64; 4]) -> Screw {
    Screw {
        diameter: mm(diameter),
        pitch: mm(pitch),
        length: mm(length),
        clearance: mm(clearance),
    }
}

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn captured() -> ParametricModel {
    let design = screw(USUAL).parametric(&Printer::unmeasured()).unwrap();
    let model = match design.to_parametric().unwrap() {
        ParametricCapture::Complete(model) => model,
        ParametricCapture::Partial(partial) => panic!("{:?}", partial.omissions()),
    };
    for transfer in model.transfers() {
        assert!(!transfer.outcome.is_loss(), "{transfer:?}");
    }
    assert_eq!(model.requirements().len(), 9);
    model
}

#[track_caller]
fn rebuilds_as(model: &ParametricModel, sizes: [f64; 4]) -> ParametricModel {
    let rebuilt = model.rebuild().unwrap();
    let fresh = screw(sizes).build(&Printer::unmeasured()).unwrap();
    assert_eq!(fresh.parts().len(), 2);
    assert_eq!(rebuilt.parts().len(), 2);
    for (name, expected) in ["screw", "nut"].into_iter().zip(fresh.parts()) {
        assert_eq!(expected.name().as_str(), name);
        let part = rebuilt.part(&key(name)).unwrap();
        let bodies = expected.bodies();
        let solid = bodies[0].solid();
        let volume = solid.volume().in_mm3();
        assert!(
            (part.volume() - volume).abs() < 1e-6,
            "{name} {sizes:?}: {} vs {volume}",
            part.volume()
        );
        for (own, wanted) in [
            (part.bounds().low, solid.bounds().low()),
            (part.bounds().high, solid.bounds().high()),
        ] {
            assert!(
                own.distance_to(wanted.into()) < 1e-9,
                "{name} {sizes:?}: {own:?}"
            );
        }
    }
    for (req, status) in rebuilt.model().requirements() {
        assert_eq!(status, &Status::Measured, "{} {sizes:?}", req.name);
    }
    let fit = model
        .requirements()
        .find(|(req, _)| req.name == key("screw_nut_clearance"))
        .unwrap()
        .0;
    let Check::Clearance {
        between,
        gap,
        within,
        ..
    } = &fit.check
    else {
        panic!("missing thread clearance");
    };
    assert_eq!(between, &[key("screw"), key("nut")]);
    let value = |formula| model.parameters().value_of(formula).unwrap().value;
    assert_eq!(value(gap), sizes[3] / 2.0);
    assert_eq!(value(within), 0.05);
    rebuilt.model().clone()
}

#[test]
fn both_threads_follow_each_edit_and_return_to_defaults() {
    let before = rebuilds_as(&captured(), USUAL);
    for (i, (name, min, max)) in RANGES.into_iter().enumerate() {
        let mut model = before.clone();
        let mut sizes = USUAL;
        for size in [min, max, USUAL[i]] {
            sizes[i] = size;
            let edited = model.with_parameter(&key(name), Formula::mm(size)).unwrap();
            for (req, status) in edited.requirements() {
                assert!(
                    matches!(
                        status,
                        Status::Invalidated {
                            held_before: true,
                            ..
                        }
                    ),
                    "{}: {status:?}",
                    req.name
                );
            }
            model = rebuilds_as(&edited, sizes);
        }
    }
}

#[test]
fn editing_past_either_bound_fails_its_formula() {
    let model = captured();
    for (name, min, max) in RANGES {
        for (side, size) in [("min", min - 0.01), ("max", max + 0.01)] {
            let edited = model.with_parameter(&key(name), Formula::mm(size)).unwrap();
            let rebuilt = edited.rebuild().unwrap();
            let bound = key(&format!("{name}_{side}"));
            let (req, status) = rebuilt
                .model()
                .requirements()
                .find(|(req, _)| req.name == bound)
                .unwrap();
            assert!(matches!(req.check, Check::Formula { .. }));
            assert!(
                matches!(status, Status::Failed { .. }),
                "{bound}: {status:?}"
            );
        }
    }
}
