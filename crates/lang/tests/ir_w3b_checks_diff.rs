//! The checks of whole assemblies, compared with new builds of the same design
//!
//! Every edit is made twice: as another value of a parameter in the shared model, and in the source for
//! the SDK. Both have to agree on the solids and on each verdict. `checks_extra_project.rs` of the project
//! crate saves and opens the same benchmarks

use std::collections::BTreeSet;
use std::path::PathBuf;

use feruscad::{Exceptions, Printer, Subject, Verdict};
use feruscad_files::parametric::{
    AssemblyCheck, Check, Formula, IntentKind, Key, MotionCheck, ParametricModel, Rebuilt, Status,
};
use feruscad_lang::{
    BuildOutcome, FileName, Job, capture,
    parametric::{Capture, PartialCapture, lower, part_key},
    source::Source,
};

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

fn benchmark(name: &str) -> Source {
    let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let name = format!("models/benchmarks/{name}.fcad");
    let text = std::fs::read_to_string(root.join(&name)).unwrap();
    Source::new(name, text)
}

fn design(body: &str) -> Source {
    Source::new("checks.fcad", format!("//! Checks\n{body}\n"))
}

fn complete(source: &Source) -> ParametricModel {
    lower(source, key("model"))
        .unwrap()
        .into_complete()
        .unwrap_or_else(|lost| panic!("{}: {:#?}", source.name(), lost.omissions()))
}

fn partial(source: &Source) -> PartialCapture {
    match lower(source, key("model")).unwrap() {
        Capture::Partial(own) => own,
        Capture::Complete(_) => panic!("{} lost nothing", source.name()),
    }
}

/// What failed, by the kind of check and the parts, or the message of an `ensure`
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Fault {
    About(&'static str, BTreeSet<String>),
    Refused(String),
    Unprintable,
    /// Parts of an assembly that are too close to each other
    Crowded,
}

fn about<'a>(what: &'static str, parts: impl IntoIterator<Item = &'a str>) -> Fault {
    let parts = parts.into_iter().map(|own| own.replace('-', "_"));
    Fault::About(what, parts.collect())
}

/// Names a check as the report of the SDK does
fn fault(check: &Check, reason: &str) -> Fault {
    let names = |all: &[Key]| all.iter().map(Key::to_string).collect::<Vec<_>>();
    let on = |what, all: &[Key]| about(what, names(all).iter().map(String::as_str));
    let refused = || Fault::Refused(reason.to_owned());
    match check {
        Check::Clearance { between, .. } => on("clearance", between),
        Check::RestsOn { upper, lower, .. } => on("rests on", &[upper.clone(), lower.clone()]),
        Check::Motion(own) => match own.as_ref() {
            MotionCheck::Sweep { .. } => on("motion", &[]),
            MotionCheck::StopsAt { moving, .. } => on("play", moving),
            MotionCheck::GearGap { .. } => refused(),
            MotionCheck::Assembly(own) => match own.as_ref() {
                AssemblyCheck::Held { between, .. }
                | AssemblyCheck::MeshClearance { between, .. } => on("clearance", between),
                AssemblyCheck::Play { moving, .. } => on("play", moving),
                AssemblyCheck::Joined { .. } => on("motion", &[]),
                // a tool that is blocked is told about the part below the head alone
                AssemblyCheck::Fastener(own) => on("screw", &own.stack[..1]),
                AssemblyCheck::MassAtMost { part, .. } => on("mass", std::slice::from_ref(part)),
                AssemblyCheck::Nozzle { .. } => Fault::Unprintable,
                AssemblyCheck::ClearanceAll { .. } => Fault::Crowded,
                AssemblyCheck::Solids(_) | AssemblyCheck::Mesh { .. } => refused(),
            },
        },
        _ => refused(),
    }
}

fn faults_of(built: &Rebuilt) -> BTreeSet<Fault> {
    let failed = built
        .model()
        .requirements()
        .filter_map(|(own, status)| match status {
            Status::Measured => None,
            Status::Failed { .. } => Some(fault(&own.check, &own.reason)),
            other => panic!("{}: {other:?}", own.reason),
        });
    failed.collect()
}

