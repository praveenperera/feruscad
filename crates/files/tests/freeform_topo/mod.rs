use feruscad_files::parametric::freeform_topo::{
    Axis3, Base, Cells, Closing, Curve, Damaged, Distance, FeatureChange, FeaturePick,
    FeatureQuery, FeatureRule, FixedTriangles, FoundShape, FrameBar, FreeformBody, FreeformEdit,
    Graded, ImplicitGraph, ImplicitNode, LatticeKind, LoftBorder, Motion, Nested, NodeId, Number,
    On, Outline, OutlineStop, PathFrame, PathSize, PathTwist, Planned, Point, Positive, Ramp,
    ScaleStop, Section, Seed, Surface, SurfacePath, Turn, TurnStop, Way, Wiring,
};
use feruscad_files::parametric::*;
use feruscad_kernel::{
    self as k, Affine, Direction, FaceName, Loop, Plane, PlaneName, Profile, RectanglePosition,
    Sampling, Solid, Tolerance, V3, Wire, v2, v3,
};
use std::sync::Arc;

const T: Tolerance = Tolerance::STANDARD;
type Body = FreeformBody<Planned>;
type Edit = FreeformEdit<Planned>;

pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}
pub fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}
fn long(x: f64) -> Positive<Planned> {
    Positive(mm(x))
}
fn far(x: f64) -> Distance<Planned> {
    Distance(mm(x))
}
fn number(x: f64) -> Number<Planned> {
    Number(Formula::number(x))
}
fn turn(degrees: f64) -> Turn<Planned> {
    Turn(Formula::degrees(degrees))
}
fn point(x: f64, y: f64, z: f64) -> Point<Planned> {
    Point([x, y, z].map(mm))
}
fn at_height(x: f64, y: f64, z: Formula) -> Point<Planned> {
    Point([mm(x), mm(y), z])
}
fn way(axis: CardinalAxis) -> Way<Planned> {
    Way(PlannedDirection::Cardinal(axis))
}
fn cells(size: f64) -> Cells<Planned> {
    Cells(PlannedPart::sampling_cell(mm(size), None))
}
fn sketch(x: f64, outline: impl Fn(Key) -> PlannedLoop) -> PlannedSketch {
    let center = key("center");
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
        vec![],
    )
    .unwrap()
}
fn rectangle(width: Formula, height: f64) -> PlannedSketch {
    sketch(0., |center| PlannedLoop::RoundedRectangle {
        center,
        width: width.clone(),
        height: mm(height),
        radius: mm(0.),
    })
}
pub fn circle(radius: Formula) -> PlannedSketch {
    sketch(0., |center| PlannedLoop::Circle {
        center,
        radius: radius.clone(),
    })
}
fn ring(radius: Formula, z: f64) -> Wiring<Planned> {
    let on = PlannedPlane::xy_offset(mm(z));
    let sketch = circle(radius);
    let section = Section(PlannedSection { on, sketch });
    Wiring {
        pieces: vec![Curve::Loop { section }],
    }
}
fn lines(points: Vec<Point<Planned>>) -> Wiring<Planned> {
    Wiring {
        pieces: vec![Curve::Lines { points }],
    }
}
fn graded(length: Formula) -> Graded<Planned> {
    Graded::Level {
        length: Distance(length),
    }
}
fn ramp(first: Formula, last: f64) -> Ramp<Planned> {
    Ramp {
        from: far(0.),
        to: far(6.),
        first: Distance(first),
        last: far(last),
    }
}

