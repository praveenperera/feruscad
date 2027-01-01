//! Ids that stay through every new name, and references to faces and edges that hold on to them

use std::collections::BTreeMap;
use std::sync::Arc;

use feruscad_files::parametric::solid_op::LapWall;
use feruscad_files::parametric::terms::{Face, On};
use feruscad_files::parametric::*;
use feruscad_kernel::{BoxPosition, FaceName, Placement, Solid, V3, block, v2, v3};

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn mm(size: f64) -> Formula {
    Formula::mm(size)
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn around(x: Formula, y: Formula, outline: impl FnOnce(Key) -> PlannedLoop) -> PlannedSketch {
    let point = key("m");
    let near = v2(0.0, 0.0);
    PlannedSketch::new(
        vec![PlannedPoint {
            name: point.clone(),
            near,
        }],
        vec![PlannedRule::Coordinates {
            point: point.clone(),
            x,
            y,
        }],
        outline(point),
        Vec::new(),
    )
    .unwrap()
}

fn rectangle(x: Formula, width: Formula, height: Formula) -> PlannedSketch {
    around(x, mm(0.0), |center| PlannedLoop::RoundedRectangle {
        center,
        width,
        height,
        radius: mm(0.0),
    })
}

fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    around(x, y, |center| PlannedLoop::Circle { center, radius })
}

fn pad(name: &str, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

fn step(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn pocket(name: &str, sketch: PlannedSketch) -> PlannedFeature {
    let on = Support::Face(face("base").end());
    step(
        name,
        Work::Pocket {
            on,
            sketch,
            depth: Depth::Through,
        },
    )
}

/// A slot all the way across the plate and through it
fn slot(name: &str, x: Formula) -> PlannedFeature {
    pocket(name, rectangle(x, mm(10.0), mm(80.0)))
}

fn sizes(own: &[(&str, f64)]) -> Parameters {
    Parameters::new(
        own.iter()
            .map(|&(name, own)| (key(name), mm(own)))
            .collect(),
    )
    .unwrap()
}

fn needs(name: &str, check: Check) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: String::new(),
        check,
    }
}

fn model(own: ModelParts) -> ParametricModel {
    ParametricModel::new(key("design"), own).unwrap()
}

/// A plate of 60 x 40 mm with its middle at the origin
fn plate(then: Vec<PlannedFeature>) -> PlannedPart {
    let sketch = rectangle(mm(0.0), of("width"), mm(40.0));
    PlannedPart::single(key("plate"), pad("base", sketch, of("thick")), then)
}

fn plate_alone(then: Vec<PlannedFeature>) -> ParametricModel {
    model(ModelParts {
        parameters: sizes(&[("width", 60.0), ("thick", 10.0), ("at", 15.0)]),
        parts: vec![plate(then)],
        ..ModelParts::default()
    })
}

fn red() -> PlannedFilament {
    PlannedFilament {
        slot: 1,
        name: "PETG".into(),
        rgb: [200, 0, 0],
    }
}

/// A plate whose steps name each other in every way, and a pin that mates keep in its hole
fn assembly() -> ParametricModel {
    let base = face("base");
    let boss = Work::Pad {
        on: Support::face_with_offset(base.end(), mm(-2.0)),
        sketch: circle(mm(-20.0), mm(0.0), mm(4.0)),
        height: mm(8.0),
    };
    let tool = PlannedBody {
        name: key("cutter"),
        first: FirstFeature {
            name: key("shank"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: circle(mm(18.0), mm(8.0), mm(3.0)),
                height: mm(30.0),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![step(
            "tip",
            Work::Pad {
                on: Support::Face(face("shank").end()),
                sketch: circle(mm(18.0), mm(8.0), mm(5.0)),
                height: mm(5.0),
            },
        )],
    };
    let then = vec![
        pocket("hole", circle(mm(0.0), mm(0.0), of("bore") / 2.0)),
        step("boss", boss),
        step(
            "soft",
            Work::Round {
                edges: vec![EdgeName([base.side(1, 4), base.side(2, 4)])],
                radius: mm(3.0),
            },
        ),
        step(
            "flat",
            Work::Chamfer {
                edges: vec![EdgeName([base.side(3, 4), base.side(0, 4)])],
                size: mm(1.5),
            },
        ),
        step(
            "notch",
            Work::Boolean {
                op: Boolean::Cut,
                tool: Operand::Construction(Box::new(tool)),
            },
        ),
    ];
    let mut plate = plate(then);
    plate.manufacturing.filaments = BTreeMap::from([(key("plate"), red())]);
    let pin = PlannedPart::single(
        key("pin"),
        pad(
            "rod",
            circle(mm(0.0), mm(0.0), of("bore") / 2.0 - mm(0.2)),
            of("thick") * 2.0,
        ),
        Vec::new(),
    );
    let there = |name: &str, part: &str, is_held| Occurrence {
        name: key(name),
        part: key(part),
        place: Placement::STILL,
        is_held,
    };
    let side = |of: &str, face| OccurrenceFace { of: key(of), face };
    let mate = |name: &str, stays, moves, rule| PlannedMate {
        name: key(name),
        stays,
        moves,
        rule,
    };
    model(ModelParts {
        parameters: sizes(&[("width", 60.0), ("thick", 10.0), ("bore", 12.0)]),
        parts: vec![plate, pin],
        occurrences: vec![there("ground", "plate", true), there("bolt", "pin", false)],
        mates: vec![
            mate(
                "in_hole",
                side("ground", face("hole").side(0, 1)),
                side("bolt", face("rod").side(0, 1)),
                PlannedMateRule::Concentric,
            ),
            mate(
                "level",
                side("ground", base.start()),
                side("bolt", face("rod").start()),
                PlannedMateRule::Coincident,
            ),
        ],
        requirements: vec![
            needs(
                "bore_fits",
                Check::Diameter {
                    part: key("plate"),
                    face: face("hole").side(0, 1),
                    limit: Limit::AtLeast,
                    size: mm(11.0),
                },
            ),
            needs(
                "is_thin",
                Check::Distance {
                    part: key("plate"),
                    between: [base.start(), base.end()],
                    limit: Limit::AtMost,
                    size: mm(20.0),
                },
            ),
            needs(
                "is_wide",
                Check::Measured {
                    part: key("plate"),
                    measurement: Measurement::SizeX,
                    limit: Limit::AtLeast,
                    size: mm(50.0),
                },
            ),
            needs(
                "has_play",
                Check::Clearance {
                    between: [key("ground"), key("bolt")],
                    gap: mm(0.2),
                    within: mm(0.1),
                    pulled: None,
                },
            ),
        ],
        outputs: vec![PlannedOutput {
            name: key("cad"),
            format: OutputFormat::FreeCad,
        }],
    })
}

fn solid(built: &Rebuilt, part: &str) -> Arc<Solid> {
    let part = built.part(&key(part)).unwrap();
    part.bodies().next().unwrap().solid.clone()
}

fn built(model: &ParametricModel, part: &str) -> Arc<Solid> {
    solid(&model.rebuild().unwrap(), part)
}

/// The numbers of each kind, whatever the things are called
fn numbers(model: &ParametricModel) -> Vec<(Vec<u32>, u32)> {
    fn of<N>(own: &NumberedSnapshot<N>) -> (Vec<u32>, u32) {
        let mut all: Vec<_> = own.entries.values().copied().collect();
        all.sort_unstable();
        (all, own.next)
    }
    let own = model.ids_snapshot();
    vec![
        of(&own.params),
        of(&own.parts),
        of(&own.bodies),
        of(&own.features),
        of(&own.sketches),
        of(&own.occurrences),
        of(&own.mates),
        of(&own.requirements),
        of(&own.outputs),
    ]
}

/// Both build to the same triangles and places, now and after an edit
fn assert_same_geometry(a: &ParametricModel, b: &ParametricModel) {
    for thick in [10.0, 14.0] {
        let edited = |own: &ParametricModel| {
            let own = own.with_parameter(&key("thick"), mm(thick)).unwrap();
            own.rebuild().unwrap()
        };
        let (a, b) = (edited(a), edited(b));
        assert_eq!(a.parts().len(), b.parts().len());
        for (a, b) in a.parts().iter().zip(b.parts()) {
            for (a, b) in a.bodies().zip(b.bodies()) {
                assert!(a.solid.places().eq(b.solid.places()));
            }
        }
        for (a, b) in a.placed().iter().zip(b.placed()) {
            assert_eq!(a.place, b.place);
        }
        let answers = |own: &Rebuilt| -> Vec<Status> {
            let all = own.model().requirements();
            all.map(|own| own.1.clone()).collect()
        };
        assert_eq!(answers(&a), answers(&b));
        assert!(answers(&a).iter().all(|own| !own.is_open()));
    }
}

fn assert_renamed(before: &ParametricModel, after: &ParametricModel) {
    assert_eq!(numbers(before), numbers(after));
    assert!(before.requirements().all(|(_, own)| !own.is_open()));
    assert!(after.requirements().all(|(_, own)| own.is_open()));
    assert_same_geometry(before, after);
    // what is kept from the build before has no old names in it
    let (kept, _) = after.rebuild_from(&before.rebuild().unwrap()).unwrap();
    let fresh = after.rebuild().unwrap();
    for (a, b) in kept.parts().iter().zip(fresh.parts()) {
        assert_eq!(a.name, b.name);
        for (a, b) in a.bodies().zip(b.bodies()) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.solid, b.solid);
            assert_eq!(a.solid.face_names(), b.solid.face_names());
        }
    }
}

