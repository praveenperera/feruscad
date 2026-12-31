//! Texts, fonts, drawing files and parts by choice survive a project file, and stay editable in it.
use std::collections::BTreeSet;

use feruscad_files::parametric::{ParametricModel, Status};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

#[path = "../../lang/tests/ir_w3b_text_diff.rs"]
mod lowered;
#[path = "../../files/tests/ir_schema_text_inputs.rs"]
mod schema;
#[path = "project/zipped.rs"]
mod zipped;

fn saved(model: ParametricModel) -> (Project, Vec<u8>) {
    let file: FileName = "part.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let bytes = save_project_bytes(&project).unwrap().bytes;
    (project, bytes)
}

fn reopen(model: ParametricModel) -> ParametricModel {
    let requirements = model.requirements();
    let stale = requirements.filter(|(_, own)| matches!(own, Status::Invalidated { .. }));
    let stale: BTreeSet<_> = stale.map(|(own, _)| own.name.clone()).collect();
    let (project, bytes) = saved(model);
    let back = open_project_bytes(&bytes).unwrap();
    let reported = back.report.invalidated();
    let reported: BTreeSet<_> = reported.flat_map(|own| own.requirements.clone()).collect();
    assert_eq!(reported, stale);
    let (own, read) = (project.model(), back.project.model());
    assert_eq!(own.parts(), read.parts());
    assert_eq!(own.parameters(), read.parameters());
    assert!(save_project_bytes(&back.project).unwrap().bytes == bytes);
    read.clone()
}

#[test]
fn tag_is_editable_after_reopening() {
    schema::battery(reopen);
}

#[test]
fn nameplate_is_editable_after_reopening() {
    lowered::nameplate(&reopen);
}

#[test]
fn name_tag_is_editable_after_reopening() {
    lowered::name_tag(&reopen);
}

#[test]
fn sensorbox_is_editable_after_reopening() {
    lowered::sensorbox(&reopen);
}

#[test]
fn fish_jar_is_editable_after_reopening() {
    lowered::fish_jar(&reopen);
}

#[test]
fn knob_is_editable_after_reopening() {
    lowered::knob(&reopen);
}

#[test]
fn labels_are_editable_after_reopening() {
    lowered::labels(&reopen);
}

/// The model with one piece of its text changed, as a reader finds it
fn tampered(bytes: &[u8], from: &str, to: &str) -> Result<(), String> {
    let mut files = zipped::unzipped(bytes);
    zipped::swap(&mut files, "model.json", from, to);
    zipped::relist(&mut files, "model.json");
    let read = open_project_bytes(&zipped::zipped(&files));
    read.map(drop).map_err(|own| format!("{own:?}"))
}

#[test]
fn malformed_inputs_drawings_and_arms_are_refused() {
    let (_, bytes) = saved(schema::tag());
    // a change to a reason harms nothing, so the archive itself is sound
    assert_eq!(tampered(&bytes, "the words fit", "the words fix"), Ok(()));
    let arms = r#""choice": "lettering",
        "selected": "Raised""#;
    for (from, to, why) in [
        (r#""text": "HELLO""#, r#""text": """#, "label"),
        (r#""text": "HELLO""#, r#""text": "HE\u200bLLO""#, "label"),
        (r#""text": "HELLO""#, r#""text": "HOLLOW""#, "words"),
        (r#""font": "00010000"#, r#""font": "0001000"#, "half a byte"),
        (r#""font": "00010000"#, r#""font": "0001000G"#, "digits"),
        (r#""font": "00010000"#, r#""font": "ffffffff"#, "font"),
        (r#""font": "00010000"#, r#""svg": "00010000"#, "font"),
        (r#""font": "font""#, r#""font": "label""#, "label"),
        (r#""font": "font""#, r#""font": "missing""#, "missing"),
        (r#""input": "label""#, r#""input": "size""#, "size"),
        (r#""bound": "height""#, r#""bound": "depth""#, "depth"),
        (r#""bound": "height""#, r#""bound": "top""#, "words_height"),
        ("104.10739891603589", "104.2", "words"),
        ("31.1572265625", "31.2", "words_width"),
        (
            arms,
            r#""choice": "lettering", "selected": "Engraved""#,
            "lettering",
        ),
        (arms, r#""choice": "label", "selected": "Raised""#, "label"),
    ] {
        let refused = tampered(&bytes, from, to).expect_err(to);
        assert!(refused.contains(why), "{from} to {to}: {refused}");
    }
}
