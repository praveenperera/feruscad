//! A model whose sizes follow from each other: what a change of one moves, and what files keep

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::{
    CardinalAxis, Check, Checker, Depth, EdgeName, FirstFeature, FirstWork, Formula, FormulaError,
    HistoryMode, IntentKind, ItemId, Key, Limit, ModelError, ModelParts, Occurrence,
    OccurrenceFace, Origin, Outcome, OutputFormat, Parameters, ParametricModel, PlannedBody,
    PlannedDirection, PlannedFeature, PlannedLoop, PlannedMate, PlannedMateRule, PlannedOutput,
    PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch,
    Purpose, RebuildError, Rebuilt, Status, StepOrigin, Support, Transfer, Work, WrittenOutput,
};
use feruscad_files::{StepModel, StepSchema, read_step};
use feruscad_kernel::{FaceName, Placement, PlaneName, Solid, Surface, Tolerance, V3, v2, v3};
use feruscad_units::{Quantity, Unit};

use super::support::{assert_near, plate, rod};

pub(crate) fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn point(name: &str, x: f64, y: f64) -> PlannedPoint {
    PlannedPoint {
        name: key(name),
        near: v2(x, y),
    }
}

/// A rectangle from the origin of the sketch, with its corners `a` to `d`
fn rectangle(width: Formula, depth: Formula) -> PlannedSketch {
    let zero = || Formula::mm(0.0);
    let level = |a, b| PlannedRule::Horizontal {
        a: key(a),
        b: key(b),
    };
    let upright = |a, b| PlannedRule::Vertical {
        a: key(a),
        b: key(b),
    };
    let long = |a, b, length| PlannedRule::Distance {
        a: key(a),
        b: key(b),
        length,
    };
    let corners = [
        ("a", 0.0, 0.0),
        ("b", 9.0, 0.0),
        ("c", 9.0, 9.0),
        ("d", 0.0, 9.0),
    ];
    PlannedSketch::new(
        corners.map(|(name, x, y)| point(name, x, y)).to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: zero(),
                y: zero(),
            },
            level("a", "b"),
            upright("b", "c"),
            level("d", "c"),
            upright("a", "d"),
            long("a", "b", width),
            long("a", "d", depth),
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        Vec::new(),
    )
    .unwrap()
}

fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![point("m", 0.0, 0.0)],
        vec![PlannedRule::At {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        Vec::new(),
    )
    .unwrap()
}

fn pad(name: &str, sketch: PlannedSketch, height: Formula) -> FirstFeature {
    FirstFeature {
        name: key(name),
        work: FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    }
}

fn later(name: &str, work: Work) -> PlannedFeature {
    PlannedFeature {
        name: key(name),
        work,
        origin: StepOrigin::Authored,
    }
}

fn hole(name: &str, on: FaceName, x: Formula, y: Formula, radius: Formula) -> PlannedFeature {
    later(
        name,
        Work::Pocket {
            on: Support::Face(on),
            sketch: circle(x, y, radius),
            depth: Depth::Through,
        },
    )
}

fn parameters() -> Parameters {
    let all = [
        ("width", Formula::mm(60.0)),
        ("depth", of("width") * Formula::number(2.0) / 3.0),
        ("thick", Formula::mm(10.0)),
        ("bore", Formula::mm(12.0)),
        ("wall", (of("depth") - of("bore")) / 2.0),
        ("corner", of("thick") / 2.0),
        ("play", Formula::mm(0.4)),
    ];
    Parameters::new(all.map(|(name, own)| (key(name), own)).to_vec()).unwrap()
}

/// A plate with a hole in its middle and a round corner, and a pin that a mate keeps in the hole
fn bracket() -> ParametricModel {
    ParametricModel::new(key("bracket"), bracket_parts()).unwrap()
}

fn bracket_parts() -> ModelParts {
    let base = face("base");
    let corner = EdgeName([base.side(1, 4), base.side(2, 4)]);
    let plate = PlannedPart::single(
        key("plate"),
        pad("base", rectangle(of("width"), of("depth")), of("thick")),
        vec![
            hole(
                "hole",
                base.end(),
                of("width") / 2.0,
                of("depth") / 2.0,
                of("bore") / 2.0,
            ),
            later(
                "soft",
                Work::Round {
                    edges: vec![corner],
                    radius: of("corner"),
                },
            ),
        ],
    );
    let zero = || Formula::mm(0.0);
    let slim = (of("bore") - of("play")) / 2.0;
    let pin = PlannedPart::single(
        key("pin"),
        pad("rod", circle(zero(), zero(), slim), of("thick") * 2.0),
        Vec::new(),
    );
    let there = |name: &str, part: &str, is_held| Occurrence {
        name: key(name),
        part: key(part),
        place: feruscad_kernel::Placement::STILL,
        is_held,
    };
    let side = |of: &str, face| OccurrenceFace { of: key(of), face };
    let needs = |name: &str, purpose, check| PlannedRequirement {
        name: key(name),
        purpose,
        reason: format!("{name} has to be so"),
        check,
    };
    let output = |name: &str, format| PlannedOutput {
        name: key(name),
        format,
    };
    ModelParts {
        parameters: parameters(),
        parts: vec![plate, pin],
        occurrences: vec![
            there("ground", "plate", true),
            there("left_pin", "pin", false),
        ],
        mates: vec![
            PlannedMate {
                name: key("in_hole"),
                stays: side("ground", face("hole").side(0, 1)),
                moves: side("left_pin", face("rod").side(0, 1)),
                rule: PlannedMateRule::Concentric,
            },
            PlannedMate {
                name: key("on_top"),
                stays: side("ground", face("base").end()),
                moves: side("left_pin", face("rod").end()),
                rule: PlannedMateRule::Distance(of("thick") / 2.0),
            },
        ],
        requirements: vec![
            needs(
                "strong_wall",
                Purpose::Manufacturing,
                Check::Formula {
                    left: of("wall"),
                    limit: Limit::AtLeast,
                    right: Formula::mm(8.0),
                },
            ),
            needs(
                "lets_the_pin_in",
                Purpose::Functional,
                Check::Diameter {
                    part: key("plate"),
                    face: face("hole").side(0, 1),
                    limit: Limit::AtLeast,
                    size: of("bore") - of("play"),
                },
            ),
            needs("holds_the_load", Purpose::Functional, Check::Outside),
        ],
        outputs: vec![
            output("cad", OutputFormat::Step(StepSchema::Ap242)),
            output("old_cad", OutputFormat::Step(StepSchema::Ap214)),
            output("freecad", OutputFormat::FreeCad),
        ],
    }
}

/// Where the round face of a hole is, and how wide
fn bore_of(solid: &Solid, name: &FaceName) -> (V3, f64) {
    match solid.named_surface(name).unwrap() {
        Surface::Cylinder { axis, radius, .. } => (axis.through, radius),
        other => panic!("{other:?}"),
    }
}

/// Keeps a file for checks in other programs
pub(crate) fn kept(name: &str, bytes: &[u8]) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("history-roundtrip");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), bytes).unwrap();
}

