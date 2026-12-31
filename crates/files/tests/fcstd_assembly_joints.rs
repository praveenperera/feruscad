//! Mates and driven places as native FreeCAD joints and expressions, apart from fixed places.
//! FREECAD_PYTHON names a Python with FreeCAD modules and adds native solves and edits
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::process::{Command, Stdio};

use feruscad_files::parametric::*;
use feruscad_files::{
    FcstdAssemblyReport, FcstdBody, FcstdJointType, FcstdModel, FcstdPaint, FcstdPart,
    FcstdRelationshipKind, FcstdRelationshipSource, read_fcstd,
};
use feruscad_kernel::{Affine, Axis, Direction, FaceName, Placement, PlaneName, V3, v2, v3};
use zip::ZipArchive;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn mm(amount: f64) -> Formula {
    Formula::mm(amount)
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

/// A rectangle around `center`, with each corner as a formula like those that a capture gives
fn rectangle([x, y]: [Formula; 2], width: Formula, depth: Formula) -> PlannedSketch {
    let corners = [
        ("a", -0.5, -0.5),
        ("b", 0.5, -0.5),
        ("c", 0.5, 0.5),
        ("d", -0.5, 0.5),
    ];
    PlannedSketch::new(
        corners
            .map(|(name, _, _)| PlannedPoint {
                name: key(name),
                near: v2(0., 0.),
            })
            .to_vec(),
        corners
            .map(|(name, a, b)| PlannedRule::Coordinates {
                point: key(name),
                x: x.clone() + width.clone() * a,
                y: y.clone() + depth.clone() * b,
            })
            .to_vec(),
        PlannedLoop::Polygon(corners.map(|(name, _, _)| key(name)).to_vec()),
        vec![],
    )
    .unwrap()
}

/// A rectangle from the origin that only rules hold together
fn ruled_rectangle(width: Formula, depth: Formula) -> PlannedSketch {
    let points = [("a", 0., 0.), ("b", 9., 0.), ("c", 9., 9.), ("d", 0., 9.)];
    let pair = |a: &str, b: &str| (key(a), key(b));
    let level = |(a, b)| PlannedRule::Horizontal { a, b };
    let upright = |(a, b)| PlannedRule::Vertical { a, b };
    let long = |(a, b), length| PlannedRule::Distance { a, b, length };
    PlannedSketch::new(
        points
            .map(|(name, x, y)| PlannedPoint {
                name: key(name),
                near: v2(x, y),
            })
            .to_vec(),
        vec![
            PlannedRule::At {
                point: key("a"),
                x: mm(0.),
                y: mm(0.),
            },
            level(pair("a", "b")),
            upright(pair("b", "c")),
            level(pair("d", "c")),
            upright(pair("a", "d")),
            long(pair("a", "b"), width),
            long(pair("a", "d"), depth),
        ],
        PlannedLoop::Polygon(points.map(|(name, _, _)| key(name)).to_vec()),
        vec![],
    )
    .unwrap()
}

fn circle([x, y]: [Formula; 2], radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("m"),
            x,
            y,
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius,
        },
        vec![],
    )
    .unwrap()
}

fn part(name: &str, step: &str, sketch: PlannedSketch, height: Formula) -> PlannedPart {
    let first = FirstFeature {
        name: key(step),
        work: FirstWork::Pad {
            on: PlannedPlane::canonical(PlaneName::Xy),
            sketch,
            height,
            origin: StepOrigin::Authored,
        },
    };
    PlannedPart::single(key(name), first, vec![])
}

fn there(name: &str, place: Placement, is_held: bool) -> Occurrence {
    Occurrence {
        name: key(name),
        part: key(name.trim_end_matches("_copy")),
        place,
        is_held,
    }
}

fn mate(
    name: &str,
    stays: [&str; 1],
    a: FaceName,
    moves: [&str; 1],
    b: FaceName,
    rule: PlannedMateRule,
) -> PlannedMate {
    let side = |[of]: [&str; 1], face| OccurrenceFace { of: key(of), face };
    PlannedMate {
        name: key(name),
        stays: side(stays, a),
        moves: side(moves, b),
        rule,
    }
}

fn at(x: f64, y: f64, z: f64) -> Placement {
    Placement::shift(v3(x, y, z)).unwrap()
}

fn turned(degrees: f64, direction: Direction) -> Placement {
    let axis = Axis {
        direction,
        ..Axis::default()
    };
    Placement::new(Affine::turn(degrees, axis)).unwrap()
}

