//! Edits to both sections of the hollow loft.

mod support;

use feruscad::{ParametricModel, Printer, Status};
use feruscad_models::Funnel;
use support::{edit, key, read, rebuilds_as};

fn captured() -> ParametricModel {
    let design = read::<Funnel>(&[])
        .parametric(&Printer::unmeasured())
        .unwrap();
    support::captured(design.to_parametric().unwrap(), &[])
}

#[test]
fn every_length_edits_alone_and_together() {
    let defaults = read::<Funnel>(&[]);
    let before = rebuilds_as(&captured(), &defaults);
    let mut model = before.clone();
    let mut together = Vec::new();
    for (name, value) in [
        ("width", 100.0),
        ("spout", 18.0),
        ("neck", 35.0),
        ("wall", 2.0),
    ] {
        let input = format!("{name}={value}mm");
        let one = read::<Funnel>(std::slice::from_ref(&input));
        rebuilds_as(&edit(&before, name, value), &one);
        together.push(input);
        model = edit(&model, name, value);
    }
    rebuilds_as(&model, &read::<Funnel>(&together));
}

#[test]
fn each_bound_fails_and_recovers() {
    let defaults = read::<Funnel>(&[]);
    let before = rebuilds_as(&captured(), &defaults);
    for (name, min, max, original) in [
        ("width", 40.0, 160.0, defaults.width),
        ("spout", 10.0, 30.0, defaults.spout),
        ("neck", 5.0, 60.0, defaults.neck),
        ("wall", 1.2, 3.0, defaults.wall),
    ] {
        for (side, value) in [("min", min - 0.01), ("max", max + 0.01)] {
            let bad = edit(&before, name, value).rebuild().unwrap();
            let bound = key(&format!("{name}_{side}"));
            assert!(matches!(
                bad.model().status(&bound).unwrap(),
                Status::Failed { .. }
            ));
            rebuilds_as(&edit(bad.model(), name, original.in_mm()), &defaults);
        }
    }
}