fn read(written: &WrittenOutput) -> StepModel {
    read_step(&written.bytes, Tolerance::STANDARD).unwrap()
}

fn outcome(all: &[Transfer], what: IntentKind, of: ItemId) -> (Origin, Outcome) {
    let mut found = all.iter().filter(|own| own.what == what && own.of == of);
    let own = found.next().unwrap_or_else(|| panic!("{what:?} of {of}"));
    assert!(found.next().is_none(), "{what:?} of {of} twice");
    (own.origin, own.outcome)
}

/// The plate and the pin where the sizes want them
#[track_caller]
fn assert_built(built: &Rebuilt, [width, thick]: [f64; 2]) {
    let depth = width * 2.0 / 3.0;
    let plate = built.part(&key("plate")).unwrap().single_body().unwrap();
    let size = plate.solid.bounds().size();
    for (found, wanted) in [(size.x, width), (size.y, depth), (size.z, thick)] {
        assert_near(found, wanted, 1e-9);
    }
    let (at, radius) = bore_of(&plate.solid, &face("hole").side(0, 1));
    assert_near(at.x, width / 2.0, 1e-9);
    assert_near(at.y, depth / 2.0, 1e-9);
    assert_near(radius, 6.0, 1e-9);
    // the round follows its two walls to the corner between them
    let (at, radius) = bore_of(&plate.solid, &face("soft"));
    assert_near(radius, thick / 2.0, 1e-9);
    assert_near(at.x, width - radius, 1e-9);
    assert_near(at.y, depth - radius, 1e-9);
    let pin = built.place(&key("left_pin")).unwrap();
    let foot = pin.point(v3(0.0, 0.0, 0.0));
    assert_near(foot.x, width / 2.0, 1e-6);
    assert_near(foot.y, depth / 2.0, 1e-6);
    // its top is half a plate above the plate, and it is two plates long
    assert_near(foot.z, thick * 1.5 - thick * 2.0, 1e-6);
}

#[test]
fn another_width_moves_the_hole_the_round_the_mated_pin_and_the_files() {
    let model = bracket();
    let built = model.rebuild().unwrap();
    assert_built(&built, [60.0, 10.0]);
    for (width, thick) in [(60.0, 10.0), (90.0, 16.0)] {
        let model = model
            .with_parameter(&key("width"), Formula::mm(width))
            .and_then(|own| own.with_parameter(&key("thick"), Formula::mm(thick)))
            .unwrap();
        let built = model.rebuild().unwrap();
        assert_built(&built, [width, thick]);
        for output in ["cad", "old_cad"] {
            let written = built.write(&key(output)).unwrap();
            kept(&format!("bracket-{width}-{output}.step"), &written.bytes);
            let back = read(&written);
            let names: Vec<&str> = back.bodies.iter().map(|own| &*own.name).collect();
            assert_eq!(names, ["plate", "pin"]);
            let pin = &back.bodies[1];
            let foot = pin.copies[0].place.point(v3(0.0, 0.0, 0.0));
            assert_near(foot.x, width / 2.0, 1e-6);
            assert_near(foot.y, width / 3.0, 1e-6);
            // and the ids of the model are those of the file
            let ids = (pin.definition.as_str(), pin.copies[0].id.as_str());
            assert_eq!(ids, ("body-2", "occurrence-2"));
        }
        let written = built.write(&key("freecad")).unwrap();
        kept(&format!("bracket-{width}.FCStd"), &written.bytes);
        assert!(written.bytes.starts_with(b"PK"));
    }
}

#[test]
fn a_change_takes_every_verdict_away_until_somebody_looks_again() {
    let model = bracket();
    let status = |model: &ParametricModel, name: &str| model.status(&key(name)).unwrap().clone();
    assert_eq!(status(&model, "strong_wall"), Status::Unchecked);
    let built = model.rebuild().unwrap();
    // a rebuild measures what it can, and never answers for somebody else
    let checked = built.model();
    assert_eq!(status(checked, "lets_the_pin_in"), Status::Measured);
    assert_eq!(status(checked, "holds_the_load"), Status::Unchecked);
    let open = |model: &ParametricModel| -> Vec<String> {
        let all = model.open_requirements();
        all.map(|(own, _)| own.name.to_string()).collect()
    };
    assert_eq!(open(checked), ["holds_the_load"]);
    let tested = checked.with_claim(&key("holds_the_load"), "bench test 7", Ok(()));
    let tested = tested.unwrap();
    // the word of somebody is kept with their name, and closes nothing
    let claimed = Status::Claimed {
        by: "bench test 7".into(),
    };
    assert_eq!(status(&tested, "holds_the_load"), claimed);
    assert_eq!(open(&tested), ["holds_the_load"]);

    let changed = tested.with_parameter(&key("bore"), Formula::mm(26.0));
    let changed = changed.unwrap();
    for name in ["strong_wall", "lets_the_pin_in", "holds_the_load"] {
        assert!(
            matches!(
                status(&changed, name),
                Status::Invalidated {
                    held_before: true,
                    ..
                }
            ),
            "{name}"
        );
    }
    // a rebuild answers its own questions anew, and one of them has another answer now
    let built = changed.rebuild().unwrap();
    let Status::Failed { by, reason } = status(built.model(), "strong_wall") else {
        panic!("{:?}", status(built.model(), "strong_wall"));
    };
    assert_eq!(by, Checker::Rebuild);
    assert!(reason.contains("wall is 7mm"), "{reason}");
    let load = status(built.model(), "holds_the_load");
    let Status::Invalidated { by_change, .. } = &load else {
        panic!("{load:?}");
    };
    assert_eq!(by_change, "bore = 26mm");
    assert_eq!(open(built.model()), ["strong_wall", "holds_the_load"]);
    // the way back to the old size does not bring the old verdict back
    let back = built
        .model()
        .with_parameter(&key("bore"), Formula::mm(12.0));
    let back = back.unwrap().rebuild().unwrap();
    assert_eq!(status(back.model(), "holds_the_load"), load);
    // and nobody can answer what a rebuild measures
    let forged = tested.with_claim(&key("strong_wall"), "me", Ok(()));
    assert!(matches!(forged, Err(ModelError::Measured { .. })));
}

/// What a rebuild says about one comparison
fn judged(left: Formula, limit: Limit, right: Formula) -> Status {
    judged_with(Vec::new(), left, limit, right)
}

/// The same with more parameters
fn judged_with(more: Vec<(Key, Formula)>, left: Formula, limit: Limit, right: Formula) -> Status {
    let name = key("limit");
    let mut all = parameters().formulas().to_vec();
    all.extend(more);
    let own = ModelParts {
        parameters: Parameters::new(all).unwrap(),
        requirements: vec![PlannedRequirement {
            name: name.clone(),
            purpose: Purpose::Functional,
            reason: "a limit".into(),
            check: Check::Formula { left, limit, right },
        }],
        ..bracket_parts()
    };
    let model = ParametricModel::new(key("bracket"), own).unwrap();
    model
        .rebuild()
        .unwrap()
        .model()
        .status(&name)
        .unwrap()
        .clone()
}

