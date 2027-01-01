//! Ids and references to faces that mean the same thing after a project was saved and opened

use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::{
    BodyId, Check, Depth, EdgeRef, FaceRef, FeatureId, FirstFeature, FirstWork, Formula,
    IdTableError, IntentKind, ItemId, LostReason, ModelError, ModelParts, Origin, Outcome,
    ParametricModel, PlannedBody, PlannedEdgeFilter, PlannedFeature, PlannedPart, PlannedPlane,
    StepOrigin, Support, TopoResolution, Transfer, Work, capture_edge_ref, capture_face_ref,
    resolve_edge_ref, resolve_face_ref,
};
use feruscad_files::{
    RoundFaces, StepChild, StepGroup, StepPart, StepSchema, read_step, write_step,
};
use feruscad_kernel::{
    BoxPosition, FaceName, ORIGIN, Placement, RoundOptions, Solid, Tolerance, block, cylinder, v3,
};
use feruscad_project::{
    Facets, ImportedFile, ItemName, MetadataKind, ModelReadError, OpenError, Project, ProjectParts,
    open_project, open_project_bytes, save_project, save_project_bytes, with_portable_solids,
};
use serde_json::{Value, json};

use bracket::{SOURCE, bracket, circle, file, key, note, of, sources, whole};

#[path = "project/bracket.rs"]
mod bracket;
#[path = "project/zipped.rs"]
#[expect(dead_code, reason = "other tests need the rest")]
mod zipped;

fn project(model: ParametricModel) -> Project {
    Project::new(ProjectParts {
        sources: sources(SOURCE),
        model,
        imports: BTreeMap::new(),
        metadata: BTreeMap::new(),
    })
    .unwrap()
}

/// The project after it was saved and opened, which saves to the same bytes again
fn reopen(own: &Project) -> Project {
    let saved = save_project_bytes(own).unwrap().bytes;
    let back = open_project_bytes(&saved).unwrap();
    let report = &back.report;
    assert!(report.altered.is_empty() && report.unlisted.is_empty());
    assert!(report.unplaced_notes.is_empty());
    assert!(save_project_bytes(&back.project).unwrap().bytes == saved);
    let (a, b) = (own.model(), back.project.model());
    assert_eq!(a.ids_snapshot(), b.ids_snapshot());
    assert_eq!(a.transfers(), b.transfers());
    back.project
}

fn with_model(own: Project, model: ParametricModel) -> Project {
    own.with_model(model, BTreeMap::new()).unwrap()
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn feature(own: &Project, step: &str) -> FeatureId {
    let plate = key("plate");
    own.model().feature_id(&plate, &plate, &key(step)).unwrap()
}

fn drill(name: &str) -> PlannedFeature {
    drill_at(name, 8.0)
}

fn drill_at(name: &str, x: f64) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Pocket {
            on: Support::Face(face("base").end()),
            sketch: circle(Formula::mm(x), Formula::mm(8.0), Formula::mm(2.0)),
            depth: Depth::Through,
        },
        origin: StepOrigin::Authored,
    }
}

/// The plate and the pin as they get built, without the notes and answers about them
fn solid(model: &ParametricModel, part: &str) -> Arc<Solid> {
    let built = model.rebuild().unwrap();
    let part = built.part(&key(part)).unwrap();
    part.single_body().unwrap().solid.clone()
}

/// The JSON of the model in an archive after a change, with a list of files that fits it
fn altered(own: &Project, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut files = zipped::unzipped(&save_project_bytes(own).unwrap().bytes);
    let mut model: Value = serde_json::from_slice(&files["model.json"]).unwrap();
    change(&mut model);
    let mut text = serde_json::to_vec_pretty(&model).unwrap();
    text.push(b'\n');
    files.insert("model.json".into(), text);
    zipped::relist(&mut files, "model.json");
    zipped::zipped(&files)
}

