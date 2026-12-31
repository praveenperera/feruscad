//! Fits whose walls are drawn in the same place

use feruscad::{
    Answer, Color, Design, DesignedFit, DesignedGap, Direction, Exceptions, FaultCode, Filament,
    Fit, GapBasis, Joint, Part, PartFit, Plane, Point3, Printer, Report, Seam, Sides, Solid,
    Subject, Verdict, mm,
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn block(size: [f64; 3], middle: Point3) -> Solid {
    let [x, y, z] = size.map(mm);
    Solid::block(x, y, z, middle).unwrap()
}

fn gap_of(own: f64) -> feruscad::Clearance {
    feruscad::Clearance::new(mm(own)).unwrap()
}

fn part(name: &str, solid: &Solid) -> Part {
    Part::new(name, solid).unwrap()
}

/// Two blocks beside each other, `gap` mm apart or that deep in each other below zero
fn beside(gap: f64) -> [Part; 2] {
    [
        part("left", &block([10.0; 3], at(0.0, 0.0, 5.0))),
        part("right", &block([10.0; 3], at(10.0 + gap, 0.0, 5.0))),
    ]
}

/// A base of 20 x 20 x 10 mm with a pocket of 10 x 10 mm that is 5 mm deep, and a peg in it that has
/// `side` mm of room on each side and `floor` mm below it
fn in_pocket(side: [f64; 2], floor: f64) -> [Part; 2] {
    let pocket = block([10.0, 10.0, 10.0], at(0.0, 0.0, 10.0));
    let base = block([20.0, 20.0, 10.0], at(0.0, 0.0, 5.0));
    let [x, y] = side.map(|own| 10.0 - 2.0 * own);
    [
        part("base", &base.cut(&pocket).unwrap()),
        part("peg", &block([x, y, 12.0], at(0.0, 0.0, 11.0 + floor))),
    ]
}

fn told(printer: &Printer, parts: [Part; 2], fit: PartFit) -> Report {
    let design = Design::new(printer, parts.to_vec(), vec![fit], vec![]).unwrap();
    match design.verify(&Exceptions::none()) {
        Ok(verified) => verified.report().clone(),
        Err(refused) => refused.report,
    }
}

fn meets(parts: [Part; 2]) -> Report {
    let fit = PartFit::line_to_line(&parts[0], &parts[1]).unwrap();
    told(&Printer::unmeasured(), parts, fit)
}

fn of(report: &Report, subject: Subject) -> Vec<&Answer> {
    let all = report.answers.iter();
    all.filter(|own| own.subject == subject && own.parts.len() == 2)
        .collect()
}

fn verdicts(report: &Report, subject: Subject) -> Vec<bool> {
    let own = of(report, subject);
    assert!(!own.is_empty(), "{report}");
    own.iter().map(|own| own.verdict.is_holds()).collect()
}

#[test]
fn a_chosen_gap_has_a_fit_that_checks_it() {
    for (gap, kind) in [
        (0.05, DesignedFit::Clearance),
        (0.02, DesignedFit::Clearance),
        (0.0, DesignedFit::LineToLine),
        (-0.01, DesignedFit::Interference),
        (-0.05, DesignedFit::Interference),
    ] {
        let chosen = DesignedGap::new(gap, GapBasis::PerSide).unwrap();
        assert_eq!(chosen.checked_as(), kind);
        // a profile with other gaps for its classes changes nothing about it
        let printer = Printer::unmeasured().with_gap(Fit::Loose, mm(0.7)).unwrap();
        for (drawn, holds) in [(gap, true), (gap + 0.05, false), (gap - 0.05, false)] {
            let parts = beside(drawn);
            let fit = PartFit::of_gap(&parts[0], &parts[1], chosen).unwrap();
            let report = told(&printer, parts, fit);
            assert_eq!(verdicts(&report, Subject::Clearance), [holds], "{report}");
        }
    }
    let parts = beside(-0.015);
    let chosen = DesignedGap::new(0.02, GapBasis::PerSide).unwrap();
    let fit = PartFit::of_gap(&parts[0], &parts[1], chosen).unwrap();
    assert_eq!(
        verdicts(
            &told(&Printer::unmeasured(), parts, fit),
            Subject::Clearance
        ),
        [false]
    );
    let both = DesignedGap::new(0.1, GapBasis::Total).unwrap();
    let parts = beside(0.05);
    let fit = PartFit::of_gap(&parts[0], &parts[1], both).unwrap();
    assert_eq!(
        fit,
        PartFit::clearance(&parts[0], &parts[1], gap_of(0.05)).unwrap()
    );
}

#[test]
fn nominal_depth_counts_corners_and_respects_probe_resolution() {
    let report = meets(in_pocket([-0.019; 2], 0.0));
    assert_eq!(verdicts(&report, Subject::Clearance), [false], "{report}");
    let parts = beside(-0.0005);
    let fit = PartFit::line_to_line(&parts[0], &parts[1])
        .unwrap()
        .within(gap_of(0.0001))
        .unwrap();
    let report = told(&Printer::unmeasured(), parts, fit);
    assert_eq!(verdicts(&report, Subject::Clearance), [false], "{report}");
}

#[test]
fn walls_in_the_same_place_pass_and_others_do_not() {
    for (gap, fits, overlaps) in [
        (0.0, true, true),
        (0.015, true, true),
        (-0.015, true, true),
        (0.05, false, true),
        (-0.05, false, false),
    ] {
        let report = meets(beside(gap));
        assert_eq!(
            verdicts(&report, Subject::Clearance),
            [fits],
            "{gap}: {report}"
        );
        assert_eq!(
            verdicts(&report, Subject::Overlap),
            [overlaps],
            "{gap}: {report}"
        );
        assert_eq!(
            report.open().count(),
            usize::from(!fits) + usize::from(!overlaps)
        );
        let clearance = of(&report, Subject::Clearance)[0];
        let asked = clearance.asked.unwrap();
        assert_eq!(asked.designed(), DesignedFit::LineToLine);
        assert_eq!(
            (asked.gap().per_side_mm(), asked.gap().total_mm()),
            (0.0, 0.0)
        );
        assert!(
            clearance
                .to_string()
                .contains("[designed: line-to-line (0), 0 mm per side, 0 mm total]"),
            "{clearance}"
        );
    }
}

#[test]
fn a_wider_allowance_is_taken_and_stays_the_limit() {
    let with = |gap: f64| {
        let parts = beside(gap);
        let fit = PartFit::line_to_line(&parts[0], &parts[1]).unwrap();
        let fit = fit.within(gap_of(0.06)).unwrap();
        told(&Printer::unmeasured(), parts, fit)
    };
    for (gap, fits) in [(0.05, true), (-0.05, true), (0.07, false), (-0.07, false)] {
        let report = with(gap);
        assert_eq!(
            verdicts(&report, Subject::Clearance),
            [fits],
            "{gap}: {report}"
        );
        assert_eq!(
            verdicts(&report, Subject::Overlap),
            [gap > -0.06],
            "{gap}: {report}"
        );
    }
}

#[test]
fn a_round_pin_meets_its_hole_through_the_facets_of_both() {
    let pin = Solid::cylinder(mm(3.0), mm(12.0), at(0.0, 0.0, 0.0)).unwrap();
    let hole = Solid::cylinder(mm(3.0), mm(20.0), at(0.0, 0.0, -5.0)).unwrap();
    let plate = block([20.0, 20.0, 10.0], at(0.0, 0.0, 5.0));
    let parts = [part("plate", &plate.cut(&hole).unwrap()), part("pin", &pin)];
    let report = meets(parts);
    assert_eq!(verdicts(&report, Subject::Clearance), [true], "{report}");
    assert_eq!(verdicts(&report, Subject::Overlap), [true], "{report}");
}

#[test]
fn bought_parts_pieces_and_pins_meet_line_to_line_too() {
    let [left, _] = beside(0.0);
    let bought = Part::reference("bearing", &block([10.0; 3], at(10.0, 0.0, 5.0))).unwrap();
    let report = meets([left.clone(), bought]);
    assert_eq!(report.open().count(), 0, "{report}");

    let long = block([10.0, 40.0, 10.0], at(10.0, 0.0, 5.0));
    let split = Part::split(
        "rail",
        &long,
        vec![
            Seam::new(
                Plane::facing(at(0.0, 0.0, 0.0), Direction::Y).unwrap(),
                Joint::Flat,
            )
            .unwrap(),
        ],
    )
    .unwrap();
    let fit = PartFit::line_to_line(&left, split.piece(1).unwrap()).unwrap();
    let whole = PartFit::line_to_line(&left, &split).unwrap();
    let printer = Printer::unmeasured();
    let parts = [left.clone(), split.clone()];
    let design = Design::new(
        &printer,
        parts.to_vec(),
        vec![whole.clone(), fit.clone()],
        vec![],
    )
    .unwrap();
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    let replay = partial.into_partial_model().rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, feruscad::Status::Unchecked))
    );
    let report = told(&printer, parts, whole);
    assert_eq!(
        of(&report, Subject::Clearance)[0].verdict,
        Verdict::NotSupported
    );

    let design = Design::new(
        &Printer::unmeasured(),
        vec![left.clone(), split.clone()],
        vec![fit.clone()],
        vec![],
    )
    .unwrap();
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let replay = model.rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, feruscad::Status::Measured))
    );
    let report = told(&Printer::unmeasured(), [left, split], fit);
    let own = of(&report, Subject::Clearance);
    assert!(
        own.iter()
            .any(|own| own.asked.is_some() && own.verdict.is_holds()),
        "{report}"
    );
}