#[test]
fn a_limit_allows_for_rounding_in_the_size_of_its_own_unit() {
    use Limit::{AtLeast, AtMost};
    let of_unit =
        |amount: f64, unit: &str| Formula::fixed(Quantity::of(amount, Unit::find(unit).unwrap()));
    // the unit, a value, and a limit just out of its reach
    for (unit, value, beyond) in [
        ("g", 0.0, 0.5),
        ("g", 0.5, 0.500_001),
        ("kg", 0.0, 0.000_5),
        ("g/cm3", 1.24, 1.25),
        ("mm", 8.0, 8.000_01),
        ("deg", 30.0, 30.000_01),
        ("s", 1.0, 1.000_01),
        ("mm2", 0.0, 0.000_001),
    ] {
        let own = |amount: f64| of_unit(amount, unit);
        let holds = |a: f64, limit, b: f64| judged(own(a), limit, own(b)) == Status::Measured;
        assert!(holds(value, AtLeast, value), "{value} {unit}");
        assert!(holds(value, AtMost, value), "{value} {unit}");
        assert!(holds(beyond, AtLeast, value), "{beyond} {unit}");
        assert!(holds(value, AtMost, beyond), "{beyond} {unit}");
        assert!(!holds(value, AtLeast, beyond), "{beyond} {unit}");
        assert!(!holds(beyond, AtMost, value), "{beyond} {unit}");
    }
    // 0.1 + 0.2 is a little more than 0.3 in every unit, and all of it taken away is not quite zero
    for unit in ["mm", "deg", "g", "s", "mm2"] {
        let own = |amount: f64| of_unit(amount, unit);
        let sum = || own(0.1) + own(0.2);
        assert_eq!(judged(sum(), AtMost, own(0.3)), Status::Measured, "{unit}");
        let rest = own(0.3) - own(0.1) - own(0.2);
        assert_eq!(judged(rest, AtLeast, own(0.0)), Status::Measured, "{unit}");
    }
    let Status::Failed { by, reason } = judged(of_unit(0.0, "g"), AtLeast, of_unit(0.5, "g"))
    else {
        panic!("nothing weighs half a gram");
    };
    assert_eq!(by, Checker::Rebuild);
    assert!(reason.contains("0g") && reason.contains("0.5g"), "{reason}");
}

#[test]
fn terms_that_cancel_out_leave_zero_whatever_they_measure() {
    use Limit::{AtLeast, AtMost};
    let unit = |unit: &str| Formula::fixed(Quantity::of(1.0, Unit::find(unit).unwrap()));
    let number = || Formula::number(1.0);
    // a plain number, and products and shares of units that have no name
    let kinds = [
        ("number", number()),
        ("g mm", unit("g") * unit("mm")),
        ("t m", unit("t") * unit("m")),
        ("g/mm", unit("g") / unit("mm")),
        ("deg/s", unit("deg") / unit("s")),
        ("1/m2", number() / unit("m2")),
        ("g", unit("g")),
    ];
    for (name, one) in kinds {
        let own = |amount: f64| one.clone() * amount;
        // -2.8e-17 of it
        let rest = || own(0.3) - own(0.1) - own(0.2);
        let holds = |a: Formula, limit, b: Formula| judged(a, limit, b) == Status::Measured;
        assert!(holds(rest(), AtLeast, own(0.0)), "{name}");
        assert!(holds(own(0.0), AtMost, rest()), "{name}");
        assert!(holds(own(0.5), AtLeast, own(0.5)), "{name}");
        // nothing that somebody could mean passes as rounding, also beside the same terms
        assert!(!holds(own(0.0), AtLeast, own(0.5)), "{name}");
        assert!(!holds(own(0.0), AtLeast, own(1e-6)), "{name}");
        assert!(!holds(rest(), AtLeast, own(1e-9)), "{name}");
        assert!(!holds(rest() - own(1e-9), AtLeast, own(0.0)), "{name}");
        // the terms can stand in a parameter, where only their rest is to be seen
        let judge = |right: Formula| {
            let more = vec![(key("rest"), rest())];
            judged_with(more, of("rest"), AtLeast, right)
        };
        assert_eq!(judge(own(0.0)), Status::Measured, "{name}");
        assert_ne!(judge(own(1e-9)), Status::Measured, "{name}");
    }
    // a division by nothing but rounding gives a huge number that no slack may excuse
    let nothing = || Formula::number(0.3) - Formula::number(0.1) - Formula::number(0.2);
    let huge = judged(number() / nothing(), AtLeast, number());
    assert_ne!(huge, Status::Measured);
}

#[test]
fn ids_stay_through_edits_and_new_names_and_no_id_comes_twice() {
    let model = bracket();
    let [wall, thick] = ["wall", "thick"].map(|name| model.param_id(&key(name)).unwrap());
    let renamed = model.with_parameter_renamed(&key("thick"), &key("height"));
    let renamed = renamed.unwrap();
    assert_eq!(renamed.param_id(&key("height")), Some(thick));
    assert_eq!(renamed.param_id(&key("wall")), Some(wall));
    assert_eq!(renamed.param_id(&key("thick")), None);
    // equations, steps and mates all follow the new name
    let taller = renamed.with_parameter(&key("height"), Formula::mm(16.0));
    assert_built(&taller.unwrap().rebuild().unwrap(), [60.0, 16.0]);
    let taken = model.with_parameter_renamed(&key("thick"), &key("wall"));
    assert!(matches!(
        taken,
        Err(ModelError::Formula {
            why: FormulaError::Twice { .. },
            ..
        })
    ));

    let (plate, soft) = (key("plate"), key("soft"));
    let round = model.parts()[0].single_body().unwrap().then[1].clone();
    let first = model.feature_id(&plate, &plate, &soft).unwrap();
    let without = model.without_feature(&plate, &soft).unwrap();
    assert_eq!(without.feature_id(&plate, &plate, &soft), None);
    let again = without.with_feature(&plate, round).unwrap();
    assert!(again.feature_id(&plate, &plate, &soft).unwrap() > first);
    assert_eq!(
        again.feature_id(&plate, &plate, &key("hole")),
        model.feature_id(&plate, &plate, &key("hole"))
    );
}

