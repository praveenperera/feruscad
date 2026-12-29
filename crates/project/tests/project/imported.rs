//! Parts that start from a finished solid of another program

use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    Depth, FirstFeature, FirstWork, Formula, IntentKind, Key, ModelParts, Outcome, Parameters,
    ParametricModel, PlannedFeature, PlannedPart, PlannedPlane, StepOrigin, Support, Work,
};
use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema, read_step, write_step,
};
use feruscad_kernel::{
    BoxPosition, FaceName, ORIGIN, Placement, PlaneName, RoundOptions, Solid, Tolerance, block,
    cylinder, v3,
};
use feruscad_project::{
    Facets, ImportedFile, NotPortable, OpenError, Project, ProjectError, ProjectParts,
    open_project_bytes, save_project_bytes, with_portable_solids,
};

use crate::bracket::{SOURCE, circle, file, key, of, sources};
use crate::zipped::{unzipped, zipped};

/// A plate with a hole. Its faces have names, and the hole has an exact round face
fn drilled() -> Solid {
    let plate = block(v3(40.0, 30.0, 8.0), BoxPosition::Corner(ORIGIN)).unwrap();
    let options = RoundOptions {
        at: v3(8.0, 8.0, -1.0),
        ..RoundOptions::default()
    };
    let rod = cylinder(3.0, 10.0, options).unwrap();
    let plate = plate.named("stock").unwrap();
    plate.cut(&rod.named("bolt").unwrap()).unwrap()
}

/// A bought part with one more hole, whose place a parameter gives
fn changed(solid: Solid, on: Support) -> ParametricModel {
    let pocket = Work::Pocket {
        on,
        sketch: circle(Formula::mm(15.0), of("x"), Formula::mm(2.5)),
        depth: Depth::Through,
    };
    let part = PlannedPart::single(
        key("plate"),
        FirstFeature {
            name: key("bought"),
            work: FirstWork::Imported(Arc::new(solid)),
        },
        vec![PlannedFeature {
            name: key("hole"),
            work: pocket,
            origin: StepOrigin::Authored,
        }],
    );
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("x"), Formula::mm(25.0))]).unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    ParametricModel::new(key("changed"), own).unwrap()
}

fn project(
    model: ParametricModel,
    imports: BTreeMap<Key, ImportedFile>,
) -> Result<Project, ProjectError> {
    Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports,
        metadata: BTreeMap::new(),
    })
}

fn first_solid(model: &ParametricModel) -> &Solid {
    match &model.parts()[0].single_body().unwrap().first.work {
        FirstWork::Imported(solid) => solid,
        FirstWork::Pad { .. } => panic!("a sketch"),
    }
}

fn step_of(solid: &Solid) -> Vec<u8> {
    let painted = solid.painted();
    let part = StepPart {
        name: "plate".parse().unwrap(),
        shape: &painted,
        places: vec![Placement::STILL],
    };
    let group = StepGroup {
        name: "plate".parse().unwrap(),
        children: vec![StepChild::Part(part)],
    };
    let made = write_step(&group, RoundFaces::default(), StepSchema::Ap242);
    made.unwrap().text().into()
}

#[test]
fn a_solid_from_a_step_file_comes_back_exactly_from_that_file() {
    let bytes = step_of(&drilled());
    let facets = Facets::Custom {
        chord: 0.05,
        degrees: 12.0,
    };
    let tolerance = Tolerance::new(0.05, 12.0).unwrap();
    let read = read_step(&bytes, tolerance).unwrap();
    let solid = read.bodies[0].shape.as_ref().unwrap().painted.solid();
    let model = changed(
        solid.clone(),
        Support::Plane(PlannedPlane::canonical(PlaneName::Yx)),
    );
    // its triangles alone would lose the exact round face of the hole
    let lost = project(model.clone(), BTreeMap::new()).unwrap_err();
    let part = key("plate");
    let wanted = NotPortable::Solid { part: part.clone() };
    assert_eq!(lost, ProjectError::NotPortable(wanted));

    let import = |facets| ImportedFile {
        name: file("bought.step"),
        contents: bytes.clone().into(),
        body: 0,
        facets,
    };
    let other = BTreeMap::from([(part.clone(), import(Facets::Standard))]);
    let other = project(model.clone(), other).unwrap_err().to_string();
    assert!(
        other.contains("does not give the imported solid"),
        "{other}"
    );

    let imports = BTreeMap::from([(part.clone(), import(facets))]);
    let own = project(model.clone(), imports).unwrap();
    let saved = save_project_bytes(&own).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert!(back.report.is_clean());
    let found = first_solid(back.project.model());
    assert_eq!(format!("{found:?}"), format!("{solid:?}"));
    assert_eq!(back.project.model().transfers(), model.transfers());
    assert!(save_project_bytes(&back.project).unwrap().bytes == saved.bytes);

    // the file stays with the part while other things change
    let moved = back.project.model();
    let moved = moved.with_parameter(&key("x"), Formula::mm(27.0)).unwrap();
    let moved = back.project.with_model(moved, BTreeMap::new()).unwrap();
    assert!(moved.imports().contains_key(&part));
}

