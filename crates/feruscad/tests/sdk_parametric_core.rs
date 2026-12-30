//! Editable SDK construction, geometry and explicit losses.
#[cfg(not(target_arch = "wasm32"))]
#[path = "sdk_parametric_core/archive_helper.rs"]
mod archive_helper;
#[path = "sdk_parametric_core/fixtures.rs"]
mod fixtures;
#[path = "sdk_parametric_core/joinery_tests.rs"]
mod joinery_tests;
#[cfg(not(target_arch = "wasm32"))]
use archive_helper::*;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn joinery_round_trips_through_project_files() {
    for &kind in fixtures::joinery::KINDS {
        fixtures::joinery::replay(kind, reopen);
    }
}

use std::collections::BTreeSet;

use feruscad::{
    Direction, Drill, FaceName, LoftOptions, Loop, Name, OperationKind, ParametricError, Plane,
    Point2, Point3, PunchOptions, Sketch, SketchRule, Solid, degrees, edges, faces, mm,
};
use feruscad_files::parametric::{
    FirstWork, Formula, Operand, Origin, Outcome, PlannedRule, Support, Work,
};
use fixtures::{at, capture, equivalent, plate};

fn xy(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn name() -> Name {
    Name::new("sample").unwrap()
}

#[test]
fn every_core_operation_replays_after_an_edit() {
    use OperationKind::*;
    for kind in [
        Block, Cylinder, Extrude, Join, Cut, Common, Drill, Pocket, Boss, Punch, Fillet, Chamfer,
        Move, Cone, Sphere, Torus, Revolve, Loft, Pipe, Hull, Mirror, Resize, Shell, Hollow,
        Offset,
    ] {
        fixtures::edit_and_replay(kind);
    }
}

#[test]
fn signed_axes_retain_caps_and_drill_direction() {
    let stock = plate();
    for (axis, half) in [(Direction::X, 15.), (Direction::Y, 10.), (Direction::Z, 5.)] {
        for way in [axis, -axis] {
            let start = at(1., 2., 3.);
            let rod = Solid::cylinder_along(mm(2.), start, start + way * mm(8.))
                .unwrap()
                .named("rod")
                .unwrap();
            let model = capture(&rod);
            equivalent(&rod, &model);
            let rebuilt = model.rebuild().unwrap();
            let feature = FaceName::feature("rod");
            for cap in [feature.start(), feature.end()] {
                let plane = |solid: &feruscad_kernel::Solid| {
                    let feruscad_kernel::Surface::Flat { through, outward } =
                        solid.named_surface(&cap).unwrap()
                    else {
                        panic!("expected a flat cylinder cap");
                    };
                    (outward, through.dot(outward.vector()))
                };
                let (normal, offset) = plane(rod.kernel());
                let (actual, distance) = plane(&rebuilt.parts()[0].single_body().unwrap().solid);
                assert_eq!(actual, normal);
                assert!((distance - offset).abs() < 1e-3);
            }
            for drill in [
                Drill::blind(-way * mm(half), way, mm(2.), mm(3.)),
                Drill::through(Point3::ORIGIN, way, mm(2.)),
            ] {
                let hole = stock
                    .drill(drill)
                    .unwrap()
                    .with_new_faces_named("bore", &stock)
                    .unwrap();
                equivalent(&hole, &capture(&hole));
            }
        }
    }
}

#[test]
fn principal_planes_preserve_moved_polygons_and_holes() {
    let outer = Loop::polygon(&[xy(-10., -8.), xy(-10., 8.), xy(10., 8.), xy(10., -8.)]).unwrap();
    let hole = Loop::circle(mm(2.)).unwrap().moved(xy(-4., 0.)).unwrap();
    let slot = Loop::rectangle(mm(4.), mm(3.))
        .unwrap()
        .drawing()
        .moved(xy(4., 0.))
        .unwrap();
    let drawing = outer
        .with_holes(&[hole])
        .unwrap()
        .with_holes(&[slot])
        .unwrap()
        .moved(xy(1., 3.))
        .unwrap();
    for normal in [
        Direction::Z,
        -Direction::Z,
        Direction::Y,
        -Direction::Y,
        Direction::X,
        -Direction::X,
    ] {
        let plane = Plane::facing(at(2., 3., 4.), normal).unwrap();
        let solid = drawing
            .extrude_on(plane, mm(5.))
            .unwrap()
            .named("pad")
            .unwrap();
        equivalent(&solid, &capture(&solid));
    }
    let blank = plate();
    let punch = blank
        .punch(
            &Loop::rectangle(mm(4.), mm(3.)).unwrap().drawing(),
            Plane::level(mm(5.)).unwrap(),
            &PunchOptions {
                depth: Some(mm(4.)),
                ..Default::default()
            },
        )
        .unwrap()
        .with_new_faces_named("stamp", &blank)
        .unwrap();
    equivalent(&punch, &capture(&punch));
}

fn constrained(size: f64, holes: bool) -> Solid {
    let mut sketch = Sketch::new();
    let [a, b, c, d, m] = [
        xy(0., 0.),
        xy(20., 0.),
        xy(20., 20.),
        xy(0., 20.),
        xy(10., 0.),
    ]
    .map(|p| sketch.pin(p));
    for rule in [
        SketchRule::At(a, xy(0., 0.)),
        SketchRule::Horizontal(a, b),
        SketchRule::Vertical(b, c),
        SketchRule::Distance(a, b, mm(size)),
        SketchRule::EqualLength([a, b], [b, c]),
        SketchRule::Angle([a, b], [b, c], degrees(90.)),
        SketchRule::OnLine(m, [a, b]),
        SketchRule::Vertical(a, d),
        SketchRule::Horizontal(d, c),
    ] {
        sketch.require(rule);
    }
    let hole = [xy(4., 4.), xy(7., 4.), xy(4., 7.)].map(|p| {
        let pin = sketch.pin(p);
        sketch.require(SketchRule::At(pin, p));
        pin
    });
    let solved = sketch.solve().unwrap();
    let outer = [a, b, c, d];
    let drawing = if holes {
        solved.with_holes(&outer, &[&hole]).unwrap()
    } else {
        solved.polygon(&outer).unwrap().drawing()
    };
    drawing
        .moved(xy(-3., 1.))
        .unwrap()
        .extrude(mm(4.))
        .unwrap()
        .named("profile")
        .unwrap()
}

#[test]
fn solved_pins_and_all_seven_rules_survive_an_edit() {
    for holes in [true, false] {
        let original = constrained(20., holes);
        let model = capture(&original);
        equivalent(&original, &model);
        let body = model.parts()[0].single_body().unwrap();
        let FirstWork::Pad { sketch, .. } = &body.first.work else {
            panic!("expected pad")
        };
        assert_eq!(sketch.points().len(), 8);
        assert_eq!(sketch.holes().len(), usize::from(holes));
        assert_eq!(
            body.constraints()
                .filter(|(_, origin, _)| *origin == Origin::Authored)
                .count(),
            12
        );
        assert!(matches!(
            sketch.rules(),
            [
                PlannedRule::At { .. },
                PlannedRule::Horizontal { .. },
                PlannedRule::Vertical { .. },
                PlannedRule::Distance { .. },
                PlannedRule::EqualLength { .. },
                PlannedRule::Angle { .. },
                PlannedRule::OnLine { .. },
                ..
            ]
        ));
        let PlannedRule::Distance { length, .. } = &sketch.rules()[3] else {
            unreachable!()
        };
        let key = length.parameters().pop_first().unwrap();
        let edited = model.with_parameter(&key, Formula::mm(24.)).unwrap();
        equivalent(&constrained(24., holes), &edited);
        assert!((edited.rebuild().unwrap().parts()[0].bounds().high.x - 21.).abs() < 1e-3);
    }
}

#[test]
fn shared_tools_keep_a_single_driver_and_distinct_stable_keys() {
    let stock = plate();
    let hole = Solid::cylinder(mm(2.), mm(14.), at(0., 0., -7.))
        .unwrap()
        .named("hole")
        .unwrap();
    let rib = Solid::block(mm(2.), mm(12.), mm(4.), at(0., 0., 5.))
        .unwrap()
        .named("rib")
        .unwrap();
    let offsets = [-6., 6.];
    let [left, right] = offsets.map(|x| hole.moved(at(x, 0., 0.)).unwrap());
    let [a, b] = offsets.map(|x| rib.moved(at(x, 0., 0.)).unwrap());
    let pair = stock
        .join(&a)
        .unwrap()
        .join(&b)
        .unwrap()
        .cut(&left)
        .unwrap()
        .cut(&right)
        .unwrap();
    let batch = Solid::join_all(&[stock, a, b])
        .unwrap()
        .cut_all(&[left, right])
        .unwrap();
    for solid in [pair, batch] {
        let capture_shared = || {
            let partial = solid
                .to_parametric(&name())
                .unwrap()
                .into_complete()
                .unwrap_err();
            assert_eq!(partial.omissions().len(), 2);
            for tool in ["hole", "rib"] {
                assert!(
                    partial
                        .omissions()
                        .iter()
                        .any(|loss| loss.why.starts_with(tool))
                );
            }
            partial.into_partial_model()
        };
        let model = capture_shared();
        let other = capture_shared();
        assert_eq!(model.parts(), other.parts());
        assert_eq!(model.parameters().formulas(), other.parameters().formulas());
        let body = model.parts()[0].single_body().unwrap();
        assert_eq!(
            body.members()
                .iter()
                .map(|m| m.name)
                .collect::<BTreeSet<_>>()
                .len(),
            5
        );
        let rebuilt = model.rebuild().unwrap();
        let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
        assert!((actual.volume() - solid.volume().in_mm3()).abs() < 1e-2);
        assert_eq!(actual.bounds(), solid.kernel().bounds());
        for name in solid.face_names() {
            assert!(actual.face_names().iter().any(|n| **n == name));
        }
        let radii: Vec<_> = model
            .parameters()
            .formulas()
            .iter()
            .filter(|(key, _)| key.as_str().ends_with("_radius"))
            .collect();
        assert_eq!(radii.len(), 1);
        let parameter = &radii[0].0;
        let affected = model.affected_by(parameter).unwrap();
        assert_eq!(
            affected.features,
            body.then[2..]
                .iter()
                .map(|s| (
                    model.parts()[0].name.clone(),
                    body.name.clone(),
                    s.name.clone()
                ))
                .collect()
        );
        let edit = model.with_parameter(parameter, Formula::mm(2.5)).unwrap();
        assert!(edit.rebuild().unwrap().parts()[0].volume() < actual.volume() - 50.);
    }
}

#[test]
fn duplicate_tool_names_report_the_renamed_wall() {
    let [left, right] = [-6., 6.].map(|x| {
        Solid::cylinder(mm(2.), mm(14.), at(x, 0., -7.))
            .unwrap()
            .named("hole")
            .unwrap()
    });
    let stock = plate().cut_all(&[left, right]).unwrap();
    let partial = stock
        .to_parametric(&name())
        .unwrap()
        .into_complete()
        .unwrap_err();
    let [loss] = partial.omissions() else {
        panic!("one duplicate feature name")
    };
    assert_eq!(loss.origin, Origin::Authored);
    assert_eq!(loss.outcome, Outcome::Unsupported);
    assert!(loss.why.contains("hole"));
    let why = loss.why.clone();
    let model = partial.into_partial_model();
    let steps = &model.parts()[0].single_body().unwrap().then;
    assert_eq!(steps[0].name.as_str(), "hole");
    assert_ne!(steps[0].name, steps[1].name);
    assert!(why.contains(steps[1].name.as_str()));
    let rebuilt = model.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    let area = |solid: &feruscad_kernel::Solid, name: &str| {
        solid
            .choose_named(&FaceName::feature(name))
            .unwrap()
            .triangles_on(solid)
            .unwrap()
            .iter()
            .map(|&triangle| {
                let [a, b, c] = solid.triangle(triangle);
                (b - a).cross(c - a).len() / 2.
            })
            .sum::<f64>()
    };
    let combined = area(stock.kernel(), "hole");
    assert!(combined > 240.);
    for step in steps {
        assert!((area(actual, step.name.as_str()) - combined / 2.).abs() < 1e-3);
    }
}

#[test]
fn a_long_move_chain_drops_on_a_small_stack() {
    let shared = plate();
    let mut moved = shared.clone();
    for _ in 0..2_000 {
        moved = moved.moved(at(1., 0., 0.)).unwrap();
    }
    assert!((moved.centroid().x.in_mm() - 2_000.).abs() < 1e-3);
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || drop(moved))
        .unwrap()
        .join()
        .unwrap();
    equivalent(&shared, &capture(&shared));
}

