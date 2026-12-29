//! The box with a lid as a model whose lengths can be edited without the program

use feruscad::{
    Check, Exceptions, Fit, Formula, Key, Length, Name, ParametricCapture, ParametricModel,
    Printer, Solid, Status, Subject, Verdict, mm,
};
use feruscad_models::{Model, Starter};

const USUAL: [f64; 4] = [60.0, 40.0, 25.0, 2.0];

fn starter([width, depth, height, wall]: [f64; 4]) -> Starter {
    Starter {
        width: mm(width),
        depth: mm(depth),
        height: mm(height),
        wall: mm(wall),
        fit: Fit::Sliding,
    }
}

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn captured() -> ParametricModel {
    let design = starter(USUAL).parametric(&Printer::unmeasured()).unwrap();
    let ParametricCapture::Complete(model) = design.to_parametric().unwrap() else {
        panic!("Starter lost authored intent");
    };
    model
}

/// The solids that the program builds from plain lengths
fn fresh(sizes: [f64; 4]) -> [Solid; 2] {
    let design = starter(sizes).build(&Printer::unmeasured()).unwrap();
    let solids: Vec<Solid> = design
        .parts()
        .iter()
        .map(|part| part.bodies()[0].solid().clone())
        .collect();
    solids.try_into().unwrap()
}

#[track_caller]
fn rebuilds_as(model: &ParametricModel, sizes: [f64; 4]) {
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(
        rebuilt.model().status(&key("base_lid_fit_of")).unwrap(),
        &Status::Measured
    );
    for (name, solid) in ["base", "lid"].into_iter().zip(fresh(sizes)) {
        let part = rebuilt.part(&key(name)).unwrap();
        let (volume, bounds) = (solid.volume().in_mm3(), solid.bounds());
        assert!(
            (part.volume() - volume).abs() < 1e-6,
            "{name}: {} and {volume}",
            part.volume()
        );
        for (own, wanted) in [
            (part.bounds().low, bounds.low()),
            (part.bounds().high, bounds.high()),
        ] {
            assert!(own.distance_to(wanted.into()) < 1e-9, "{name}: {own:?}");
        }
        let centroid = part.single_body().unwrap().solid.centroid();
        assert!(
            centroid.distance_to(solid.centroid().into()) < 1e-6,
            "{name}"
        );
    }
}

#[test]
fn every_length_edits_like_a_fresh_build() {
    let model = captured();
    let base = 60.0 * 40.0 * 25.0 - 56.0 * 36.0 * 23.0;
    let before = model.rebuild().unwrap();
    assert!((before.part(&key("base")).unwrap().volume() - base).abs() < 1e-6);
    rebuilds_as(&model, USUAL);

    let mut sizes = USUAL;
    let mut edited = model.clone();
    for (row, (name, size)) in [
        ("width", 80.0),
        ("depth", 55.0),
        ("height", 32.0),
        ("wall", 3.5),
    ]
    .into_iter()
    .enumerate()
    {
        let mut one = USUAL;
        (one[row], sizes[row]) = (size, size);
        let formula = Formula::mm(size);
        rebuilds_as(
            &model.with_parameter(&key(name), formula.clone()).unwrap(),
            one,
        );
        edited = edited.with_parameter(&key(name), formula).unwrap();
        rebuilds_as(&edited, sizes);
    }
    let base = 80.0 * 55.0 * 32.0 - 73.0 * 48.0 * 28.5;
    let after = edited.rebuild().unwrap();
    assert!((after.part(&key("base")).unwrap().volume() - base).abs() < 1e-6);
}

