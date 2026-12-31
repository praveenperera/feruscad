//! What is saved comes back, and saving it again gives the same bytes

use std::collections::BTreeMap;

use feruscad_files::parametric::{
    Check, Checker, Formula, IntentKind, ItemId, Origin, Outcome, ParametricModel,
    PlannedRequirement, Purpose, Status,
};
use feruscad_project::{
    ArtifactDraft, ArtifactState, Cause, Evidence, ItemName, Loss, MetadataKind, Project,
    ProjectError, ProjectParts, Reopened, Revocation, Sources, Standing, Verdict,
    open_project_bytes, save_project_bytes,
};

use crate::bracket::{SOURCE, bench, bracket, file, key, note, sources, whole};
use crate::zipped::{unzipped, zipped};

pub(crate) fn reopened(project: &Project) -> Reopened {
    open_project_bytes(&save_project_bytes(project).unwrap().bytes).unwrap()
}

fn assert_same_design(a: &ParametricModel, b: &ParametricModel) {
    assert_eq!(a.name(), b.name());
    assert_eq!(a.parameters().formulas(), b.parameters().formulas());
    assert_eq!(a.parts(), b.parts());
    assert_eq!(a.occurrences(), b.occurrences());
    assert_eq!(a.mates(), b.mates());
    assert!(
        a.requirements()
            .map(|r| r.0)
            .eq(b.requirements().map(|r| r.0))
    );
    assert_eq!(a.outputs(), b.outputs());
}

#[test]
fn an_assembly_with_mates_and_requirements_comes_back_whole_and_saves_to_the_same_bytes() {
    let project = whole();
    let saved = save_project_bytes(&project).unwrap();
    let Reopened {
        project: back,
        report,
    } = open_project_bytes(&saved.bytes).unwrap();
    assert!(report.is_clean(), "{report:?}");
    assert_eq!(report.archive, saved.digest);
    assert_eq!(report.verifications.len(), 4);
    assert_eq!(report.artifacts.len(), 2);

    assert_same_design(back.model(), project.model());
    assert_eq!(back.sources(), project.sources());
    assert_eq!(back.sources().files()[&file("main.fcad")].bytes(), SOURCE);
    assert_eq!(back.metadata(), project.metadata());
    assert_eq!(back.artifacts(), project.artifacts());
    assert!(back.verifications().eq(project.verifications()));

    let again = save_project_bytes(&back).unwrap();
    assert!(again.bytes == saved.bytes, "another archive");

    // the model is a living one and not only a picture of it
    let built = back.model().rebuild().unwrap();
    let pin = built.place(&key("left_pin")).unwrap();
    let foot = pin.point(feruscad_kernel::v3(0.0, 0.0, 0.0));
    assert!((foot.x - 30.0).abs() < 1e-6, "{foot:?}");
}

#[test]
fn the_archive_is_a_plain_zip_whose_list_has_the_digest_of_every_file() {
    let saved = save_project_bytes(&whole()).unwrap();
    let files = unzipped(&saved.bytes);
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "artifacts/bracket.glb",
            "artifacts/bracket.step",
            "ledger.json",
            "manifest.json",
            "metadata/filament.txt",
            "metadata/printer.json",
            "model.json",
            "source/lib/pin.fcad",
            "source/main.fcad",
            "verifications.json",
        ]
    );
    let list: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    assert_eq!(list["format"], "feruscad.project");
    assert_eq!(list["version"], 1);
    assert_eq!(list["entry"], "main.fcad");
    let members = list["members"].as_array().unwrap();
    assert_eq!(members.len(), files.len() - 1);
    for own in members {
        let bytes = &files[own["path"].as_str().unwrap()];
        let digest = feruscad_project::Digest::of(bytes).to_string();
        assert_eq!(own["sha256"], digest);
    }
    let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(feruscad_project::Digest::of(b"abc").to_string(), known);
}

