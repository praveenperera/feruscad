//! Differential SDK capture, edit and archive tests for choices, manufacturing and motion.
#![cfg(not(target_arch = "wasm32"))]

#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
use archive_helper::*;

use feruscad::{
    Area, Brim, Check, Clearance, Design, Direction, Exceptions, Fit, Formula, Input, InputValue,
    Key, Length, Motion, Name, ParamScope, ParametricModel, Part, PartFit, Point3, Printer, Pushed,
    Solid, Status, Subject, Supports, Verdict, mm,
};
use feruscad_files::parametric::PlannedSupports;

const Z: Length = Length::ZERO;
fn key(name: &str) -> Key {
    name.parse().unwrap()
}
fn capture(design: &Design) -> ParametricModel {
    design.to_parametric().unwrap().into_complete().unwrap()
}

fn compare_geometry(model: &ParametricModel, fresh: &Design) {
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(rebuilt.parts().len(), fresh.parts().len());
    for (actual, part) in rebuilt.parts().iter().zip(fresh.parts()) {
        let bodies = part.bodies();
        let expected = bodies[0].solid();
        let solid = &actual.single_body().unwrap().solid;
        assert!(
            solid
                .bounds()
                .low
                .distance_to(expected.bounds().low().into())
                < 1e-7
        );
        assert!(
            solid
                .bounds()
                .high
                .distance_to(expected.bounds().high().into())
                < 1e-7
        );
        assert!((solid.volume() - expected.volume().in_mm3()).abs() < 1e-6);
    }
}

fn cube(name: &str) -> Part {
    Part::new(
        name,
        &Solid::block(mm(4.), mm(4.), mm(4.), Point3::ORIGIN).unwrap(),
    )
    .unwrap()
}

#[test]
fn lookup_keeps_inactive_formulas_and_choice_inputs() {
    let make = |selected: &str, base: f64| {
        let mut scope = ParamScope::new();
        let size = scope
            .declare_choice("size", ["small", "large"], selected)
            .unwrap();
        let driver = scope.declare("base", mm(base), mm(1.)..=mm(10.)).unwrap();
        let length = scope
            .lookup(
                "length",
                &size,
                [("large", &driver * 2.), ("small", driver.dim())],
            )
            .unwrap();
        let ratio = scope
            .lookup("ratio", &size, [("small", 1.), ("large", 1.5)])
            .unwrap();
        let width = scope.derive("width", &length * &ratio).unwrap();
        let solid = Solid::block_dim(&width, mm(4.), mm(4.), Point3::ORIGIN).unwrap();
        let design = Design::new(
            &Printer::unmeasured(),
            vec![Part::new("bar", &solid).unwrap(), cube("other")],
            vec![],
            vec![],
        )
        .unwrap()
        .with_inputs(vec![Input::new(
            "size",
            InputValue::Choice(selected.into()),
        )])
        .with_parameters(&scope)
        .unwrap();
        assert_eq!(
            design
                .inputs()
                .iter()
                .filter(|i| i.name() == "size")
                .count(),
            1
        );
        (design, solid, scope)
    };
    let (initial, solid, scope) = make("small", 3.);
    let solo = solid
        .to_parametric_in(&Name::new("bar").unwrap(), &scope)
        .unwrap()
        .into_complete()
        .unwrap();
    let choice = key("size");
    let model = reopen(&capture(&initial));
    assert!(model.parts()[0].affected_by(model.parameters(), &choice));
    assert!(!model.parts()[1].affected_by(model.parameters(), &choice));
    assert!(model.with_choice(&choice, "missing").is_err());
    for model in [model, reopen(&solo)] {
        let edited = model
            .with_choice(&choice, "large")
            .unwrap()
            .with_parameter(&key("base"), Formula::mm(5.))
            .unwrap();
        let (fresh, expected, _) = make("large", 5.);
        assert_eq!(edited.parameters().value(&key("width")).unwrap().value, 15.);
        assert_eq!(
            edited.rebuild().unwrap().parts()[0].bounds().high.x,
            expected.bounds().high().x.in_mm()
        );
        if edited.parts().len() == 2 {
            compare_geometry(&reopen(&edited), &fresh);
        }
    }
}

#[test]
fn rejected_tables_leave_the_scope_usable() {
    let mut scope = ParamScope::new();
    let choice = scope.declare_choice("size", ["a", "b"], "a").unwrap();
    assert!(scope.lookup("width", &choice, [("a", mm(1.))]).is_err());
    assert!(
        scope
            .fit_gap_of("gap", &Printer::unmeasured(), &choice)
            .is_err()
    );
    let mut other = ParamScope::new();
    assert!(
        other
            .lookup("width", &choice, [("a", mm(1.)), ("b", mm(2.))])
            .is_err()
    );
    assert_eq!(
        scope
            .lookup("width", &choice, [("a", mm(1.)), ("b", mm(2.))])
            .unwrap()
            .value(),
        mm(1.)
    );
}