#[test]
fn pin_fit_with_filament_bias_stays_unchecked_on_replay() {
    let printer = Printer::unmeasured()
        .with_material_clearance_bias(feruscad::Material::Petg, mm(0.05))
        .unwrap();
    let petg = Filament::new(1, "PETG", Color::rgb(1, 2, 3)).unwrap();
    let plane = Plane::facing(Point3::ORIGIN, Direction::X).unwrap();
    let seam = Seam::new(plane, Joint::Pins(Default::default())).unwrap();
    let stock = block([100., 20., 10.], at(0., 0., 5.));
    let beam = Part::split("beam", &stock, vec![seam])
        .unwrap()
        .with_filament(&petg)
        .unwrap();
    let fit = PartFit::line_to_line(beam.piece(1).unwrap(), beam.pin(1).unwrap())
        .unwrap()
        .within(gap_of(0.12))
        .unwrap();
    let design = Design::new(&printer, vec![beam], vec![fit], vec![]).unwrap();
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|loss| loss.why.contains("filament data"))
    );
    let built = partial.into_partial_model().rebuild().unwrap();
    assert_eq!(
        built.model().requirements().next().unwrap().1,
        &feruscad::Status::Unchecked
    );
}

#[test]
fn pin_fits_follow_press_and_upright_hole_calibration() {
    let pins = feruscad::Pins {
        gap: Fit::Press.into(),
        upright_holes: true,
        ..Default::default()
    };
    let plane = Plane::facing(Point3::ORIGIN, Direction::X).unwrap();
    let seam = Seam::new(plane, Joint::Pins(pins)).unwrap();
    let stock = block([100., 20., 10.], at(0., 0., 5.));
    let beam = Part::split("beam", &stock, vec![seam]).unwrap();
    let fit = PartFit::line_to_line(beam.piece(1).unwrap(), beam.pin(1).unwrap())
        .unwrap()
        .within(gap_of(0.15))
        .unwrap();
    let design = Design::new(&Printer::unmeasured(), vec![beam], vec![fit], vec![]).unwrap();
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let built = model.rebuild().unwrap();
    let (req, status) = built.model().requirements().next().unwrap();
    assert_eq!(status, &feruscad::Status::Measured);
    let mut wider = model.printer().unwrap();
    wider.hole_compensation = 0.6;
    let mut tighter = model.printer().unwrap();
    tighter.press = -0.4;
    for printer in [wider, tighter] {
        let changed = model.with_printer(printer).unwrap();
        let (edited, report) = changed.rebuild_from(&built).unwrap();
        assert!(report.rechecked_requirements.contains(&req.name));
        let full = changed.rebuild().unwrap();
        assert_eq!(
            edited.model().status(&req.name),
            full.model().status(&req.name)
        );
        assert!(matches!(
            edited.model().status(&req.name).unwrap(),
            feruscad::Status::Failed { .. }
        ));
    }
}

