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
        // the model keeps a slide of two parts as a clearance on the way
        Check::Clearance { .. } if reason.contains("keeps_clear") => on("motion", &[]),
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
                AssemblyCheck::Procedure(_)
                | AssemblyCheck::Solids(_)
                | AssemblyCheck::Mesh { .. } => refused(),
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
    compare_on(built, source, sizes, Printer::unmeasured());
}

fn compare_on(built: &Rebuilt, source: &Source, sizes: &[(String, String)], printer: Printer) {
    let found = faults_of(built);
    let mut run = capture::run(&Job {
        source,
        sizes,
        printer,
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
        // a seat is for a part that nobody prints, and walls that meet are for any two
        ("reference", "block.seats(base)?", "clearance"),
        ("reference", "seats(block, base)?", "clearance"),
        ("part", "block.line_to_line(base)?", "clearance"),
        (
            "part",
            "line_to_line(block, base, within: 0.05mm)?",
            "clearance",
        ),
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
    // the block meets a wall of 5 mm with a side of the same height, and covers less of it once lifted
    for asked in [
        "block.stops_at(1mm, along: X, deeper_than: lift + 4mm)",
        "part_play(block, along: X, locked: 1mm, deeper_than: lift + 4mm)",
    ] {
        check_design(&with(asked), Edit("lift", 0.3), Edit("lift", 2.), play());
    }
}

#[test]
fn the_depth_of_a_catch_follows_the_nozzle() {
    // the wall is 5 mm high: 4.9 mm with a nozzle of 0.4 mm is enough, and 5.1 mm with 0.6 mm is not
    let asked = "part_play(block, along: X, at_most: 1mm, deeper_than: 4.5mm + printer.nozzle)?";
    let source = design(&in_a_pocket(&format!(
        "design(parts: [base, block], requirements: [{asked}])"
    )));
    let before = built(&source);
    let mut wide = before.model().printer().unwrap();
    wide.nozzle = 0.6;
    let after = before.model().with_printer(wide).unwrap();
    let after = after.rebuild().unwrap();
    assert_eq!(faults_of(&after), [about("play", ["block"])].into());
    let profile = r#"{ "format": "kit-printer", "version": 1, "nozzle_mm": 0.6 }"#;
    compare_on(&after, &source, &[], Printer::parse(profile).unwrap());
}

#[test]
fn fasteners_in_plastic_wood_anchors_and_inserts() {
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
    check_design(
        &screwed("", plastic, ".Wood"),
        Edit("thick", 6.),
        Edit("thick", 7.),
        vec![about("screw", ["cover"])],
    );
    let insert = "block.cut(cylinder(radius: 2mm, height: deep, at: (0mm, 0mm, 20mm - deep))?)?";
    check_design(
        &screwed("", insert, ".Anchor(hole: 4mm, depth: thick + 3mm)"),
        Edit("thick", 3.),
        Edit("thick", 5.),
        vec![about("screw", ["cover"])],
    );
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

#[test]
fn wood_pilots_and_anchor_entry_faces_replay_after_edits() {
    let mount = |stock: &str, radius: f64, medium: &str| {
        format!(
            r#"let bore = {radius}mm
fn build() -> Result<Design> {{
    let s = screw(.SocketHeadCap, .M4, 14mm)?
    let cover = part("cover", box(width: 24mm, depth: 24mm, height: 4mm, center: (0mm, 0mm, 2mm))?
        .cut(cylinder(radius: 2.25mm, height: 6mm, at: (0mm, 0mm, -1mm))?)?)?
    let stock = {stock}
    let wall = reference("wall", stock.cut(cylinder(radius: bore, height: 15mm, at: (0mm, 0mm, -14mm))?)?)?
    let held = check_fastener(s, at: (0mm, 0mm, 4mm), into: -Z, under: cover, last: wall, medium: {medium})?
    design(parts: [cover, wall], requirements: [held])
}}"#
        )
    };
    let flat = "box(width: 24mm, depth: 24mm, height: 20mm, center: (0mm, 0mm, -10mm))?";
    check_design(
        &mount(flat, 1.25, ".Wood"),
        Edit("bore", 1.65),
        Edit("bore", 2.1),
        vec![about("screw", ["cover"])],
    );
    let chamfer = format!(
        "{flat}.cut(cone(bottom: 2.8mm, top: 3.8mm, height: 1mm, at: (0mm, 0mm, -0.4mm))?)?"
    );
    let curved = "cylinder(radius: 100mm, height: 24mm, at: (0mm, -100mm, -12mm))?.moved(turn(90deg, around: X))?";
    for stock in [chamfer.as_str(), curved] {
        let source = design(&mount(stock, 3., ".Anchor(hole: 6mm, depth: 8mm)"));
        let own = built(&source);
        assert_eq!(
            edited(&source, &own, Edit("bore", 2.9)),
            BTreeSet::from([about("screw", ["cover"])])
        );
    }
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
        (cap, ".Wood", "wall: 1.5mm", 1.1, BLIND, STEPPED),
        (
            cap,
            ".Anchor(hole: 6mm, depth: 8mm)",
            "wall: 1.5mm",
            3.,
            BLIND,
            STEPPED,
        ),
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

/// Whether the shared model lost a requirement, with what it says about that
fn told_losses(source: &Source) -> Vec<String> {
    let own = partial(source);
    let lost = own.omissions().iter();
    let told: Vec<_> = lost
        .filter(|own| own.what == IntentKind::Requirements)
        .map(|own| own.why.clone())
        .collect();
    assert!(!told.is_empty(), "{own:#?}");
    told
}

/// The checks of a model that lost something, in the order of the design
fn kept_checks(source: &Source) -> Vec<Check> {
    let own = partial(source).into_partial_model();
    let all = own.requirements();
    all.map(|(own, _)| own.check.clone()).collect()
}

/// What a new build says where the SDK refuses it
fn refusal(source: &Source) -> String {
    let mut run = capture::run(&Job {
        source,
        sizes: &[],
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|file: FileName| panic!("no file {file:?}"),
    })
    .unwrap_or_else(|errors| panic!("{}: {errors:?}", source.name()));
    match run.take_result() {
        BuildOutcome::Refused(why) => format!("{why:?}"),
        other => panic!("{}: {other:?}", source.text()),
    }
}

/// Two plates on each other and a bar beside them, which `gap` keeps away
fn beside(body: &str) -> String {
    format!(
        r#"let gap = 0.4mm
let least = 0.2mm
fn build() -> Result<Design> {{
    let base = part("base-plate", box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
    let lid = part("lid", box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, 6mm))?)?
    let bar = part("bar", box(width: 4mm, depth: 20mm, height: 8mm, center: (12mm + gap, 0mm, 4mm))?)?
{body}
}}"#
    )
}

#[test]
fn clearance_between_all_parts_of_an_assembly() {
    let bodies = [
        // by the parts and by their names
        r#"    let whole = assembly("all", parts: [base, lid, bar])?
    whole.check_clearance(least: least, touching: [pair(base, lid)])?
    design(parts: whole.parts()?)"#,
        r#"    let whole = assembly("all", parts: [base, lid, bar])?
    check_clearance(whole, least: least, touching: [pair("lid", "base-plate")])?
    design(parts: [base, lid, bar])"#,
        // a loose group is like its parts, and a rigid one lets them touch
        r#"    let some = assembly("some", parts: [lid, bar])?
    assembly("all", parts: [base], groups: [some])?.check_clearance(least: least, touching: [pair(base, lid)])?
    design(parts: [base, lid, bar])"#,
        r#"    let stack = rigid_group("stack", parts: [base, lid])?
    assembly("all", parts: [bar], groups: [stack])?.check_clearance(least: least)?
    design(parts: [base, lid, bar])"#,
        // a rigid group alone is asked for the gaps between its own parts
        r#"    let stack = rigid_group("stack", parts: [base, lid, bar])?
    stack.check_clearance(least: least, touching: [pair(base, lid)])?
    design(parts: [base, lid, bar])"#,
        // a key stands on the lid and another one beside the bar, and the design has neither
        r#"    let post = part("post", box(width: 2mm, depth: 2mm, height: 2mm, center: (0mm, 0mm, 9mm))?)?
    let foot = (0mm, 0mm, 0mm)
    let tool = cylinder(radius: 1mm, height: 8mm, at: foot)?.moved(turn(90deg, around: X))?
    let probe = reference("probe", tool, place: (15mm + 2.2 * gap, 0mm, 4mm))?
    assembly("all", parts: [base, lid, bar, post, probe])?.check_clearance(least: least, touching: [pair(base, lid), pair("post", "lid")])?
    design(parts: [base, lid, bar])"#,
    ];
    for body in bodies {
        let source = design(&beside(body));
        let own = built(&source);
        for (edit, faults) in [
            (Edit("gap", 0.3), vec![]),
            (Edit("least", 0.4), vec![]),
            (Edit("gap", 0.1), vec![Fault::Crowded]),
            (Edit("gap", -0.1), vec![Fault::Crowded]),
            (Edit("least", 0.5), vec![Fault::Crowded]),
        ] {
            let found = edited(&source, &own, edit);
            assert_eq!(found, faults.into_iter().collect(), "{body}");
        }
    }
}

/// Only the key that turns the screw changes, which is no part of the design
#[test]
fn a_tool_of_a_clearance_check_follows_its_sizes() {
    let source = |tool: &str| {
        format!(
            r#"let thick = 3mm
let reach = 20mm
fn build() -> Result<Design> {{
    let plate = part("plate", box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, 2mm))?)?
    let roof = part("roof", box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, 32mm))?)?
    let key = {tool}
    let all = assembly("all", parts: [plate, roof, key])?
    all.check_clearance(least: 0.5mm, touching: [pair(key, plate)])?
    design(parts: [plate, roof])
}}"#
        )
    };
    let tools = [
        r#"part("key", cylinder(radius: thick, height: reach, at: (0mm, 0mm, 4mm))?)?"#,
        r#"part("key", cylinder(radius: thick, height: reach, at: (0mm, 0mm, 0mm))?, place: Z * 4mm)?"#,
        r#"reference("key", cylinder(radius: thick, height: reach, at: (0mm, 0mm, 0mm))?, place: Z * 4mm)?"#,
    ];
    for tool in tools {
        let source = source(tool);
        let (keeps, breaks) = (Edit("reach", 25.), Edit("reach", 26.));
        check_design(&source, keeps, breaks, vec![Fault::Crowded]);
        let model = complete(&design(&source));
        assert_eq!(model.parts().len(), 2);
        let [(only, _)] = model.requirements().collect::<Vec<_>>()[..] else {
            panic!("one requirement")
        };
        for size in ["reach", "thick"] {
            let affected = model.affected_by(&key(size)).unwrap();
            assert_eq!(affected.requirements, BTreeSet::from([only.name.clone()]));
        }
    }
}

