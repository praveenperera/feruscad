//! Direct kernel comparisons shared with the archive tests.
use PlannedAdvancedOp::*;
use PlannedAdvancedShape::*;
use PlannedEdgeFilter::*;
use feruscad_files::{
    graph::{FeatureGraph, FeatureKind},
    parametric::*,
};
use feruscad_kernel::{
    self as k, Direction, EdgeFinder, FaceName, Loop, Plane, PlaneName, Profile, Solid, Tolerance,
    Wire, v2, v3,
};

const T: Tolerance = Tolerance::STANDARD;
fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(v: f64) -> Formula {
    Formula::mm(v)
}
fn size() -> Formula {
    Formula::of(&key("size"))
}
fn sketch(profile: PlannedProfile2d) -> PlannedSketch {
    PlannedSketch::new(
        vec![],
        vec![],
        PlannedLoop::Profile2d(Box::new(profile)),
        vec![],
    )
    .unwrap()
}
fn ellipse(rx: Formula, ry: Formula) -> PlannedSketch {
    sketch(PlannedProfile2d::Ellipse {
        center: [mm(1.), mm(-1.)],
        radius_x: rx,
        radius_y: ry,
    })
}
fn oval(rx: f64, ry: f64) -> Profile {
    Profile::new(
        Loop::ellipse(rx, ry)
            .unwrap()
            .moved(k::Affine2::shift(1., -1.))
            .unwrap(),
    )
    .unwrap()
}
fn rect(x: f64, y: f64) -> PlannedSketch {
    sketch(PlannedProfile2d::Path {
        start: [mm(0.), mm(0.)],
        segments: [[x, 0.], [x, y], [0., y]]
            .map(|[x, y]| PlannedSegment2d::LineTo { x: mm(x), y: mm(y) })
            .into(),
        closed: true,
    })
}
fn rectangle(x: f64, y: f64) -> Profile {
    Profile::new(Loop::rectangle(x, y, k::RectanglePosition::Corner(v2(0., 0.))).unwrap()).unwrap()
}
fn pad(sketch: PlannedSketch, height: f64) -> FirstWork {
    FirstWork::Pad {
        on: PlannedPlane::xy(),
        sketch,
        height: mm(height),
        origin: StepOrigin::Authored,
    }
}
fn stock() -> Solid {
    k::extrude(&rectangle(12., 10.), 8., T)
        .unwrap()
        .named("stock")
        .unwrap()
}
fn top() -> FaceName {
    FaceName::feature("stock").end()
}
fn side() -> FaceName {
    FaceName::feature("stock").side(0, 4)
}
fn xy() -> Plane {
    Plane::named(PlaneName::Xy, 0.).unwrap()
}
fn path() -> PlannedPath3D {
    PlannedPath3D::Polyline(vec![[0., 0., 0.].map(mm), [0., 0., 8.].map(mm)])
}
fn wire() -> Wire {
    Wire::lines(&[k::ORIGIN, v3(0., 0., 8.)]).unwrap()
}
fn edges(s: &Solid, f: EdgeFinder) -> k::ChosenEdges {
    let t = s.topology().unwrap();
    let found = t.find_edges(&f).unwrap();
    assert_ne!(found.count(), 0);
    t.pick_edges(found.as_slice().iter().copied()).unwrap()
}