#[test]
fn translation_of_a_block_keeps_the_original_center_and_an_editable_move() {
    let stock = plate();
    let placed = stock.moved(at(4., 0., 2.)).unwrap();
    let model = capture(&placed);
    equivalent(&placed, &model);
    let (shift, amount) = model
        .parameters()
        .formulas()
        .iter()
        .find(|(key, _)| key.as_str().ends_with("_move_x"))
        .unwrap();
    assert_eq!(amount, &Formula::mm(4.));
    let moved = model.with_parameter(shift, Formula::mm(-7.)).unwrap();
    equivalent(&stock.moved(at(-7., 0., 2.)).unwrap(), &moved);
}

#[test]
fn through_holes_follow_a_change_in_stock_thickness() {
    let drilled = |height| {
        let blank = Solid::block(mm(22.), mm(18.), mm(height), at(0., 0., 5.))
            .unwrap()
            .named("plate")
            .unwrap();
        blank
            .drill(Drill::through(at(2., 0., 0.), Direction::Z, mm(2.)))
            .unwrap()
            .with_new_faces_named("bore", &blank)
            .unwrap()
    };
    let model = capture(&drilled(10.));
    let body = model.parts()[0].single_body().unwrap();
    let FirstWork::Pad { height, .. } = &body.first.work else {
        panic!("expected a pad")
    };
    let parameter = height.parameters().pop_first().unwrap();
    assert_eq!(
        model.affected_by(&parameter).unwrap().features,
        ["plate", "bore"]
            .map(|key| (
                model.parts()[0].name.clone(),
                body.name.clone(),
                key.parse().unwrap()
            ))
            .into()
    );
    let thicker = model.with_parameter(&parameter, Formula::mm(18.)).unwrap();
    equivalent(&drilled(18.), &thicker);
}

