//! Parts with a definition for each label of a choice, whose ids belong to all of them

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::*;
use feruscad_kernel::{FaceName, Solid, v2};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(size: f64) -> Formula {
    Formula::mm(size)
}

fn face(step: &str) -> FaceName {
    FaceName::feature(step)
}

fn around(x: f64, outline: impl FnOnce(Key) -> PlannedLoop) -> PlannedSketch {
    let point = key("m");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: point.clone(),
            near: v2(x, 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: point.clone(),
            x: mm(x),
            y: mm(0.),
        }],
        outline(point),
        vec![],
    )
    .unwrap()
}

/// A plate that starts with a step of this name
fn plate(body: &str, step: &str, width: f64, then: Vec<PlannedFeature>) -> PlannedBody {
    let sketch = around(0., |center| PlannedLoop::RoundedRectangle {
        center,
        width: mm(width),
        height: mm(20.),
        radius: mm(0.),
    });
    PlannedBody {
        name: key(body),
        first: FirstFeature {
            name: key(step),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch,
                height: mm(4.),
                origin: StepOrigin::Authored,
            },
        },
        then,
    }
}

fn drill(name: &str, on: &str, x: f64) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work: Work::Pocket {
            on: Support::Face(face(on).end()),
            sketch: around(x, |center| PlannedLoop::Circle {
                center,
                radius: mm(2.),
            }),
            depth: Depth::Through,
        },
        origin: StepOrigin::Authored,
    }
}

fn of_bodies(name: &str, bodies: Vec<PlannedBody>) -> PlannedPart {
    PlannedPart::new_bodies(key(name), bodies).unwrap()
}

fn outputs() -> Vec<PlannedOutput> {
    let step = OutputFormat::Step(feruscad_files::StepSchema::Ap242);
    [("step", step), ("native", OutputFormat::FreeCad)]
        .map(|(name, format)| PlannedOutput {
            name: key(name),
            format,
        })
        .into()
}

fn model_with(
    arms: Vec<(&str, PlannedPart)>,
    requirements: Vec<PlannedRequirement>,
) -> Result<ParametricModel, ModelError> {
    let labels: Vec<String> = arms.iter().map(|(label, _)| (*label).into()).collect();
    let selected = labels[0].clone();
    let parameters = Parameters::new(vec![]).unwrap();
    let parameters = parameters.with_choice(key("kind"), labels, &selected);
    let arms = arms.into_iter().map(|(label, own)| (label.into(), own));
    let part = PlannedPart::by_choice(&key("kind"), &selected, arms.collect())?;
    let own = ModelParts {
        parameters: parameters.unwrap(),
        parts: vec![part],
        requirements,
        outputs: outputs(),
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), own)
}

fn model(arms: Vec<(&str, PlannedPart)>) -> ParametricModel {
    model_with(arms, vec![]).unwrap()
}

/// A lid with one hole, with another one, or as two bodies
fn lid() -> ParametricModel {
    let plain = plate("lid", "base", 30., vec![drill("hole", "base", 5.)]);
    let wide = plate(
        "lid",
        "base",
        50.,
        vec![drill("hole", "base", 9.), drill("vent", "base", -9.)],
    );
    let pair = vec![
        plate("lid", "base", 40., vec![]),
        plate("seal", "ring", 20., vec![]),
    ];
    model(vec![
        ("Plain", of_bodies("lid", vec![plain])),
        ("Wide", of_bodies("lid", vec![wide])),
        ("Pair", of_bodies("lid", pair)),
    ])
}

fn select(own: &ParametricModel, label: &str) -> ParametricModel {
    own.with_choice(&key("kind"), label).unwrap()
}

fn solid(own: &ParametricModel, body: &str) -> std::sync::Arc<Solid> {
    let built = own.rebuild().unwrap();
    let mut bodies = built.part(&key("lid")).unwrap().bodies();
    bodies
        .find(|own| own.name == key(body))
        .unwrap()
        .solid
        .clone()
}