fn checked(own: &ParametricModel) -> ParametricModel {
    own.rebuild().unwrap().model().clone()
}

#[test]
fn a_part_with_another_name_keeps_its_ids_and_everything_follows() {
    let before = checked(&assembly());
    let (plate, frame) = (key("plate"), key("frame"));
    let after = before.with_part_renamed(&plate, &frame).unwrap();
    assert_renamed(&before, &after);
    assert!(before.part_id(&plate).is_some());
    assert_eq!(before.part_id(&plate), after.part_id(&frame));
    assert_eq!(after.part_id(&plate), None);
    // its only body had the same name
    assert_eq!(
        before.body_id(&plate, &plate),
        after.body_id(&frame, &frame)
    );
    let hole = key("hole");
    assert_eq!(
        before.feature_id(&plate, &plate, &hole),
        after.feature_id(&frame, &frame, &hole)
    );
    assert_eq!(
        before.sketch_id(&plate, &plate, &hole),
        after.sketch_id(&frame, &frame, &hole)
    );
    assert_eq!(after.occurrences()[0].part, frame);
    let filaments = &after.part(&frame).unwrap().manufacturing.filaments;
    assert_eq!(*filaments, BTreeMap::from([(frame.clone(), red())]));
    let named: Vec<_> = after
        .requirements()
        .filter_map(|(own, _)| match &own.check {
            Check::Diameter { part, .. }
            | Check::Distance { part, .. }
            | Check::Measured { part, .. } => Some(part),
            _ => None,
        })
        .collect();
    assert_eq!(named, [&frame; 3]);
    let id = ItemId::Part(after.part_id(&frame).unwrap());
    assert_eq!(after.name_of(id).as_deref(), Some("frame"));
    assert_eq!(id.to_string(), "part-1");
}

#[test]
fn parts_without_occurrences_are_followed_in_checks_between_parts() {
    let block = |name: &str, height| {
        let sketch = rectangle(mm(0.0), mm(10.0), mm(10.0));
        PlannedPart::single(key(name), pad("base", sketch, mm(height)), Vec::new())
    };
    let down = PlannedDirection::Cardinal(CardinalAxis::NegZ);
    let own = ModelParts {
        parts: vec![block("low", 2.0), block("high", 4.0)],
        requirements: vec![
            needs(
                "rests",
                Check::RestsOn {
                    upper: key("high"),
                    lower: key("low"),
                    down: down.clone(),
                    within: mm(0.0),
                },
            ),
            needs(
                "goes_in",
                Check::AssemblyOrder {
                    base: vec![key("low")],
                    steps: vec![PlannedInsertStep {
                        part: key("high"),
                        approach: down,
                        distance: mm(5.0),
                    }],
                },
            ),
        ],
        ..ModelParts::default()
    };
    let after = model(own)
        .with_part_renamed(&key("high"), &key("lid"))
        .unwrap()
        .with_part_renamed(&key("low"), &key("tub"))
        .unwrap();
    let mut all = after.requirements().map(|own| &own.0.check);
    let Some(Check::RestsOn { upper, lower, .. }) = all.next() else {
        panic!("another check");
    };
    assert_eq!([upper, lower], [&key("lid"), &key("tub")]);
    let Some(Check::AssemblyOrder { base, steps }) = all.next() else {
        panic!("another check");
    };
    assert_eq!([&base[0], &steps[0].part], [&key("tub"), &key("lid")]);
}

#[test]
fn a_body_with_another_name_keeps_its_ids() {
    let before = checked(&assembly());
    let (plate, core) = (key("plate"), key("core"));
    let after = before.with_body_renamed(&plate, &plate, &core).unwrap();
    assert_renamed(&before, &after);
    assert_eq!(before.part_id(&plate), after.part_id(&plate));
    assert_eq!(before.body_id(&plate, &plate), after.body_id(&plate, &core));
    let soft = key("soft");
    assert_eq!(
        before.feature_id(&plate, &plate, &soft),
        after.feature_id(&plate, &core, &soft)
    );
    let filaments = &after.part(&plate).unwrap().manufacturing.filaments;
    assert_eq!(*filaments, BTreeMap::from([(core.clone(), red())]));
    // a body with a name of its own does not follow the part
    let moved = after.with_part_renamed(&plate, &key("frame")).unwrap();
    assert!(moved.body_id(&key("frame"), &core).is_some());
}