#[test]
fn blind_holes_follow_the_stock_face_and_keep_their_depth() {
    let drilled = |height: f64| {
        let blank = Solid::block(mm(30.), mm(20.), mm(height), Point3::ORIGIN)
            .unwrap()
            .named("plate")
            .unwrap();
        blank
            .drill(Drill::blind(
                at(0., 0., height / 2.),
                -Direction::Z,
                mm(2.),
                mm(3.),
            ))
            .unwrap()
            .with_new_faces_named("bore", &blank)
            .unwrap()
    };
    let original = drilled(10.);
    let model = capture(&original);
    equivalent(&original, &model);
    let body = model.parts()[0].single_body().unwrap();
    let FirstWork::Pad { height, .. } = &body.first.work else {
        panic!("expected a pad")
    };
    let parameter = height.parameters().pop_first().unwrap();
    let edited = model.with_parameter(&parameter, Formula::mm(18.)).unwrap();
    let expected = drilled(18.);
    equivalent(&expected, &edited);
    let rebuilt = edited.rebuild().unwrap();
    let actual = &rebuilt.parts()[0].single_body().unwrap().solid;
    for solid in [expected.kernel(), actual] {
        let bore = solid.choose_named(&FaceName::feature("bore")).unwrap();
        let ends = bore
            .triangles_on(solid)
            .unwrap()
            .iter()
            .flat_map(|&t| solid.triangle(t))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), p| {
                (low.min(p.z), high.max(p.z))
            });
        assert!(
            (ends.0 - 6.).abs() < 1e-3 && (ends.1 - 9.).abs() < 1e-3,
            "{ends:?}"
        );
    }
}