#[test]
fn a_seated_part_never_passes_for_its_floor_alone() {
    let sides = |side: [f64; 2], floor: f64, sides: Sides, within: f64| {
        let parts = in_pocket(side, floor);
        let fit = PartFit::line_to_line(&parts[0], &parts[1]).unwrap();
        let fit = fit.within(gap_of(within)).unwrap();
        told(&Printer::unmeasured(), parts, fit.on_sides(sides).unwrap())
    };
    let (around, along_y) = (Sides::Around(Direction::Z), Sides::Along(Direction::Y));

    let snug = sides([0.0; 2], 0.0, around, 0.02);
    assert_eq!(verdicts(&snug, Subject::SideGap), [true; 4], "{snug}");
    assert_eq!(verdicts(&snug, Subject::Clearance), [true], "{snug}");

    for floor in [0.0, -0.015] {
        let loose = sides([0.1; 2], floor, around, 0.02);
        // the floor alone meets the closest place, and the sides say what it hides
        assert_eq!(verdicts(&loose, Subject::Clearance), [true], "{loose}");
        assert_eq!(verdicts(&loose, Subject::SideGap), [false; 4], "{loose}");
        for own in of(&loose, Subject::SideGap) {
            let gap = own.measured.unwrap().value;
            assert!((gap - 0.1).abs() < 0.021, "{own}");
        }
    }

    // two walls touch, and the other two are asked about
    let tab = sides([0.0, 0.1], 0.0, along_y, 0.02);
    assert_eq!(verdicts(&tab, Subject::SideGap), [false; 2], "{tab}");

    // so deep in the floor that no slide can tell
    let sunk = sides([0.1; 2], -0.04, around, 0.05);
    let own = of(&sunk, Subject::SideGap);
    assert_eq!(own.len(), 4, "{sunk}");
    for own in own {
        assert_eq!(own.verdict, Verdict::NotClear, "{own}");
        assert!(
            own.to_string().contains("deep in each other already"),
            "{own}"
        );
    }
}