#[test]
fn a_step_with_another_name_is_followed_by_every_face_of_it() {
    let before = checked(&assembly());
    let (plate, base, slab) = (key("plate"), key("base"), key("slab"));
    let after = before.with_step_renamed(&plate, &base, &slab).unwrap();
    assert_renamed(&before, &after);
    assert_eq!(
        before.feature_id(&plate, &plate, &base),
        after.feature_id(&plate, &plate, &slab)
    );
    assert_eq!(
        before.sketch_id(&plate, &plate, &base),
        after.sketch_id(&plate, &plate, &slab)
    );
    let body = after.part(&plate).unwrap().single_body().unwrap();
    let mut named = body.then.iter().flat_map(PlannedFeature::faces);
    assert!(named.clone().count() >= 6);
    assert!(named.all(|own| own.feature_name() == "slab"));
    assert_eq!(after.mates()[1].stays.face, face("slab").start());
    let all: Vec<_> = after
        .requirements()
        .map(|own| own.0.check.clone())
        .collect();
    let Check::Distance { between, .. } = &all[1] else {
        panic!("another check");
    };
    assert_eq!(*between, [face("slab").start(), face("slab").end()]);

    let after = after
        .with_step_renamed(&plate, &key("hole"), &key("bore"))
        .unwrap();
    assert_eq!(after.mates()[0].stays.face, face("bore").side(0, 1));
    assert_eq!(after.mates()[0].moves.face, face("rod").side(0, 1));
    assert_same_geometry(&before, &after);
}

#[test]
fn a_step_inside_a_tool_keeps_its_id_too() {
    let before = checked(&assembly());
    let plate = key("plate");
    let after = before
        .with_step_renamed(&plate, &key("shank"), &key("shaft"))
        .unwrap();
    assert_renamed(&before, &after);
    assert_eq!(
        before.feature_id(&plate, &plate, &key("shank")),
        after.feature_id(&plate, &plate, &key("shaft"))
    );
    let body = after.part(&plate).unwrap().single_body().unwrap();
    let Work::Boolean {
        tool: Operand::Construction(tool),
        ..
    } = &body.then[4].work
    else {
        panic!("another step");
    };
    assert_eq!(tool.first.name, key("shaft"));
    assert_eq!(tool.then[0].faces(), [&face("shaft").end()]);
}

#[test]
fn only_the_body_with_the_step_changes() {
    let body = |name: &str, x| PlannedBody {
        name: key(name),
        first: pad("base", rectangle(mm(x), mm(10.0), mm(10.0)), of("thick")),
        then: vec![pocket("hole", circle(mm(x), mm(0.0), mm(2.0)))],
    };
    let bodies = vec![body("left", -20.0), body("right", 20.0)];
    let before = model(ModelParts {
        parameters: sizes(&[("thick", 5.0)]),
        parts: vec![PlannedPart::new_bodies(key("pair"), bodies).unwrap()],
        ..ModelParts::default()
    });
    let (pair, left, right) = (key("pair"), key("left"), key("right"));
    let (base, slab) = (key("base"), key("slab"));
    let after = before
        .with_feature_renamed(&pair, &left, &base, &slab)
        .unwrap();
    assert_same_geometry(&before, &after);
    assert_eq!(
        before.feature_id(&pair, &left, &base),
        after.feature_id(&pair, &left, &slab)
    );
    assert_eq!(
        before.feature_id(&pair, &right, &base),
        after.feature_id(&pair, &right, &base)
    );
    assert!(matches!(
        before.with_step_renamed(&pair, &base, &slab),
        Err(ModelError::MultiBodyReference { .. })
    ));
}

#[test]
fn an_occurrence_with_another_name_is_followed_by_mates_and_checks() {
    let before = checked(&assembly());
    let (ground, floor) = (key("ground"), key("floor"));
    let after = before.with_occurrence_renamed(&ground, &floor).unwrap();
    assert_renamed(&before, &after);
    assert_eq!(before.occurrence_id(&ground), after.occurrence_id(&floor));
    assert!(after.mates().iter().all(|own| own.stays.of == floor));
    let all: Vec<_> = after
        .requirements()
        .map(|own| own.0.check.clone())
        .collect();
    let Check::Clearance { between, .. } = &all[3] else {
        panic!("another check");
    };
    assert_eq!(*between, [floor, key("bolt")]);
}

#[test]
fn a_parameter_with_another_name_keeps_its_id() {
    let before = checked(&assembly());
    let after = before
        .with_parameter_renamed(&key("bore"), &key("hole_size"))
        .unwrap();
    assert_renamed(&before, &after);
    assert_eq!(
        before.param_id(&key("bore")),
        after.param_id(&key("hole_size"))
    );
}

#[test]
fn a_new_name_that_is_taken_or_an_old_one_that_is_not_there_changes_nothing() {
    let own = assembly();
    let (plate, pin) = (key("plate"), key("pin"));
    let gone = key("gone");
    let missing = |own: Result<ParametricModel, ModelError>| {
        assert!(matches!(own, Err(ModelError::Missing { .. })), "{own:?}");
    };
    let twice = |own: Result<ParametricModel, ModelError>, name: &Key| {
        assert_eq!(own.unwrap_err(), ModelError::Twice { name: name.clone() });
    };
    missing(own.with_part_renamed(&gone, &key("new")));
    twice(own.with_part_renamed(&plate, &pin), &pin);
    missing(own.with_body_renamed(&plate, &gone, &key("new")));
    missing(own.with_body_renamed(&gone, &gone, &key("new")));
    missing(own.with_step_renamed(&plate, &gone, &key("new")));
    missing(own.with_feature_renamed(&plate, &gone, &key("base"), &key("new")));
    twice(
        own.with_step_renamed(&plate, &key("base"), &key("hole")),
        &key("hole"),
    );
    // the name of a step in the tool of a later one
    twice(
        own.with_step_renamed(&plate, &key("base"), &key("tip")),
        &key("tip"),
    );
    missing(own.with_occurrence_renamed(&gone, &key("new")));
    twice(
        own.with_occurrence_renamed(&key("ground"), &key("bolt")),
        &key("bolt"),
    );
    let same = checked(&own);
    let same = same.with_part_renamed(&plate, &plate).unwrap();
    assert!(same.requirements().all(|(_, own)| !own.is_open()));
}

