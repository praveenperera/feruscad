//! Compare incremental project edits with full rechecks across archive round trips.
use feruscad_files::parametric::*;
use feruscad_kernel::v2;
use feruscad_project::{
    FileName, Project, ProjectError, ProjectParts, RebuildReport, Sources, Standing, Verdict,
    VerdictDraft, open_project_bytes, save_project_bytes,
};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn of(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn rectangle(width: Formula) -> PlannedSketch {
    let center = key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height: mm(10.),
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap()
}
fn slab(name: &str, width: Formula, height: Formula, z: Formula) -> PlannedPart {
    PlannedPart::single(
        key(name),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(z),
                sketch: rectangle(width),
                height,
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    )
}
fn needs(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check,
    }
}
fn fits(part: &str) -> PlannedRequirement {
    needs(
        &format!("{part}_fits"),
        Check::Measured {
            part: key(part),
            measurement: Measurement::SizeX,
            limit: Limit::AtMost,
            size: mm(12.),
        },
    )
}

fn sources(text: &str) -> Sources {
    let file: FileName = "box.fcad".parse().unwrap();
    Sources::new(file.clone(), [(file, text.as_bytes().to_vec())]).unwrap()
}

fn project(parts: ModelParts) -> Project {
    Project::new(ProjectParts {
        sources: sources("box"),
        model: ParametricModel::new(key("box"), parts).unwrap(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
    .rechecked()
    .unwrap()
}

fn reopen(project: &Project) -> Project {
    let bytes = save_project_bytes(project).unwrap().bytes;
    let back = open_project_bytes(&bytes).unwrap().project;
    assert_eq!(project.model_digest(), back.model_digest());
    assert!(back.verifications().eq(project.verifications()));
    assert!(save_project_bytes(&back).unwrap().bytes == bytes);
    back
}

fn edit(
    project: Project,
    model: ParametricModel,
    previous: &Rebuilt,
) -> (Project, Rebuilt, RebuildReport) {
    let edited = project.with_model(model, Default::default()).unwrap();
    let full = edited.clone().rechecked().unwrap();
    let (updated, built, report) = edited.rechecked_from(previous).unwrap();
    assert!(updated.verifications().eq(full.verifications()));
    assert!(
        save_project_bytes(&updated).unwrap().bytes == save_project_bytes(&full).unwrap().bytes
    );
    for (req, status) in built.model().requirements() {
        if matches!(req.check, Check::Outside) {
            continue;
        }
        let (verification, standing) = updated
            .verifications()
            .find(|(v, _)| v.by() == &Checker::Rebuild && v.requirements().contains(&req.name))
            .unwrap();
        assert_eq!(standing, Standing::Current);
        assert_eq!(
            matches!(status, Status::Measured),
            verification.verdict() == &Verdict::Holds
        );
    }
    (reopen(&updated), built, report)
}

fn slabs() -> Project {
    project(ModelParts {
        parameters: Parameters::new(vec![(key("width"), mm(10.))]).unwrap(),
        parts: vec![
            slab("base", mm(10.), mm(2.), mm(0.)),
            slab("lid", of("width"), mm(2.), mm(4.)),
        ],
        requirements: vec![fits("base"), fits("lid"), needs("load", Check::Outside)],
        ..Default::default()
    })
}

fn verdict<'a>(project: &'a Project, name: &str) -> &'a Verdict {
    project
        .verifications()
        .find(|(v, _)| v.by() == &Checker::Rebuild && v.requirements().contains(&key(name)))
        .unwrap()
        .0
        .verdict()
}

fn outside(p: &Project) -> Standing {
    p.verifications()
        .find(|(v, _)| v.by() == &Checker::Outside("bench".into()))
        .unwrap()
        .1
}

#[test]
fn undo_recovers_measurement_without_reviving_outside_verdict() {
    let original = reopen(
        &slabs()
            .with_verdict(VerdictDraft {
                requirements: [key("load")].into(),
                by: "bench".into(),
                settings: "50 N".into(),
                artifacts: Default::default(),
                verdict: Verdict::Holds,
            })
            .unwrap(),
    );
    assert_eq!(outside(&original), Standing::Current);
    let digest = original.model_digest();
    let previous = original.model().rebuild().unwrap();
    let wide = original
        .model()
        .with_parameter(&key("width"), mm(14.))
        .unwrap();
    let (failed, built, report) = edit(original, wide, &previous);
    assert_eq!(report.rebuilt_parts, [key("lid")]);
    assert_eq!(report.reused_parts, [key("base")]);
    assert_eq!(report.reused_requirements, [key("base_fits")]);
    assert_eq!(
        report.rechecked_requirements,
        [key("lid_fits"), key("load")]
    );
    assert!(matches!(
        verdict(&failed, "lid_fits"),
        Verdict::Fails { .. }
    ));
    assert!(matches!(outside(&failed), Standing::Invalidated(_)));

    let undo = failed
        .model()
        .with_parameter(&key("width"), mm(10.))
        .unwrap();
    let (restored, _, again) = edit(failed, undo, &built);
    assert_eq!(again, report);
    assert_eq!(restored.model_digest(), digest);
    assert_eq!(verdict(&restored, "lid_fits"), &Verdict::Holds);
    assert!(matches!(outside(&restored), Standing::Invalidated(_)));
}

#[test]
fn refuses_model_behind_source() {
    let p = slabs();
    let previous = p.model().rebuild().unwrap();
    assert!(matches!(
        p.with_sources(sources("edited")).rechecked_from(&previous),
        Err(ProjectError::ModelBehindSource)
    ));
}

#[test]
fn choice_and_calibration_recheck_fit_and_clearance() {
    let mut printer = Parameters::calibration(0.4, 0.2, 0.1, [-0.1, 0.1, 0.25, 0.4]).unwrap();
    let mut parameters = Parameters::for_printer(vec![], printer, vec![])
        .unwrap()
        .with_choice(key("fit"), vec!["Snug".into(), "Sliding".into()], "Snug")
        .unwrap()
        .with_lookup(
            key("width"),
            key("fit"),
            vec![("Snug".into(), mm(10.)), ("Sliding".into(), mm(11.))],
        )
        .unwrap()
        .with_fit_gap(key("gap"), key("fit"))
        .unwrap();
    let pair = [key("base"), key("lid")];
    let fit = parameters
        .fit_of(
            key("joint"),
            pair.clone(),
            key("gap"),
            Some([mm(0.), mm(0.), mm(-1.)]),
        )
        .unwrap();
    let motion = parameters
        .keeps_clear(key("slide"), pair, [mm(0.), mm(0.), mm(3.)], mm(1.2))
        .unwrap();
    let snug = reopen(&project(ModelParts {
        parameters,
        parts: vec![
            slab("base", mm(10.), mm(2.), mm(0.)),
            slab("lid", of("width"), mm(2.), mm(3.) + of("gap")),
        ],
        requirements: vec![fits("base"), fit, motion],
        ..Default::default()
    }));
    let prior = snug.model().rebuild().unwrap();
    let sliding = snug.model().with_choice(&key("fit"), "Sliding").unwrap();
    let (changed, built, report) = edit(snug, sliding, &prior);
    assert_eq!(report.rebuilt_parts, [key("lid")]);
    assert_eq!(report.reused_parts, [key("base")]);
    assert_eq!(report.reused_requirements, [key("base_fits")]);
    assert_eq!(report.rechecked_requirements, [key("joint"), key("slide")]);
    assert_eq!(verdict(&changed, "slide"), &Verdict::Holds);
    printer.sliding = 0.15;
    let calibrated = changed.model().with_printer(printer).unwrap();
    let (updated, _, again) = edit(changed, calibrated, &built);
    assert_eq!(again, report);
    assert_eq!(verdict(&updated, "joint"), &Verdict::Holds);
    assert!(matches!(verdict(&updated, "slide"), Verdict::Fails { .. }));
}
