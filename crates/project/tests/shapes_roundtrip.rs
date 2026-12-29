//! Editable free solids and operations in version-one project archives.

#[path = "../../files/tests/shapes/cases.rs"]
mod cases;
#[path = "project/zipped.rs"]
mod zipped;

use cases::*;
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};

fn project(case: &Case) -> Project {
    let file: FileName = "part.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model: case.initial(),
        imports: Default::default(),
        metadata: Default::default(),
    })
    .unwrap()
}

#[test]
fn reopen_edit_and_compare_to_fresh_kernel_builds() {
    for case in cases() {
        let original = project(&case);
        let bytes = save_project_bytes(&original).unwrap().bytes;
        let back = open_project_bytes(&bytes).unwrap();
        assert!(back.report.is_clean(), "{}", case.name);
        assert_eq!(original.model().parts(), back.project.model().parts());
        assert_eq!(
            original.model().parameters().formulas(),
            back.project.model().parameters().formulas()
        );
        assert!(save_project_bytes(&back.project).unwrap().bytes == bytes);
        let model = back.project.model();
        case.compare(model, case.values[0]);
        for value in &case.values[1..] {
            let edited = model
                .with_parameter(&key("size"), (case.unit)(*value))
                .unwrap();
            case.compare(&edited, *value);
        }
        if let Ok(invalid) = model.with_parameter(&key("size"), (case.unit)(case.invalid)) {
            assert!(invalid.rebuild().is_err(), "{}", case.name);
        }
    }
}

#[test]
fn relisting_tampered_model_text_does_not_make_it_valid() {
    for (name, from, to) in [
        ("cone", "\"bottom_radius\":", "\"other\":"),
        ("resize", "\"scale\":", "\"extra\": 42, \"scale\":"),
        (
            "shell",
            "\"open_faces\":",
            "\"open_faces\": [], \"open_faces\":",
        ),
        ("sphere", "\"center\":", "\"center\": [], \"bad\":"),
        ("torus", "\"minor_radius\":", "\"major_radius\":"),
    ] {
        let case = cases().into_iter().find(|case| case.name == name).unwrap();
        let mut files = zipped::unzipped(&save_project_bytes(&project(&case)).unwrap().bytes);
        zipped::swap(&mut files, "model.json", from, to);
        zipped::relist(&mut files, "model.json");
        assert!(
            open_project_bytes(&zipped::zipped(&files)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn hull_depth_is_bounded_before_recursing_into_operands() {
    use feruscad_project::{ModelReadError, OpenError};
    let sphere = cases().into_iter().find(|c| c.name == "sphere").unwrap();
    let mut files = zipped::unzipped(&save_project_bytes(&project(&sphere)).unwrap().bytes);
    let mut model: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let work = &mut model["parts"][0]["first"]["work"];
    let leaf = work.clone();
    for _ in 0..9 {
        *work = serde_json::json!({"shape":{"hull":[work.take(),leaf]}});
    }
    files.insert("model.json".into(), serde_json::to_vec(&model).unwrap());
    zipped::relist(&mut files, "model.json");
    assert!(matches!(
        open_project_bytes(&zipped::zipped(&files)),
        Err(OpenError::Model(ModelReadError::ToolNesting))
    ));
}