#[test]
fn blind_drills_require_a_traceable_mouth() {
    let solved = constrained(20., false);
    let blind = solved
        .drill(Drill::blind(at(17., 6., 2.), -Direction::X, mm(1.), mm(3.)))
        .unwrap();
    refused(&blind, "entry plane");
    let stock = plate();
    let top = stock
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    let raised = stock
        .boss(top, &Loop::circle(mm(3.)).unwrap().drawing(), mm(4.))
        .unwrap();
    let beside = raised
        .drill(Drill::blind(at(8., 0., 5.), -Direction::Z, mm(1.), mm(3.)))
        .unwrap();
    refused(&beside, "blind drill mouth");
}

#[test]
fn compound_tools_keep_inner_features() {
    let stock = plate();
    let tool = Solid::block(mm(8.), mm(8.), mm(14.), Point3::ORIGIN)
        .unwrap()
        .named("cutout")
        .unwrap();
    let tool = tool
        .drill(Drill::through(Point3::ORIGIN, -Direction::Z, mm(1.)))
        .unwrap()
        .with_new_faces_named("core", &tool)
        .unwrap();
    let result = stock.cut(&tool).unwrap();
    let model = capture(&result);
    let body = model.parts()[0].single_body().unwrap();
    assert!(matches!(
        body.then[0].work,
        Work::Boolean {
            tool: Operand::Construction(_),
            ..
        }
    ));
    assert_eq!(body.members().len(), 4);
    let rebuilt = model.rebuild().unwrap();
    assert!((rebuilt.parts()[0].volume() - result.volume().in_mm3()).abs() < 1e-2);
}

