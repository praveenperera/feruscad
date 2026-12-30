//! Compare edited patterns to independent kernel constructions.

use feruscad_files::{StepSchema, parametric::*};
use feruscad_kernel::{
    Affine, Drawing, Loop, Plane, PlaneName, Profile, RectanglePosition, Solid, Tolerance, v2, v3,
};
fn mm(x: f64) -> Formula {
    Formula::mm(x)
}
fn number(x: f64) -> Formula {
    Formula::number(x)
}

fn key(s: &str) -> Key {
    s.parse().unwrap()
}
fn var(s: &str) -> Formula {
    Formula::of(&key(s))
}
fn xyz(x: f64, y: f64, z: f64) -> [Formula; 3] {
    [x, y, z].map(mm)
}

fn sketch(x: f64, outline: PlannedLoop) -> PlannedSketch {
    PlannedSketch::new(
        vec![PlannedPoint {
            name: key("c"),
            near: v2(x, 0.),
        }],
        vec![PlannedRule::At {
            point: key("c"),
            x: mm(x),
            y: mm(0.),
        }],
        outline,
        vec![],
    )
    .unwrap()
}

fn rect(w: Formula, h: Formula, r: f64) -> PlannedSketch {
    sketch(
        0.,
        PlannedLoop::RoundedRectangle {
            center: key("c"),
            width: w,
            height: h,
            radius: mm(r),
        },
    )
}

fn model(
    parameters: Parameters,
    base: PlannedSketch,
    height: f64,
    layout: PatternLayout,
    op: PatternOp,
) -> ParametricModel {
    let first = FirstFeature {
        name: key("base"),
        work: FirstWork::Pad {
            on: PlaneName::Xy.into(),
            sketch: base,
            height: mm(height),
            origin: StepOrigin::Authored,
        },
    };
    let step = PlannedFeature {
        name: key("array"),
        origin: StepOrigin::Authored,
        work: Work::Pattern(PlannedPattern::new(layout, op)),
    };
    ParametricModel::new(
        key("test"),
        ModelParts {
            parameters,
            parts: vec![PlannedPart::single(key("part"), first, vec![step])],
            outputs: vec![
                PlannedOutput {
                    name: key("cad"),
                    format: OutputFormat::FreeCad,
                },
                PlannedOutput {
                    name: key("step"),
                    format: OutputFormat::Step(StepSchema::Ap242),
                },
            ],
            ..Default::default()
        },
    )
    .unwrap()
}

fn prism(outline: Loop, z: f64, height: f64) -> Solid {
    Drawing::from(Profile::new(outline).unwrap())
        .on(Plane::named(PlaneName::Xy, z).unwrap())
        .extrude(height, Tolerance::STANDARD)
        .unwrap()
}

fn rounded(w: f64, h: f64, r: f64, x: f64, y: f64) -> Loop {
    Loop::rounded_rectangle(w, h, r, RectanglePosition::Center(v2(x, y))).unwrap()
}

fn compare(model: &ParametricModel, expected: Solid) -> Rebuilt {
    let built = model.rebuild().unwrap();
    let actual = &built.parts()[0].single_body().unwrap().solid;
    assert!((actual.volume() - expected.volume()).abs() < 1e-6);
    assert!((actual.centroid() - expected.centroid()).len() < 1e-7);
    assert!((actual.bounds().low - expected.bounds().low).len() < 1e-7);
    assert!((actual.bounds().high - expected.bounds().high).len() < 1e-7);
    built
}