#[test]
fn the_lid_keeps_its_turn_for_the_bed_and_its_clearance() {
    let model = captured();
    let fit = key("base_lid_fit_of");
    let rebuilt = model.rebuild().unwrap();
    let print = |part: &str| rebuilt.part(&key(part)).unwrap().print;
    assert_eq!(print("base"), None);
    let [x, y, z, origin] = print("lid").unwrap().map().columns();
    assert_eq!([x.x, y.y, z.z], [1.0, -1.0, -1.0]);
    assert_eq!([origin.x, origin.y, origin.z], [0.0; 3]);
    assert_eq!(rebuilt.model().status(&fit).unwrap(), &Status::Measured);
    assert!(model.parameters().is_fit_of(&fit));
    let asked = model.requirements().find(|(own, _)| own.name == fit);
    assert!(matches!(
        asked.unwrap().0.check,
        Check::Clearance {
            pulled: Some(_),
            ..
        }
    ));
}

#[test]
fn a_shallow_box_loses_clearance_even_after_lifting_the_lid() {
    // All in-range sizes leave room. Below the height range the lip can hit the floor.
    let fit = key("base_lid_fit_of");
    let before = captured().rebuild().unwrap();
    for (height, passes) in [(10., true), (4.1, false)] {
        let model = before
            .model()
            .with_parameter(&key("height"), Formula::mm(height))
            .unwrap();
        assert!(matches!(
            model.status(&fit).unwrap(),
            Status::Invalidated { .. }
        ));
        let rebuilt = model.rebuild().unwrap();
        let fresh = starter([60., 40., height, 2.])
            .build(&Printer::unmeasured())
            .unwrap();
        let report = match fresh.verify(&Exceptions::none()) {
            Ok(good) => good.report().clone(),
            Err(bad) => bad.report,
        };
        let answer = report
            .answers
            .iter()
            .find(|a| a.subject == Subject::Clearance)
            .unwrap();
        assert!(
            matches!(
                (
                    passes,
                    answer.verdict,
                    rebuilt.model().status(&fit).unwrap()
                ),
                (true, Verdict::Holds(_), Status::Measured)
                    | (false, Verdict::Fails(_), Status::Failed { .. })
            ),
            "{answer:?}"
        );
    }
}

#[test]
fn ranges_follow_the_inputs_of_the_program() {
    let model = captured();
    // CAD files other than those of FreeCAD have no such formula
    assert!(!format!("{:?}", model.parts()).contains("Maximum"));
    let names: Vec<&str> = model
        .requirements()
        .map(|(own, _)| own.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "width_min",
            "width_max",
            "depth_min",
            "depth_max",
            "height_min",
            "height_max",
            "wall_min",
            "wall_max",
            "base_lid_fit_of",
        ]
    );
    let thick = model
        .with_parameter(&key("wall"), Formula::mm(6.0))
        .unwrap();
    let rebuilt = thick.rebuild().unwrap();
    assert!(matches!(
        rebuilt.model().status(&key("wall_max")).unwrap(),
        Status::Failed { .. }
    ));
    assert_eq!(
        rebuilt.model().status(&key("wall_min")).unwrap(),
        &Status::Measured
    );
    let too_thick = Starter {
        wall: Length::mm(6.0),
        ..starter(USUAL)
    };
    assert!(too_thick.parametric(&Printer::unmeasured()).is_err());
}

#[test]
fn only_the_design_has_the_scope_of_its_parts() {
    let printer = Printer::unmeasured();
    let design = starter(USUAL).parametric(&printer).unwrap();
    for part in design.parts() {
        let body = &part.bodies()[0];
        let name = Name::new("alone").unwrap();
        // the parameters come from a scope that is gone, so only the design can give them
        assert!(body.solid().to_parametric(&name).is_err());
    }
    let inputs: Vec<String> = design
        .inputs()
        .iter()
        .map(|own| format!("{}={}", own.name(), own.value()))
        .collect();
    assert_eq!(
        inputs,
        ["width=60mm", "depth=40mm", "height=25mm", "wall=2mm"]
    );
    let plain = starter(USUAL).build(&printer).unwrap();
    assert!(plain.inputs().is_empty());
    let names: Vec<&str> = plain
        .parts()
        .iter()
        .map(|own| own.name().as_str())
        .collect();
    assert_eq!(names, ["base", "lid"]);
}
