//! Compare one editable capture with independent executions of the checked source.
use feruscad::{Exceptions, Fit, Printer, Subject, Verdict, mm};
use feruscad_files::parametric::{
    Check, Formula, IntentKind, Key, ParametricModel, PlannedSupports, Status,
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{lower, lower_part, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}
fn model(source: &Source) -> ParametricModel {
    lower(source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap_or_else(|p| panic!("{:?}", p.omissions()))
}

fn compare(
    source: &Source,
    model: &ParametricModel,
    edits: &[(&str, &str)],
    printer: Printer,
) -> Vec<bool> {
    let sizes = edits
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Vec<_>>();
    let mut result = capture::run(&Job {
        source,
        sizes: &sizes,
        printer,
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap();
    let BuildOutcome::Design(design) = result.take_result() else {
        panic!("{edits:?}: {:?}", result.result())
    };
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(design.parts().len(), rebuilt.parts().len());
    for part in design.parts() {
        let plan = rebuilt.part(&key(part.name().as_str())).unwrap();
        assert_eq!(plan.body_count(), part.bodies().len());
        for (body, original) in plan.bodies().zip(part.bodies()) {
            let (a, b) = (body.solid.as_ref(), original.solid().kernel());
            let (ap, bp) = (a.volume_props(), b.volume_props());
            assert!(
                (ap.volume - bp.volume).abs() < 1e-7 * bp.volume.max(1.),
                "{edits:?} {} vs {}",
                ap.volume,
                bp.volume
            );
            assert!(ap.center.distance_to(bp.center) < 1e-6);
            let (ab, bb) = (a.bounds(), b.bounds());
            assert!(ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6);
            assert_eq!(
                a.topology().unwrap().faces().len(),
                b.topology().unwrap().faces().len()
            );
        }
    }
    if design.fits().is_empty() && design.requirements().is_empty() {
        return vec![];
    }
    let report = match design.verify(&Exceptions::none()) {
        Ok(ok) => ok.report().clone(),
        Err(err) => err.report,
    };
    let mut answers = report
        .answers
        .iter()
        .filter(|a| matches!(a.subject, Subject::Motion | Subject::Clearance))
        .collect::<Vec<_>>();
    let mut held = vec![];
    for (req, status) in rebuilt.model().requirements() {
        if !matches!(req.check, Check::Clearance { .. }) {
            continue;
        }
        let subject = if model.parameters().is_fit_of(&req.name) {
            Subject::Clearance
        } else {
            assert!(model.parameters().is_keeps_clear(&req.name));
            Subject::Motion
        };
        let index = answers
            .iter()
            .position(|a| a.subject == subject)
            .unwrap_or_else(|| panic!("{edits:?} {answers:?}"));
        let a = answers.remove(index);
        assert!(
            matches!(
                (a.verdict, status),
                (Verdict::Holds(_), Status::Measured) | (Verdict::Fails(_), Status::Failed { .. })
            ),
            "{edits:?} {a:?} {status:?}"
        );
        held.push(*status == Status::Measured);
    }
    assert!(answers.is_empty());
    held
}

#[test]
fn tray_keeps_cell_table_and_compound_grid() {
    let source = Source::new(
        "tray.fcad",
        include_str!("../../../site/demos/battery-tray/model.fcad"),
    );
    let tray = model(&source);
    for name in ["cell_dia", "pocket_depth"] {
        let (driver, arms) = tray.parameters().choice_rule(&key(name)).unwrap();
        assert_eq!(*driver, key("battery"));
        assert_eq!(arms.unwrap().len(), 4);
    }
    for battery in ["AA", "AAA", "C", "Li18650"] {
        let changed = tray.with_choice(&key("battery"), battery).unwrap();
        compare(
            &source,
            &changed,
            &[("battery", battery)],
            Printer::unmeasured(),
        );
    }
}

#[test]
fn tuple_and_record_keep_inactive_arm_dependencies() {
    let source = Source::new(
        "cells.fcad",
        r#"//! Cell sizes
choice Size { AA, AAA, C }
struct Cell { dia: Length, len: Length }
/// Cell size
input size: Size = .AA
/// Alternate size
input alt: Length = 10.5mm in 9mm..=12mm
fn build() -> Result<Design> {
    let (dia, len) = match size { .AA => (14.5mm, 50.5mm), .AAA | .C => (alt, 44.5mm) }
    let cell = match size {
        .C => Cell(len: len + 2mm, dia: dia * 2),
        _ => Cell(dia, len),
    }
    design(parts: [part("cell", cylinder(radius: cell.dia / 2, height: cell.len, at: (0mm,0mm,0mm))?)?])
}"#,
    );
    let cells = lower_part(&source, key("model"), key("cell"))
        .unwrap()
        .into_complete()
        .unwrap();
    compare(&source, &cells, &[], Printer::unmeasured());
    let edited = cells.with_parameter(&key("alt"), Formula::mm(11.)).unwrap();
    for size in ["AAA", "C"] {
        let switched = edited.with_choice(&key("size"), size).unwrap();
        compare(
            &source,
            &switched,
            &[("size", size), ("alt", "11mm")],
            Printer::unmeasured(),
        );
    }
}

#[test]
fn starter_follows_calibration_and_selection_keeps_cross_part_loss() {
    let source = Source::new(
        "starter.fcad",
        include_str!("../../../examples/starter.fcad"),
    );
    let starter = model(&source);
    for fit in ["Sliding", "Snug", "Loose"] {
        let changed = starter.with_choice(&key("fit"), fit).unwrap();
        assert_eq!(
            compare(&source, &changed, &[("fit", fit)], Printer::unmeasured()),
            [true]
        );
    }
    let mut profile = starter.printer().unwrap();
    profile.sliding = 0.27;
    let changed = starter.with_printer(profile).unwrap();
    assert_eq!(
        compare(
            &source,
            &changed,
            &[],
            Printer::unmeasured()
                .with_gap(Fit::Sliding, mm(0.27))
                .unwrap()
        ),
        [true]
    );
    // walls that need no gap meet, and stay in their place
    let mut profile = starter.printer().unwrap();
    profile.snug = 0.;
    profile.sliding = 0.;
    let changed = starter.with_printer(profile).unwrap();
    let without_gap = Printer::unmeasured()
        .with_gap(Fit::Snug, mm(0.))
        .and_then(|own| own.with_gap(Fit::Sliding, mm(0.)))
        .unwrap();
    assert_eq!(compare(&source, &changed, &[], without_gap), [true]);
    // A measured press fit has negative clearance and is checked in place.
    let mut profile = starter.printer().unwrap();
    profile.press = -0.1;
    let pressed = starter
        .with_choice(&key("fit"), "Press")
        .unwrap()
        .with_printer(profile)
        .unwrap();
    assert_eq!(
        compare(
            &source,
            &pressed,
            &[("fit", "Press")],
            Printer::unmeasured()
                .with_gap(Fit::Press, mm(-0.1))
                .unwrap()
        ),
        [true]
    );
    for name in ["base", "lid"] {
        let partial = lower_part(&source, key("model"), key(name))
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert!(
            partial
                .omissions()
                .iter()
                .any(|t| t.what == IntentKind::Requirements && t.why.contains("fit_of"))
        );
    }
}

#[test]
fn calibrated_fit_and_swept_clearance_change_verdict() {
    let source = Source::new("slide.fcad", include_str!("ir_completeness/wave2f.fcad"));
    let pair = model(&source);
    for (extra, expected) in [
        (0., [true, true, true]),
        (0.1, [false, true, true]),
        (-0.19, [false, false, true]),
    ] {
        let changed = pair
            .with_parameter(&key("extra"), Formula::mm(extra))
            .unwrap();
        assert_eq!(
            compare(
                &source,
                &changed,
                &[("extra", &format!("{extra}mm"))],
                Printer::unmeasured()
            ),
            expected
        );
    }
    let partial = lower_part(&source, key("model"), key("left"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .any(|t| t.what == IntentKind::Requirements && t.why.contains("keeps_clear"))
    );
}

#[test]
fn manufacturing_tracks_dimensions() {
    let source = Source::new(
        "print.fcad",
        r#"//! Print limits
/// Size
input d: Length = 8mm in 4mm..=12mm
fn build() -> Result<Design> {
    let stock = box(width: d, depth: d, height: d, center: (0mm,0mm,0mm))?
    design(parts: [part("sample", stock, supports: .FromBed, brim: .Auto, plate: 1,
        spot: (d, -d), most_overhang: d * d, least_contact: 4mm2, most_reach: d, body_gap: d / 20)?])
}"#,
    );
    let initial = model(&source);
    for d in [8., 10.] {
        let updated = initial.with_parameter(&key("d"), Formula::mm(d)).unwrap();
        compare(
            &source,
            &updated,
            &[("d", &format!("{d}mm"))],
            Printer::unmeasured(),
        );
        let part = &updated.parts()[0];
        let m = &part.manufacturing;
        let value = |f: &Formula| updated.parameters().value_of(f).unwrap().value;
        assert_eq!(
            part.print_settings.as_ref().unwrap().supports,
            Some(PlannedSupports::FromBed)
        );
        assert!(m.auto_brim);
        assert_eq!(m.plate, Some(1));
        assert_eq!(m.spot.as_ref().unwrap().each_ref().map(value), [d, -d]);
        assert_eq!(value(m.most_overhang.as_ref().unwrap()), d * d);
        assert_eq!(value(m.least_contact.as_ref().unwrap()), 4.);
        assert_eq!(value(m.most_reach.as_ref().unwrap()), d);
        assert_eq!(value(m.body_gap.as_ref().unwrap()), d / 20.);
    }
    let hinge = Source::new(
        "hinge.fcad",
        include_str!("../../../site/demos/barrel-hinge/model.fcad"),
    );
    compare(&hinge, &model(&hinge), &[], Printer::unmeasured());
}

#[test]
fn dynamic_and_shape_matches_disclose_loss() {
    for expression in [
        "match n { 1 => 2mm, _ => 4mm }",
        "match size { .Small => cylinder(radius: 1mm, height: 2mm, at: (0mm,0mm,0mm))?, .Big => box(width: 3mm, depth: 3mm, height: 3mm, center: (0mm,0mm,0mm))? }",
    ] {
        let source = Source::new(
            "unsupported.fcad",
            format!(
                r#"//! Unsupported match
enum Size {{ Small, Big }}
/// Index
input n: Int = 1 in 1..=3
/// Size
input size: Size = .Small
fn build() -> Result<Design> {{
    let _ = {expression}
    design(parts: [part("kept", cylinder(radius: 2mm, height: 3mm, at: (0mm,0mm,0mm))?)?])
}}"#
            ),
        );
        let partial = lower(&source, key("model"))
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert!(partial.omissions().iter().any(|t| t.why.contains("match ")));
    }
}

#[test]
fn fixed_class_and_lookup_driven_hole_follow_printer() {
    let source = Source::new(
        "fixed.fcad",
        r#"//! A pair of blocks
enum Size { Short, Tall }
/// Block size
input size: Size = .Short
fn build() -> Result<Design> {
    let nominal = match size { .Short => 6mm, .Tall => 9mm }
    let h = printer.hole(nominal)
    let a = part("a", box(width: 10mm, depth: 10mm, height: h, center: (0mm,0mm,0mm))?)?
    let b = part("b", box(width: 10mm, depth: 10mm, height: h, center: (10.2mm, 0mm, 0mm))?)?
    design(parts: [a,b], fits: [fit_of(a,b,.Sliding,pulled: Z * 1mm)?])
}"#,
    );
    let pair = model(&source);
    assert_eq!(compare(&source, &pair, &[], Printer::unmeasured()), [true]);
    let mut p = pair.printer().unwrap();
    p.sliding = 0.27;
    p.hole_compensation = 0.4;
    let changed = pair
        .with_choice(&key("size"), "Tall")
        .unwrap()
        .with_printer(p)
        .unwrap();
    let printer = Printer::unmeasured()
        .with_gap(Fit::Sliding, mm(0.27))
        .unwrap()
        .with_hole_allowance(mm(0.4))
        .unwrap();
    assert_eq!(
        compare(&source, &changed, &[("size", "Tall")], printer),
        [false]
    );
}
