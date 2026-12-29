//! Reopen authored choices and verify subsequent edits against independent dimensions.
#[path = "../../files/tests/ir_schema_choices_print.rs"]
mod choices_print;
use feruscad_files::parametric::ParametricModel;
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

fn reopen(model: ParametricModel) -> Project {
    let stale: std::collections::BTreeSet<_> = model
        .requirements()
        .filter(|(_, s)| matches!(s, feruscad_files::parametric::Status::Invalidated { .. }))
        .map(|(r, _)| r.name.clone())
        .collect();
    let file: FileName = "part.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let bytes = save_project_bytes(&project).unwrap().bytes;
    let back = open_project_bytes(&bytes).unwrap();
    assert_eq!(
        back.report.is_clean(),
        stale.is_empty(),
        "{:?}",
        back.report
    );
    assert_eq!(
        back.report
            .invalidated()
            .flat_map(|v| v.requirements.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>(),
        stale
    );
    assert_eq!(project.model().parts(), back.project.model().parts());
    assert_eq!(
        project.model().parameters(),
        back.project.model().parameters()
    );
    assert!(save_project_bytes(&back.project).unwrap().bytes == bytes);
    back.project
}
#[test]
fn editable_after_reopen() {
    choices_print::battery(|m| reopen(m).model().clone());
    choices_print::starter(|m| reopen(m).model().clone());
}

#[path = "project/zipped.rs"]
mod zipped;

#[test]
fn inconsistent_choices_and_bad_plate_are_rejected() {
    let p = reopen(choices_print::tray());
    let bytes = save_project_bytes(&p).unwrap().bytes;
    for (from, to) in [
        (r#""selected": "AA""#, r#""selected": "unknown""#),
        (r#""selected": "AA""#, r#""selected": "AAA""#),
        (r#""plate": 2"#, r#""plate": 0"#),
    ] {
        let mut files = zipped::unzipped(&bytes);
        zipped::swap(&mut files, "model.json", from, to);
        zipped::relist(&mut files, "model.json");
        assert!(open_project_bytes(&zipped::zipped(&files)).is_err());
    }
}