/// The faults of a new build, which stops at the first `ensure` that does not hold
fn compare_with_new_build(built: &Rebuilt, source: &Source, sizes: &[(String, String)]) {
    let found = faults_of(built);
    let mut run = capture::run(&Job {
        source,
        sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|file: FileName| panic!("no file {file:?}"),
    })
    .unwrap_or_else(|errors| panic!("{}: {errors:?}", source.name()));
    let design = match run.take_result() {
        BuildOutcome::Design(design) => design,
        BuildOutcome::BrokenRules(rules) => {
            assert!(!rules.is_empty() && !found.is_empty(), "{rules:?}");
            return;
        }
        BuildOutcome::Refused(why) => {
            let why = format!("{why:?}");
            let is_told = |own: &Fault| match own {
                Fault::Refused(own) => why.contains(own),
                Fault::Unprintable => true,
                Fault::Crowded => why.contains("too_close") || why.contains("overlap"),
                // a thread out of reach is refused before there is a report
                Fault::About(what, _) => *what == "screw" && why.contains("out_of_range"),
            };
            assert!(found.iter().any(is_told), "{why} but {found:#?}");
            return;
        }
        other => panic!("{sizes:?}: {other:?}"),
    };
    for part in design.parts() {
        let own = built.part(&key(part.name().as_str())).unwrap();
        for (body, expected) in own.bodies().zip(part.bodies()) {
            let name = part.name();
            assert!(body.matches_solid(expected.solid().kernel()), "{name}");
        }
    }
    let report = match design.verify(&Exceptions::none()) {
        Ok(ok) => ok.report().clone(),
        Err(e) => e.report,
    };
    let mut expected = BTreeSet::new();
    for answer in &report.answers {
        if matches!(answer.verdict, Verdict::Holds(_)) {
            continue;
        }
        let parts = answer.parts.iter().map(|own| own.as_str());
        expected.insert(match answer.subject {
            Subject::Clearance => about("clearance", parts),
            Subject::RestsOn => about("rests on", parts),
            Subject::Play => about("play", parts),
            Subject::Motion => about("motion", []),
            Subject::Fastener | Subject::ToolAccess => about("screw", parts.take(1)),
            Subject::MassAtMost => about("mass", parts),
            // what every design has to keep to is not part of the model
            _ => continue,
        });
    }
    assert_eq!(found, expected, "{sizes:?}");
}