#[test]
fn every_id_stays_when_a_choice_goes_away_and_comes_back() {
    let plain = lid();
    let ids = plain.ids_snapshot();
    let (wide, pair) = (select(&plain, "Wide"), select(&plain, "Pair"));
    assert_eq!(wide.ids_snapshot(), ids);
    assert_eq!(pair.ids_snapshot(), ids);
    assert_eq!(select(&pair, "Plain").ids_snapshot(), ids);
    // one body and one step for all definitions that have it, and never two things with one id
    assert_eq!(ids.bodies.entries.len(), 2);
    let steps: Vec<_> = ids.features.entries.keys().map(|own| &own.2).collect();
    assert_eq!(
        steps,
        [&key("base"), &key("hole"), &key("vent"), &key("ring")]
    );
    assert_eq!(ids.features.next, 5);
    assert_eq!(ids.sketches.next, 5);
}

#[test]
fn a_reference_and_a_note_wait_while_another_definition_is_selected() {
    let (lid_key, hole) = (key("lid"), key("hole"));
    let plain = lid();
    let id = plain.feature_id(&lid_key, &lid_key, &hole).unwrap();
    let note = Transfer {
        what: IntentKind::Features,
        of: ItemId::Feature(id),
        origin: Origin::Imported,
        outcome: Outcome::Approximated,
        why: "a thread became a plain hole".into(),
    };
    let plain = plain.with_note(note.clone()).unwrap();
    let wall = face("hole").side(0, 1);
    let picked = capture_face_ref(
        &plain,
        &lid_key,
        &lid_key,
        &wall,
        Some(&solid(&plain, "lid")),
    );
    let picked = picked.unwrap();

    let pair = select(&plain, "Pair");
    assert_eq!(picked.name_in(&pair), Err(LostReason::NotSelected(id)));
    let found = capture_face_ref(&pair, &lid_key, &lid_key, &wall, None);
    assert!(matches!(found, Err(TopoRefError::NoFeature { .. })));
    // the note is not about what the files and the graph of now hold
    let built = pair.rebuild().unwrap();
    let graphed = |own: &Rebuilt| {
        let graph = FeatureGraph::of_model(own, &[]).unwrap();
        let mut all = graph.transfers.iter();
        all.any(|own| own.why == note.why)
    };
    assert!(!graphed(&built));
    for output in ["step", "native"] {
        let file = built.write(&key(output)).unwrap();
        assert!(!file.transfers.contains(&note), "{output}");
    }
    let strict = built.write_with_history(&key("native"), HistoryMode::Strict);
    strict.unwrap();

    let back = select(&pair, "Plain");
    assert_eq!(picked.name_in(&back), Ok(wall));
    assert!(back.transfers().contains(&note));
    let built = back.rebuild().unwrap();
    assert!(graphed(&built));
    for output in ["step", "native"] {
        let file = built.write(&key(output)).unwrap();
        assert!(file.transfers.contains(&note), "{output}");
    }
    let strict = built.write_with_history(&key("native"), HistoryMode::Strict);
    assert!(matches!(strict, Err(OutputError::History(_))));
}

#[test]
fn a_sketch_of_another_definition_is_not_told_about_a_step_without_one() {
    let cut = drill("edge", "base", 5.);
    let round = PlannedFeature {
        work: Work::Chamfer {
            edges: vec![EdgeName([face("base").end(), face("base").side(0, 4)])],
            size: mm(1.),
        },
        ..cut.clone()
    };
    let part = |then| of_bodies("lid", vec![plate("lid", "base", 30., vec![then])]);
    let own = model(vec![("Cut", part(cut)), ("Round", part(round))]);
    let sketch = own.sketch_id(&key("lid"), &key("lid"), &key("edge"));
    let sketch = ItemId::Sketch(sketch.unwrap());
    for (label, expected) in [("Cut", 1), ("Round", 0)] {
        let built = select(&own, label).rebuild().unwrap();
        for output in ["step", "native"] {
            let file = built.write(&key(output)).unwrap();
            let told = file.transfers.iter().filter(|own| own.of == sketch);
            assert_eq!(told.count(), expected, "{label} {output}");
        }
    }
}
