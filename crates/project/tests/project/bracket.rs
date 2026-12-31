//! A plate with a hole and a round corner, and a pin that mates keep in the hole

use std::collections::{BTreeMap, BTreeSet};

use feruscad_files::StepSchema;
use feruscad_files::parametric::{
    Check, Depth, EdgeName, FirstFeature, FirstWork, Formula, IntentKind, ItemId, Key, Limit,
    ModelParts, Occurrence, OccurrenceFace, Origin, Outcome, OutputFormat, Parameters,
    ParametricModel, PlannedFeature, PlannedLoop, PlannedMate, PlannedMateRule, PlannedOutput,
    PlannedPart, PlannedPlane, PlannedPoint, PlannedRequirement, PlannedRule, PlannedSketch,
    Purpose, StepOrigin, Support, Transfer, Work,
};
use feruscad_kernel::{Affine, FaceName, Placement, v2, v3};
use feruscad_project::{
    ArtifactDraft, ArtifactFormat, ArtifactRole, FileName, Metadata, MetadataKind, Project,
    ProjectParts, Sources, Verdict, VerdictDraft,
};

pub(crate) const SOURCE: &[u8] = b"width = 60mm\nplate(width, width * 2 / 3)\n";

pub(crate) fn key(name: &str) -> Key {
    name.parse().unwrap()
}

pub(crate) fn file(name: &str) -> FileName {
    name.parse().unwrap()
}