#[test]
fn imported_stock_stays_fixed_and_never_becomes_a_tool() {
    let raw = Solid::block(mm(8.), mm(8.), mm(12.), Point3::ORIGIN)
        .unwrap()
        .named("step_1")
        .unwrap();
    let stock = Solid::imported(raw.kernel().clone())
        .named("blank")
        .unwrap();
    let first = capture(&stock);
    equivalent(&stock, &first);
    assert_eq!(
        first.parts()[0].single_body().unwrap().first.origin(),
        Origin::Imported
    );
    let made = stock
        .drill(Drill::through(Point3::ORIGIN, -Direction::Z, mm(2.)))
        .unwrap()
        .with_new_faces_named("hole", &stock)
        .unwrap();
    let model = capture(&made);
    equivalent(&made, &model);
    assert!(matches!(
        model.parts()[0].single_body().unwrap().first.work,
        FirstWork::Imported(_)
    ));
    assert!(matches!(
        model.parts()[0].single_body().unwrap().then[0].work,
        Work::Pocket { .. }
    ));
    let unnamed = Solid::imported(raw.kernel().clone());
    assert_ne!(
        capture(&unnamed).parts()[0]
            .single_body()
            .unwrap()
            .first
            .name
            .as_str(),
        "step_1"
    );
    refused(&plate().cut(&stock).unwrap(), "imported");
}

#[track_caller]
fn refused(solid: &Solid, reason: &str) {
    let error = solid.to_parametric(&name()).unwrap_err();
    let [loss] = error.transfers() else {
        panic!("expected one explicit loss: {error}")
    };
    assert_eq!(loss.origin, Origin::Authored);
    assert_eq!(loss.outcome, Outcome::Unsupported);
    assert!(loss.why.contains(reason), "{}", loss.why);
}

#[test]
fn named_edges_merge_and_geometric_selections_cannot_claim_names() {
    let stock = plate();
    let face = FaceName::feature("plate");
    let front = stock.named_edges(&face.end(), &face.side(0, 4)).unwrap();
    let back = stock.named_edges(&face.end(), &face.side(2, 4)).unwrap();
    let pair = front.and(&back).unwrap();
    let dressed = stock
        .fillet(&pair, mm(1.))
        .unwrap()
        .with_new_faces_named("round", &stock)
        .unwrap();
    let model = capture(&dressed);
    equivalent(&dressed, &model);
    assert!(
        matches!(&model.parts()[0].single_body().unwrap().then[0].work, Work::Round { edges, .. } if edges.len() == 2)
    );
    let geometric = stock.find_edges(&edges().convex()).unwrap();
    let filtered = capture(&stock.fillet(&geometric, mm(1.)).unwrap());
    assert!(matches!(
        filtered.parts()[0].single_body().unwrap().then[0]
            .work
            .advanced(),
        Some(feruscad_files::parametric::PlannedAdvancedOp::RoundFiltered { .. })
    ));
    refused(
        &stock
            .chamfer(&front.and(&geometric).unwrap(), mm(1.))
            .unwrap(),
        "EdgeName",
    );
    assert!(
        pair.and(&dressed.find_edges(&edges().convex()).unwrap())
            .is_err()
    );
}

#[test]
fn unsupported_authored_operations_and_face_frames_are_explicit_losses() {
    let stock = plate();
    let top = stock.find_faces(&faces().facing(Direction::Z)).unwrap();
    refused(&stock.push_faces(top, mm(1.)).unwrap(), "FaceName");
    let drawing = Loop::circle(mm(2.)).unwrap().drawing();
    let sections = [
        (drawing.clone(), Plane::ground()),
        (drawing.clone(), Plane::level(mm(5.)).unwrap()),
    ];
    refused(
        &Solid::loft(
            &sections,
            &LoftOptions {
                end_point: Some(at(0., 0., 9.)),
                ..Default::default()
            },
        )
        .unwrap(),
        "loft",
    );
    refused(&drawing.extrude(mm(-4.)).unwrap(), "caps");
    let geometric = stock.find_faces(&faces().facing(Direction::Z)).unwrap();
    refused(
        &stock.boss(geometric, &drawing, mm(2.)).unwrap(),
        "FaceName",
    );
    let shifted = stock.moved(at(3., 2., 0.)).unwrap();
    let top = shifted
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    refused(&shifted.pocket(top, &drawing, mm(2.)).unwrap(), "frame");
}

