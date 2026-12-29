// The workspace project crate depends on the SDK for its tests. Exercise its
// actual disk and model codecs here without adding a package dependency.
#[path = "../../../project/src"]
#[allow(
    dead_code,
    unused_imports,
    unfulfilled_lint_expectations,
    reason = "the project library is a private module here, so its public exports and documentation lints differ"
)]
mod feruscad_project {
    pub(crate) mod archive;
    pub(crate) mod artifact;
    pub(crate) mod digest;
    pub(crate) mod disk;
    pub(crate) mod file_name;
    pub(crate) mod json;
    pub(crate) mod ledger;
    pub(crate) mod limits;
    pub(crate) mod manifest;
    pub(crate) mod model;
    pub(crate) mod open;
    pub(crate) mod project;
    pub(crate) mod report;
    pub(crate) mod save;
    pub(crate) mod verification;
}
// The project modules refer to each other through crate::.
use feruscad::ParametricModel;
use feruscad_project::disk::{open_project, save_project};
use feruscad_project::project::{Project, ProjectParts, Sources};
pub(crate) use feruscad_project::*;

pub(crate) fn reopen(model: &ParametricModel) -> ParametricModel {
    let entry = "main.fcad".parse().unwrap();
    let project = Project::new(ProjectParts {
        sources: Sources::new(entry, [("main.fcad".parse().unwrap(), b"// SDK".to_vec())]).unwrap(),
        model: model.clone(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.fcadproj");
    save_project(&project, &path).unwrap();
    let back = open_project(&path).unwrap().project;
    assert_eq!(model.parts(), back.model().parts());
    assert_eq!(model.parameters(), back.model().parameters());
    back.model().clone()
}