/// A plate of 40 by 30 by 6 mm with holes of 3 mm across at x = -10 and 10
fn plate(thickness: Formula) -> Operand {
    let hole = |x: f64| {
        let tool = Operand::Prism {
            on: PlannedPlane::xy_offset(mm(-1.)),
            sketch: sketch(x, |center| PlannedLoop::Circle {
                center,
                radius: mm(1.5),
            }),
            height: mm(20.),
        };
        Work::Boolean {
            op: Boolean::Cut,
            tool,
        }
    };
    Operand::Construction(Box::new(PlannedBody {
        name: key("plate"),
        first: FirstFeature {
            name: key("slab"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: rectangle(mm(40.), 30.),
                height: thickness,
                origin: StepOrigin::Authored,
            },
        },
        then: [("left", -10.), ("right", 10.)]
            .map(|(name, x)| PlannedFeature {
                name: key(name),
                work: hole(x),
                origin: StepOrigin::Authored,
            })
            .into(),
    }))
}
fn stock(operand: Operand) -> Base<Planned> {
    Base::Solid {
        solid: Nested(operand),
    }
}
fn holes(more: Vec<FeatureRule<Planned>>) -> FeatureQuery<Planned> {
    let mut rules = vec![FeatureRule::Is {
        shape: FoundShape::Hole,
    }];
    rules.extend(more);
    FeatureQuery { rules }
}
fn implicit(nodes: Vec<ImplicitNode<Planned>>, cell: f64) -> Body {
    FreeformBody::Implicit {
        shape: ImplicitGraph::new(nodes).unwrap(),
        sampling: cells(cell),
    }
}
fn along(
    path: Wiring<Planned>,
    twist: PathTwist<Planned>,
    size: PathSize<Planned>,
) -> SurfacePath<Planned> {
    SurfacePath {
        path,
        frame: PathFrame::Steady {},
        up: way(CardinalAxis::PosX),
        twist,
        size,
        bulge: far(0.),
    }
}

/// A recipe with one parameter of its own name
pub struct Case {
    pub name: &'static str,
    pub values: [f64; 2],
    pub driver: fn(f64) -> Formula,
    pub first: Body,
    pub edit: Option<Edit>,
}