#[test]
fn a_solid_without_a_file_keeps_its_triangles_and_names_and_tells_what_it_lost() {
    let on = Support::Face(FaceName::feature("bolt"));
    let model = changed(drilled(), on);
    let (plain, lost) = with_portable_solids(&model).unwrap();
    assert_eq!(lost, [key("plate")]);
    let (same, lost) = with_portable_solids(&plain).unwrap();
    assert_eq!((lost.len(), same.transfers().len()), (0, 5));

    let saved = save_project_bytes(&project(plain, BTreeMap::new()).unwrap()).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    let solid = first_solid(back.project.model());
    assert_eq!(
        solid.places().collect::<Vec<_>>(),
        drilled().places().collect::<Vec<_>>()
    );
    let names: Vec<_> = solid.face_names().iter().map(ToString::to_string).collect();
    assert_eq!(names, ["bolt", "stock"]);
    let told = back.project.model().transfers();
    let geometry = told.iter().find(|own| own.what == IntentKind::Geometry);
    assert_eq!(geometry.unwrap().outcome, Outcome::Approximated);
    assert!(save_project_bytes(&back.project).unwrap().bytes == saved.bytes);
}

#[test]
fn a_changed_solid_gives_no_design() {
    let plain = drilled().to_mesh().to_solid().unwrap();
    let model = changed(
        plain,
        Support::Plane(PlannedPlane::canonical(PlaneName::Yx)),
    );
    let own = project(model, BTreeMap::new()).unwrap();
    let mut files = unzipped(&save_project_bytes(&own).unwrap().bytes);
    let name = files.keys().find(|own| own.starts_with("solids/"));
    let name = name.unwrap().clone();
    let last = files.get_mut(&name).unwrap().last_mut().unwrap();
    *last ^= 1;
    let altered = open_project_bytes(&zipped(&files)).unwrap_err();
    assert!(
        altered
            .to_string()
            .contains("not the one that the model was made with"),
        "{altered}"
    );
    files.remove(&name);
    let missing = open_project_bytes(&zipped(&files));
    assert!(matches!(missing, Err(OpenError::Missing(own)) if own == name));
}