#[test]
fn every_kind_of_id_and_every_note_comes_back_again_and_again() {
    let mut model = bracket();
    let plate = key("plate");
    // numbers that no new model would give out
    model = model
        .with_feature(&plate, drill("extra"))
        .and_then(|own| own.without_feature(&plate, &key("extra")))
        .and_then(|own| own.with_feature(&plate, drill("extra")))
        .unwrap();
    let hole = key("hole");
    let items = [
        ItemId::Param(model.param_id(&key("bore")).unwrap()),
        ItemId::Part(model.part_id(&plate).unwrap()),
        ItemId::Body(model.body_id(&plate, &plate).unwrap()),
        ItemId::Feature(model.feature_id(&plate, &plate, &key("extra")).unwrap()),
        ItemId::Sketch(model.sketch_id(&plate, &plate, &hole).unwrap()),
        ItemId::Occurrence(model.occurrence_id(&key("left_pin")).unwrap()),
        ItemId::Mate(model.mate_id(&key("on_top")).unwrap()),
        ItemId::Requirement(model.requirement_id(&key("thin_enough")).unwrap()),
        ItemId::Output(model.output_id(&key("freecad")).unwrap()),
    ];
    for of in items {
        let note = Transfer {
            what: IntentKind::Features,
            of,
            origin: Origin::Inferred,
            outcome: Outcome::Approximated,
            why: format!("about {of}"),
        };
        model = model.with_note(note).unwrap();
    }
    let ids = model.ids_snapshot();
    let fresh = ParametricModel::new(
        key("bracket"),
        ModelParts {
            parameters: model.parameters().clone(),
            parts: model.parts().to_vec(),
            ..ModelParts::default()
        },
    );
    assert_ne!(fresh.unwrap().ids_snapshot().features, ids.features);
    let names = items.map(|own| model.name_of(own).unwrap());
    let notes = model.transfers();
    assert!(notes.len() > items.len());
    let mut own = project(model);
    for _ in 0..3 {
        own = reopen(&own);
        assert_eq!(own.model().ids_snapshot(), ids);
        assert_eq!(items.map(|id| own.model().name_of(id).unwrap()), names);
        assert_eq!(own.model().transfers(), notes);
    }
    // the part and its body are two things, also in the words of the archive
    let name = ItemName::Component(plate.clone());
    assert_eq!(name.id_in(own.model()), Some(items[1]));
    assert_eq!(ItemName::Part(plate).id_in(own.model()), Some(items[2]));
}