#[test]
fn clearance_where_the_mates_put_the_parts() {
    let mated = |check: &str| {
        design(&format!(
            r#"let gap = 0.4mm
fn build() -> Result<Design> {{
    let low = rectangle(width: 40mm, height: 20mm)?.extrude(6mm)?.named("low")?
    let high = rectangle(width: 20mm, height: 20mm)?.extrude(5mm)?.named("high")?
    let rail = part("rail", low)?
    let slide = part("slide", high, place: (0mm, 0mm, 20mm))?
    let top = low.named_face("low".end())?.seat(of: rail)?
    let bottom = high.named_face("high".start())?.seat(of: slide)?
    let loose = assembly("all", parts: [rail, slide])?
    let mated = loose.mated([top.distance(bottom, gap: gap)?], held: [rail])?
    {check}
    design(parts: mated.parts()?)
}}"#
        ))
    };
    let source = mated("mated.assembly().check_clearance(least: 0.2mm)?");
    let own = built(&source);
    assert_eq!(edited(&source, &own, Edit("gap", 0.3)), BTreeSet::new());
    assert_eq!(
        edited(&source, &own, Edit("gap", 0.1)),
        BTreeSet::from([Fault::Crowded])
    );

    // the model has no places from before the mates
    let loose = mated("loose.check_clearance(least: 0.2mm)?");
    assert!(told_losses(&loose)[0].contains("check_clearance"));
}

