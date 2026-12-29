//! Rebuild editable profiles against independent kernel extrusions.

use feruscad_files::graph::FeatureGraph;
use feruscad_files::parametric::{
    FirstFeature, FirstWork, Formula, HistoryMode, Key, ModelError, ModelParts, NoDrawing,
    OutputError, OutputFormat, Parameters, ParametricModel, PlannedCornerJoin, PlannedLoop,
    PlannedOutput, PlannedPart, PlannedPlane, PlannedPoint, PlannedProfile2d as Profile2d,
    PlannedRule,
    PlannedSegment2d::{ArcTo, LineTo},
    PlannedSketch, ProfileBoolOp, RebuildError, SketchPlanError, StepOrigin,
};
use feruscad_files::{StepSchema, write_stl_text};
use feruscad_kernel::{
    Affine2, CornerJoin, Drawing, Loop, Path, Plane, PlaneName, Profile, RectanglePosition,
    Tolerance, v2,
};

fn key(s: &str) -> Key {
    s.parse().unwrap()
}

fn mm(v: f64) -> Formula {
    Formula::mm(v)
}

fn var(name: &str) -> Formula {
    Formula::of(&key(name))
}

fn xy(x: f64, y: f64) -> [Formula; 2] {
    [mm(x), mm(y)]
}

fn outline(p: Profile2d) -> PlannedLoop {
    PlannedLoop::Profile2d(Box::new(p))
}

fn model(profile: Profile2d, holes: Vec<PlannedLoop>) -> ParametricModel {
    let outer = outline(profile);
    let mut points = vec![];
    let mut rules = vec![];
    if !outer.points().is_empty() {
        points.push(PlannedPoint {
            name: key("c"),
            near: v2(2., 1.),
        });
        rules.push(PlannedRule::Coordinates {
            point: key("c"),
            x: mm(2.),
            y: mm(1.),
        });
    }
    let sketch = PlannedSketch::new(points, rules, outer, holes).unwrap();
    let first = FirstFeature {
        name: key("pad"),
        work: FirstWork::Pad {
            on: PlannedPlane::xy(),
            sketch,
            height: mm(3.),
            origin: StepOrigin::Authored,
        },
    };
    ParametricModel::new(
        key("design"),
        ModelParts {
            parameters: Parameters::new(vec![
                (key("width"), mm(4.)),
                (key("radius"), mm(4.5)),
                (key("end"), mm(6.)),
                (key("sides"), Formula::number(6.)),
                (key("angle"), Formula::degrees(15.)),
                (key("offset"), mm(1.)),
            ])
            .unwrap(),
            parts: vec![PlannedPart::single(key("plate"), first, vec![])],
            ..Default::default()
        },
    )
    .unwrap()
}

fn drawing(outer: Loop) -> Drawing {
    Profile::new(outer).unwrap().into()
}

#[track_caller]
fn compare(plan: &ParametricModel, direct: Drawing) {
    let want = direct
        .on(Plane::named(PlaneName::Xy, 0.).unwrap())
        .extrude(3., Tolerance::STANDARD)
        .unwrap();
    let built = plan.rebuild().unwrap();
    let got = &built
        .part(&key("plate"))
        .unwrap()
        .single_body()
        .unwrap()
        .solid;
    assert!(
        (got.volume() - want.volume()).abs() < 1e-8,
        "{} vs {}",
        got.volume(),
        want.volume()
    );
    assert!(got.bounds().low.distance_to(want.bounds().low) < 1e-9);
    assert!(got.bounds().high.distance_to(want.bounds().high) < 1e-9);
    assert!(got.centroid().distance_to(want.centroid()) < 1e-9);
}

fn edit(plan: &ParametricModel, name: &str, value: Formula) -> ParametricModel {
    assert_eq!(plan.affected_by(&key(name)).unwrap().features.len(), 1);
    plan.with_parameter(&key(name), value).unwrap()
}

fn path() -> Profile2d {
    Profile2d::Path {
        start: xy(0., 0.),
        segments: vec![
            LineTo {
                x: mm(10.),
                y: mm(0.),
            },
            ArcTo {
                through: [mm(13.), var("end") / 2.],
                x: mm(10.),
                y: var("end"),
            },
            LineTo {
                x: mm(0.),
                y: var("end"),
            },
        ],
        closed: true,
    }
}

#[test]
fn path_keeps_arc_through_point_endpoint_and_closure() {
    let plan = model(path(), vec![]);
    for h in [6., 4., 9.] {
        let mut p = Path::start(v2(0., 0.)).unwrap();
        p.line_to(v2(10., 0.))
            .unwrap()
            .arc_through(v2(13., h / 2.), v2(10., h))
            .unwrap()
            .line_to(v2(0., h))
            .unwrap();
        compare(&edit(&plan, "end", mm(h)), drawing(p.close().unwrap()));
    }
}