#[test]
fn stored_ids_come_back_and_ids_of_gone_things_do_not() {
    let own = plate_alone(vec![slot("slot", mm(15.0)), slot("other", mm(-15.0))]);
    let (plate, slot_name) = (key("plate"), key("slot"));
    let old = own.feature_id(&plate, &plate, &slot_name).unwrap();
    let own = own.without_feature(&plate, &slot_name).unwrap();
    let parts = |own: &ParametricModel| ModelParts {
        parameters: own.parameters().clone(),
        parts: own.parts().to_vec(),
        ..ModelParts::default()
    };
    let restore = |ids| ParametricModel::from_parts_with_ids(key("design"), parts(&own), ids);
    let back = restore(own.ids_snapshot()).unwrap();
    assert_eq!(back.ids_snapshot(), own.ids_snapshot());
    let again = back.with_feature(&plate, slot("slot", mm(15.0))).unwrap();
    let new = again.feature_id(&plate, &plate, &slot_name).unwrap();
    assert!(new > old, "{new} after {old}");

    // a thing without an id gets a new one
    let mut ids = own.ids_snapshot();
    let base = (plate.clone(), plate.clone(), key("base"));
    ids.features.entries.remove(&base).unwrap();
    let back = restore(ids.clone()).unwrap();
    let id = back.feature_id(&plate, &plate, &base.2).unwrap();
    assert_eq!(id.number().get(), ids.features.next);

    let fails = |change: &dyn Fn(&mut ModelIdsSnapshot)| {
        let mut ids = own.ids_snapshot();
        change(&mut ids);
        match restore(ids) {
            Err(ModelError::Ids(why)) => why,
            other => panic!("{other:?}"),
        }
    };
    let set =
        |id| move |ids: &mut ModelIdsSnapshot| *ids.parts.entries.get_mut("plate").unwrap() = id;
    assert!(matches!(
        fails(&set(0)),
        IdTableError::OutOfRange { id: 0, .. }
    ));
    assert!(matches!(
        fails(&set(2)),
        IdTableError::OutOfRange { id: 2, .. }
    ));
    let why = fails(&|ids| ids.params.next = 0);
    assert!(matches!(why, IdTableError::Next { next: 0, .. }));
    let why = fails(&|ids| ids.params.next = u32::MAX);
    assert!(matches!(why, IdTableError::Next { .. }));
    let why = fails(&|ids| ids.params.entries.values_mut().for_each(|own| *own = 1));
    assert!(matches!(why, IdTableError::Shared { id: 1, .. }));
    let why = fails(&|ids| {
        ids.parts.next = 9;
        ids.parts.entries.insert(key("ghost"), 5);
    });
    assert!(matches!(why, IdTableError::Unknown { .. }));
}

/// The reference after a way through JSON
fn stored<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(
    own: &T,
) -> T {
    let text = serde_json::to_string(own).unwrap();
    let back = serde_json::from_str(&text).unwrap();
    assert_eq!(*own, back, "{text}");
    back
}

fn top_of(model: &ParametricModel, at: &Solid) -> FaceRef {
    let plate = key("plate");
    let top = face("base").end();
    stored(&capture_face_ref(model, &plate, &plate, &top, Some(at)).unwrap())
}

fn near(a: V3, b: V3) -> bool {
    a.distance_to(b) < 1e-6
}

/// Two solids of the plate have a face where the other one does not, so places are compared
fn center(own: &FaceResolution) -> V3 {
    own.face.center()
}

fn disambiguated<T: std::fmt::Debug>(own: TopoResolution<T>) -> T {
    match own {
        TopoResolution::Disambiguated(own) => own,
        other => panic!("{other:?}"),
    }
}

#[test]
fn references_hold_on_to_their_faces_through_names_and_sizes() {
    let own = assembly();
    let plate = key("plate");
    let before = built(&own, "plate");
    let (hole, base) = (face("hole").side(0, 1), face("base"));
    let capture =
        |face: &FaceName| capture_face_ref(&own, &plate, &plate, face, Some(&before)).unwrap();
    let wall = stored(&capture(&hole));
    let looks = wall.fingerprint().unwrap();
    assert_eq!(looks.kind(), SurfaceKind::Cylinder);
    let is_six = |own: Option<f64>| own.is_some_and(|own| (own - 6.0).abs() < 1e-9);
    assert!(is_six(looks.radius()));
    let top = stored(&capture(&base.end()));
    let top_looks = top.fingerprint().unwrap();
    assert_eq!(top_looks.kind(), SurfaceKind::Flat);
    assert!(near(top_looks.outward().unwrap(), v3(0.0, 0.0, 1.0)));
    let rim = [&hole, &base.end()];
    let rim = capture_edge_ref(&own, &plate, &plate, rim, Some(&before)).unwrap();
    let rim = stored(&rim);
    assert_eq!(rim.fingerprint().unwrap().kind(), CurveKind::Round);
    assert!(is_six(rim.fingerprint().unwrap().radius()));
    let bare = stored(&capture_face_ref(&own, &plate, &plate, &hole, None).unwrap());
    assert!(bare.fingerprint().is_none());

    let frame = key("frame");
    let after = own
        .with_part_renamed(&plate, &frame)
        .and_then(|own| own.with_body_renamed(&frame, &frame, &key("core")))
        .and_then(|own| own.with_step_renamed(&frame, &key("base"), &key("slab")))
        .and_then(|own| own.with_step_renamed(&frame, &key("hole"), &key("bore_hole")))
        .and_then(|own| own.with_parameter(&key("bore"), mm(16.0)))
        .and_then(|own| own.with_parameter(&key("thick"), mm(14.0)))
        .unwrap();
    let solid = built(&after, "frame");
    for own in [&wall, &bare] {
        let TopoResolution::Exact(found) = resolve_face_ref(&after, &solid, own) else {
            panic!("the hole is there");
        };
        assert_eq!(found.name, face("bore_hole").side(0, 1));
        let surface = found.face.surface();
        assert!(matches!(
            surface,
            feruscad_kernel::Surface::Cylinder {
                radius: 8.0,
                hollow: true,
                ..
            }
        ));
    }
    let TopoResolution::Exact(found) = resolve_face_ref(&after, &solid, &top) else {
        panic!("the top is there");
    };
    assert_eq!(found.name, face("slab").end());
    assert!((center(&found).z - 14.0).abs() < 1e-9);
    let TopoResolution::Exact(found) = resolve_edge_ref(&after, &solid, &rim) else {
        panic!("the rim is there");
    };
    assert_eq!(
        found.names,
        [face("bore_hole").side(0, 1), face("slab").end()]
    );
    assert!(found.edge.is_closed());
    let feruscad_kernel::EdgeKind::Round { center, radius, .. } = found.edge.kind() else {
        panic!("{:?}", found.edge.kind());
    };
    assert!((radius - 8.0).abs() < 1e-9 && near(center, v3(0.0, 0.0, 14.0)));
}