#[test]
fn a_project_on_disk_keeps_its_ids_and_its_references() {
    let model = bracket();
    let plate = key("plate");
    let top = face("base").end();
    let built = solid(&model, "plate");
    let reference = capture_face_ref(&model, &plate, &plate, &top, Some(&built)).unwrap();
    let text = serde_json::to_string(&reference).unwrap();
    let name = file("picked.json");
    let own = project(model)
        .with_metadata(name.clone(), note(MetadataKind::Note, &text))
        .unwrap();
    let folder = std::env::temp_dir().join(format!("feruscad-ids-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("bracket.fcadproj");
    save_project(&own, &path).unwrap();
    let back = open_project(&path);
    std::fs::remove_dir_all(&folder).unwrap();
    let back = back.unwrap().project;
    assert_eq!(back.model().ids_snapshot(), own.model().ids_snapshot());
    let kept = back.metadata()[&name].contents.bytes();
    let kept: FaceRef = serde_json::from_slice(kept).unwrap();
    assert_eq!(kept, reference);
    let found = resolve_face_ref(back.model(), &built, &kept);
    assert!(matches!(found, TopoResolution::Exact(own) if own.name == top));
}

#[test]
fn undo_reserves_the_id_of_the_discarded_hole() {
    let plate = key("plate");
    let before = bracket();
    let drilled = before.with_feature(&plate, drill("extra")).unwrap();
    let own = with_model(project(before.clone()), drilled);
    let old = feature(&own, "extra");
    let wall = face("extra").side(0, 1);
    let built = solid(own.model(), "plate");
    let saved = capture_face_ref(own.model(), &plate, &plate, &wall, Some(&built)).unwrap();
    let own = reopen(&with_model(own, before));
    let edited = own
        .model()
        .with_feature(&plate, drill_at("other", 18.0))
        .unwrap();
    let own = with_model(own, edited);
    assert_ne!(feature(&own, "other"), old);
    let found = resolve_face_ref(own.model(), &solid(own.model(), "plate"), &saved);
    assert!(matches!(found, TopoResolution::Lost { .. }));
}

#[test]
fn recreating_a_hole_under_the_same_name_in_one_replacement_loses_the_old_face() {
    let plate = key("plate");
    let own = project(bracket().with_feature(&plate, drill("extra")).unwrap());
    let old = feature(&own, "extra");
    let wall = face("extra").side(0, 1);
    let built = solid(own.model(), "plate");
    let saved = capture_face_ref(own.model(), &plate, &plate, &wall, Some(&built)).unwrap();

    let edited = own
        .model()
        .without_feature(&plate, &key("extra"))
        .and_then(|model| model.with_feature(&plate, drill_at("extra", 18.0)))
        .unwrap();
    let own = with_model(own, edited);
    assert!(feature(&own, "extra") > old);
    let found = resolve_face_ref(own.model(), &solid(own.model(), "plate"), &saved);
    assert!(
        matches!(found, TopoResolution::Lost { reason: LostReason::FeatureDeleted(id) } if id == old)
    );
}

#[test]
fn recreating_a_hole_on_a_held_model_after_another_commit_loses_the_old_face() {
    let plate = key("plate");
    let before = bracket().with_feature(&plate, drill("extra")).unwrap();
    let own = project(before.clone());
    let old = feature(&own, "extra");
    let wall = face("extra").side(0, 1);
    let built = solid(own.model(), "plate");
    let saved = capture_face_ref(own.model(), &plate, &plate, &wall, Some(&built)).unwrap();

    let added = before
        .with_feature(&plate, drill_at("other", 18.0))
        .unwrap();
    let own = with_model(own, added);
    let other = feature(&own, "other");
    assert_eq!(feature(&own, "extra"), old);
    assert_eq!(other.number().get(), old.number().get() + 1);
    assert_eq!(before.ids_snapshot().features.next, other.number().get());
    let next = own.model().ids_snapshot().features.next;
    assert_eq!(next, other.number().get() + 1);

    let edited = before
        .without_feature(&plate, &key("extra"))
        .and_then(|model| model.with_feature(&plate, drill_at("extra", 18.0)))
        .unwrap();
    assert_eq!(
        edited.feature_id(&plate, &plate, &key("extra")),
        Some(other)
    );
    let own = with_model(own, edited);
    assert!(feature(&own, "extra").number().get() >= next);
    let found = resolve_face_ref(own.model(), &solid(own.model(), "plate"), &saved);
    assert!(
        matches!(found, TopoResolution::Lost { reason: LostReason::FeatureDeleted(id) } if id == old)
    );
}

#[test]
fn undo_and_edit_in_one_replacement_cannot_reuse_a_hole() {
    let plate = key("plate");
    let before = bracket();
    let own = project(before.clone());
    let loaded = reopen(&own).model().clone();
    let own = with_model(own, before.with_feature(&plate, drill("extra")).unwrap());
    let old = feature(&own, "extra");
    let sketch = own
        .model()
        .sketch_id(&plate, &plate, &key("extra"))
        .unwrap();
    let wall = face("extra").side(0, 1);
    let built = solid(own.model(), "plate");
    let saved = capture_face_ref(own.model(), &plate, &plate, &wall, Some(&built)).unwrap();

    for snapshot in [before, loaded] {
        let edited = snapshot
            .with_feature(&plate, drill_at("other", 18.0))
            .unwrap();
        let note = Transfer {
            what: IntentKind::Features,
            of: ItemId::Feature(edited.feature_id(&plate, &plate, &key("other")).unwrap()),
            origin: Origin::Authored,
            outcome: Outcome::Approximated,
            why: "about the other hole".into(),
        };
        let edited = edited.with_note(note).unwrap();
        let changed = with_model(own.clone(), edited.clone());
        let new = feature(&changed, "other");
        assert_eq!(new.number().get(), old.number().get() + 1);
        assert!(
            changed
                .model()
                .sketch_id(&plate, &plate, &key("other"))
                .unwrap()
                > sketch
        );
        let built = solid(changed.model(), "plate");
        let found = resolve_face_ref(changed.model(), &built, &saved);
        assert!(
            matches!(found, TopoResolution::Lost { reason: LostReason::FeatureDeleted(id) } if id == old)
        );

        let wall = face("other").side(0, 1);
        let picked =
            capture_face_ref(changed.model(), &plate, &plate, &wall, Some(&built)).unwrap();
        let ids = changed.model().ids_snapshot();
        let digest = changed.model_digest();
        let check = |own: &Project| {
            assert_eq!(feature(own, "other"), new);
            assert_eq!(own.model().ids_snapshot(), ids);
            assert!(
                own.model()
                    .transfers()
                    .iter()
                    .any(|note| note.why == "about the other hole"
                        && note.of == ItemId::Feature(new))
            );
            let built = solid(own.model(), "plate");
            let found = resolve_face_ref(own.model(), &built, &picked);
            assert!(matches!(found, TopoResolution::Exact(hit) if hit.name == wall));
        };
        check(&changed);
        let again = with_model(changed, edited.clone());
        assert_eq!(again.model_digest(), digest);
        check(&again);
        let thicker = edited
            .with_parameter(&key("thick"), Formula::mm(11.0))
            .unwrap();
        let resized = with_model(again, thicker.clone());
        check(&resized);
        let back = with_model(reopen(&resized), thicker);
        assert_eq!(back.model_digest(), resized.model_digest());
        check(&back);
    }

    let renamed = own
        .model()
        .with_step_renamed(&plate, &key("extra"), &key("slot"))
        .unwrap();
    let own = with_model(own, renamed);
    assert_eq!(feature(&own, "slot"), old);
    let found = resolve_face_ref(own.model(), &solid(own.model(), "plate"), &saved);
    assert!(matches!(found, TopoResolution::Exact(hit) if hit.name == face("slot").side(0, 1)));
}

#[test]
fn inserting_a_step_in_fresh_source_keeps_the_hole_and_recommits_identically() {
    let template = bracket();
    let fresh = |insert_slot: bool| {
        let mut plate = template.part(&key("plate")).unwrap().clone();
        let body = plate.single_body_mut().unwrap();
        body.then.truncate(1); // just base and hole
        if insert_slot {
            body.then.insert(0, drill("slot"));
        }
        ParametricModel::new(
            key("design"),
            ModelParts {
                parameters: template.parameters().clone(),
                parts: vec![plate],
                ..ModelParts::default()
            },
        )
        .unwrap()
    };
    let own = project(fresh(false));
    let hole = feature(&own, "hole");
    assert_eq!(hole.number().get(), 2);
    let changed = with_model(own, fresh(true));
    assert_eq!(feature(&changed, "hole"), hole);
    assert_eq!(feature(&changed, "slot").number().get(), 3);
    let ids = changed.model().ids_snapshot();
    let digest = changed.model_digest();
    let again = with_model(changed, fresh(true));
    assert_eq!(again.model().ids_snapshot(), ids);
    assert_eq!(again.model_digest(), digest);
}

#[test]
fn replacing_a_model_keeps_the_higher_counter_in_every_table() {
    let own = project(bracket());
    let bytes = altered(&own, |model| {
        for table in model["ids"].as_object_mut().unwrap().values_mut() {
            table["next"] = json!(100);
        }
    });
    let later = open_project_bytes(&bytes).unwrap().project;
    let expected = later.model().ids_snapshot();
    let advanced = with_model(own, later.model().clone());
    assert_eq!(advanced.model().ids_snapshot(), expected);
    let restored = reopen(&with_model(advanced, bracket()));
    assert_eq!(restored.model().ids_snapshot(), expected);
}

#[test]
fn the_id_of_a_gone_step_never_comes_back() {
    let plate = key("plate");
    let own = with_model(
        project(bracket()),
        bracket().with_feature(&plate, drill("extra")).unwrap(),
    );
    let old = feature(&own, "extra");
    let model = own.model().without_feature(&plate, &key("extra")).unwrap();
    let own = reopen(&with_model(own, model));
    assert_eq!(own.model().name_of(ItemId::Feature(old)), None);
    let model = own.model().with_feature(&plate, drill("extra")).unwrap();
    let own = reopen(&with_model(own, model));
    let new = feature(&own, "extra");
    assert!(new > old, "{new} after {old}");
}

#[test]
fn an_archive_from_before_ids_were_stored_opens_and_gets_them_with_the_first_change() {
    let own = whole();
    let old = altered(&own, |model| {
        model.as_object_mut().unwrap().remove("ids").unwrap();
    });
    let back = open_project_bytes(&old).unwrap().project;
    let (a, b) = (own.model(), back.model());
    assert_eq!(a.parts(), b.parts());
    let fresh = bracket().ids_snapshot();
    assert_eq!(b.ids_snapshot(), fresh);
    // as it is, the text of the model stays the one that its answers and files are about
    let stored = |own: &Project| -> Value {
        let files = zipped::unzipped(&save_project_bytes(own).unwrap().bytes);
        serde_json::from_slice(&files["model.json"]).unwrap()
    };
    assert_eq!(stored(&back).get("ids"), None);
    assert_eq!(reopen(&back).model().ids_snapshot(), fresh);

    let thick = b.with_parameter(&key("thick"), Formula::mm(11.0)).unwrap();
    let edited = with_model(back, thick);
    assert_eq!(stored(&edited)["ids"]["parts"]["next"], json!(3));
    assert_eq!(reopen(&edited).model().ids_snapshot(), fresh);
}

/// The plate of the bracket with a hole, or with a vent instead
fn by_choice() -> ParametricModel {
    let plain = bracket().part(&key("plate")).unwrap().clone();
    let variant = |step: &str| {
        let mut own = plain.clone();
        own.single_body_mut().unwrap().then = vec![drill(step)];
        own
    };
    let labels = ["Hole", "Vent"];
    let arms = [("Hole", variant("hole")), ("Vent", variant("vent"))];
    let arms = arms.map(|(label, own)| (label.into(), own)).into();
    let parameters = bracket().parameters().clone();
    let parameters = parameters.with_choice(key("kind"), labels.map(String::from).into(), "Hole");
    let own = ModelParts {
        parameters: parameters.unwrap(),
        parts: vec![PlannedPart::by_choice(&key("kind"), "Hole", arms).unwrap()],
        ..ModelParts::default()
    };
    ParametricModel::new(key("plate"), own).unwrap()
}

#[test]
fn every_definition_of_a_choice_keeps_its_ids_and_notes_in_an_archive() {
    let (plate, kind) = (key("plate"), key("kind"));
    let model = by_choice();
    let hole = model.feature_id(&plate, &plate, &key("hole")).unwrap();
    let note = Transfer {
        what: IntentKind::Features,
        of: ItemId::Feature(hole),
        origin: Origin::Imported,
        outcome: Outcome::Approximated,
        why: "a thread became a plain hole".into(),
    };
    let own = project(model.with_note(note.clone()).unwrap());
    let ids = own.model().ids_snapshot();
    let other = own.model().with_choice(&kind, "Vent").unwrap();
    let own = reopen(&with_model(own, other));
    assert_eq!(own.model().ids_snapshot(), ids);
    let back = own.model().with_choice(&kind, "Hole").unwrap();
    let own = reopen(&with_model(own, back));
    assert_eq!(own.model().ids_snapshot(), ids);
    assert!(own.model().transfers().contains(&note));
}

#[test]
fn an_archive_with_the_ids_of_the_selected_definition_alone_opens() {
    let (plate, vent) = (key("plate"), json!(["plate", "plate", "vent"]));
    let own = project(by_choice());
    let old = altered(&own, |model| {
        for table in ["features", "sketches"] {
            let table = &mut model["ids"][table];
            let entries = table["entries"].as_array_mut().unwrap();
            entries.retain(|own| own[0] != vent);
            assert_eq!(entries.len(), 2);
            table["next"] = json!(7);
        }
    });
    let back = open_project_bytes(&old).unwrap().project;
    let id = |own: &Project, step| {
        let id = own.model().feature_id(&plate, &plate, &key(step));
        id.unwrap().number().get()
    };
    assert_eq!((id(&back, "base"), id(&back, "hole")), (1, 2));
    assert_eq!(id(&back, "vent"), 7);
    assert_eq!(id(&reopen(&back), "vent"), 7);
}

#[test]
fn stored_ids_that_no_model_gives_out_are_refused() {
    let own = project(bracket());
    let why = |change: &dyn Fn(&mut Value)| {
        let bytes = altered(&own, |model| change(&mut model["ids"]));
        match open_project_bytes(&bytes) {
            Err(OpenError::Model(own)) => own,
            other => panic!("{other:?}"),
        }
    };
    let table = |change: &dyn Fn(&mut Value)| match why(change) {
        ModelReadError::Model(ModelError::Ids(own)) => own,
        other => panic!("{other:?}"),
    };
    let zero = table(&|ids| ids["features"]["entries"][0][1] = json!(0));
    assert!(matches!(
        zero,
        IdTableError::OutOfRange {
            kind: "feature",
            id: 0,
            ..
        }
    ));
    assert!(zero.to_string().contains("ids go from 1"), "{zero}");
    let high = table(&|ids| ids["mates"]["next"] = json!(2));
    assert!(matches!(
        high,
        IdTableError::OutOfRange {
            kind: "mate",
            id: 2,
            ..
        }
    ));
    let shared = table(&|ids| ids["parts"]["entries"][0][1] = json!(1));
    assert!(matches!(
        shared,
        IdTableError::Shared {
            kind: "part",
            id: 1,
            ..
        }
    ));
    let twice = table(&|ids| {
        let entries = ids["bodies"]["entries"].as_array_mut().unwrap();
        entries.push(entries[0].clone());
    });
    assert!(matches!(twice, IdTableError::Twice { kind: "body", .. }));
    let stale = table(&|ids| ids["occurrences"]["entries"][0][0] = json!("ghost"));
    assert_eq!(
        stale.to_string(),
        "there is an id for the occurrence ghost, which is not in the model"
    );
    let next = table(&|ids| ids["outputs"]["next"] = json!(0));
    assert!(matches!(
        next,
        IdTableError::Next {
            kind: "output",
            next: 0
        }
    ));
    let next = table(&|ids| ids["outputs"]["next"] = json!(u32::MAX));
    assert!(matches!(next, IdTableError::Next { kind: "output", .. }));
    for change in [
        (|ids| ids["parts"]["entries"][0][1] = json!(-1)) as fn(&mut Value),
        |ids| ids["parts"]["next"] = json!(5_000_000_000_u64),
        |ids| *ids = Value::Null,
        |ids| ids["parts"]["more"] = json!(1),
        |ids| ids["bodies"]["entries"][0][0] = json!(["plate"]),
        |ids| _ = ids.as_object_mut().unwrap().remove("sketches"),
    ] {
        assert!(matches!(why(&change), ModelReadError::Text(_)));
    }
}

fn assert_open(own: &ParametricModel) {
    assert!(own.requirements().all(|(_, own)| own.is_open()));
}

#[test]
fn new_names_survive_saving_and_build_the_same_parts() {
    let own = whole();
    let before = own.model().clone();
    let (plate, frame, core) = (key("plate"), key("frame"), key("core"));
    let part = before.part_id(&plate).unwrap();
    let body: BodyId = before.body_id(&plate, &plate).unwrap();
    let hole = before.feature_id(&plate, &plate, &key("hole")).unwrap();
    let ground = before.occurrence_id(&key("ground")).unwrap();
    let bore = before.param_id(&key("bore")).unwrap();
    let built = solid(&before, "plate");
    let wall = face("hole").side(0, 1);
    let top = face("base").end();
    let picked = capture_face_ref(&before, &plate, &plate, &wall, Some(&built)).unwrap();
    let edge = [&wall, &top];
    let edge = capture_edge_ref(&before, &plate, &plate, edge, Some(&built)).unwrap();
    let texts = [
        serde_json::to_string(&picked).unwrap(),
        serde_json::to_string(&edge).unwrap(),
    ];

    type Rename<'a> = Box<dyn Fn(&ParametricModel) -> Result<ParametricModel, ModelError> + 'a>;
    let steps: [Rename<'_>; 7] = [
        Box::new(|own| own.with_part_renamed(&plate, &frame)),
        Box::new(|own| own.with_body_renamed(&frame, &frame, &core)),
        Box::new(|own| own.with_feature_renamed(&frame, &core, &key("base"), &key("slab"))),
        Box::new(|own| own.with_step_renamed(&frame, &key("hole"), &key("bore_hole"))),
        Box::new(|own| own.with_occurrence_renamed(&key("ground"), &key("floor"))),
        Box::new(|own| own.with_parameter_renamed(&key("bore"), &key("hole_size"))),
        Box::new(|own| own.with_part_renamed(&key("pin"), &key("bolt"))),
    ];
    let mut own = own;
    for rename in steps {
        let checked = own.rechecked().unwrap();
        let renamed = rename(checked.model()).unwrap();
        assert_open(&renamed);
        assert_eq!(
            checked.model().ids_snapshot().features.next,
            renamed.ids_snapshot().features.next
        );
        own = reopen(&with_model(checked, renamed));
        assert!(own.verifications().all(|(_, own)| !own.is_current()));
    }
    let after = own.model();
    assert_eq!(after.part_id(&frame), Some(part));
    assert_eq!(after.body_id(&frame, &core), Some(body));
    let bore_hole = key("bore_hole");
    assert_eq!(after.feature_id(&frame, &core, &bore_hole), Some(hole));
    assert_eq!(after.occurrence_id(&key("floor")), Some(ground));
    assert_eq!(after.param_id(&key("hole_size")), Some(bore));
    assert_eq!(after.mates()[0].stays.of, key("floor"));
    assert_eq!(after.mates()[0].stays.face, face("bore_hole").side(0, 1));
    assert_eq!(after.mates()[1].stays.face, face("slab").end());
    let checks: Vec<_> = after.requirements().map(|own| &own.0.check).collect();
    assert!(matches!(checks[1], Check::Diameter { part, face: own, .. }
        if *part == frame && *own == face("bore_hole").side(0, 1)));

    let picked: FaceRef = serde_json::from_str(&texts[0]).unwrap();
    let edge: EdgeRef = serde_json::from_str(&texts[1]).unwrap();
    for (bore, thick) in [(12.0, 10.0), (15.0, 13.0)] {
        let sized = |own: &ParametricModel, bore_name: &str| {
            own.with_parameter(&key(bore_name), Formula::mm(bore))
                .and_then(|own| own.with_parameter(&key("thick"), Formula::mm(thick)))
                .unwrap()
        };
        let (a, b) = (sized(&before, "bore"), sized(after, "hole_size"));
        for (old, new) in [("plate", "frame"), ("pin", "bolt")] {
            assert!(solid(&a, old).places().eq(solid(&b, new).places()));
        }
        let built = solid(&b, "frame");
        let TopoResolution::Exact(found) = resolve_face_ref(&b, &built, &picked) else {
            panic!("the hole is there");
        };
        assert_eq!(found.name, face("bore_hole").side(0, 1));
        let surface = found.face.surface();
        let wide = bore / 2.0;
        assert!(
            matches!(surface, feruscad_kernel::Surface::Cylinder { radius, .. }
            if (radius - wide).abs() < 1e-9)
        );
        let TopoResolution::Exact(found) = resolve_edge_ref(&b, &built, &edge) else {
            panic!("the rim is there");
        };
        assert!((found.edge.start().z - thick).abs() < 1e-9);
    }
    // a split of the top and a step that goes away, after all of that
    let slot = PlannedFeature {
        name: key("slot"),
        work: Work::Pocket {
            on: Support::Face(face("slab").end()),
            sketch: bracket::rectangle(Formula::mm(12.0), of("depth")),
            depth: Depth::Blind(Formula::mm(4.0)),
        },
        origin: StepOrigin::Authored,
    };
    let top = capture_face_ref(&before, &plate, &plate, &top, Some(&built)).unwrap();
    let cut = after.with_feature(&frame, slot).unwrap();
    let found = resolve_face_ref(&cut, &solid(&cut, "frame"), &top);
    assert!(matches!(found, TopoResolution::Exact(own) if own.face.center().x > 30.0));
    let bare = ParametricModel::from_parts_with_ids(
        key("bracket"),
        ModelParts {
            parameters: after.parameters().clone(),
            parts: after.parts().to_vec(),
            ..ModelParts::default()
        },
        {
            let mut ids = after.ids_snapshot();
            ids.occurrences.entries.clear();
            ids.mates.entries.clear();
            ids.requirements.entries.clear();
            ids.outputs.entries.clear();
            ids
        },
    );
    let bare = bare.unwrap().without_feature(&frame, &bore_hole).unwrap();
    let bare = reopen(&project(bare));
    let found = resolve_face_ref(bare.model(), &solid(bare.model(), "frame"), &picked);
    let TopoResolution::Lost { reason } = found else {
        panic!("{found:?}");
    };
    assert_eq!(reason, LostReason::FeatureDeleted(hole));
}

#[test]
fn bodies_from_kernel_recipes_have_ids_and_new_names_too() {
    use feruscad_files::parametric::{
        PlannedSolid, SolidEdit, SolidRecipe,
        solid_op::EdgeRounds,
        terms::{Edges, Face},
    };
    let on = |z: f64| PlannedPlane::xy_offset(Formula::mm(z));
    let stock = PlannedSolid::stock(feruscad_files::parametric::Operand::Prism {
        on: on(0.0),
        sketch: bracket::rectangle(Formula::mm(20.0), Formula::mm(18.0)),
        height: Formula::mm(8.0),
    });
    let at = PlannedEdgeFilter::At([Formula::mm(10.0), Formula::mm(0.0), Formula::mm(8.0)]);
    let steps = vec![
        (
            key("round"),
            SolidEdit::FilletEach {
                rounds: vec![EdgeRounds {
                    edges: Edges(vec![at]),
                    radius: Formula::mm(1.0).into(),
                }],
            },
        ),
        (
            key("bare"),
            SolidEdit::RemoveFaces {
                faces: vec![Face(face("round"))],
            },
        ),
    ];
    let recipe = SolidRecipe {
        name: key("stock"),
        first: stock,
        then: steps,
    };
    let part = PlannedPart::from_recipes(key("part"), vec![(key("part"), recipe)]).unwrap();
    let parts = ModelParts {
        parts: vec![part],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("design"), parts).unwrap();
    let (part, lid) = (key("part"), key("lid"));
    let round = model.feature_id(&part, &part, &key("round")).unwrap();
    let note = Transfer {
        what: IntentKind::Features,
        of: ItemId::Feature(round),
        origin: Origin::Authored,
        outcome: Outcome::Approximated,
        why: "a rounded edge".into(),
    };
    let own = reopen(&project(model.with_note(note).unwrap()));
    let renamed = own
        .model()
        .with_part_renamed(&part, &lid)
        .and_then(|own| own.with_step_renamed(&lid, &key("round"), &key("soft")))
        .and_then(|own| own.with_step_renamed(&lid, &key("stock"), &key("slab")))
        .unwrap();
    assert_eq!(renamed.feature_id(&lid, &lid, &key("soft")), Some(round));
    let taken = renamed.with_step_renamed(&lid, &key("soft"), &key("bare"));
    assert!(matches!(taken, Err(ModelError::Twice { .. })));
    let before = solid(own.model(), "part");
    let own = reopen(&with_model(own, renamed));
    assert!(before.places().eq(solid(own.model(), "lid").places()));
}

/// A bought plate with a round hole, as a STEP file and as the solid that comes out of it
fn bought() -> (ImportedFile, Solid) {
    let plate = block(v3(40.0, 30.0, 8.0), BoxPosition::Corner(ORIGIN)).unwrap();
    let options = RoundOptions {
        at: v3(8.0, 8.0, -1.0),
        ..RoundOptions::default()
    };
    let rod = cylinder(3.0, 10.0, options).unwrap();
    let painted = plate.cut(&rod).unwrap().painted();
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
    let contents: Vec<u8> = made.unwrap().text().into();
    let read = read_step(&contents, Tolerance::STANDARD).unwrap();
    let solid = read.bodies[0].shape.as_ref().unwrap().painted.solid();
    let own = ImportedFile {
        name: file("bought.step"),
        contents: contents.into(),
        body: 0,
        facets: Facets::Standard,
    };
    (own, solid.clone())
}

fn starts_from(solid: Solid) -> ParametricModel {
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Imported(Arc::new(solid)),
    };
    let own = ModelParts {
        parts: vec![PlannedPart::single(key("plate"), first, Vec::new())],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), own).unwrap()
}