pub(crate) fn of(name: &str) -> Formula {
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

/// A rectangle with every rule that a sketch can have
pub(crate) fn rectangle(width: Formula, depth: Formula) -> PlannedSketch {
    let zero = || Formula::mm(0.0);
    let (a, b, c, d) = (|| key("a"), || key("b"), || key("c"), || key("d"));
    PlannedSketch::new(
        vec![
            point("a", 0.0, 0.0),
            point("b", 9.0, 0.0),
            point("c", 9.0, 9.0),
            point("d", 0.0, 9.0),
            point("m", 4.5, 0.0),
        ],
        vec![
            PlannedRule::At {
                point: a(),
                x: zero(),
                y: zero(),
            },
            PlannedRule::Horizontal { a: a(), b: b() },
            PlannedRule::Vertical { a: b(), b: c() },
            PlannedRule::Angle {
                a: a(),
                b: b(),
                c: a(),
                d: d(),
                angle: Formula::degrees(90.0),
            },
            PlannedRule::EqualLength {
                a: a(),
                b: d(),
                c: b(),
                d: c(),
            },
            PlannedRule::Distance {
                a: a(),
                b: b(),
                length: width.clone(),
            },
            PlannedRule::Distance {
                a: a(),
                b: d(),
                length: depth,
            },
            PlannedRule::OnLine {
                point: key("m"),
                a: a(),
                b: b(),
            },
            PlannedRule::Distance {
                a: a(),
                b: key("m"),
                length: width / 2.0,
            },
        ],
        PlannedLoop::Polygon(vec![a(), b(), c(), d()]),
        Vec::new(),
    )
    .unwrap()
}

pub(crate) fn circle(x: Formula, y: Formula, radius: Formula) -> PlannedSketch {
    let rule = PlannedRule::At {
        point: key("m"),
        x,
        y,
    };
    let outline = PlannedLoop::Circle {
        center: key("m"),
        radius,
    };
    PlannedSketch::new(vec![point("m", 0.0, 0.0)], vec![rule], outline, Vec::new()).unwrap()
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

pub(crate) fn parts() -> ModelParts {
    let parameters = [
        ("depth", of("width") * Formula::number(2.0) / 3.0),
        ("width", Formula::mm(60.0)),
        ("thick", Formula::mm(10.0)),
        ("bore", Formula::mm(12.0)),
        ("wall", (of("depth") - of("bore")) / 2.0),
        ("play", -(-Formula::mm(0.1 + 0.3))),
    ];
    let parameters = parameters.map(|(name, own)| (key(name), own)).to_vec();
    let base = face("base");
    let plate = PlannedPart::single(
        key("plate"),
        pad("base", rectangle(of("width"), of("depth")), of("thick")),
        vec![
            PlannedFeature {
                name: key("hole"),
                work: Work::Pocket {
                    on: Support::Face(base.end()),
                    sketch: circle(of("width") / 2.0, of("depth") / 2.0, of("bore") / 2.0),
                    depth: Depth::Through,
                },
                origin: StepOrigin::Authored,
            },
            PlannedFeature {
                name: key("soft"),
                work: Work::Round {
                    edges: vec![EdgeName([base.side(1, 4), base.side(2, 4)])],
                    radius: of("thick") / 2.0,
                },
                origin: StepOrigin::Inferred,
            },
            PlannedFeature {
                name: key("flat"),
                work: Work::Chamfer {
                    edges: vec![EdgeName([base.side(3, 4), base.side(0, 4)])],
                    size: Formula::mm(1.5),
                },
                origin: StepOrigin::Generated,
            },
        ],
    );
    let zero = || Formula::mm(0.0);
    let slim = (of("bore") - of("play")) / 2.0;
    let pin = PlannedPart::single(
        key("pin"),
        pad("rod", circle(zero(), zero(), slim), of("thick") * 2.0),
        Vec::new(),
    );
    let turned = Affine::turn_z(30.0).then(Affine::shift(v3(1.0 / 3.0, -7.0, 20.0)));
    let there = |name: &str, part: &str, place, is_held| Occurrence {
        name: key(name),
        part: key(part),
        place,
        is_held,
    };
    let side = |of: &str, face| OccurrenceFace { of: key(of), face };
    let needs = |name: &str, purpose, check| PlannedRequirement {
        name: key(name),
        purpose,
        reason: format!("{name} hat \"Größe\"\nund Grund"),
        check,
    };
    let output = |name: &str, format| PlannedOutput {
        name: key(name),
        format,
    };
    ModelParts {
        parameters: Parameters::new(parameters).unwrap(),
        parts: vec![plate, pin],
        occurrences: vec![
            there("ground", "plate", Placement::STILL, true),
            there("left_pin", "pin", Placement::new(turned).unwrap(), false),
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
                stays: side("ground", base.end()),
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
            needs(
                "thin_enough",
                Purpose::Functional,
                Check::Distance {
                    part: key("plate"),
                    between: [base.start(), base.end()],
                    limit: Limit::AtMost,
                    size: Formula::mm(5.0),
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

/// The model with a note about something that a reader could not take over
pub(crate) fn bracket() -> ParametricModel {
    let model = ParametricModel::new(key("bracket"), parts()).unwrap();
    let note = Transfer {
        what: IntentKind::Mates,
        of: ItemId::Mate(model.mate_id(&key("in_hole")).unwrap()),
        origin: Origin::Inferred,
        outcome: Outcome::Translated,
        why: "it was a screw joint".into(),
    };
    model.with_note(note).unwrap()
}

pub(crate) fn sources(main: &[u8]) -> Sources {
    let files = [
        ("main.fcad", main.to_vec()),
        ("lib/pin.fcad", b"pin = 1mm\n".to_vec()),
    ];
    let files = files.map(|(name, own)| (file(name), own));
    Sources::new(file("main.fcad"), files).unwrap()
}

pub(crate) fn note(kind: MetadataKind, text: &str) -> Metadata {
    Metadata {
        kind,
        contents: text.as_bytes().to_vec().into(),
    }
}

/// All of the bracket: measured by a rebuild, written as STEP, and with a load that a test bench
/// found it to hold
pub(crate) fn whole() -> Project {
    let built = bracket().rebuild().unwrap();
    let step = built.write(&key("cad")).unwrap();
    let metadata = BTreeMap::from([
        (
            file("printer.json"),
            note(MetadataKind::Printer, "{\"nozzle\": 0.4}\n"),
        ),
        (
            file("filament.txt"),
            note(MetadataKind::Material, "PETG, dried\n"),
        ),
    ]);
    let project = Project::new(ProjectParts {
        sources: sources(SOURCE),
        model: built.model().clone(),
        imports: BTreeMap::new(),
        metadata,
    });
    project
        .unwrap()
        .with_artifact(ArtifactDraft {
            name: file("bracket.step"),
            format: ArtifactFormat::Step,
            role: ArtifactRole::Exchange,
            contents: step.bytes,
            transfers: step.transfers,
        })
        .and_then(|own| {
            own.with_artifact(ArtifactDraft {
                name: file("bracket.glb"),
                format: ArtifactFormat::Glb,
                role: ArtifactRole::Preview,
                contents: b"glTF for the viewer".to_vec(),
                transfers: Vec::new(),
            })
        })
        .and_then(|own| own.with_verdict(bench()))
        .unwrap()
}

/// The word of a test bench about the STEP file
pub(crate) fn bench() -> VerdictDraft {
    VerdictDraft {
        requirements: BTreeSet::from([key("holds_the_load")]),
        by: "bench 2.1".into(),
        settings: "50 N for 60 s".into(),
        artifacts: BTreeSet::from([file("bracket.step")]),
        verdict: Verdict::Holds,
    }
}
