//! Reopen every advanced feature and compare edits with fresh kernel geometry.
#[path = "../../files/tests/ir_schema_advanced.rs"]
mod advanced;
use feruscad_files::parametric::ParametricModel;
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

fn reopen(model: ParametricModel) -> Project {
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
    assert!(back.report.is_clean());
    assert_eq!(project.model().parts(), back.project.model().parts());
    assert_eq!(
        project.model().parameters().formulas(),
        back.project.model().parameters().formulas()
    );
    assert!(save_project_bytes(&back.project).unwrap().bytes == bytes);
    back.project
}
#[test]
fn editable_after_reopen() {
    for case in advanced::cases() {
        let project = reopen(case.model());
        case.verify(project.model());
    }
    assert!(reopen(advanced::no_match()).model().rebuild().is_err());
}