/// A held plate, with a pin in its hole, a lid on it, a flap that leans on it, a post whose place
/// follows from the sizes and a loose block
fn parts() -> ModelParts {
    let zero = || [mm(0.), mm(0.)];
    let hole = PlannedFeature {
        name: key("hole"),
        work: Work::Pocket {
            on: Support::Face(face("base").end()),
            sketch: circle([of("width") / 4., mm(5.)], of("bore") / 2.),
            depth: Depth::Through,
        },
        origin: StepOrigin::Authored,
    };
    let base = rectangle(zero(), of("width"), mm(40.));
    let mut plate = part("plate", "base", base, of("thick"));
    plate = PlannedPart::single(
        plate.name.clone(),
        plate.single_body().unwrap().first.clone(),
        vec![hole],
    );
    let mut post = part("post", "stem", rectangle(zero(), mm(6.), mm(6.)), mm(12.));
    post.place = Some(PlannedTransform::Compose(vec![
        PlannedTransform::RotateAxis {
            axis: CardinalAxis::PosZ,
            angle: of("turn"),
        },
        PlannedTransform::Translate([-of("width"), mm(0.), of("thick") / 2.]),
    ]));
    ModelParts {
        parameters: Parameters::new(vec![
            (key("width"), mm(60.)),
            (key("thick"), mm(10.)),
            (key("bore"), mm(12.)),
            (key("gap"), of("thick") / 4.),
            (key("tilt"), Formula::degrees(30.)),
            (key("turn"), Formula::degrees(20.)),
        ])
        .unwrap(),
        parts: vec![
            plate,
            part(
                "pin",
                "rod",
                circle(zero(), of("bore") / 2. - mm(0.2)),
                of("thick") * 2.,
            ),
            part(
                "lid",
                "cover",
                ruled_rectangle(of("width") / 3., mm(20.)),
                mm(4.),
            ),
            part("flap", "leaf", rectangle(zero(), mm(20.), mm(10.)), mm(3.)),
            post,
            part("block", "cube", rectangle(zero(), mm(5.), mm(5.)), mm(5.)),
        ],
        occurrences: vec![
            there("plate", Placement::STILL, true),
            there("pin", Placement::STILL, false),
            there("lid", at(3., 2., 30.), false),
            there(
                "flap",
                turned(25., Direction::X).then(at(0., 60., 5.)),
                false,
            ),
            there("post", at(0., 0., 1.), false),
            there("block", at(0., -60., 0.), false),
        ],
        mates: vec![
            mate(
                "in_hole",
                ["plate"],
                face("hole").side(0, 1),
                ["pin"],
                face("rod").side(0, 1),
                PlannedMateRule::Concentric,
            ),
            mate(
                "on_top",
                ["plate"],
                face("base").end(),
                ["pin"],
                face("rod").end(),
                PlannedMateRule::Distance(of("gap") * 2.),
            ),
            mate(
                "lid_rests",
                ["plate"],
                face("base").end(),
                ["lid"],
                face("cover").start(),
                PlannedMateRule::Coincident,
            ),
            mate(
                "lid_right",
                ["plate"],
                face("base").side(1, 4),
                ["lid"],
                face("cover").side(1, 4),
                PlannedMateRule::Distance(-of("gap")),
            ),
            mate(
                "lid_front",
                ["plate"],
                face("base").side(0, 4),
                ["lid"],
                face("cover").side(0, 4),
                PlannedMateRule::Distance(mm(-2.)),
            ),
            mate(
                "leans",
                ["plate"],
                face("base").end(),
                ["flap"],
                face("leaf").end(),
                PlannedMateRule::Angle(of("tilt")),
            ),
        ],
        outputs: vec![PlannedOutput {
            name: key("cad"),
            format: OutputFormat::FreeCad,
        }],
        ..ModelParts::default()
    }
}

fn model(parts: ModelParts) -> ParametricModel {
    ParametricModel::new(key("stand"), parts).unwrap()
}

fn written(model: &ParametricModel, mode: HistoryMode) -> Result<WrittenOutput, OutputError> {
    model
        .rebuild()
        .unwrap()
        .write_with_history(&key("cad"), mode)
}

fn refused(model: &ParametricModel) -> String {
    written(model, HistoryMode::Strict).unwrap_err().to_string()
}

fn xml(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut file = zip.by_name("Document.xml").unwrap();
    file.read_to_string(&mut text).unwrap();
    text
}

/// What the document says about the object with this label, whatever its name
#[derive(Debug)]
struct Stored {
    kind: String,
    data: String,
}

impl Stored {
    fn value(&self, property: &str, attribute: &str) -> &str {
        let own = self
            .data
            .split(&format!("<Property name=\"{property}\""))
            .nth(1);
        let own = own.unwrap_or_else(|| panic!("no {property} in {}", self.data));
        let own = own.split("</Property>").next().unwrap();
        let own = own.split(&format!(" {attribute}=\"")).nth(1);
        own.unwrap_or_else(|| panic!("no {attribute} in {property}"))
            .split('"')
            .next()
            .unwrap()
    }

    fn number(&self, property: &str, attribute: &str) -> f64 {
        self.value(property, attribute).parse().unwrap()
    }