pub fn cases() -> Vec<Case> {
    let mut all = vec![];
    let mut add = |name, values, driver: fn(f64) -> Formula, first, edit| {
        all.push(Case {
            name,
            values,
            driver,
            first,
            edit,
        });
    };
    let shaped = |twist: Turn<Planned>,
                  taper: Turn<Planned>,
                  end: Number<Planned>,
                  back: Distance<Planned>| {
        FreeformBody::ShapedExtrude {
            section: Section(PlannedSection {
                on: PlannedPlane::xy(),
                sketch: rectangle(mm(12.), 8.),
            }),
            height: long(20.),
            twist,
            end_scale: end,
            eased: true,
            taper,
            back,
        }
    };
    let degrees = Formula::degrees;
    let ratio = Formula::number;
    add(
        "twist",
        [30., 50.],
        degrees,
        shaped(Turn(of("twist")), turn(0.), number(0.8), far(2.)),
        None,
    );
    add(
        "taper",
        [3., 6.],
        degrees,
        shaped(turn(0.), Turn(of("taper")), number(1.), far(0.)),
        None,
    );
    add(
        "grown",
        [0.7, 1.2],
        ratio,
        shaped(turn(10.), turn(0.), Number(of("grown")), far(0.)),
        None,
    );
    let rows = |top: Formula| {
        let z = |i: usize, j: usize| {
            if (i, j) == (1, 1) {
                top.clone()
            } else {
                mm(5.)
            }
        };
        let place = |i, j| at_height(10. * j as f64, 10. * i as f64, z(i, j));
        let row = |i| (0..3).map(|j| place(i, j)).collect();
        (0..3).map(row).collect::<Vec<Vec<_>>>()
    };
    add(
        "sheet",
        [8., 11.],
        mm,
        FreeformBody::Surface {
            surface: Surface::Through {
                rows: rows(of("sheet")),
                closed_rows: false,
                closed_columns: false,
            },
            closing: Closing::Wall {
                thickness: long(1.5),
                side: SurfaceSide::Front,
            },
        },
        None,
    );
    add(
        "floor",
        [-2., 1.],
        mm,
        FreeformBody::Surface {
            surface: Surface::Near {
                rows: rows(mm(8.)),
                within: long(0.2),
                closed_rows: false,
                closed_columns: false,
            },
            closing: Closing::DownTo {
                floor: On(PlannedPlane::xy_offset(of("floor"))),
            },
        },
        None,
    );
    add(
        "weight",
        [1., 4.],
        ratio,
        FreeformBody::Surface {
            surface: Surface::Controls {
                rows: rows(mm(12.)),
                degree_along: 2,
                degree_up: 2,
                weights: Some(
                    (0..3)
                        .map(|i| {
                            (0..3)
                                .map(|j| {
                                    if (i, j) == (1, 1) {
                                        Number(of("weight"))
                                    } else {
                                        number(1.)
                                    }
                                })
                                .collect()
                        })
                        .collect(),
                ),
                knots_along: None,
                knots_up: None,
                closed_rows: false,
                closed_columns: false,
            },
            closing: Closing::DownTo {
                floor: On(PlannedPlane::xy()),
            },
        },
        None,
    );
    add(
        "waist",
        [8., 7.5],
        mm,
        FreeformBody::Surface {
            surface: Surface::Loft {
                outlines: vec![ring(mm(10.), 0.), ring(of("waist"), 12.), ring(mm(5.), 25.)],
                start: LoftBorder::Leaning { angle: turn(6.) },
                end: LoftBorder::Free {},
                start_pull: number(1.),
                end_pull: number(1.),
                guides: vec![],
                bulge: far(0.),
            },
            closing: Closing::Filled {},
        },
        None,
    );
    let post = || lines(vec![point(0., 0., 0.), point(0., 0., 20.)]);
    add(
        "spin",
        [40., 90.],
        degrees,
        FreeformBody::Surface {
            surface: Surface::Sweep {
                outline: Outline(rectangle(mm(8.), 5.)),
                along: along(
                    post(),
                    PathTwist::Total {
                        angle: Turn(of("spin")),
                    },
                    PathSize::Same {},
                ),
            },
            closing: Closing::Filled {},
        },
        None,
    );
    add(
        "swell",
        [1.2, 1.6],
        ratio,
        FreeformBody::Surface {
            surface: Surface::SweepBetween {
                stops: vec![
                    OutlineStop {
                        share: number(0.),
                        outline: Outline(circle(mm(4.))),
                    },
                    OutlineStop {
                        share: number(1.),
                        outline: Outline(circle(mm(5.))),
                    },
                ],
                along: along(
                    post(),
                    PathTwist::Stops {
                        stops: vec![
                            TurnStop {
                                share: number(0.),
                                angle: turn(0.),
                            },
                            TurnStop {
                                share: number(1.),
                                angle: turn(20.),
                            },
                        ],
                    },
                    PathSize::Stops {
                        stops: [
                            (0., number(1.)),
                            (0.5, Number(of("swell"))),
                            (1., number(1.)),
                        ]
                        .map(|(share, x)| ScaleStop {
                            share: number(share),
                            y: x.clone(),
                            x,
                        })
                        .into(),
                    },
                ),
            },
            closing: Closing::Filled {},
        },
        None,
    );
    add(
        "dome",
        [3., 5.],
        mm,
        FreeformBody::Surface {
            surface: Surface::Patch {
                outline: ring(mm(12.), 4.),
                points: vec![at_height(0., 0., mm(4.) + of("dome"))],
                guides: vec![],
                facing: Some(way(CardinalAxis::PosZ)),
            },
            closing: Closing::DownTo {
                floor: On(PlannedPlane::xy()),
            },
        },
        None,
    );
    let ball = |radius: Formula| ImplicitNode::Sphere {
        radius: Positive(radius),
    };
    let cube = |size: f64| ImplicitNode::Block {
        width: long(size),
        depth: long(size),
        height: long(size),
    };
    add(
        "blend",
        [1.5, 3.],
        mm,
        implicit(
            vec![
                ball(mm(5.)),
                cube(8.),
                ImplicitNode::Moved {
                    shape: NodeId(1),
                    by: Motion(PlannedTransform::Translate([mm(4.), mm(0.), mm(2.)])),
                },
                ImplicitNode::SmoothJoin {
                    a: NodeId(0),
                    b: NodeId(2),
                    width: graded(of("blend")),
                },
            ],
            0.6,
        ),
        None,
    );
    add(
        "skin",
        [1., 1.4],
        mm,
        implicit(
            vec![
                cube(14.),
                ball(mm(2.)),
                ImplicitNode::Lattice {
                    kind: LatticeKind::Gyroid,
                    period: graded(mm(7.)),
                    wall: Graded::AwayFrom {
                        shape: NodeId(1),
                        ramp: ramp(of("skin"), 2.),
                    },
                },
                ImplicitNode::Common {
                    a: NodeId(0),
                    b: NodeId(2),
                },
            ],
            0.4,
        ),
        None,
    );
    add(
        "grade",
        [0.5, 1.5],
        mm,
        implicit(
            vec![
                cube(10.),
                ImplicitNode::Offset {
                    shape: NodeId(0),
                    distance: Graded::Along {
                        through: point(0., 0., 0.),
                        axis: way(CardinalAxis::PosZ),
                        ramp: ramp(of("grade"), 0.),
                    },
                },
                ImplicitNode::Cylinder {
                    radius: long(2.),
                    height: long(30.),
                },
                ImplicitNode::SmoothCut {
                    base: NodeId(1),
                    tool: NodeId(2),
                    width: far(0.5),
                },
            ],
            0.6,
        ),
        None,
    );
    add(
        "stretch",
        [1., 1.4],
        ratio,
        implicit(
            vec![
                ball(mm(5.)),
                ImplicitNode::Mapped {
                    shape: NodeId(0),
                    x: Axis3 {
                        x: Number(of("stretch")),
                        y: number(0.),
                        z: number(0.),
                    },
                    y: Axis3 {
                        x: number(0.),
                        y: Number(of("stretch")),
                        z: number(0.),
                    },
                    z: Axis3 {
                        x: number(0.),
                        y: number(0.),
                        z: Number(of("stretch")),
                    },
                    to: point(1., 2., 3.),
                },
            ],
            0.6,
        ),
        None,
    );
    let ball_stock = || {
        stock(Operand::Shape(PlannedShape::Sphere {
            center: [0.; 3].map(mm),
            radius: mm(12.),
        }))
    };
    let bar = |from, to, radius: Formula| FrameBar {
        from,
        to,
        radius: Positive(radius),
    };
    add(
        "bar",
        [1.5, 2.],
        mm,
        FreeformBody::TrimFrame {
            bars: vec![
                bar(point(-20., 0., 0.), point(0., 0., 0.), of("bar")),
                bar(point(0., 0., 0.), point(20., 5., 0.), mm(1.5)),
                bar(point(0., 0., 0.), point(0., 0., 20.), of("bar")),
            ],
            ball: Some(long(3.)),
            several: false,
            trim: ball_stock(),
        },
        None,
    );
    add(
        "grain",
        [0.8, 1.1],
        mm,
        FreeformBody::VoxelRepair {
            input: Damaged::Solid {
                base: stock(plate(mm(6.))),
            },
            sampling: Cells(PlannedPart::sampling_cell(
                of("grain"),
                Some(Formula::number(2.)),
            )),
            leave_out_thin: false,
        },
        None,
    );
    add(
        "scan",
        [0.8, 1.1],
        mm,
        FreeformBody::VoxelRepair {
            input: Damaged::Triangles {
                triangles: FixedTriangles::new(damaged()),
            },
            sampling: Cells(PlannedPart::sampling_cell(of("scan"), None)),
            leave_out_thin: true,
        },
        None,
    );
    let plated = |thickness| FreeformBody::Stock {
        base: stock(plate(thickness)),
    };
    let feature = |query, pick, change| {
        Some(FreeformEdit::Feature {
            query,
            pick,
            change,
        })
    };
    let near = |x: f64| FeaturePick::Nearest {
        place: point(x, 0., 3.),
    };
    add(
        "shift",
        [2., 5.],
        mm,
        plated(mm(6.)),
        feature(
            holes(vec![]),
            near(10.),
            FeatureChange::Move {
                by: Point([mm(0.), of("shift"), mm(0.)]),
            },
        ),
    );
    add(
        "bore",
        [2., 3.],
        mm,
        plated(mm(6.)),
        feature(
            holes(vec![
                FeatureRule::Radius { radius: long(1.5) },
                FeatureRule::Along {
                    way: way(CardinalAxis::PosZ),
                    off: turn(1.),
                },
                FeatureRule::Through { through: true },
                FeatureRule::Not {
                    query: holes(vec![FeatureRule::Within {
                        a: point(-20., -20., -1.),
                        b: point(0., 20., 9.),
                    }]),
                },
            ]),
            FeaturePick::Only {},
            FeatureChange::Resize {
                radius: Positive(of("bore")),
            },
        ),
    );
    add(
        "thick",
        [6., 9.],
        mm,
        plated(of("thick")),
        feature(
            FeatureQuery {
                rules: vec![FeatureRule::Any {
                    of: vec![holes(vec![])],
                }],
            },
            FeaturePick::Listed { index: 1, count: 2 },
            FeatureChange::Resize { radius: long(2.5) },
        ),
    );
    let finished = |name: &str, change| {
        (
            rounded(name),
            feature(
                FeatureQuery {
                    rules: vec![FeatureRule::Is {
                        shape: FoundShape::Round,
                    }],
                },
                FeaturePick::Only {},
                change,
            ),
        )
    };
    let (first, edit) = finished("sharp", FeatureChange::Sharp {});
    add("sharp", [20., 25.], mm, first, edit);
    let (first, edit) = finished(
        "",
        FeatureChange::Round {
            radius: Positive(of("round")),
        },
    );
    add("round", [1.5, 3.], mm, first, edit);
    let (first, edit) = finished(
        "",
        FeatureChange::Chamfer {
            size: Positive(of("bevel")),
        },
    );
    add("bevel", [1.5, 3.], mm, first, edit);
    add(
        "remake",
        [0.8, 1.1],
        mm,
        plated(mm(6.)),
        Some(FreeformEdit::VoxelRepair {
            sampling: Cells(PlannedPart::sampling_cell(of("remake"), None)),
            leave_out_thin: false,
        }),
    );
    add(
        "import",
        [2., 3.],
        mm,
        FreeformBody::Stock {
            base: Base::Imported {
                solid: Seed(Arc::new(kernel_plate(6.))),
            },
        },
        feature(
            holes(vec![]),
            near(-10.),
            FeatureChange::Resize {
                radius: Positive(of("import")),
            },
        ),
    );
    all
}