fn plate_before_bought() -> (Project, ParametricModel, ImportedFile) {
    let (import, solid) = bought();
    let name = key("bought");
    let bought = starts_from(solid)
        .with_part_renamed(&key("plate"), &name)
        .unwrap();
    let old = bought.body_id(&name, &name).unwrap();
    let plate = bracket();
    let fresh = ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: plate.parameters().clone(),
            parts: vec![
                plate.part(&key("plate")).unwrap().clone(),
                bought.parts()[0].clone(),
            ],
            ..ModelParts::default()
        },
    )
    .unwrap();
    assert_eq!(fresh.body_id(&key("plate"), &key("plate")), Some(old));
    assert!(fresh.body_id(&name, &name).unwrap() > old);
    let own = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model: bought,
        imports: BTreeMap::from([(name.clone(), import.clone())]),
        metadata: BTreeMap::new(),
    })
    .unwrap();
    (own, fresh, import)
}

#[test]
fn a_fresh_model_with_a_plate_before_bought_keeps_the_step_file() {
    let (own, fresh, import) = plate_before_bought();
    let name = key("bought");
    let own = reopen(&with_model(own, fresh));
    assert_eq!(own.body_imports()[&(name.clone(), name)], import);
}

#[test]
fn renaming_bought_on_the_held_model_after_a_reorder_keeps_its_step_file() {
    let (own, fresh, import) = plate_before_bought();
    let own = with_model(own, fresh.clone());
    let shell = key("shell");
    let renamed = fresh.with_part_renamed(&key("bought"), &shell).unwrap();
    let own = with_model(own, renamed);
    assert_eq!(own.body_imports()[&(shell.clone(), shell)], import);
}