#[test]
fn a_split_face_is_the_piece_that_is_clearly_where_it_was() {
    let own = plate_alone(Vec::new());
    let plate = key("plate");
    let top = top_of(&own, &built(&own, "plate"));
    let split = own.with_feature(&plate, slot("slot", of("at"))).unwrap();
    let solid = built(&split, "plate");
    let found = disambiguated(resolve_face_ref(&split, &solid, &top));
    assert!(near(center(&found), v3(-10.0, 0.0, 10.0)));
    assert!((found.face.area() - 1600.0).abs() < 1e-6);
    // without a look at it nobody can tell
    let top = face("base").end();
    let bare = capture_face_ref(&split, &plate, &plate, &top, None).unwrap();
    let TopoResolution::Ambiguous { candidates } = resolve_face_ref(&split, &solid, &bare) else {
        panic!("both can be it");
    };
    assert_eq!(candidates.len(), 2);
    let why = capture_face_ref(&split, &plate, &plate, &top, Some(&solid));
    assert!(matches!(why, Err(TopoRefError::Several { count: 2, .. })));
}

#[test]
fn a_split_in_the_middle_leaves_both_pieces_as_candidates() {
    let own = plate_alone(Vec::new());
    let plate = key("plate");
    let before = built(&own, "plate");
    let top = top_of(&own, &before);
    let sides = [&face("base").side(0, 4), &face("base").end()];
    let edge = capture_edge_ref(&own, &plate, &plate, sides, Some(&before)).unwrap();
    // also when it is a little off the middle
    for x in [0.0, 1.0, -2.0] {
        let split = own.with_feature(&plate, slot("slot", mm(x))).unwrap();
        let solid = built(&split, "plate");
        let TopoResolution::Ambiguous { candidates } = resolve_face_ref(&split, &solid, &top)
        else {
            panic!("both can be it");
        };
        let mut places: Vec<_> = candidates.iter().map(|own| center(own).x).collect();
        places.sort_by(f64::total_cmp);
        let half = [(x - 35.0) / 2.0, (x + 35.0) / 2.0];
        assert!((places[0] - half[0]).abs() < 1e-6 && (places[1] - half[1]).abs() < 1e-6);
        let TopoResolution::Ambiguous { candidates } = resolve_edge_ref(&split, &solid, &edge)
        else {
            panic!("both can be it");
        };
        assert_eq!(candidates.len(), 2);
    }
}

/// The piece of the top of the plate that is furthest along x
fn right_piece(own: &ParametricModel, solid: &Solid) -> FaceRef {
    let plate = key("plate");
    let topology = solid.topology().unwrap();
    let is_top = |own: &&feruscad_kernel::Face| (own.center().z - 10.0).abs() < 1e-6;
    let all = topology.faces().iter().filter(is_top);
    let right = all.max_by(|a, b| a.center().x.total_cmp(&b.center().x));
    let top = face("base").end();
    let own = capture_face_piece(own, &plate, &plate, &top, solid, right.unwrap());
    stored(&own.unwrap())
}

#[test]
fn a_piece_is_found_again_after_moves_and_new_sizes() {
    let plate = key("plate");
    let own = plate_alone(vec![slot("slot", of("at"))]);
    let right = right_piece(&own, &built(&own, "plate"));
    let find = |own: &ParametricModel| {
        let found = resolve_face_ref(own, &built(own, "plate"), &right);
        center(&disambiguated(found))
    };
    assert!(near(find(&own), v3(25.0, 0.0, 10.0)));
    let edited = own.with_parameter(&key("at"), mm(10.0)).unwrap();
    assert!(near(find(&edited), v3(22.5, 0.0, 10.0)));
    let wide = own.with_parameter(&key("width"), mm(90.0)).unwrap();
    assert!(near(find(&wide), v3(32.5, 0.0, 10.0)));
    let thick = own.with_parameter(&key("thick"), mm(80.0)).unwrap();
    assert!(near(find(&thick), v3(25.0, 0.0, 80.0)));
    for by in [3.0, 500.0] {
        let shift = Work::Move(PlannedTransform::Translate([mm(by), mm(by), mm(0.0)]));
        let moved = own.with_feature(&plate, step("shift", shift)).unwrap();
        assert!(near(find(&moved), v3(25.0 + by, by, 10.0)));
    }
    // now the left piece is where the right one was
    let shift = Work::Move(PlannedTransform::Translate([mm(35.0), mm(0.0), mm(0.0)]));
    let moved = own.with_feature(&plate, step("shift", shift)).unwrap();
    let found = resolve_face_ref(&moved, &built(&moved, "plate"), &right);
    assert!(matches!(found, TopoResolution::Ambiguous { .. }));
}

#[test]
fn a_piece_that_is_gone_is_not_the_one_that_is_left() {
    let own = plate_alone(vec![slot("slot", of("at"))]);
    let right = right_piece(&own, &built(&own, "plate"));
    // the slot takes all that was on its right
    let edited = own.with_parameter(&key("at"), mm(26.0)).unwrap();
    let found = resolve_face_ref(&edited, &built(&edited, "plate"), &right);
    let TopoResolution::Lost { reason } = found else {
        panic!("{found:?}");
    };
    assert_eq!(reason, LostReason::PieceGone);

    let shift = Work::Move(PlannedTransform::Translate([mm(29.5), mm(0.0), mm(0.0)]));
    let moved = edited
        .with_feature(&key("plate"), step("shift", shift))
        .unwrap();
    let solid = built(&moved, "plate");
    let survivor = top_of(&moved, &solid);
    let center = survivor.fingerprint().unwrap().center();
    assert!(near(center, v3(25.0, 0.0, 10.0)));
    let found = resolve_face_ref(&moved, &solid, &right);
    assert!(matches!(found, TopoResolution::Lost { .. }));
}