#[test]
fn verdicts_say_who_gave_them_and_count_until_something_changes() {
    let back = reopened(&whole()).project;
    let told: Vec<(String, Checker, bool, bool)> = back
        .verifications()
        .map(|(own, standing)| {
            let name = own.requirements().first().unwrap().to_string();
            let holds = *own.verdict() == Verdict::Holds;
            (name, own.by().clone(), holds, standing.is_current())
        })
        .collect();
    let by_bench = Checker::Outside("bench 2.1".into());
    let measured = |name: &str, holds| (name.to_owned(), Checker::Rebuild, holds, true);
    assert_eq!(
        told,
        [
            ("holds_the_load".into(), by_bench, true, true),
            measured("lets_the_pin_in", true),
            measured("strong_wall", true),
            // the plate is 10 mm thick, and 5 are allowed
            measured("thin_enough", false),
        ]
    );
    // the answers belong to the project, and the model that was read has none of its own
    for (_, status) in back.model().requirements() {
        assert_eq!(*status, Status::Unchecked);
    }

    // another wall makes another model, and its file and all verdicts are about the one before
    let wide = back
        .model()
        .with_parameter(&key("thick"), Formula::mm(4.0))
        .unwrap();
    let source = [SOURCE, b"thick = 4mm\n"].concat();
    let edited = back.with_sources(sources(&source));
    assert!(edited.is_model_behind_source());
    let behind = edited.clone().with_verdict(bench());
    assert_eq!(behind.unwrap_err(), ProjectError::ModelBehindSource);
    let edited = edited.with_model(wide, BTreeMap::new()).unwrap();
    let Reopened { project, report } = reopened(&edited);
    assert_eq!(report.invalidated().count(), 4);
    assert_eq!(
        report.artifacts[&file("bracket.step")],
        ArtifactState::Stale
    );
    let stale = project.clone().with_verdict(bench());
    let name = file("bracket.step");
    assert_eq!(stale.unwrap_err(), ProjectError::StaleArtifact(name));

    // a new look replaces what a rebuild can measure, and leaves the bench with its old answer
    let checked = reopened(&project.rechecked().unwrap()).project;
    let told: Vec<(bool, Standing)> = checked
        .verifications()
        .map(|(own, standing)| (*own.verdict() == Verdict::Holds, standing))
        .collect();
    let old = Standing::Invalidated(vec![Cause::Source, Cause::Model]);
    let good = (true, Standing::Current);
    assert_eq!(told, [(true, old), good.clone(), good.clone(), good]);
}

#[test]
fn notes_about_losses_come_back_about_the_same_things() {
    let project = whole();
    let back = reopened(&project).project;
    let in_hole = ItemId::Mate(back.model().mate_id(&key("in_hole")).unwrap());
    let notes = back.model().transfers();
    assert_eq!(notes.len(), 1);
    assert_eq!(
        (notes[0].of, notes[0].outcome),
        (in_hole, Outcome::Translated)
    );
    assert_eq!(notes[0].why, "it was a screw joint");

    let losses = back.artifacts()[&file("bracket.step")].losses();
    let wall = Loss {
        what: IntentKind::Equations,
        of: ItemName::Parameter(key("wall")),
        origin: Origin::Authored,
        outcome: Outcome::Unsupported,
        why: "each size is a number of its own in the file".into(),
    };
    assert!(losses.contains(&wall), "{losses:?}");
    assert_eq!(losses, project.artifacts()[&file("bracket.step")].losses());
}

#[test]
fn an_answer_that_a_change_took_away_before_saving_never_counts_again() {
    let model = bracket()
        .with_claim(&key("holds_the_load"), "Ada", Ok(()))
        .and_then(|own| own.with_parameter(&key("bore"), Formula::mm(13.0)))
        .unwrap();
    let told = model.transfers();
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    let saved = save_project_bytes(&project).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap().project;
    let (own, standing) = back.verifications().next().unwrap();
    assert_eq!(*own.by(), Checker::Outside("Ada".into()));
    let why = Revocation::ModelChanged {
        change: "bore = 13mm".into(),
    };
    assert_eq!(*own.evidence(), Evidence::Revoked(why.clone()));
    assert_eq!(standing, Standing::Invalidated(vec![Cause::Revoked(why)]));
    // the model still tells that it had an answer once
    let mut now = back.model().transfers();
    assert_eq!(now.len(), 2);
    // ids are counted anew, and here they come out the same
    now.sort_by_key(|own| own.of);
    let mut told = told;
    told.sort_by_key(|own| own.of);
    assert_eq!(now, told);
    assert!(save_project_bytes(&back).unwrap().bytes == saved.bytes);
}

