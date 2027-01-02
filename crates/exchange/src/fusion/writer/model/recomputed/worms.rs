//! Worms with plain shapes, as regions that a sweep turns on its way along the axis

use super::super::super::recipe::Curve;
use super::super::super::verify::close;
use super::super::gear::FIT;
use super::*;
use crate::{FusionEditability, FusionExportError, Outcome};
use feruscad_files::parametric::solid_op::{GearHand, ToothPlane};
use feruscad_files::parametric::{PlannedSolid, PlannedUndercut, PlannedWorm, WormMember};

const SIZES: [(&str, f64); 7] = [
    ("module", 2.),
    ("diameter", 16.),
    ("length", 22.),
    ("thickness", 8.),
    ("play", 0.2),
    ("aside", 5.),
    ("wide", 11.),
];

const EDITS: &[(&str, &[f64])] = &[
    ("module", &[1.6, 2.4]),
    ("diameter", &[13., 21.]),
    ("length", &[15., 27.]),
    ("thickness", &[5., 12.]),
    ("play", &[0., 0.5]),
    ("teeth", &[24.]),
];

fn spec() -> PlannedWorm {
    let sizes = [of("diameter"), of("length"), of("thickness")];
    PlannedWorm::new(of("teeth"), of("module"), of("play"), sizes)
}

fn member(spec: PlannedWorm, member: WormMember) -> PlannedSolid {
    PlannedSolid::Worm {
        spec: Box::new(spec),
        member,
    }
}

fn worm() -> PlannedSolid {
    member(spec(), WormMember::MeshedWorm)
}

fn moved(base: PlannedSolid, by: Vec<PlannedTransform>) -> PlannedSolid {
    base.moved(PlannedTransform::Compose(by))
}

fn shift(x: Formula, y: Formula, z: Formula) -> PlannedTransform {
    PlannedTransform::Translate([x, y, z])
}

fn turn(axis: CardinalAxis, angle: Formula) -> PlannedTransform {
    PlannedTransform::RotateAxis { axis, angle }
}

/// A prism between two levels of y around a place on the axis of the worm
fn prism(sketch: PlannedSketch, from: Formula, height: Formula) -> PlannedSolid {
    let flatness = Formula::number(1.) - (of("module") / of("diameter")).squared();
    let wheel = of("module") / flatness.sqrt() * of("teeth");
    let cardinal = PlannedDirection::Cardinal;
    let on = PlannedPlane::facing(
        [(wheel + of("diameter")) / 2., from, of("thickness") / 2.],
        cardinal(CardinalAxis::PosY),
    );
    PlannedSolid::stock(Operand::Prism {
        on: on.with_x(cardinal(CardinalAxis::PosX)),
        sketch,
        height,
    })
}

fn alone(solid: PlannedSolid) -> ParametricModel {
    let mut sizes = SIZES.map(|(name, own)| (key(name), mm(own))).to_vec();
    sizes.push((key("teeth"), Formula::number(20.)));
    sizes.push((key("lean"), Formula::degrees(25.)));
    let parts = ModelParts {
        parameters: Parameters::new(sizes).unwrap(),
        parts: vec![PlannedPart::from_steps(
            key("part"),
            key("screw"),
            solid,
            vec![],
        )],
        ..ModelParts::default()
    };
    ParametricModel::new(key("design"), parts).unwrap()
}

fn recipe(model: &ParametricModel) -> Recipe {
    let rebuilt = model.rebuild().unwrap();
    let source = model.parts()[0].first_recipe().unwrap();
    let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
    let made = super::super::translate_solids(model, source, solid);
    made.unwrap_or_else(|why| panic!("{why:?}")).recipe
}