#[test]
fn an_edge_among_several_is_found_again() {
    let plate = key("plate");
    let own = plate_alone(vec![slot("slot", of("at"))]);
    let solid = built(&own, "plate");
    let names = [&face("base").side(0, 4), &face("base").end()];
    let why = capture_edge_ref(&own, &plate, &plate, names, Some(&solid));
    assert!(matches!(why, Err(TopoRefError::Several { count: 2, .. })));
    let chosen = solid.named_edges(names[0], names[1]).unwrap();
    let topology = solid.topology().unwrap();
    let edges = topology.edges().iter().filter(|own| {
        let own = own.chosen();
        let sides = own.sides_on(&solid).unwrap();
        let all = chosen.sides_on(&solid).unwrap();
        sides.iter().any(|own| all.contains(own))
    });
    let short = edges.min_by(|a, b| a.length().total_cmp(&b.length()));
    let short = short.unwrap();
    let own_ref = capture_edge_piece(&own, &plate, &plate, names, &solid, short).unwrap();
    let edited = own
        .with_step_renamed(&plate, &key("base"), &key("slab"))
        .and_then(|own| own.with_parameter(&key("at"), mm(12.0)))
        .unwrap();
    let solid = built(&edited, "plate");
    let found = disambiguated(resolve_edge_ref(&edited, &solid, &stored(&own_ref)));
    assert!((found.edge.length() - 13.0).abs() < 1e-6);
    // the names and the choice are ready for a round
    let radius = feruscad_kernel::Tolerance::default();
    assert!(solid.fillet(&found.chosen, 1.0, radius).is_ok());
}

#[test]
fn faces_of_gone_things_are_lost_for_a_reason() {
    let plate = key("plate");
    let own = plate_alone(vec![slot("slot", of("at"))]);
    let wall = face("slot").side(1, 4);
    let solid = built(&own, "plate");
    let wall = capture_face_ref(&own, &plate, &plate, &wall, Some(&solid)).unwrap();
    let lost =
        |own: &ParametricModel, reference: &FaceRef| match resolve_face_ref(own, &solid, reference)
        {
            TopoResolution::Lost { reason } => reason,
            other => panic!("{other:?}"),
        };
    let gone = own.without_feature(&plate, &key("slot")).unwrap();
    assert_eq!(
        lost(&gone, &wall),
        LostReason::FeatureDeleted(wall.feature())
    );
    // another step with that name is another step
    let again = gone.with_feature(&plate, slot("slot", of("at"))).unwrap();
    assert_eq!(
        lost(&again, &wall),
        LostReason::FeatureDeleted(wall.feature())
    );
    let mut ids = own.ids_snapshot();
    ids.parts.entries.clear();
    ids.bodies.entries.clear();
    ids.features.entries.clear();
    ids.sketches.entries.clear();
    let mut parts = own.parts().to_vec();
    parts[0].name = key("other");
    let parts = ModelParts {
        parameters: own.parameters().clone(),
        parts,
        ..ModelParts::default()
    };
    let other = ParametricModel::from_parts_with_ids(key("design"), parts, ids).unwrap();
    assert_eq!(lost(&other, &wall), LostReason::PartDeleted(wall.part()));

    // the slot moves off the plate at the side, and only one of its walls is left
    let edited = own.with_parameter(&key("at"), mm(27.0)).unwrap();
    let now = built(&edited, "plate");
    let walls = [1, 3].map(|n| {
        let name = face("slot").side(n, 4);
        let own = capture_face_ref(&own, &plate, &plate, &name, Some(&solid)).unwrap();
        resolve_face_ref(&edited, &now, &own)
    });
    let vanished = walls.iter().filter(|own| {
        matches!(
            own,
            TopoResolution::Lost {
                reason: LostReason::Vanished(_)
            }
        )
    });
    assert_eq!(vanished.count(), 1);
    let exact = |own: &&TopoResolution<_>| matches!(own, TopoResolution::Exact(_));
    assert_eq!(walls.iter().filter(exact).count(), 1);

    let missing = capture_face_ref(&own, &plate, &plate, &face("nothing"), None);
    assert!(matches!(missing, Err(TopoRefError::NoFeature { .. })));
    let missing = capture_face_ref(&own, &plate, &key("lid"), &face("base"), None);
    assert!(matches!(missing, Err(TopoRefError::NoBody { .. })));
}

#[test]
fn copies_of_a_pattern_and_imported_names_are_held_by_their_step() {
    let plate = key("plate");
    let drill = Work::Pattern(PlannedPattern {
        layout: Box::new(PatternLayout::Linear {
            count: Formula::number(3.0),
            step: [of("at"), mm(0.0), mm(0.0)],
            centered: true,
        }),
        op: PatternOp::Cut(Operand::Prism {
            on: PlannedPlane::xy(),
            sketch: circle(mm(0.0), mm(0.0), mm(3.0)),
            height: mm(40.0),
        }),
    });
    let own = plate_alone(vec![step("holes", drill)]);
    let last = face("holes[2]").side(0, 1);
    let solid = built(&own, "plate");
    let last = capture_face_ref(&own, &plate, &plate, &last, Some(&solid)).unwrap();
    assert_eq!(*last.source(), FaceSource::Copy(2));
    let edited = own
        .with_step_renamed(&plate, &key("holes"), &key("row"))
        .and_then(|own| own.with_parameter(&key("at"), mm(20.0)))
        .unwrap();
    let found = resolve_face_ref(&edited, &built(&edited, "plate"), &stored(&last));
    let TopoResolution::Exact(found) = found else {
        panic!("{found:?}");
    };
    assert_eq!(found.name, face("row[2]").side(0, 1));
    assert!((center(&found).x - 20.0).abs() < 1e-6);

    let bought = block(v3(20.0, 10.0, 6.0), BoxPosition::Center(V3::default()))
        .unwrap()
        .named("cover")
        .unwrap();
    let first = FirstFeature {
        name: key("bought"),
        work: FirstWork::Imported(Arc::new(bought)),
    };
    let own = model(ModelParts {
        parts: vec![PlannedPart::single(key("box"), first, Vec::new())],
        ..ModelParts::default()
    });
    let part = key("box");
    let top = face("cover").end();
    let top = capture_face_ref(&own, &part, &part, &top, Some(&built(&own, "box"))).unwrap();
    assert_eq!(*top.source(), FaceSource::Imported("cover".into()));
    let renamed = own
        .with_step_renamed(&part, &key("bought"), &key("stock"))
        .unwrap();
    let found = resolve_face_ref(&renamed, &built(&renamed, "box"), &stored(&top));
    let TopoResolution::Exact(found) = found else {
        panic!("{found:?}");
    };
    assert_eq!(found.name, face("cover").end());
    // it is not the name of a step
    let cover = own.with_step_renamed(&part, &key("cover"), &key("lid"));
    assert!(matches!(cover, Err(ModelError::Missing { .. })));
    let taken = own.with_step_renamed(&part, &key("bought"), &key("cover"));
    let name = key("cover");
    assert_eq!(taken.unwrap_err(), ModelError::Twice { name });
}

