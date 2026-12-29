//! Archives that somebody changed: no old verdict counts, and nothing changes in silence

use feruscad_project::{
    ArtifactState, Cause, Digest, OpenError, Reopened, Revocation, Standing, Verdict,
    open_project_bytes, save_project_bytes,
};

use crate::bracket::{SOURCE, file, key, whole};
use crate::zipped::{Files, relist, swap, unzipped, zipped};

fn saved() -> Files {
    unzipped(&save_project_bytes(&whole()).unwrap().bytes)
}

fn opened(files: &Files) -> Reopened {
    open_project_bytes(&zipped(files)).unwrap()
}

/// Opens an archive after a change of one file, once with the old digest in the list and once with a
/// new one. No verdict counts either way, also after the project is saved again
#[track_caller]
fn assert_nothing_counts(name: &str, from: &str, to: &str, cause: &Cause) {
    let mut files = saved();
    let before = Digest::of(&files[name]);
    swap(&mut files, name, from, to);
    let after = Digest::of(&files[name]);
    let honest = opened(&files);
    let own = &honest.report.altered[0];
    assert_eq!((&*own.path, own.recorded, own.found), (name, before, after));
    assert_eq!(honest.report.altered.len(), 1);
    relist(&mut files, name);
    let deceiving = opened(&files);
    assert!(deceiving.report.altered.is_empty());
    for own in [honest, deceiving] {
        assert!(!own.report.is_clean());
        let again = save_project_bytes(&own.project).unwrap();
        let again = open_project_bytes(&again.bytes).unwrap();
        for own in [own, again] {
            assert_eq!(own.report.verifications.len(), 4);
            for state in &own.report.verifications {
                let Standing::Invalidated(causes) = &state.standing else {
                    panic!("{state:?} still counts");
                };
                assert!(causes.contains(cause), "{causes:?}");
            }
        }
    }
}

#[test]
fn an_untouched_archive_from_another_zip_program_is_clean() {
    let own = opened(&saved());
    assert!(own.report.is_clean(), "{:?}", own.report);
}

#[test]
fn a_changed_byte_of_the_source_takes_every_verdict_away() {
    assert_nothing_counts("source/main.fcad", "60mm", "61mm", &Cause::Source);
    assert_nothing_counts("source/lib/pin.fcad", "1mm", "2mm", &Cause::Source);
    let mut files = saved();
    swap(&mut files, "source/main.fcad", "60mm", "61mm");
    let own = opened(&files);
    assert!(own.report.is_model_behind_source);
    // the files were made from the source before
    let step = &own.report.artifacts[&file("bracket.step")];
    assert_eq!(*step, ArtifactState::Stale);
}

#[test]
fn a_changed_parameter_of_the_model_takes_every_verdict_away() {
    let (from, to) = ("\"amount\": 60.0", "\"amount\": 61.0");
    assert_nothing_counts("model.json", from, to, &Cause::Model);
    let mut files = saved();
    swap(&mut files, "model.json", from, to);
    let own = opened(&files);
    let width = own.project.model().parameters().value(&key("width"));
    assert_eq!(width.unwrap().value, 61.0);
    let step = &own.report.artifacts[&file("bracket.step")];
    assert_eq!(*step, ArtifactState::Stale);
    // a blank more is the same model, and still not the bytes that were checked
    assert_nothing_counts("model.json", from, "\"amount\":  60.0", &Cause::Model);
}

#[test]
fn a_changed_note_for_the_check_takes_every_verdict_away() {
    let inputs = &Cause::CheckInputs;
    assert_nothing_counts("metadata/printer.json", "0.4", "0.6", inputs);
    let mut files = saved();
    files.remove("metadata/filament.txt");
    let own = opened(&files);
    assert_eq!(own.report.missing_metadata, [file("filament.txt")]);
    assert_eq!(own.report.invalidated().count(), 4);
}