/// Replays the one recipe with each value, and writes the file for the sizes of now
fn assert_solid(label: &str, model: &ParametricModel, edits: &[(&str, &[f64])]) {
    let rebuilt = model.rebuild().unwrap();
    let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict);
    let file = file.unwrap_or_else(|why| panic!("{label}: {why:#?}"));
    assert_eq!(file.editability, FusionEditability::EditableHistory);
    let now = recipe(model);
    let mut wrong = Vec::new();
    for (name, values) in edits {
        for &value in *values {
            let id = now.parameter(name).expect("the file has the parameter");
            let own = match now.named(id).kind() {
                Kind::Length => mm(value),
                Kind::Angle => Formula::degrees(value),
                Kind::Number => Formula::number(value),
            };
            let source = model.with_parameter(&key(name), own).unwrap();
            let source = source.rebuild().unwrap();
            let source = &source.parts()[0].single_body().unwrap().solid;
            let file = replay::solid(&changed(&now, now.named(id).name(), value));
            let file = file.unwrap_or_else(|why| panic!("{label}, {name} = {value}: {why:?}"));
            if let Err(why) = close(source, &file, FIT) {
                wrong.push(format!("{name} = {value}: {why:#}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{label}: {wrong:#?}");
}

#[test]
fn worms_follow_their_sizes() {
    assert_solid("worm", &alone(worm()), EDITS);
}

#[test]
fn worms_of_all_forms_follow_their_sizes() {
    let edits: &[(&str, &[f64])] = &[
        ("module", &[2.4]),
        ("length", &[27.]),
        ("thickness", &[12.]),
    ];
    let left = PlannedWorm {
        hand: GearHand::Left,
        ..spec()
    };
    assert_solid("left", &alone(member(left, WormMember::MeshedWorm)), edits);
    let other = PlannedWorm {
        measured: ToothPlane::Transverse,
        pressure_angle: Formula::degrees(25.).into(),
        clearance: Formula::number(0.15).into(),
        worm_bore: Some((of("module") * 2.).into()),
        ..spec()
    };
    assert_solid(
        "bored",
        &alone(member(other, WormMember::MeshedWorm)),
        edits,
    );
    // a worm that stands alone has no wheel whose thickness could turn it
    let edits = &edits[..2];
    assert_solid("upright", &alone(member(spec(), WormMember::Worm)), edits);
}

#[test]
fn a_worm_section_keeps_its_angle() {
    let model = alone(worm());
    let now = recipe(&model);
    let drawn = |recipe: &Recipe| {
        let mut sketches = recipe.steps().filter_map(|step| match step {
            Step::Swept { sketch, .. } => Some(recipe.sketch_of(*sketch).clone()),
            _ => None,
        });
        let sketch = sketches.next().expect("the worm is swept");
        let starts = sketch.curves().filter_map(|(_, curve)| match curve {
            Curve::Arc { start, .. } => Some(sketch.place(start)),
            _ => None,
        });
        starts.collect::<Vec<_>>()
    };
    let before = drawn(&now);
    assert_eq!(
        before.len(),
        12,
        "two flanks of five arcs, a crest and a root"
    );
    for (name, value) in [("length", 27.), ("thickness", 12.), ("thickness", 5.)] {
        let after = drawn(&changed(&now, name, value));
        assert_eq!(before.len(), after.len());
        let moves = before.iter().zip(&after);
        let moves: Vec<_> = moves.map(|(a, b)| [b[0] - a[0], b[1] - a[1]]).collect();
        for own in &moves {
            let far = (own[0] - moves[0][0])
                .abs()
                .max((own[1] - moves[0][1]).abs());
            assert!(far < 1e-6, "{name} = {value} turns the section by {far} mm");
        }
    }
}

#[test]
fn worms_with_shafts_and_cuts_follow_their_sizes() {
    let shaft = prism(
        circle(4.),
        -of("length") / 2. - mm(6.),
        of("length") + mm(12.),
    );
    let flat = prism(square(24.), of("length") / 2. - mm(4.), mm(12.));
    let solid = worm().with(Boolean::Join, shaft).with(Boolean::Cut, flat);
    let edits: &[(&str, &[f64])] = &[("module", &[2.3]), ("length", &[19.])];
    assert_solid("shaft", &alone(solid), edits);
}

#[test]
fn moved_worms_follow_their_sizes() {
    let upright = moved(
        worm(),
        vec![
            shift(of("aside"), -of("aside"), mm(3.)),
            turn(CardinalAxis::PosX, Formula::degrees(90.)),
            shift(mm(0.), of("aside"), mm(1.)),
        ],
    );
    let edits: &[(&str, &[f64])] = &[("aside", &[-3., 9.]), ("module", &[2.2])];
    assert_solid("upright", &alone(upright), edits);
    let spun = moved(worm(), vec![turn(CardinalAxis::PosY, of("lean"))]);
    assert_solid("spun", &alone(spun), &[("lean", &[10., 70., -200.])]);
}

#[test]
fn plain_solids_follow_their_sizes_without_a_worm() {
    let upright = |sketch, height| {
        PlannedSolid::stock(Operand::Prism {
            on: PlannedPlane::xy(),
            sketch,
            height,
        })
    };
    let leaning = moved(
        upright(circle(5.), of("length")),
        vec![
            turn(CardinalAxis::PosX, of("lean")),
            shift(mm(0.), of("aside"), mm(0.)),
        ],
    );
    let edits: &[(&str, &[f64])] = &[
        ("lean", &[70., -200.]),
        ("aside", &[-4., 12.]),
        ("length", &[9.]),
    ];
    assert_solid("leaning", &alone(leaning), edits);

    let block = || upright(square(20.), of("thickness"));
    let raised = vec![shift(of("aside"), mm(3.), mm(4.))];
    let steps = block().with(Boolean::Join, moved(block(), raised));
    let edits: &[(&str, &[f64])] = &[("aside", &[-6., 11.]), ("thickness", &[5., 12.])];
    assert_solid("joined", &alone(steps), edits);
}

fn refusal(solid: PlannedSolid) -> Vec<crate::Transfer> {
    let model = alone(solid);
    let rebuilt = model.rebuild().unwrap();
    match crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict) {
        Err(FusionExportError::StrictHistoryRefused { reasons, .. }) => reasons,
        other => panic!("{:?}", other.map(|own| own.editability)),
    }
}

fn assert_refused(reasons: &[crate::Transfer], words: &str) {
    let is_named = |own: &crate::Transfer| {
        let text = own.consequence.as_deref();
        own.reason == "replay_refused" && text.is_some_and(|own| own.contains(words))
    };
    assert!(reasons.iter().any(is_named), "{reasons:#?}");
}

#[test]
fn worms_that_the_file_cannot_follow_are_refused() {
    let reasons = refusal(moved(worm(), vec![turn(CardinalAxis::PosX, of("lean"))]));
    assert_refused(
        &reasons,
        "a rotation that follows parameters tilts the worm",
    );
    let double = PlannedWorm {
        starts: Formula::number(2.).into(),
        ..spec()
    };
    let reasons = refusal(member(double, WormMember::MeshedWorm));
    assert_refused(&reasons, "a worm with more than one thread is unsupported");
}

#[test]
fn a_wheel_is_refused_by_its_name() {
    let wheel = member(spec(), WormMember::Wheel);
    let reasons = refusal(wheel.with(Boolean::Join, prism(circle(4.), mm(0.), mm(4.))));
    let names: Vec<_> = reasons.iter().map(|own| own.reason).collect();
    assert!(names.contains(&"worm_wheel"), "{names:?}");
    assert!(!names.contains(&"unknown_kernel_shape"), "{names:?}");
}

#[test]
fn a_shaft_follows_its_worm_in_either_order() {
    let shaft = || prism(circle(4.), -of("length") / 2. - mm(6.), of("length"));
    let edits: &[(&str, &[f64])] = &[("module", &[2.3]), ("diameter", &[18.])];
    for (label, solid) in [
        ("worm first", worm().with(Boolean::Join, shaft())),
        ("shaft first", shaft().with(Boolean::Join, worm())),
    ] {
        assert_solid(label, &alone(solid), edits);
    }
}

#[test]
fn a_wheel_that_the_source_refuses_is_reported() {
    let notes = |spec| {
        let rebuilt = alone(member(spec, WormMember::MeshedWorm))
            .rebuild()
            .unwrap();
        let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
        let notes = file.transfers.into_iter();
        let notes = notes.filter(|own| own.reason == "undercut_not_refused");
        notes.map(|own| own.item).collect::<Vec<_>>()
    };
    assert_eq!(notes(spec()), ["screw"]);
    let undercut = PlannedWorm {
        undercut: PlannedUndercut::Allowed,
        ..spec()
    };
    assert_eq!(notes(undercut), [""; 0]);
}

/// A circle beside a datum, whose middle is at the place that the last rules give
fn beside_datum(rules: Vec<PlannedRule>) -> PlannedSketch {
    let points = [("datum", 0.), ("middle", 5.)];
    let datum = PlannedRule::At {
        point: key("datum"),
        x: mm(0.),
        y: of("play") - mm(0.2),
    };
    PlannedSketch::new(
        points
            .map(|(name, x)| PlannedPoint {
                name: key(name),
                near: v2(x, 0.),
            })
            .to_vec(),
        std::iter::once(datum).chain(rules).collect(),
        PlannedLoop::Circle {
            center: key("middle"),
            radius: mm(3.),
        },
        vec![],
    )
    .unwrap()
}

/// The same extrusion that sizes tilt, as a solid operation and as the steps of a plain body
fn tilted_twice(sketch: &PlannedSketch) -> [ParametricModel; 2] {
    let by = || turn(CardinalAxis::PosX, of("lean"));
    let solid = PlannedSolid::stock(Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: sketch.clone(),
        height: of("length"),
    });
    let first = FirstFeature {
        name: key("screw"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch: sketch.clone(),
            height: of("length"),
            origin: StepOrigin::Authored,
        },
    };
    let sizes = vec![
        ("play", mm(0.2)),
        ("aside", mm(5.)),
        ("length", mm(22.)),
        ("lean", Formula::degrees(25.)),
    ];
    [
        alone(moved(solid, vec![by()])),
        part(first, vec![step("tilt", Work::Move(by()))], sizes),
    ]
}

#[test]
fn a_tilted_circle_cannot_discard_a_sketch_relation() {
    let [a, b] = ["datum", "middle"].map(key);
    let sketch = beside_datum(vec![
        PlannedRule::DistanceX {
            a: a.clone(),
            b: b.clone(),
            offset: of("aside"),
        },
        PlannedRule::DistanceY {
            a,
            b,
            offset: mm(0.),
        },
    ]);
    for model in tilted_twice(&sketch) {
        let rebuilt = model.rebuild().unwrap();
        let why = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap_err();
        let why = format!("{why:?}");
        assert!(
            why.contains("unsupported Fusion sketch constraint"),
            "{why}"
        );
    }
}

#[test]
fn only_relations_that_the_file_holds_are_reported_as_kept() {
    let sketch = beside_datum(vec![PlannedRule::At {
        point: key("middle"),
        x: of("aside"),
        y: mm(0.),
    }]);
    for model in tilted_twice(&sketch) {
        let rebuilt = model.rebuild().unwrap();
        let file = crate::write_fusion(&rebuilt, &key("part"), HistoryMode::Strict).unwrap();
        let relations = file.transfers.iter();
        let relations = relations.filter(|own| own.property == "constraint");
        let found: Vec<_> = relations
            .map(|own| (own.item.as_str(), own.outcome, own.reason))
            .collect();
        let expected = [
            ("screw/1", Outcome::Unsupported, "sketch_relation_not_kept"),
            ("screw/2", Outcome::Translated, "sketch_relation"),
        ];
        assert_eq!(found, expected);
    }
}
