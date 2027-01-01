//! Parts with a definition for each label of a choice, whose ids and names belong to all of them

use std::sync::Arc;

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::*;
use feruscad_kernel::{BoxPosition, FaceName, ORIGIN, Solid, block, v2, v3};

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

fn recipe(body: &str, step: &str, private: &str) -> (Key, SolidRecipe) {
    let stock = plate("stock", private, 30., vec![]);
    let stock = PlannedSolid::stock(Operand::Construction(Box::new(stock)));
    (key(body), SolidRecipe::of(key(step), stock))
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

fn solid(own: &ParametricModel, body: &str) -> Arc<Solid> {
    let built = own.rebuild().unwrap();
    let mut bodies = built.part(&key("lid")).unwrap().bodies();
    bodies
        .find(|own| own.name == key(body))
        .unwrap()
        .solid
        .clone()
}

fn measured(name: &str, wall: FaceName) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check: Check::Diameter {
            part: key("lid"),
            face: wall,
            limit: Limit::AtMost,
            size: mm(4.1),
        },
    }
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

/// All definitions as `body: steps` for each label
fn words(own: &ParametricModel) -> Vec<String> {
    let mut all = Vec::new();
    for label in ["Plain", "Wide", "Pair"] {
        let own = select(own, label);
        let [part] = own.parts() else {
            panic!("one part");
        };
        for body in part.bodies() {
            let steps: Vec<_> = body.members().iter().map(|own| own.name.as_str()).collect();
            all.push(format!("{}/{}: {}", part.name, body.name, steps.join(" ")));
        }
    }
    all
}

#[test]
fn a_new_part_name_reaches_every_definition() {
    let own = lid();
    for label in ["Plain", "Pair"] {
        let own = select(&own, label);
        let after = own.with_part_renamed(&key("lid"), &key("cover")).unwrap();
        // the body that has the name of the part is one body in all definitions
        assert_eq!(
            words(&after),
            [
                "cover/cover: base hole",
                "cover/cover: base hole vent",
                "cover/cover: base",
                "cover/seal: ring"
            ],
            "{label}"
        );
        let (cover, ids) = (key("cover"), after.ids_snapshot());
        let numbers = |own: &ModelIdsSnapshot| {
            let mut all: Vec<_> = own.features.entries.values().copied().collect();
            all.sort_unstable();
            all
        };
        assert_eq!(numbers(&ids), numbers(&own.ids_snapshot()));
        assert_eq!(
            after.body_id(&cover, &cover),
            own.body_id(&key("lid"), &key("lid"))
        );
        assert_eq!(select(&after, "Wide").ids_snapshot(), ids);
    }
    let taken = own.with_part_renamed(&key("lid"), &key("seal"));
    assert_eq!(taken.unwrap_err(), ModelError::Twice { name: key("seal") });
}

#[test]
fn a_new_body_name_reaches_every_definition() {
    let own = lid();
    let part = key("lid");
    let after = own.with_body_renamed(&part, &part, &key("shell")).unwrap();
    assert_eq!(
        words(&after),
        [
            "lid/shell: base hole",
            "lid/shell: base hole vent",
            "lid/shell: base",
            "lid/seal: ring"
        ]
    );
    // also a body that is not selected now, and never into the name of one
    let after = own.with_body_renamed(&part, &key("seal"), &key("gasket"));
    assert_eq!(words(&after.unwrap())[3], "lid/gasket: ring");
    let taken = own.with_body_renamed(&part, &part, &key("seal"));
    assert_eq!(taken.unwrap_err(), ModelError::Twice { name: key("seal") });
}

#[test]
fn a_new_step_name_reaches_every_definition_and_what_names_its_faces() {
    let plain = plate("lid", "base", 30., vec![drill("hole", "base", 5.)]);
    let wide = plate("lid", "base", 50., vec![drill("hole", "base", 9.)]);
    let arms = vec![
        ("Plain", of_bodies("lid", vec![plain])),
        ("Wide", of_bodies("lid", vec![wide])),
    ];
    let bore = measured("bore", face("hole").side(0, 1));
    let own = model_with(arms, vec![bore]).unwrap();
    let part = key("lid");
    let after = own
        .with_step_renamed(&part, &key("base"), &key("slab"))
        .and_then(|own| own.with_step_renamed(&part, &key("hole"), &key("bore_hole")))
        .unwrap();
    let wide = select(&after, "Wide");
    assert_eq!(wide.ids_snapshot(), after.ids_snapshot());
    let body = wide.part(&part).unwrap().single_body().unwrap();
    assert_eq!(body.first.name, key("slab"));
    assert_eq!(body.then[0].faces(), [&face("slab").end()]);
    let built = wide.rebuild().unwrap();
    assert_eq!(built.model().status(&key("bore")), Ok(&Status::Measured));
}

