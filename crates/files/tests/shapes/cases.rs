//! Shared direct-kernel oracles for live IR and reopened projects.

use feruscad_files::parametric::*;
use feruscad_kernel::{
    self as k, Affine, Axis, Direction, Drawing, FaceName, Plane, PlaneName, Profile, Solid,
    Tolerance, Wire, v2, v3,
};

pub fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn point(p: [f64; 3]) -> [Formula; 3] {
    p.map(mm)
}
fn driver() -> Formula {
    Formula::parameter(key("size"))
}

fn circle(radius: Formula) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("p"),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: key("p"),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::Circle {
            center: key("p"),
            radius,
        },
        vec![],
    )
    .unwrap()
}
fn disk(r: f64) -> Profile {
    Profile::new(k::Loop::circle(r).unwrap()).unwrap()
}

fn stock() -> FirstWork {
    FirstWork::Pad {
        on: PlannedPlane::xy(),
        sketch: circle(mm(6.)),
        height: mm(12.),
        origin: StepOrigin::Authored,
    }
}

fn cylinder() -> Solid {
    k::cylinder(6., 12., Default::default())
        .unwrap()
        .named("stock")
        .unwrap()
}

fn seed(work: FirstWork) -> FirstFeature {
    FirstFeature {
        name: key("stock"),
        work,
    }
}

pub fn part(shape: PlannedShape) -> PlannedPart {
    PlannedPart::single(key("part"), seed(FirstWork::Shape(shape)), vec![])
}

fn changed(work: Work) -> PlannedPart {
    PlannedPart::single(
        key("part"),
        seed(stock()),
        vec![PlannedFeature {
            name: key("change"),
            work,
            origin: StepOrigin::Authored,
        }],
    )
}

fn op(operation: PlannedShapeOp) -> PlannedPart {
    changed(Work::ShapeOp(operation))
}

pub fn model(part: PlannedPart, size: Formula) -> Result<ParametricModel, ModelError> {
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![(key("size"), size)]).unwrap(),
            parts: vec![part],
            outputs: vec![
                PlannedOutput {
                    name: key("native"),
                    format: OutputFormat::FreeCad,
                },
                PlannedOutput {
                    name: key("step"),
                    format: OutputFormat::Step(feruscad_files::StepSchema::Ap242),
                },
            ],
            ..Default::default()
        },
    )
}

pub struct Case {
    pub name: &'static str,
    pub part: PlannedPart,
    pub unit: fn(f64) -> Formula,
    pub values: [f64; 3],
    pub direct: fn(f64) -> Solid,
    pub invalid: f64,
}

impl Case {
    pub fn initial(&self) -> ParametricModel {
        model(self.part.clone(), (self.unit)(self.values[0])).unwrap()
    }
    pub fn compare(&self, model: &ParametricModel, value: f64) {
        let built = model
            .rebuild()
            .unwrap_or_else(|e| panic!("{}({value}): {e}", self.name));
        let actual = &built.parts()[0].single_body().unwrap().solid;
        let expected = (self.direct)(value);
        let a = actual.bounds();
        let b = expected.bounds();
        assert!(
            (actual.volume() - expected.volume()).abs() < 1e-7,
            "{}({value}) volume",
            self.name
        );
        assert!(
            a.low.distance_to(b.low) < 1e-8 && a.high.distance_to(b.high) < 1e-8,
            "{}({value}) bounds",
            self.name
        );
        assert!(
            actual.centroid().distance_to(expected.centroid()) < 1e-8,
            "{}({value}) centroid",
            self.name
        );
    }
}

