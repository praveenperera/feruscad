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
        .args([
            "--edition=2024",
            "-C",
            "strip=debuginfo",
            "tests/ir_integrated_unit.rs",
            "-o",
        ])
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
    run(Command::new(exe)
        .env("RAYON_NUM_THREADS", "1")
        .current_dir(dir.path()));
}

#[cfg(not(test))]
fn main() {
    std::thread::scope(|scope| {
        scope.spawn(wave_2c_corpus);
        scope.spawn(wave_2c_fcad_features);
        scope.spawn(complete_fcad_corpus);
        scope.spawn(sdk_mechanical);
        scope.spawn(wave_2f_and_2h_fcad_corpus);
        sdk_wave2e_2f_2h_roundtrip();
        incremental_rebuild_and_selective_checks_on_disk();
        choice_and_printer_calibration_survive_project_io();
        check_recovery();
        sdk_patterns();
        sdk_profiles();
        sdk_shapes();
        partial_corpus();
        range_check_is_invalidated();
        snap_cover_is_complete_with_live_clearance();
        explicit_omission_survives_edits_and_reopen();
        starter_box_and_lid();
        mated_plates();
        moved_and_printed_part();
    });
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
    let archive = format!("design-{:?}.fcadproj", std::thread::current().id());
    let path = std::path::Path::new(&archive);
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
        assert_eq!(before.manufacturing, after.manufacturing);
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
        let lift = if print == Placement::STILL {
            -actual.bounds().low.z
        } else {
            -actual.moved(print.map()).unwrap().bounds().low.z
        };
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
    evaluate_with_printer(source, &sizes, Printer::unmeasured())
}