#[test]
fn a_driven_move_carries_the_base_faces_and_their_mates() {
    use feruscad_files::parametric::PlannedTransform;
    let mut parts = bracket_parts();
    let mut formulas = parts.parameters.formulas().to_vec();
    formulas.push((key("lift"), Formula::mm(2.)));
    parts.parameters = Parameters::new(formulas).unwrap();
    parts.parts[0].single_body_mut().unwrap().then.push(later(
        "raise",
        Work::Move(PlannedTransform::Translate([
            Formula::mm(0.),
            Formula::mm(0.),
            of("lift"),
        ])),
    ));
    let model = ParametricModel::new(key("bracket"), parts).unwrap();
    let affected = model.affected_by(&key("lift")).unwrap();
    assert_eq!(
        affected.features,
        [(key("plate"), key("plate"), key("raise"))].into()
    );
    assert_eq!(affected.mates, [key("in_hole"), key("on_top")].into());
    assert!(affected.requirements.contains(&key("lets_the_pin_in")));
    for lift in [2., 7.] {
        let built = model
            .with_parameter(&key("lift"), Formula::mm(lift))
            .unwrap()
            .rebuild()
            .unwrap();
        let foot = built.place(&key("left_pin")).unwrap().point(v3(0., 0., 0.));
        assert_near(foot.z, lift - 5., 1e-6);
    }
}

#[test]
fn a_graph_says_what_drives_what_and_what_a_file_leaves_out() {
    let model = bracket();
    let affected = model.affected_by(&key("bore")).unwrap();
    let names = |all: &std::collections::BTreeSet<Key>| -> Vec<String> {
        all.iter().map(ToString::to_string).collect()
    };
    assert_eq!(names(&affected.parameters), ["bore", "wall"]);
    assert_eq!(names(&affected.mates), ["in_hole", "on_top"]);
    assert_eq!(
        names(&affected.requirements),
        ["lets_the_pin_in", "strong_wall"]
    );
    assert!(
        !affected
            .features
            .contains(&(key("plate"), key("plate"), key("base")))
    );

    let built = model.rebuild().unwrap();
    let files = ["cad", "freecad"].map(|name| built.write(&key(name)).unwrap());
    let of_step = &files[0].transfers;
    let now = built.model();
    let hole = |own: &ParametricModel| {
        own.feature_id(&key("plate"), &key("plate"), &key("hole"))
            .unwrap()
    };
    let sketch = ItemId::Sketch(
        now.sketch_id(&key("plate"), &key("plate"), &key("hole"))
            .unwrap(),
    );
    let plate = ItemId::Body(now.body_id(&key("plate"), &key("plate")).unwrap());
    let wall = ItemId::Param(now.param_id(&key("wall")).unwrap());
    let load = ItemId::Requirement(now.requirement_id(&key("holds_the_load")).unwrap());
    let fits = ItemId::Requirement(now.requirement_id(&key("lets_the_pin_in")).unwrap());
    let authored = |own| (Origin::Authored, own);
    let cases = [
        (IntentKind::Geometry, plate, Outcome::Preserved),
        (
            IntentKind::Features,
            ItemId::Feature(hole(now)),
            Outcome::Fixed,
        ),
        (IntentKind::Sketches, sketch, Outcome::Unsupported),
        (IntentKind::Equations, wall, Outcome::Unsupported),
        (IntentKind::Requirements, load, Outcome::Unsupported),
    ];
    for (what, of, wanted) in cases {
        assert_eq!(outcome(of_step, what, of), authored(wanted), "{what:?}");
    }
    // a verdict stays behind too, and there is none for what nobody checked
    let verdict = outcome(of_step, IntentKind::Verdicts, fits);
    assert_eq!(verdict, (Origin::Generated, Outcome::Unsupported));
    assert!(
        !of_step
            .iter()
            .any(|own| own.what == IntentKind::Verdicts && own.of == load)
    );
    let of_freecad = &files[1].transfers;
    let step = outcome(of_freecad, IntentKind::Features, ItemId::Feature(hole(now)));
    assert_eq!(step, authored(Outcome::Translated));

    let graph = FeatureGraph::of_model(&built, &files).unwrap();
    let drilled = graph.feature("plate", "hole").unwrap();
    assert_eq!(
        (drilled.origin, &drilled.needs[..]),
        ("authored", &["base".to_owned()][..])
    );
    assert_eq!(drilled.id.as_deref(), Some("feature-2"));
    let sizes = &drilled.sketch.as_ref().unwrap().constraints;
    let radius = sizes.iter().find(|own| own.kind == "radius").unwrap();
    assert_eq!(radius.sizes[0].formula.as_deref(), Some("bore / 2"));
    assert_eq!(
        (radius.sizes[0].value, radius.sizes[0].unit.as_str()),
        (6.0, "mm")
    );
    assert_eq!(
        graph.parts[0].nameless_faces(),
        0,
        "{:?}",
        graph.parts[0].faces
    );
    let json: serde_json::Value = serde_json::from_str(&graph.to_json().unwrap()).unwrap();
    assert_eq!(json["format"], "feruscad-features");
    assert_eq!(json["outputs"][0]["format"], "step_ap242");
    assert_eq!(json["parameters"][4]["formula"], "(depth - bore) / 2");
    assert_eq!(json["parameters"][4]["value"], 14.0);
    assert_eq!(json["requirements"][1]["status"], "measured");
    assert_eq!(json["purpose"], "report");
    assert_eq!(json["requirements"][2]["status"], "unchecked");
}