/// Another value for an input or for a constant of the source
#[derive(Clone, Copy)]
struct Edit(&'static str, f64);

impl Edit {
    fn sources(self, source: &Source) -> (Source, Vec<(String, String)>) {
        let Self(name, value) = self;
        let declared = format!("let {name} = ");
        if source.text().contains(&format!("input {name}:")) {
            return (
                Source::new(source.name(), source.text()),
                vec![(name.to_owned(), format!("{value}mm"))],
            );
        }
        let (before, after) = source.text().split_once(&declared).unwrap();
        let (_, after) = after.split_once('\n').unwrap();
        let text = format!("{before}{declared}{value}mm\n{after}");
        (Source::new(source.name(), text), Vec::new())
    }
}

/// Makes one edit in both ways, and gives what fails afterwards
fn edited(source: &Source, before: &Rebuilt, edit: Edit) -> BTreeSet<Fault> {
    let Edit(name, value) = edit;
    let name = key(name);
    let old = before.model();
    let updated = old.with_parameter(&name, Formula::mm(value)).unwrap();
    for (own, status) in updated.requirements() {
        assert!(
            matches!(status, Status::Invalidated { .. }),
            "{}",
            own.reason
        );
    }
    let after = updated.rebuild().unwrap();
    // a verdict only changes where the model says that the parameter matters
    let affected = old.affected_by(&name).unwrap().requirements;
    for (own, status) in old.requirements() {
        let now = after.model().status(&own.name).unwrap();
        assert!(
            status == now || affected.contains(&own.name),
            "{} went from {status:?} to {now:?}, and {name} should not matter",
            own.reason
        );
    }
    // verdicts that are kept from the earlier build have to be the same ones
    let (quick, _) = updated.rebuild_from(before).unwrap();
    assert_eq!(faults_of(&quick), faults_of(&after));
    let (source, sizes) = edit.sources(source);
    compare_with_new_build(&after, &source, &sizes);
    faults_of(&after)
}

fn built(source: &Source) -> Rebuilt {
    let built = complete(source).rebuild().unwrap();
    assert_eq!(faults_of(&built), BTreeSet::new());
    compare_with_new_build(&built, source, &[]);
    built
}

/// Everything about one benchmark: edits that keep all checks, and ones that break these
fn check_benchmark(name: &str, passing: &[Edit], failing: &[(Edit, Vec<Fault>)]) {
    let source = benchmark(name);
    let own = built(&source);
    std::thread::scope(|scope| {
        for edit in passing {
            let (source, own) = (&source, &own);
            scope.spawn(move || {
                let Edit(name, value) = *edit;
                assert_eq!(
                    edited(source, own, *edit),
                    BTreeSet::new(),
                    "{name} = {value}"
                );
            });
        }
        for (edit, faults) in failing {
            let (source, own) = (&source, &own);
            scope.spawn(move || {
                let Edit(name, value) = *edit;
                let expected = faults.iter().cloned().collect();
                assert_eq!(edited(source, own, *edit), expected, "{name} = {value}");
            });
        }
    });
}

fn refused(message: &str) -> Fault {
    Fault::Refused(message.to_owned())
}

#[test]
fn filter_wheel_is_complete() {
    check_benchmark(
        "filter-wheel",
        &[Edit("pocket", 1.5), Edit("pocket", 3.), Edit("flat", 2.9)],
        &[
            (
                Edit("end_play", 0.5),
                vec![about("clearance", ["collar", "wheel"])],
            ),
            (
                Edit("index_x", 35.5),
                vec![about("clearance", ["index_pin", "wheel"])],
            ),
        ],
    );
}

#[test]
fn geared_drive_housing_is_complete() {
    check_benchmark(
        "geared-drive-housing",
        &[Edit("throw", 7.), Edit("throw", 10.)],
        &[
            (
                Edit("backlash", 0.1),
                vec![
                    about("motion", []),
                    refused("the teeth need running clearance and continuous contact"),
                ],
            ),
            (Edit("shaft_gap", 0.3), vec![about("play", ["pinion"])]),
            (
                Edit("floor", 4.5),
                vec![
                    about("clearance", ["bolt_0", "housing"]),
                    about("clearance", ["bolt_1", "housing"]),
                    about("screw", ["housing"]),
                ],
            ),
        ],
    );
}

#[test]
fn gusseted_motor_bracket_is_complete() {
    let motor = |bolt| about("clearance", [bolt, "motor"]);
    check_benchmark(
        "gusseted-motor-bracket",
        &[
            Edit("axis_height", 30.),
            Edit("axis_height", 46.),
            Edit("length", 72.),
            Edit("web", 6.),
            Edit("half_span", 40.),
        ],
        &[
            (
                Edit("stock", 5.),
                vec![
                    motor("bolt_0"),
                    motor("bolt_1"),
                    motor("bolt_2"),
                    motor("bolt_3"),
                    about("screw", ["mount"]),
                    refused("the base and upright need 6 mm stock"),
                    refused("both sides need a full 5 mm gusset"),
                ],
            ),
            (
                Edit("socket", 7.5),
                vec![refused("the socket fouls the bracket")],
            ),
        ],
    );
}

/// Builds a design, and makes an edit that keeps its checks and one that breaks some
fn check_design(body: &str, keeps: Edit, breaks: Edit, faults: Vec<Fault>) {
    let source = design(body);
    let own = built(&source);
    assert_eq!(edited(&source, &own, keeps), BTreeSet::new());
    assert_eq!(edited(&source, &own, breaks), faults.into_iter().collect());
}

/// A base with a pocket of 10 x 10 x 5 mm and a block in it
fn in_a_pocket(body: &str) -> String {
    pocket_with("part", body)
}

/// The same where the block is made by `made`, which says whether it prints
fn pocket_with(made: &str, body: &str) -> String {
    format!(
        r#"let lift = 0mm
let wide = 9mm
fn build() -> Result<Design> {{
    let base = part("base", box(width: 20mm, depth: 20mm, height: 10mm, center: (0mm, 0mm, 5mm))?
        .cut(box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 10mm))?)?)?
    let block = {made}("block", box(width: wide, depth: 9mm, height: 5mm, center: (0mm, 0mm, 7.5mm + lift))?)?
    {body}
}}"#
    )
}

