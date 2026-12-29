//! Differential replay of corpus models across parameter edits.
use feruscad::{Exceptions, Printer, Subject, Verdict};
use feruscad_files::parametric::{Check, Formula, Key, ParametricModel, Status};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{lower, part_key},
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

fn compare(source: &Source, model: &ParametricModel, edits: &[(&str, &str)], printer: Printer) {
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
    assert!(
        rebuilt
            .model()
            .requirements()
            .all(|(r, s)| !matches!(r.check, Check::Formula { .. }) || *s == Status::Measured)
    );
    assert_eq!(design.parts().len(), rebuilt.parts().len());
    for part in design.parts() {
        let plan = rebuilt.part(&key(part.name().as_str())).unwrap();
        assert_eq!(plan.body_count(), part.bodies().len());
        for (body, original) in plan.bodies().zip(part.bodies()) {
            let (a, b) = (body.solid.as_ref(), original.solid().kernel());
            let (ap, bp) = (a.volume_props(), b.volume_props());
            assert!(
                (ap.volume - bp.volume).abs() < 1e-5,
                "{edits:?} {} vs {}",
                ap.volume,
                bp.volume
            );
            assert!(ap.center.distance_to(bp.center) < 1e-6);
            let (ab, bb) = (a.bounds(), b.bounds());
            assert!(ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6);
            assert!(body.matches_solid(b), "{edits:?} solid mismatch");
        }
    }
    if design.fits().is_empty() && design.requirements().is_empty() {
        return;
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
    for (req, status) in rebuilt.model().requirements() {
        let Check::Clearance { between, .. } = &req.check else {
            continue;
        };
        let subject = if model.parameters().is_keeps_clear(&req.name) {
            Subject::Motion
        } else {
            Subject::Clearance
        };
        let index = answers
            .iter()
            .position(|a| {
                a.subject == subject
                    && a.parts
                        .iter()
                        .map(|part| key(part.as_str()))
                        .eq(between.iter().cloned())
            })
            .unwrap_or_else(|| panic!("{edits:?} {answers:?}"));
        let a = answers.remove(index);
        assert!(
            matches!(
                (a.verdict, status),
                (Verdict::Holds(_), Status::Measured) | (Verdict::Fails(_), Status::Failed { .. })
            ),
            "{edits:?} {a:?} {status:?}"
        );
    }
    assert!(answers.is_empty());
}

fn edited(path: &str, name: &str, mm: f64) {
    let source = Source::new(
        path,
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(path),
        )
        .unwrap(),
    );
    let original = model(&source);
    compare(&source, &original, &[], Printer::unmeasured());
    let changed = original
        .with_parameter(&key(name), Formula::mm(mm))
        .unwrap();
    compare(
        &source,
        &changed,
        &[(name, &format!("{mm}mm"))],
        Printer::unmeasured(),
    );
}

#[test]
fn sensor_enclosure() {
    edited("site/demos/sensor-enclosure/model.fcad", "board_x", 60.);
}

#[test]
fn vented_shell() {
    edited("models/ladder/vented-shell.fcad", "length", 110.);
}

#[test]
fn sensor_housing() {
    edited("models/ladder/sensor-housing.fcad", "length", 95.);
}

#[test]
fn lock_clamp() {
    edited("models/ladder/lock-clamp.fcad", "handle", 65.);
}

#[test]
fn step_drive() {
    edited("models/ladder/step-drive.fcad", "thick", 4.);
}

#[test]
fn split_wrist_rest() {
    edited("models/ladder/split-wrist-rest.fcad", "long", 400.);
}

#[test]
fn integer_drivers_across_their_domains() {
    for (path, driver, range) in [
        ("printed-chain", "links", 2..=9),
        ("gear-pair", "teeth", 20..=60),
        ("honeycomb-grille", "rings", 1..=3),
        ("hose-adapter", "barbs", 2..=5),
    ] {
        let source = Source::new(
            path,
            std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../../models/ladder/{path}.fcad")),
            )
            .unwrap(),
        );
        let initial = model(&source);
        compare(&source, &initial, &[], Printer::unmeasured());
        for count in range {
            let changed = initial
                .with_parameter(&key(driver), Formula::number(count as f64))
                .unwrap();
            compare(
                &source,
                &changed,
                &[(driver, &count.to_string())],
                Printer::unmeasured(),
            );
        }
    }
}