#[test]
fn drawer_organizer() {
    let p = Parameters::new(vec![
        (key("cols"), number(3.)),
        (key("rows"), number(2.)),
        (key("wall"), mm(2.4)),
    ])
    .unwrap()
    .with_integer(&key("cols"), 1..=4)
    .unwrap()
    .with_integer(&key("rows"), 1..=3)
    .unwrap();
    let dx = (mm(140.) - var("wall")) / var("cols");
    let dy = (mm(100.) - var("wall")) / var("rows");
    let tool = Operand::Prism {
        on: PlannedPlane::canonical_offset(PlaneName::Xy, var("wall")),
        sketch: rect(dx.clone() - var("wall"), dy.clone() - var("wall"), 4.),
        height: mm(40.),
    };
    let mut tray = model(
        p,
        rect(mm(140.), mm(100.), 6.4),
        40.,
        PatternLayout::Grid {
            cols: var("cols"),
            rows: var("rows"),
            step_x: [dx, mm(0.), mm(0.)],
            step_y: [mm(0.), dy, mm(0.)],
            centered: true,
            row_stagger: None,
        },
        PatternOp::Cut(tool),
    );
    for (cols, rows) in [(3, 2), (1, 1), (4, 3)] {
        tray = tray
            .with_parameter(&key("cols"), number(cols as f64))
            .unwrap()
            .with_parameter(&key("rows"), number(rows as f64))
            .unwrap();
        let blank = prism(rounded(140., 100., 6.4, 0., 0.), 0., 40.);
        let dx = 137.6 / cols as f64;
        let dy = 97.6 / rows as f64;
        let mut pockets = vec![];
        for i in 0..cols {
            for j in 0..rows {
                let x = dx * f64::from(2 * i + 1 - cols) / 2.;
                let y = dy * f64::from(2 * j + 1 - rows) / 2.;
                pockets.push(prism(rounded(dx - 2.4, dy - 2.4, 4., x, y), 2.4, 40.));
            }
        }
        compare(
            &tray,
            blank.cut_all(&pockets.iter().collect::<Vec<_>>()).unwrap(),
        );
    }
}

#[test]
fn linear_slots_and_export() {
    let tool = Operand::Prism {
        on: PlaneName::Xy.into(),
        sketch: rect(mm(3.), mm(8.), 1.),
        height: mm(6.),
    };
    let part = model(
        Parameters::default(),
        rect(mm(40.), mm(20.), 0.),
        5.,
        PatternLayout::Linear {
            count: number(3.),
            step: xyz(9., 0., 0.),
            centered: true,
        },
        PatternOp::Cut(tool),
    );
    let mut stock = prism(rounded(40., 20., 0., 0., 0.), 0., 5.);
    for x in [-9., 0., 9.] {
        stock = stock
            .cut(&prism(rounded(3., 8., 1., x, 0.), 0., 6.))
            .unwrap();
    }
    let built = compare(&part, stock);
    let names = built.parts()[0].single_body().unwrap().solid.face_names();
    for i in 0..3 {
        assert!(names.iter().any(|n| n.as_ref() == format!("array[{i}]")));
    }
    assert!(matches!(
        built.write_with_history(&key("cad"), HistoryMode::Strict),
        Err(OutputError::History(_))
    ));
    assert!(!built.write(&key("cad")).unwrap().bytes.is_empty());
    assert!(!built.write(&key("step")).unwrap().bytes.is_empty());
}

fn circle_pattern(axis: PlannedDirection) -> PatternLayout {
    PatternLayout::Circular {
        count: var("n"),
        origin: xyz(0., 0., 0.),
        axis,
        start_angle: Formula::degrees(15.),
        step_angle: None,
    }
}