#[test]
fn a_clearance_still_refuses_what_contact_would_pass() {
    let [left, right] = beside(0.0);
    let fault = PartFit::clearance(&left, &right, gap_of(0.02)).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoGap);
}

fn printer(fits: &str) -> Printer {
    let text = format!(r#"{{"format": "kit-printer", "version": 1, "fits_mm": {fits}}}"#);
    Printer::parse(&text).unwrap()
}

#[test]
fn pulled_press_at_zero_does_not_measure_the_pocket_floor() {
    let parts = in_pocket([0.3; 2], 0.);
    let fit = PartFit::press(&parts[0], &parts[1])
        .unwrap()
        .pulled(at(0., 0., 1.))
        .unwrap();
    let printer = Printer::unmeasured();
    let design = Design::new(&printer, parts.to_vec(), vec![fit.clone()], vec![]).unwrap();
    let report = told(&printer, parts, fit);
    assert!(matches!(
        of(&report, Subject::Clearance)[0].verdict,
        Verdict::Fails(_)
    ));
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let replay = model.rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, feruscad::Status::Failed { .. }))
    );
}

#[test]
fn touching_walls_definitely_fail_when_hole_allowance_requires_space() {
    let parts = beside(0.);
    let fit = PartFit::line_to_line(&parts[0], &parts[1])
        .unwrap()
        .in_round_hole()
        .unwrap();
    let printer = Printer::unmeasured().with_hole_allowance(mm(0.2)).unwrap();
    let report = told(&printer, parts, fit);
    assert!(matches!(
        of(&report, Subject::Clearance)[0].verdict,
        Verdict::Fails(_)
    ));
}

