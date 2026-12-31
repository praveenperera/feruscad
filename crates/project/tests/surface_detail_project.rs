//! Surface details in project files, and archives that somebody changed.
#[path = "../../files/tests/surface_detail/mod.rs"]
mod surface_detail;
#[path = "project/zipped.rs"]
mod zipped;

use feruscad_files::parametric::{
    AssemblyCheck, ModelParts, NozzleTest, ParametricModel, PlannedNozzle, PlannedRequirement,
    Purpose, Rebuilt, Reference, Status, Words,
};
use feruscad_kernel::{self as k, Solid, Tolerance, v2, v3};
use feruscad_project::{
    FileName, Project, ProjectParts, Sources, open_project_bytes, save_project_bytes,
};
use serde_json::{Value, json};
use surface_detail::{FONT, NAMES, key, letters, mm, model};

fn project() -> Project {
    project_of(model())
}

fn project_of(model: ParametricModel) -> Project {
    let file: FileName = "model.fcad".parse().unwrap();
    Project::new(ProjectParts {
        sources: Sources::new(file.clone(), [(file, vec![])]).unwrap(),
        model,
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

/// Saves the model and opens it again, which has to give the same model and the same bytes
fn reopened(model: ParametricModel) -> ParametricModel {
    let project = project_of(model);
    let bytes = save_project_bytes(&project).unwrap().bytes;
    let opened = open_project_bytes(&bytes).unwrap();
    assert!(opened.report.is_clean());
    let (own, old) = (opened.project.model(), project.model());
    assert_eq!(own.parts(), old.parts());
    assert_eq!(own.parameters(), old.parameters());
    let plans = |own: &ParametricModel| -> Vec<_> {
        own.requirements().map(|(own, _)| own.clone()).collect()
    };
    assert_eq!(plans(own), plans(old));
    assert!(save_project_bytes(&opened.project).unwrap().bytes == bytes);
    own.clone()
}

fn drawn(label: &str, size: f64) -> k::Drawing {
    let options = k::TextOptions {
        size,
        align: k::TextAlign::Center,
        ..Default::default()
    };
    let font = k::Font::parse(FONT).unwrap();
    font.draw(label, &options).unwrap()
}

/// The post with letters that stand 0.5 mm out of its round side
fn labelled_post(label: &str) -> Solid {
    let post = k::rod(k::ORIGIN, v3(0., 0., 20.), 10., Tolerance::STANDARD).unwrap();
    let post = post.named("stock").unwrap();
    let skin = post.skin_at(v3(10., 0., 10.), k::Direction::Z).unwrap();
    let drawing = drawn(label, 4.).centered(v2(1., -1.)).unwrap();
    post.raised(drawing.profiles(), &skin, 0.5, Tolerance::STANDARD)
        .unwrap()
}

#[test]
fn text_on_a_curved_skin_follows_its_input_after_reopening() {
    let volume = |model: &ParametricModel, label: &str| {
        let built = model.rebuild().unwrap();
        let own = &built
            .part(&key("letters"))
            .unwrap()
            .single_body()
            .unwrap()
            .solid;
        let wanted = labelled_post(label);
        assert!((own.volume() - wanted.volume()).abs() < 1e-7, "{label}");
        let (a, b) = (own.bounds(), wanted.bounds());
        assert!(a.low.distance_to(b.low) < 1e-8, "{label}");
        assert!(a.high.distance_to(b.high) < 1e-8, "{label}");
        own.volume()
    };
    let saved = reopened(model());
    let first = volume(&saved, "AB");
    let edited = reopened(saved.with_text(&key("words"), "HI").unwrap());
    let second = volume(&edited, "HI");
    assert!((first - second).abs() > 0.1, "{first} and {second}");
}

#[test]
fn a_nozzle_check_of_a_text_follows_its_input_after_reopening() {
    const SIZE: f64 = 5.;
    let words = Words::Input(Reference::new(&key("words")));
    let check = AssemblyCheck::Nozzle {
        nozzle: PlannedNozzle::standard(),
        test: NozzleTest::Drawing(letters(words, mm(SIZE))),
    };
    let plain = model();
    let parts = ModelParts {
        parameters: plain.parameters().clone(),
        parts: plain.parts().to_vec(),
        requirements: vec![PlannedRequirement {
            name: key("legible"),
            purpose: Purpose::Functional,
            reason: "the letters have to print".into(),
            check: check.into(),
        }],
        ..Default::default()
    };
    let saved = reopened(ParametricModel::new(key("design"), parts).unwrap());
    let holds = |model: &ParametricModel, label: &str| {
        let built = model.rebuild().unwrap();
        let status = built.model().status(&key("legible")).unwrap();
        let wanted = k::Nozzle::STANDARD.legibility(&drawn(label, SIZE)).unwrap();
        let wanted = wanted.strokes_hold && wanted.gaps_hold;
        assert_eq!(*status == Status::Measured, wanted, "{label}: {status:?}");
        assert_eq!(
            matches!(status, Status::Failed { .. }),
            !wanted,
            "{label}: {status:?}"
        );
        wanted
    };
    assert!(!holds(&saved, "AB"));
    let edited = reopened(saved.with_text(&key("words"), "HI").unwrap());
    assert!(holds(&edited, "HI"));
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

    let number = |amount: f64| json!([{"value": {"amount": amount}}]);
    let text = json!({"text": {
        "font": "font",
        "words": {"fixed": "A"},
        "size": [{"value": {"amount": 4.0, "length": 1}}],
        "align": "left",
    }});
    let nested = (0..40).fold(text, |own, _| json!({"centered": own}));
    for (part, field, bad, why) in [
        (0, "drawing", nested, "nests more than 32 steps"),
        (0, "drawing", json!({"text": {}}), "missing field `font`"),
        (
            0,
            "align",
            json!("justified"),
            "unknown variant `justified`",
        ),
        (0, "font", json!([1, 2, 3]), "expected a string"),
        (0, "font", json!("words"), "words: expected a font"),
        (0, "side", json!("sideways"), "unknown variant `sideways`"),
        (0, "reach", json!("half"), "unknown variant `half`"),
        (
            1,
            "of",
            json!({"feature": {"name": "edit_1"}}),
            "there is no edit_1",
        ),
        (
            1,
            "of",
            json!({"solid": {"solid": {"bar": {}}}}),
            "missing field `from`",
        ),
        (
            1,
            "combined/tools",
            json!([]),
            "a combined drawing needs at least one tool",
        ),
        (
            2,
            "stretch",
            number(0.5),
            "the stretch of a projection starts at 1",
        ),
        (3, "lean", json!({"diamond": null}), "expected a sequence"),
        (
            3,
            "grip/length",
            json!({"of_skin": {"share": number(1.)}}),
            "missing field `plus`",
        ),
        (
            4,
            "map",
            json!({"fixed": [[0.1, 0.2], [0.3]]}),
            "row 1 is not as long as the first one",
        ),
        (
            4,
            "map",
            json!({"fixed": [[0.1, 0.2], [0.3, 1.5]]}),
            "no height from 0 to 1",
        ),
        (
            4,
            "map",
            json!({"fixed": []}),
            "at least 2 rows of 2 numbers",
        ),
        (
            4,
            "most_triangles",
            number(-1.),
            "must be an integer in 1..",
        ),
        (5, "scale", json!("log"), "unknown variant `log`"),
        (5, "rows", json!([[]]), "at least 2 rows of 2 numbers"),
        (6, "hold", json!("glued"), "unknown variant `glued`"),
        (7, "piece", json!("both"), "unknown variant `both`"),
        (7, "place", json!({"on": {}}), "missing field `on`"),
    ] {
        let mut json = good.clone();
        let mut found = vec![];
        let name = field.rsplit('/').next().unwrap();
        places(&good["parts"][part], name, "", &mut found);
        let own = found
            .iter()
            .find(|path| path.ends_with(&format!("/{field}")));
        let own = own.unwrap_or_else(|| panic!("{} has no {field}", NAMES[part]));
        let path = format!("/parts/{part}{own}");
        *json.pointer_mut(&path).unwrap() = bad.clone();
        let told = load(&json).expect_err(&path).to_string();
        assert!(told.contains(why), "{path}: {bad}: {told}");
    }

    let mut found = vec![];
    places(&good["parts"][3], "pitch", "", &mut found);
    let path = format!("/parts/3{}", found[0].strip_suffix("/pitch").unwrap());
    let mut json = good.clone();
    json.pointer_mut(&path).unwrap()["twist"] = json!(1);
    let why = load(&json).unwrap_err().to_string();
    assert!(why.contains("twist"), "{why}");
}