    fn formulas(&self) -> BTreeMap<&str, &str> {
        let all = self.data.split("<Expression path=\".").skip(1);
        all.map(|own| {
            let (path, rest) = own.split_once("\" expression=\"").unwrap();
            (path, rest.split('"').next().unwrap())
        })
        .collect()
    }

    /// The body and the face number, if any, that one side refers to
    fn subs(&self, side: usize) -> Vec<&str> {
        let start = format!("<Property name=\"Reference{side}\" ");
        let own = self.data.split_once(&start).unwrap().1;
        let own = own.split("</Property>").next().unwrap();
        let all = own.split("<Sub value=\"").skip(1);
        all.map(|sub| sub.split('"').next().unwrap()).collect()
    }
}

fn stored(bytes: &[u8]) -> BTreeMap<String, Stored> {
    let text = xml(bytes);
    let read = read_fcstd(bytes).unwrap();
    let data = text.split_once("<ObjectData").unwrap().1;
    let one = |own: feruscad_files::FcstdObject| {
        let start = data.split_once(&format!("<Object name=\"{}\"", own.name));
        let data = start.unwrap().1.split("</Object>").next().unwrap();
        let data = data.to_owned();
        (
            own.label,
            Stored {
                kind: own.kind,
                data,
            },
        )
    };
    read.objects.into_iter().map(one).collect()
}

fn report(written: &WrittenOutput) -> &FcstdAssemblyReport {
    written.assembly.as_ref().unwrap()
}

fn joints(report: &FcstdAssemblyReport) -> Vec<(&str, FcstdJointType)> {
    let all = report.functioning_joints();
    all.map(|(mate, joint)| (mate.as_str(), joint)).collect()
}

