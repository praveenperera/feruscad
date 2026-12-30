//! Replay once-lowered models against independent evaluations at each edit.
use feruscad::{Brim, Design, Part, Printer, Relief, Supports, mm};
use feruscad_files::parametric::{Formula, IntentKind, ModelError, PlannedSupports, Rebuilt};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, Error, lower, part_key},
    source::Source,
};

fn compare(text: &str, edit: &str, value: f64, retained: &[&str]) {
    let key = |name: &str| part_key(name).unwrap();
    let source = Source::new("diff.fcad", text);
    let model = match lower(&source, key("model")).unwrap() {
        Capture::Complete(m) => m,
        Capture::Partial(p) if !retained.is_empty() => {
            assert!(!p.omissions().is_empty());
            p.into_partial_model()
        }
        Capture::Partial(p) => panic!("{:?}", p.omissions()),
    };
    for name in retained {
        assert!(
            model.parts().iter().any(|p| p.name == key(name)),
            "lost {name}"
        );
    }
    for change in [None, Some(value)] {
        let mut sizes = vec![];
        let updated = if let Some(amount) = change {
            let mut q = model.parameters().value(&key(edit)).unwrap();
            q.value = amount;
            sizes.push((edit.to_owned(), q.to_string()));
            model.with_parameter(&key(edit), Formula::fixed(q)).unwrap()
        } else {
            model.clone()
        };
        let rebuilt = updated.rebuild().unwrap();
        let mut run = capture::run(&Job {
            source: &source,
            sizes: &sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        let result = run.take_result();
        let BuildOutcome::Design(design) = result else {
            panic!("{sizes:?} {result:?}")
        };
        if retained.is_empty() {
            assert_eq!(rebuilt.parts().len(), design.parts().len());
        }
        for plan in rebuilt.parts() {
            let name = &plan.name;
            let part = design
                .parts()
                .iter()
                .find(|p| key(p.name().as_str()) == *name)
                .unwrap();
            assert_eq!(plan.body_count(), part.bodies().len());
            for (body, original) in plan.bodies().zip(part.bodies()) {
                let a = body.solid.as_ref();
                let b = original.solid().kernel();
                let (ap, bp) = (a.volume_props(), b.volume_props());
                let (ab, bb) = (a.bounds(), b.bounds());
                assert!(
                    (ap.volume - bp.volume).abs() <= 1e-6 * bp.volume.max(1.),
                    "{sizes:?} {name}: {} vs {}",
                    ap.volume,
                    bp.volume
                );
                assert!(
                    ab.low.distance_to(bb.low) < 1e-6 && ab.high.distance_to(bb.high) < 1e-6,
                    "{sizes:?} {name}: {ab:?} vs {bb:?}"
                );
                assert!(ap.center.distance_to(bp.center) < 1e-5, "{sizes:?} {name}");
                assert!(body.matches_solid(b), "{sizes:?} {name}");
            }
            if plan.print.is_none() {
                compare_print(part, &rebuilt);
            }
        }
    }
}

// The SDK keeps its printing options private. The design digest includes all of them.
// Start from a fresh part of the same solid to detect lost as well as extra settings.
fn compare_print(part: &Part, rebuilt: &Rebuilt) {
    let model = rebuilt.model();
    let name = part.name().as_str();
    let planned = model
        .parts()
        .iter()
        .find(|p| p.name == part_key(name).unwrap())
        .unwrap();
    let mut actual = Part::new(name, part.bodies()[0].solid()).unwrap();
    if let Some(print) = &planned.print_settings {
        let number = |f: &Formula| model.parameters().value_of(f).unwrap().value;
        if let Some(policy) = print.supports {
            actual = actual
                .with_supports(match policy {
                    PlannedSupports::Off => Supports::Off,
                    PlannedSupports::Everywhere => Supports::Everywhere,
                    PlannedSupports::FromBed => Supports::FromBed,
                })
                .unwrap();
        }
        if let Some(f) = &print.pieces {
            actual = actual.with_pieces(number(f) as usize).unwrap();
        }
        if planned.manufacturing.brim == Some(false) {
            actual = actual.with_brim(Brim::Off).unwrap();
        }
        if let Some(f) = &print.brim {
            actual = actual
                .with_brim(if number(f) == 0. {
                    Brim::Off
                } else {
                    Brim::Width(mm(number(f)))
                })
                .unwrap();
        }
        if let Some(f) = &print.first_layer_relief {
            actual = actual.with_relief(Relief::By(mm(number(f)))).unwrap();
        }
    }
    if let Some(area) = &planned.manufacturing.most_overhang {
        actual = actual
            .with_most_overhang(feruscad::Area::mm2(
                model.parameters().value_of(area).unwrap().value,
            ))
            .unwrap();
    }
    let digest = |p| {
        Design::new(&Printer::unmeasured(), vec![p], vec![], vec![])
            .unwrap()
            .digest()
    };
    assert_eq!(digest(actual), digest(part.clone()), "{name}");
}

#[test]
fn shapes_and_transforms() {
    compare(include_str!("ir_completeness/shapes.fcad"), "r", 2.5, &[]);
}

#[test]
fn mechanical_and_print() {
    compare(
        include_str!("ir_completeness/mechanical.fcad"),
        "thick",
        6.,
        &[],
    );
}

#[test]
fn funnel() {
    compare(
        include_str!("../../../examples/funnel.fcad"),
        "width",
        90.,
        &[],
    );
}

#[test]
fn screw() {
    compare(
        include_str!("../../../examples/screw.fcad"),
        "diameter",
        10.,
        &[],
    );
}

#[test]
fn ball_mount() {
    compare(
        include_str!("../../../models/ladder/ball-mount.fcad"),
        "stem",
        36.,
        &["ball"],
    );
}

#[test]
fn mirrored_crank_base() {
    compare(
        include_str!("../../../models/ladder/crank-slider.fcad"),
        "throw",
        12.,
        &["base", "crank", "slider"],
    );
}

#[test]
fn calibrated_bracket() {
    compare(
        include_str!("../../../site/demos/wall-bracket/model.fcad"),
        "width",
        50.,
        &[],
    );
}

#[test]
fn unsupported_real_constructions_are_disclosed() {
    compare(
        include_str!("../../../models/ladder/vented-shell.fcad"),
        "length",
        104.,
        &[],
    );
    let gears = include_str!("../../../site/demos/spur-gears/model.fcad");
    let source = Source::new("gears", gears);
    lower(&source, part_key("model").unwrap())
        .unwrap()
        .into_complete()
        .unwrap();
    compare(gears, "teeth", 35., &["pinion", "wheel", "frame"]);
    let wheel = include_str!("../../../models/benchmarks/filter-wheel.fcad");
    let source = Source::new("filter-wheel", wheel);
    let partial = lower(&source, part_key("model").unwrap())
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(
        partial
            .omissions()
            .iter()
            .all(|o| o.what == IntentKind::Requirements),
        "{:?}",
        partial.omissions()
    );
    {
        let name = "bike-fender";
        let text = include_str!("../../../models/ladder/bike-fender.fcad");
        let source = Source::new(name, text);
        let losses = match lower(&source, part_key("model").unwrap()) {
            Err(Error::Model(ModelError::Empty, losses)) => losses,
            Ok(Capture::Partial(p)) => p.omissions().to_vec(),
            other => panic!("{name}: {other:?}"),
        };
        assert!(
            losses
                .iter()
                .any(|t| t.outcome.is_loss() && t.what == IntentKind::Features),
            "{name}"
        );
    }
}

#[test]
fn unsupported_options_do_not_silently_use_defaults() {
    for expression in [
        "gear(teeth: 24, module: 1mm, backlash: 0.1mm, thickness: 5mm)?.ring_around(teeth: 54, rim: 4mm)?.solid()",
        "compression_spring(wire: 1mm, coil: 10mm, turns: 4, rise: .Pitch(4mm), hand: .Left)?.solid()?",
        "circle(radius: 2mm, at: (1mm, 0mm))?.sweep(path, wall: .Inside(0.5mm))?",
        "pipe([pipe_arm(path, bore: 4mm),pipe_arm(path, bore: 3mm)], wall: 1mm)?",
        "stock.shell(open: faces().facing(Z), wall: 1mm)?",
    ] {
        let source = Source::new(
            "unsupported.fcad",
            format!(
                r#"//! Omit unsupported forms
fn build() -> Result<Design> {{
    let stock = rectangle(width: 20mm, height: 12mm)?.extrude(8mm)?
    let path = wire([(0mm,0mm,0mm), (0mm,0mm,10mm)])?
    design(parts: [part("kept", stock, supports: .Off, brim: .Auto, most_mid_air: 2)?,part("missing", {expression})?])
}}"#
            ),
        );
        let partial = lower(&source, part_key("model").unwrap())
            .unwrap()
            .into_complete()
            .unwrap_err();
        for what in [IntentKind::Requirements, IntentKind::Features] {
            assert!(
                partial.omissions().iter().any(|t| t.what == what),
                "{expression}"
            );
        }
        let model = partial.into_partial_model();
        assert_eq!(model.parts().len(), 1, "{expression}");
        let settings = model.parts()[0].print_settings.as_ref().unwrap();
        assert_eq!(settings.supports, Some(PlannedSupports::Off));
        assert!(settings.brim.is_none());
    }
}

#[test]
fn bounded_counts_are_editable_and_never_rounded() {
    let text = r#"//! Gear batch
/// Tooth count
input teeth: Int = 24 in 20..=30
/// Print count
input copies: Int = 2 in 1..=4
fn build() -> Result<Design> {
    let wheel = gear(teeth, module: 1mm, backlash: 0mm, thickness: 4mm)?.solid()
    design(parts: [part("wheel", wheel, pieces: copies)?])
}"#;
    compare(text, "teeth", 28., &[]);
    compare(text, "copies", 3., &[]);
    let source = Source::new("gear.fcad", text);
    let model = lower(&source, part_key("model").unwrap())
        .unwrap()
        .into_complete()
        .unwrap();
    for (input, invalid) in [
        ("copies", 5.),
        ("copies", 2.5),
        ("teeth", 31.),
        ("teeth", 26.5),
    ] {
        assert!(
            model
                .with_parameter(&part_key(input).unwrap(), Formula::number(invalid))
                .is_err()
        );
    }
}

#[test]
fn wall_plate() {
    compare(
        include_str!("../../../models/ladder/wall-plate.fcad"),
        "apart",
        70.,
        &[],
    );
}

#[test]
fn spring_button() {
    compare(
        include_str!("../../../models/ladder/spring-button.fcad"),
        "stop",
        15.,
        &[],
    );
}

#[test]
fn phone_stand_arm() {
    compare(
        include_str!("../../../site/demos/phone-stand/model.fcad"),
        "width",
        80.,
        &["base", "arm"],
    );
}
