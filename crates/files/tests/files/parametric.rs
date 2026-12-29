//! A model whose sizes follow from each other: what a change of one moves, and what files keep

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::{
    Check, Checker, Depth, EdgeName, FirstFeature, FirstWork, Formula, FormulaError, IntentKind,
    ItemId, Key, Limit, ModelError, ModelParts, Occurrence, OccurrenceFace, Origin, Outcome,
    OutputFormat, Parameters, ParametricModel, PlannedFeature, PlannedLoop, PlannedMate,
    PlannedMateRule, PlannedOutput, PlannedPart, PlannedPoint, PlannedRequirement, PlannedRule,
    PlannedSketch, Purpose, RebuildError, Rebuilt, Status, StepOrigin, Support, Transfer, Work,
    WrittenOutput,
};
use feruscad_files::{StepModel, StepSchema, read_step};
use feruscad_kernel::{FaceName, PlaneName, Solid, Surface, Tolerance, V3, v2, v3};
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
            on: PlaneName::Xy,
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
    let plate = PlannedPart {
        name: key("plate"),
        first: pad("base", rectangle(of("width"), of("depth")), of("thick")),
        then: vec![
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
    };
    let zero = || Formula::mm(0.0);
    let slim = (of("bore") - of("play")) / 2.0;
    let pin = PlannedPart {
        name: key("pin"),
        first: pad("rod", circle(zero(), zero(), slim), of("thick") * 2.0),
        then: Vec::new(),
    };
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
    let plate = built.part(&key("plate")).unwrap();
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
    let round = model.parts()[0].then[1].clone();
    let first = model.feature_id(&plate, &soft).unwrap();
    let without = model.without_feature(&plate, &soft).unwrap();
    assert_eq!(without.feature_id(&plate, &soft), None);
    let again = without.with_feature(&plate, round).unwrap();
    assert!(again.feature_id(&plate, &soft).unwrap() > first);
    assert_eq!(
        again.feature_id(&plate, &key("hole")),
        model.feature_id(&plate, &key("hole"))
    );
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
    assert!(!affected.features.contains(&(key("plate"), key("base"))));

    let built = model.rebuild().unwrap();
    let files = ["cad", "freecad"].map(|name| built.write(&key(name)).unwrap());
    let of_step = &files[0].transfers;
    let now = built.model();
    let hole = |own: &ParametricModel| own.feature_id(&key("plate"), &key("hole")).unwrap();
    let sketch = ItemId::Sketch(now.sketch_id(&key("plate"), &key("hole")).unwrap());
    let plate = ItemId::Body(now.body_id(&key("plate")).unwrap());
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
            parts: vec![PlannedPart {
                name: key("plate"),
                first: pad("base", rectangle(of("width"), of("depth")), of("thick")),
                then: vec![],
            }],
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
            on: Support::Plane(PlaneName::Yx),
            sketch: circle(Formula::mm(15.0), of("x"), Formula::mm(2.5)),
            depth: Depth::Through,
        },
    );
    let own = ModelParts {
        parameters: Parameters::new(vec![(key("x"), Formula::mm(25.0))]).unwrap(),
        parts: vec![PlannedPart {
            name: plate_name.clone(),
            first,
            then: vec![pocket],
        }],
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
    let base = ItemId::Feature(model.feature_id(&plate_name, &key("bought")).unwrap());
    let hole = ItemId::Feature(model.feature_id(&plate_name, &key("hole")).unwrap());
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
    let solid = &built.part(&plate_name).unwrap().solid;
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
    let body = ItemId::Body(moved.body_id(&plate_name).unwrap());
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