#[test]
fn fits_as_methods_and_as_functions() {
    let cases = [
        ("part", "block.rests_on(base)?", "rests on"),
        ("part", "rests_on(block, base)?", "rests on"),
        // only one of two parts of the same size may print
        ("reference", "block.seats(base)?", "clearance"),
        ("reference", "seats(block, base)?", "clearance"),
    ];
    for (made, fit, what) in cases {
        check_design(
            &pocket_with(
                made,
                &format!("design(parts: [base, block], fits: [{fit}])"),
            ),
            Edit("wide", 8.),
            Edit("lift", 1.),
            vec![about(what, ["block", "base"])],
        );
    }
    for fit in [
        "pin.press(ring, overlap: 0.2mm)?",
        "press(pin, ring, overlap: 0.2mm)?",
    ] {
        check_design(
            &format!(
                r#"let radius = 5.2mm
let tall = 6mm
fn build() -> Result<Design> {{
    let ring = part("ring", cylinder(radius: 10mm, height: tall, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 5mm, height: 20mm, at: (0mm, 0mm, -5mm))?)?)?
    let pin = part("pin", cylinder(radius, height: 6mm, at: (0mm, 0mm, 0mm))?)?
    design(parts: [ring, pin], fits: [{fit}])
}}"#
            ),
            Edit("tall", 7.),
            Edit("radius", 5.5),
            vec![about("clearance", ["pin", "ring"])],
        );
    }
}

#[test]
fn plays_along_and_around() {
    let with = |requirement: &str| {
        in_a_pocket(&format!(
            "design(parts: [base, block], requirements: [{requirement}?])"
        ))
    };
    let play = || vec![about("play", ["block"])];
    let narrow = Edit("wide", 8.);
    check_design(
        &with("block.slides_free(Z)"),
        narrow,
        Edit("wide", 11.),
        play(),
    );
    check_design(
        &with("block.stops_at(1mm, along: X)"),
        Edit("wide", 9.5),
        Edit("wide", 6.),
        play(),
    );
    check_design(
        &with("block.stops_at(20deg, around: Z)"),
        Edit("wide", 9.5),
        Edit("wide", 4.),
        play(),
    );
    check_design(
        &with("part_play(block, along: X, locked: 1.2mm)"),
        Edit("wide", 9.5),
        Edit("wide", 6.),
        play(),
    );
    check_design(
        &with("part_play(block, along: X, at_least: 0.4mm)"),
        narrow,
        Edit("wide", 9.8),
        play(),
    );
}

#[test]
fn fasteners_in_plastic_and_in_an_insert() {
    let screwed = |before: &str, base: &str, medium: &str| {
        format!(
            r#"let deep = 12mm
let thick = 4mm
fn build() -> Result<Design> {{
    let s = screw(.SocketHeadCap, .M3, 12mm)?
{before}    let at = (0mm, 0mm, 20mm + thick)
    let block = box(width: 24mm, depth: 24mm, height: 20mm, center: (0mm, 0mm, 10mm))?
    let cover = part("cover", box(width: 24mm, depth: 24mm, height: thick, center: (0mm, 0mm, 20mm + thick / 2))?
        .cut(cylinder(radius: 1.7mm, height: 40mm, at: (0mm, 0mm, 0mm))?)?)?
    let base = part("base", {base})?
    let held = check_fastener(s, at: at, into: -Z, under: cover, last: base, medium: {medium})?
    design(parts: [base, cover], requirements: [held])
}}"#
        )
    };
    let plastic =
        "block.cut(cylinder(radius: 1.25mm, height: deep, at: (0mm, 0mm, 20mm - deep))?)?";
    check_design(
        &screwed("", plastic, ".Plastic"),
        Edit("deep", 14.),
        Edit("deep", 8.),
        vec![about("screw", ["cover"])],
    );
    let insert = "block.cut(cylinder(radius: 2mm, height: deep, at: (0mm, 0mm, 20mm - deep))?)?";
    check_design(
        &screwed(
            "    let insert = heat_set_insert(.M3)?\n",
            insert,
            ".HeatSetInsert(insert, grip: thick)",
        ),
        Edit("deep", 14.),
        Edit("deep", 6.),
        vec![about("screw", ["cover"])],
    );
}