fn labels(report: &FcstdAssemblyReport) -> Vec<String> {
    report
        .fixed_placements
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn outcome(written: &WrittenOutput, of: ItemId, what: IntentKind) -> Outcome {
    let mut all = written.transfers.iter();
    all.find(|own| own.of == of && own.what == what)
        .unwrap()
        .outcome
}

#[track_caller]
fn assert_near(found: f64, wanted: f64) {
    assert!((found - wanted).abs() < 1e-9, "{found} is not {wanted}");
}

#[test]
fn every_mate_hold_and_driven_place_is_a_native_relationship() {
    let model = model(parts());
    let written = written(&model, HistoryMode::Strict).unwrap();
    let report = report(&written);
    assert_eq!(
        joints(report),
        [
            ("in_hole", FcstdJointType::Cylindrical),
            ("on_top", FcstdJointType::Distance),
            ("lid_rests", FcstdJointType::Distance),
            ("lid_right", FcstdJointType::Distance),
            ("lid_front", FcstdJointType::Distance),
            ("leans", FcstdJointType::Angle),
        ]
    );
    let others: Vec<_> = (report.functioning_relationships.iter())
        .filter(|own| !matches!(own.kind, FcstdRelationshipKind::Joint { .. }))
        .map(|own| (own.object.as_str(), own.kind.clone(), own.is_driven))
        .collect();
    let occurrence = |name| key(name);
    assert_eq!(
        others,
        [
            (
                "GroundedJoint",
                FcstdRelationshipKind::Grounded {
                    occurrence: occurrence("plate")
                },
                false
            ),
            (
                "GroundedJoint001",
                FcstdRelationshipKind::Grounded {
                    occurrence: occurrence("post")
                },
                true
            ),
            (
                "GroundedJoint002",
                FcstdRelationshipKind::Grounded {
                    occurrence: occurrence("block")
                },
                false
            ),
        ]
    );
    assert!(labels(report).is_empty());
    assert_eq!(report.unsupported_relationships, []);
    for name in [
        "in_hole",
        "on_top",
        "lid_rests",
        "lid_right",
        "lid_front",
        "leans",
    ] {
        let of = ItemId::Mate(model.mate_id(&key(name)).unwrap());
        assert_eq!(
            outcome(&written, of, IntentKind::Mates),
            Outcome::Translated
        );
    }
    let post = ItemId::Occurrence(model.occurrence_id(&key("post")).unwrap());
    assert_eq!(
        outcome(&written, post, IntentKind::Places),
        Outcome::Translated
    );

    let all = stored(&written.bytes);
    assert_eq!(all["stand"].kind, "Assembly::AssemblyObject");
    assert_eq!(all["Joints"].kind, "Assembly::JointGroup");
    assert_eq!(
        all["plate grounded"].value("ObjectToGround", "value"),
        "Part"
    );
    assert_eq!(
        all["plate grounded"].value("Proxy", "class"),
        "GroundedJoint"
    );
    let rows = [
        ("in_hole", "2"),
        ("on_top", "5"),
        ("lid_rests", "5"),
        ("leans", "8"),
    ];
    for (name, row) in rows {
        let own = &all[name];
        assert_eq!(own.kind, "App::FeaturePython");
        assert_eq!(own.value("JointType", "value"), row, "{name}");
        assert_eq!(own.value("JointType", "count"), "13");
        assert_eq!(own.value("Proxy", "module"), "JointObject");
        assert_eq!(
            own.value("Reference1", "type"),
            "App::PropertyXLinkSubHidden"
        );
        assert_eq!(own.value("Reference1", "name"), "Assembly");
        assert_eq!(own.subs(1).len(), 2);
        assert!(
            own.subs(1)[0].starts_with("Part.Body."),
            "{:?}",
            own.subs(1)
        );
    }
    assert!(all["on_top"].subs(2)[0].starts_with("Part001.Body001."));

    let on_top = &all["on_top"];
    assert_eq!(on_top.value("Distance", "type"), "App::PropertyLength");
    assert_near(on_top.number("Distance", "value"), 5.);
    assert_near(on_top.number("Placement1", "Pz"), 10.);
    assert_near(on_top.number("Placement2", "Pz"), 20.);
    assert_eq!(
        on_top.formulas(),
        BTreeMap::from([
            ("Distance", "((Parameters.p_gap * 2)) * 1 mm"),
            ("Placement1.Base.z", "(Parameters.p_thick) * 1 mm"),
            ("Placement2.Base.z", "((Parameters.p_thick * 2)) * 1 mm"),
        ])
    );
    let in_hole = &all["in_hole"];
    assert_near(in_hole.number("Placement1", "Px"), 15.);
    assert_near(in_hole.number("Placement1", "Py"), 5.);
    assert_eq!(
        in_hole.formulas()["Placement1.Base.x"],
        "((Parameters.p_width / 4)) * 1 mm"
    );
    let right = all["lid_right"].formulas();
    assert_eq!(
        right["Placement2.Base.x"],
        "((Parameters.p_width / 3)) * 1 mm"
    );
    let leans = &all["leans"];
    assert_near(leans.number("Distance", "value"), 30.);
    assert_near(leans.number("Angle", "value"), 30.);
    assert_eq!(leans.formulas()["Distance"], "(Parameters.p_tilt) * 1 mm");
    assert_eq!(leans.formulas()["Angle"], "(Parameters.p_tilt) * 1 deg");
    assert_eq!(all["lid_rests"].number("Distance", "value"), 0.);
    let place = all["post"].formulas()["Placement"];
    assert!(place.contains("(Parameters.p_turn) * 1 deg"), "{place}");
    assert!(place.contains("((-Parameters.p_width)) * 1 mm"), "{place}");
    assert!(all["block"].formulas().is_empty());
}

/// Moves each frame of a joint into the assembly
fn frames(
    all: &BTreeMap<String, Stored>,
    built: &Rebuilt,
    joint: &str,
    between: [&str; 2],
) -> [[V3; 2]; 2] {
    let own = &all[joint];
    let mut side = 0;
    between.map(|name| {
        side += 1;
        let property = format!("Placement{side}");
        let number = |attribute| own.number(&property, attribute);
        let [x, y, z, w] = ["Q0", "Q1", "Q2", "Q3"].map(number);
        let along = v3(
            2. * (x * z + w * y),
            2. * (y * z - w * x),
            1. - 2. * (x * x + y * y),
        );
        let place = built.place(&key(name)).unwrap();
        let at = v3(number("Px"), number("Py"), number("Pz"));
        [place.point(at), place.map().vector(along)]
    })
}

#[test]
fn an_edited_parameter_moves_geometry_places_and_joints_together() {
    let model = model(parts());
    let before = written(&model, HistoryMode::Strict).unwrap();
    let edited = [
        ("width", mm(84.)),
        ("thick", mm(16.)),
        ("tilt", Formula::degrees(50.)),
        ("turn", Formula::degrees(-35.)),
    ]
    .into_iter()
    .fold(model.clone(), |model, (name, value)| {
        model.with_parameter(&key(name), value).unwrap()
    });
    let after = written(&edited, HistoryMode::Strict).unwrap();
    let (old, new) = (stored(&before.bytes), stored(&after.bytes));
    assert_eq!(report(&before), report(&after));
    for (label, own) in &old {
        assert_eq!(own.formulas(), new[label].formulas(), "{label}");
    }
    for (model, all, [gap, tilt]) in [(&model, &old, [2.5, 30.]), (&edited, &new, [4., 50.])] {
        let built = model.rebuild().unwrap();
        let gap_of = |name, between| {
            let [[a, along], [b, _]] = frames(all, &built, name, between);
            (b - a).dot(along)
        };
        for (name, moves, wanted) in [
            ("on_top", "pin", gap * 2.),
            ("lid_rests", "lid", 0.),
            ("lid_right", "lid", -gap),
            ("lid_front", "lid", -2.),
        ] {
            assert!(
                (gap_of(name, ["plate", moves]) - wanted).abs() < 1e-6,
                "{name}"
            );
            assert_near(all[name].number("Distance", "value"), wanted);
        }
        let [[a, along], [b, other]] = frames(all, &built, "in_hole", ["plate", "pin"]);
        assert!((b - a).cross(along).len() < 1e-6 && along.dot(other) > 1. - 1e-9);
        let [[_, along], [_, other]] = frames(all, &built, "leans", ["plate", "flap"]);
        let leaning = turned(tilt, Direction::X).map().vector(v3(0., 0., 1.));
        assert_near(along.dot(other), leaning.z);
        let post = built.place(&key("post")).unwrap().map().origin;
        for (attribute, wanted) in [("Px", post.x), ("Py", post.y), ("Pz", post.z)] {
            assert_near(all["post"].number("Placement", attribute), wanted);
        }
    }
    assert_near(new["post"].number("Placement", "Px"), -84.);
    assert_near(new["post"].number("Placement", "Pz"), 9.);
    assert_near(new["block"].number("Placement", "Py"), -60.);
}

#[test]
fn a_held_part_with_a_driven_place_moves_its_ground_along() {
    let mut parts = parts();
    parts.parts[0].place = Some(PlannedTransform::Translate([mm(0.), mm(0.), of("thick")]));
    let written = written(&model(parts), HistoryMode::Strict).unwrap();
    let all = stored(&written.bytes);
    let formula = all["plate"].formulas()["Placement"];
    assert!(formula.contains("(Parameters.p_thick) * 1 mm"));
    assert_eq!(all["plate grounded"].formulas()["Placement"], formula);
    assert_near(all["plate grounded"].number("Placement", "Pz"), 10.);
    let is_ground = |own: &&feruscad_files::FcstdRelationship| {
        matches!(own.kind, FcstdRelationshipKind::Grounded { .. })
    };
    let report = report(&written);
    assert!(
        report
            .functioning_relationships
            .iter()
            .find(is_ground)
            .unwrap()
            .is_driven
    );
}

#[test]
fn what_freecad_cannot_keep_is_refused_or_reported_apart() {
    let straight = |parts: &mut ModelParts| {
        parts.mates[5].rule = PlannedMateRule::Angle(of("tilt") * 6.);
    };
    let mut only_angle = parts();
    straight(&mut only_angle);
    let only_angle = model(only_angle);
    assert!(refused(&only_angle).contains("mate leans: the angle joint of FreeCAD"));
    let loose = written(&only_angle, HistoryMode::AllowFixed).unwrap();
    let report = report(&loose);
    assert_eq!(joints(report).len(), 5);
    assert_eq!(labels(report), ["flap"]);
    let [lost] = report.unsupported_relationships.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(lost.of, FcstdRelationshipSource::Mate(key("leans")));
    assert!(!stored(&loose.bytes).contains_key("leans"));
    let of = ItemId::Mate(only_angle.mate_id(&key("leans")).unwrap());
    assert_eq!(outcome(&loose, of, IntentKind::Mates), Outcome::Fixed);
}

#[test]
fn a_joint_that_no_longer_reaches_a_grounded_part_does_not_count() {
    let mut parts = parts();
    parts.mates[5].rule = PlannedMateRule::Angle(Formula::degrees(180.));
    parts.mates.push(mate(
        "on_flap",
        ["flap"],
        face("leaf").end(),
        ["block"],
        face("cube").start(),
        PlannedMateRule::Coincident,
    ));
    let written = written(&model(parts), HistoryMode::AllowFixed).unwrap();
    let report = report(&written);
    assert_eq!(labels(report), ["flap", "block"]);
    let lost: Vec<_> = report
        .unsupported_relationships
        .iter()
        .map(|own| own.of.to_string())
        .collect();
    assert_eq!(lost, ["mate leans", "mate on_flap"]);
    assert_eq!(joints(report).len(), 5);
}

fn with_lost_lid_mate() -> ModelParts {
    let mut parts = parts();
    // At the nominal width the right edge is vertical, but an edit turns it.
    let corners = [
        ("a", mm(0.), 0.),
        ("b", of("width") / 3., 0.),
        ("c", mm(20.), 20.),
        ("d", mm(0.), 20.),
    ];
    let sketch = PlannedSketch::new(
        corners
            .iter()
            .map(|(name, _, _)| PlannedPoint {
                name: key(name),
                near: v2(0., 0.),
            })
            .collect(),
        corners
            .into_iter()
            .map(|(name, x, y)| PlannedRule::Coordinates {
                point: key(name),
                x,
                y: mm(y),
            })
            .collect(),
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap();
    parts.parts[2] = part("lid", "cover", sketch, mm(4.));
    parts
}

#[test]
fn a_lost_determining_joint_also_loses_the_start_formula() {
    let mut parts = with_lost_lid_mate();
    parts.parts[2].place = Some(PlannedTransform::Translate([of("gap"), mm(0.), mm(0.)]));
    let model = model(parts);
    assert_eq!(model.rebuild().unwrap().placed()[2].freedom, 0);
    let written = written(&model, HistoryMode::AllowFixed).unwrap();
    let report = report(&written);
    assert_eq!(joints(report).len(), 5);
    for loss in [
        FcstdRelationshipSource::Mate(key("lid_right")),
        FcstdRelationshipSource::Placement(key("lid")),
    ] {
        assert!(report.why_unsupported(&loss).is_some(), "{report:?}");
    }
    let id = ItemId::Occurrence(model.occurrence_id(&key("lid")).unwrap());
    assert_eq!(outcome(&written, id, IntentKind::Places), Outcome::Fixed);
}

#[test]
fn a_lost_lid_mate_also_loses_the_start_formula_of_a_block_on_the_lid() {
    let mut parts = with_lost_lid_mate();
    parts.parts[5].place = Some(PlannedTransform::Translate([of("gap"), mm(0.), mm(0.)]));
    parts.occurrences[5].place = at(0., 0., 14.);
    for (name, lid, block) in [
        ("above", face("cover").end(), face("cube").start()),
        ("left", face("cover").side(3, 4), face("cube").side(3, 4)),
        ("front", face("cover").side(0, 4), face("cube").side(0, 4)),
    ] {
        parts.mates.push(mate(
            name,
            ["lid"],
            lid,
            ["block"],
            block,
            PlannedMateRule::Coincident,
        ));
    }
    let model = model(parts);
    assert_eq!(model.rebuild().unwrap().placed()[5].freedom, 0);
    let written = written(&model, HistoryMode::AllowFixed).unwrap();
    let report = report(&written);
    assert_eq!(joints(report).len(), 8);
    let losses: Vec<_> = report
        .unsupported_relationships
        .iter()
        .map(|loss| &loss.of)
        .collect();
    assert_eq!(
        losses,
        [
            &FcstdRelationshipSource::Mate(key("lid_right")),
            &FcstdRelationshipSource::Placement(key("block")),
        ]
    );
    let id = ItemId::Occurrence(model.occurrence_id(&key("block")).unwrap());
    assert_eq!(outcome(&written, id, IntentKind::Places), Outcome::Fixed);
}

#[test]
fn a_lost_mate_does_not_affect_another_group_on_the_same_stationary_plate() {
    let mut parts = parts();
    parts.occurrences[0].is_held = false;
    parts.mates[5].rule = PlannedMateRule::Angle(Formula::degrees(180.));
    parts.parts[2].place = Some(PlannedTransform::Translate([of("gap"), mm(0.), mm(0.)]));
    let model = model(parts);
    let written = written(&model, HistoryMode::AllowFixed).unwrap();
    let report = report(&written);
    assert_eq!(joints(report).len(), 5);
    assert_eq!(report.unsupported_relationships.len(), 1);
    assert_eq!(
        report.unsupported_relationships[0].of,
        FcstdRelationshipSource::Mate(key("leans"))
    );
    let id = ItemId::Occurrence(model.occurrence_id(&key("lid")).unwrap());
    assert_eq!(
        outcome(&written, id, IntentKind::Places),
        Outcome::Translated
    );
}

#[test]
fn a_free_part_with_a_driven_start_is_no_functioning_place() {
    let mut parts = parts();
    parts.parts[3].place = Some(PlannedTransform::Translate([of("width"), mm(0.), mm(0.)]));
    let model = model(parts);
    assert!(refused(&model).contains("place of flap: its mates leave it free to move"));
    let written = written(&model, HistoryMode::AllowFixed).unwrap();
    let report = report(&written);
    let of = FcstdRelationshipSource::Placement(key("flap"));
    assert!(report.why_unsupported(&of).is_some());
    assert_eq!(joints(report).len(), 6);
    let id = ItemId::Occurrence(model.occurrence_id(&key("flap")).unwrap());
    assert_eq!(outcome(&written, id, IntentKind::Places), Outcome::Fixed);
    assert!(stored(&written.bytes)["flap"].formulas().is_empty());
}

#[test]
fn a_face_without_a_formula_for_its_place_is_refused() {
    let mut parts = parts();
    let points = [("a", 0., 0.), ("b", 0., 0.), ("c", 0., 0.)];
    let places = [[mm(0.), mm(0.)], [of("width"), mm(0.)], [mm(0.), mm(20.)]];
    let wedge = PlannedSketch::new(
        points
            .map(|(name, x, y)| PlannedPoint {
                name: key(name),
                near: v2(x, y),
            })
            .to_vec(),
        points
            .into_iter()
            .zip(places)
            .map(|((name, _, _), [x, y])| PlannedRule::Coordinates {
                point: key(name),
                x,
                y,
            })
            .collect(),
        PlannedLoop::Polygon(points.map(|(name, _, _)| key(name)).to_vec()),
        vec![],
    )
    .unwrap();
    parts.parts[3] = part("flap", "leaf", wedge, mm(3.));
    parts.mates[5] = mate(
        "leans",
        ["plate"],
        face("base").side(0, 4),
        ["flap"],
        face("leaf").side(1, 3),
        PlannedMateRule::Coincident,
    );
    assert!(refused(&model(parts)).contains("mate leans: a parameter moves the face"));
}

#[test]
fn places_without_mates_keep_plain_parts() {
    let mut parts = parts();
    parts.mates.clear();
    let written = written(&model(parts), HistoryMode::Strict).unwrap();
    let report = report(&written);
    assert_eq!(report.functioning_relationships.len(), 1);
    assert_eq!(labels(report), ["plate", "pin", "lid", "flap", "block"]);
    let all = stored(&written.bytes);
    assert!(all.values().all(|own| !own.kind.starts_with("Assembly::")));
    assert!(all["post"].formulas()["Placement"].contains("p_turn"));
}

#[test]
fn the_writer_for_checked_parts_relates_them_too() {
    let mut parts = parts();
    parts.occurrences.retain(|own| own.name != key("block"));
    parts.parts.retain(|own| own.name != key("block"));
    let (file, transfers) = checked_assembly(parts, HistoryMode::Strict).unwrap();
    assert_eq!(joints(&file.assembly).len(), 6);
    assert_eq!(file.assembly.fixed_placements, []);
    assert_eq!(file.assembly.functioning_relationships.len(), 8);
    let is_mate = |own: &&Transfer| own.what == IntentKind::Mates;
    assert_eq!(transfers.iter().filter(is_mate).count(), 6);
    assert!(
        transfers
            .iter()
            .filter(is_mate)
            .all(|own| own.outcome == Outcome::Translated)
    );
    assert_eq!(
        stored(&file.bytes)["whole"].kind,
        "Assembly::AssemblyObject"
    );
}

#[test]
fn a_checked_assembly_keeps_other_joints_when_one_is_unsupported() {
    let mut parts = parts();
    parts.mates[5].rule = PlannedMateRule::Angle(Formula::degrees(180.));
    assert!(checked_assembly(parts.clone(), HistoryMode::Strict).is_err());
    let (file, transfers) = checked_assembly(parts, HistoryMode::AllowFixed).unwrap();
    assert_eq!(joints(&file.assembly).len(), 5);
    assert_eq!(labels(&file.assembly), ["flap"]);
    assert_eq!(file.assembly.unsupported_relationships.len(), 1);
    assert!(!file.assembly.joint_driven_placements.contains(&key("flap")));
    assert!(file.assembly.joint_driven_placements.contains(&key("lid")));
    assert_eq!(
        transfers
            .iter()
            .filter(|t| t.what == IntentKind::Mates && t.outcome == Outcome::Fixed)
            .count(),
        1
    );
}

fn checked_assembly(
    parts: ModelParts,
    mode: HistoryMode,
) -> Result<(feruscad_files::FcstdFile, Vec<Transfer>), OutputError> {
    let model = model(parts);
    let built = model.rebuild().unwrap();
    let document = FcstdModel {
        name: "whole".parse().unwrap(),
        parts: (built.placed().iter())
            .map(|own| {
                let body = built.parts()[own.part].single_body().unwrap();
                FcstdPart {
                    name: own.name.as_str().parse().unwrap(),
                    place: own.place,
                    bodies: vec![FcstdBody {
                        name: own.name.as_str().parse().unwrap(),
                        solid: &body.solid,
                        history: &body.history,
                        paint: FcstdPaint::Plain,
                    }],
                }
            })
            .collect(),
    };
    let keys = (document.parts.iter())
        .map(|own| (own.name.clone(), key(&own.name.to_string())))
        .collect();
    match mode {
        HistoryMode::Strict => built.write_editable_freecad(&document, &keys),
        HistoryMode::AllowFixed => built.write_editable_freecad_assembly(&document, &keys, mode),
    }
}

const NATIVE: &str = r#"
import FreeCAD as App, Part, Sketcher, _PartDesign, json, math, pathlib, sys, tempfile
import JointObject
before, edits, after = json.loads(sys.argv[1])
worst = 0.0
def near(a, b, what):
    global worst
    worst = max(worst, abs(a - b))
    assert abs(a - b) < 1e-5, (what, a, b)
def named(doc, label):
    found = [o for o in doc.getObjectsByLabel(label) if o.TypeId != 'PartDesign::Body']
    assert len(found) == 1, (label, found)
    return found[0]
def check(doc, wanted):
    doc.recompute()
    for obj in doc.Objects:
        assert 'Invalid' not in obj.State, (obj.Name, obj.State)
    assembly = named(doc, 'stand')
    assert assembly.TypeId == 'Assembly::AssemblyObject'
    assert assembly.solve() == 0
    for label, points in wanted['points']:
        part = named(doc, label)
        for local, world in points:
            at = part.Placement.multVec(App.Vector(*local))
            for a, b in zip(at, world):
                near(a, b, (label, local))
    for label, volume in wanted['volumes']:
        body = [o for o in named(doc, label).Group if o.TypeId == 'PartDesign::Body']
        assert len(body) == 1 and body[0].Shape.isValid()
        assert abs(body[0].Shape.Volume - volume) < volume * 1e-9, (label, body[0].Shape.Volume)
    group = [o for o in assembly.Group if o.TypeId == 'Assembly::JointGroup'][0]
    joints = {o.Label: o for o in group.Group if hasattr(o, 'JointType')}
    for label, kind, distance in wanted['joints']:
        joint = joints[label]
        assert joint.JointType == kind and joint.Activated and joint.Detach1 and joint.Detach2
        assert isinstance(joint.Proxy, JointObject.Joint)
        near(float(joint.Distance), distance, label)
    grounds = [o for o in group.Group if hasattr(o, 'ObjectToGround')]
    assert [o.ObjectToGround.Label for o in grounds] == ['plate']
    up = App.Vector(0, 0, 1)
    flap = named(doc, 'flap').Placement.Rotation.multVec(up)
    near(math.degrees(flap.getAngle(up)), wanted['tilt'], 'tilt')
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / 'test.FCStd'
    path.write_bytes(sys.stdin.buffer.read())
    doc = App.openDocument(str(path))
    check(doc, before)
    for name, value in edits:
        setattr(doc.Parameters, 'p_' + name, value)
    check(doc, after)
    doc.save()
    App.closeDocument(doc.Name)
    doc = App.openDocument(str(path))
    check(doc, after)
    lid = named(doc, 'lid')
    lid.Placement = App.Placement(App.Vector(1, 2, 90), lid.Placement.Rotation)
    check(doc, after)
print('FreeCAD', '.'.join(App.Version()[:3]), 'largest error in mm or degrees', worst)
"#;

#[test]
fn freecad_solves_the_joints_again_after_an_edit() {
    let Some(python) = std::env::var_os("FREECAD_PYTHON") else {
        return;
    };
    let before = model(parts());
    let edits = [
        ("width", 84.),
        ("thick", 16.),
        ("tilt", 50.),
        ("turn", -35.),
    ];
    let after = edits
        .into_iter()
        .fold(before.clone(), |model, (name, value)| {
            let is_angle = ["tilt", "turn"].contains(&name);
            let value = if is_angle {
                Formula::degrees(value)
            } else {
                mm(value)
            };
            model.with_parameter(&key(name), value).unwrap()
        });
    let wanted = |model: &ParametricModel| {
        let built = model.rebuild().unwrap();
        let value = |name| model.parameters().value(&key(name)).unwrap().value;
        // the pin can turn around its axis and the flap can slide, so only their fixed points count
        let points = |name: &str, all: &[[f64; 3]]| {
            let place = built.place(&key(name)).unwrap();
            let one = |own: &[f64; 3]| {
                let at = place.point(v3(own[0], own[1], own[2]));
                [*own, [at.x, at.y, at.z]]
            };
            serde_json::json!([name, all.iter().map(one).collect::<Vec<_>>()])
        };
        let corners = [[0., 0., 0.], [9., 0., 0.], [0., 7., 3.]];
        let [width, thick, bore] = ["width", "thick", "bore"].map(value);
        let disc = |radius: f64| std::f64::consts::PI * radius * radius;
        let volumes = [
            ("plate", (width * 40. - disc(bore / 2.)) * thick),
            ("pin", disc(bore / 2. - 0.2) * thick * 2.),
            ("lid", width / 3. * 20. * 4.),
            ("flap", 600.),
            ("post", 432.),
            ("block", 125.),
        ];
        serde_json::json!({
            "points": [
                points("plate", &corners), points("lid", &corners), points("post", &corners),
                points("block", &corners), points("pin", &[[0., 0., 0.], [0., 0., 9.]]),
            ],
            "volumes": volumes,
            "joints": [
                ("in_hole", "Cylindrical", 0.), ("on_top", "Distance", value("gap") * 2.),
                ("lid_rests", "Distance", 0.), ("lid_right", "Distance", -value("gap")),
                ("lid_front", "Distance", -2.), ("leans", "Angle", value("tilt")),
            ],
            "tilt": value("tilt"),
        })
    };
    let expected = serde_json::json!([wanted(&before), edits, wanted(&after)]);
    let bytes = written(&before, HistoryMode::Strict).unwrap().bytes;
    let mut child = Command::new(python)
        .args(["-c", NATIVE, &expected.to_string()])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&bytes).unwrap();
    assert!(child.wait().unwrap().success());
}
