//! A model with every check of an assembly, all of which hold

use feruscad_files::parametric::*;
use feruscad_kernel::v2;
use feruscad_units::{Dimension, Quantity};

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}

pub fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

pub fn quantity(value: f64, dimension: Dimension) -> Quantity {
    Quantity { value, dimension }
}

pub fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn way(axis: CardinalAxis) -> PlannedDirection {
    PlannedDirection::Cardinal(axis)
}

/// Around a point of the x axis
fn drawing(
    x: f64,
    outline: impl FnOnce(Key) -> PlannedLoop,
    hole: Option<Formula>,
) -> PlannedSketch {
    let center = key("center");
    let holes = hole.map(|radius| PlannedLoop::Circle {
        center: center.clone(),
        radius,
    });
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(x, 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(x),
            y: mm(0.),
        }],
        outline(center),
        holes.into_iter().collect(),
    )
    .unwrap()
}

pub fn rectangle(x: f64, width: Formula, hole: Option<Formula>) -> PlannedSketch {
    let outline = |center| PlannedLoop::RoundedRectangle {
        center,
        width,
        height: mm(16.),
        radius: mm(0.),
    };
    drawing(x, outline, hole)
}

pub fn pad(name: &str, sketch: PlannedSketch, height: Formula, z: Formula) -> PlannedBody {
    PlannedBody {
        name: key(name),
        first: FirstFeature {
            name: key("pad"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy_offset(z),
                sketch,
                height,
                origin: StepOrigin::Authored,
            },
        },
        then: Vec::new(),
    }
}

fn part(body: PlannedBody) -> PlannedPart {
    PlannedPart::from_body(body.name.clone(), body)
}

fn slab(name: &str, x: f64, hole: Option<Formula>, height: Formula, z: Formula) -> PlannedPart {
    part(pad(name, rectangle(x, mm(16.), hole), height, z))
}

pub fn gear(teeth: f64) -> PlannedGear {
    PlannedGear {
        on: PlannedPlane::xy(),
        thickness: mm(6.),
        tooth: PlannedTooth {
            backlash: of("backlash"),
            ..PlannedTooth::new(mm(1.))
        },
        kind: PlannedGearKind::External {
            teeth: Formula::number(teeth),
            shift: Formula::number(0.),
        },
    }
}

fn mesh() -> PlannedMesh {
    PlannedMesh::new([gear(18.), gear(30.)]).unwrap()
}

fn play(way: Travel, limit: PlayLimit) -> AssemblyCheck {
    AssemblyCheck::Play {
        moving: vec![key("lid")],
        obstacles: vec![key("base"), key("roof")],
        pressed: Vec::new(),
        way,
        limit,
        deeper_than: None,
    }
}

pub fn sweep() -> MotionCheck {
    let up = Travel::Along(way(CardinalAxis::PosZ));
    let still = |name| (MotionStock::Placed(key(name)), Vec::new());
    let moves = |name| {
        let ratio = Formula::number(1.);
        (MotionStock::Placed(key(name)), vec![(up.clone(), ratio)])
    };
    MotionCheck::Sweep {
        drive: Drive::Slide,
        range: [mm(0.), mm(5.)],
        tracks: vec![still("base"), moves("lid"), moves("plug"), still("roof")],
        touching: vec![([key("base"), key("lid")], mm(0.05))],
        test: MotionTest::KeepsClear(of("room")),
    }
}

pub fn install() -> PlannedInstall {
    PlannedInstall {
        screw: PlannedScrew {
            kind: ScrewKind::SocketHeadCap,
            size: ScrewSize::M3,
            length: mm(12.),
            thread: ScrewThread::Usual,
        },
        at: [mm(40.), mm(0.), mm(24.)],
        into: way(CardinalAxis::PosZ).reversed(),
        stack: vec![key("cover"), key("post")],
        around: vec![key("base"), key("roof")],
        hold: ScrewHold::Plastic,
        rules: ScrewRules {
            wall: Some(of("wall")),
            may_stand_out: true,
            ..ScrewRules::default()
        },
    }
}

pub fn grip() -> PlannedGrip {
    let outline = |center| PlannedLoop::Circle {
        center,
        radius: mm(18.),
    };
    PlannedGrip {
        blank: pad("blank", drawing(0., outline, None), mm(26.), mm(0.)),
        at: [mm(0.), mm(-18.), mm(13.)],
        up: way(CardinalAxis::PosZ),
        pattern: PlannedGripPattern::Diamond(Formula::degrees(30.)),
        pitch: of("pitch"),
        depth: mm(0.6),
        length: mm(13.),
        low: GripRunOut::Over(mm(1.)),
        high: GripRunOut::Over(mm(1.)),
    }
}