#[test]
fn clearances_that_the_model_cannot_ask_for_are_told() {
    let lost = [
        // it moves the parts away from where the design has them
        r#"assembly("all", parts: [base, bar], place: (1mm, 0mm, 0mm))?.check_clearance(least: least)?"#,
        // another version of a part that the design has
        r#"assembly("all", parts: [base, part("bar", box(width: 2mm, depth: 2mm, height: 2mm, center: (0mm, 0mm, 40mm))?)?])?.check_clearance(least: least)?"#,
        // no part of the design is in it
        r#"assembly("all", parts: [part("post", box(width: 2mm, depth: 2mm, height: 2mm, center: (0mm, 0mm, 40mm))?)?])?.check_clearance(least: least)?"#,
        r#"assembly("all", parts: [base, bar])?.check_inter_group_clearance(least: least)?"#,
    ];
    for check in lost {
        let source = design(&beside(&format!(
            "    {check}\n    design(parts: [base, lid, bar])"
        )));
        let told = told_losses(&source);
        assert!(
            told.iter().any(|why| why.contains("clearance")),
            "{told:#?}"
        );
    }
}

/// A pin that is wider than the hole in a ring
fn pressed(inputs: &str, design: &str) -> String {
    format!(
        r#"{inputs}
let radius = 5.2mm
let tall = 6mm
fn build() -> Result<Design> {{
    let ring = part("ring", cylinder(radius: 10mm, height: tall, at: (0mm, 0mm, 0mm))?
        .cut(cylinder(radius: 5mm, height: 20mm, at: (0mm, 0mm, -5mm))?)?)?
    let pin = part("pin", cylinder(radius, height: 6mm, at: (0mm, 0mm, 0mm))?)?
    {design}
}}"#
    )
}