#[test]
fn freecad_checks_each_placed_copy_and_its_parameter_bindings() {
    use feruscad_files::parametric::{HistoryMode, OutputError};
    use feruscad_files::read_fcstd;
    use feruscad_kernel::Placement;
    use std::io::{Cursor, Read};
    use zip::ZipArchive;

    let export = |copies| {
        let own = ModelParts {
            parameters: parameters(),
            parts: vec![PlannedPart::single(
                key("plate"),
                pad("base", rectangle(of("width"), of("depth")), of("thick")),
                vec![],
            )],
            occurrences: (0..copies)
                .map(|i| Occurrence {
                    name: key(&format!("copy{i}")),
                    part: key("plate"),
                    place: Placement::shift(v3(100. * f64::from(i), 0., 0.)).unwrap(),
                    is_held: true,
                })
                .collect(),
            outputs: vec![PlannedOutput {
                name: key("freecad"),
                format: OutputFormat::FreeCad,
            }],
            ..ModelParts::default()
        };
        ParametricModel::new(key("pair"), own)
            .unwrap()
            .rebuild()
            .unwrap()
            .write_with_history(&key("freecad"), HistoryMode::AllowFixed)
    };
    let file = export(2).unwrap();
    let doc = read_fcstd(&file.bytes).unwrap();
    let pads: Vec<_> = doc
        .objects
        .iter()
        .filter(|o| o.kind == "PartDesign::Pad")
        .collect();
    assert_eq!(pads.len(), 2);
    assert_eq!(pads[0].place, Placement::STILL);
    assert_eq!(pads[1].place.map().origin, v3(100., 0., 0.));
    let mut zip = ZipArchive::new(Cursor::new(file.bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Document.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert_eq!(
        xml.matches(r#"path=".Length" expression="(Parameters.p_thick) * 1 mm""#)
            .count(),
        2
    );
    assert_eq!(xml.matches("<ConstraintList ").count(), 2);

    // each copy adds a body and a part with separate origins, exceeding the
    // reader's object limit even though all copies reuse one design
    assert!(matches!(export(500), Err(OutputError::History(reason))
        if reason.contains("FreeCAD history readback failed")));
}

#[test]
fn an_imported_base_stays_imported_and_new_steps_follow_their_sizes() {
    let drilled = plate(40.0, 30.0, 8.0)
        .cut(&rod(3.0, 10.0, v3(8.0, 8.0, -1.0)))
        .unwrap();
    let plate_name = key("plate");
    let first = FirstFeature {
        name: key("bought"),
        work: FirstWork::Imported(Arc::new(drilled.clone())),
    };
    // from below, as a pocket goes against the normal of its plane. x of the sketch is y of the part
    let pocket = later(
        "hole",
        Work::Pocket {
            on: Support::Plane(PlannedPlane::canonical(PlaneName::Yx)),
            sketch: circle(Formula::mm(15.0), of("x"), Formula::mm(2.5)),
            depth: Depth::Through,
        },
    );
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("x"), Formula::mm(25.0))]).unwrap(),
        parts: vec![PlannedPart::single(plate_name.clone(), first, vec![pocket])],
        outputs: vec![
            PlannedOutput {
                name: key("cad"),
                format: OutputFormat::Step(StepSchema::Ap214),
            },
            PlannedOutput {
                name: key("freecad"),
                format: OutputFormat::FreeCad,
            },
        ],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("changed"), own).unwrap();
    let base = ItemId::Feature(
        model
            .feature_id(&plate_name, &plate_name, &key("bought"))
            .unwrap(),
    );
    let hole = ItemId::Feature(
        model
            .feature_id(&plate_name, &plate_name, &key("hole"))
            .unwrap(),
    );
    let known = model.transfers();
    for (what, wanted) in [
        (IntentKind::Features, Outcome::Fixed),
        (IntentKind::Sketches, Outcome::Missing),
        (IntentKind::Equations, Outcome::Missing),
        (IntentKind::Requirements, Outcome::Missing),
    ] {
        assert_eq!(outcome(&known, what, base), (Origin::Imported, wanted));
    }
    // no requirement came along, and the model says so instead of looking complete
    assert_eq!(model.requirements().len(), 0);

    let moved = model.with_parameter(&key("x"), Formula::mm(32.0)).unwrap();
    let built = moved.rebuild().unwrap();
    let solid = &built
        .part(&plate_name)
        .unwrap()
        .single_body()
        .unwrap()
        .solid;
    let (at, _) = bore_of(solid, &face("hole").side(0, 1));
    assert_near(at.x, 32.0, 1e-9);
    let taken = drilled.volume() - solid.volume();
    assert_near(taken, std::f64::consts::PI * 2.5 * 2.5 * 8.0, 0.5);
    let step = built.write(&key("cad")).unwrap();
    kept("imported-base.step", &step.bytes);
    assert_eq!(read(&step).bodies.len(), 1);
    let free = built.write(&key("freecad")).unwrap();
    kept("imported-base.FCStd", &free.bytes);
    let told = |of| outcome(&free.transfers, IntentKind::Features, of);
    assert_eq!(told(base), (Origin::Imported, Outcome::Fixed));
    assert_eq!(told(hole), (Origin::Authored, Outcome::Translated));
    let body = ItemId::Body(moved.body_id(&plate_name, &plate_name).unwrap());
    assert_eq!(
        outcome(&free.transfers, IntentKind::Geometry, body),
        (Origin::Imported, Outcome::Approximated)
    );
}

#[test]
fn models_that_do_not_fit_together_are_refused_with_the_reason() {
    let circle_of = |all: [(&str, Formula); 2]| {
        Parameters::new(all.map(|(name, own)| (key(name), own)).to_vec())
    };
    let round = circle_of([("a", of("b")), ("b", of("a") + Formula::mm(1.0))]);
    assert_eq!(
        round.unwrap_err().to_string(),
        "these parameters need each other: a, b"
    );
    let mixed = circle_of([
        ("a", Formula::mm(1.0)),
        ("b", of("a") + Formula::degrees(3.0)),
    ]);
    assert_eq!(
        mixed.unwrap_err().to_string(),
        "a + 3deg: expected Length, found Angle"
    );
    let empty = circle_of([("a", Formula::mm(0.0)), ("b", Formula::mm(1.0) / of("a"))]);
    assert!(matches!(empty, Err(FormulaError::Math { .. })), "{empty:?}");

    let model = bracket();
    let to_angle = model.with_parameter(&key("width"), Formula::degrees(60.0));
    assert!(to_angle.is_err());
    // the hole goes away while a mate and a requirement still need it
    let without = model.without_feature(&key("plate"), &key("hole"));
    assert!(
        matches!(without, Err(ModelError::Missing { .. })),
        "{without:?}"
    );
    // a round that is wider than its walls stops the rebuild by name, and nothing is left out
    let wide = model.with_parameter(&key("corner"), Formula::mm(80.0));
    let wide = wide.unwrap().rebuild().unwrap_err();
    assert!(
        matches!(&wide, RebuildError::Edge { of, .. } if of == "soft of plate"),
        "{wide:?}"
    );
}

#[test]
fn zero_coordinates_require_an_identity_under_the_current_equations() {
    let params = Parameters::new(vec![
        (key("width"), Formula::mm(20.)),
        (key("half"), of("width") / 2.),
        (key("thick"), Formula::mm(10.)),
        (key("shift"), Formula::mm(0.)),
    ])
    .unwrap();
    let half = of("width") / 2.;
    for formula in [
        half.clone() - half.clone(),
        of("half") - half.clone(),
        Formula::mm(0.) + half.clone() - half,
    ] {
        assert!(params.is_zero(&formula), "{formula}");
    }
    for formula in [
        of("thick") - Formula::mm(10.),
        of("shift"),
        of("half") - of("thick"),
        of("width") / of("thick") - of("width") / of("thick"),
    ] {
        assert_eq!(params.value_of(&formula).unwrap().value, 0.);
        assert!(!params.is_zero(&formula), "{formula}");
    }
}