#[test]
fn a_step_name_of_another_definition_is_not_free() {
    let own = lid();
    let part = key("lid");
    // the step is in another definition alone
    let after = own.with_step_renamed(&part, &key("vent"), &key("slot"));
    assert_eq!(words(&after.unwrap())[1], "lid/lid: base hole slot");
    let taken = own.with_step_renamed(&part, &key("hole"), &key("vent"));
    assert_eq!(taken.unwrap_err(), ModelError::Twice { name: key("vent") });
}

fn private_name(own: &PlannedPart) -> &Key {
    let SolidOp::Stock { solid } = &own.first_recipe().unwrap().first else {
        panic!("a stock");
    };
    let Operand::Construction(body) = &solid.0 else {
        panic!("its steps");
    };
    &body.first.name
}

#[test]
fn a_step_inside_a_recipe_is_renamed_in_every_definition() {
    let part =
        |private| PlannedPart::from_recipes(key("lid"), vec![recipe("lid", "form", private)]);
    let own = model(vec![
        ("Plain", part("block").unwrap()),
        ("Wide", part("block").unwrap()),
        ("Pair", part("slab").unwrap()),
    ]);
    let (lid, block, brick) = (key("lid"), key("block"), key("brick"));
    let by_name = own.with_step_renamed(&lid, &block, &brick).unwrap();
    let by_place = own.with_operand_step_renamed(&lid, &lid, 0, &block, &brick);
    for after in [by_name, by_place.unwrap()] {
        for (label, expected) in [("Plain", "brick"), ("Wide", "brick"), ("Pair", "slab")] {
            let own = select(&after, label);
            let own = own.part(&lid).unwrap();
            assert_eq!(*private_name(own), key(expected), "{label}");
        }
    }
}

#[test]
fn an_operand_rename_is_refused_if_a_definition_has_the_step_elsewhere() {
    let (lid, block, brick) = (key("lid"), key("block"), key("brick"));
    let stock = |private: &str| {
        let body = plate("stock", private, 30., vec![]);
        PlannedSolid::stock(Operand::Construction(Box::new(body)))
    };
    let joined = |left: &str, right: &str| {
        let both = stock(left).with(Boolean::Join, stock(right));
        let form = (key("lid"), SolidRecipe::of(key("form"), both));
        PlannedPart::from_recipes(key("lid"), vec![form]).unwrap()
    };
    let own = model(vec![
        ("Plain", joined("block", "other")),
        ("Wide", joined("other", "block")),
    ]);
    for index in [0, 1] {
        for own in [&own, &select(&own, "Wide")] {
            let moved = own.with_operand_step_renamed(&lid, &lid, index, &block, &brick);
            let why = moved.unwrap_err().to_string();
            let elsewhere = 1 - index;
            assert_eq!(
                why,
                format!(
                    "lid: step block is in operand {elsewhere} of a definition, not in operand {index}"
                )
            );
        }
    }

    let own = model(vec![
        ("Plain", joined("block", "other")),
        ("Wide", joined("slab", "other")),
        ("Pair", joined("block", "block")),
        (
            "Classic",
            of_bodies("lid", vec![plate("lid", "base", 30., vec![])]),
        ),
    ]);
    let after = own.with_operand_step_renamed(&lid, &lid, 0, &block, &brick);
    let after = after.unwrap();
    for (label, expected) in [
        ("Plain", joined("brick", "other")),
        ("Wide", joined("slab", "other")),
        ("Pair", joined("brick", "block")),
    ] {
        let own = select(&after, label);
        let found = own.part(&lid).unwrap().first_recipe().unwrap();
        assert_eq!(found, expected.first_recipe().unwrap(), "{label}");
    }
}