fn slot() -> Profile2d {
    Profile2d::Slot {
        from: xy(-4., -1.),
        to: xy(4., 5.),
        width: var("width"),
    }
}

fn slot_loop(width: f64) -> Loop {
    let from = v2(-4., -1.);
    let to = v2(4., 5.);
    // The slot axis has a 3:4 slope. Use its known normal and tangent arcs.
    let side = v2(-0.6, 0.8) * (width / 2.);
    let mut p = Path::start(from - side).unwrap();
    p.line_to(to - side)
        .unwrap()
        .tangent_arc_to(to + side)
        .unwrap()
        .line_to(from + side)
        .unwrap()
        .tangent_arc_to(from - side)
        .unwrap();
    p.close().unwrap()
}

#[test]
fn angled_slot_and_slot_as_a_hole() {
    let plan = model(slot(), vec![]);
    let holed = model(rectangle(), vec![outline(slot())]);
    for w in [4., 2., 5.] {
        let hole = slot_loop(w);
        compare(&edit(&plan, "width", mm(w)), drawing(hole.clone()));
        compare(
            &edit(&holed, "width", mm(w)),
            plate().with_holes(&[hole]).unwrap(),
        );
    }
}

fn polygon() -> Profile2d {
    Profile2d::RegularPolygon {
        center: xy(2., -1.),
        radius: var("radius"),
        sides: var("sides"),
        rotation: var("angle"),
    }
}

fn regular(n: usize, r: f64, angle: f64) -> Drawing {
    let place = Affine2::turn(angle).then(Affine2::shift(2., -1.));
    drawing(Loop::polysides(r, n, 0.).unwrap().moved(place).unwrap())
}

#[test]
fn regular_polygon_tracks_count_radius_and_rotation() {
    let plan = model(polygon(), vec![]);
    compare(&plan, regular(6, 4.5, 15.));
    for (n, r, a) in [(3, 8., -12.), (9, 4., 60.)] {
        let plan = edit(&plan, "sides", Formula::number(n as f64));
        let plan = edit(&plan, "radius", mm(r));
        compare(&edit(&plan, "angle", Formula::degrees(a)), regular(n, r, a));
    }
}

fn rectangle() -> Profile2d {
    Profile2d::Loop(Box::new(PlannedLoop::RoundedRectangle {
        center: key("c"),
        width: mm(28.),
        height: mm(20.),
        radius: mm(2.),
    }))
}

fn plate() -> Drawing {
    drawing(Loop::rounded_rectangle(28., 20., 2., RectanglePosition::Center(v2(2., 1.))).unwrap())
}

#[test]
fn booleans_with_a_named_circle_follow_renames() {
    use ProfileBoolOp::*;
    for op in [Union, Difference, Intersection] {
        let plan = model(
            Profile2d::Boolean {
                op,
                left: Box::new(path()),
                right: Box::new(Profile2d::Loop(Box::new(PlannedLoop::Circle {
                    center: key("c"),
                    radius: var("radius"),
                }))),
            },
            vec![],
        );
        let plan = plan
            .with_parameter_renamed(&key("radius"), &key("r"))
            .unwrap();
        let mut p = Path::start(v2(0., 0.)).unwrap();
        p.line_to(v2(10., 0.))
            .unwrap()
            .tangent_arc_to(v2(10., 6.))
            .unwrap()
            .line_to(v2(0., 6.))
            .unwrap();
        let a = drawing(p.close().unwrap());
        for r in [4.5, 3., 6.] {
            let b = drawing(
                Loop::circle(r)
                    .unwrap()
                    .moved(Affine2::shift(2., 1.))
                    .unwrap(),
            );
            let direct = match op {
                Union => a.join(&b),
                Difference => a.cut(&b),
                Intersection => a.common(&b),
            };
            compare(&edit(&plan, "r", mm(r)), direct.unwrap());
        }
    }
}

#[test]
fn disjoint_union_makes_two_separate_holes() {
    let square = |x| {
        Box::new(Profile2d::RegularPolygon {
            center: xy(x, 0.),
            radius: mm(2.),
            sides: Formula::number(4.),
            rotation: Formula::degrees(0.),
        })
    };
    let holes = Profile2d::Boolean {
        op: ProfileBoolOp::Union,
        left: square(-5.),
        right: square(5.),
    };
    let direct = [-5., 5.].map(|x| {
        Loop::polysides(2., 4, 0.)
            .unwrap()
            .moved(Affine2::shift(x, 0.))
            .unwrap()
    });
    compare(
        &model(rectangle(), vec![outline(holes)]),
        plate().with_holes(&direct).unwrap(),
    );
}