#[test]
fn restoring_a_checked_file_does_not_restore_a_verdict() {
    let first = whole();
    let name = file("bracket.step");
    let file = &first.artifacts()[&name];
    let draft = ArtifactDraft {
        name: name.clone(),
        format: file.format(),
        role: file.role(),
        contents: file.contents().bytes().to_vec(),
        transfers: vec![],
    };
    let removed = first.without_artifact(&name);
    let restored = reopened(&removed).project.with_artifact(draft).unwrap();
    assert_eq!(
        restored
            .verifications()
            .filter(|(_, s)| s.is_current())
            .count(),
        3
    );
    assert!(
        restored
            .verifications()
            .any(|(v, s)| matches!(v.by(), Checker::Outside(_)) && !s.is_current())
    );
}

#[test]
fn every_note_for_a_check_is_part_of_what_was_checked() {
    let other = note(MetadataKind::Material, "PLA\n");
    let project = whole().with_metadata(file("filament.txt"), other).unwrap();
    let inputs = Standing::Invalidated(vec![Cause::CheckInputs]);
    assert_eq!(project.verifications().len(), 4);
    assert!(project.verifications().all(|(_, own)| own == inputs));
    // restoring a note cannot restore verification
    let same = note(MetadataKind::Material, "PETG, dried\n");
    let project = project.with_metadata(file("filament.txt"), same).unwrap();
    assert!(project.verifications().all(|(_, own)| !own.is_current()));

    let clash = project.with_metadata(file("Printer.json"), note(MetadataKind::Note, ""));
    let (a, b) = (file("Printer.json"), file("printer.json"));
    assert_eq!(clash.unwrap_err(), ProjectError::Clash(a, b));
}

#[test]
fn a_file_is_there_whole_and_nothing_beside_it() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("bracket.ferus");
    let project = whole();
    for _ in 0..2 {
        let digest = feruscad_project::save_project(&project, &path).unwrap();
        let back = feruscad_project::open_project(&path).unwrap();
        assert_eq!(back.report.archive, digest);
        assert!(back.report.is_clean());
    }
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    let gone = feruscad_project::open_project(&folder.path().join("lid.ferus"));
    assert!(gone.unwrap_err().to_string().contains("lid.ferus"));
}

#[test]
fn rechecking_after_reopen_clears_stale_invalidation_notes() {
    let mut project = whole();
    for round in 0..3 {
        let model = project
            .model()
            .with_parameter(&key("bore"), Formula::mm(12.5 + round as f64 * 0.5))
            .unwrap();
        project = project.with_model(model, BTreeMap::new()).unwrap();
        project = reopened(&project).project;
        project = project.rechecked().unwrap();
        let stale: Vec<_> = project
            .model()
            .transfers()
            .into_iter()
            .filter(|t| t.what == IntentKind::Verdicts && t.outcome == Outcome::Invalidated)
            .collect();
        assert!(stale.is_empty(), "round {round}: {stale:?}");
    }
}

#[test]
fn restoring_a_deleted_archive_artifact_revokes_its_verdict() {
    let first = whole();
    let name = file("bracket.step");
    let artifact = &first.artifacts()[&name];
    let draft = ArtifactDraft {
        name: name.clone(),
        format: artifact.format(),
        role: artifact.role(),
        contents: artifact.contents().bytes().to_vec(),
        transfers: vec![],
    };
    let mut files = unzipped(&save_project_bytes(&first).unwrap().bytes);
    files.remove("artifacts/bracket.step");
    let opened = open_project_bytes(&zipped(&files)).unwrap();
    assert_eq!(opened.report.artifacts[&name], ArtifactState::Missing);
    let restored = opened.project.with_artifact(draft).unwrap();
    assert!(
        restored
            .verifications()
            .any(|(v, s)| matches!(v.by(), Checker::Outside(_)) && !s.is_current())
    );
    assert_eq!(
        restored
            .verifications()
            .filter(|(_, s)| s.is_current())
            .count(),
        3
    );
}