/// A rod in the base, which has to hold all of it
fn journal() -> SolidTerm {
    let outline = |center| PlannedLoop::Circle {
        center,
        radius: mm(3.),
    };
    let body = pad("journal", drawing(0., outline, None), mm(9.), mm(0.));
    SolidTerm::Tool(Box::new(body))
}

pub fn journal_is_whole() -> SolidCompare {
    let shift = PlannedTransform::Translate([mm(0.), mm(0.), of("sink")]);
    let sunk = SolidTerm::Moved(Box::new(journal()), shift);
    let volume = Formula::fixed(quantity(0.01, Dimension::VOLUME));
    SolidCompare {
        left: SolidMeasure::Volume(SolidTerm::Common(Box::new([
            SolidTerm::Part(key("base")),
            sunk,
        ]))),
        limit: Limit::GreaterOrEqual,
        right: SolidMeasure::Difference(Box::new([
            SolidMeasure::Volume(journal()),
            SolidMeasure::Size(volume),
        ])),
    }
}

pub fn nozzle(test: NozzleTest) -> AssemblyCheck {
    AssemblyCheck::Nozzle {
        nozzle: PlannedNozzle::standard(),
        test,
    }
}

/// A size with another value
type Edit = (&'static str, f64);

/// Every check by name, with an edit that breaks it and an edit that keeps it
pub fn checks() -> Vec<(&'static str, AssemblyCheck, [Edit; 2])> {
    let pair = |a, b| [key(a), key(b)];
    let along = |axis| Travel::Along(way(axis));
    let high = SolidMeasure::High(SolidTerm::Part(key("lid")), BoxAxis::Z);
    let low = SolidMeasure::Low(SolidTerm::Part(key("base")), BoxAxis::Z);
    let reach = SolidCompare {
        left: SolidMeasure::Difference(Box::new([high, low])),
        limit: Limit::AtLeast,
        right: SolidMeasure::Size(mm(14.)),
    };
    let grams = |value: f64| Formula::fixed(quantity(value * 1e-6, Dimension::MASS));
    vec![
        (
            "seated",
            AssemblyCheck::Held {
                between: pair("lid", "base"),
                fit: HeldFit::Seat,
            },
            [("lift", 10.5), ("tall", 6.)],
        ),
        (
            "met",
            AssemblyCheck::Held {
                between: pair("cover", "post"),
                fit: HeldFit::LineToLine {
                    within: mm(0.02),
                    measure: Default::default(),
                    targets: Default::default(),
                    joint_gaps: Vec::new(),
                    allowance: None,
                },
            },
            [("seam", 0.05), ("seam", 0.01)],
        ),
        (
            "pressed",
            AssemblyCheck::Held {
                between: pair("plug", "lid"),
                fit: HeldFit::Press {
                    overlap: of("overlap"),
                    within: mm(0.02),
                },
            },
            [("tall", 4.), ("plug_height", 4.)],
        ),
        (
            "stopped",
            play(along(CardinalAxis::PosZ), PlayLimit::AtMost(mm(16.))),
            [("tall", 3.), ("tall", 5.5)],
        ),
        (
            "roomy",
            play(along(CardinalAxis::PosZ), PlayLimit::AtLeast(mm(14.))),
            [("tall", 7.), ("tall", 4.5)],
        ),
        (
            "locked",
            play(along(CardinalAxis::PosZ), PlayLimit::Locked(mm(16.))),
            [("tall", 3.), ("tall", 5.5)],
        ),
        (
            "free",
            play(along(CardinalAxis::PosX), PlayLimit::Free),
            [("lift", 9.), ("tall", 5.5)],
        ),
        (
            "glued",
            AssemblyCheck::Play {
                moving: vec![key("lid")],
                obstacles: vec![key("plug")],
                pressed: vec![pair("lid", "plug")],
                way: Travel::Around([0., 0., 0.].map(mm), way(CardinalAxis::PosZ)),
                limit: PlayLimit::AtMost(of("slack")),
                deeper_than: None,
            },
            [("slack", -1.), ("slack", 1.)],
        ),
        (
            "deep",
            AssemblyCheck::Play {
                moving: vec![key("lid")],
                obstacles: vec![key("roof")],
                pressed: Vec::new(),
                way: along(CardinalAxis::PosZ),
                limit: PlayLimit::AtMost(mm(16.)),
                deeper_than: Some(of("give")),
            },
            [("give", 10.), ("give", 9.)],
        ),
        (
            "swept",
            AssemblyCheck::Joined {
                motion: Box::new(sweep()),
                pressed: vec![pair("lid", "plug")],
            },
            [("plug_height", 12.), ("plug_height", 4.)],
        ),
        (
            "screwed",
            AssemblyCheck::Fastener(Box::new(install())),
            [("bore", 1.8), ("bore", 1.3)],
        ),
        (
            "spaced",
            AssemblyCheck::ClearanceAll {
                members: ["base", "lid", "roof"].map(key).to_vec(),
                tools: vec![pad(
                    "key",
                    rectangle(80., of("bore"), None),
                    of("wall"),
                    mm(0.),
                )],
                least: of("apart"),
                touching: vec![pair("lid", "base")],
            },
            [("tall", 7.), ("apart", 15.)],
        ),
        (
            "light",
            AssemblyCheck::MassAtMost {
                part: key("lid"),
                limit: grams(1.7),
                density: Formula::fixed(quantity(1.24e-9, Dimension::DENSITY)),
            },
            [("tall", 6.), ("tall", 5.2)],
        ),
        (
            "whole",
            AssemblyCheck::Solids(vec![journal_is_whole(), reach]),
            [("sink", 2.), ("sink", 1.)],
        ),
        (
            "toothed",
            AssemblyCheck::Mesh {
                mesh: mesh(),
                measure: MeshMeasure::Gap,
                limit: Limit::GreaterOrEqual,
                size: mm(0.1),
            },
            [("backlash", 0.05), ("backlash", 0.25)],
        ),
        (
            "paired",
            AssemblyCheck::Mesh {
                mesh: mesh(),
                measure: MeshMeasure::Contact,
                limit: Limit::AtLeast,
                size: Formula::number(1.2) * of("pairs"),
            },
            [("pairs", 2.), ("pairs", 1.1)],
        ),
        (
            "running",
            AssemblyCheck::MeshClearance {
                between: pair("ledge", "roof"),
                mesh: mesh(),
                within: mm(0.04),
            },
            [("backlash", 0.4), ("backlash", 0.21)],
        ),
        (
            "drawn",
            nozzle(NozzleTest::Drawing(
                rectangle(0., of("stroke"), None).into(),
            )),
            [("stroke", 0.1), ("stroke", 1.)],
        ),
        (
            "raised",
            nozzle(NozzleTest::Relief {
                depth: of("relief"),
                face: PlannedPrintedFace::Upright,
            }),
            [("relief", 0.02), ("relief", 0.8)],
        ),
        (
            "grippy",
            nozzle(NozzleTest::Grip(Box::new(grip()))),
            [("pitch", 0.7), ("pitch", 3.5)],
        ),
    ]
}

pub fn parts() -> ModelParts {
    let sizes = [
        ("lift", 10.),
        ("seam", 0.),
        ("tall", 5.),
        ("overlap", 0.2),
        ("plug_height", 3.),
        ("room", 1.),
        ("apart", 14.),
        ("bore", 1.25),
        ("wall", 1.6),
        ("sink", 0.),
        ("backlash", 0.2),
        ("stroke", 2.),
        ("relief", 0.6),
        ("pitch", 3.),
        ("give", 4.),
    ];
    let numbers = [("pairs", 1.)];
    let slack = (key("slack"), Formula::degrees(0.));
    let mut base = slab("base", 0., None, mm(10.), mm(0.));
    // a seat needs a part that nobody prints
    base.reference = true;
    let all = sizes.map(|(name, value)| (key(name), mm(value)));
    let all = all
        .into_iter()
        .chain(numbers.map(|(name, value)| (key(name), Formula::number(value))));
    ModelParts {
        parameters: Parameters::new(all.chain([slack]).collect()).unwrap(),
        parts: vec![
            base,
            slab("lid", 0., None, of("tall"), of("lift")),
            // the lid is 5 mm high at first, and the plug stays where that puts it
            slab("plug", 0., None, of("plug_height"), mm(15.) - of("overlap")),
            slab("roof", 0., None, mm(2.), mm(30.)),
            slab("ledge", 0., None, mm(2.), mm(32.19)),
            slab("post", 40., Some(of("bore")), mm(20.), mm(0.)),
            slab("cover", 40., Some(mm(1.7)), mm(4.), mm(20.) + of("seam")),
        ],
        occurrences: Vec::new(),
        mates: Vec::new(),
        requirements: checks()
            .into_iter()
            .map(|(name, own, _)| needs(name, own))
            .collect(),
        outputs: Vec::new(),
    }
}

pub fn needs(name: &str, check: AssemblyCheck) -> PlannedRequirement {
    PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: format!("{name} has to hold"),
        check: check.into(),
    }
}

pub fn model() -> ParametricModel {
    ParametricModel::new(key("assembly"), parts()).unwrap()
}

/// The same model with another value, in the kind of the old one
pub fn edited(model: &ParametricModel, name: &str, value: f64) -> ParametricModel {
    let name = key(name);
    let kind = model.parameters().value(&name).unwrap().dimension;
    let value = Formula::fixed(quantity(value, kind));
    model.with_parameter(&name, value).unwrap()
}
