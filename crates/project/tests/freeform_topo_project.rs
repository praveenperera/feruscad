//! Free-form recipes, repairs and feature edits through a project file and back.
#[path = "../../files/tests/freeform_topo/mod.rs"]
mod freeform_topo;
#[path = "project/zipped.rs"]
mod zipped;
use feruscad_files::parametric::{Key, Outcome, ParametricModel, Rebuilt};
use feruscad_project::{
    FileName, NotPortable, Project, ProjectError, ProjectParts, Sources, open_project_bytes,
    save_project_bytes, with_portable_solids,
};
use freeform_topo::{cases, key, model, verify};
use serde_json::{Value, json};

fn made(model: ParametricModel) -> Result<Project, ProjectError> {
    let file: FileName = "model.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
        imports: Default::default(),
        metadata: Default::default(),
    })
}
/// The imported plate has exact round walls, of which a project without a STEP file keeps facets
fn project() -> Project {
    let (plain, lost) = with_portable_solids(&model()).unwrap();
    assert_eq!(lost, [key("import")]);
    made(plain).unwrap()
}
fn same_geometry(a: &Rebuilt, b: &Rebuilt) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (left, right) in a.parts().iter().zip(b.parts()) {
        let (a, b) = (left.single_body().unwrap(), right.single_body().unwrap());
        assert_eq!(a.solid.bounds(), b.solid.bounds(), "{}", left.name);
        assert!((a.solid.volume() - b.solid.volume()).abs() < 1e-8);
    }
}

#[test]
fn reopen_edit_and_rebuild_each_recipe() {
    let original = project();
    let bytes = save_project_bytes(&original).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let saved = opened.project;
    assert_eq!(saved.model().parts(), original.model().parts());
    assert_eq!(saved.model().transfers(), original.model().transfers());
    assert!(save_project_bytes(&saved).unwrap().bytes == bytes);

    let initial = saved.model().rebuild().unwrap();
    same_geometry(&initial, &original.model().rebuild().unwrap());
    let has_exact_walls = |name: &Key| *name != key("import");
    for (part, case) in initial.parts().iter().zip(cases()) {
        if has_exact_walls(&part.name) {
            verify(part, case.values[0]);
        }
    }
    let mut edited = saved.model().clone();
    let (changed, kept): (Vec<_>, Vec<_>) = cases()
        .into_iter()
        .enumerate()
        .partition(|(i, _)| i % 2 == 0);
    for (_, case) in &changed {
        let driver = (case.driver)(case.values[1]);
        edited = edited.with_parameter(&key(case.name), driver).unwrap();
    }
    let project = saved.with_model(edited, Default::default()).unwrap();
    let (checked, built, report) = project.rechecked_from(&initial).unwrap();
    let names: Vec<_> = changed.iter().map(|(_, case)| key(case.name)).collect();
    assert_eq!(report.rebuilt_parts, names);
    assert_eq!(report.reused_parts.len(), kept.len());
    for (i, case) in changed
        .iter()
        .filter(|(_, c)| has_exact_walls(&key(c.name)))
    {
        verify(&built.parts()[*i], case.values[1]);
    }
    let again = save_project_bytes(&checked).unwrap().bytes;
    let again = open_project_bytes(&again).unwrap().project;
    same_geometry(&built, &again.model().rebuild().unwrap());
}

#[test]
fn a_solid_that_is_more_than_its_triangles_needs_its_file() {
    let Err(ProjectError::NotPortable(why)) = made(model()) else {
        panic!("the round walls of the imported plate got lost in silence");
    };
    assert_eq!(
        why,
        NotPortable::Solid {
            part: key("import")
        }
    );
    let (plain, _) = with_portable_solids(&model()).unwrap();
    let notes = plain.transfers();
    assert!(notes.iter().any(|t| t.outcome == Outcome::Approximated));
}

#[test]
fn malformed_recipes_fail_during_load() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let index = |name: &str| cases().iter().position(|c| c.name == name).unwrap();
    let source = |name: &str, rest: &str| {
        let i = index(name);
        format!("/parts/{i}/recipe/source/freeform/{rest}")
    };
    let edit = |name: &str, rest: &str| {
        let i = index(name);
        format!("/parts/{i}/recipe/edits/0/1/freeform/{rest}")
    };
    let shape = "implicit/shape";
    let mut files = zipped::unzipped(&bytes);
    zipped::swap(&mut files, "model.json", "\"gyroid\"", "\"missing\"");
    zipped::relist(&mut files, "model.json");
    assert!(open_project_bytes(&zipped::zipped(&files)).is_err());

    let changes: [(String, Value); 11] = [
        (
            source("blend", &format!("{shape}/3/smooth_join/a")),
            json!(3),
        ),
        (source("blend", shape), json!([])),
        (
            source("skin", &format!("{shape}/0/block/width")),
            json!([{"value": {"amount": -1.0, "length": 1}}]),
        ),
        (source("sheet", "surface/surface/through/rows/1"), json!([])),
        (
            source("scan", "voxel_repair/input/triangles/triangles"),
            json!("7ff0000000000000".repeat(9)),
        ),
        (
            source("scan", "voxel_repair/input/triangles/triangles"),
            json!("00"),
        ),
        (source("bar", "trim_frame/bars"), json!([])),
        (source("twist", "shaped_extrude/eased"), json!("maybe")),
        (edit("thick", "feature/pick/listed/index"), json!(2)),
        (edit("thick", "feature/query/rules/0/any/of"), json!([])),
        (edit("bore", "feature/change"), json!({"resize": {}})),
    ];
    for (path, invalid) in changes {
        let mut files = zipped::unzipped(&bytes);
        let text = files.get_mut("model.json").unwrap();
        let mut json: Value = serde_json::from_slice(text).unwrap();
        *json.pointer_mut(&path).unwrap_or_else(|| panic!("{path}")) = invalid;
        *text = serde_json::to_vec(&json).unwrap();
        zipped::relist(&mut files, "model.json");
        let opened = open_project_bytes(&zipped::zipped(&files));
        assert!(opened.is_err(), "{path}");
    }
}