fn verdict(
    model: &ParametricModel,
    fresh: &Design,
    subject: Subject,
    passes: bool,
) -> ParametricModel {
    compare_geometry(model, fresh);
    let rebuilt = model.rebuild().unwrap();
    let (requirement, status) = rebuilt
        .model()
        .requirements()
        .find(|(r, _)| matches!(r.check, Check::Clearance { .. }))
        .unwrap();
    let p = model.parameters();
    assert_eq!(
        p.is_fit_of(&requirement.name),
        subject == Subject::Clearance
    );
    assert_eq!(
        p.is_keeps_clear(&requirement.name),
        subject == Subject::Motion
    );
    let answers = match fresh.clone().verify(&Exceptions::none()) {
        Ok(v) => v.report().answers.clone(),
        Err(e) => e.report.answers,
    };
    let answer = answers.iter().find(|a| a.subject == subject).unwrap();
    assert!(
        matches!(
            (passes, answer.verdict, status),
            (true, Verdict::Holds(_), Status::Measured)
                | (false, Verdict::Fails(_), Status::Failed { .. })
        ),
        "{answer:?} vs {status:?}"
    );
    rebuilt.model().clone()
}

#[test]
fn choice_fit_changes_geometry_and_invalidates_the_pulled_check() {
    let printer = Printer::unmeasured().with_gap(Fit::Snug, mm(0.12)).unwrap();
    let make = |selected| {
        let mut scope = ParamScope::new();
        let class = scope
            .declare_choice("class", ["snug", "loose"], selected)
            .unwrap();
        let gap = scope.fit_gap_of("gap", &printer, &class).unwrap();
        let width = scope.derive("width", &gap + mm(4.)).unwrap();
        let a = cube("base");
        let b = Part::new(
            "cap",
            &Solid::block_dim(&width, mm(4.), mm(4.), (Z, Z, mm(4.))).unwrap(),
        )
        .unwrap();
        let fit = PartFit::fit_dim(&a, &b, &gap)
            .unwrap()
            .pulled((Z, Z, mm(0.12)))
            .unwrap();
        Design::new(&printer, vec![a, b], vec![fit], vec![])
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let mut model = reopen(&capture(&make("snug")));
    for (selected, class, pass) in [
        ("snug", Fit::Snug, true),
        ("loose", Fit::Loose, false),
        ("snug", Fit::Snug, true),
    ] {
        if model.parameters().selected(&key("class")) != Some(selected) {
            model = model.with_choice(&key("class"), selected).unwrap();
            assert!(matches!(
                model.requirements().next().unwrap().1,
                Status::Invalidated { .. }
            ));
        }
        assert_eq!(
            model.parameters().value(&key("gap")).unwrap().value,
            printer.gap(class).in_mm()
        );
        model = verdict(&reopen(&model), &make(selected), Subject::Clearance, pass);
    }
}

#[test]
fn sweep_detects_an_obstacle_between_clear_endpoints() {
    let make = |y| {
        let mut scope = ParamScope::new();
        let offset = scope.declare("offset", mm(y), Z..=mm(10.)).unwrap();
        let slider = cube("slider");
        let stop = Part::new(
            "stop",
            &Solid::block_dim(mm(1.), mm(4.), mm(4.), (mm(10.), &offset, Z)).unwrap(),
        )
        .unwrap();
        let motion = Motion::new(Z, mm(20.))
            .unwrap()
            .with_part(&slider, &[Pushed::along(Direction::X)])
            .unwrap()
            .with_part(&stop, &[])
            .unwrap();
        Design::new(
            &Printer::unmeasured(),
            vec![slider, stop],
            vec![],
            vec![motion.keeps_clear(mm(0.5)).unwrap()],
        )
        .unwrap()
        .with_parameters(&scope)
        .unwrap()
    };
    let mut model = reopen(&capture(&make(6.)));
    for (y, pass) in [(6., true), (0., false), (6., true)] {
        model = model
            .with_parameter(&key("offset"), Formula::mm(y))
            .unwrap();
        model = verdict(&reopen(&model), &make(y), Subject::Motion, pass);
    }
}

#[test]
fn printing_policies_and_symbolic_bed_position_survive_edits() {
    let mut scope = ParamScope::new();
    let x = scope.declare("x", mm(10.), Z..=mm(30.)).unwrap();
    let auto = cube("auto")
        .with_supports(Supports::Off)
        .unwrap()
        .with_auto_supports()
        .unwrap()
        .with_brim(Brim::Auto)
        .unwrap()
        .with_spot_dim(2, (&x, mm(-4.)))
        .unwrap()
        .with_most_overhang(Area::mm2(3.))
        .unwrap()
        .with_least_contact(Area::mm2(12.))
        .unwrap()
        .with_most_reach(mm(6.))
        .unwrap()
        .with_body_gap(Clearance::new(mm(0.35)).unwrap())
        .unwrap();
    let on = cube("on")
        .with_plate(3)
        .unwrap()
        .with_brim(Brim::On)
        .unwrap()
        .with_auto_supports()
        .unwrap()
        .with_supports(Supports::FromBed)
        .unwrap();
    let off = cube("off")
        .with_spot(1, (mm(4.), mm(5.)))
        .unwrap()
        .with_brim(Brim::Off)
        .unwrap()
        .with_body_gap(Fit::Sliding)
        .unwrap();
    let design = Design::new(&Printer::unmeasured(), vec![auto, on, off], vec![], vec![])
        .unwrap()
        .with_parameters(&scope)
        .unwrap();
    let model = reopen(&capture(&design));
    let parts = model.parts();
    let m = &parts[0].manufacturing;
    assert!(m.auto_supports && m.auto_brim);
    assert_eq!(m.brim, None);
    assert_eq!(m.plate, Some(2));
    assert_eq!(m.spot, Some([Formula::of(x.key()), Formula::mm(-4.)]));
    assert_eq!(m.most_overhang, Some(Formula::fixed(Area::mm2(3.))));
    assert_eq!(m.least_contact, Some(Formula::fixed(Area::mm2(12.))));
    assert_eq!(m.most_reach, Some(Formula::mm(6.)));
    assert_eq!(m.body_gap, Some(Formula::mm(0.35)));
    assert!(parts[0].print_settings.is_none());
    assert_eq!(parts[1].manufacturing.brim, Some(true));
    assert_eq!(parts[1].manufacturing.plate, Some(3));
    assert!(!parts[1].manufacturing.auto_supports);
    assert_eq!(
        parts[1].print_settings.as_ref().unwrap().supports,
        Some(PlannedSupports::FromBed)
    );
    assert_eq!(parts[2].manufacturing.brim, Some(false));
    assert_eq!(
        parts[2].manufacturing.spot,
        Some([Formula::mm(4.), Formula::mm(5.)])
    );
    assert_eq!(
        model
            .parameters()
            .value_of(parts[2].manufacturing.body_gap.as_ref().unwrap())
            .unwrap()
            .value,
        0.2
    );
    assert!(parts[0].affected_by(model.parameters(), x.key()));
    assert!(!parts[1].affected_by(model.parameters(), x.key()));
    let moved = model.with_parameter(x.key(), Formula::mm(20.)).unwrap();
    assert_eq!(
        moved
            .parameters()
            .value_of(&parts[0].manufacturing.spot.as_ref().unwrap()[0])
            .unwrap()
            .value,
        20.
    );
}

#[test]
fn fixed_classes_reuse_calibration_and_measure_symbolic_pulls() {
    let printer = Printer::unmeasured()
        .with_gap(Fit::Press, mm(-0.1))
        .unwrap();
    for class in Fit::ALL {
        let make = |shift: f64| {
            let mut scope = ParamScope::new();
            let pull = scope.declare("pull", mm(shift), mm(-1.)..=mm(1.)).unwrap();
            scope.printer_gap("target", &printer, class).unwrap();
            let a = cube("base");
            let b = cube("cap").with_place((Z, Z, mm(4.))).unwrap();
            let fit = PartFit::of_class(&a, &b, class, Point3::ORIGIN)
                .unwrap()
                .pulled_dim((Z, Z, &pull))
                .unwrap();
            Design::new(&printer, vec![a, b], vec![fit], vec![])
                .unwrap()
                .with_parameters(&scope)
                .unwrap()
        };
        let gap = printer.gap(class).in_mm();
        let initial = make(gap);
        let model = reopen(&capture(&initial));
        let target = Formula::of(&key("target"));
        assert!(model.requirements().any(
            |(r, _)| matches!(&r.check,Check::Clearance{gap, pulled:Some(_),..} if gap == &target)
        ));
        let passed = verdict(&model, &initial, Subject::Clearance, true);
        let edited = passed
            .with_parameter(&key("pull"), Formula::mm(gap + 0.3))
            .unwrap();
        verdict(&edited, &make(gap + 0.3), Subject::Clearance, false);
    }
}