#[test]
fn explicit_names_map_consistently_and_aliases_report_losses() {
    let stock = Solid::block(mm(20.), mm(20.), mm(8.), Point3::ORIGIN)
        .unwrap()
        .named("top-plate")
        .unwrap();
    let top = stock
        .named_faces(&FaceName::feature("top-plate").end())
        .unwrap();
    let made = stock
        .boss(&top, &Loop::circle(mm(2.)).unwrap().drawing(), mm(2.))
        .unwrap();
    let model = capture(&made);
    assert_eq!(
        model.parts()[0].single_body().unwrap().first.name.as_str(),
        "top_plate"
    );
    assert!(
        matches!(&model.parts()[0].single_body().unwrap().then[0].work, Work::Pad {on: Support::Face(f), ..} if *f == FaceName::feature("top_plate").end())
    );
    assert!((model.rebuild().unwrap().parts()[0].volume() - made.volume().in_mm3()).abs() < 1e-2);
    let alias = stock.with_faces_named("cap", &top).unwrap();
    let partial = alias
        .to_parametric(&name())
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert!(!partial.omissions().is_empty());
    assert_eq!(partial.omissions()[0].outcome, Outcome::Unsupported);
    let conflict = stock.named("top_plate").unwrap();
    assert!(matches!(
        conflict.to_parametric(&name()),
        Err(ParametricError::KeyCollision(_))
    ));
}

#[track_caller]
fn replay_dimension(build: impl Fn(f64) -> Solid, label: &str, from: f64, to: f64) {
    let original = build(from);
    let model = capture(&original);
    equivalent(&original, &model);
    let mut drivers = model
        .parameters()
        .formulas()
        .iter()
        .filter(|(key, value)| key.as_str().ends_with(label) && *value == Formula::mm(from));
    let (key, _) = drivers.next().unwrap();
    assert!(drivers.next().is_none(), "ambiguous dimension {label}");
    let edited = model.with_parameter(key, Formula::mm(to)).unwrap();
    let expected = build(to);
    assert!((expected.volume().in_mm3() - original.volume().in_mm3()).abs() > 0.1);
    equivalent(&expected, &edited);
}

fn bored(stock: &Solid, at: Point3, direction: Direction) -> Solid {
    stock
        .drill(Drill::through(at, direction, mm(2.)))
        .unwrap()
        .with_new_faces_named("bore", stock)
        .unwrap()
}

#[test]
fn through_drills_follow_boss_and_boolean_stock_edits() {
    replay_dimension(
        |height| {
            let stock = plate();
            let top = stock
                .named_faces(&FaceName::feature("plate").end())
                .unwrap();
            let pad = Loop::circle(mm(6.)).unwrap().drawing();
            let raised = stock
                .boss(top, &pad, mm(height))
                .unwrap()
                .with_new_faces_named("boss", &stock)
                .unwrap();
            bored(&raised, Point3::ORIGIN, -Direction::Z)
        },
        "_height",
        4.,
        10.,
    );
    replay_dimension(
        |height| {
            let stock = Solid::block(mm(30.), mm(20.), mm(height), Point3::ORIGIN)
                .unwrap()
                .named("plate")
                .unwrap();
            let notch = Solid::block(mm(6.), mm(6.), mm(30.), at(14., 9., 0.))
                .unwrap()
                .named("notch")
                .unwrap();
            bored(&stock.cut(&notch).unwrap(), Point3::ORIGIN, -Direction::Z)
        },
        "_height",
        10.,
        20.,
    );
    replay_dimension(
        |height| {
            let post = Solid::cylinder(mm(6.), mm(height), Point3::ORIGIN)
                .unwrap()
                .named("post")
                .unwrap();
            bored(&plate().join(&post).unwrap(), Point3::ORIGIN, -Direction::Z)
        },
        "_height",
        9.,
        15.,
    );
}