#[test]
fn portable_imported_solid_preserves_face_parts_for_subsequent_edits() {
    use feruscad_files::parametric::EdgeName;

    let solid = block(v3(20.0, 20.0, 20.0), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .named("a")
        .unwrap();
    let round = PlannedFeature {
        name: key("round"),
        origin: StepOrigin::Authored,
        work: Work::Round {
            edges: vec![EdgeName([
                FaceName::feature("a").end(),
                FaceName::feature("a").side(1, 4),
            ])],
            radius: Formula::mm(2.0),
        },
    };
    let model = ParametricModel::new(
        key("rounded"),
        ModelParts {
            parts: vec![PlannedPart::single(
                key("p"),
                FirstFeature {
                    name: key("stock"),
                    work: FirstWork::Imported(Arc::new(solid)),
                },
                vec![round],
            )],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let before_vol = model.rebuild().unwrap().parts()[0].volume();

    let (portable, lost) = with_portable_solids(&model).unwrap();
    assert_eq!(lost, [key("p")]);
    let saved = save_project_bytes(&project(portable, BTreeMap::new()).unwrap()).unwrap();
    let back = open_project_bytes(&saved.bytes).unwrap();
    assert!(back.report.is_clean());
    let after_vol = back.project.model().rebuild().unwrap().parts()[0].volume();
    assert!(
        (after_vol - before_vol).abs() < 1e-6,
        "volume drifted: before={before_vol}, after={after_vol}"
    );
}

#[test]
fn imported_solids_on_distinctly_named_and_multibody_parts_roundtrip() {
    use feruscad_files::parametric::PlannedBody;

    let left_raw = block(v3(20.0, 10.0, 6.0), BoxPosition::Corner(ORIGIN))
        .unwrap()
        .named("left_stock")
        .unwrap();
    let right_raw = block(v3(14.0, 12.0, 8.0), BoxPosition::Corner(v3(30.0, 0.0, 0.0)))
        .unwrap()
        .named("right_stock")
        .unwrap();

    // case 1: single-body part whose body name differs from its part name
    let renamed_part = PlannedPart::from_body(
        key("housing"),
        PlannedBody {
            name: key("shell"),
            first: FirstFeature {
                name: key("bought"),
                work: FirstWork::Imported(Arc::new(drilled())),
            },
            then: Vec::new(),
        },
    );
    let renamed_model = ParametricModel::new(
        key("renamed_import"),
        ModelParts {
            parts: vec![renamed_part],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let (portable_renamed, lost_renamed) = with_portable_solids(&renamed_model).unwrap();
    assert_eq!(lost_renamed, [key("housing")]);
    let saved_renamed =
        save_project_bytes(&project(portable_renamed, BTreeMap::new()).unwrap()).unwrap();
    let reopened_renamed = open_project_bytes(&saved_renamed.bytes).unwrap();
    assert!(reopened_renamed.report.is_clean());
    let body = reopened_renamed.project.model().parts()[0]
        .single_body()
        .unwrap();
    assert_eq!(body.name, key("shell"));
    let FirstWork::Imported(shell_solid) = &body.first.work else {
        panic!("expected imported body");
    };
    assert_eq!(
        shell_solid.places().collect::<Vec<_>>(),
        drilled().places().collect::<Vec<_>>()
    );
    assert_eq!(
        save_project_bytes(&reopened_renamed.project).unwrap().bytes,
        saved_renamed.bytes
    );

    // case 2: multi-body part with two triangle-only imported bodies
    let multi_part = PlannedPart::new_bodies(
        key("pair"),
        vec![
            PlannedBody {
                name: key("left"),
                first: FirstFeature {
                    name: key("bought_l"),
                    work: FirstWork::Imported(Arc::new(left_raw.clone())),
                },
                then: Vec::new(),
            },
            PlannedBody {
                name: key("right"),
                first: FirstFeature {
                    name: key("bought_r"),
                    work: FirstWork::Imported(Arc::new(right_raw.clone())),
                },
                then: Vec::new(),
            },
        ],
    )
    .unwrap();
    let multi_model = ParametricModel::new(
        key("multi_import"),
        ModelParts {
            parts: vec![multi_part],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let (portable_multi, lost_multi) = with_portable_solids(&multi_model).unwrap();
    assert_eq!(lost_multi, [key("pair")]);
    let approximated_notes = portable_multi
        .transfers()
        .into_iter()
        .filter(|own| own.what == IntentKind::Geometry && own.outcome == Outcome::Approximated)
        .count();
    assert_eq!(approximated_notes, 2);

    let saved_multi =
        save_project_bytes(&project(portable_multi, BTreeMap::new()).unwrap()).unwrap();
    let reopened_multi = open_project_bytes(&saved_multi.bytes).unwrap();
    assert!(reopened_multi.report.is_clean());
    let bodies: Vec<_> = reopened_multi.project.model().parts()[0].bodies().collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0].name, key("left"));
    assert_eq!(bodies[1].name, key("right"));
    let FirstWork::Imported(left_back) = &bodies[0].first.work else {
        panic!("expected left imported body");
    };
    let FirstWork::Imported(right_back) = &bodies[1].first.work else {
        panic!("expected right imported body");
    };
    assert_eq!(
        left_back.places().collect::<Vec<_>>(),
        left_raw.places().collect::<Vec<_>>()
    );
    assert_eq!(
        right_back.places().collect::<Vec<_>>(),
        right_raw.places().collect::<Vec<_>>()
    );
    assert_eq!(
        save_project_bytes(&reopened_multi.project).unwrap().bytes,
        saved_multi.bytes
    );
}

#[test]
fn multibody_step_imports_survive_open_recheck_and_save() {
    use feruscad_files::parametric::PlannedBody;
    use feruscad_project::Digest;

    let left_step = step_of(&drilled());
    let right_solid_src = block(v3(18.0, 14.0, 6.0), BoxPosition::Corner(v3(50.0, 0.0, 0.0)))
        .unwrap()
        .named("right_stock")
        .unwrap();
    let right_step = step_of(&right_solid_src);

    let left_sha = Digest::of(&left_step).to_string();
    let right_sha = Digest::of(&right_step).to_string();

    // Start from a clean archive layout, then rewrite model.json + manifest.json so pair/left uses
    // imports/left.step and pair/right uses imports/right.step.
    let tolerance = Tolerance::new(0.05, 12.0).unwrap();
    let left_read = read_step(&left_step, tolerance).unwrap().bodies[0]
        .shape
        .as_ref()
        .unwrap()
        .painted
        .solid()
        .clone();
    let right_read = read_step(&right_step, tolerance).unwrap().bodies[0]
        .shape
        .as_ref()
        .unwrap()
        .painted
        .solid()
        .clone();

    let pair = PlannedPart::new_bodies(
        key("pair"),
        vec![
            PlannedBody {
                name: key("left"),
                first: FirstFeature {
                    name: key("bought_l"),
                    work: FirstWork::Imported(Arc::new(left_read.clone())),
                },
                then: Vec::new(),
            },
            PlannedBody {
                name: key("right"),
                first: FirstFeature {
                    name: key("bought_r"),
                    work: FirstWork::Imported(Arc::new(right_read.clone())),
                },
                then: Vec::new(),
            },
        ],
    )
    .unwrap();
    let base_model = ParametricModel::new(
        key("pair_steps"),
        ModelParts {
            parts: vec![pair],
            ..ModelParts::default()
        },
    )
    .unwrap();
    let (portable_base, _) = with_portable_solids(&base_model).unwrap();
    let seed = save_project_bytes(&project(portable_base, BTreeMap::new()).unwrap()).unwrap();
    let mut files = unzipped(&seed.bytes);
    files.retain(|path, _| !path.starts_with("solids/"));
    files.insert("imports/left.step".into(), left_step.clone());
    files.insert("imports/right.step".into(), right_step.clone());

    let mut model_json: serde_json::Value = serde_json::from_slice(&files["model.json"]).unwrap();
    let bodies = model_json["parts"][0]["bodies"].as_array_mut().unwrap();
    bodies[0]["first"]["work"] = serde_json::json!({
        "imported": {
            "sha256": left_sha,
            "reader": {
                "step": {
                    "file": "left.step",
                    "body": 0,
                    "facets": { "custom": { "chord": 0.05, "degrees": 12.0 } }
                }
            }
        }
    });
    bodies[1]["first"]["work"] = serde_json::json!({
        "imported": {
            "sha256": right_sha,
            "reader": {
                "step": {
                    "file": "right.step",
                    "body": 0,
                    "facets": { "custom": { "chord": 0.05, "degrees": 12.0 } }
                }
            }
        }
    });
    let new_model_bytes = serde_json::to_vec_pretty(&model_json).unwrap();
    let new_model_sha = Digest::of(&new_model_bytes).to_string();
    files.insert("model.json".into(), new_model_bytes);

    let mut manifest: serde_json::Value = serde_json::from_slice(&files["manifest.json"]).unwrap();
    let entries = manifest["members"].as_array_mut().unwrap();
    entries.retain(|e| !e["path"].as_str().unwrap_or("").starts_with("solids/"));
    for entry in entries.iter_mut() {
        if entry["path"] == "model.json" {
            entry["sha256"] = serde_json::Value::String(new_model_sha.clone());
            entry["bytes"] = serde_json::Value::from(files["model.json"].len() as u64);
        }
    }
    entries.push(serde_json::json!({
        "path": "imports/left.step",
        "role": "import",
        "sha256": left_sha,
        "bytes": left_step.len() as u64
    }));
    entries.push(serde_json::json!({
        "path": "imports/right.step",
        "role": "import",
        "sha256": right_sha,
        "bytes": right_step.len() as u64
    }));
    files.insert(
        "manifest.json".into(),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    );

    let opened = open_project_bytes(&zipped(&files)).unwrap();
    assert!(opened.report.is_clean());
    let saved_again = save_project_bytes(&opened.project).unwrap();
    let saved_files = unzipped(&saved_again.bytes);
    assert!(saved_files.contains_key("imports/left.step"));
    assert!(saved_files.contains_key("imports/right.step"));

    let reopened = open_project_bytes(&saved_again.bytes).unwrap();
    assert!(reopened.report.is_clean());
    let bodies: Vec<_> = reopened.project.model().parts()[0].bodies().collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0].name, key("left"));
    assert_eq!(bodies[1].name, key("right"));

    let rechecked = reopened.project.rechecked().unwrap();
    let saved_rechecked = save_project_bytes(&rechecked).unwrap();
    let rechecked_files = unzipped(&saved_rechecked.bytes);
    assert!(rechecked_files.contains_key("imports/left.step"));
    assert!(rechecked_files.contains_key("imports/right.step"));
    let reopened_rechecked = open_project_bytes(&saved_rechecked.bytes).unwrap();
    assert!(reopened_rechecked.report.is_clean());
}
