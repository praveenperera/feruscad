//! Replay once-lowered models against independent evaluations at each edit.
use feruscad::{Fit, Printer, mm};
use feruscad_files::parametric::Formula;
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, lower, lower_part_with_context, lower_with_context, part_key},
    source::Source,
};

fn compare(text: &str) {
    let key = |name: &str| part_key(name).unwrap();
    let source = Source::new("diff.fcad", text);
    let edit = "h";
    let read = |file: feruscad_lang::FileName<'_>| {
        assert!(matches!(
            file,
            feruscad_lang::FileName::OfModel("inter.ttf")
        ));
        Ok(include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf").to_vec())
    };
    let model =
        match lower_with_context(&source, key("model"), &Printer::unmeasured(), &read).unwrap() {
            Capture::Complete(m) => m,
            Capture::Partial(p) => panic!("{:?}", p.omissions()),
        };
    let calibrated = text.contains("printer.");
    assert_eq!(model.printer().is_some(), calibrated);
    for change in [None, Some(9.)] {
        for switch in [false, true]
            .into_iter()
            .take(if calibrated { 2 } else { 1 })
        {
            let mut printer = Printer::unmeasured();
            let mut sizes = vec![];
            let updated = if let Some(amount) = change {
                let mut q = model.parameters().value(&key(edit)).unwrap();
                q.value = amount;
                sizes.push((edit.to_owned(), q.to_string()));
                model.with_parameter(&key(edit), Formula::fixed(q)).unwrap()
            } else {
                model.clone()
            };
            let updated = if switch {
                printer = printer
                    .with_hole_allowance(mm(0.45))
                    .unwrap()
                    .with_gap(Fit::Sliding, mm(0.27))
                    .unwrap();
                let mut p = updated.printer().unwrap();
                p.hole_compensation = 0.45;
                p.sliding = 0.27;
                updated.with_printer(p).unwrap()
            } else {
                updated
            };
            let rebuilt = updated.rebuild().unwrap();
            let mut run = capture::run(&Job {
                source: &source,
                sizes: &sizes,
                printer,
                limits: Default::default(),
                read: &read,
            })
            .unwrap();
            let result = run.take_result();
            let BuildOutcome::Design(design) = result else {
                panic!("{sizes:?} {result:?}")
            };
            assert_eq!(rebuilt.parts().len(), design.parts().len());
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
                    assert_eq!(
                        a.topology().unwrap().faces().len(),
                        b.topology().unwrap().faces().len(),
                        "{sizes:?} {name}"
                    );
                }
            }
        }
    }
}
#[test]
fn shapes() {
    compare(include_str!("ir_completeness/kernel_shapes.fcad"));
}

#[test]
fn surface_edits() {
    compare(include_str!("ir_completeness/edits.fcad"));
}

#[test]
fn drives() {
    compare(include_str!("ir_completeness/drives.fcad"));
}

#[test]
fn half_and_boolean_stock() {
    compare(
        r#"//! Half
/// Height
input h: Length = 8mm in 7mm..=10mm
fn build() -> Result<Design> {
    let stock = rectangle(width: 20mm, height: 18mm)?.extrude(h)?
    let bore = circle(radius: 2mm)?.extrude(h)?
    let halves = stock.cut(bore)?.halved(SIDE)?
    let half = halves.back.ok_or("missing half")?
    design(parts: [part("half", half)?])
}"#,
    );
}

#[test]
fn letters() {
    compare(
        r#"//! Letter
/// Height
input h: Length = 8mm in 7mm..=10mm
/// Typeface
input font: Font = "inter.ttf"
fn build() -> Result<Design> {
    let stock = rectangle(width: 30mm, height: 20mm)?.extrude(h)?
    let skin = stock.skin_at(at: (0mm,0mm,h), up: Y)?
    let glyph = font.draw("H",size: h / 2)?
    design(parts: [
        part("raise", stock.raised(glyph,on: skin,height: 1mm)?)?,
        part("engrave", stock.engraved(glyph,on: skin,depth: 1mm)?)?,
        part("pierce", stock.pierced(glyph,on: skin)?)?,
    ])
}"#,
    );
}