#[test]
fn sideways_drills_follow_profile_dimensions_or_report_the_missing_bound() {
    replay_dimension(
        |width| {
            let block = Loop::rectangle(mm(width), mm(10.))
                .unwrap()
                .extrude(mm(10.))
                .unwrap()
                .named("block")
                .unwrap();
            bored(&block, at(0., 0., 5.), -Direction::X)
        },
        "_width",
        10.,
        20.,
    );
    let solved = constrained(20., false);
    let drill = solved
        .drill(Drill::through(at(0., 6., 2.), -Direction::X, mm(1.)))
        .unwrap();
    refused(&drill, "entry plane");
}

#[test]
fn dropped_aliases_never_name_whole_features_or_break_later_rebuilds() {
    let bare = Solid::block(mm(20.), mm(20.), mm(10.), Point3::ORIGIN).unwrap();
    let top = bare.find_faces(&faces().facing(Direction::Z)).unwrap();
    let plate = plate();
    let named = plate
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    let pad = Loop::circle(mm(2.)).unwrap().drawing();
    for (stock, alias, kept) in [
        (
            bare.with_faces_named("cap", &top).unwrap(),
            FaceName::feature("cap"),
            "step_1",
        ),
        (
            plate.with_faces_named("cap", &named).unwrap(),
            FaceName::feature("cap"),
            "plate",
        ),
        (
            plate.painted().with_tag(&named, "lid").unwrap().solid(),
            FaceName::feature("lid"),
            "plate",
        ),
        (
            plate.named("outer").unwrap(),
            FaceName::feature("outer").end(),
            "plate",
        ),
    ] {
        let partial = stock
            .to_parametric(&name())
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert_eq!(partial.omissions().len(), 1);
        assert!(partial.omissions()[0].why.contains(alias.feature_name()));
        let model = partial.into_partial_model();
        assert_eq!(
            model.parts()[0].single_body().unwrap().first.name.as_str(),
            kept
        );
        let rebuilt = model.rebuild().unwrap();
        let solid = &rebuilt.parts()[0].single_body().unwrap().solid;
        assert_eq!(
            solid
                .face_names()
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<&str>>(),
            [kept]
        );
        let chosen = stock.named_faces(&alias).unwrap();
        let raised = stock.boss(chosen, &pad, mm(2.)).unwrap();
        refused(&raised, "omitted face alias");
    }
}

#[test]
fn centered_curved_and_drilled_faces_keep_sketches_after_edits() {
    let plate = bored(&plate(), Point3::ORIGIN, -Direction::Z);
    let cylinder = Solid::cylinder(mm(10.), mm(10.), Point3::ORIGIN)
        .unwrap()
        .named("cyl")
        .unwrap();
    let disc = Loop::circle(mm(10.))
        .unwrap()
        .extrude(mm(5.))
        .unwrap()
        .named("disc")
        .unwrap();
    let drawing = Loop::circle(mm(1.5))
        .unwrap()
        .drawing()
        .moved(xy(5., 0.))
        .unwrap();
    for (stock, owner) in [(cylinder, "cyl"), (disc, "disc"), (plate, "plate")] {
        let top = stock.named_faces(&FaceName::feature(owner).end()).unwrap();
        replay_dimension(
            |height| {
                stock
                    .boss(&top, &drawing, mm(height))
                    .unwrap()
                    .with_new_faces_named("boss", &stock)
                    .unwrap()
            },
            "_height",
            1.,
            3.,
        );
        replay_dimension(
            |depth| {
                stock
                    .pocket(&top, &drawing, mm(depth))
                    .unwrap()
                    .with_new_faces_named("pocket", &stock)
                    .unwrap()
            },
            "_depth",
            1.,
            3.,
        );
    }
}

fn refuse_compound_mouth(stock: Solid, z: f64) {
    let drilled = stock
        .drill(Drill::blind(at(0., 0., z), -Direction::Z, mm(1.), mm(3.)))
        .unwrap();
    refused(&drilled, "blind drill mouth");
}

#[test]
fn blind_mouth_is_not_the_maximum_of_joined_tools() {
    let neighbor = Solid::block(mm(8.), mm(10.), mm(10.), at(16., 0., 0.)).unwrap();
    refuse_compound_mouth(plate().join(&neighbor).unwrap(), 5.);
}

#[test]
fn blind_mouth_is_not_the_uncut_stock_of_an_intersection() {
    let limit = Solid::block(mm(10.), mm(10.), mm(12.), Point3::ORIGIN).unwrap();
    refuse_compound_mouth(plate().common(&limit).unwrap(), 5.);
}