/// A block whose one upright edge is round. A name makes its width a parameter
fn rounded(width: &str) -> Body {
    let width = if width.is_empty() { mm(20.) } else { of(width) };
    let side = |n| FaceName::feature("slab").side(n, 4);
    let edge = Work::Round {
        edges: vec![EdgeName([side(1), side(2)])],
        radius: mm(2.),
    };
    let body = PlannedBody {
        name: key("block"),
        first: FirstFeature {
            name: key("slab"),
            work: FirstWork::Pad {
                on: PlannedPlane::xy(),
                sketch: rectangle(width, 15.),
                height: mm(10.),
                origin: StepOrigin::Authored,
            },
        },
        then: vec![PlannedFeature {
            name: key("edge"),
            work: edge,
            origin: StepOrigin::Authored,
        }],
    };
    FreeformBody::Stock {
        base: stock(Operand::Construction(Box::new(body))),
    }
}

pub fn model() -> ParametricModel {
    let cases = cases();
    let drivers = cases.iter().map(|c| (key(c.name), (c.driver)(c.values[0])));
    let parameters = Parameters::new(drivers.collect()).unwrap();
    let part = |case: Case| {
        let edits = case
            .edit
            .into_iter()
            .map(|edit| (key("edit"), PlannedPart::freeform_step(Box::new(edit))));
        PlannedPart::wave2e(
            key(case.name),
            key("stock"),
            PlannedPart::freeform(Box::new(case.first)),
            edits.collect(),
        )
    };
    let parts = cases.into_iter().map(part).collect();
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters,
            parts,
            ..Default::default()
        },
    )
    .unwrap()
}