/// The SDK refuses a motion of a part against another one that a press fit holds, even where a looser
/// pin would have room enough for it
#[test]
fn a_press_fit_holds_the_parts_of_a_slide() {
    let source = design(&pressed(
        "",
        "design(parts: [ring, pin], fits: [press(ring, pin, overlap: 0.2mm)?], requirements: [motion(0mm, tall)?.with_fixed(ring)?.with_moving(pin, [pushed_slide(Z)])?.keeps_clear(0.2mm)?])",
    ));
    let own = complete(&source).rebuild().unwrap();
    compare_with_new_build(&own, &source, &[]);
    let motion = || about("motion", []);
    assert_eq!(faults_of(&own), BTreeSet::from([motion()]));
    assert_eq!(
        edited(&source, &own, Edit("radius", 4.7)),
        BTreeSet::from([motion(), about("clearance", ["pin", "ring"])])
    );

    // the same slide holds where nothing says that the two are one
    let loose = design(&pressed(
        "",
        "design(parts: [ring, pin], requirements: [motion(0mm, tall)?.with_fixed(ring)?.with_moving(pin, [pushed_slide(Z)])?.keeps_clear(0.2mm)?])",
    ));
    let own = complete(&loose).rebuild().unwrap();
    assert_eq!(edited(&loose, &own, Edit("radius", 4.7)), BTreeSet::new());

    // the length that a stop has to be deeper than stays with a press fit, and no such fit has a depth
    let asked = design(&pressed(
        "",
        "design(parts: [ring, pin], fits: [press(ring, pin, overlap: 0.2mm)?], requirements: [pin.stops_at(1mm, along: Z, deeper_than: 0.1mm)?])",
    ));
    let own = complete(&asked).rebuild().unwrap();
    compare_with_new_build(&own, &asked, &[]);
    assert_eq!(faults_of(&own), BTreeSet::from([about("play", ["pin"])]));

    // a stop is where the press fit is
    check_design(
        &pressed(
            "",
            "design(parts: [ring, pin], fits: [press(ring, pin, overlap: 0.2mm)?], requirements: [pin.stops_at(1mm, along: Z)?])",
        ),
        Edit("tall", 7.),
        Edit("radius", 5.5),
        vec![about("clearance", ["pin", "ring"])],
    );
}