#[test]
fn multi_body_part_keeps_independent_bodies_ids_edits_and_outputs() {
    assert!(matches!(
        PlannedPart::new_bodies(key("empty"), vec![]),
        Err(ModelError::EmptyBodies(part)) if part == key("empty")
    ));
    let dup = PlannedPart::of_bodies(
        key("dup"),
        PlannedBody {
            name: key("same"),
            first: pad(
                "a",
                rectangle(Formula::mm(10.), Formula::mm(10.)),
                Formula::mm(2.),
            ),
            then: vec![],
        },
        vec![PlannedBody {
            name: key("same"),
            first: pad(
                "b",
                rectangle(Formula::mm(5.), Formula::mm(5.)),
                Formula::mm(2.),
            ),
            then: vec![],
        }],
    );
    assert!(matches!(dup, Err(ModelError::Twice { name }) if name == key("same")));

    let left_base = face("base");
    let left_body = PlannedBody {
        name: key("left"),
        first: pad(
            "base",
            rectangle(of("width"), Formula::mm(20.)),
            Formula::mm(6.),
        ),
        then: vec![hole(
            "bore",
            left_base.end(),
            of("width") / 2.,
            Formula::mm(10.),
            of("bore") / 2.,
        )],
    };
    let right_body = PlannedBody {
        name: key("right"),
        first: pad(
            "post",
            circle(Formula::mm(50.), Formula::mm(10.), Formula::mm(4.)),
            of("pin_h"),
        ),
        then: vec![],
    };
    let pair = PlannedPart::of_bodies(key("pair"), left_body, vec![right_body]).unwrap();
    assert!(pair.is_multi_body());
    assert_eq!(pair.body_count(), 2);
    assert_eq!(
        pair.body_names().map(Key::as_str).collect::<Vec<_>>(),
        ["left", "right"]
    );

    let params = Parameters::new(vec![
        (key("width"), Formula::mm(30.)),
        (key("bore"), Formula::mm(6.)),
        (key("pin_h"), Formula::mm(12.)),
    ])
    .unwrap();
    let model = ParametricModel::new(
        key("assembly"),
        ModelParts {
            parameters: params.clone(),
            parts: vec![pair.clone()],
            occurrences: vec![Occurrence {
                name: key("placed"),
                part: key("pair"),
                place: feruscad_kernel::Placement::shift(v3(5., 0., 0.)).unwrap(),
                is_held: true,
            }],
            outputs: vec![
                PlannedOutput {
                    name: key("cad"),
                    format: OutputFormat::Step(StepSchema::Ap242),
                },
                PlannedOutput {
                    name: key("freecad"),
                    format: OutputFormat::FreeCad,
                },
            ],
            ..Default::default()
        },
    )
    .unwrap();

    // each body gets its own stable BodyId and per-body FeatureId namespace
    let left_id = model.body_id(&key("pair"), &key("left")).unwrap();
    let right_id = model.body_id(&key("pair"), &key("right")).unwrap();
    assert_ne!(left_id, right_id);
    assert_eq!(
        model.affected_by(&key("width")).unwrap().features,
        [
            (key("pair"), key("left"), key("base")),
            (key("pair"), key("left"), key("bore")),
        ]
        .into()
    );
    assert_eq!(
        model.affected_by(&key("pin_h")).unwrap().features,
        [(key("pair"), key("right"), key("post"))].into()
    );

    // mates and single-body checks explicitly reject multi-body parts
    let bad_check = ParametricModel::new(
        key("bad"),
        ModelParts {
            parameters: params.clone(),
            parts: vec![pair.clone()],
            requirements: vec![PlannedRequirement {
                name: key("hole_size"),
                purpose: Purpose::Functional,
                reason: "check bore".into(),
                check: Check::Diameter {
                    part: key("pair"),
                    face: face("bore").side(0, 1),
                    limit: Limit::AtLeast,
                    size: Formula::mm(5.),
                },
            }],
            ..Default::default()
        },
    );
    assert!(
        matches!(bad_check, Err(ModelError::MultiBodyReference { part, .. }) if part == key("pair"))
    );

    // editing one parameter updates only its body and keeps order, placement, STEP, and FreeCAD intact
    for (width, pin_h) in [(30., 12.), (40., 18.)] {
        let edited = model
            .with_parameter(&key("width"), Formula::mm(width))
            .and_then(|m| m.with_parameter(&key("pin_h"), Formula::mm(pin_h)))
            .unwrap();
        let built = edited.rebuild().unwrap();
        let rebuilt_part = built.part(&key("pair")).unwrap();
        assert!(rebuilt_part.is_multi_body());
        assert_eq!(rebuilt_part.body_count(), 2);
        assert!(rebuilt_part.single_body().is_none());
        // single-body APIs never merge multi-body parts
        assert!(built.solid(&key("placed")).is_none());
        assert!(built.extrusions(&key("pair")).is_none());

        let placed = built.solids(&key("placed")).unwrap().unwrap();
        assert_eq!(placed.len(), 2);
        assert_eq!(*placed[0].0, key("left"));
        assert_eq!(*placed[1].0, key("right"));

        let left = rebuilt_part.body(&key("left")).unwrap();
        let right = rebuilt_part.body(&key("right")).unwrap();
        let expected_left = plate(width, 20., 6.)
            .cut(&rod(3., 8., v3(width / 2., 10., -1.)))
            .unwrap();
        let expected_right = rod(4., pin_h, v3(50., 10., 0.));
        assert_near(left.solid.bounds().size().x, width, 1e-6);
        assert_near(left.solid.volume(), expected_left.volume(), 1e-4);
        assert_near(
            left.solid.centroid().distance_to(expected_left.centroid()),
            0.,
            1e-4,
        );
        assert_near(right.solid.bounds().size().z, pin_h, 1e-6);
        assert_near(right.solid.volume(), expected_right.volume(), 1e-4);
        assert_near(
            right
                .solid
                .centroid()
                .distance_to(expected_right.centroid()),
            0.,
            1e-4,
        );
        // placement shifts both bodies by +5 in X without merging them
        assert_near(placed[0].1.bounds().low.x, 5., 1e-6);
        assert_near(placed[1].1.bounds().low.x, 51., 1e-6);

        let step = built.write(&key("cad")).unwrap();
        let back = read(&step);
        let names: Vec<&str> = back.bodies.iter().map(|b| &*b.name).collect();
        assert_eq!(names, ["left", "right"]);

        let fc = built.write(&key("freecad")).unwrap();
        assert!(fc.bytes.starts_with(b"PK"));
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&fc.bytes)).unwrap();
        let mut doc = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("Document.xml").unwrap(), &mut doc)
            .unwrap();
        assert_eq!(doc.matches(r#"type="PartDesign::Body""#).count(), 2);
    }

    // per-body feature edit preserves the other body's feature IDs
    let post_id = model
        .feature_id(&key("pair"), &key("right"), &key("post"))
        .unwrap();
    let without_bore = model
        .without_body_feature(&key("pair"), &key("left"), &key("bore"))
        .unwrap();
    assert_eq!(
        without_bore.feature_id(&key("pair"), &key("left"), &key("bore")),
        None
    );
    assert_eq!(
        without_bore.feature_id(&key("pair"), &key("right"), &key("post")),
        Some(post_id)
    );
    let corner = EdgeName([left_base.side(1, 4), left_base.side(2, 4)]);
    let with_round = without_bore
        .with_body_feature(
            &key("pair"),
            &key("left"),
            later(
                "round",
                Work::Round {
                    edges: vec![corner],
                    radius: Formula::mm(2.),
                },
            ),
        )
        .unwrap();
    assert!(
        with_round
            .feature_id(&key("pair"), &key("left"), &key("round"))
            .is_some()
    );
    assert!(with_round.rebuild().is_ok());
}