#[test]
fn steps_keep_their_names_if_a_definition_has_an_imported_solid() {
    let lid = key("lid");
    let imported = |name: &str| {
        let solid = block(v3(9., 8., 7.), BoxPosition::Center(ORIGIN)).unwrap();
        Arc::new(solid.named(name).unwrap())
    };
    let of_recipe = |name: &str, step: &str, then: Vec<(Key, PlannedSolidEdit)>| {
        let solid = terms::Seed(imported(name));
        let mut own = SolidRecipe::of(key(step), SolidOp::Imported { solid });
        own.then = then;
        PlannedPart::from_recipes(key("lid"), vec![(key("lid"), own)]).unwrap()
    };
    let faces = vec![terms::Face(face("hole").side(0, 4))];
    let open = (key("open"), SolidEdit::RemoveFaces { faces });
    let first = FirstFeature {
        name: key("stock"),
        work: FirstWork::Imported(imported("hole[2]")),
    };
    let pocket = drill("vent", "hole[2]", 1.);
    let plain = |then| of_bodies("lid", vec![plate("lid", "base", 30., then)]);
    let holed = || plain(vec![drill("hole", "base", 5.)]);
    for (own, other, from, to) in [
        (
            holed(),
            of_recipe("hole", "stock", vec![open]),
            "hole",
            "slot",
        ),
        (
            plain(vec![]),
            of_recipe("hole", "base", vec![]),
            "base",
            "hole",
        ),
        (
            holed(),
            PlannedPart::single(key("lid"), first, vec![pocket]),
            "hole",
            "slot",
        ),
    ] {
        let own = model(vec![("Plain", own), ("Bought", other)]);
        let (from, to) = (key(from), key(to));
        for label in ["Plain", "Bought"] {
            let own = select(&own, label);
            for renamed in [
                own.with_feature_renamed(&lid, &lid, &from, &to),
                own.with_operand_step_renamed(&lid, &lid, 0, &from, &to),
            ] {
                let why = renamed.unwrap_err().to_string();
                assert!(
                    why.starts_with("lid: ") && why.contains("imported solid"),
                    "{why}"
                );
            }
        }
        let moved = own.with_part_renamed(&lid, &key("cover")).unwrap();
        for label in ["Bought", "Plain"] {
            assert_eq!(select(&own, label).parts()[0].name, lid);
            assert_eq!(select(&moved, label).parts()[0].name, key("cover"));
        }
    }
}

#[test]
fn a_name_that_means_two_things_in_the_definitions_is_not_renamed() {
    let lid = key("lid");
    let classic = of_bodies("lid", vec![plate("lid", "block", 30., vec![])]);
    let inside = PlannedPart::from_recipes(lid.clone(), vec![recipe("lid", "form", "block")]);
    let own = model(vec![("Plain", classic), ("Wide", inside.unwrap())]);
    let twice = own.with_step_renamed(&lid, &key("block"), &key("brick"));
    assert_eq!(twice.unwrap_err(), ModelError::Twice { name: key("block") });
}

#[test]
fn definitions_with_different_names_are_no_model() {
    let plain = || of_bodies("lid", vec![plate("lid", "base", 30., vec![])]);
    let parameters = Parameters::new(vec![]).unwrap();
    let labels = vec!["Plain".into(), "Wide".into()];
    let arms = vec![("Plain".into(), plain()), ("Wide".into(), plain())];
    let mut part = PlannedPart::by_choice(&key("kind"), "Plain", arms).unwrap();
    part.name = key("cover");
    let own = ModelParts {
        parameters: parameters
            .with_choice(key("kind"), labels, "Plain")
            .unwrap(),
        parts: vec![part],
        ..ModelParts::default()
    };
    let refused = ParametricModel::new(key("design"), own).unwrap_err();
    assert!(refused.to_string().contains("one name"), "{refused}");
}

#[test]
fn a_face_follows_a_step_only_if_it_means_the_same_in_every_definition() {
    let hole = || vec![drill("hole", "base", 5.)];
    let shell = plate("shell", "base", 50., hole());
    let arms = || {
        let pair = vec![
            plate("lid", "base", 40., hole()),
            plate("seal", "ring", 20., vec![drill("hole", "ring", 5.)]),
        ];
        vec![
            (
                "Plain",
                of_bodies("lid", vec![plate("lid", "base", 30., hole())]),
            ),
            ("Wide", of_bodies("lid", vec![shell.clone()])),
            ("Pair", of_bodies("lid", pair)),
        ]
    };
    let (lid, hole, slot) = (key("lid"), key("hole"), key("slot"));
    let bore = measured("bore", face("hole").side(0, 1));
    let own = model_with(arms(), vec![bore.clone()]).unwrap();
    let twice = own.with_feature_renamed(&lid, &lid, &hole, &slot);
    assert_eq!(twice.unwrap_err(), ModelError::Twice { name: hole.clone() });
    // a face of the part is never one of this body, which is never alone
    let after = own.with_feature_renamed(&lid, &key("seal"), &hole, &slot);
    let after = after.unwrap();
    let mut checks = after.requirements().map(|(own, _)| &own.check);
    assert_eq!(checks.next(), Some(&bore.check));
    // and without a face that somebody named nothing gets lost
    let after = model(arms()).with_feature_renamed(&lid, &lid, &hole, &slot);
    assert_eq!(
        words(&after.unwrap()),
        [
            "lid/lid: base slot",
            "lid/shell: base hole",
            "lid/lid: base slot",
            "lid/seal: ring hole"
        ]
    );
}
