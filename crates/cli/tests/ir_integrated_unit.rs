//! Shared IR replay against independent language and SDK builds, before and after project I/O.

use feruscad::{
    Assembly, Check, Design, Direction, Exceptions, FaceName, Fit, Formula, IntentKind, Key, Mate,
    Move, Outcome, ParamScope, ParametricCapture, ParametricModel, Part, Point3, PointIn, Printer,
    Rebuilt, Requirement, Seat, Solid, Status, Subject, Verdict, Volume, degrees, mm,
};
use feruscad_kernel::{Placement, V3, v3};
use feruscad_lang::{
    BuildOutcome, Job, capture,
    parametric::{lower, part_key},
    source::Source,
};
use feruscad_models::{Model, Starter};

// feruscad-project is a workspace library but isn't a dependency of the CLI. Run the
// same cases a second time, linked against Cargo's locked libraries, with a real
// save/open between capture and replay. Keep the executable and archives together.
#[test]
fn projects_on_disk() {
    use std::process::Command;

    fn run(command: &mut Command) -> Vec<u8> {
        let result = command.output().unwrap();
        assert!(
            result.status.success(),
            "{:?} exited with {}\n{}",
            command.get_program(),
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        result.stdout
    }

    let dir = tempfile::tempdir().unwrap();
    let exe = dir
        .path()
        .join(format!("replay{}", std::env::consts::EXE_SUFFIX));
    let build = run(Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--lib",
            "--message-format=json-render-diagnostics",
        ])
        // Keep the CLI's features unified so Cargo can reuse the libraries
        // it built for this test. Only library targets are requested.
        .args([
            "-p",
            "feruscad-cli",
            "-p",
            "feruscad-project",
            "-p",
            "feruscad-lang",
            "-p",
            "feruscad-models",
        ]));

    let mut rustc = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    rustc
        .args(["--edition=2024", "tests/ir_integrated_unit.rs", "-o"])
        .env("FERUSCAD_ROOT", env!("FERUSCAD_ROOT"))
        .arg(&exe);
    for line in String::from_utf8(build).unwrap().lines() {
        let msg: serde_json::Value = serde_json::from_str(line).unwrap();
        let Some(name) = msg["target"]["name"].as_str() else {
            continue;
        };
        if msg["reason"] != "compiler-artifact" {
            continue;
        }
        let path = std::path::Path::new(msg["filenames"][0].as_str().unwrap());
        // Cargo can put each transitive library in a separate directory.
        rustc.arg("-L").arg(path.parent().unwrap());
        if name.starts_with("feruscad") && path.extension().is_some_and(|ext| ext == "rlib") {
            rustc
                .arg("--extern")
                .arg(format!("{name}={}", path.display()));
        }
    }
    run(&mut rustc);
    run(Command::new(exe).current_dir(dir.path()));
}

#[cfg(not(test))]
fn main() {
    check_recovery();
    sdk_patterns();
    sdk_profiles();
    sdk_shapes();
    sdk_mechanical();
    wave_2c_corpus();
    wave_2c_fcad_features();
    partial_corpus();
    complete_fcad_corpus();
    range_check_is_invalidated();
    snap_cover_is_complete_with_live_clearance();
    explicit_omission_survives_edits_and_reopen();
    starter_box_and_lid();
    mated_plates();
    moved_and_printed_part();
}

#[cfg(not(test))]
fn reopen(model: &ParametricModel, source: &Source) -> feruscad_project::Project {
    use feruscad_project::{FileName, Project, ProjectParts, Sources, open_project, save_project};

    let entry: FileName = source.name().parse().unwrap();
    let files = [(entry.clone(), source.text().as_bytes().to_vec())];
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry, files).unwrap(),
        model: model.clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let path = std::path::Path::new("design.fcadproj");
    let digest = save_project(&project, path).unwrap();
    let back = open_project(path).unwrap();
    assert!(back.report.is_clean(), "{:?}", back.report);
    assert_eq!(digest, back.report.archive);
    assert_eq!(project.sources(), back.project.sources());
    assert_eq!(project.model_digest(), back.project.model_digest());
    assert_eq!(model.transfers(), back.project.model().transfers());
    let opened = back.project.model();
    assert_eq!(model.parts().len(), opened.parts().len());
    for (before, after) in model.parts().iter().zip(opened.parts()) {
        assert_eq!(before.name, after.name);
        assert_eq!(before.print_settings, after.print_settings);
    }
    assert_eq!(model.requirements().len(), opened.requirements().len());
    for ((before, _), (after, _)) in model.requirements().zip(opened.requirements()) {
        assert_eq!(before, after);
    }
    back.project
}

fn nominal(model: ParametricModel, source: &Source) -> Rebuilt {
    eprintln!("rebuilding {} ({})", model.name(), source.name());
    #[cfg(not(test))]
    let model = reopen(&model, source).model().clone();
    model.rebuild().unwrap()
}

fn key(name: &str) -> Key {
    part_key(name).unwrap()
}