/// The parts of a slide go as one for one class of the choice, and slide for all others
#[test]
fn a_chosen_class_decides_whether_a_slide_can_go() {
    let chosen = design(
        r#"/// How the bar sits beside the rail
input class: Fit = .Sliding
/// Gap between the two
input gap: Length = 0.2mm in 0mm..=1mm
fn build() -> Result<Design> {
    let rail = part("rail", box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 0mm))?)?
    let bar = part("bar", box(width: 10mm, depth: 10mm, height: 10mm, center: (10mm + gap, 0mm, 0mm))?)?
    let slide = motion(0mm, 8mm)?.with_fixed(rail)?.with_moving(bar, [pushed_slide(Z)])?
    design(parts: [rail, bar], fits: [fit_of(rail, bar, class, pulled: (0mm, 0mm, 0mm))?], requirements: [slide.keeps_clear(0.05mm)?])
}"#,
    );
    let own = complete(&chosen).rebuild().unwrap();
    let motion = |own: &Rebuilt| {
        let mut all = own.model().requirements();
        let slide = all
            .find(|(own, _)| own.reason.contains("keeps_clear"))
            .unwrap();
        match slide.1 {
            Status::Measured => None,
            other => Some(format!("{other:?}")),
        }
    };
    assert_eq!(motion(&own), None);
    for class in ["Press", "Snug", "Loose"] {
        let edited = own.model().with_choice(&key("class"), class).unwrap();
        let after = edited.rebuild().unwrap();
        let (quick, _) = edited.rebuild_from(&own).unwrap();
        assert_eq!(faults_of(&quick), faults_of(&after));
        compare_with_new_build(&after, &chosen, &[("class".into(), format!(".{class}"))]);
        let told = motion(&after);
        assert_eq!(told.is_some(), class == "Press", "{told:?}");
    }
}

#[test]
fn a_plain_order_cannot_replay_an_insertion_with_a_press_fit() {
    let source = design(&pressed(
        "",
        "design(parts: [ring, pin], fits: [press(ring, pin, overlap: 0.2mm)?],
            requirements: [assembly_order(base: [ring], steps: [insert_step(pin, -Z, tall)?])?])",
    ));
    assert!(
        told_losses(&source)
            .iter()
            .any(|loss| loss.contains("press("))
    );
    assert!(matches!(kept_checks(&source)[..], [.., Check::Outside]));
}

/// Stops go another way where the parts go as one, and nobody knows whether they do
#[test]
fn checks_that_an_unknown_press_fit_could_change_are_told() {
    let slide = "motion(0mm, tall)?.with_fixed(ring)?.with_moving(pin, [pushed_slide(Z)])?.keeps_clear(0.2mm)?";
    let stop = "pin.stops_at(1mm, along: Z)?";
    let order = "assembly_order(base: [ring], steps: [insert_step(pin, -Z, tall)?])?";
    let sources = [
        (
            "/// How the pin sits\ninput class: Fit = .Press",
            "[fit_of(ring, pin, class, pulled: (0mm, 0mm, 0mm))?]",
            vec![stop, order],
        ),
        // nobody reads this list before the build
        (
            "/// How tight the pin is\ninput force: Length = 1mm in 0mm..=2mm",
            "if force > 0mm { [press(ring, pin, overlap: 0.2mm)?] } else { [pin.rests_on(ring)?] }",
            vec![slide, stop, order],
        ),
    ];
    for (input, fits, requirements) in sources {
        let source = design(&pressed(
            input,
            &format!(
                "design(parts: [ring, pin], fits: {fits}, requirements: [{}])",
                requirements.join(", ")
            ),
        ));
        told_losses(&source);
        let kept = kept_checks(&source);
        let asked = &kept[kept.len() - requirements.len()..];
        for own in asked {
            assert!(matches!(own, Check::Outside), "{own:#?}");
        }
    }
}