#[test]
fn file_and_folder_cannot_share_a_name() {
    let files = [
        (file("main.fcad"), SOURCE.to_vec()),
        (file("a"), b"// file\n".to_vec()),
        (file("a/b"), b"// nested\n".to_vec()),
    ];
    let err = Sources::new(file("main.fcad"), files).unwrap_err();
    assert!(matches!(err, ProjectError::Clash(_, _)), "{err:?}");

    let reversed = [
        (file("main.fcad"), SOURCE.to_vec()),
        (file("a/b"), b"// nested\n".to_vec()),
        (file("A"), b"// file\n".to_vec()),
    ];
    let err = Sources::new(file("main.fcad"), reversed).unwrap_err();
    assert!(matches!(err, ProjectError::Clash(_, _)), "{err:?}");
}

#[test]
fn opening_a_large_ledger_does_not_clone_per_note() {
    let mut model = bracket();
    let base = model.transfers().len();
    let of = model.param_id(&key("bore")).unwrap();
    let note = feruscad_files::parametric::Transfer {
        what: IntentKind::Equations,
        of: feruscad_files::parametric::ItemId::Param(of),
        origin: Origin::Imported,
        outcome: Outcome::Unsupported,
        why: "note".into(),
    };
    for _ in 0..4_000 {
        model = model.with_note(note.clone()).unwrap();
    }
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    let saved = save_project_bytes(&project).unwrap();
    let start = std::time::Instant::now();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert!(back.report.is_clean());
    assert_eq!(back.project.model().transfers().len(), base + 4_000);
    assert!(
        start.elapsed().as_secs_f64() < 5.0,
        "opening 4,000 notes took {:?}",
        start.elapsed()
    );
}

#[test]
fn rechecked_and_with_verdict_preserve_model_item_ids_for_artifacts() {
    use feruscad_files::parametric::{Depth, PlannedFeature, StepOrigin, Support, Work};
    use feruscad_kernel::FaceName;
    use feruscad_project::{ArtifactFormat, ArtifactRole};

    let claimed = whole()
        .model()
        .with_claim(&key("holds_the_load"), "Ada", Ok(()))
        .unwrap();
    let extra = PlannedFeature {
        name: key("second"),
        origin: StepOrigin::Authored,
        work: Work::Pocket {
            on: Support::Face(FaceName::feature("base").end()),
            sketch: crate::bracket::circle(Formula::mm(12.0), Formula::mm(12.0), Formula::mm(2.0)),
            depth: Depth::Through,
        },
    };
    let cases = [
        (
            "removed",
            claimed
                .without_feature(&key("plate"), &key("soft"))
                .unwrap(),
        ),
        ("added", claimed.with_feature(&key("plate"), extra).unwrap()),
    ];

    for (label, edited) in cases {
        for output in ["cad", "freecad"] {
            let built = edited.rebuild().unwrap();
            let written = built.write(&key(output)).unwrap();
            let draft = || ArtifactDraft {
                name: file("out.bin"),
                format: if output == "cad" {
                    ArtifactFormat::Step
                } else {
                    ArtifactFormat::FreeCad
                },
                role: ArtifactRole::Exchange,
                contents: written.bytes.clone(),
                transfers: written.transfers.clone(),
            };
            let plain = whole()
                .with_model(built.model().clone(), BTreeMap::new())
                .unwrap();
            let expected = plain.clone().with_artifact(draft()).unwrap().artifacts()
                [&file("out.bin")]
                .losses()
                .to_vec();

            let after_rechecked = plain
                .clone()
                .rechecked()
                .unwrap()
                .with_artifact(draft())
                .unwrap_or_else(|e| panic!("{label}/{output} rechecked: {e:?}"));
            assert_eq!(
                after_rechecked.artifacts()[&file("out.bin")].losses(),
                expected.as_slice(),
                "{label}/{output} rechecked shifted losses"
            );

            let mut verdict = bench();
            verdict.artifacts.clear();
            let after_verdict = plain
                .with_verdict(verdict)
                .unwrap()
                .with_artifact(draft())
                .unwrap_or_else(|e| panic!("{label}/{output} with_verdict: {e:?}"));
            assert_eq!(
                after_verdict.artifacts()[&file("out.bin")].losses(),
                expected.as_slice(),
                "{label}/{output} with_verdict shifted losses"
            );
        }
    }
}