#[test]
fn datum_plane_extrusions_rebuild_and_edit_across_orientations() {
    let params = Parameters::new(vec![
        (key("w"), Formula::mm(20.)),
        (key("h"), Formula::mm(10.)),
        (key("t"), Formula::mm(6.)),
        (key("off"), Formula::mm(5.)),
        (key("oy"), Formula::mm(8.)),
    ])
    .unwrap();
    let front_part = PlannedPart::single(
        key("front"),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::canonical_offset(PlaneName::Xz, of("off")),
                sketch: rectangle(of("w"), of("h")),
                height: of("t"),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    );
    let side_part = PlannedPart::single(
        key("side"),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::canonical_offset(PlaneName::Yz, of("off")),
                sketch: rectangle(of("w"), of("h")),
                height: of("t"),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    );
    let facing_part = PlannedPart::single(
        key("facing"),
        FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::facing(
                    [Formula::mm(0.), of("oy"), Formula::mm(0.)],
                    PlannedDirection::Cardinal(CardinalAxis::PosY),
                )
                .with_x(PlannedDirection::Cardinal(CardinalAxis::PosX)),
                sketch: rectangle(of("w"), of("h")),
                height: of("t"),
                origin: StepOrigin::Authored,
            },
        },
        vec![],
    );
    let model = ParametricModel::new(
        key("planes"),
        ModelParts {
            parameters: params,
            parts: vec![front_part, side_part, facing_part],
            outputs: vec![PlannedOutput {
                name: key("freecad"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap();

    for (t, off, oy) in [(6., 5., 8.), (11., 9., 14.)] {
        let edited = model
            .with_parameter(&key("t"), Formula::mm(t))
            .and_then(|m| m.with_parameter(&key("off"), Formula::mm(off)))
            .and_then(|m| m.with_parameter(&key("oy"), Formula::mm(oy)))
            .unwrap();
        let built = edited.rebuild().unwrap();

        // XZ (FRONT) normal is -Y, so offset +off goes to y = -off and extrude +t goes to y = -off - t
        let front = built.part(&key("front")).unwrap().single_body().unwrap();
        let fb = front.solid.bounds();
        assert_near(fb.low.x, 0., 1e-6);
        assert_near(fb.high.x, 20., 1e-6);
        assert_near(fb.low.y, -off - t, 1e-6);
        assert_near(fb.high.y, -off, 1e-6);
        assert_near(fb.low.z, 0., 1e-6);
        assert_near(fb.high.z, 10., 1e-6);

        // YZ (SIDE) normal is +X, sketch X -> +Y, sketch Y -> +Z
        let side = built.part(&key("side")).unwrap().single_body().unwrap();
        let sb = side.solid.bounds();
        assert_near(sb.low.x, off, 1e-6);
        assert_near(sb.high.x, off + t, 1e-6);
        assert_near(sb.low.y, 0., 1e-6);
        assert_near(sb.high.y, 20., 1e-6);
        assert_near(sb.low.z, 0., 1e-6);
        assert_near(sb.high.z, 10., 1e-6);

        // Facing +Y with x = +X has sketch Y = normal x x = -Z
        let facing = built.part(&key("facing")).unwrap().single_body().unwrap();
        let pb = facing.solid.bounds();
        assert_near(pb.low.x, 0., 1e-6);
        assert_near(pb.high.x, 20., 1e-6);
        assert_near(pb.low.y, oy, 1e-6);
        assert_near(pb.high.y, oy + t, 1e-6);
        assert_near(pb.low.z, -10., 1e-6);
        assert_near(pb.high.z, 0., 1e-6);

        let fc = built.write(&key("freecad")).unwrap();
        assert!(fc.bytes.starts_with(b"PK"));
    }

    // Parametric plane normal cannot bind to FreeCAD's constant rotation quaternion and fails cleanly
    let tilted = ParametricModel::new(
        key("tilted"),
        ModelParts {
            parameters: Parameters::new(vec![(key("nx"), Formula::mm(1.))]).unwrap(),
            parts: vec![PlannedPart::single(
                key("wedge"),
                FirstFeature {
                    name: key("pad"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::facing(
                            [Formula::mm(0.), Formula::mm(0.), Formula::mm(0.)],
                            PlannedDirection::Vector([of("nx"), Formula::mm(0.), Formula::mm(1.)]),
                        ),
                        sketch: rectangle(Formula::mm(10.), Formula::mm(10.)),
                        height: Formula::mm(4.),
                        origin: StepOrigin::Authored,
                    },
                },
                vec![],
            )],
            outputs: vec![PlannedOutput {
                name: key("freecad"),
                format: OutputFormat::FreeCad,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let built_tilted = tilted.rebuild().unwrap();
    assert!(
        built_tilted
            .write_with_history(&key("freecad"), HistoryMode::Strict)
            .is_err()
    );
    let fixed_fc = built_tilted.write(&key("freecad")).unwrap();
    assert!(fixed_fc.transfers.iter().any(|t| {
        t.what == IntentKind::Features
            && t.outcome == Outcome::Fixed
            && t.why.contains("parametric datum plane orientation")
    }));
}

#[test]
fn multibody_graph_occurrences_and_step_ids_stay_linked_and_stable() {
    let pair = PlannedPart::new_bodies(
        key("pair"),
        vec![
            PlannedBody {
                name: key("left"),
                first: FirstFeature {
                    name: key("base"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch: rectangle(Formula::mm(10.), Formula::mm(10.)),
                        height: Formula::mm(4.),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![],
            },
            PlannedBody {
                name: key("right"),
                first: FirstFeature {
                    name: key("base"),
                    work: FirstWork::Pad {
                        on: PlannedPlane::canonical(PlaneName::Xy),
                        sketch: rectangle(Formula::mm(6.), Formula::mm(12.)),
                        height: Formula::mm(8.),
                        origin: StepOrigin::Authored,
                    },
                },
                then: vec![],
            },
        ],
    )
    .unwrap();

    let make_model = |occurrences: Vec<Occurrence>| {
        ParametricModel::new(
            key("assembly"),
            ModelParts {
                parts: vec![pair.clone()],
                occurrences,
                outputs: vec![PlannedOutput {
                    name: key("step"),
                    format: OutputFormat::Step(StepSchema::Ap242),
                }],
                ..Default::default()
            },
        )
        .unwrap()
    };

    // implicit single placement: every graph occurrence resolves to an emitted body entry
    let implicit = make_model(vec![]);
    let built_implicit = implicit.rebuild().unwrap();
    let graph_implicit = FeatureGraph::of_model(&built_implicit, &[]).unwrap();
    let part_names: Vec<&str> = graph_implicit
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(part_names, ["pair/left", "pair/right"]);
    assert_eq!(graph_implicit.parts[0].part.as_deref(), Some("pair"));
    assert_eq!(graph_implicit.parts[0].body.as_deref(), Some("left"));
    assert_eq!(graph_implicit.parts[1].part.as_deref(), Some("pair"));
    assert_eq!(graph_implicit.parts[1].body.as_deref(), Some("right"));
    assert_eq!(graph_implicit.occurrences.len(), 2);
    for occ in &graph_implicit.occurrences {
        assert!(
            part_names.contains(&occ.part.as_str()),
            "unresolved occurrence reference: {occ:?}"
        );
        assert!(occ.id.is_none());
    }

    // 1 explicit occurrence vs 2 explicit occurrences: graph links resolve AND STEP IDs stay stable
    let occ_a = Occurrence {
        name: key("pair_a"),
        part: key("pair"),
        place: Placement::STILL,
        is_held: true,
    };
    let occ_b = Occurrence {
        name: key("pair_b"),
        part: key("pair"),
        place: Placement::shift(v3(40., 0., 0.)).unwrap(),
        is_held: false,
    };

    let one = make_model(vec![occ_a.clone()]);
    let two = make_model(vec![occ_a, occ_b]);
    let built_one = one.rebuild().unwrap();
    let built_two = two.rebuild().unwrap();

    let o1 = one.occurrence_id(&key("pair_a")).unwrap().to_string();
    let b1 = one.body_id(&key("pair"), &key("left")).unwrap().to_string();
    let b2 = one
        .body_id(&key("pair"), &key("right"))
        .unwrap()
        .to_string();
    let o1_two = two.occurrence_id(&key("pair_a")).unwrap().to_string();
    let o2_two = two.occurrence_id(&key("pair_b")).unwrap().to_string();
    assert_eq!(o1, o1_two);

    // graph for 2 occurrences links every occurrence to its body with composite occurrence/body IDs
    let graph_two = FeatureGraph::of_model(&built_two, &[]).unwrap();
    let two_part_names: Vec<&str> = graph_two.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(two_part_names, ["pair/left", "pair/right"]);
    assert_eq!(graph_two.occurrences.len(), 4);
    for occ in &graph_two.occurrences {
        assert!(
            two_part_names.contains(&occ.part.as_str()),
            "unresolved occurrence reference: {occ:?}"
        );
    }
    let occ_summary: Vec<(&str, &str, Option<&str>)> = graph_two
        .occurrences
        .iter()
        .map(|o| (o.name.as_str(), o.part.as_str(), o.id.as_deref()))
        .collect();
    let expected_o1_b1 = format!("{o1_two}/{b1}");
    let expected_o1_b2 = format!("{o1_two}/{b2}");
    let expected_o2_b1 = format!("{o2_two}/{b1}");
    let expected_o2_b2 = format!("{o2_two}/{b2}");
    assert_eq!(
        occ_summary,
        [
            ("pair_a/left", "pair/left", Some(expected_o1_b1.as_str())),
            ("pair_a/right", "pair/right", Some(expected_o1_b2.as_str())),
            ("pair_b/left", "pair/left", Some(expected_o2_b1.as_str())),
            ("pair_b/right", "pair/right", Some(expected_o2_b2.as_str())),
        ]
    );

    // STEP export: both 1 and 2 occurrences preserve the group occurrence NAUO ID and emit
    // identical occurrence/body copy IDs for the first placement
    let step_one = built_one.write(&key("step")).unwrap();
    let step_two = built_two.write(&key("step")).unwrap();
    let text_one = std::str::from_utf8(&step_one.bytes).unwrap();
    let text_two = std::str::from_utf8(&step_two.bytes).unwrap();
    assert!(
        text_one.contains(&format!("NEXT_ASSEMBLY_USAGE_OCCURRENCE('{o1}','pair_a',")),
        "missing group occurrence ID in 1-placement STEP"
    );
    assert!(
        text_two.contains(&format!(
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE('{o1_two}','pair_a',"
        )),
        "missing first group occurrence ID in 2-placement STEP"
    );
    assert!(
        text_two.contains(&format!(
            "NEXT_ASSEMBLY_USAGE_OCCURRENCE('{o2_two}','pair_b',"
        )),
        "missing second group occurrence ID in 2-placement STEP"
    );

    let read_one = read_step(&step_one.bytes, Tolerance::STANDARD).unwrap();
    let read_two = read_step(&step_two.bytes, Tolerance::STANDARD).unwrap();
    assert_eq!(read_one.bodies.len(), 2);
    assert_eq!(read_two.bodies.len(), 2);
    assert_eq!(read_one.bodies[0].definition.as_str(), b1);
    assert_eq!(read_one.bodies[1].definition.as_str(), b2);
    assert_eq!(read_two.bodies[0].definition.as_str(), b1);
    assert_eq!(read_two.bodies[1].definition.as_str(), b2);

    let ids_one_l: Vec<&str> = read_one.bodies[0]
        .copies
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    let ids_one_r: Vec<&str> = read_one.bodies[1]
        .copies
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    let ids_two_l: Vec<&str> = read_two.bodies[0]
        .copies
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    let ids_two_r: Vec<&str> = read_two.bodies[1]
        .copies
        .iter()
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(ids_one_l, [expected_o1_b1.as_str()]);
    assert_eq!(ids_one_r, [expected_o1_b2.as_str()]);
    assert_eq!(
        ids_two_l,
        [expected_o1_b1.as_str(), expected_o2_b1.as_str()]
    );
    assert_eq!(
        ids_two_r,
        [expected_o1_b2.as_str(), expected_o2_b2.as_str()]
    );
}

#[test]
fn signed_additions_keep_the_end_cap_below_the_support() {
    use feruscad_files::parametric::{Boolean, Operand, OutputError};
    let mm = Formula::mm;
    let sketch = rectangle(mm(4.), mm(4.));
    let on = PlannedPlane::xy_offset(mm(1.));
    let height = -of("drop");
    for work in [
        Work::Pad {
            on: Support::Plane(on.clone()),
            sketch: sketch.clone(),
            height: height.clone(),
        },
        Work::Boolean {
            op: Boolean::Join,
            tool: Operand::Prism { on, sketch, height },
        },
    ] {
        let plan = ParametricModel::new(
            key("signed"),
            ModelParts {
                parameters: Parameters::new(vec![(key("drop"), mm(5.))]).unwrap(),
                parts: vec![PlannedPart::single(
                    key("part"),
                    pad("base", rectangle(mm(10.), mm(10.)), mm(2.)),
                    vec![later("foot", work)],
                )],
                outputs: vec![PlannedOutput {
                    name: key("editable"),
                    format: OutputFormat::FreeCad,
                }],
                ..Default::default()
            },
        )
        .unwrap();
        for depth in [5., 9.] {
            let built = plan
                .with_parameter(&key("drop"), mm(depth))
                .unwrap()
                .rebuild()
                .unwrap();
            let solid = &built.parts()[0].single_body().unwrap().solid;
            assert_near(solid.volume(), 200. + 16. * (depth - 1.), 1e-7);
            assert_eq!(solid.bounds().low.z, 1. - depth);
            let topology = solid.topology().unwrap();
            let cap = topology.named_face(&face("foot").end()).unwrap();
            assert!(matches!(cap.surface(), Surface::Flat{through,..} if through.z==1.-depth));
            assert!(matches!(
                built.write_with_history(&key("editable"), HistoryMode::Strict),
                Err(OutputError::History(_))
            ));
        }
    }
}