#[test]
fn small_clearance_uses_the_authored_tolerance_on_replay() {
    let parts = beside(0.02);
    let fit = PartFit::clearance_within(&parts[0], &parts[1], gap_of(0.02), gap_of(0.01)).unwrap();
    let printer = Printer::unmeasured();
    let design = Design::new(&printer, parts.to_vec(), vec![fit.clone()], vec![]).unwrap();
    let report = told(&printer, parts, fit);
    assert_eq!(verdicts(&report, Subject::Clearance), [true], "{report}");
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let replay = model.rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, feruscad::Status::Measured))
    );
}

#[test]
fn press_at_zero_has_the_same_nominal_verdict_on_replay() {
    let parts = beside(0.);
    let fit = PartFit::of_class(&parts[0], &parts[1], Fit::Press, at(2., 0., 0.)).unwrap();
    let printer = Printer::unmeasured();
    let design = Design::new(&printer, parts.to_vec(), vec![fit.clone()], vec![]).unwrap();
    let report = told(&printer, parts, fit);
    let answer = of(&report, Subject::Clearance)[0];
    assert_eq!(answer.asked.unwrap().designed(), DesignedFit::LineToLine);
    assert!(answer.verdict.is_holds(), "{report}");
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    let replay = model.rebuild().unwrap();
    assert!(
        replay
            .model()
            .requirements()
            .any(|(_, s)| matches!(s, feruscad::Status::Measured))
    );
    assert!(
        replay
            .model()
            .requirements()
            .all(|(_, s)| matches!(s, feruscad::Status::Measured))
    );
}

#[test]
fn a_class_without_a_gap_meets_line_to_line_in_place() {
    let class = |printer: &Printer, gap: f64, class: Fit| {
        let parts = beside(gap);
        let [first, second] = &parts;
        let pulled = at(5.0, 0.0, 0.0);
        let fit = PartFit::of_class(first, second, class, pulled).unwrap();
        let report = told(printer, parts, fit);
        let own = of(&report, Subject::Clearance)[0];
        (own.asked.unwrap().designed(), own.verdict.is_holds())
    };
    use DesignedFit::{Clearance, Interference, LineToLine};
    let none = printer(r#"{"press": -0.1, "snug": 0, "sliding": 0.02, "loose": 0.2}"#);
    assert_eq!(class(&none, 0.0, Fit::Snug), (LineToLine, true));
    assert_eq!(class(&none, 0.05, Fit::Snug), (LineToLine, false));
    assert_eq!(class(&none, -0.05, Fit::Snug), (LineToLine, false));
    assert_eq!(class(&none, 0.02, Fit::Sliding), (LineToLine, true));
    assert_eq!(class(&none, -0.1, Fit::Press), (Interference, true));
    // a class with a gap still pulls the second part off before it measures
    assert_eq!(class(&none, -4.8, Fit::Loose), (Clearance, true));

    // the bias of the material is in it before anything decides
    let shrinks = Printer::parse(
        r#"{"format": "kit-printer", "version": 1, "fits_mm": {"snug": 0.05, "sliding": 0.1},
            "material_clearance_bias_mm": {"pla": -0.05}}"#,
    )
    .unwrap();
    let pla = Filament::new(1, "PLA", Color::rgb(0, 0, 0)).unwrap();
    let [left, right] = beside(0.0).map(|own| own.with_filament(&pla).unwrap());
    let fit = PartFit::of_class(&left, &right, Fit::Snug, at(5.0, 0.0, 0.0)).unwrap();
    let report = told(&shrinks, [left, right], fit);
    let own = of(&report, Subject::Clearance)[0];
    assert_eq!(own.asked.unwrap().designed(), LineToLine);
    assert!(own.verdict.is_holds(), "{report}");

    let [left, right] = beside(0.0);
    let strict = PartFit::clearance(&left, &right, Fit::Snug).unwrap();
    let fault = Design::new(&none, vec![left, right], vec![strict], vec![]).unwrap_err();
    assert_eq!(fault.code, FaultCode::NoGap);
}