/// Every screw is looked at from the head to the tip, and each size can spoil another part of that
#[test]
fn screws_of_all_kinds_with_every_size_changed() {
    const BLIND: &str = "cylinder(radius: bore, height: deep, at: (0mm, 0mm, 20mm - deep))?";
    // the nut comes from below
    const POCKET: &str = "cylinder(radius: 1.7mm, height: 30mm, at: (0mm, 0mm, 0mm))?
        .join(cylinder(radius: bore, height: 27mm - deep, at: (0mm, 0mm, 0mm))?)?";
    const STEPPED: &str = "cylinder(radius: pass, height: 40mm, at: (0mm, 0mm, 0mm))?
        .join(cylinder(radius: 4mm, height: 20mm, at: (0mm, 0mm, 20mm + thick))?)?";
    const CONE: &str = "cylinder(radius: pass, height: 40mm, at: (0mm, 0mm, 0mm))?
        .join(cone(bottom: 0.2mm, top: 3.4mm, height: 3.2mm, at: (0mm, 0mm, 16.8mm + thick))?)?
        .join(cylinder(radius: 4mm, height: 20mm, at: (0mm, 0mm, 20mm + thick))?)?";
    const WIDE: &str = "cylinder(radius: pass, height: 40mm, at: (0mm, 0mm, 0mm))?
        .join(cylinder(radius: 6.5mm, height: 20mm, at: (0mm, 0mm, 20mm + thick))?)?";
    let (cap, hex) = (".SocketHeadCap", ".HexBolt");
    let insert = ".HeatSetInsert(heat_set_insert(.M3)?, grip: thick)";
    let kinds = [
        (cap, ".Plastic", "wall: 1.5mm", 1.25, BLIND, STEPPED),
        (
            cap,
            ".Metal",
            "tool: .Round(7mm), access: 15mm",
            1.25,
            BLIND,
            STEPPED,
        ),
        (
            ".ButtonHead",
            ".Metal",
            "thread: 6mm, tip_room: 2mm",
            1.25,
            BLIND,
            STEPPED,
        ),
        (
            ".Countersunk",
            ".Plastic",
            "may_stand_out: true",
            1.25,
            BLIND,
            CONE,
        ),
        (hex, ".Plastic", "may_stand_out: true", 1.25, BLIND, WIDE),
        (
            hex,
            ".Nut(nut(.M3), grip: 9mm)",
            "wall: 1mm",
            3.4,
            POCKET,
            WIDE,
        ),
        (cap, insert, "wall: 2mm", 2., BLIND, STEPPED),
    ];
    let edits = [
        Edit("long", 8.),
        Edit("long", 11.),
        Edit("long", 20.),
        Edit("thick", 1.),
        Edit("thick", 5.),
        Edit("thick", 9.),
        Edit("bore", 1.),
        Edit("bore", 1.3),
        Edit("bore", 1.45),
        Edit("bore", 3.3),
        Edit("deep", 5.),
        Edit("deep", 11.),
        Edit("deep", 19.),
        Edit("deep", 21.),
        Edit("pass", 1.4),
        Edit("pass", 1.8),
        Edit("pass", 3.2),
        Edit("sink", 1.),
        Edit("sink", 5.),
        Edit("wide", 5.),
        Edit("wide", 10.),
        Edit("aside", 3.),
        Edit("aside", 5.),
    ];
    std::thread::scope(|scope| {
        for (kind, medium, rules, bore, hole, recess) in kinds {
            scope.spawn(move || {
                let source = design(&format!(
                    r#"let long = 12mm
let thick = 4mm
let bore = {bore}mm
let deep = 12mm
let pass = 1.7mm
let sink = 3.4mm
let wide = 24mm
let aside = 20mm
fn build() -> Result<Design> {{
    let s = screw({kind}, .M3, long)?
    let at = (0mm, 0mm, 20mm + thick)
    let base = part("base", box(width: wide, depth: 24mm, height: 20mm, center: (0mm, 0mm, 10mm))?.cut({hole})?)?
    let cover = part("cover", box(width: wide, depth: 24mm, height: thick + sink, center: (0mm, 0mm, 20mm + (thick + sink) / 2))?
        .cut({recess})?)?
    let post = part("post", box(width: 2mm, depth: 2mm, height: 20mm, center: (aside, 0mm, 42mm))?)?
    let held = check_fastener(s, at: at, into: -Z, under: cover, last: base, medium: {medium}, {rules})?
    design(parts: [base, cover, post], requirements: [held])
}}"#
                ));
                let own = built(&source);
                let holds = edits.map(|edit| edited(&source, &own, edit).is_empty());
                let kept = holds.iter().filter(|own| **own).count();
                assert!((1..edits.len()).contains(&kept), "{kind} {medium}: {holds:?}");
            });
        }
    });
}