fn level(z: f64) -> Plane {
    Plane::named(PlaneName::Xy, z).unwrap()
}
fn outline(width: f64, height: f64) -> Loop {
    Loop::rectangle(width, height, RectanglePosition::default()).unwrap()
}
fn prism(width: f64, depth: f64, height: f64) -> Solid {
    k::extrude(&Profile::new(outline(width, depth)).unwrap(), height, T).unwrap()
}
fn kernel_plate(thickness: f64) -> Solid {
    let hole = |x: f64| {
        let round = k::RoundOptions {
            at: v3(x, 0., -1.),
            ..Default::default()
        };
        k::cylinder(1.5, 20., round).unwrap()
    };
    prism(40., 30., thickness)
        .cut(&hole(-10.))
        .unwrap()
        .cut(&hole(10.))
        .unwrap()
}
/// The triangles of a block, without one of them
fn damaged() -> Vec<[V3; 3]> {
    prism(20., 12., 9.).places().skip(1).collect()
}
fn kernel_rounded(width: f64) -> Solid {
    let block = prism(width, 15., 10.).named("slab").unwrap();
    let side = |n| FaceName::feature("slab").side(n, 4);
    let edges = block.named_edges(&side(1), &side(2)).unwrap();
    block.fillet(&edges, 2., T).unwrap()
}