#[test]
fn blind_mouth_is_not_the_uncut_stock_of_a_difference() {
    let notch = Solid::block(mm(6.), mm(6.), mm(12.), at(14., 9., 0.)).unwrap();
    refuse_compound_mouth(plate().cut(&notch).unwrap(), 5.);
}

#[test]
fn blind_mouth_is_not_the_sum_of_boss_heights() {
    let stock = plate();
    let top = stock
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    let center = Loop::circle(mm(3.)).unwrap().drawing();
    let raised = stock.boss(top, &center, mm(4.)).unwrap();
    refuse_compound_mouth(raised.clone(), 9.);
    let surround = Loop::circle(mm(8.))
        .unwrap()
        .with_holes(&[Loop::circle(mm(6.)).unwrap()])
        .unwrap();
    let exposed = raised
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    refuse_compound_mouth(raised.boss(exposed, &surround, mm(2.)).unwrap(), 9.);
}

#[test]
fn a_painted_alias_shadows_an_earlier_feature_only_after_tagging() {
    let boss = Solid::block(mm(8.), mm(8.), mm(6.), at(0., 0., 6.))
        .unwrap()
        .named("boss")
        .unwrap();
    let plate_name = FaceName::feature("plate");
    let boss_name = FaceName::feature("boss");
    let joined = plate().join(&boss).unwrap();
    let tagged = |solid: &Solid| {
        let top = solid.named_faces(&boss_name.end()).unwrap();
        solid.painted().with_tag(top, "plate").unwrap().solid()
    };
    let original = joined
        .named_edges(&plate_name.end(), &plate_name.side(0, 4))
        .unwrap();
    let first = tagged(&joined.fillet(&original, mm(1.)).unwrap());
    let partial = first
        .to_parametric(&name())
        .unwrap()
        .into_complete()
        .unwrap_err();
    assert_eq!(partial.omissions().len(), 1);
    let rebuilt = partial.into_partial_model().rebuild().unwrap();
    assert!((rebuilt.parts()[0].volume() - first.volume().in_mm3()).abs() < 1e-2);
    let later = tagged(&joined);
    let edges = later
        .named_edges(&plate_name, &boss_name.side(0, 4))
        .unwrap();
    refused(&later.fillet(&edges, mm(1.)).unwrap(), "omitted face alias");
}

#[test]
fn omitted_whole_and_new_face_aliases_do_not_need_valid_keys() {
    let blank = plate();
    let drill = |base: &Solid, x| {
        base.drill(Drill::through(at(x, 0., 0.), -Direction::Z, mm(1.)))
            .unwrap()
    };
    let pair = drill(&drill(&blank, -4.), 4.);
    for aliased in [
        pair.named("whole plate").unwrap(),
        pair.with_new_faces_named("both holes", &blank).unwrap(),
    ] {
        let partial = aliased
            .to_parametric(&name())
            .unwrap()
            .into_complete()
            .unwrap_err();
        assert_eq!(partial.omissions().len(), 1);
        assert_eq!(partial.omissions()[0].outcome, Outcome::Unsupported);
        let rebuilt = partial.into_partial_model().rebuild().unwrap();
        assert!((rebuilt.parts()[0].volume() - pair.volume().in_mm3()).abs() < 1e-2);
    }
}

#[test]
fn joining_one_solid_keeps_its_stock_recipe() {
    let blank = Solid::block(mm(30.), mm(20.), mm(10.), Point3::ORIGIN).unwrap();
    let joined = Solid::join_all(&[blank]).unwrap().named("plate").unwrap();
    equivalent(&plate(), &capture(&joined));
}

#[test]
fn unsupported_steps_report_the_original_triangle_count() {
    let sphere = Solid::sphere(mm(5.), Point3::ORIGIN).unwrap();
    let mirrored = sphere
        .moved(feruscad::Move::mirror(Plane::ground()))
        .unwrap();
    let hint = format!(
        "has no editable construction ({} triangles)",
        mirrored.kernel().triangle_count()
    );
    refused(&mirrored.moved(at(1., 0., 0.)).unwrap(), &hint);

    let implicit = feruscad::Implicit::sphere(mm(5.))
        .unwrap()
        .to_solid(feruscad::Sampling::across(12).unwrap())
        .unwrap();
    let hint = "only edits of its faces and features can follow a free-form solid";
    refused(&implicit.moved(at(1., 0., 0.)).unwrap(), hint);
}