#[test]
fn mass_volume_and_bounds() {
    let source = |body: &str| {
        format!(
            r#"let tall = 10mm
let wide = 20mm
fn build() -> Result<Design> {{
    let block = box(width: wide, depth: 10mm, height: tall, center: (0mm, 0mm, tall / 2))?
        .cut(cylinder(radius: 2mm, height: 40mm, at: (0mm, 0mm, -10mm))?)?
{body}
}}"#
        )
    };
    check_design(
        &source(
            r#"    let block = part("block", block)?
    design(parts: [block], requirements: [mass_at_most(block, 3g, density: 1.24g/cm3)?])"#,
        ),
        Edit("tall", 11.),
        Edit("tall", 15.),
        vec![about("mass", ["block"])],
    );
    // the ledges are in no part, and each round of the loop is a check of its own
    check_design(
        &source(
            r#"    let other = box(width: 5mm, depth: 5mm, height: 5mm, center: (30mm, 0mm, 10mm))?
    for x in [-7mm, 7mm] {
        let ledge = box(width: 2mm, depth: 2mm, height: 9mm, center: (x, 0mm, 4.5mm))?
        ensure(block.common(ledge)?.volume() >= ledge.volume() - 0.01mm3, "the ledge at {x} has to be whole")?
    }
    ensure(block.bounds().high().z - other.bounds().low().z >= 2mm, "both have to be side by side")?
    design(parts: [part("block", block)?, part("other", other)?])"#,
        ),
        Edit("wide", 24.),
        Edit("tall", 9.),
        vec![refused("both have to be side by side")],
    );
}

#[test]
fn what_a_nozzle_can_draw() {
    let source = |body: &str| {
        format!(
            r#"let wide = 2mm
let high = 0.6mm
fn build() -> Result<Design> {{
{body}
    design(parts: [part("plate", box(width: 20mm, depth: 20mm, height: 3mm, center: (0mm, 0mm, 0mm))?)?])
}}"#
        )
    };
    check_design(
        &source("    STANDARD_NOZZLE.check_relief(high, .Upright)?"),
        Edit("high", 0.8),
        Edit("high", 0.05),
        vec![Fault::Unprintable],
    );
    check_design(
        &source("    STANDARD_NOZZLE.check_drawing(rectangle(width: wide, height: 8mm)?)?"),
        Edit("wide", 1.),
        Edit("wide", 0.1),
        vec![Fault::Unprintable],
    );
}

#[test]
fn options_that_the_model_cannot_hold_are_told() {
    let sources = [
        // the printer decides how much a press fit overlaps
        in_a_pocket("design(parts: [base, block], fits: [block.press(base)?])"),
        in_a_pocket(
            r#"let rod = cylinder(radius: 1mm, height: wide, at: (0mm, 0mm, 0mm))?
    ensure(rod.volume() > 1mm3 || wide > 1mm, "either")?
    design(parts: [base, block])"#,
        ),
    ];
    for source in sources {
        let own = partial(&design(&source));
        let mut told = own.omissions().iter();
        assert!(
            told.any(|own| own.what == IntentKind::Requirements),
            "{own:#?}"
        );
    }
}