#[test]
fn seats_need_a_part_that_nobody_prints() {
    let source = design(&in_a_pocket(
        "design(parts: [base, block], fits: [block.seats(base)?])",
    ));
    assert!(refusal(&source).contains("both parts print"));
    assert!(told_losses(&source)[0].contains("seats"));
    assert!(matches!(kept_checks(&source)[..], [.., Check::Outside]));
}

#[test]
fn ribs_that_a_nozzle_can_draw() {
    check_design(
        r#"let pitch = 3mm
fn build() -> Result<Design> {
    let blank = cylinder(radius: 18mm, height: 26mm, at: (0mm, 0mm, 0mm))?
    let grip = blank.gripped(on: blank.skin_at(at: (18mm, 0mm, 13mm), up: Z)?, length: 13mm, pitch: pitch)?
    STANDARD_NOZZLE.check_grip(grip)?
    design(parts: [part("knob", blank)?])
}"#,
        Edit("pitch", 3.5),
        Edit("pitch", 0.7),
        vec![Fault::Unprintable],
    );
}

/// A pair of gears that has to run, once in the shared model and once in a new build
#[test]
fn gears_that_the_sdk_refuses_do_not_hold() {
    let source = |first: &str, second: &str| {
        design(&format!(
            r#"fn build() -> Result<Design> {{
    let small = gear(module: 1.5mm, backlash: 0.25mm, {first})?
    let large = gear(module: 1.5mm, backlash: 0.25mm, {second})?
    ensure(small.mesh(large)?.contact >= 1.0, "the teeth have to touch")?
    design(parts: [part("plate", box(width: 20mm, depth: 20mm, height: 3mm, center: (0mm, 0mm, 0mm))?)?])
}}"#
        ))
    };
    let reasons = |source: &Source| -> Vec<String> {
        let built = complete(source).rebuild().unwrap();
        let all = built.model().requirements();
        all.filter_map(|(_, own)| match own {
            Status::Failed { reason, .. } => Some(reason.clone()),
            _ => None,
        })
        .collect()
    };
    let left = "teeth: 18, thickness: 6mm, lean: .Herringbone(20deg, .Left)";
    let right =
        |thick: f64| format!("teeth: 30, thickness: {thick}mm, lean: .Herringbone(20deg, .Right)");
    let plain = "teeth: 30, thickness: 6mm";
    for (first, second) in [
        (left, right(6.)),
        (
            "teeth: 10, thickness: 6mm, undercut: .Allowed",
            plain.into(),
        ),
        ("teeth: 18, thickness: 8mm", plain.into()),
    ] {
        built(&source(first, &second));
    }
    for (first, second, why) in [
        (left, right(8.), "as thick"),
        (
            "teeth: 10, thickness: 6mm",
            plain.into(),
            "lose a part of the flanks",
        ),
    ] {
        let source = source(first, &second);
        assert!(refusal(&source).contains(why));
        assert!(reasons(&source)[0].contains(why));
    }
}

#[test]
fn a_mass_with_a_relief_is_told() {
    let source = |extra: &str| {
        design(&format!(
            r#"let tall = 10mm
fn build() -> Result<Design> {{
    let block = part("block", box(width: 20mm, depth: 10mm, height: tall, center: (0mm, 0mm, tall / 2))?{extra})?
    design(parts: [block], requirements: [mass_at_most(block, 3g, density: 1.24g/cm3)?])
}}"#
        ))
    };
    let none = source(", relief: .By(0mm)");
    let own = built(&none);
    assert_eq!(
        edited(&none, &own, Edit("tall", 13.)),
        BTreeSet::from([about("mass", ["block"])])
    );
    for relief in [", relief: .By(0.2mm)", ", relief: .ByPrinter"] {
        let source = source(relief);
        let told = told_losses(&source);
        assert!(
            told.iter().any(|why| why.contains("mass_at_most")),
            "{told:#?}"
        );
    }
}

