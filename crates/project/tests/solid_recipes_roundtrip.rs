//! Reopen every kind of solid recipe and compare edits with fresh kernel geometry.
#[path = "../../files/tests/ir_schema_solid_recipes.rs"]
mod solid_recipes;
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
    solid_recipes::cases(|m| reopen(m).model().clone());
    solid_recipes::printer(|m| reopen(m).model().clone());
    solid_recipes::worm_edits(|m| reopen(m).model().clone());
}

#[path = "project/zipped.rs"]
mod zipped;

#[test]
fn rejects_invalid_rules_and_features_after_relisting() {
    solid_recipes::printer(|model| {
        let project = reopen(model);
        let bytes = save_project_bytes(&project).unwrap().bytes;
        for (from, to) in [
            ("\"nozzle\":", "\"nozzle\": 0, \"unknown\":"),
            ("\"fit\": \"sliding\"", "\"fit\": \"missing\""),
            ("\"radius\":", "\"unknown\":"),
            (
                "\"hole_compensation\":",
                "\"hole_compensation\": -4, \"hole_compensation\":",
            ),
        ] {
            let mut files = zipped::unzipped(&bytes);
            zipped::swap(&mut files, "model.json", from, to);
            zipped::relist(&mut files, "model.json");
            assert!(
                open_project_bytes(&zipped::zipped(&files)).is_err(),
                "{from}"
            );
        }
        project.model().clone()
    });
}