#[test]
fn legacy_face_supported_sketch_offsets_open_rebuild_and_roundtrip() {
    use feruscad_files::parametric::{
        Depth, FirstFeature, FirstWork, ModelParts, Parameters, PlannedFeature, PlannedPart,
        PlannedPlane, StepOrigin, Support, Work,
    };
    use feruscad_kernel::{FaceName, PlaneName};

    let base_face = FaceName::feature("base").end();
    let plate = PlannedPart::single(
        key("plate"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: PlannedPlane::canonical(PlaneName::Xy),
                sketch: crate::bracket::rectangle(Formula::mm(40.0), Formula::mm(30.0)),
                height: Formula::mm(10.0),
                origin: StepOrigin::Authored,
            },
        },
        vec![
            PlannedFeature {
                name: key("boss"),
                origin: StepOrigin::Authored,
                work: Work::Pad {
                    on: Support::Face(base_face.clone()),
                    sketch: crate::bracket::circle(
                        Formula::mm(10.0),
                        Formula::mm(15.0),
                        Formula::mm(3.0),
                    ),
                    height: Formula::mm(4.0),
                },
            },
            PlannedFeature {
                name: key("hole"),
                origin: StepOrigin::Authored,
                work: Work::Pocket {
                    on: Support::Face(base_face.clone()),
                    sketch: crate::bracket::circle(
                        Formula::mm(28.0),
                        Formula::mm(15.0),
                        Formula::mm(2.0),
                    ),
                    depth: Depth::Blind(Formula::mm(5.0)),
                },
            },
        ],
    );
    let model = ParametricModel::new(
        key("legacy_face_offset"),
        ModelParts {
            parameters: Parameters::new(vec![(key("gap"), Formula::mm(3.0))]).unwrap(),
            parts: vec![plate],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    let saved = save_project_bytes(&project).unwrap();
    let mut files = unzipped(&saved.bytes);

    // rewrite model.json to the legacy format where sketch.offset sat on a face-supported sketch:
    // non-zero parametric offset on `boss`, and explicit zero offset on `hole`
    let mut json: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let then = json["parts"][0]["then"].as_array_mut().unwrap();
    then[0]["work"]["pad"]["sketch"]["offset"] = serde_json::json!([{ "parameter": "gap" }]);
    then[1]["work"]["pocket"]["sketch"]["offset"] =
        serde_json::json!([{ "value": { "amount": 0.0, "length": 1 } }]);
    let rewritten = serde_json::to_vec_pretty(&json).unwrap();
    let digest = feruscad_project::Digest::of(&rewritten).to_string();
    let len = rewritten.len();
    files.insert("model.json".into(), rewritten);

    let mut manifest: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    for member in manifest["members"].as_array_mut().unwrap() {
        if member["path"] == "model.json" {
            member["sha256"] = serde_json::json!(digest);
            member["bytes"] = serde_json::json!(len);
        }
    }
    files.insert(
        "manifest.json".into(),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    );

    let opened = open_project_bytes(&zipped(&files)).unwrap();
    assert!(opened.report.is_clean(), "{:?}", opened.report);
    let body = opened.project.model().parts()[0].single_body().unwrap();
    assert_eq!(body.then[0].faces(), vec![&base_face]);
    assert_eq!(body.then[1].faces(), vec![&base_face]);
    assert!(matches!(
        &body.then[0].work,
        Work::Pad {
            on: Support::FaceOffset { face, offset },
            ..
        } if *face == base_face && offset.as_ref() == &Formula::parameter(key("gap"))
    ));
    assert!(matches!(
        &body.then[1].work,
        Work::Pocket {
            on: Support::FaceOffset { face, offset },
            ..
        } if *face == base_face && offset.as_ref() == &Formula::mm(0.0)
    ));

    // verify rebuild applies the offset along the face's outward normal (+Z), and edits track `gap`
    let built = opened.project.model().rebuild().unwrap();
    let built_body = built.parts()[0].single_body().unwrap();
    let boss_sketch = built_body
        .sketches
        .iter()
        .find(|s| s.feature == key("boss"))
        .unwrap();
    assert!((boss_sketch.plane.origin().z - 13.0).abs() < 1e-6);
    assert!((built_body.solid.bounds().high.z - 17.0).abs() < 1e-6);

    let taller = opened
        .project
        .model()
        .with_parameter(&key("gap"), Formula::mm(6.0))
        .unwrap()
        .rebuild()
        .unwrap();
    let taller_body = taller.parts()[0].single_body().unwrap();
    let boss_sketch = taller_body
        .sketches
        .iter()
        .find(|s| s.feature == key("boss"))
        .unwrap();
    assert!((boss_sketch.plane.origin().z - 16.0).abs() < 1e-6);
    assert!((taller_body.solid.bounds().high.z - 20.0).abs() < 1e-6);

    // migrated model saves cleanly in the new face_offset form and reopens identically
    let resaved = save_project_bytes(&opened.project).unwrap();
    let again = open_project_bytes(&resaved.bytes).unwrap();
    assert!(again.report.is_clean(), "{:?}", again.report);
    assert_same_design(opened.project.model(), again.project.model());
}

#[test]
fn legacy_offset_project_rechecked_preserves_outside_verdict_standing() {
    use std::collections::BTreeSet;

    use feruscad_files::parametric::{
        Check, FirstFeature, FirstWork, ModelParts, Parameters, PlannedFeature, PlannedPart,
        PlannedPlane, PlannedRequirement, Purpose, StepOrigin, Support, Work,
    };
    use feruscad_kernel::{FaceName, PlaneName};
    use feruscad_project::VerdictDraft;

    let base_face = FaceName::feature("base").end();
    let plate = PlannedPart::single(
        key("plate"),
        FirstFeature {
            name: key("base"),
            work: FirstWork::Pad {
                on: PlannedPlane::canonical(PlaneName::Xy),
                sketch: crate::bracket::rectangle(Formula::mm(40.0), Formula::mm(30.0)),
                height: Formula::mm(10.0),
                origin: StepOrigin::Authored,
            },
        },
        vec![PlannedFeature {
            name: key("boss"),
            origin: StepOrigin::Authored,
            work: Work::Pad {
                on: Support::Face(base_face),
                sketch: crate::bracket::circle(
                    Formula::mm(10.0),
                    Formula::mm(15.0),
                    Formula::mm(3.0),
                ),
                height: Formula::mm(4.0),
            },
        }],
    );
    let model = ParametricModel::new(
        key("legacy_verdicts"),
        ModelParts {
            parameters: Parameters::new(vec![(key("gap"), Formula::mm(3.0))]).unwrap(),
            parts: vec![plate],
            requirements: vec![
                PlannedRequirement {
                    name: key("holds_load"),
                    purpose: Purpose::Functional,
                    reason: "bench test".into(),
                    check: Check::Outside,
                },
                PlannedRequirement {
                    name: key("drop_test"),
                    purpose: Purpose::Functional,
                    reason: "drop test".into(),
                    check: Check::Outside,
                },
            ],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap()
    .with_verdict(VerdictDraft {
        requirements: BTreeSet::from([key("holds_load")]),
        by: "bench 2.1".into(),
        settings: "50 N".into(),
        artifacts: BTreeSet::new(),
        verdict: Verdict::Holds,
    })
    .unwrap()
    .with_verdict(VerdictDraft {
        requirements: BTreeSet::from([key("drop_test")]),
        by: "drop 1.0".into(),
        settings: "1 m".into(),
        artifacts: BTreeSet::new(),
        verdict: Verdict::Holds,
    })
    .unwrap();

    let saved = save_project_bytes(&project).unwrap();
    let mut files = unzipped(&saved.bytes);

    // migrate model.json to legacy sketch.offset format, update holds_load to bind to the legacy
    // model digest (valid), and leave drop_test bound to the old digest (invalid)
    let mut model_json: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    model_json["parts"][0]["then"][0]["work"]["pad"]["sketch"]["offset"] =
        serde_json::json!([{ "parameter": "gap" }]);
    let legacy_model = serde_json::to_vec_pretty(&model_json).unwrap();
    let legacy_digest = feruscad_project::Digest::of(&legacy_model).to_string();
    files.insert("model.json".into(), legacy_model);

    let mut verifs: serde_json::Value =
        serde_json::from_slice(&files["verifications.json"]).unwrap();
    for entry in verifs["verifications"].as_array_mut().unwrap() {
        let reqs = entry["requirements"].as_array().unwrap();
        if reqs.iter().any(|r| r == "holds_load") {
            entry["evidence"]["bound"]["model_digest"] = serde_json::json!(legacy_digest);
        }
    }
    let updated_verifs = serde_json::to_vec_pretty(&verifs).unwrap();
    let verifs_digest = feruscad_project::Digest::of(&updated_verifs).to_string();
    files.insert("verifications.json".into(), updated_verifs);

    let mut manifest: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    for member in manifest["members"].as_array_mut().unwrap() {
        if member["path"] == "model.json" {
            member["sha256"] = serde_json::json!(legacy_digest);
            member["bytes"] = serde_json::json!(files["model.json"].len());
        } else if member["path"] == "verifications.json" {
            member["sha256"] = serde_json::json!(verifs_digest);
            member["bytes"] = serde_json::json!(files["verifications.json"].len());
        }
    }
    files.insert(
        "manifest.json".into(),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    );

    let standing_of = |p: &Project, req: &str| {
        p.verifications()
            .find(|(v, _)| v.requirements().contains(&key(req)))
            .unwrap()
            .1
    };

    let opened = open_project_bytes(&zipped(&files)).unwrap();
    assert_eq!(
        standing_of(&opened.project, "holds_load"),
        Standing::Current
    );
    assert_eq!(
        standing_of(&opened.project, "drop_test"),
        Standing::Invalidated(vec![Cause::Model])
    );

    let checked = opened.project.rechecked().unwrap();
    assert_eq!(standing_of(&checked, "holds_load"), Standing::Current);
    assert_eq!(
        standing_of(&checked, "drop_test"),
        Standing::Invalidated(vec![Cause::Model])
    );

    let resaved = save_project_bytes(&checked).unwrap();
    let reopened = open_project_bytes(&resaved.bytes).unwrap();
    assert_eq!(
        standing_of(&reopened.project, "holds_load"),
        Standing::Current
    );
    assert_eq!(
        standing_of(&reopened.project, "drop_test"),
        Standing::Invalidated(vec![Cause::Model])
    );
}

#[test]
fn save_project_handles_existing_temp_file() {
    let dir = std::env::temp_dir().join(format!(
        "feruscad-disk-save-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("design.ferus");
    // simulate leftover temp files from a crashed run with the same pid
    for seq in 0..4 {
        let stale = dir.join(format!(".design.ferus.{}.{seq}.part", std::process::id()));
        std::fs::write(&stale, b"stale").unwrap();
    }
    let saved = feruscad_project::save_project(&whole(), &target).unwrap();
    let reopened = feruscad_project::open_project(&target).unwrap();
    assert_eq!(reopened.report.archive, saved);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn independent_parts_roundtrips_with_reason_and_status() {
    let mut parts = crate::bracket::parts();
    let name = key("design_independent_parts");
    parts.requirements.push(PlannedRequirement {
        name: name.clone(),
        purpose: Purpose::Functional,
        reason: "spares on one plate".into(),
        check: Check::IndependentParts,
    });
    let model = ParametricModel::new(key("bracket"), parts).unwrap();
    let rebuilt = model.rebuild().unwrap();
    assert_eq!(rebuilt.model().status(&name).unwrap(), &Status::Declared);
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model: rebuilt.model().clone(),
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    let mut draft = bench();
    draft.requirements.insert(name.clone());
    assert!(
        matches!(project.clone().with_verdict(draft), Err(ProjectError::Declaration(key)) if key == name)
    );
    let saved = save_project_bytes(&project).unwrap();
    let files = unzipped(&saved.bytes);
    let records = std::str::from_utf8(&files["verifications.json"]).unwrap();
    assert!(!records.contains(name.as_str()), "{records}");
    let reopened = open_project_bytes(&saved.bytes).unwrap();
    let (req, status) = reopened
        .project
        .model()
        .requirements()
        .find(|(r, _)| r.name == name)
        .expect("independent_parts requirement preserved");
    assert_eq!(req.check, Check::IndependentParts);
    assert_eq!(req.reason, "spares on one plate");
    assert_eq!(status, &Status::Declared);
    let rechecked = reopened.project.rechecked().unwrap();
    assert_eq!(rechecked.model().status(&name).unwrap(), &Status::Declared);
    assert!(
        rechecked
            .verifications()
            .any(|(_, standing)| standing == Standing::Current)
    );
    assert!(
        rechecked
            .verifications()
            .all(|(own, _)| !own.requirements().contains(&name))
    );
}
