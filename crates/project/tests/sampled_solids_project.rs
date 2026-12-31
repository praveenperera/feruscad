//! Polyhedra, reliefs, voxels and shells in project files, and archives that no model fits.
#[path = "../../files/tests/sampled_solids/mod.rs"]
mod sampled_solids;
#[path = "project/zipped.rs"]
mod zipped;
use feruscad_files::parametric::{Formula, Rebuilt};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use sampled_solids::{key, model};

fn project() -> Project {
    let file: FileName = "model.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model: model(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}
fn same_geometry(a: &Rebuilt, b: &Rebuilt) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (left, right) in a.parts().iter().zip(b.parts()) {
        assert_eq!(left.name, right.name);
        let a = &left.single_body().unwrap().solid;
        let b = &right.single_body().unwrap().solid;
        assert_eq!(a.bounds(), b.bounds());
        assert!((a.volume() - b.volume()).abs() < 1e-8);
    }
}

#[test]
fn reopen_edit_and_recheck() {
    let original = project();
    let bytes = save_project_bytes(&original).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let saved = opened.project;
    assert_eq!(saved.model().parts(), original.model().parts());
    assert!(save_project_bytes(&saved).unwrap().bytes == bytes);
    let initial = saved.model().rebuild().unwrap();
    same_geometry(&initial, &original.model().rebuild().unwrap());
    let mut edited = saved.model().clone();
    let names = ["poly", "terrain", "join", "lattice", "shell", "carve"].map(key);
    for name in &names {
        edited = edited.with_parameter(name, Formula::mm(1.4)).unwrap();
    }
    let changed = saved.with_model(edited, Default::default()).unwrap();
    let (checked, built, report) = changed.rechecked_from(&initial).unwrap();
    assert_eq!(report.rebuilt_parts, names);
    assert_eq!(report.reused_parts.len(), 11);
    same_geometry(&built, &checked.model().rebuild().unwrap());
    for (a, b) in initial.parts().iter().zip(built.parts()) {
        if names.contains(&a.name) {
            assert!(
                (a.single_body().unwrap().solid.volume() - b.single_body().unwrap().solid.volume())
                    .abs()
                    > 1e-7
            );
        }
    }
}

#[test]
fn malformed_recipes_fail_during_load() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let mut files = zipped::unzipped(&bytes);
    zipped::swap(&mut files, "model.json", "\"gyroid\"", "\"missing\"");
    zipped::relist(&mut files, "model.json");
    assert!(open_project_bytes(&zipped::zipped(&files)).is_err());

    for (path, invalid, why) in [
        (
            "/parts/0/recipes/0/steps/first/polyhedron/faces/0/0",
            serde_json::json!(999),
            "invalid polyhedron faces",
        ),
        (
            "/parts/2/recipes/0/steps/first/relief/map/heights/1",
            serde_json::json!([]),
            "relief needs a rectangular grid",
        ),
        (
            "/parts/4/recipes/0/steps/first/voxel/sampling/across/cells",
            serde_json::json!([]),
            "a formula has a sign without what it goes with",
        ),
    ] {
        let mut files = zipped::unzipped(&bytes);
        let mut json: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
        *json.pointer_mut(path).unwrap() = invalid;
        files.insert("model.json".into(), serde_json::to_vec(&json).unwrap());
        zipped::relist(&mut files, "model.json");
        let opened = open_project_bytes(&zipped::zipped(&files));
        let told = opened.expect_err(path).to_string();
        assert!(told.contains(why), "{path}: {told}");
    }
}