#[test]
fn inserting_an_equal_copy_before_bought_keeps_the_step_file_for_both() {
    let (import, solid) = bought();
    let part = key("plate");
    let fresh = |names: &[&str]| {
        let bodies = names.iter().map(|name| PlannedBody {
            name: key(name),
            first: FirstFeature {
                name: key("stock"),
                work: FirstWork::Imported(Arc::new(solid.clone())),
            },
            then: Vec::new(),
        });
        ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![PlannedPart::new_bodies(part.clone(), bodies.collect()).unwrap()],
                ..ModelParts::default()
            },
        )
        .unwrap()
    };
    let bought = (part.clone(), key("bought"));
    let own = Project::new_with_body_imports(
        sources(SOURCE),
        fresh(&["bought"]),
        BTreeMap::from([(bought.clone(), import.clone())]),
        BTreeMap::new(),
    )
    .unwrap();
    let model = fresh(&["copy", "bought"]);
    assert_eq!(
        model.body_id(&part, &key("copy")),
        own.model().body_id(&part, &bought.1)
    );
    let own = reopen(&with_model(own, model));
    assert_eq!(own.body_imports()[&bought], import);
    assert_eq!(own.body_imports()[&(part, key("copy"))], import);
}

#[test]
fn swapping_equal_bodies_keeps_each_step_source_with_its_id() {
    let (first, solid) = bought();
    let mut second = first.clone();
    second.name = file("other.step");
    let mut bytes = first.contents.bytes().to_vec();
    bytes.push(b'\n');
    second.contents = bytes.into();
    let body = |name| PlannedBody {
        name: key(name),
        first: FirstFeature {
            name: key("stock"),
            work: FirstWork::Imported(Arc::new(solid.clone())),
        },
        then: Vec::new(),
    };
    let pair = key("pair");
    let bodies = vec![body("left"), body("right")];
    let parts = ModelParts {
        parts: vec![PlannedPart::new_bodies(pair.clone(), bodies).unwrap()],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("design"), parts).unwrap();
    let left = (pair.clone(), key("left"));
    let right = (pair.clone(), key("right"));
    let imports = BTreeMap::from([
        (left.clone(), first.clone()),
        (right.clone(), second.clone()),
    ]);
    let own = Project::new_with_body_imports(sources(SOURCE), model, imports, BTreeMap::new());
    let own = own.unwrap();
    let swapped = own
        .model()
        .with_body_renamed(&pair, &left.1, &key("temp"))
        .and_then(|own| own.with_body_renamed(&pair, &right.1, &left.1))
        .and_then(|own| own.with_body_renamed(&pair, &key("temp"), &right.1))
        .unwrap();
    let own = reopen(&with_model(own, swapped));
    assert_eq!(own.body_imports()[&left], second);
    assert_eq!(own.body_imports()[&right], first);
}