/// The same solid straight from the kernel
pub fn direct(name: &str, x: f64) -> Solid {
    use k::Implicit as I;
    let shaped = |options: k::ExtrudeOptions| {
        let drawing = Profile::new(outline(12., 8.)).unwrap();
        let sheet = k::Drawing::from(drawing).on(level(0.));
        let law = k::ScaleLaw::SCurve;
        sheet
            .extrude_shaped(20., &k::ExtrudeOptions { law, ..options })
            .unwrap()
    };
    let rows = |top: f64| -> Vec<Vec<V3>> {
        let z = |i, j| if (i, j) == (1, 1) { top } else { 5. };
        let row = |i: usize| {
            (0..3)
                .map(|j| v3(10. * j as f64, 10. * i as f64, z(i, j)))
                .collect()
        };
        (0..3).map(row).collect()
    };
    let ring = |r: f64, z: f64| Loop::circle(r).unwrap().on(level(z));
    let post = Wire::lines(&[k::ORIGIN, v3(0., 0., 20.)]).unwrap();
    let sweep = |twist, size| k::SurfaceSweepOptions {
        frame: k::SweepFrame::Steady,
        up: Direction::X,
        twist,
        size,
        bulge: 0.,
        tolerance: T,
    };
    let cell = |mm: f64| Sampling::cell(mm).unwrap();
    let ball = |r: f64| I::sphere(r).unwrap();
    let cube = |s: f64| I::block(v3(s, s, s)).unwrap();
    let flat = |mm: f64| k::Graded::constant(mm).unwrap();
    let plate = kernel_plate(6.);
    let holes = k::FeatureFinder::new().holes();
    let hole = |of: &Solid, x: f64| {
        let topology = of.topology().unwrap();
        topology
            .features()
            .nearest(&holes, v3(x, 0., 3.))
            .unwrap()
            .clone()
    };
    let finished = |of: Solid, finish| {
        let topology = of.topology().unwrap();
        let features = topology.features();
        let round = features.one(&k::FeatureFinder::new().rounds()).unwrap();
        of.change_edge(round, finish).unwrap()
    };
    match name {
        "twist" => shaped(k::ExtrudeOptions {
            twist: x,
            end_scale: 0.8,
            back: 2.,
            ..Default::default()
        }),
        "taper" => shaped(k::ExtrudeOptions {
            taper: x,
            ..Default::default()
        }),
        "grown" => shaped(k::ExtrudeOptions {
            twist: 10.,
            end_scale: x,
            ..Default::default()
        }),
        "sheet" => k::FreeSurface::through(&rows(x), Default::default())
            .unwrap()
            .with_thickness(1.5, k::WallSide::Front, T)
            .unwrap(),
        "floor" => k::FreeSurface::near_points(&rows(8.), 0.2, Default::default())
            .unwrap()
            .down_to(level(x), T)
            .unwrap(),
        "weight" => {
            let mut weights = vec![vec![1.; 3]; 3];
            weights[1][1] = x;
            let options = k::ControlOptions {
                degree_along: 2,
                degree_up: 2,
                weights: Some(weights),
                ..Default::default()
            };
            k::FreeSurface::from_controls(&rows(12.), &options)
                .unwrap()
                .down_to(level(0.), T)
                .unwrap()
        }
        "waist" => {
            let options = k::GuidedLoftOptions {
                start: k::LoftEnd::Leaning(6.),
                ..Default::default()
            };
            k::FreeSurface::loft(&[ring(10., 0.), ring(x, 12.), ring(5., 25.)], &options)
                .unwrap()
                .filled(T)
                .unwrap()
        }
        "spin" => k::FreeSurface::sweep(
            &outline(8., 5.),
            &post,
            &sweep(k::SweepTwist::Total(x), k::SweepSize::Same),
        )
        .unwrap()
        .filled(T)
        .unwrap(),
        "swell" => {
            let stop = |at, r| k::SweepStop {
                at,
                profile: Profile::new(Loop::circle(r).unwrap()).unwrap(),
            };
            let turns = [(0., 0.), (1., 20.)].map(|(at, degrees)| k::TwistStop { at, degrees });
            let sizes =
                [(0., 1.), (0.5, x), (1., 1.)].map(|(at, s)| k::SizeStop { at, x: s, y: s });
            let options = sweep(
                k::SweepTwist::Stops(turns.into()),
                k::SweepSize::Stops(sizes.into()),
            );
            k::FreeSurface::sweep_between(&[stop(0., 4.), stop(1., 5.)], &post, &options)
                .unwrap()
                .filled(T)
                .unwrap()
        }
        "dome" => {
            let options = k::PatchOptions {
                points: vec![v3(0., 0., 4. + x)],
                guides: vec![],
                facing: Some(Direction::Z),
            };
            k::FreePatch::across(&ring(12., 4.), &options)
                .unwrap()
                .down_to(level(0.), T)
                .unwrap()
        }
        "blend" => ball(5.)
            .smooth_union(&cube(8.).moved(Affine::shift(v3(4., 0., 2.))).unwrap(), x)
            .unwrap()
            .to_solid(cell(0.6))
            .unwrap(),
        "skin" => {
            let wall = k::Graded::distance(&ball(2.), (2. - x) / 6., x)
                .unwrap()
                .clamped(x, 2.)
                .unwrap();
            let lattice = I::lattice(
                k::LatticeSurface::Gyroid,
                &flat(7.),
                &k::LatticeWall::Thick(wall),
            )
            .unwrap();
            cube(14.).intersect(&lattice).to_solid(cell(0.4)).unwrap()
        }
        "grade" => {
            let ramp = k::Ramp {
                from: 0.,
                to: 6.,
                first: x,
                last: 0.,
            };
            let grown = cube(10.).offset_by(&k::Graded::along(k::Axis::default(), ramp).unwrap());
            grown
                .smooth_cut(&I::cylinder(2., 30.).unwrap(), 0.5)
                .unwrap()
                .to_solid(cell(0.6))
                .unwrap()
        }
        "stretch" => {
            let map = Affine {
                x: v3(x, 0., 0.),
                y: v3(0., x, 0.),
                z: v3(0., 0., x),
                origin: v3(1., 2., 3.),
            };
            ball(5.).moved(map).unwrap().to_solid(cell(0.6)).unwrap()
        }
        "bar" => {
            let trim = k::sphere(12., Default::default()).unwrap();
            let points = [
                v3(-20., 0., 0.),
                k::ORIGIN,
                v3(20., 5., 0.),
                v3(0., 0., 20.),
            ];
            let options = k::FrameOptions {
                ball: Some(3.),
                trim: Some(&trim),
                bodies: k::FrameBodies::One,
                tolerance: T,
            };
            k::frame(
                &points,
                &[(0, 1), (1, 2), (1, 3)],
                k::BarRadius::Each(&[x, 1.5, x]),
                &options,
            )
            .unwrap()
        }
        "grain" => plate
            .to_mesh()
            .voxel_repair(cell(x).padded(2).unwrap(), k::ThinParts::Refuse)
            .unwrap(),
        "scan" => k::Mesh::from_places(&damaged())
            .unwrap()
            .voxel_repair(cell(x), k::ThinParts::LeaveOut)
            .unwrap(),
        "shift" => plate
            .move_feature(&hole(&plate, 10.), v3(0., x, 0.))
            .unwrap(),
        "bore" => plate.resize_feature(&hole(&plate, 10.), 2. * x).unwrap(),
        "thick" => {
            let plate = kernel_plate(x);
            let topology = plate.topology().unwrap();
            let features = topology.features();
            let second = features.find(&holes).unwrap().as_slice()[1];
            plate.resize_feature(second, 5.).unwrap()
        }
        "sharp" => finished(kernel_rounded(x), k::EdgeFinish::Sharp),
        "round" => finished(kernel_rounded(20.), k::EdgeFinish::Round(x)),
        "bevel" => finished(kernel_rounded(20.), k::EdgeFinish::Bevel(x)),
        "remake" => plate
            .to_mesh()
            .voxel_repair(cell(x), k::ThinParts::Refuse)
            .unwrap(),
        "import" => plate.resize_feature(&hole(&plate, -10.), 2. * x).unwrap(),
        _ => panic!("{name}"),
    }
}

/// Compares volume and bounds with the kernel, and gives the volume
pub fn verify(part: &RebuiltPart, x: f64) -> f64 {
    let actual = &part.single_body().unwrap().solid;
    let expected = direct(part.name.as_str(), x);
    let (a, b) = (actual.bounds(), expected.bounds());
    let off = (actual.volume() - expected.volume()).abs();
    assert!(
        off < 1e-7 * expected.volume(),
        "{}: {off} mm³ off",
        part.name
    );
    let is_there = a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8;
    assert!(is_there, "{}: {a:?} is not {b:?}", part.name);
    actual.volume()
}