#[test]
fn a_changed_finished_file_is_left_out_and_takes_the_verdict_about_it_away() {
    let name = "artifacts/bracket.step";
    let step = file("bracket.step");
    let mut files = saved();
    let from = "ISO-10303-21;";
    files.get_mut(name).unwrap()[from.len() - 1] = b' ';
    let altered = opened(&files);
    let state = &altered.report.artifacts[&step];
    assert!(matches!(state, ArtifactState::Altered(own) if own.path == name));
    assert!(!altered.project.artifacts().contains_key(&step));

    let mut without = files.clone();
    without.remove(name);
    let missing = opened(&without);
    assert_eq!(missing.report.artifacts[&step], ArtifactState::Missing);

    relist(&mut files, name);
    let deceiving = opened(&files);
    // nothing here says that these are not the bytes that were made, but nobody checked them
    assert_eq!(deceiving.report.artifacts[&step], ArtifactState::Fresh);

    for own in [altered, missing, deceiving] {
        assert!(!own.report.is_clean());
        let gone: Vec<_> = own.report.invalidated().collect();
        assert_eq!(gone.len(), 1, "{gone:?}");
        assert!(gone[0].requirements.contains(&key("holds_the_load")));
        let geometry = Standing::Invalidated(vec![Cause::Geometry]);
        assert_eq!(gone[0].standing, geometry);
    }
}

#[test]
fn a_changed_list_of_verdicts_makes_all_of_them_worthless_for_good() {
    let mut files = saved();
    let name = "verifications.json";
    swap(&mut files, name, "bench 2.1", "bench 2.2");
    let own = opened(&files);
    let why = Cause::Revoked(Revocation::RecordAltered);
    let gone = Standing::Invalidated(vec![why]);
    assert!(own.project.verifications().all(|(_, own)| own == gone));
    // nobody gets rid of that by saving
    let again = save_project_bytes(&own.project).unwrap();
    let again = open_project_bytes(&again.bytes).unwrap();
    assert!(again.report.altered.is_empty());
    assert_eq!(again.report.verifications.len(), 4);
    assert!(again.project.verifications().all(|(_, own)| own == gone));
    let bench = again.project.verifications().next().unwrap().0.clone();
    assert_eq!(*bench.verdict(), Verdict::Holds);
}

#[test]
fn files_that_the_list_does_not_name_are_told_and_left_out() {
    let mut files = saved();
    files.insert("source/extra.fcad".into(), SOURCE.to_vec());
    let own = opened(&files);
    assert_eq!(own.report.unlisted, [file("source/extra.fcad")]);
    assert_eq!(own.project.sources().files().len(), 2);
    assert!(!own.report.is_clean());
}

#[test]
fn a_design_without_one_of_its_own_files_is_refused() {
    for name in [
        "source/main.fcad",
        "source/lib/pin.fcad",
        "model.json",
        "ledger.json",
        "verifications.json",
    ] {
        let mut files = saved();
        files.remove(name);
        let own = open_project_bytes(&zipped(&files));
        assert!(
            matches!(&own, Err(OpenError::Missing(own)) if own == name),
            "{name}: {own:?}"
        );
    }
}

#[test]
fn rechecked_never_revives_an_outside_verdict_after_model_text_change() {
    for relisted in [false, true] {
        let mut files = saved();
        swap(
            &mut files,
            "model.json",
            "\"amount\": 60.0",
            "\"amount\":  60.0",
        );
        if relisted {
            relist(&mut files, "model.json");
        }
        let reopened = opened(&files);
        let outside = |project: &feruscad_project::Project| {
            project
                .verifications()
                .find(|(v, _)| matches!(v.by(), feruscad_files::parametric::Checker::Outside(_)))
                .unwrap()
                .1
        };
        assert_eq!(
            outside(&reopened.project),
            Standing::Invalidated(vec![Cause::Model]),
            "relisted={relisted}"
        );
        let checked = reopened.project.rechecked().unwrap();
        assert!(
            !outside(&checked).is_current(),
            "rechecked revived an invalidated outside verdict (relisted={relisted})"
        );
    }
}

#[test]
fn a_drill_head_without_its_depth_is_refused() {
    let opened = |depth: &str, step: &str| {
        let size = r#"[{ "value": { "amount": 9.0, "length": 1 } }]"#;
        let head = format!(r#"{{ "counterbore": {{ "radius": {size}, "{step}": {size} }} }}"#);
        let drill = format!(r#""depth": {{ "headed_drill": {{ {depth} "head": {head} }} }}"#);
        let mut files = saved();
        swap(&mut files, "model.json", r#""depth": "through""#, &drill);
        open_project_bytes(&zipped(&files))
    };
    let null = r#""depth": null,"#;
    assert!(opened(null, "depth").is_ok());
    // a file that lost the depth of its drill may not pass for a hole through everything
    for lost in [opened("", "depth"), opened(null, "deep")] {
        assert!(matches!(&lost, Err(OpenError::Model(_))), "{lost:?}");
    }
}