#[test]
fn widening_a_grid_preserves_the_cell_of_a_face_and_its_rim() {
    let holes = Work::Pattern(PlannedPattern {
        layout: Box::new(PatternLayout::Grid {
            cols: of("cols"),
            rows: Formula::number(2.0),
            step_x: [mm(12.0), mm(0.0), mm(0.0)],
            step_y: [mm(0.0), mm(12.0), mm(0.0)],
            centered: true,
            row_stagger: None,
        }),
        op: PatternOp::Cut(Operand::Prism {
            on: PlannedPlane::xy(),
            sketch: circle(mm(0.0), mm(0.0), mm(2.0)),
            height: mm(40.0),
        }),
    });
    let parameters = Parameters::new(vec![
        (key("cols"), Formula::number(2.0)),
        (key("width"), mm(60.0)),
        (key("thick"), mm(10.0)),
    ])
    .unwrap();
    let own = model(ModelParts {
        parameters,
        parts: vec![plate(vec![step("holes", holes)])],
        ..ModelParts::default()
    });
    let part = key("plate");
    let solid = built(&own, "plate");
    let wall = face("holes[2]").side(0, 1);
    let top = face("base").end();
    let picked = capture_face_ref(&own, &part, &part, &wall, Some(&solid)).unwrap();
    let rim = capture_edge_ref(&own, &part, &part, [&wall, &top], Some(&solid)).unwrap();
    let wide = own
        .with_parameter(&key("cols"), Formula::number(3.0))
        .unwrap();
    let solid = built(&wide, "plate");
    let expected = face("holes[3]").side(0, 1);
    let found = resolve_face_ref(&wide, &solid, &stored(&picked));
    assert!(matches!(found, TopoResolution::Exact(own) if own.name == expected));
    let found = resolve_edge_ref(&wide, &solid, &stored(&rim));
    assert!(matches!(found, TopoResolution::Exact(own) if own.names.contains(&expected)));

    let mut legacy = serde_json::to_value(picked).unwrap();
    legacy["source"] = serde_json::json!({ "copy": 2 });
    let legacy: FaceRef = serde_json::from_value(legacy).unwrap();
    let found = resolve_face_ref(&wide, &solid, &legacy);
    assert!(matches!(found, TopoResolution::Lost { .. }));
}

#[test]
fn an_imported_alias_cannot_redirect_a_step_or_an_edge() {
    let own = plate_alone(vec![pocket("hole", circle(mm(0.0), mm(0.0), mm(3.0)))]);
    let part = key("plate");
    let solid = built(&own, "plate");
    let wall = face("hole").side(0, 1);
    let top = face("base").end();
    let picked = capture_face_ref(&own, &part, &part, &wall, None).unwrap();
    let rim = capture_edge_ref(&own, &part, &part, [&wall, &top], None).unwrap();
    let mut text = serde_json::to_value(picked).unwrap();
    let base = own.feature_id(&part, &part, &key("base")).unwrap();
    text["feature"] = serde_json::json!(base.number());
    text["source"] = serde_json::json!({ "imported": "hole" });
    let mut edge = serde_json::to_value(rim).unwrap();
    edge["faces"][0] = text.clone();
    let picked: FaceRef = serde_json::from_value(text).unwrap();
    let rim: EdgeRef = serde_json::from_value(edge).unwrap();
    assert!(picked.name_in(&own).is_err());
    let found = resolve_face_ref(&own, &solid, &picked);
    assert!(matches!(found, TopoResolution::Lost { .. }));
    let found = resolve_edge_ref(&own, &solid, &rim);
    assert!(matches!(found, TopoResolution::Lost { .. }));
}

#[test]
fn a_reference_with_impossible_values_is_refused() {
    let own = plate_alone(Vec::new());
    let top = top_of(&own, &built(&own, "plate"));
    let text = serde_json::to_string(&top).unwrap();
    for (from, to) in [
        ("\"part\":1", "\"part\":0"),
        ("\"area\":2400.0", "\"area\":-1.0"),
        ("\"outward\":[0.0,0.0,1.0]", "\"outward\":[0.0,0.0,2.0]"),
        ("\"alike\":1", "\"alike\":2"),
        ("\"end\"", "{\"side\":{\"n\":4,\"of\":4}}"),
        ("\"face\"", "\"unknown\":1,\"face\""),
    ] {
        assert!(text.contains(from), "{from} in {text}");
        let text = text.replacen(from, to, 1);
        assert!(serde_json::from_str::<FaceRef>(&text).is_err(), "{to}");
    }
}

/// The step `block` with a hole from its top, as an operand of a recipe
fn drilled_block() -> Operand {
    Operand::Construction(Box::new(PlannedBody {
        name: key("stock"),
        first: pad("block", rectangle(mm(0.0), mm(20.0), mm(20.0)), of("thick")),
        then: vec![step(
            "hole",
            Work::Pocket {
                on: Support::Face(face("block").end()),
                sketch: circle(mm(0.0), mm(0.0), mm(3.0)),
                depth: Depth::Through,
            },
        )],
    }))
}

fn recipe(part: PlannedPart) -> ParametricModel {
    model(ModelParts {
        parameters: sizes(&[("thick", 10.0)]),
        parts: vec![part],
        ..ModelParts::default()
    })
}

#[test]
fn a_recipe_and_its_steps_keep_their_ids_and_geometry() {
    let shape = PlannedSolid::stock(drilled_block());
    let open = SolidEdit::RemoveFaces {
        faces: vec![Face(face("body").side(0, 1))],
    };
    let mut body = SolidRecipe::of(key("body"), shape);
    body.then.push((key("plug"), open));
    let part = PlannedPart::from_recipes(key("part"), vec![(key("part"), body)]).unwrap();
    let own = recipe(part);
    let part = key("part");
    let after = own
        .with_step_renamed(&part, &key("body"), &key("solid"))
        .and_then(|own| own.with_step_renamed(&part, &key("plug"), &key("filled")))
        .and_then(|own| own.with_part_renamed(&part, &key("lid")))
        .unwrap();
    assert_eq!(numbers(&own), numbers(&after));
    let lid = key("lid");
    for (old, new) in [("body", "solid"), ("plug", "filled")] {
        let old = own.feature_id(&part, &part, &key(old)).unwrap();
        assert_eq!(Some(old), after.feature_id(&lid, &lid, &key(new)));
    }
    let recipe = after.part(&lid).unwrap().first_recipe().unwrap();
    let SolidEdit::RemoveFaces { faces } = &recipe.then[0].1 else {
        panic!("expected removal")
    };
    assert_eq!(*faces, [Face(face("solid").side(0, 1))]);
}

fn lap(stock: PlannedSolid, wall: FaceName) -> PlannedSolid {
    stock.edited(SolidEdit::Lap {
        side: joinery::Side::Back,
        start: On(PlannedPlane::xy()),
        end: On(PlannedPlane::xy()),
        wall: LapWall::Named { face: Face(wall) },
        thickness: mm(2.0).into(),
        clearance: mm(0.1).into(),
        cut: mm(1.0).into(),
        tip: mm(1.0).into(),
    })
}