#[test]
fn a_bought_solid_keeps_its_file_under_another_name() {
    use feruscad_files::parametric::{SolidOp, SolidRecipe, terms::Seed};
    let (import, solid) = bought();
    let plate = key("plate");
    let recipe = SolidRecipe::of(
        key("stock"),
        SolidOp::Imported {
            solid: Seed(Arc::new(solid.clone())),
        },
    );
    let part = PlannedPart::from_recipes(plate.clone(), vec![(plate.clone(), recipe)]).unwrap();
    let recipe_model = ParametricModel::new(
        key("design"),
        ModelParts {
            parts: vec![part],
            ..Default::default()
        },
    )
    .unwrap();
    for model in [starts_from(solid), recipe_model] {
        let own = Project::new(ProjectParts {
            sources: sources(SOURCE),
            model,
            imports: BTreeMap::from([(plate.clone(), import.clone())]),
            metadata: BTreeMap::new(),
        });
        let own = own.unwrap();
        let renamed = own
            .model()
            .with_part_renamed(&plate, &key("cover"))
            .and_then(|own| own.with_body_renamed(&key("cover"), &key("cover"), &key("shell")))
            .unwrap();
        let own = reopen(&with_model(own, renamed));
        let imports = own.body_imports();
        assert_eq!(imports.len(), 1);
        assert_eq!(imports[&(key("cover"), key("shell"))], import);
    }
}

#[test]
fn a_solid_without_its_file_changes_no_ids() {
    let (_, solid) = bought();
    let plate = key("plate");
    let own = starts_from(solid)
        .with_step_renamed(&plate, &key("stock"), &key("bought"))
        .and_then(|own| own.with_feature(&plate, hole_at("gone", 20.0)))
        .and_then(|own| own.without_feature(&plate, &key("gone")))
        .unwrap();
    let (portable, lost) = with_portable_solids(&own).unwrap();
    assert_eq!(lost, [plate]);
    assert_eq!(portable.ids_snapshot(), own.ids_snapshot());
    reopen(&project(portable));
}

fn hole_at(name: &str, x: f64) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Pocket {
            on: Support::Plane(PlannedPlane::xy()),
            sketch: circle(Formula::mm(x), Formula::mm(8.0), Formula::mm(2.0)),
            depth: Depth::Through,
        },
        origin: StepOrigin::Authored,
    }
}