/// A grid makes the walls of a blend, so the volume may be off, and a limit that close is not clear
#[test]
fn a_mass_that_may_be_off_does_not_hold() {
    let source = |grams: f64| {
        design(&format!(
            r#"fn build() -> Result<Design> {{
    let left = box(width: 10mm, depth: 10mm, height: 10mm, center: (0mm, 0mm, 5mm))?
    let right = box(width: 10mm, depth: 10mm, height: 4mm, center: (8mm, 0mm, 2mm))?
    let joint = part("joint", left.blend(right, radius: 2mm, cell: 0.4mm)?)?
    design(parts: [joint], requirements: [mass_at_most(joint, {grams}g, density: 1g/cm3)?])
}}"#
        ))
    };
    let own = built(&source(5.));
    let grams = own.part(&key("joint")).unwrap().volume() / 1000.;
    let close = source(grams + 1e-4);
    let own = complete(&close).rebuild().unwrap();
    assert_eq!(faults_of(&own), BTreeSet::from([about("mass", ["joint"])]));
    compare_with_new_build(&own, &close, &[]);
}

/// The SDK refuses a part that one screw or one play names twice
#[test]
fn parts_that_are_named_twice_are_told() {
    let screw = |last: &str, through: &str| {
        format!(
            r#"fn build() -> Result<Design> {{
    let s = screw(.SocketHeadCap, .M3, 12mm)?
    let cover = part("cover", box(width: 24mm, depth: 24mm, height: 10mm, center: (0mm, 0mm, 25mm))?)?
    let base = part("base", box(width: 24mm, depth: 24mm, height: 10mm, center: (0mm, 0mm, 15mm))?)?
    let held = check_fastener(s, at: (0mm, 0mm, 30mm), into: -Z, under: cover, last: {last}, through: [{through}], medium: .Metal)?
    design(parts: [base, cover], requirements: [held])
}}"#
        )
    };
    let sources = [
        screw("cover", "base"),
        screw("base", "cover"),
        in_a_pocket(
            "design(parts: [base, block], requirements: [block.slides_free(Z, together_with: [block])?])",
        ),
        in_a_pocket(
            "design(parts: [base, block], requirements: [block.slides_free(Z, together_with: [base], without: [base])?])",
        ),
    ];
    for source in sources {
        let source = design(&source);
        refusal(&source);
        told_losses(&source);
    }
}

/// A requirement that nobody keeps does not count, and what lowering it tried leaves nothing behind
#[test]
fn a_check_that_fails_to_lower_leaves_nothing_behind() {
    let source = design(
        r#"/// Whether a post stands on the block
input tall: Bool = false
fn build() -> Result<Design> {
    let block = box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, 2mm))?
    for x in [1mm, 2mm] {
        let post = if tall { block.join(cylinder(radius: 3mm, height: 9mm, at: (x, 0mm, 0mm))?)? } else { block }
        ensure(post.volume() > 1mm3 || x > 1mm, "no measure can be in this")?
    }
    let shape = if tall { block.join(cylinder(radius: 3mm, height: 9mm, at: (0mm, 0mm, 0mm))?)? } else { block }
    design(parts: [part("block", shape)?])
}"#,
    );
    let own = partial(&source);
    let mut choices = own
        .omissions()
        .iter()
        .filter(|own| own.what == IntentKind::Choices);
    // the shape of the part still depends on the switch, and that is told where it does
    let told = &choices.next().expect("the switch is fixed").why;
    assert!(told.contains("line 10"), "{told}");
    assert!(choices.next().is_none(), "{own:#?}");
}

#[test]
fn a_nut_cannot_grant_a_direct_thread_allowance() {
    let text = include_str!("ir_completeness/procedure.fcad")
        .replace("medium: .Metal", "medium: .Nut(nut(.M3), grip: 9mm)")
        .replace(
            "fits: [drive",
            "fits: [press(plate, pin, overlap: 0.2mm)?, drive",
        );
    let source = Source::new("nut.fcad", text);
    let lost = partial(&source);
    assert!(
        lost.omissions()
            .iter()
            .any(|loss| loss.what == IntentKind::Requirements)
    );
    assert!(kept_checks(&source).contains(&Check::Outside));
}