#[test]
fn bolt_circle_and_ribs() {
    for cut in [true, false] {
        let p = Parameters::new(vec![(key("n"), number(4.))])
            .unwrap()
            .with_integer(&key("n"), 1..=8)
            .unwrap();
        let profile = if cut {
            PlannedLoop::Circle {
                center: key("c"),
                radius: mm(1.),
            }
        } else {
            PlannedLoop::RoundedRectangle {
                center: key("c"),
                width: mm(6.),
                height: mm(2.),
                radius: mm(0.),
            }
        };
        let tool = Operand::Prism {
            on: PlaneName::Xy.into(),
            sketch: sketch(10., profile),
            height: mm(8.),
        };
        let op = if cut {
            PatternOp::Cut(tool)
        } else {
            PatternOp::Join(tool)
        };
        let base = sketch(
            0.,
            PlannedLoop::Circle {
                center: key("c"),
                radius: mm(16.),
            },
        );
        let mut part = model(
            p,
            base,
            5.,
            circle_pattern(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
            op,
        );
        for n in [4, 6, 8] {
            part = part.with_parameter(&key("n"), number(n as f64)).unwrap();
            let mut stock = prism(Loop::circle(16.).unwrap(), 0., 5.);
            let seed = prism(
                if cut {
                    Loop::circle(1.).unwrap()
                } else {
                    rounded(6., 2., 0., 0., 0.)
                },
                0.,
                8.,
            );
            for i in 0..n {
                let angle = 15. + 360. * i as f64 / n as f64;
                let turn = Affine::turn_z(angle);
                let tool = seed
                    .moved(turn)
                    .unwrap()
                    .moved(Affine::shift(turn.point(v3(10., 0., 0.))))
                    .unwrap();
                stock = if cut {
                    stock.cut(&tool)
                } else {
                    stock.union(&tool)
                }
                .unwrap();
            }
            compare(&part, stock);
        }
    }
}

fn array(n: f64, layout: PatternLayout) -> ParametricModel {
    model(
        Parameters::new(vec![(key("n"), number(n))]).unwrap(),
        rect(mm(2.), mm(2.), 0.),
        2.,
        layout,
        PatternOp::Body,
    )
}

#[test]
fn staggered_body_and_total_limit() {
    let layout = PatternLayout::Grid {
        cols: var("n"),
        rows: number(2.),
        step_x: xyz(4., 0., 0.),
        step_y: xyz(0., 5., 0.),
        centered: false,
        row_stagger: Some(mm(1.)),
    };
    let part = array(2., layout);
    let copies = [(0., 0.), (4., 0.), (1., 5.), (5., 5.)]
        .map(|(x, y)| prism(rounded(2., 2., 0., x, y), 0., 2.));
    compare(&part, Solid::join_all(&copies.each_ref()).unwrap());
    assert!(
        part.with_parameter(&key("n"), number(129.))
            .unwrap()
            .rebuild()
            .is_err()
    );
}

#[test]
fn invalid_counts_and_axis() {
    for n in [0., -1., 2.5, MAX_PATTERN_INSTANCES as f64 + 1., 1e100] {
        let part = array(
            n,
            PatternLayout::Linear {
                count: var("n"),
                step: xyz(1., 0., 0.),
                centered: false,
            },
        );
        assert!(matches!(
            part.rebuild(),
            Err(RebuildError::Formula {
                why: FormulaError::Integer { .. },
                ..
            })
        ));
    }
    assert!(
        array(
            4.,
            circle_pattern(PlannedDirection::Vector(xyz(0., 0., 0.)))
        )
        .rebuild()
        .is_err()
    );
}

#[test]
fn integer_equations_follow_edits_and_renames() {
    let n = key("n");
    assert!(
        Parameters::new(vec![(n.clone(), number(2.5))])
            .unwrap()
            .with_integer(&n, 1..=4)
            .is_err()
    );
    let p = Parameters::new(vec![(n.clone(), number(4.)), (key("half"), var("n") / 2.)])
        .unwrap()
        .with_integer(&n, 1..=8)
        .unwrap()
        .with_integer(&key("half"), 1..=4)
        .unwrap();
    let offset = number(2.) * var("half") + number(1.) - var("n");
    assert_eq!(p.integer(&offset, -8..=8).unwrap(), 1);
    let part = model(
        p,
        rect(mm(2.), mm(2.), 0.),
        2.,
        circle_pattern(PlannedDirection::Cardinal(CardinalAxis::PosZ)),
        PatternOp::Body,
    )
    .with_parameter_renamed(&n, &key("copies"))
    .unwrap();
    for bad in [0., -1., 2.5, 3., 10.] {
        assert!(part.with_parameter(&key("copies"), number(bad)).is_err());
    }
    assert!(part.with_parameter(&key("copies"), number(6.)).is_ok());
}

#[test]
fn a_ring_moves_its_copies_without_turning_them() {
    let part = array(
        3.,
        PatternLayout::Ring {
            count: var("n"),
            radius: mm(10.),
            start_angle: Formula::degrees(90.),
            step_angle: Formula::degrees(90.),
        },
    );
    let seed = prism(rounded(2., 2., 0., 0., 0.), 0., 2.);
    let copies = [(0., 10.), (-10., 0.), (0., -10.)]
        .map(|(x, y)| seed.moved(Affine::shift(v3(x, y, 0.))).unwrap());
    compare(&part, Solid::join_all(&copies.each_ref()).unwrap());
}

#[test]
fn offset_axis_and_explicit_pitch() {
    let part = array(
        3.,
        PatternLayout::Circular {
            count: var("n"),
            origin: xyz(0., 0., 5.),
            axis: PlannedDirection::Vector(xyz(0., -2., 0.)),
            start_angle: Formula::degrees(90.),
            step_angle: Some(Formula::degrees(-90.)),
        },
    );
    let seed = prism(rounded(2., 2., 0., 0., 0.), 0., 2.);
    let copies = [-90., 0., 90.].map(|angle| {
        seed.moved(Affine::shift(v3(0., 0., -5.)))
            .unwrap()
            .moved(Affine::turn_y(angle))
            .unwrap()
            .moved(Affine::shift(v3(0., 0., 5.)))
            .unwrap()
    });
    compare(&part, Solid::join_all(&copies.each_ref()).unwrap());
}
