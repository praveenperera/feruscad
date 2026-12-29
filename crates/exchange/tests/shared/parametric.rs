use feruscad_exchange::{
    Exchange, Format, Inputs, Limits, Outcome, ParametricEditability as Editability,
    ParametricExport, ParametricTarget as Writer, Policy, Selection, Target, Transfer,
};
use feruscad_files::{parametric::*, read_step};
use feruscad_kernel::{FaceName, Solid, Tolerance, v2};

pub const WRITERS: &[(Writer, Format)] = &[
    #[cfg(feature = "fusion")]
    (Writer::Fusion, Format::F3d),
    (Writer::Step, Format::Step),
    #[cfg(feature = "solidworks")]
    (Writer::Solidworks, Format::Sldprt),
    #[cfg(feature = "inventor")]
    (Writer::Inventor, Format::Ipt),
];

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}

pub fn mm(value: f64) -> Formula {
    Formula::mm(value)
}

pub fn xy(x: f64, y: f64) -> [Formula; 2] {
    [mm(x), mm(y)]
}

pub fn circle(x: f64, y: f64, radius: f64) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("m"),
            near: v2(x, y),
        }],
        vec![PlannedRule::At {
            point: key("m"),
            x: mm(x),
            y: mm(y),
        }],
        PlannedLoop::Circle {
            center: key("m"),
            radius: mm(radius),
        },
        vec![],
    )
    .unwrap()
}

pub fn pad(sketch: PlannedSketch) -> FirstWork {
    FirstWork::Pad {
        on: PlannedPlane::xy(),
        sketch,
        height: Formula::of(&key("thickness")),
        origin: StepOrigin::Authored,
    }
}

pub fn plate() -> FirstWork {
    use PlannedRule::*;
    let points = [
        ("a", 0., 0.),
        ("b", 40., 0.),
        ("c", 40., 24.),
        ("d", 0., 24.),
    ];
    pad(PlannedSketch::new(
        points
            .map(|(n, x, y)| PlannedPoint {
                name: key(n),
                near: v2(x, y),
            })
            .to_vec(),
        vec![
            At {
                point: key("a"),
                x: mm(0.),
                y: mm(0.),
            },
            Horizontal {
                a: key("a"),
                b: key("b"),
            },
            Vertical {
                a: key("b"),
                b: key("c"),
            },
            Horizontal {
                a: key("d"),
                b: key("c"),
            },
            Vertical {
                a: key("a"),
                b: key("d"),
            },
            Distance {
                a: key("a"),
                b: key("b"),
                length: mm(40.),
            },
            Distance {
                a: key("a"),
                b: key("d"),
                length: mm(24.),
            },
        ],
        PlannedLoop::Polygon(["a", "b", "c", "d"].map(key).to_vec()),
        vec![],
    )
    .unwrap())
}

pub fn drill(head: PlannedDrillHead) -> Work {
    Work::Pocket {
        on: Support::Face(FaceName::feature("stock").end()),
        sketch: circle(8., 12., 2.),
        depth: Depth::Drill { depth: None, head },
    }
}

pub fn parts(first: FirstWork, later: Option<Work>) -> ModelParts {
    ModelParts {
        parameters: Parameters::new(vec![(key("thickness"), mm(6.))]).unwrap(),
        parts: vec![PlannedPart::single(
            key("part"),
            FirstFeature {
                name: key("stock"),
                work: first,
            },
            later
                .into_iter()
                .map(|work| PlannedFeature {
                    name: key("tool"),
                    work,
                    origin: StepOrigin::Authored,
                })
                .collect(),
        )],
        ..Default::default()
    }
}

pub fn model(parts: ModelParts) -> ParametricModel {
    ParametricModel::new(key("design"), parts).unwrap()
}

// Reopen the complete bytes using format detection. Use the normal STEP conversion
// for native documents to inspect their decoded bodies in millimetres.
pub fn readback(file: &ParametricExport, format: Format, expected: &Solid) -> Solid {
    let name = format!("part.{}", format.extension());
    let session = Exchange::open(Inputs::new(&name, &file.bytes), Limits::default())
        .unwrap_or_else(|e| panic!("{format:?}: {e}"));
    let inventory = session.inspect();
    assert_eq!(inventory.format, format);
    if file.editability == Editability::EditableHistory {
        match format {
            #[cfg(feature = "fusion")]
            Format::F3d => {
                let history = inventory.fusion_history.as_ref().unwrap();
                assert!(history.features.len() >= 2);
                assert!(
                    history
                        .parameters
                        .iter()
                        .any(|p| p.name.as_deref() == Some("thickness"))
                );
            }
            #[cfg(feature = "inventor")]
            Format::Ipt => {
                let history = &inventory.inventor_history[0];
                assert!(history.features.len() >= 2);
                assert!(history.parameters.iter().any(|p| p.name == "thickness"));
            }
            #[cfg(feature = "solidworks")]
            Format::Sldprt => {
                let history = &inventory.solidworks_history[0];
                assert!(history.features.len() >= 2);
                assert!(history.equations.iter().any(|eq| eq.contains("thickness")));
            }
            _ => panic!("unexpected editable format {format:?}"),
        }
    }
    let mut step = Vec::new();
    let bytes = if format == Format::Step {
        &file.bytes
    } else {
        let selected = session.select(Selection::Whole).unwrap();
        session
            .plan(selected, Target::Step, Policy::Standard)
            .unwrap()
            .execute(&mut step, |_| {})
            .unwrap();
        &step
    };
    let solids = read_step(bytes, Tolerance::STANDARD)
        .unwrap()
        .solids()
        .unwrap();
    assert_eq!(solids.len(), 1);
    let actual = solids.into_iter().next().unwrap();
    let (a, b) = (actual.bounds(), expected.bounds());
    // Two independent chord subdivisions of the same analytic boundary.
    assert!(
        a.low.distance_to(b.low) < 0.04 && a.high.distance_to(b.high) < 0.04,
        "{format:?}: {a:?} vs {b:?}"
    );
    assert!(
        (actual.volume() - expected.volume()).abs() < expected.volume() * 0.005,
        "{format:?}: {} vs {}",
        actual.volume(),
        expected.volume()
    );
    actual
}

pub fn loss(transfers: &[Transfer], reason: &str) {
    assert!(
        transfers.iter().any(|t| t.reason == reason
            && t.outcome == Outcome::Unsupported
            && t.consequence.is_some()),
        "missing {reason}: {transfers:?}"
    );
}