#[test]
fn ball_mount() {
    edited("models/ladder/ball-mount.fcad", "stem", 36.);
}

#[test]
fn diagonal_drill_and_multi_body_settings() {
    let source = Source::new(
        "diagonal.fcad",
        r#"//! Diagonal drill
/// Bore radius
input r: Length = 1mm in 0.5mm..=2mm
fn build() -> Result<Design> {
    let stock=box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm,0mm,5mm))?
    let bored=stock.drill(at: (10mm,0mm,5mm), way: direction((-1mm,-1mm,0mm))?, radius: r, depth: 8mm)?
    let foot=box(width: 20mm, depth: 20mm, height: 2mm, center: (0mm,0mm,-1mm))?
    let bodies=[body("stock",bored)?,body("foot",foot)?]
    design(parts: [part_of_bodies("sample", bodies, supports: .Everywhere, brim: .Off, plate: 1, spot: (r,-r), least_contact: 0mm2, most_overhang: 1000mm2, most_reach: r, relief: .By(r/10))?])
}"#,
    );
    let initial = model(&source);
    for r in [1., 1.5] {
        let changed = initial.with_parameter(&key("r"), Formula::mm(r)).unwrap();
        compare(
            &source,
            &changed,
            &[("r", &format!("{r}mm"))],
            Printer::unmeasured(),
        );
        let part = &changed.parts()[0];
        let m = &part.manufacturing;
        let settings = part.print_settings.as_ref().unwrap();
        let value = |f: &Formula| changed.parameters().value_of(f).unwrap().value;
        assert_eq!(m.plate, Some(1));
        assert_eq!(m.brim, Some(false));
        assert_eq!(value(m.most_reach.as_ref().unwrap()), r);
        assert_eq!(value(m.least_contact.as_ref().unwrap()), 0.);
        assert_eq!(value(m.most_overhang.as_ref().unwrap()), 1000.);
        assert_eq!(m.spot.as_ref().unwrap().each_ref().map(value), [r, -r]);
        assert_eq!(
            settings.supports,
            Some(feruscad_files::parametric::PlannedSupports::Everywhere)
        );
        assert_eq!(
            value(settings.first_layer_relief.as_ref().unwrap()),
            r / 10.
        );
    }
}

#[test]
fn lattice() {
    let source = Source::new(
        "lattice",
        include_str!("../../../models/ladder/lattice-panel.fcad"),
    );
    let initial = model(&source);
    compare(&source, &initial, &[], Printer::unmeasured());
    for n in [2, 3, 5, 6] {
        let changed = initial
            .with_parameter(&key("cells"), Formula::number(n as f64))
            .unwrap();
        compare(
            &source,
            &changed,
            &[("cells", &n.to_string())],
            Printer::unmeasured(),
        );
    }
}

#[test]
fn spring_button() {
    edited("models/ladder/spring-button.fcad", "stop", 15.);
}

#[test]
fn tube_clamp() {
    edited("models/tube-clamp.fcad", "tube", 35.);
}

#[test]
fn changing_section_counts_keep_the_omission() {
    let jar = include_str!("../../../models/ladder/screw-jar.fcad");
    let spring = include_str!("../../../models/ladder/spring-button.fcad")
        .replace("14mm - 1.5mm * turns", "stop - 1.5mm * turns");
    for (name, text) in [("jar", jar), ("spring", spring.as_str())] {
        let source = Source::new(name, text);
        let partial = lower(&source, key("model"))
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert!(
            partial
                .omissions()
                .iter()
                .any(|note| note.what == feruscad_files::parametric::IntentKind::Features)
        );
    }
}
