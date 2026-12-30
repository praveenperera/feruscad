//! Surface details in project files, and archives that somebody changed.
#[path = "../../files/tests/surface_detail/mod.rs"]
mod surface_detail;
#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::Rebuilt;
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use serde_json::{Value, json};
use surface_detail::{NAMES, key, mm, model};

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

fn same(a: &Rebuilt, b: &Rebuilt) {
    assert_eq!(a.parts().len(), b.parts().len());
    for (left, right) in a.parts().iter().zip(b.parts()) {
        assert_eq!(left.name, right.name);
        let [a, b] = [left, right].map(|part| &part.single_body().unwrap().solid);
        assert!(a.volume() > 1.);
        assert_eq!(a.bounds(), b.bounds());
        assert!((a.volume() - b.volume()).abs() < 1e-8);
    }
}

#[test]
fn reopen_edit_and_rebuild() {
    let original = project();
    let bytes = save_project_bytes(&original).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let saved = opened.project;
    assert_eq!(saved.model().parts(), original.model().parts());
    assert!(save_project_bytes(&saved).unwrap().bytes == bytes);
    let initial = saved.model().rebuild().unwrap();
    same(&initial, &original.model().rebuild().unwrap());

    for names in [&NAMES[..], &["waves"], &["gap", "window"]] {
        let mut edited = saved.model().clone();
        let mut fresh = original.model().clone();
        for name in names {
            edited = edited.with_parameter(&key(name), mm(1.4)).unwrap();
            fresh = fresh.with_parameter(&key(name), mm(1.4)).unwrap();
        }
        let changed = saved
            .clone()
            .with_model(edited, Default::default())
            .unwrap();
        let (_, built, report) = changed.rechecked_from(&initial).unwrap();
        assert_eq!(report.rebuilt_parts.len(), names.len());
        assert_eq!(report.reused_parts.len(), NAMES.len() - names.len());
        same(&built, &fresh.rebuild().unwrap());
        for (now, old) in built.parts().iter().zip(initial.parts()) {
            let [now, before] = [now, old].map(|p| p.single_body().unwrap().solid.volume());
            let is_changed = (now - before).abs() > 1e-3;
            assert_eq!(is_changed, report.rebuilt_parts.contains(&old.name));
        }
    }
}

/// The places in the text where the value has this field
fn places(value: &Value, field: &str, path: &str, found: &mut Vec<String>) {
    let mut each = |name: &str, own: &Value| {
        let path = format!("{path}/{name}");
        if name == field {
            found.push(path.clone());
        }
        places(own, field, &path, found);
    };
    match value {
        Value::Object(fields) => fields.iter().for_each(|(name, own)| each(name, own)),
        Value::Array(all) => {
            let all = all.iter().enumerate();
            all.for_each(|(i, own)| each(&i.to_string(), own));
        }
        _ => (),
    }
}

#[test]
fn malformed_details_fail_during_load() {
    let bytes = save_project_bytes(&project()).unwrap().bytes;
    let load = |json: &Value| {
        let mut files = zipped::unzipped(&bytes);
        files.insert("model.json".into(), serde_json::to_vec(json).unwrap());
        zipped::relist(&mut files, "model.json");
        open_project_bytes(&zipped::zipped(&files))
    };
    let good: Value = serde_json::from_slice(&zipped::unzipped(&bytes)["model.json"]).unwrap();
    assert!(load(&good).unwrap().report.is_clean());

    let mut files = zipped::unzipped(&bytes);
    zipped::swap(
        &mut files,
        "model.json",
        "\"centered\"",
        "\"in_the_middle\"",
    );
    zipped::relist(&mut files, "model.json");
    assert!(open_project_bytes(&zipped::zipped(&files)).is_err());

    let nested = (0..40).fold(json!({"moved": 1}), |own, _| json!({ "centered": own }));
    for (part, field, bad) in [
        (0, "drawing", nested),
        (0, "drawing", json!({"letters": {}})),
        (0, "align", json!("justified")),
        (0, "font", json!([1, 2, 3])),
        (0, "side", json!("sideways")),
        (0, "reach", json!("half")),
        (1, "of", json!({"feature": "edit_1"})),
        (1, "of", json!({"solid": {"bar": {}}})),
        (1, "drawings", json!([])),
        (2, "stretch", json!(0.5)),
        (3, "lean", json!({"diamond": null})),
        (3, "length", json!({"of_skin": {"share": 1}})),
        (4, "map", json!({"fixed": [[0.1, 0.2], [0.3]]})),
        (4, "map", json!({"fixed": [[0.1, 0.2], [0.3, 1.5]]})),
        (4, "map", json!({"fixed": []})),
        (4, "most_triangles", json!(-1)),
        (5, "scale", json!("log")),
        (5, "rows", json!([[]])),
        (6, "hold", json!("glued")),
        (7, "piece", json!("both")),
        (7, "place", json!({"on": {}})),
    ] {
        let mut json = good.clone();
        let mut found = vec![];
        places(&good["parts"][part], field, "", &mut found);
        assert!(!found.is_empty(), "{} has no {field}", NAMES[part]);
        let path = format!("/parts/{part}{}", found[0]);
        *json.pointer_mut(&path).unwrap() = bad.clone();
        assert!(load(&json).is_err(), "{path}: {bad}");
    }

    let mut found = vec![];
    places(&good["parts"][3], "pitch", "", &mut found);
    let path = format!("/parts/3{}", found[0].strip_suffix("/pitch").unwrap());
    let mut json = good.clone();
    json.pointer_mut(&path).unwrap()["twist"] = json!(1);
    let why = load(&json).unwrap_err().to_string();
    assert!(why.contains("twist"), "{why}");
}
