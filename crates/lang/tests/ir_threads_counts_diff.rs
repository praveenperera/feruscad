//! Compare custom threads and computed counts with fresh evaluations of the source.
use feruscad::{Design, Printer};
use feruscad_files::parametric::{
    FirstWork, Formula, IntentKind, Key, Operand, ParametricModel, PatternLayout,
    PlannedMechanical, PlannedThreadProfile, Status, Work,
};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{Capture, Error, lower, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

struct Case {
    source: Source,
    model: ParametricModel,
}

impl Case {
    fn new(text: &str) -> Self {
        let source = Source::new("sample.fcad", text);
        let model = match lower(&source, key("model")).unwrap() {
            Capture::Complete(model) => model,
            Capture::Partial(partial) => panic!("{:?}", partial.omissions()),
        };
        let model = model.rebuild().unwrap().model().clone();
        let case = Self { source, model };
        case.compare(&[]);
        case
    }

    fn design(&self, sizes: &[(String, String)]) -> Design {
        let mut run = capture::run(&Job {
            source: &self.source,
            sizes,
            printer: Printer::unmeasured(),
            limits: Default::default(),
            read: &|_| unreachable!(),
        })
        .unwrap();
        match run.take_result() {
            BuildOutcome::Design(design) => design,
            other => panic!("{sizes:?}: {other:?}"),
        }
    }

    #[track_caller]
    fn compare(&self, edits: &[(&str, f64)]) -> ParametricModel {
        let mut model = self.model.clone();
        let mut sizes = vec![];
        for &(name, value) in edits {
            let mut amount = model.parameters().value(&key(name)).unwrap();
            amount.value = value;
            sizes.push((name.to_owned(), amount.to_string()));
            model = model
                .with_parameter(&key(name), Formula::fixed(amount))
                .unwrap();
            assert!(model.requirements().len() > 0);
            assert!(
                model
                    .requirements()
                    .all(|(_, status)| matches!(status, Status::Invalidated { .. }))
            );
        }
        let design = self.design(&sizes);
        let built = model.rebuild().unwrap();
        assert!(
            built
                .model()
                .requirements()
                .all(|(_, status)| matches!(status, Status::Measured)),
            "{sizes:?}"
        );
        assert_eq!(built.parts().len(), design.parts().len());
        for part in design.parts() {
            let actual = built
                .part(&key(part.name().as_str()))
                .unwrap()
                .single_body()
                .unwrap();
            let bodies = part.bodies();
            let expected = bodies[0].solid().kernel();
            assert!(actual.matches_solid(expected), "{sizes:?} {}", part.name());
            assert!(
                (actual.solid.volume() - expected.volume()).abs() < 1e-6,
                "{sizes:?} {}: {} vs {}",
                part.name(),
                actual.solid.volume(),
                expected.volume()
            );
        }
        built.model().clone()
    }

    fn number(&self, model: &ParametricModel, name: &str) -> f64 {
        model.parameters().value(&key(name)).unwrap().value
    }
}

fn refused(text: &str) -> Vec<feruscad_files::parametric::Transfer> {
    match lower(&Source::new("sample.fcad", text), key("model")) {
        Ok(Capture::Partial(partial)) => partial.omissions().to_vec(),
        Err(Error::Model(_, notes)) => notes,
        Ok(Capture::Complete(_)) => panic!("captured without a loss"),
        Err(other) => panic!("{other:?}"),
    }
}

const THREADS: &str = r#"//! A plug and a nut with one coarse thread
/// Thread pitch
input lead: Length = 4.5mm in 3mm..=5mm
/// Crest width over the pitch
input flat: Number = 0.18 in 0.1..=0.3
/// Thread depth
input ridge: Length = 1.2mm in 0.8mm..=1.6mm
/// Clearance
input room: Length = 0.4mm in 0.2mm..=0.6mm
fn build() -> Result<Design> {
    let plug = threaded_rod(diameter: 14mm, pitch: lead, length: 16mm, clearance: room, crest: flat, root: flat / 2 + 0.1, depth: ridge)?
    let tap = thread_cutter(diameter: 14mm, pitch: lead, length: 10mm, clearance: room, crest: flat, root: flat / 2 + 0.1, depth: ridge, hand: .Left, lead_in: false)?
    let nut = box(width: 24mm, depth: 24mm, height: 10mm, center: (0mm, 0mm, 5mm))?.cut(tap)?
    design(parts: [part("plug", plug)?, part("nut", nut)?])
}"#;

fn threads(model: &ParametricModel) -> [&PlannedMechanical; 2] {
    let part = |name| model.parts().iter().find(|p| p.name == key(name)).unwrap();
    let FirstWork::Mechanical(plug) = &part("plug").single_body().unwrap().first.work else {
        panic!("the plug is no thread")
    };
    let nut = part("nut").single_body().unwrap();
    let Work::Boolean {
        tool: Operand::Mechanical(tap),
        ..
    } = &nut.then[0].work
    else {
        panic!("the nut has no tap")
    };
    [plug, tap]
}

#[test]
fn custom_threads_follow_every_option() {
    let case = Case::new(THREADS);
    let of = |name: &str| Formula::of(&key(name));
    let profile = |lead_in| PlannedThreadProfile {
        crest: of("flat"),
        root: of("flat") / 2. + Formula::number(0.1),
        depth: Some(of("ridge")),
        lead_in,
    };
    let [plug, tap] = threads(&case.model);
    assert!(matches!(
        plug,
        PlannedMechanical::ThreadedRod { profile: own, left_hand: false, .. } if *own == profile(true)
    ));
    assert!(matches!(
        tap,
        PlannedMechanical::ThreadCutter { profile: own, left_hand: true, .. } if *own == profile(false)
    ));
    let volume = |model: &ParametricModel| {
        let built = model.rebuild().unwrap();
        ["plug", "nut"].map(|name| built.part(&key(name)).unwrap().volume())
    };
    let nominal = volume(&case.model);
    case.compare(&[("lead", 5.)]);
    for edit in [("flat", 0.25), ("ridge", 0.9), ("room", 0.2)] {
        let edited = volume(&case.compare(&[edit]));
        assert!(
            nominal
                .iter()
                .zip(&edited)
                .all(|(a, b)| (a - b).abs() > 0.01),
            "{edit:?}: {nominal:?} {edited:?}"
        );
    }
    case.compare(&[("lead", 3.), ("flat", 0.1), ("ridge", 1.6), ("room", 0.6)]);
}

#[test]
fn a_thread_option_that_is_left_out_keeps_the_iso_shape() {
    let case = Case::new(
        r#"//! Only the crest is named
/// Thread pitch
input lead: Length = 2mm in 1.5mm..=3mm
fn build() -> Result<Design> {
    design(parts: [part("plug", threaded_rod(diameter: 12mm, pitch: lead, length: 10mm, clearance: 0.2mm, crest: 0.2)?)?])
}"#,
    );
    let first = &case.model.parts()[0].single_body().unwrap().first.work;
    let FirstWork::Mechanical(PlannedMechanical::ThreadedRod { profile, .. }) = first else {
        panic!("the plug is no thread")
    };
    assert_eq!(
        *profile,
        PlannedThreadProfile {
            crest: Formula::number(0.2),
            ..Default::default()
        }
    );
    case.compare(&[("lead", 3.)]);
}

#[test]
fn a_lead_in_that_can_change_is_a_loss() {
    let losses = refused(
        r#"//! The end of the rod depends on its pitch
/// Thread pitch
input lead: Length = 2mm in 1.5mm..=3mm
fn build() -> Result<Design> {
    design(parts: [part("plug", threaded_rod(diameter: 12mm, pitch: lead, length: 10mm, clearance: 0.2mm, lead_in: lead > 2mm)?)?])
}"#,
    );
    assert!(
        losses
            .iter()
            .any(|t| t.what == IntentKind::Features && t.why.contains("threaded_rod")),
        "{losses:?}"
    );
}

const RING: &str = r#"//! A wheel with as many ball pockets as fit around it
/// Pocket spacing
input spacing: Length = 6.4mm in 5.5mm..=7mm
/// Ball diameter
input ball: Length = 4mm in 3mm..=4.5mm
let count = floor(126mm / spacing + 0.5)
let radius = spacing / (2 * sin(180deg / count))
fn build() -> Result<Design> {
    let wheel = cylinder(radius: radius + 1mm, height: 8mm, at: (0mm, 0mm, 0mm))?
    let pockets = for i in 0..count {
        let spot = polar(radius, angle: i * 360deg / count)
        sphere(radius: ball / 2, center: (spot.x, spot.y, 8mm))?
    }
    design(parts: [part("wheel", wheel.cut_all(pockets)?)?])
}"#;

#[test]
fn a_computed_count_drives_the_ring_and_its_radius() {
    let case = Case::new(RING);
    assert_eq!(case.number(&case.model, "count"), 20.);
    let steps = &case.model.parts()[0].single_body().unwrap().then;
    assert!(steps.iter().any(|step| matches!(
        &step.work,
        Work::Pattern(p) if matches!(
            &*p.layout,
            PatternLayout::Ring { count, .. } if *count == Formula::of(&key("count"))
        )
    )));
    let affected = case.model.affected_by(&key("spacing")).unwrap();
    assert!(affected.features.len() >= 2);
    for (spacing, count) in [(5.5, 23.), (5.6, 23.), (5.9, 21.), (6.5, 19.), (7., 18.)] {
        let edited = case.compare(&[("spacing", spacing), ("ball", 3.)]);
        assert_eq!(case.number(&edited, "count"), count, "{spacing}");
    }
}

#[test]
fn blocks_on_a_ring_do_not_turn() {
    let case = Case::new(
        r#"//! Upright posts around a disc
/// Post count
input posts: Int = 5 in 3..=8
/// Ring radius
input reach: Length = 12mm in 10mm..=14mm
fn build() -> Result<Design> {
    let disc = cylinder(radius: 18mm, height: 3mm, at: (0mm, 0mm, 0mm))?
    let made = for i in 0..posts {
        let p = polar(reach, angle: 10deg + i * 360deg / posts)
        box(width: 4mm, depth: 2mm, height: 6mm, center: (p.x, p.y, 5mm))?
    }
    design(parts: [part("disc", disc.join_all(made)?)?])
}"#,
    );
    let steps = &case.model.parts()[0].single_body().unwrap().then;
    assert!(steps.iter().any(|step| matches!(
        &step.work,
        Work::Pattern(p) if matches!(&*p.layout, PatternLayout::Ring { .. })
    )));
    case.compare(&[("posts", 7.), ("reach", 13.)]);
}

#[test]
fn an_edit_outside_the_range_breaks_its_requirement() {
    let case = Case::new(RING);
    let built = case
        .model
        .with_parameter(&key("spacing"), Formula::mm(8.))
        .unwrap()
        .rebuild()
        .unwrap();
    assert_eq!(case.number(built.model(), "count"), 16.);
    let failed: Vec<_> = built
        .model()
        .requirements()
        .filter(|(_, status)| !matches!(status, Status::Measured))
        .collect();
    assert!(
        matches!(&failed[..], [(_, Status::Failed { .. })]),
        "{failed:?}"
    );
}

#[test]
fn whole_numbers_drive_plain_sizes_down_to_the_last_bit() {
    let case = Case::new(
        r#"//! A comb with whole steps
/// Total span
input span: Length = 0.6mm in 0.3mm..=2mm
/// Step size
input step: Length = 0.1mm in 0.1mm..=0.5mm
fn build() -> Result<Design> {
    let whole = floor(span / step)
    let over = ceil(span / step)
    design(parts: [part("comb", box(width: whole * 2mm, depth: over * 3mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?])
}"#,
    );
    for (span, step, whole, over) in [
        (0.3, 0.1, 2., 3.),
        (0.7, 0.1, 6., 7.),
        (1., 0.1, 10., 10.),
        (2., 0.5, 4., 4.),
        (0.5, 0.2, 2., 3.),
    ] {
        let edited = case.compare(&[("span", span), ("step", step)]);
        assert_eq!(case.number(&edited, "whole"), whole, "{span} / {step}");
        assert_eq!(case.number(&edited, "over"), over, "{span} / {step}");
    }
}

#[test]
fn counts_that_capture_cannot_prove_are_losses() {
    let count = |count: &str| {
        refused(&format!(
            r#"//! A plate with a computed width
/// Block size
input size: Length = 6mm in 5mm..=8mm
fn sum(a: Length, b: Length) -> Length {{ a.hypot(b) }}
fn build() -> Result<Design> {{
    let block = box(width: size, depth: size, height: size, center: (0mm, 0mm, 0mm))?
    let far = (size, 0mm).distance_to((0mm, size))
    let count = {count}
    design(parts: [part("plate", box(width: count * 1mm, depth: 10mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?])
}}"#
        ))
    };
    for unproven in [
        "round(size / 1mm)",
        "floor(block.volume() / 1mm3)",
        "floor(size.hypot(8mm) / 1mm)",
        "floor(sum(a: size, b: 8mm) / 1mm)",
        "floor(far / 1mm)",
        "floor(3mm.hypot(4mm) / 1mm)",
    ] {
        let losses = count(unproven);
        assert!(
            losses.iter().any(|t| t.why.contains(unproven)),
            "{unproven}: {losses:?}"
        );
    }
}