type Edits<'a> = &'a [(&'a str, f64)];

// Values are in the declared unit, including degrees for SDK turns.
fn edited(before: &ParametricModel, edits: Edits<'_>) -> ParametricModel {
    let mut model = before.clone();
    for &(name, value) in edits {
        let input = key(name);
        let mut amount = model.parameters().value(&input).unwrap();
        amount.value = value;
        model = model
            .with_parameter(&input, Formula::fixed(amount))
            .unwrap();
        assert_eq!(model.parameters().value(&input).unwrap(), amount);
    }
    for (req, old) in before.requirements() {
        let now = model.status(&req.name).unwrap();
        match old {
            Status::Measured => assert!(
                matches!(
                    now,
                    Status::Invalidated {
                        held_before: true,
                        ..
                    }
                ),
                "{req:?}: {now:?}"
            ),
            Status::Unchecked => assert_eq!(*now, Status::Unchecked),
            other => panic!("unexpected nominal status: {other:?}"),
        }
    }
    model
}

fn assert_part_geometry(built: &Rebuilt, expected: &Part) {
    let name = key(expected.name().as_str());
    let part = built.part(&name).unwrap();
    let actual = &part.single_body().unwrap().solid;
    let bodies = expected.bodies();
    assert_eq!(bodies.len(), 1);
    let wanted = bodies[0].solid().kernel();
    let (a, b) = (actual.bounds(), wanted.bounds());
    assert!(
        (actual.volume() - wanted.volume()).abs() < 1e-5,
        "{name}: volume {} vs {}",
        actual.volume(),
        wanted.volume()
    );
    for (label, p, q) in [
        ("low", a.low, b.low),
        ("high", a.high, b.high),
        ("centroid", actual.centroid(), wanted.centroid()),
    ] {
        assert!(p.distance_to(q) < 1e-6, "{name} {label}: {p:?} vs {q:?}");
    }
    // Also catch different cuts with identical volume, bounds and centroid.
    assert!(part.matches_solid(wanted), "{name}: different solids");
}

fn assert_geometry(built: &Rebuilt, fresh: &Design) {
    assert_eq!(built.parts().len(), fresh.parts().len());
    assert_eq!(built.placed().len(), fresh.parts().len());
    for expected in fresh.parts() {
        assert_part_geometry(built, expected);
        let name = key(expected.name().as_str());
        let part = built.part(&name).unwrap();
        let actual = &part.single_body().unwrap().solid;
        // Compare both frames even for symmetric parts. The SDK also drops the
        // turned solid onto the bed, whereas the IR stores the authored turn.
        let occurrence = built.placed().iter().find(|p| p.name == name).unwrap();
        assert_eq!(built.parts()[occurrence.part].name, name);
        let place = occurrence.place;
        let print = part.print.unwrap_or(Placement::STILL);
        let bed = expected.to_bed_frame().unwrap();
        let lift = -actual.moved(print.map()).unwrap().bounds().low.z;
        for point in [
            v3(0., 0., 0.),
            v3(1., 0., 0.),
            v3(0., 1., 0.),
            v3(0., 0., 1.),
        ] {
            let p = PointIn::new(Point3::from(point));
            let target = expected.to_assembly_frame().apply_point(p).point();
            assert!(
                place.point(point).distance_to(target.into()) < 1e-6,
                "{name} mate"
            );
            let target = V3::from(bed.apply_point(p).point());
            let on_bed = print.point(point) + v3(0., 0., lift);
            assert!(on_bed.distance_to(target) < 1e-6, "{name} print");
        }
    }
}

fn evaluate(source: &Source, model: &ParametricModel, edits: Edits<'_>) -> feruscad_lang::Outcome {
    let sizes = edits
        .iter()
        .map(|&(name, value)| {
            let mut amount = model.parameters().value(&key(name)).unwrap();
            amount.value = value;
            (name.to_owned(), amount.to_string())
        })
        .collect::<Vec<_>>();
    capture::run(&Job {
        source,
        sizes: &sizes,
        printer: Printer::unmeasured(),
        limits: Default::default(),
        read: &|_| unreachable!(),
    })
    .unwrap()
}

fn assert_fcad_integrated_roundtrip(
    source: &Source,
    edits: &[Edits<'_>],
    invalid_edits: &[(Edits<'_>, &str)],
) {
    let model = lower(source, key("design"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(model.transfers().is_empty());
    let initial = nominal(model, source);
    for changes in std::iter::once(&[][..]).chain(edits.iter().copied()) {
        eprintln!("{} {changes:?}", source.name());
        let mut outcome = evaluate(source, initial.model(), changes);
        let fresh = match outcome.take_result() {
            BuildOutcome::Design(design) => design,
            other => panic!("{other:?}"),
        };
        let changed;
        let built = if changes.is_empty() {
            &initial
        } else {
            changed = edited(initial.model(), changes).rebuild().unwrap();
            &changed
        };
        assert_geometry(built, &fresh);
        // These complete examples declare only input bounds. A successful
        // fresh evaluation has checked both endpoints of every input.
        let mut checks = built.model().requirements();
        assert_eq!(checks.len(), 2 * outcome.checked.inputs.len());
        for input in &outcome.checked.inputs {
            let (low, high) = input.range.as_ref().unwrap();
            for (op, limit) in [(">=", low), ("<=", high)] {
                let (req, status) = checks.next().unwrap();
                assert_eq!(req.reason, format!("{} {op} {limit}", input.name));
                assert!(matches!(req.check, Check::Formula { .. }));
                assert_eq!(*status, Status::Measured, "{}", req.reason);
            }
        }
    }
    for &(changes, reason) in invalid_edits {
        assert!(!matches!(
            evaluate(source, initial.model(), changes).result(),
            BuildOutcome::Design(_)
        ));
        let (req, _) = initial
            .model()
            .requirements()
            .find(|(r, _)| r.reason == reason)
            .unwrap();
        if let Ok(after) = edited(initial.model(), changes).rebuild() {
            assert!(
                matches!(
                    after.model().status(&req.name).unwrap(),
                    Status::Failed { .. }
                ),
                "{changes:?}: {reason}"
            );
            assert_eq!(after.model().open_requirements().count(), 1);
        }
    }
}

#[cfg_attr(test, test)]
fn complete_fcad_corpus() {
    // Path, valid overrides, rejected overrides and the exact check they violate.
    type Case<'a> = (&'a str, &'a [Edits<'a>], &'a [(Edits<'a>, &'a str)]);
    let cases: &[Case<'_>] = &[
        (
            "examples/plate.fcad",
            &[&[("width", 90.)], &[("thick", 7.), ("corner", 2.)]],
            &[(&[("thick", 0.)], "thick >= 6mm")],
        ),
        (
            "models/ladder/electronics-box.fcad",
            &[&[("length", 105.)]],
            &[(&[("length", 59.)], "length >= 60mm")],
        ),
        (
            "models/ladder/ribbed-cover.fcad",
            &[&[("wall", 2.5)]],
            &[(&[("wall", 3.5)], "wall <= 3mm")],
        ),
        (
            "models/ladder/shelf-bracket.fcad",
            &[&[("height", 95.)]],
            &[(&[("height", 151.)], "height <= 150mm")],
        ),
        (
            "models/ladder/vent-grille.fcad",
            &[&[("thick", 5.)]],
            &[(&[("thick", 7.)], "thick <= 6mm")],
        ),
    ];
    for &(path, edits, invalid) in cases {
        let file = std::path::Path::new(env!("FERUSCAD_ROOT")).join(path);
        let source = Source::new(path, std::fs::read_to_string(file).unwrap());
        assert_fcad_integrated_roundtrip(&source, edits, invalid);
    }
}

#[cfg_attr(test, test)]
fn range_check_is_invalidated() {
    let source = Source::new("plate.fcad", include_str!("../../../examples/plate.fcad"));
    let model = lower(&source, key("plate"))
        .unwrap()
        .into_complete()
        .unwrap();
    let initial = model.rebuild().unwrap();
    #[cfg(not(test))]
    let project = reopen(initial.model(), &source);
    #[cfg(not(test))]
    let initial = project.model().rebuild().unwrap();
    let (req, status) = initial
        .model()
        .requirements()
        .find(|(r, _)| r.reason == "width <= 90mm")
        .unwrap();
    assert_eq!(*status, Status::Measured);
    let changed = edited(initial.model(), &[("width", 91.)]);
    #[cfg(not(test))]
    {
        let updated = project
            .with_model(changed.clone(), Default::default())
            .unwrap();
        assert_eq!(
            updated.verifications().len(),
            initial.model().requirements().len()
        );
        assert!(updated.verifications().all(|(_, s)| !s.is_current()));
        let rechecked = updated.rechecked().unwrap();
        assert!(rechecked.verifications().all(|(_, s)| s.is_current()));
        assert!(matches!(
            rechecked.model().status(&req.name).unwrap(),
            Status::Failed { .. }
        ));
    }
    let after = changed.rebuild().unwrap();
    assert!(matches!(
        after.model().status(&req.name).unwrap(),
        Status::Failed { .. }
    ));
    assert_eq!(after.model().open_requirements().count(), 1);
}

#[cfg_attr(test, test)]
fn snap_cover_is_complete_with_live_clearance() {
    let source = Source::new(
        "snap-cover.fcad",
        include_str!("../../../models/ladder/snap-cover.fcad"),
    );
    let model = lower(&source, key("snap_cover"))
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(model.transfers().is_empty());
    let initial = nominal(model, &source);
    let after = edited(initial.model(), &[("high", 12.)]).rebuild().unwrap();
    for built in [&initial, &after] {
        assert!(built.model().transfers().is_empty());
        assert_eq!(built.model().open_requirements().count(), 0);
        let (req, status) = built
            .model()
            .requirements()
            .find(|(r, _)| matches!(r.check, Check::Clearance { .. }))
            .unwrap();
        assert_eq!(req.reason, "clearance(frame, cover, gap: 0.2mm)");
        assert_eq!(*status, Status::Measured);
    }
}

#[cfg_attr(test, test)]
fn explicit_omission_survives_edits_and_reopen() {
    let source = Source::new(
        "omission.fcad",
        r#"//! Explicit omission fixture
/// Block height
input high: Length = 8mm in 6mm..=20mm
fn build() -> Result<Design> {
    let base = rectangle(width: 20mm, height: 20mm)?.extrude(high)?
    let cap = box(width: 20mm, depth: 20mm, height: 4mm, center: (0mm, 0mm, high + 2.2mm))?
    let a = part("base", base)?
    let b = part("cap", cap)?
    design(parts: [a, b], fits: [press(a, b)?])
}"#,
    );
    let partial = lower(&source, key("omission"))
        .unwrap()
        .into_complete()
        .unwrap_err();
    let notes = partial.omissions().to_vec();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].what, IntentKind::Requirements);
    assert_eq!(notes[0].outcome, Outcome::Unsupported);
    assert!(notes[0].why.contains("press("));
    let initial = nominal(partial.into_partial_model(), &source);
    let after = edited(initial.model(), &[("high", 12.)]).rebuild().unwrap();
    for built in [&initial, &after] {
        assert_eq!(built.model().transfers(), notes);
        let mut open = built.model().open_requirements();
        let (req, status) = open.next().unwrap();
        assert!(matches!(req.check, Check::Outside));
        assert_eq!(*status, Status::Unchecked);
        assert!(open.next().is_none());
    }
}

fn assert_sdk_integrated_roundtrip<const N: usize>(
    design: Design,
    names: [&str; N],
    cases: &[[f64; N]],
    fresh: impl Fn([f64; N]) -> Design,
) {
    let model = match design.to_parametric().unwrap() {
        ParametricCapture::Complete(model) => {
            assert!(model.transfers().is_empty());
            model
        }
        ParametricCapture::Partial(partial) => {
            let notes = partial.omissions();
            assert!(!notes.is_empty());
            partial.into_partial_model()
        }
    };
    let source = Source::new(
        "ir_integrated_unit.rs",
        include_str!("ir_integrated_unit.rs"),
    );
    let initial = nominal(model, &source);
    for (index, &sizes) in cases.iter().enumerate() {
        let edits: Vec<_> = names.into_iter().zip(sizes).collect();
        eprintln!("{edits:?}");
        let changed;
        let built = if index == 0 {
            &initial
        } else {
            changed = edited(initial.model(), &edits).rebuild().unwrap();
            &changed
        };
        let expected = fresh(sizes);
        assert_geometry(built, &expected);
        let model = built.model();
        assert_eq!(
            model.requirements().len(),
            2 * N + expected.requirements().len() + expected.fits().len()
        );
        for (name, value) in edits {
            assert_eq!(model.parameters().value(&key(name)).unwrap().value, value);
            for end in ["min", "max"] {
                let bound = key(&format!("{name}_{end}"));
                assert_eq!(*model.status(&bound).unwrap(), Status::Measured, "{bound}");
            }
        }
        let report = match expected.verify(&Exceptions::none()) {
            Ok(verified) => verified.report().clone(),
            Err(refused) => refused.report,
        };
        for (req, status) in model.requirements() {
            match &req.check {
                Check::Formula { .. } => assert_eq!(*status, Status::Measured),
                Check::Clearance { .. } => {
                    let mut answers = report
                        .answers
                        .iter()
                        .filter(|a| a.subject == Subject::Clearance);
                    let verdict = answers.next().unwrap().verdict;
                    assert!(answers.next().is_none());
                    assert!(
                        matches!(
                            (verdict, status),
                            (Verdict::Holds(_), Status::Measured)
                                | (Verdict::Fails(_), Status::Failed { .. })
                        ),
                        "{verdict:?} vs {status:?}"
                    );
                }
                Check::Outside => {
                    assert_eq!(req.name, key("base_lid_clearance"));
                    assert_eq!(*status, Status::Unchecked);
                    assert!(
                        report
                            .answers
                            .iter()
                            .any(|a| a.subject == Subject::Clearance)
                    );
                }
                Check::Measured { part, .. } => {
                    assert_eq!(req.name, key(&format!("{part}_volume_at_most")));
                    let mut answers = report
                        .answers
                        .iter()
                        .filter(|a| a.subject == Subject::VolumeAtMost);
                    let verdict = answers.next().unwrap().verdict;
                    assert!(answers.next().is_none());
                    assert!(
                        matches!(
                            (verdict, status),
                            (Verdict::Holds(_), Status::Measured)
                                | (Verdict::Fails(_), Status::Failed { .. })
                        ),
                        "{verdict:?} vs {status:?}"
                    );
                }
                check => panic!("no fresh comparison for {check:?}"),
            }
        }
    }
}

#[cfg_attr(test, test)]
fn starter_box_and_lid() {
    let make = |[width, depth, height, wall]: [f64; 4]| Starter {
        width: mm(width),
        depth: mm(depth),
        height: mm(height),
        wall: mm(wall),
        fit: Fit::Sliding,
    };
    let printer = Printer::unmeasured();
    let cases = [
        [60., 40., 25., 2.],
        [78., 40., 25., 2.],
        [64., 52., 30., 3.],
    ];
    assert_sdk_integrated_roundtrip(
        make(cases[0]).parametric(&printer).unwrap(),
        ["width", "depth", "height", "wall"],
        &cases,
        |sizes| make(sizes).build(&printer).unwrap(),
    );
}

#[cfg_attr(test, test)]
fn mated_plates() {
    let make = |[gap]: [f64; 1]| {
        let mut scope = ParamScope::new();
        let gap = scope.declare("gap", mm(gap), mm(0.)..=mm(10.)).unwrap();
        let [base, lid] = ["base", "lid"].map(|name| {
            let block = Solid::block(mm(30.), mm(20.), mm(4.), Point3::ORIGIN).unwrap();
            Part::new(name, &block.named(name).unwrap()).unwrap()
        });
        let top = Seat::named_face(&base, &FaceName::feature("base").end()).unwrap();
        let bottom = Seat::named_face(&lid, &FaceName::feature("lid").start()).unwrap();
        let mate = Mate::distance_dim(&top, &bottom, &gap).unwrap();
        let pair = Assembly::group("pair")
            .unwrap()
            .with(Assembly::of(&base).unwrap())
            .unwrap()
            .with(Assembly::of(&lid).unwrap())
            .unwrap()
            .mated(&["base"], &[mate])
            .unwrap();
        let parts = pair.assembly().parts().unwrap();
        Design::new(&Printer::unmeasured(), parts, vec![], vec![])
            .unwrap()
            .with_assembly(&pair)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let cases = [[1.], [6.], [0.5]];
    assert_sdk_integrated_roundtrip(make(cases[0]), ["gap"], &cases, make);
}

#[cfg_attr(test, test)]
fn moved_and_printed_part() {
    let make = |[width, turn, lift]: [f64; 3]| {
        let mut scope = ParamScope::new();
        let width = scope
            .declare("width", mm(width), mm(20.)..=mm(50.))
            .unwrap();
        let turn = scope
            .declare("turn", degrees(turn), degrees(-90.)..=degrees(90.))
            .unwrap();
        let lift = scope.declare("lift", mm(lift), mm(-10.)..=mm(10.)).unwrap();
        let solid = Solid::block_dim(&width, mm(20.), mm(6.), Point3::ORIGIN)
            .unwrap()
            .turned_dim(&turn, Direction::Z)
            .unwrap()
            .moved_dim((mm(0.), mm(0.), &lift))
            .unwrap();
        let part = Part::new("sample", &solid)
            .unwrap()
            .with_print(Move::turn(degrees(90.), Direction::X))
            .unwrap();
        let limit = Requirement::volume_at_most(&part, Volume::mm3(4000.)).unwrap();
        Design::new(&Printer::unmeasured(), vec![part], vec![], vec![limit])
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let cases = [[30., 0., 2.], [30., 45., -5.], [40., 90., 6.]];
    assert_sdk_integrated_roundtrip(make(cases[0]), ["width", "turn", "lift"], &cases, make);
}

fn replay_fcad(path: &str, changes: Edits<'_>, retained: &[&str]) {
    let file = std::path::Path::new(env!("FERUSCAD_ROOT")).join(path);
    let source = Source::new(path, std::fs::read_to_string(file).unwrap());
    let capture = lower(&source, key("design")).unwrap().into_complete();
    let model = if retained.is_empty() {
        capture.unwrap()
    } else {
        let partial = capture.unwrap_err();
        assert!(
            partial
                .omissions()
                .iter()
                .any(|note| note.what == IntentKind::Requirements
                    && note.outcome == Outcome::Unsupported)
        );
        let notes = partial.omissions().to_vec();
        let model = partial.into_partial_model();
        assert_eq!(model.transfers(), notes);
        model
    };
    let notes = model.transfers().to_vec();
    assert_eq!(notes.is_empty(), retained.is_empty());
    let initial = nominal(model, &source);
    let after = edited(initial.model(), changes).rebuild().unwrap();
    for (built, edits) in [(&initial, &[][..]), (&after, changes)] {
        eprintln!("{path} {edits:?}");
        assert_eq!(built.model().transfers(), notes);
        let fresh = match evaluate(&source, initial.model(), edits).take_result() {
            BuildOutcome::Design(design) => design,
            other => panic!("{path} {edits:?}: {other:?}"),
        };
        if retained.is_empty() {
            assert_geometry(built, &fresh);
        } else {
            // The phone stand explicitly omits the arm placement.
            assert_eq!(built.parts().len(), retained.len());
            for &name in retained {
                let part = fresh
                    .parts()
                    .iter()
                    .find(|p| p.name().as_str() == name)
                    .unwrap();
                assert_part_geometry(built, part);
            }
        }
        if path.ends_with("/mechanical.fcad") {
            let thick = built
                .model()
                .parameters()
                .value(&key("thick"))
                .unwrap()
                .value;
            assert_print(built, "nut", thick);
        }
    }
}

fn assert_print(built: &Rebuilt, name: &str, width: f64) {
    use feruscad_files::parametric::PlannedSupports;
    let model = built.model();
    let part = model.parts().iter().find(|p| p.name == key(name)).unwrap();
    let settings = part.print_settings.as_ref().unwrap();
    assert_eq!(settings.supports, Some(PlannedSupports::FromBed));
    for (formula, expected) in [
        (&settings.pieces, 2.),
        (&settings.brim, width),
        (&settings.first_layer_relief, width / 50.),
    ] {
        let value = model
            .parameters()
            .value_of(formula.as_ref().unwrap())
            .unwrap()
            .value;
        assert!((value - expected).abs() < 1e-9);
    }
}

#[cfg_attr(test, test)]
fn wave_2c_fcad_features() {
    let cases: &[(&str, Edits<'_>)] = &[
        ("patterns", &[("count", 6.), ("pitch", 5.5)]),
        ("profiles2d", &[("size", 3.5)]),
        ("shapes", &[("r", 2.5)]),
        ("mechanical", &[("thick", 6.)]),
    ];
    for (fixture, edits) in cases {
        replay_fcad(
            &format!("crates/lang/tests/ir_completeness/{fixture}.fcad"),
            edits,
            &[],
        );
    }
}

#[cfg_attr(test, test)]
fn wave_2c_corpus() {
    // ribbed-cover is exercised by complete_fcad_corpus, including a rejected edit.
    for (path, input, value) in [
        ("examples/funnel.fcad", "width", 90.),
        ("examples/screw.fcad", "diameter", 10.),
        ("models/ladder/crank-slider.fcad", "throw", 12.),
        ("models/ladder/flanged-hub.fcad", "screws", 4.),
        ("models/ladder/lidded-box.fcad", "height", 50.),
        ("models/ladder/parts-tray.fcad", "columns", 4.),
        ("models/ladder/pipe-saddle.fcad", "pipe", 30.),
        ("models/ladder/scalloped-knob.fcad", "grooves", 6.),
        ("models/ladder/wall-plate.fcad", "apart", 80.),
        ("site/demos/drawer-organizer/model.fcad", "cols", 4.),
    ] {
        replay_fcad(path, &[(input, value)], &[]);
    }
}

#[cfg_attr(test, test)]
fn partial_corpus() {
    replay_fcad("examples/starter.fcad", &[("width", 72.)], &["base"]);
    replay_fcad(
        "site/demos/phone-stand/model.fcad",
        &[("width", 84.)],
        &["base", "arm"],
    );
}

fn sdk_design(parts: Vec<Part>) -> Design {
    Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap()
}

fn sdk_initial(design: Design) -> Rebuilt {
    let model = design.to_parametric().unwrap().into_complete().unwrap();
    assert!(model.transfers().is_empty());
    nominal(
        model,
        &Source::new(
            "ir_integrated_unit.rs",
            include_str!("ir_integrated_unit.rs"),
        ),
    )
}

fn sdk_features<const N: usize>(
    names: [&str; N],
    defaults: [f64; N],
    changes: [f64; N],
    make: impl Fn([f64; N]) -> feruscad::Result<Design>,
) {
    let initial = sdk_initial(make(defaults).unwrap());
    assert_geometry(&initial, &make(defaults).unwrap());
    let edits: Vec<_> = names.into_iter().zip(changes).collect();
    let after = edited(initial.model(), &edits).rebuild().unwrap();
    assert_eq!(after.model().open_requirements().count(), 0);
    assert_geometry(&after, &make(changes).unwrap());
}

#[cfg_attr(test, test)]
fn sdk_patterns() {
    use feruscad::{Axis, DimRow};
    sdk_features(["copies", "pitch"], [3., 6.], [5., 8.], |[n, pitch]| {
        let mut scope = ParamScope::new();
        let count = scope.declare_count("copies", n as i32, 2..=8)?;
        let pitch = scope.declare("pitch", mm(pitch), mm(4.)..=mm(10.))?;
        let seed = Solid::cylinder_dim(mm(1.), mm(5.), (&pitch, mm(0.), mm(0.)))?;
        let row = |along| DimRow {
            along,
            count: count.dim(),
            spacing: pitch.dim(),
        };
        let axis = Axis {
            through: Point3::ORIGIN,
            direction: Direction::Z,
        };
        sdk_design(vec![
            Part::new("row", &seed.in_row_dim(row(Direction::X))?)?,
            Part::new(
                "grid",
                &seed.in_grid_dim(row(Direction::X), row(Direction::Y))?,
            )?,
            Part::new("circle", &seed.in_circle_dim(axis, &count)?)?,
        ])
        .with_parameters(&scope)
    });
}

#[cfg_attr(test, test)]
fn sdk_profiles() {
    use feruscad::{CornerJoin, Loop, Path, Point2};
    sdk_features(["width"], [5.], [7.], |[size]| {
        let mut scope = ParamScope::new();
        let w = scope.declare("width", mm(size), mm(4.)..=mm(8.))?;
        let outline = Path::start(Point2::ORIGIN)?
            .line_dim((&w, mm(0.)))?
            .arc_dim((&w + mm(2.), mm(2.)), (&w, mm(4.)))?
            .line((mm(0.), mm(4.)))?
            .close()?
            .drawing();
        let slot = Loop::slot_dim((mm(-3.), mm(1.)), (mm(5.), mm(3.)), &w)?.drawing();
        let polygon = Loop::regular_dim(6., &w)?.drawing();
        let a = Loop::rectangle_dim(&w, mm(8.))?.drawing();
        let b = Loop::circle(mm(3.))?.drawing().moved((mm(3.), mm(0.5)))?;
        let mut parts = Vec::new();
        for (name, drawing) in [
            ("path", outline),
            ("slot", slot),
            ("polygon", polygon),
            ("union", a.join(&b)?),
            ("cut", a.cut(&b)?),
            ("common", a.common(&b)?),
            ("round", a.offset_dim(&w / 5., CornerJoin::Round)?),
            ("miter", a.offset_dim(&w / 5., CornerJoin::Miter)?),
            ("bevel", a.offset_dim(&w / 5., CornerJoin::Bevel)?),
        ] {
            parts.push(Part::new(name, &drawing.extrude(mm(2.))?)?);
        }
        sdk_design(parts).with_parameters(&scope)
    });
}

#[cfg_attr(test, test)]
fn sdk_shapes() {
    use feruscad::{Axis, LoftOptions, Loop, Plane, Resize, Wire};
    sdk_features(["radius"], [1.5], [2.], |[radius]| {
        let mut scope = ParamScope::new();
        let r = scope.declare("radius", mm(radius), mm(1.)..=mm(3.))?;
        let origin = Point3::ORIGIN;
        let end = Point3::new(mm(0.), mm(0.), mm(8.));
        let cone = Solid::cone_dim(mm(4.), &r, mm(9.), origin)?;
        let ball = Solid::sphere_dim(&r, end)?;
        let disk = Loop::circle_dim(&r)?.drawing();
        let plane = Plane::level(mm(0.))?;
        let axis = Axis {
            through: origin,
            direction: Direction::Y,
        };
        let turned = disk
            .moved((mm(6.), mm(0.)))?
            .revolve_on(plane, axis, degrees(145.))?;
        let sections = [
            (disk, plane),
            (Loop::circle(mm(4.))?.drawing(), Plane::level(mm(8.))?),
        ];
        let wire = Wire::lines(&[origin, end])?;
        let block = Solid::block(mm(20.), mm(16.), mm(10.), origin)?.named("stock")?;
        let stock = Solid::block_dim(&r, mm(4.), mm(5.), origin)?;
        let top = block.named_faces(&FaceName::feature("stock").end())?;
        sdk_design(vec![
            Part::new("cone", &cone)?,
            Part::new("sphere", &ball)?,
            Part::new("torus", &Solid::torus_dim(mm(6.), &r, origin)?)?,
            Part::new("revolve", &turned)?,
            Part::new("loft", &Solid::loft(&sections, &LoftOptions::default())?)?,
            Part::new("pipe", &Solid::pipe_along_dim(&wire, &r)?)?,
            Part::new("hull", &Solid::hull(&[ball, cone.clone()])?)?,
            Part::new("mirror", &cone.mirrored_dim(Direction::X, &r)?)?,
            Part::new(
                "resize",
                &stock.resized(Resize::x(mm(12.)).in_proportion())?,
            )?,
            Part::new("shell", &block.shell_dim(top, &r)?)?,
            Part::new("hollow", &block.hollow_dim(&r)?)?,
            Part::new("offset", &block.offset_dim(&r)?)?,
        ])
        .with_parameters(&scope)
    });
}

#[cfg_attr(test, test)]
fn sdk_mechanical() {
    use feruscad::{
        Brim, CompressionSpring, Gear, GearOptions, Relief, SpringRise, SpringWire, Supports,
        ThreadSize,
    };
    // Each primitive exposes its own captured dimension under a generated prefix.
    for (name, dimension) in [
        ("rod", "length"),
        ("cutter", "length"),
        ("gear", "thickness"),
        ("spring", "pitch"),
    ] {
        let make = |width: f64| -> feruscad::Result<Design> {
            let thread = ThreadSize {
                diameter: mm(8.),
                pitch: mm(1.25),
                length: mm(width),
                clearance: mm(0.2),
            };
            let solid = match name {
                "rod" => Solid::threaded_rod(thread, &Default::default())?,
                "cutter" => Solid::thread_cutter(thread, &Default::default())?,
                "gear" => Gear::external(&GearOptions::new(24, mm(1.), mm(0.)), mm(width), None)?
                    .solid()
                    .clone(),
                "spring" => CompressionSpring::new(
                    SpringWire::Round(mm(1.)),
                    mm(10.),
                    3.,
                    SpringRise::Pitch(mm(width)),
                )
                .wind()?
                .solid()?,
                _ => unreachable!(),
            };
            let part = Part::new(name, &solid)?
                .with_supports(Supports::FromBed)?
                .with_pieces(2)?
                .with_brim(Brim::Width(mm(width)))?
                .with_relief(Relief::By(mm(width / 50.)))?;
            Ok(sdk_design(vec![part]))
        };
        let initial = sdk_initial(make(5.).unwrap());
        let mut model = initial.model().clone();
        for (label, value) in [(dimension, 6.), ("brim", 6.), ("first_layer_relief", 0.12)] {
            let mut keys = model.parameters().formulas().iter().filter(|(k, _)| {
                k.as_str()
                    .split_once('_')
                    .is_some_and(|(_, suffix)| suffix == label)
            });
            let input = &keys.next().unwrap().0;
            assert!(keys.next().is_none());
            model = model.with_parameter(input, Formula::mm(value)).unwrap();
        }
        let after = model.rebuild().unwrap();
        for (built, width) in [(&initial, 5.), (&after, 6.)] {
            assert_geometry(built, &make(width).unwrap());
            assert_print(built, name, width);
        }
    }
}

#[cfg_attr(test, test)]
fn check_recovery() {
    use feruscad::{AssemblyOrder, InsertStep, PartFit};
    let mut scope = ParamScope::new();
    let gap = scope.declare("gap", mm(0.3), mm(0.1)..=mm(1.)).unwrap();
    let travel = scope.declare("travel", mm(0.4), mm(0.)..=mm(1.)).unwrap();
    let offset = scope.declare("offset", mm(12.), mm(0.)..=mm(30.)).unwrap();
    let width = scope.declare("width", mm(10.), mm(5.)..=mm(20.)).unwrap();
    let z = mm(0.);
    let block = Solid::block(mm(10.), mm(10.), mm(4.), Point3::ORIGIN).unwrap();
    let base = Part::new("base", &block).unwrap();
    let cap = Part::new("cap", &block)
        .unwrap()
        .with_place((z, z, mm(4.3)))
        .unwrap();
    let bar = Solid::block_dim(&width, mm(10.), mm(4.), (&offset, z, mm(8.))).unwrap();
    let bar = Part::new("bar", &bar).unwrap();
    let fits = vec![
        PartFit::clearance_dim(&base, &cap, &gap).unwrap(),
        PartFit::rests_on_dim(&cap, &base, -Direction::Z, &travel).unwrap(),
    ];
    // The bar finishes above the base, but can collide on its way up.
    let step = InsertStep::new(&bar, Direction::Z, mm(16.)).unwrap();
    let order = AssemblyOrder::new(&[&base], vec![step]).unwrap();
    let limit = Requirement::volume_at_most(&bar, Volume::mm3(450.)).unwrap();
    let design = Design::new(
        &Printer::unmeasured(),
        vec![base, cap, bar],
        fits,
        vec![order.into(), limit],
    )
    .unwrap()
    .with_parameters(&scope)
    .unwrap();
    let initial = sdk_initial(design);
    let model = initial.model();
    assert_eq!(model.open_requirements().count(), 0);
    let mut exercised = 0;
    for (req, status) in model.requirements() {
        let (input, bad) = match req.check {
            Check::Clearance { .. } => ("gap", 0.6),
            Check::RestsOn { .. } => ("travel", 0.1),
            Check::AssemblyOrder { .. } => ("offset", 0.),
            Check::Measured { .. } => ("width", 12.),
            Check::Formula { .. } if req.name == key("offset_max") => ("offset", 31.),
            _ => continue,
        };
        assert_eq!(*status, Status::Measured);
        let failed = edited(model, &[(input, bad)]).rebuild().unwrap();
        assert!(
            matches!(
                failed.model().status(&req.name).unwrap(),
                Status::Failed { .. }
            ),
            "{req:?}"
        );
        assert_eq!(failed.model().open_requirements().count(), 1);
        let input = key(input);
        let original = model.parameters().value(&input).unwrap();
        let restored = failed
            .model()
            .with_parameter(&input, Formula::fixed(original))
            .unwrap();
        assert!(matches!(
            restored.status(&req.name).unwrap(),
            Status::Invalidated {
                held_before: false,
                ..
            }
        ));
        let rebuilt = restored.rebuild().unwrap();
        assert_eq!(
            *rebuilt.model().status(&req.name).unwrap(),
            Status::Measured
        );
        assert_eq!(rebuilt.model().open_requirements().count(), 0);
        exercised += 1;
    }
    assert_eq!(exercised, 5);
}