fn evaluate_with_printer(
    source: &Source,
    sizes: &[(String, String)],
    printer: Printer,
) -> feruscad_lang::Outcome {
    capture::run(&Job {
        source,
        sizes,
        printer,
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
    replay_fcad(
        "site/demos/phone-stand/model.fcad",
        &[("width", 84.)],
        &["base", "arm"],
    );
}

fn sdk_design(parts: Vec<Part>) -> Design {
    Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap()
}

fn sdk_initial(design: &Design) -> Rebuilt {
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
    let fresh = make(defaults).unwrap();
    let initial = sdk_initial(&fresh);
    assert_geometry(&initial, &fresh);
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
        let fresh = make(5.).unwrap();
        let initial = sdk_initial(&fresh);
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
        assert_geometry(&initial, &fresh);
        assert_print(&initial, name, 5.);
        assert_geometry(&after, &make(6.).unwrap());
        assert_print(&after, name, 6.);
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
    let initial = sdk_initial(&design);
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

#[cfg_attr(test, test)]
fn wave_2f_and_2h_fcad_corpus() {
    std::thread::scope(|scope| {
        for (path, input, value) in [
            ("crates/lang/tests/ir_completeness/wave2e.fcad", "h", 9.),
            (
                "crates/lang/tests/ir_completeness/wave2f.fcad",
                "extra",
                0.1,
            ),
            ("examples/starter.fcad", "width", 72.),
            ("models/ladder/vented-shell.fcad", "length", 110.),
            ("models/ladder/step-drive.fcad", "thick", 4.),
            ("models/ladder/lock-clamp.fcad", "handle", 65.),
            ("models/ladder/ball-mount.fcad", "stem", 36.),
        ] {
            scope.spawn(move || replay_fcad(path, &[(input, value)], &[]));
        }
        let panel = include_str!("../../../models/ladder/lattice-panel.fcad")
            .replace("cells: Int = 4 in 2..=6", "cells: Int = 2 in 2..=3");
        let source = Source::new("lattice-panel.fcad", panel);
        assert_fcad_integrated_roundtrip(&source, &[&[("cells", 3.)]], &[]);
    });
}

#[cfg_attr(test, test)]
fn choice_and_printer_calibration_survive_project_io() {
    use feruscad_lang::parametric::lower_with_context;

    let source = Source::new(
        "fit.fcad",
        r#"//! Calibrated block pair
/// Hole diameter
input diameter: Length = 6mm in 4mm..=10mm
/// Running fit
input fit: Fit = .Sliding
fn build() -> Result<Design> {
    let height = printer.hole(diameter)
    let depth = 8mm + printer.gap(fit)
    let left = part("left", box(width: 10mm, depth, height, center: (0mm,0mm,0mm))?,
        brim: .Auto, plate: 1, spot: (diameter, -diameter), supports: .FromBed, most_reach: diameter)?
    let right = part("right", box(width: 10mm, depth, height, center: (10.27mm,0mm,0mm))?)?
    design(parts: [left, right], fits: [fit_of(left, right, fit, pulled: Z * 1mm)?])
}"#,
    );
    let printer = Printer::unmeasured()
        .with_gap(Fit::Sliding, mm(0.27))
        .unwrap()
        .with_gap(Fit::Loose, mm(0.55))
        .unwrap()
        .with_hole_allowance(mm(0.4))
        .unwrap();
    let model = lower_with_context(&source, key("pair"), &printer, &|_| unreachable!())
        .unwrap()
        .into_complete()
        .unwrap();
    let initial = nominal(model, &source);
    let profile = initial.model().printer().unwrap();
    assert_eq!(
        (profile.sliding, profile.loose, profile.hole_compensation),
        (0.27, 0.55, 0.4)
    );
    let fit = key("fit");
    let loose = initial
        .model()
        .with_choice(&fit, "Loose")
        .unwrap()
        .rebuild()
        .unwrap();
    let larger = loose
        .model()
        .with_parameter(&key("diameter"), Formula::mm(8.))
        .unwrap()
        .rebuild()
        .unwrap();
    for (built, selected, diameter, passes) in [
        (&initial, "Sliding", 6., true),
        (&loose, "Loose", 6., false),
        (&larger, "Loose", 8., false),
    ] {
        let model = built.model();
        assert_eq!(model.parameters().selected(&fit), Some(selected));
        let part = &model.parts()[0];
        let limits = &part.manufacturing;
        let value = |f: &Formula| model.parameters().value_of(f).unwrap().value;
        assert!(limits.auto_brim);
        assert_eq!(limits.plate, Some(1));
        assert_eq!(
            limits.spot.as_ref().unwrap().each_ref().map(value),
            [diameter, -diameter]
        );
        assert_eq!(value(limits.most_reach.as_ref().unwrap()), diameter);
        assert_eq!(
            part.print_settings.as_ref().unwrap().supports,
            Some(feruscad_files::parametric::PlannedSupports::FromBed)
        );
        let sizes = [
            ("fit".to_owned(), selected.to_owned()),
            ("diameter".to_owned(), format!("{diameter}mm")),
        ];
        let mut outcome = evaluate_with_printer(&source, &sizes, printer.clone());
        let fresh = match outcome.take_result() {
            BuildOutcome::Design(design) => design,
            other => panic!("{other:?}"),
        };
        assert_geometry(built, &fresh);
        let report = match fresh.verify(&Exceptions::none()) {
            Ok(ok) => ok.report().clone(),
            Err(err) => err.report,
        };
        let mut answers = report
            .answers
            .iter()
            .filter(|a| a.subject == Subject::Clearance);
        let verdict = answers.next().unwrap().verdict;
        assert!(answers.next().is_none());
        let (req, status) = model
            .requirements()
            .find(|(r, _)| matches!(r.check, Check::Clearance { .. }))
            .unwrap();
        assert!(model.parameters().is_fit_of(&req.name));
        assert!(
            matches!(
                (passes, verdict, status),
                (true, Verdict::Holds(_), Status::Measured)
                    | (false, Verdict::Fails(_), Status::Failed { .. })
            ),
            "{selected}: {verdict:?} vs {status:?}"
        );
        assert_eq!(model.open_requirements().count(), usize::from(!passes));
    }
}

#[cfg_attr(test, test)]
fn incremental_rebuild_and_selective_checks_on_disk() {
    let make = |width| {
        let mut scope = ParamScope::new();
        let mut parts = Vec::new();
        let mut checks = Vec::new();
        for (driver, name, value) in [("a", "left", width), ("b", "right", 7.)] {
            let w = scope.declare(driver, mm(value), mm(4.)..=mm(16.)).unwrap();
            let solid = Solid::block_dim(&w, mm(5.), mm(4.), Point3::ORIGIN).unwrap();
            let part = Part::new(name, &solid).unwrap();
            checks.push(Requirement::volume_at_most(&part, Volume::mm3(200.)).unwrap());
            parts.push(part);
        }
        Design::new(&Printer::unmeasured(), parts, vec![], checks)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let model = make(8.).to_parametric().unwrap().into_complete().unwrap();
    #[cfg(not(test))]
    let mut project = reopen(
        model.rebuild().unwrap().model(),
        &Source::new(
            "ir_integrated_unit.rs",
            include_str!("ir_integrated_unit.rs"),
        ),
    );
    #[cfg(not(test))]
    let model = project.model();
    let mut previous = model.rebuild().unwrap();
    assert_eq!(previous.model().open_requirements().count(), 0);
    let left = key("left_volume_at_most");
    let right = key("right_volume_at_most");
    for (width, was_valid) in [(12., true), (9., false)] {
        let changed = previous
            .model()
            .with_parameter(&key("a"), Formula::mm(width))
            .unwrap();
        assert!(matches!(
            changed.status(&left),
            Ok(Status::Invalidated {
                held_before,
                ..
            }) if *held_before == was_valid
        ));
        #[cfg(test)]
        let (built, report) = changed.rebuild_from(&previous).unwrap();
        #[cfg(not(test))]
        let (built, report) = {
            let edited = project.with_model(changed, Default::default()).unwrap();
            let full = edited.clone().rechecked().unwrap();
            let (current, built, report) = edited.rechecked_from(&previous).unwrap();
            assert_eq!(current.verifications().len(), 6);
            assert!(current.verifications().all(|(_, s)| s.is_current()));
            assert!(current.verifications().eq(full.verifications()));
            project = current;
            (built, report)
        };
        assert_eq!(report.rebuilt_parts, [key("left")]);
        assert_eq!(report.reused_parts, [key("right")]);
        assert_eq!(
            report.rechecked_requirements,
            [key("a_min"), key("a_max"), left.clone()]
        );
        assert_eq!(
            report.reused_requirements,
            [key("b_min"), key("b_max"), right.clone()]
        );
        for (name, reused) in [("left", false), ("right", true)] {
            let body = |build: &Rebuilt| {
                build
                    .part(&key(name))
                    .unwrap()
                    .single_body()
                    .unwrap()
                    .solid
                    .clone()
            };
            assert_eq!(
                std::sync::Arc::ptr_eq(&body(&previous), &body(&built)),
                reused
            );
        }
        assert_geometry(&built, &make(width));
        assert_eq!(*built.model().status(&right).unwrap(), Status::Measured);
        if width > 10. {
            assert!(matches!(
                built.model().status(&left).unwrap(),
                Status::Failed { .. }
            ));
            assert_eq!(built.model().open_requirements().count(), 1);
        } else {
            assert_eq!(*built.model().status(&left).unwrap(), Status::Measured);
            assert_eq!(built.model().open_requirements().count(), 0);
        }
        previous = built;
    }
}

#[cfg_attr(test, test)]
fn sdk_wave2e_2f_2h_roundtrip() {
    use feruscad::{
        Font, Implicit, LatticeSurface, Loop,
        OperationKind::{
            Bar, BeveledExtrude, Draft, Engraved, FilletEach, Frame, Raised, Roof, Split, Stretch,
            Sweep, Thicken, ThreadRidge,
        },
        Plane, RidgeOptions, Sampling, Wire, edges,
    };

    let origin = Point3::ORIGIN;
    let at = |x, y, z| Point3::new(mm(x), mm(y), mm(z));
    let stock = Solid::block(mm(30.), mm(20.), mm(10.), origin)
        .unwrap()
        .named("plate")
        .unwrap();
    let face = FaceName::feature("plate");
    let font = Font::parse(include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf")).unwrap();
    for kind in [
        Sweep,
        BeveledExtrude,
        ThreadRidge,
        Thicken,
        Draft,
        Stretch,
        Bar,
        Frame,
        Roof,
        Split,
        FilletEach,
        Raised,
        Engraved,
    ] {
        eprintln!("{kind:?}");
        let make = |size| -> feruscad::Result<Design> {
            let r = mm(size);
            let b = at(10., 0., 0.);
            let solid = match kind {
                Sweep => Loop::circle(r)?.drawing().sweep(
                    &Wire::lines(&[at(0., 0., -6.), origin])?,
                    &Default::default(),
                )?,
                BeveledExtrude => Loop::rectangle(mm(12.), mm(8.))?
                    .drawing()
                    .extrude_beveled(Plane::ground(), mm(6.), r)?,
                ThreadRidge => Solid::thread_ridge(
                    mm(4.),
                    r,
                    mm(6.),
                    &RidgeOptions {
                        half_width: Some(mm(0.25)),
                        ..Default::default()
                    },
                )?,
                Thicken => stock.thicken(stock.named_faces(&face.end())?, r)?,
                Draft => stock.draft(
                    stock.named_faces(&face.side(0, 4))?,
                    Plane::level(mm(-5.))?,
                    degrees(size),
                )?,
                Stretch => stock.stretched(Plane::ground(), r)?,
                Bar => feruscad::Bar::new(origin, b, r).solid()?,
                Frame => Solid::frame(
                    &[
                        feruscad::Bar::new(origin, b, r),
                        feruscad::Bar::new(b, at(10., 12., 0.), r),
                    ],
                    &Default::default(),
                )?,
                Roof => Loop::rectangle(mm(12.), mm(10.))?
                    .drawing()
                    .roof(degrees(size))?,
                Split => stock.halved(Plane::level(r)?)?.front.unwrap(),
                FilletEach => stock.fillet_each(&[
                    (stock.find_edges(&edges().at(at(0., -10., 5.)))?, r),
                    (stock.find_edges(&edges().at(at(0., 10., 5.)))?, mm(0.8)),
                ])?,
                Raised | Engraved => {
                    let skin = stock.skin_at(at(-4., -4., 5.), Direction::Y)?;
                    let text = font.draw("H", r)?;
                    if kind == Raised {
                        stock.raised(&text, &skin, mm(1.))?
                    } else {
                        stock.engraved(&text, &skin, mm(1.))?
                    }
                }
                _ => unreachable!(),
            };
            assert_eq!(solid.construction().operation(), Some(kind));
            Ok(sdk_design(vec![Part::new("sample", &solid)?]))
        };
        let size = match kind {
            Roof => 40.,
            Raised | Engraved => 6.,
            _ => 1.25,
        };
        let formula = if matches!(kind, Draft | Roof) {
            Formula::degrees
        } else {
            Formula::mm
        };
        let design = make(size).unwrap();
        let initial = sdk_initial(&design);
        assert_geometry(&initial, &design);
        let mut drivers = initial
            .model()
            .parameters()
            .formulas()
            .iter()
            .filter(|(_, f)| *f == formula(size));
        let driver = &drivers.next().unwrap().0;
        assert!(drivers.next().is_none(), "{kind:?}");
        let next = size * 1.2;
        let edited = initial
            .model()
            .with_parameter(driver, formula(next))
            .unwrap()
            .rebuild()
            .unwrap();
        assert_geometry(&edited, &make(next).unwrap());
        assert_ne!(
            initial.parts()[0].single_body().unwrap().solid.volume(),
            edited.parts()[0].single_body().unwrap().solid.volume(),
            "{kind:?}"
        );
    }

    sdk_features(["width"], [6.], [7.], |[width]| {
        let mut scope = ParamScope::new();
        let w = scope.declare("width", mm(width), mm(5.)..=mm(8.))?;
        let points = [origin, at(6., 0., 0.), at(0., 6., 0.), at(0., 0., 5.)];
        let faces = [vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]];
        let heights = [vec![mm(0.), mm(1.)], vec![mm(0.5), mm(0.)]];
        let section = |solid: Solid| -> feruscad::Result<Solid> {
            Ok(solid
                .halved_dim(Plane::level_dim(&w / 10.)?)?
                .front
                .unwrap())
        };
        let stock = Solid::block_dim(&w, mm(6.), mm(6.), origin)?.named("stock")?;
        let tool = Solid::block_dim(mm(5.), mm(4.), &w / 2., at(2., 0., 0.))?;
        let top = stock.named_faces(&FaceName::feature("stock").end())?;
        let grid = Sampling::across(12)?.padded(3)?;
        let cells = Sampling::cell(mm(0.5))?.padded(2)?;
        let lattice = Implicit::lattice(LatticeSurface::Gyroid, mm(8.), mm(1.2))?;
        sdk_design(vec![
            Part::new("polyhedron", &section(Solid::polyhedron(&points, &faces)?)?)?,
            Part::new("point-hull", &section(Solid::hull_of_points(&points)?)?)?,
            Part::new(
                "relief",
                &section(Solid::relief(&heights, mm(3.), mm(4.), mm(1.))?)?,
            )?,
            Part::new("voxel-join", &stock.voxel_join(&tool, grid)?)?,
            Part::new("voxel-cut", &stock.voxel_cut(&tool, cells)?)?,
            Part::new("lattice", &stock.latticed(&lattice, cells)?)?,
            Part::new("infill", &stock.infilled(&lattice, mm(1.25), cells)?)?,
            Part::new(
                "any-shell",
                &stock.any_shell(top, mm(1.), Some(mm(0.25)))?.solid,
            )?,
            Part::new(
                "any-offset",
                &stock.any_offset(mm(-0.5), Some(mm(0.2)))?.solid,
            )?,
            Part::new("simplify", &stock.simplified()?)?,
        ])
        .with_parameters(&scope)
    });
}