fn joined(body: PlannedSolid) -> ParametricModel {
    let part = PlannedPart::from_recipes(
        key("part"),
        vec![(key("part"), SolidRecipe::of(key("body"), body))],
    )
    .unwrap();
    recipe(part)
}

fn lap_stock(operand: &PlannedSolid, expected: FaceName) -> &PlannedBody {
    let SolidOp::Edited { base, edit } = operand else {
        panic!("expected a lap")
    };
    let SolidEdit::Lap { wall, .. } = edit.as_ref() else {
        panic!("expected a lap")
    };
    assert_eq!(
        *wall,
        LapWall::Named {
            face: Face(expected)
        }
    );
    let SolidOp::Stock { solid } = base.0.as_ref() else {
        panic!("expected stock")
    };
    let Operand::Construction(tool) = &solid.0 else {
        panic!("expected construction")
    };
    tool
}

fn stock(name: &str) -> PlannedSolid {
    let mut operand = drilled_block();
    let Operand::Construction(body) = &mut operand else {
        unreachable!();
    };
    body.first.name = key(name);
    body.then.clear();
    PlannedSolid::stock(operand)
}

#[test]
fn a_skin_reference_and_the_edited_stock_have_separate_face_names() {
    use feruscad_files::parametric::surface_detail::{
        DetailSide, PlannedSkin, SkinReach, SkinSource, SurfaceDetail,
    };
    use feruscad_files::parametric::terms::{Outline, Point, Positive, Way};

    let shape = |outer: &str, inner: &str| {
        let detail = SurfaceDetail::Drawn {
            drawing: Outline(circle(mm(0.), mm(0.), mm(1.)).into()),
            on: PlannedSkin {
                of: SkinSource::Solid {
                    solid: lap(stock(inner), face(inner).side(0, 4)).into(),
                },
                at: Point([mm(10.), mm(0.), mm(5.)]),
                up: Way(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
                reach: SkinReach::Face,
            },
            side: DetailSide::Raised,
            depth: Positive(mm(0.2)),
        };
        let edited = stock(outer).edited(SolidEdit::Detail { detail });
        lap(edited, face(outer).side(0, 4))
    };
    let own = joined(shape("block", "block"));
    let part = key("part");
    for (index, outer, inner) in [(0, "brick", "block"), (1, "block", "brick")] {
        let after = own
            .with_operand_step_renamed(&part, &part, index, &key("block"), &key("brick"))
            .unwrap();
        let recipe = after.part(&part).unwrap().first_recipe().unwrap();
        assert_eq!(recipe.first, shape(outer, inner));
    }
}

#[test]
fn duplicate_recipe_steps_need_an_operand_and_only_its_wall_follows() {
    let stock = || {
        lap(
            PlannedSolid::stock(drilled_block()),
            face("block").side(0, 4),
        )
    };
    let own = joined(stock().with(Boolean::Join, stock()));
    let part = key("part");
    let (from, to) = (key("block"), key("brick"));
    let ambiguous = own.with_step_renamed(&part, &from, &to);
    assert!(matches!(ambiguous, Err(ModelError::Twice { .. })));
    let after = own
        .with_operand_step_renamed(&part, &part, 0, &from, &to)
        .unwrap();
    let recipe = after.part(&part).unwrap().first_recipe().unwrap();
    let SolidOp::Boolean { base, tools, .. } = &recipe.first else {
        panic!("expected two operands");
    };
    for (node, name) in [(base, "brick"), (&tools[0], "block")] {
        let body = lap_stock(&node.0, face(name).side(0, 4));
        assert_eq!(body.first.name, key(name));
        assert_eq!(body.then[0].faces(), [&face(name).end()]);
    }
}

#[test]
fn a_lap_wall_cannot_gain_or_lose_a_boolean_operand_on_rename() {
    let part = key("part");
    for (left, right, wall, to) in [
        ("a", "b", "b", "b"),
        ("a", "b", "a", "b"),
        ("block", "block", "block", "left_block"),
    ] {
        for nested in [false, true] {
            let base = if nested {
                stock(left).with(Boolean::Join, stock("middle"))
            } else {
                stock(left)
            };
            let own = joined(lap(
                base.with(Boolean::Join, stock(right)),
                face(wall).side(0, 4),
            ));
            let result = own.with_operand_step_renamed(&part, &part, 0, &key(left), &key(to));
            assert!(matches!(result, Err(ModelError::Twice { .. })));
        }
    }
}

#[test]
fn a_lap_wall_keeps_its_pattern_index_after_a_rename() {
    let mut stock = drilled_block();
    let Operand::Construction(body) = &mut stock else {
        unreachable!();
    };
    let pattern = PlannedPattern::new(
        PatternLayout::Linear {
            count: Formula::number(3.0),
            step: [mm(5.0), mm(0.0), mm(0.0)],
            centered: true,
        },
        PatternOp::Cut(Operand::Prism {
            on: PlannedPlane::xy(),
            sketch: circle(mm(0.0), mm(0.0), mm(1.0)),
            height: mm(20.0),
        }),
    );
    body.then = vec![step("holes", Work::Pattern(pattern))];
    let own = joined(lap(PlannedSolid::stock(stock), face("holes[2]").side(0, 1)));
    let part = key("part");
    let after = own
        .with_step_renamed(&part, &key("holes"), &key("renamed_holes"))
        .unwrap();
    let recipe = after.part(&part).unwrap().first_recipe().unwrap();
    let tool = lap_stock(&recipe.first, face("renamed_holes[2]").side(0, 1));
    assert_eq!(tool.then[0].name, key("renamed_holes"));
}

#[test]
fn a_step_in_the_stock_of_a_recipe_is_followed_by_the_walls_of_its_joints() {
    let own = joined(lap(
        PlannedSolid::stock(drilled_block()),
        face("block").side(0, 4),
    ));
    let part = key("part");
    let after = own
        .with_step_renamed(&part, &key("block"), &key("brick"))
        .unwrap();
    assert_eq!(own.ids_snapshot(), after.ids_snapshot());
    let recipe = after.part(&part).unwrap().first_recipe().unwrap();
    let tool = lap_stock(&recipe.first, face("brick").side(0, 4));
    assert_eq!(tool.first.name, key("brick"));
    assert_eq!(tool.then[0].faces(), [&face("brick").end()]);
    for taken in ["hole", "body"] {
        let own = own.with_step_renamed(&part, &key("block"), &key(taken));
        assert_eq!(own.unwrap_err(), ModelError::Twice { name: key(taken) });
    }
    let own = capture_face_ref(&own, &part, &part, &face("block"), None);
    assert!(matches!(own, Err(TopoRefError::NoFeature { .. })));
}