fn offset(base: Profile2d, join: PlannedCornerJoin) -> Profile2d {
    Profile2d::Offset {
        base: Box::new(base),
        distance: var("offset"),
        join,
    }
}

#[test]
fn positive_and_negative_offsets_use_each_corner_join() {
    for join in [CornerJoin::Round, CornerJoin::Bevel, CornerJoin::Miter] {
        let plan = model(offset(polygon(), join), vec![]);
        for d in [1., -0.5, 2.] {
            compare(
                &edit(&plan, "offset", mm(d)),
                regular(6, 4.5, 15.).offset(d, join).unwrap(),
            );
        }
    }
}

#[test]
fn invalid_edits_fail_as_sketch_errors() {
    let polygon = model(polygon(), vec![]);
    let slot = model(slot(), vec![]);
    let inset = model(offset(rectangle(), CornerJoin::Round), vec![]);
    for bad in [
        edit(&polygon, "sides", Formula::number(5.5)),
        edit(&polygon, "sides", Formula::number(2.)),
        edit(&polygon, "radius", mm(-1.)),
        edit(&slot, "width", mm(0.)),
        edit(&slot, "width", mm(-1.)),
        edit(&inset, "offset", mm(-20.)),
    ] {
        assert!(matches!(
            bad.rebuild(),
            Err(RebuildError::Sketch {
                why: NoDrawing::Shape(_),
                ..
            })
        ));
    }
    assert!(matches!(
        polygon.with_parameter(&key("sides"), mm(6.)),
        Err(ModelError::Formula { .. })
    ));
}

#[test]
fn invalid_paths_and_missing_points_are_refused_inside_operations() {
    let sketch = |base| {
        PlannedSketch::new(
            vec![],
            vec![],
            outline(offset(base, CornerJoin::Round)),
            vec![],
        )
    };
    for (closed, segments) in [
        (true, vec![]),
        (
            false,
            vec![LineTo {
                x: mm(1.),
                y: mm(1.),
            }],
        ),
    ] {
        assert_eq!(
            sketch(Profile2d::Path {
                start: xy(0., 0.),
                segments,
                closed
            }),
            Err(SketchPlanError::InvalidPath)
        );
    }
    assert!(matches!(
        sketch(rectangle()),
        Err(SketchPlanError::NoPoint { .. })
    ));
    let crossing = Profile2d::Path {
        start: xy(0., 0.),
        segments: [(4., 4.), (4., 0.), (0., 4.)]
            .map(|(x, y)| LineTo { x: mm(x), y: mm(y) })
            .into(),
        closed: true,
    };
    assert!(matches!(
        model(offset(crossing, CornerJoin::Round), vec![]).rebuild(),
        Err(RebuildError::Sketch {
            why: NoDrawing::Shape(_),
            ..
        })
    ));
}

#[test]
fn computed_geometry_exports_strict_when_native_and_fixed_when_computed() {
    let plan = model(path(), vec![])
        .with_output(PlannedOutput {
            name: key("cad"),
            format: OutputFormat::FreeCad,
        })
        .unwrap()
        .with_output(PlannedOutput {
            name: key("step"),
            format: OutputFormat::Step(StepSchema::Ap242),
        })
        .unwrap();
    let built = plan.rebuild().unwrap();
    let graph = FeatureGraph::of_model(&built, &[]).unwrap();
    let sketch = graph
        .feature("plate", "pad")
        .unwrap()
        .sketch
        .as_ref()
        .unwrap();
    assert_eq!(sketch.elements.len(), 4);
    assert!(sketch.constraints.iter().any(|c| c.kind == "profile2d"));
    let strict_path = built
        .write_with_history(&key("cad"), HistoryMode::Strict)
        .unwrap();
    assert!(!strict_path.bytes.is_empty());
    assert!(strict_path.transfers.iter().all(|t| !t.outcome.is_loss()));
    assert!(!built.write(&key("step")).unwrap().bytes.is_empty());
    let body = built.part(&key("plate")).unwrap().single_body().unwrap();
    assert!(
        !write_stl_text(std::slice::from_ref(&body.solid), &Default::default())
            .unwrap()
            .is_empty()
    );

    let offset_plan = model(
        Profile2d::Offset {
            base: Box::new(path()),
            distance: var("offset"),
            join: PlannedCornerJoin::Round,
        },
        vec![],
    )
    .with_output(PlannedOutput {
        name: key("cad"),
        format: OutputFormat::FreeCad,
    })
    .unwrap();
    let offset_built = offset_plan.rebuild().unwrap();
    assert!(matches!(
        offset_built.write_with_history(&key("cad"), HistoryMode::Strict),
        Err(OutputError::History(_))
    ));
    assert!(!offset_built.write(&key("cad")).unwrap().bytes.is_empty());
}