pub fn cases() -> Vec<Case> {
    use PlannedShape::*;
    use PlannedShapeOp::*;
    let xy = PlannedPlane::xy;
    let yz = PlaneName::Yz;
    let numbers = Formula::number;
    let section = |z, r| PlannedSection {
        on: PlannedPlane::xy_offset(mm(z)),
        sketch: circle(r),
    };
    vec![
        Case {
            name: "cone",
            part: part(Cone {
                on: PlannedPlane::canonical_offset(yz, mm(3.)),
                bottom_radius: mm(4.),
                top_radius: driver(),
                height: mm(8.),
            }),
            unit: mm,
            values: [0., 2., 5.],
            invalid: -1.,
            direct: |r| {
                k::cone(
                    4.,
                    r,
                    8.,
                    k::RoundOptions {
                        at: v3(3., 0., 0.),
                        axis: Direction::X,
                        ..Default::default()
                    },
                )
                .unwrap()
            },
        },
        Case {
            name: "sphere",
            part: part(Sphere {
                center: [driver(), mm(4.), mm(-2.)],
                radius: driver(),
            }),
            unit: mm,
            values: [2., 1., 3.],
            invalid: 0.,
            direct: |r| {
                k::sphere(
                    r,
                    k::RingOptions {
                        at: v3(r, 4., -2.),
                        ..Default::default()
                    },
                )
                .unwrap()
            },
        },
        Case {
            name: "torus",
            part: part(Torus {
                on: PlannedPlane::xy_offset(mm(-2.)),
                major_radius: mm(5.),
                minor_radius: driver(),
            }),
            unit: mm,
            values: [1., 0.5, 2.],
            invalid: 5.,
            direct: |r| {
                k::torus(
                    5.,
                    r,
                    k::RingOptions {
                        at: v3(0., 0., -2.),
                        ..Default::default()
                    },
                )
                .unwrap()
            },
        },
        Case {
            name: "revolve",
            part: part(Revolve {
                on: PlaneName::Xz.into(),
                sketch: circle(mm(1.)),
                axis_origin: [mm(-4.), mm(0.)],
                axis_dir: [numbers(0.), numbers(2.)],
                angle: driver(),
            }),
            unit: Formula::degrees,
            values: [90., 220., 360.],
            invalid: 361.,
            direct: |angle| {
                Drawing::from(disk(1.))
                    .on(Plane::named(PlaneName::Xz, 0.).unwrap())
                    .revolve(
                        Axis {
                            through: v3(-4., 0., 0.),
                            direction: Direction::Z,
                        },
                        angle,
                        Tolerance::STANDARD,
                    )
                    .unwrap()
            },
        },
        Case {
            name: "loft",
            part: part(Loft {
                sections: vec![section(0., mm(3.)), section(7., driver())],
            }),
            unit: mm,
            values: [2., 1., 4.],
            invalid: 0.,
            direct: |r| {
                let sheet =
                    |z, r| Drawing::from(disk(r)).on(Plane::named(PlaneName::Xy, z).unwrap());
                sheet(0., 3.)
                    .loft(&[sheet(7., r)], &Default::default())
                    .unwrap()
            },
        },
        Case {
            name: "polyline",
            part: part(Pipe {
                path: PlannedPath3D::Polyline(vec![
                    point([0.; 3]),
                    point([8., 0., 0.]),
                    [mm(8.), mm(8.), driver()],
                ]),
                radius: driver(),
            }),
            unit: mm,
            values: [1., 0.5, 1.5],
            invalid: -1.,
            direct: |r| {
                k::sweep(
                    &disk(r),
                    &Wire::lines(&[k::ORIGIN, v3(8., 0., 0.), v3(8., 8., r)]).unwrap(),
                    &Default::default(),
                )
                .unwrap()
            },
        },
        Case {
            name: "arc",
            part: part(Pipe {
                path: PlannedPath3D::Arc(Box::new(
                    [[0., 0., 0.], [5., 5., 0.], [10., 0., 0.]].map(point),
                )),
                radius: driver(),
            }),
            unit: mm,
            values: [1., 0.5, 1.5],
            invalid: 0.,
            direct: |r| {
                k::sweep(
                    &disk(r),
                    &Wire::arc_through(k::ORIGIN, v3(5., 5., 0.), v3(10., 0., 0.)).unwrap(),
                    &Default::default(),
                )
                .unwrap()
            },
        },
        Case {
            name: "hull",
            part: part(Hull(vec![
                Operand::Prism {
                    on: xy(),
                    sketch: circle(mm(2.)),
                    height: mm(1.),
                },
                Operand::Construction(Box::new(PlannedBody {
                    name: key("inner"),
                    first: seed(FirstWork::Shape(Cone {
                        on: PlannedPlane::xy_offset(mm(6.)),
                        bottom_radius: driver(),
                        top_radius: mm(0.),
                        height: mm(3.),
                    })),
                    then: vec![],
                })),
                Operand::Shape(Cone {
                    on: PlannedPlane::xy_offset(mm(-2.)),
                    bottom_radius: mm(1.),
                    top_radius: mm(0.),
                    height: mm(1.),
                }),
            ])),
            unit: mm,
            values: [2., 1., 3.],
            invalid: -1.,
            direct: |r| {
                let at = |z| k::RoundOptions {
                    at: v3(0., 0., z),
                    ..Default::default()
                };
                Solid::hull_of([
                    &k::cylinder(2., 1., at(0.)).unwrap(),
                    &k::cone(r, 0., 3., at(6.)).unwrap(),
                    &k::cone(1., 0., 1., at(-2.)).unwrap(),
                ])
                .unwrap()
            },
        },
        Case {
            name: "mirror",
            part: op(Mirror(PlannedPlane::facing(
                [driver(), mm(0.), mm(0.)],
                PlannedDirection::Vector([driver(), mm(0.), driver()]),
            ))),
            unit: mm,
            values: [1., -2., 3.],
            invalid: 0.,
            direct: |v| {
                cylinder()
                    .moved(Affine::mirror(
                        Plane::facing(v3(v, 0., 0.), Direction::new(v3(v, 0., v)).unwrap())
                            .unwrap(),
                    ))
                    .unwrap()
            },
        },
        Case {
            name: "resize",
            part: op(Resize {
                scale: [driver(), numbers(2.), numbers(0.5)],
                about: Some(point([3., 2., 1.])),
            }),
            unit: numbers,
            values: [1., 2., 0.75],
            invalid: 0.,
            direct: |x| {
                cylinder()
                    .moved(Affine::scale(x, 2., 0.5, v3(3., 2., 1.)))
                    .unwrap()
            },
        },
        Case {
            name: "shell",
            part: op(Shell {
                thickness: driver(),
                open_faces: vec![FaceName::feature("stock").end()],
            }),
            unit: mm,
            values: [1., 0.5, 2.],
            invalid: -1.,
            direct: |v| {
                let c = cylinder();
                c.shell(
                    &c.choose_named(&FaceName::feature("stock").end()).unwrap(),
                    v,
                    Tolerance::STANDARD,
                )
                .unwrap()
            },
        },
        Case {
            name: "hollow",
            part: op(Hollow { wall: driver() }),
            unit: mm,
            values: [1., 0.5, 2.],
            invalid: 0.,
            direct: |v| cylinder().hollow(v, Tolerance::STANDARD).unwrap(),
        },
        Case {
            name: "offset",
            part: op(Offset { distance: driver() }),
            unit: mm,
            values: [-1., 0., 1.],
            invalid: -20.,
            direct: |v| cylinder().offset(v, Tolerance::STANDARD).unwrap(),
        },
        Case {
            name: "boolean",
            part: changed(Work::Boolean {
                op: Boolean::Cut,
                tool: Operand::Shape(Sphere {
                    center: point([0., 0., 6.]),
                    radius: driver(),
                }),
            }),
            unit: mm,
            values: [1., 2., 3.],
            invalid: -1.,
            direct: |r| {
                cylinder()
                    .cut(
                        &k::sphere(
                            r,
                            k::RingOptions {
                                at: v3(0., 0., 6.),
                                ..Default::default()
                            },
                        )
                        .unwrap(),
                    )
                    .unwrap()
            },
        },
    ]
}
