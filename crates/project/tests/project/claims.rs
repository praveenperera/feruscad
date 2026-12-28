//! An answer from outside counts until something changes, and only a new look outside brings it back

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::parametric::{Checker, Formula, ParametricModel};
use feruscad_project::{
    Cause, MetadataKind, Project, ProjectParts, Standing, Verdict, VerdictDraft,
};

use crate::bracket::{SOURCE, bracket, file, key, note, sources};
use crate::roundtrip::reopened;

/// A model that a rebuild measured, and whose load Ada found it to hold
fn claimed() -> ParametricModel {
    let model = bracket().with_claim(&key("holds_the_load"), "Ada", Ok(()));
    model.unwrap().rebuild().unwrap().model().clone()
}

fn project(model: ParametricModel) -> Project {
    let petg = note(MetadataKind::Material, "PETG\n");
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::from([(file("filament.txt"), petg)]),
    });
    project.unwrap()
}

fn in_pla(project: Project) -> Project {
    let pla = note(MetadataKind::Material, "PLA\n");
    project.with_metadata(file("filament.txt"), pla).unwrap()
}

fn by_ada(settings: &str, verdict: Verdict) -> VerdictDraft {
    VerdictDraft {
        requirements: BTreeSet::from([key("holds_the_load")]),
        by: "Ada".into(),
        settings: settings.into(),
        artifacts: BTreeSet::new(),
        verdict,
    }
}

fn cracked() -> Verdict {
    Verdict::Fails {
        reason: Some("it cracked".into()),
    }
}

/// The settings, the verdict and the standing of the only answer from outside
fn outside(project: &Project) -> (String, Verdict, Standing) {
    let all = project.verifications();
    let mut all = all.filter(|(own, _)| *own.by() != Checker::Rebuild);
    let (own, standing) = all.next().unwrap();
    assert_eq!(*own.by(), Checker::Outside("Ada".into()));
    assert!(all.next().is_none());
    (own.settings().into(), own.verdict().clone(), standing)
}

/// Whether each answer that a rebuild measured counts
fn measured(project: &Project) -> Vec<bool> {
    let all = project.verifications();
    all.filter(|(own, _)| *own.by() == Checker::Rebuild)
        .map(|(_, standing)| standing.is_current())
        .collect()
}

#[test]
fn a_rebuild_does_not_bring_back_an_old_answer_from_outside() {
    let first = project(claimed());
    let good = (String::new(), Verdict::Holds, Standing::Current);
    assert_eq!(outside(&first), good);

    let changed = in_pla(first);
    let old = Standing::Invalidated(vec![Cause::CheckInputs]);
    let old = (String::new(), Verdict::Holds, old);
    assert_eq!(outside(&changed), old);
    assert_eq!(measured(&changed), [false; 3]);

    let checked = changed.rechecked().unwrap();
    assert_eq!(outside(&checked), old);
    assert_eq!(measured(&checked), [true; 3]);
    let checked = reopened(&checked).project.rechecked().unwrap();
    assert_eq!(outside(&checked), old);

    // only a new look with the notes of now counts for them
    let again = by_ada("50 N", Verdict::Holds);
    let checked = checked.with_verdict(again).unwrap().rechecked().unwrap();
    let good = ("50 N".into(), Verdict::Holds, Standing::Current);
    assert_eq!(outside(&checked), good);
    assert_eq!(outside(&reopened(&checked).project), good);
}

#[test]
fn a_rebuild_keeps_a_newer_answer_from_outside_with_its_settings() {
    let project = project(claimed());
    let project = project.with_verdict(by_ada("80 N", cracked())).unwrap();
    let newer = ("80 N".into(), cracked(), Standing::Current);
    assert_eq!(outside(&project), newer);
    let checked = project.rechecked().unwrap();
    assert_eq!(outside(&checked), newer);
    assert_eq!(measured(&checked), [true; 3]);
}

#[test]
fn a_model_brings_no_answer_from_outside_into_a_project_that_is_there() {
    // the very same model with its claim, after another note
    let changed = in_pla(project(claimed()));
    let same = changed.with_model(claimed(), BTreeMap::new()).unwrap();
    let old = Standing::Invalidated(vec![Cause::CheckInputs]);
    assert_eq!(outside(&same), (String::new(), Verdict::Holds, old));
    assert_eq!(measured(&same), [false; 3]);

    // an edited model still tells of the claim that the edit took away, which is older than the crack
    let broken = project(claimed()).with_verdict(by_ada("80 N", cracked()));
    let broken = broken.unwrap();
    let wide = broken.model();
    let wide = wide.with_parameter(&key("bore"), Formula::mm(13.0));
    let edited = broken.with_model(wide.unwrap(), BTreeMap::new()).unwrap();
    let old = Standing::Invalidated(vec![Cause::Model]);
    assert_eq!(outside(&edited), ("80 N".into(), cracked(), old));

    // a claim that the project never heard of may be about other notes too
    let silent = project(bracket()).with_model(claimed(), BTreeMap::new());
    let silent = silent.unwrap();
    assert_eq!(silent.verifications().len(), 0);
    let silent = silent.rechecked().unwrap();
    assert_eq!(silent.verifications().len(), 3);
    assert_eq!(measured(&silent), [true; 3]);
}

#[test]
fn undo_needs_a_new_measurement_and_a_new_outside_answer() {
    let first = project(claimed());
    let bore = |own: &ParametricModel, size| {
        let own = own.with_parameter(&key("bore"), Formula::mm(size));
        own.unwrap()
    };
    let there = bore(first.model(), 13.0);
    let back = bore(&there, 12.0);
    let there = first.clone().with_model(there, BTreeMap::new()).unwrap();
    assert_eq!(measured(&there), [false; 3]);
    let back = there.with_model(back, BTreeMap::new()).unwrap();
    assert_eq!(back.model_digest(), first.model_digest());
    assert_eq!(measured(&back), [false; 3]);
    assert!(!outside(&back).2.is_current());
    let checked = reopened(&back).project.rechecked().unwrap();
    assert_eq!(measured(&checked), [true; 3]);
    assert!(!outside(&checked).2.is_current());
}