#[test]
fn printer() {
    compare(
        r#"//! Printer
/// Nominal size
input h: Length = 8mm in 7mm..=10mm
fn build() -> Result<Design> {
    let fit: Fit = .Sliding
    let diameter = printer.hole(h) + printer.hole_compensation
    let space = printer.gap(fit) + printer.gap(.Loose) + printer.gap(.Press) + printer.gap(.Snug)
    design(parts: [part("pin",circle(radius: diameter / 2 + space)?.extrude(h)?)?])
}"#,
    );
}

#[test]
fn selected_classic_part_retains_active_printer_rules() {
    let source = Source::new(
        "choice.fcad",
        include_str!("ir_completeness/kernel_shapes.fcad"),
    );
    let printer = Printer::unmeasured().with_hole_allowance(mm(0.4)).unwrap();
    let key = |s: &str| part_key(s).unwrap();
    let select = |part: &str| {
        lower_part_with_context(
            &source,
            key("model"),
            key(part),
            &printer,
            &|_| unreachable!(),
        )
        .unwrap()
        .into_complete()
        .unwrap()
    };
    let model = select("printer");
    assert!(model.parts()[0].single_body().is_some());
    assert_eq!(model.printer().unwrap().hole_compensation, 0.4);
    assert!((model.parameters().value(&key("size")).unwrap().value - 9.5).abs() < 1e-9);
    assert!(select("rod").printer().is_none());
}

#[test]
fn moved_bars_and_first_layers() {
    compare(
        r#"//! Bars and layers
/// Length of the bar
input h: Length = 10mm in 7mm..=10mm
fn build() -> Result<Design> {
    let rod = bar((0mm,0mm,0mm),(0mm,0mm,h),radius: 1mm)
    design(parts: [
        part("rod", rod.solid()?.moved(X * h)?)?,
        part("dot", circle(radius: printer.first_layer())?.extrude(h)?)?,
        part("line", circle(radius: printer.nozzle)?.extrude(h)?)?,
        part("lines", circle(radius: 2 * printer.nozzle())?.extrude(h)?)?,
    ])
}"#,
    );
}

#[test]
fn bars_with_balls_and_bent_pipes_in_a_list() {
    compare(
        r#"//! Balls and bends
/// Length of the bar
input h: Length = 10mm in 7mm..=10mm
fn build() -> Result<Design> {
    let rod = bar((0mm,0mm,0mm),(0mm,0mm,h),radius: 1mm)
    let line = wire([(0mm,0mm,0mm),(0mm,0mm,2 * h)])?
    let plate = rectangle(width: 20mm, height: 15mm)?.extrude(8mm)?
    design(parts: [
        part("frame", frame([rod],ball: h / 4)?)?,
        part("list", join_all([plate].concat([circle(radius: 3mm)?.sweep(line, frame: .Bending)?]))?)?,
    ])
}"#,
    );
}

#[test]
fn unsupported_options_and_trailing_steps_are_reported() {
    for (expression, fragment) in [
        (
            "circle(radius: printer.layer_height)?.extrude(4mm)?",
            "printer.layer_height",
        ),
        (
            "step_drive(steps: 6, distance: 50mm, pin: 6mm, gap: 0.3mm)?.solid()?",
            "gap: 0.3mm",
        ),
    ] {
        let source = Source::new(
            "unsupported.fcad",
            format!(
                r#"//! Unsupported options
fn build() -> Result<Design> {{
    let rod=bar((0mm,0mm,0mm),(0mm,0mm,10mm),radius: 1mm)
    design(parts: [part("kept",rod.solid()?)?,part("other",{expression})?])
}}"#
            ),
        );
        let Capture::Partial(p) = lower(&source, part_key("model").unwrap()).unwrap() else {
            panic!("{expression}")
        };
        assert!(
            p.omissions().iter().any(|o| o.why.contains(fragment)),
            "{:?}",
            p.omissions()
        );
        assert_eq!(p.into_partial_model().parts().len(), 1);
    }
}