pub(crate) struct Case {
    name: &'static str,
    first: FirstWork,
    then: Vec<Work>,
    direct: fn(f64) -> Solid,
}
impl Case {
    pub(crate) fn model(&self) -> ParametricModel {
        let part = PlannedPart::single(
            key("part"),
            FirstFeature {
                name: key("stock"),
                work: self.first.clone(),
            },
            self.then
                .iter()
                .enumerate()
                .map(|(i, w)| PlannedFeature {
                    name: key(&format!("edit{i}")),
                    work: w.clone(),
                    origin: StepOrigin::Authored,
                })
                .collect(),
        );
        ParametricModel::new(
            key("design"),
            ModelParts {
                parts: vec![part],
                outputs: vec![PlannedOutput {
                    name: key("native"),
                    format: OutputFormat::FreeCad,
                }],
                parameters: Parameters::new(vec![(key("size"), self.formula(1.))]).unwrap(),
                ..Default::default()
            },
        )
        .unwrap()
    }
    fn formula(&self, v: f64) -> Formula {
        if self.name == "draft" {
            Formula::degrees(v)
        } else {
            mm(v)
        }
    }
    pub(crate) fn verify(&self, m: &ParametricModel) {
        let driver = key("size");
        assert!(m.parts()[0].parameters().contains(&driver), "{}", self.name);
        assert!(!m.affected_by(&driver).unwrap().features.is_empty());
        let renamed = m.with_parameter_renamed(&driver, &key("changed")).unwrap();
        let edited = renamed
            .with_parameter(&key("changed"), self.formula(1.25))
            .unwrap();
        for (model, value) in [(m, 1.), (&edited, 1.25)] {
            let built = model
                .rebuild()
                .unwrap_or_else(|e| panic!("{}: {e}", self.name));
            let graph = FeatureGraph::of_model(&built, &[]).unwrap();
            let stock = graph.feature("part", "stock").unwrap();
            if self.name == "ellipse" {
                let sketch = stock.sketch.as_ref().unwrap();
                assert!(
                    sketch
                        .constraints
                        .iter()
                        .flat_map(|c| &c.sizes)
                        .any(|s| s.name == "radius_x" && s.value == value)
                );
            } else if self.name == "bevel" {
                let written = built
                    .write_with_history(&key("native"), HistoryMode::Strict)
                    .unwrap_or_else(|e| panic!("{}: {e}", self.name));
                assert!(!written.bytes.is_empty());
                assert!(written.transfers.iter().all(|t| !t.outcome.is_loss()));
            } else {
                assert!(
                    matches!(
                        built.write_with_history(&key("native"), HistoryMode::Strict),
                        Err(OutputError::History(_))
                    ),
                    "{}",
                    self.name
                );
            }
            match self.name {
                "round" => assert_eq!(
                    graph.feature("part", "edit0").unwrap().kind,
                    FeatureKind::Fillet
                ),
                "chamfer" => assert_eq!(
                    graph.feature("part", "edit0").unwrap().kind,
                    FeatureKind::Chamfer
                ),
                "between" => assert_eq!(stock.kind, FeatureKind::Loft),
                "sweep" => assert_eq!(stock.kind, FeatureKind::Pipe),
                "ridge" => assert_eq!(stock.kind, FeatureKind::Mechanical),
                "bevel" => assert_eq!(stock.kind, FeatureKind::Prism),
                _ => {}
            }
            let actual = &built.parts()[0].single_body().unwrap().solid;
            let expected = (self.direct)(value);
            assert!(
                (actual.volume() - expected.volume()).abs() < 1e-7,
                "{} volume",
                self.name
            );
            let (a, b) = (actual.bounds(), expected.bounds());
            assert!(
                a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8,
                "{} bounds",
                self.name
            );
        }
    }
}
fn first(name: &'static str, first: FirstWork, direct: fn(f64) -> Solid) -> Case {
    Case {
        name,
        first,
        then: vec![],
        direct,
    }
}
fn op(name: &'static str, operation: PlannedAdvancedOp, direct: fn(f64) -> Solid) -> Case {
    Case {
        name,
        first: pad(rect(12., 10.), 8.),
        then: vec![Work::Advanced(operation)],
        direct,
    }
}
pub(crate) fn cases() -> Vec<Case> {
    vec![
        first("ellipse", pad(ellipse(size(), mm(2.)), 3.), |v| {
            k::extrude(&oval(v, 2.), 3., T).unwrap()
        }),
        first(
            "sweep",
            FirstWork::Advanced(Sweep {
                on: PlannedPlane::xy_offset(mm(2.)),
                sketch: ellipse(mm(2.), size()),
                path: path(),
                up: Some(PlannedDirection::Cardinal(CardinalAxis::PosY)),
            }),
            |v| {
                k::sweep(
                    &oval(2., v),
                    &wire(),
                    &k::SweepOptions {
                        up: Direction::Y,
                        ..Default::default()
                    },
                )
                .unwrap()
                .moved(k::Affine::shift(v3(0., 0., 2.)))
                .unwrap()
            },
        ),
        first(
            "between",
            FirstWork::Advanced(SweepBetween {
                stops: vec![
                    (Formula::number(0.), ellipse(mm(2.), mm(2.))),
                    (Formula::number(1.), ellipse(size(), mm(2.))),
                ],
                path: path(),
                straight: true,
                up: None,
            }),
            |v| {
                k::sweep_between(
                    &[
                        k::SweepStop {
                            at: 0.,
                            profile: oval(2., 2.),
                        },
                        k::SweepStop {
                            at: 1.,
                            profile: oval(v, 2.),
                        },
                    ],
                    &wire(),
                    k::SweepChange::Straight,
                    &Default::default(),
                )
                .unwrap()
            },
        ),
        first(
            "bevel",
            FirstWork::Advanced(BeveledExtrude {
                on: PlannedPlane::xy(),
                sketch: rect(12., 10.),
                height: mm(8.),
                bevel: size(),
            }),
            |v| k::extrude_beveled(&rectangle(12., 10.), 8., v, T).unwrap(),
        ),
        first(
            "ridge",
            FirstWork::Advanced(ThreadRidge {
                radius: mm(5.),
                pitch: mm(3.),
                height: mm(9.),
                depth: size(),
                half_width: mm(0.8),
                crest: mm(0.1),
            }),
            |v| {
                k::thread_ridge(
                    5.,
                    3.,
                    9.,
                    &k::RidgeOptions {
                        depth: Some(v),
                        half_width: Some(0.8),
                        crest: 0.1,
                        ..Default::default()
                    },
                )
                .unwrap()
            },
        ),
        op(
            "shell",
            ShellAround {
                wall: size(),
                open_flat: false,
                open_faces: vec![top()],
            },
            |v| {
                let s = stock();
                s.shell_around(&s.choose_named(&top()).unwrap(), v, T)
                    .unwrap()
            },
        ),
        op(
            "thicken",
            Thicken {
                thickness: size(),
                faces: vec![top()],
            },
            |v| {
                let s = stock();
                s.thicken(&s.choose_named(&top()).unwrap(), v, T).unwrap()
            },
        ),
        op(
            "draft",
            Draft {
                faces: vec![side()],
                neutral: PlannedPlane::xy(),
                angle: size(),
            },
            |v| {
                let s = stock();
                s.draft(&s.choose_named(&side()).unwrap(), xy(), v).unwrap()
            },
        ),
        op(
            "stretch",
            Stretch {
                axis: PlannedDirection::Cardinal(CardinalAxis::PosZ),
                at: mm(4.),
                delta: size(),
            },
            |v| {
                stock()
                    .stretched(Plane::named(PlaneName::Xy, 4.).unwrap(), v)
                    .unwrap()
            },
        ),
        op(
            "move",
            MoveFaces {
                faces: vec![top()],
                distance: size(),
                others: mm(0.),
            },
            |v| {
                let s = stock();
                s.move_faces(&s.choose_named(&top()).unwrap(), v, 0.)
                    .unwrap()
            },
        ),
        op(
            "push",
            PushFaces {
                faces: vec![top()],
                distance: size(),
            },
            |v| {
                let s = stock();
                s.push_faces(&s.choose_named(&top()).unwrap(), v).unwrap()
            },
        ),
        op(
            "round",
            RoundFiltered {
                filter: vec![
                    Straight,
                    Convex,
                    Along(PlannedDirection::Vector([0., 0., 1.].map(mm))),
                    At([mm(0.), mm(0.), size()]),
                ],
                radius: size(),
            },
            |v| {
                let s = stock();
                s.fillet(
                    &edges(
                        &s,
                        EdgeFinder::new()
                            .straight()
                            .convex()
                            .in_direction(Direction::Z, 0.)
                            .at_distance(0., v3(0., 0., v)),
                    ),
                    v,
                    T,
                )
                .unwrap()
            },
        ),
        op(
            "chamfer",
            ChamferFiltered {
                filter: vec![Along(PlannedDirection::Cardinal(CardinalAxis::PosZ))],
                size: size(),
            },
            |v| {
                let s = stock();
                s.chamfer(
                    &edges(&s, EdgeFinder::new().in_direction(Direction::Z, 0.)),
                    k::ChamferSize::Even(v),
                    None,
                )
                .unwrap()
            },
        ),
        op(
            "blend",
            Blend {
                other: Box::new(Operand::Prism {
                    on: PlannedPlane::xy(),
                    sketch: rect(12., 3.),
                    height: mm(14.),
                }),
                radius: size(),
                cell: mm(0.25),
            },
            |v| {
                stock()
                    .blend(
                        &k::extrude(&rectangle(12., 3.), 14., T).unwrap(),
                        k::Blend {
                            radius: v,
                            cell: Some(0.25),
                            flat: None,
                        },
                    )
                    .unwrap()
            },
        ),
        Case {
            name: "concave",
            first: pad(rect(12., 10.), 8.),
            then: vec![
                Work::Boolean {
                    op: Boolean::Join,
                    tool: Operand::Prism {
                        on: PlannedPlane::xy(),
                        sketch: rect(12., 3.),
                        height: mm(14.),
                    },
                },
                Work::Advanced(RoundFiltered {
                    filter: vec![Concave],
                    radius: size(),
                }),
            ],
            direct: |v| {
                let s = stock()
                    .union(&k::extrude(&rectangle(12., 3.), 14., T).unwrap())
                    .unwrap();
                s.fillet(&edges(&s, EdgeFinder::new().concave()), v, T)
                    .unwrap()
            },
        },
        Case {
            name: "curved",
            first: pad(ellipse(mm(8.), mm(6.)), 8.),
            then: vec![Work::Advanced(ChamferFiltered {
                filter: vec![Curved],
                size: size(),
            })],
            direct: |v| {
                let s = k::extrude(&oval(8., 6.), 8., T).unwrap();
                s.chamfer(
                    &edges(&s, EdgeFinder::new().curved()),
                    k::ChamferSize::Even(v),
                    None,
                )
                .unwrap()
            },
        },
        Case {
            name: "tool",
            first: pad(rect(12., 10.), 8.),
            then: vec![Work::Boolean {
                op: Boolean::Cut,
                tool: Operand::Advanced(BeveledExtrude {
                    on: PlannedPlane::xy_offset(mm(4.)),
                    sketch: rect(6., 6.),
                    height: mm(8.),
                    bevel: size(),
                }),
            }],
            direct: |v| {
                stock()
                    .cut(
                        &k::extrude_beveled(&rectangle(6., 6.), 8., v, T)
                            .unwrap()
                            .moved(k::Affine::shift(v3(0., 0., 4.)))
                            .unwrap(),
                    )
                    .unwrap()
            },
        },
    ]
}
pub(crate) fn no_match() -> ParametricModel {
    op(
        "missing",
        RoundFiltered {
            filter: vec![Concave, Curved],
            radius: size(),
        },
        |_| unreachable!(),
    )
    .model()
}
#[test]
fn rebuild_and_edit() {
    for case in cases() {
        case.verify(&case.model());
    }
}
#[test]
fn reject_invalid_radii_and_unmatched_edges() {
    for case in cases().into_iter().take(2) {
        assert!(matches!(
            case.model().with_parameter(&key("size"), mm(0.)),
            Err(ModelError::InvalidSize { .. })
        ));
    }
    assert!(matches!(
        no_match().rebuild(),
        Err(RebuildError::Operation { .. })
    ));
}
