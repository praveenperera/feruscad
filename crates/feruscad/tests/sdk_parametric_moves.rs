//! Moves of finished solids and turns for the bed as models: an edit has to give what the program gives
//! when it builds everything anew with the same sizes

use feruscad::{
    Angle, Assembly, Axis, Body, Design, Dim, DimPoint3, Direction, Drill, Exceptions, FaceName,
    FaultCode, Formula, Key, Length, Loop, Mate, Move, Name, ParamScope, ParametricCapture,
    ParametricError, ParametricModel, Part, Plane, Point3, Printer, Requirement, Result,
    ScopeError, Seat, Solid, Status, Subject, Verdict, Volume, degrees, mm,
};
use feruscad_files::parametric::{Depth, PlannedTransform, RebuiltPart, Work};
use feruscad_kernel as kernel;

const ZERO: Length = Length::ZERO;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn face(feature: &str) -> FaceName {
    FaceName::feature(feature)
}

fn sample() -> Name {
    Name::new("sample").unwrap()
}

fn complete(capture: ParametricCapture) -> ParametricModel {
    match capture {
        ParametricCapture::Complete(model) => model,
        ParametricCapture::Partial(partial) => panic!("lost {:#?}", partial.omissions()),
    }
}

fn capture(solid: &Solid, scope: &ParamScope) -> ParametricModel {
    complete(solid.to_parametric_in(&sample(), scope).unwrap())
}

/// The model with other numbers for its parameters, each in the unit that it has
fn edited(model: &ParametricModel, sizes: &[(&str, f64)]) -> ParametricModel {
    sizes.iter().fold(model.clone(), |model, &(name, size)| {
        let mut amount = model.parameters().value(&key(name)).unwrap();
        amount.value = size;
        model
            .with_parameter(&key(name), Formula::fixed(amount))
            .unwrap()
    })
}

fn only(model: &ParametricModel) -> RebuiltPart {
    let rebuilt = model.rebuild().unwrap();
    let [part] = rebuilt.parts() else {
        panic!("expected one part")
    };
    part.clone()
}

/// The two solids fill the same room, and each of these faces lies on the same surface in both
#[track_caller]
fn same(own: &kernel::Solid, fresh: &Solid, faces: &[FaceName]) {
    let fresh = fresh.kernel();
    let (bounds, wanted) = (own.bounds(), fresh.bounds());
    assert!(
        bounds.low.distance_to(wanted.low) < 1e-6 && bounds.high.distance_to(wanted.high) < 1e-6,
        "{bounds:?} instead of {wanted:?}"
    );
    let volume = fresh.volume();
    assert!(
        (own.volume() - volume).abs() < 1e-6 * volume,
        "{} instead of {volume}",
        own.volume()
    );
    assert!(own.centroid().distance_to(fresh.centroid()) < 1e-6);
    let excess = |left: &kernel::Solid, right: &kernel::Solid| match left.cut(right) {
        Ok(rest) => rest.volume(),
        Err(error) => {
            assert_eq!(error.kind, kernel::ShapeErrorKind::Nothing);
            0.0
        }
    };
    let apart = excess(own, fresh) + excess(fresh, own);
    assert!(apart < 1e-5 * volume, "{apart} mm3 apart");
    for name in faces {
        let [own, wanted] = [own, fresh].map(|solid| solid.named_surface(name).unwrap());
        assert!(own.is_flush_with(wanted), "{name}: {own:?}, {wanted:?}");
    }
}

/// An edit of the model gives what a fresh build gives, for all of these sizes
///
/// The first sizes are those that the model is captured with
#[track_caller]
fn follows<const N: usize>(
    make: impl Fn([f64; N]) -> (Solid, ParamScope),
    names: [&str; N],
    cases: &[[f64; N]],
    faces: &[FaceName],
) -> ParametricModel {
    let (solid, scope) = make(cases[0]);
    let model = capture(&solid, &scope);
    for sizes in cases {
        let wanted: Vec<_> = names.into_iter().zip(*sizes).collect();
        let own = edited(&model, &wanted);
        let fresh = make(*sizes).0;
        let rebuilt = own.rebuild().unwrap();
        assert!(
            rebuilt
                .model()
                .requirements()
                .all(|(_, status)| *status == Status::Measured),
            "{sizes:?}"
        );
        let body = rebuilt.parts()[0].single_body().unwrap();
        same(&body.solid, &fresh, faces);
    }
    model
}

#[track_caller]
fn refused(solid: &Solid, scope: &ParamScope, reason: &str) {
    match solid.to_parametric_in(&sample(), scope) {
        Err(ParametricError::Unrepresentable {
            reason: own,
            transfers,
        }) => {
            assert!(own.contains(reason), "{own}");
            assert_eq!(transfers.len(), 1);
        }
        Err(other) => panic!("expected a refusal about {reason}, not {other}"),
        Ok(_) => panic!("expected a refusal about {reason}, not a model"),
    }
}

fn length(scope: &mut ParamScope, name: &str, value: f64) -> Dim<Length> {
    let range = mm(-100.0)..=mm(100.0);
    scope.declare(name, mm(value), range).unwrap().into()
}

fn angle(scope: &mut ParamScope, name: &str, value: f64) -> Dim<Angle> {
    let range = degrees(-360.0)..=degrees(360.0);
    scope.declare(name, degrees(value), range).unwrap().into()
}

fn plate(width: impl Into<Dim<Length>>, height: impl Into<Dim<Length>>) -> Solid {
    Solid::block_dim(width, mm(20.0), height, (ZERO, ZERO, ZERO))
        .unwrap()
        .named("plate")
        .unwrap()
}

/// A plate that has no symmetry left after a hole, a round edge, a chamfer and a post
fn lopsided(width: &Dim<Length>) -> Solid {
    let blank = plate(width, mm(6.0));
    let side = |n| face("plate").side(n, 4);
    let bored = blank
        .drill(Drill::through(at(5.0, 3.0, 3.0), -Direction::Z, mm(2.0)))
        .unwrap()
        .with_new_faces_named("bore", &blank)
        .unwrap();
    let edge = bored.named_edges(&side(0), &side(1)).unwrap();
    let rounded = bored
        .fillet(&edge, mm(3.0))
        .unwrap()
        .with_new_faces_named("round", &bored)
        .unwrap();
    let edge = rounded.named_edges(&face("plate").end(), &side(3)).unwrap();
    let beveled = rounded
        .chamfer(&edge, mm(1.0))
        .unwrap()
        .with_new_faces_named("bevel", &rounded)
        .unwrap();
    let post = Solid::cylinder(mm(2.5), mm(9.0), at(-6.0, -4.0, 0.0)).unwrap();
    beveled.join(&post.named("post").unwrap()).unwrap()
}

fn lopsided_faces() -> Vec<FaceName> {
    vec![
        face("plate").start(),
        face("plate").side(0, 4),
        face("plate").side(2, 4),
        face("bore"),
        face("round"),
        face("bevel"),
        face("post").end(),
    ]
}

#[test]
fn a_finished_solid_follows_its_lengths_and_angles() {
    let make = |[width, x, z, lean, spin]: [f64; 5]| {
        let mut scope = ParamScope::new();
        let width = length(&mut scope, "width", width);
        let (x, z) = (length(&mut scope, "x", x), length(&mut scope, "z", z));
        let lean = angle(&mut scope, "lean", lean);
        let spin = angle(&mut scope, "spin", spin);
        let solid = lopsided(&width)
            .turned_dim(&lean, Direction::X)
            .unwrap()
            .moved_dim((&x, mm(2.0), &z + &width / 4.0))
            .unwrap()
            .turned_dim(&spin * 2.0, -Direction::Y)
            .unwrap();
        (solid, scope)
    };
    let model = follows(
        make,
        ["width", "x", "z", "lean", "spin"],
        &[
            [30.0, 4.0, 1.0, 20.0, 15.0],
            [44.0, 4.0, 1.0, 20.0, 15.0],
            [30.0, -9.0, 25.0, 20.0, 15.0],
            [30.0, 4.0, 1.0, -90.0, 15.0],
            [26.0, 0.0, 0.0, 0.0, 0.0],
            [40.0, 7.5, -3.0, 180.0, -77.5],
        ],
        &lopsided_faces(),
    );
    let body = model.parts()[0].single_body().unwrap();
    let moves = body
        .then
        .iter()
        .filter(|own| matches!(own.work, Work::Move(_)));
    assert_eq!(moves.count(), 3);
    let affected = model.affected_by(&key("spin")).unwrap().features;
    let last = &body.then.last().unwrap().name;
    assert_eq!(affected.len(), 1);
    assert_eq!(&affected.first().unwrap().2, last);
}

#[test]
fn a_literal_shift_has_a_parameter_for_each_length() {
    let bored = lopsided(&mm(30.0).into());
    let model = capture(
        &bored.moved(at(3.0, 0.0, -7.0)).unwrap(),
        &ParamScope::new(),
    );
    let find = |tail: &str| {
        let mut all = model.parameters().formulas().iter();
        all.find(|(name, _)| name.as_str().ends_with(tail))
            .map(|(name, _)| name.to_string())
    };
    assert_eq!(find("_move_y"), None);
    let (x, z) = (find("_move_x").unwrap(), find("_move_z").unwrap());
    let own = only(&edited(&model, &[(&x, -11.0), (&z, 2.5)]));
    let fresh = bored.moved(at(-11.0, 0.0, 2.5)).unwrap();
    let solid = &own.single_body().unwrap().solid;
    same(solid, &fresh, &lopsided_faces());
}

#[test]
fn a_turn_goes_around_any_line() {
    let axes = [
        Axis::from(-Direction::Z),
        Axis {
            through: at(7.0, -3.0, 11.0),
            direction: Direction::Y,
        },
        Axis {
            through: at(-20.0, 5.0, 2.0),
            direction: Direction::toward(at(1.0, -2.0, 0.5)).unwrap(),
        },
    ];
    for around in axes {
        let make = |[turn]: [f64; 1]| {
            let mut scope = ParamScope::new();
            let turn = angle(&mut scope, "turn", turn);
            let solid = lopsided(&mm(30.0).into());
            (solid.turned_dim(turn, around).unwrap(), scope)
        };
        let cases = [33.0, 0.0, 90.0, -145.0, 360.0].map(|own| [own]);
        follows(make, ["turn"], &cases, &lopsided_faces());

        let solid = lopsided(&mm(30.0).into());
        let named = solid.turned_dim(degrees(33.0), around).unwrap();
        let plain = solid.moved(Move::turn(degrees(33.0), around)).unwrap();
        assert_eq!(named.mesh_points(), plain.mesh_points());
    }
}

trait MeshPoints {
    fn mesh_points(&self) -> Vec<kernel::V3>;
}

impl MeshPoints for Solid {
    fn mesh_points(&self) -> Vec<kernel::V3> {
        self.kernel().points().as_slice().to_vec()
    }
}

fn composed() -> Vec<Move> {
    let diagonal = Axis {
        through: at(3.0, 4.0, -5.0),
        direction: Direction::toward(at(1.0, 1.0, 1.0)).unwrap(),
    };
    let quarter = Move::turn(degrees(90.0), Direction::Y);
    vec![
        Move::NONE,
        Move::turn(degrees(360.0), Direction::X),
        Move::turn(degrees(90.0), Direction::X),
        Move::turn(degrees(-37.0), Direction::Z),
        Move::shift(at(5.0, 0.0, -2.0)).then(Move::turn(degrees(120.0), Direction::Y)),
        Move::turn(degrees(120.0), diagonal),
        Move::turn(degrees(12.5), diagonal).then(at(100.0, -60.0, 0.25)),
        Move::turn(degrees(25.0), Direction::X)
            .then(quarter)
            .then(Move::turn(degrees(-160.0), Direction::Z))
            .then(at(1.0, 2.0, 3.0)),
        Move::turn(degrees(10.0), Direction::X).then(Move::turn(degrees(89.9999999), Direction::Y)),
    ]
}

#[test]
fn moves_of_numbers_stay_where_they_are_while_sizes_change() {
    for by in composed() {
        let make = |[width]: [f64; 1]| {
            let mut scope = ParamScope::new();
            let width = length(&mut scope, "width", width);
            (lopsided(&width).moved(by).unwrap(), scope)
        };
        follows(make, ["width"], &[[30.0], [47.0]], &lopsided_faces());
        // stock alone needs no other step to turn
        let make = |[width]: [f64; 1]| {
            let mut scope = ParamScope::new();
            let width = length(&mut scope, "width", width);
            let raised = plate(&width, mm(6.0)).moved(at(0.0, 0.0, 3.0)).unwrap();
            (raised.moved(by).unwrap(), scope)
        };
        let faces = [face("plate").start(), face("plate").side(1, 4)];
        follows(make, ["width"], &[[30.0], [47.0]], &faces);
    }
}

#[test]
fn a_name_given_after_a_turn_is_that_of_the_stock() {
    let make = |[turn, width]: [f64; 2]| {
        let mut scope = ParamScope::new();
        let turn = angle(&mut scope, "turn", turn);
        let width = length(&mut scope, "width", width);
        let stock = Solid::block_dim(&width, mm(8.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
        let turned = stock.turned_dim(&turn, Direction::X).unwrap();
        let named = turned.moved((ZERO, mm(3.0), ZERO)).unwrap();
        let named = named.named("late").unwrap();
        let side = |n| face("late").side(n, 4);
        let edge = named.named_edges(&side(1), &side(2)).unwrap();
        (named.fillet(&edge, mm(1.0)).unwrap(), scope)
    };
    let faces = [face("late").start(), face("late").side(1, 4)];
    let cases = [[30.0, 12.0], [75.0, 12.0], [-10.0, 20.0]];
    let model = follows(make, ["turn", "width"], &cases, &faces);
    let body = model.parts()[0].single_body().unwrap();
    assert_eq!(body.first.name.as_str(), "late");
}

#[test]
fn moved_solids_join_cut_and_share_like_fresh_ones() {
    type Operation = fn(&Solid, &Solid) -> Result<Solid>;
    let operations: [Operation; 3] = [Solid::join, Solid::cut, Solid::common];
    for operation in operations {
        let make = |[turn, x, radius]: [f64; 3]| {
            let mut scope = ParamScope::new();
            let turn = angle(&mut scope, "turn", turn);
            let x = length(&mut scope, "x", x);
            let radius = length(&mut scope, "radius", radius);
            let base = lopsided(&mm(30.0).into())
                .moved_dim((&x, ZERO, ZERO))
                .unwrap();
            let rod = Solid::cylinder_dim(&radius, mm(30.0), (ZERO, ZERO, mm(-15.0))).unwrap();
            let collar = Solid::cylinder_dim(&radius + mm(2.0), mm(4.0), (ZERO, ZERO, ZERO));
            // a tool that turns as stock, and one that turns as several solids
            let stock = rod.named("rod").unwrap();
            let stock = stock.turned_dim(&turn, Direction::X).unwrap();
            let several = rod.join(&collar.unwrap()).unwrap();
            let several = several
                .turned_dim(-&turn, Direction::Y)
                .unwrap()
                .moved_dim((&x - mm(2.0), mm(1.0), ZERO))
                .unwrap();
            let once = operation(&base, &stock).unwrap();
            (operation(&once, &several).unwrap(), scope)
        };
        follows(
            make,
            ["turn", "x", "radius"],
            &[
                [20.0, 1.0, 3.0],
                [35.0, 1.0, 3.0],
                [20.0, -2.0, 3.0],
                [-15.0, 2.5, 3.6],
            ],
            &[face("rod").side(0, 1)],
        );
    }
}

#[test]
fn imported_stock_moves_and_takes_work_afterwards() {
    let stock = plate(mm(30.0), mm(6.0));
    let make = |[x, turn]: [f64; 2]| {
        let mut scope = ParamScope::new();
        let x = length(&mut scope, "x", x);
        let turn = angle(&mut scope, "turn", turn);
        let bought = Solid::imported(stock.kernel().clone())
            .turned_dim(&turn, Direction::X)
            .unwrap()
            .moved_dim((&x, ZERO, ZERO))
            .unwrap();
        let hole = Drill::through(Point3::ORIGIN, -Direction::Z, mm(2.0));
        let bored = bought.drill(hole).unwrap();
        (bored.with_new_faces_named("bore", &bought).unwrap(), scope)
    };
    let cases = [[4.0, 10.0], [-9.0, 10.0], [0.0, 45.0]];
    follows(
        make,
        ["x", "turn"],
        &cases,
        &[face("plate").end(), face("bore")],
    );
}

#[test]
fn holes_after_a_move_go_where_the_program_drills_them() {
    // the join has its own height, so where the stock begins says nothing about the hole
    let build = |[lift, turn, depth, through]: [f64; 4]| {
        let mut scope = ParamScope::new();
        let lift = length(&mut scope, "lift", lift);
        let turn = angle(&mut scope, "turn", turn);
        let depth = length(&mut scope, "depth", depth);
        let through = length(&mut scope, "through", through);
        let moved = lopsided(&mm(30.0).into())
            .turned_dim(&turn, Direction::Y)
            .unwrap()
            .moved_dim((ZERO, ZERO, &lift))
            .unwrap();
        let mouth: DimPoint3 = (mm(-6.0), mm(-4.0), &lift + mm(9.0)).into();
        let blind = Drill::blind_dim(mouth, -Direction::Z, mm(1.0), &depth);
        let once = match moved.drill_dim(blind) {
            Ok(once) => once,
            Err(fault) => return (Err(fault), scope),
        };
        let once = once.with_new_faces_named("blind", &moved).unwrap();
        let hole = Drill::through_dim((&through, ZERO, ZERO), Direction::Y, mm(1.2));
        let twice = once.drill_dim(hole).unwrap();
        (twice.with_new_faces_named("cross", &once), scope)
    };
    let make = |sizes| {
        let (solid, scope) = build(sizes);
        (solid.unwrap(), scope)
    };
    let model = follows(
        make,
        ["lift", "turn", "depth", "through"],
        &[
            [0.5, 0.0, 5.0, 8.0],
            [1.5, 0.0, 5.0, 8.0],
            [0.5, -8.0, 7.0, 4.0],
            [-1.0, -5.0, 4.0, 9.5],
        ],
        &[face("cross")],
    );
    let body = model.parts()[0].single_body().unwrap();
    let drilled = body.then.iter().filter(|own| {
        matches!(
            own.work,
            Work::Pocket {
                depth: Depth::Drill { .. },
                ..
            }
        )
    });
    assert_eq!(drilled.count(), 2);

    // the turn lifts the top above the mouth, which neither of the two drills
    let (fresh, _) = build([0.5, 8.0, 5.0, 8.0]);
    assert_eq!(fresh.unwrap_err().code, FaultCode::Blocked);
    let error = edited(&model, &[("turn", 8.0)]).rebuild().unwrap_err();
    assert!(error.to_string().contains("blind"), "{error}");
}

#[test]
fn punches_and_named_edges_follow_a_turned_solid() {
    let make = |[turn, lift, size]: [f64; 3]| {
        let mut scope = ParamScope::new();
        let turn = angle(&mut scope, "turn", turn);
        let lift = length(&mut scope, "lift", lift);
        let size = length(&mut scope, "size", size);
        let moved = lopsided(&mm(30.0).into())
            .turned_dim(&turn, Direction::Z)
            .unwrap()
            .moved_dim((ZERO, ZERO, &lift))
            .unwrap();
        let side = |n| face("plate").side(n, 4);
        let edge = moved.named_edges(&side(2), &side(3)).unwrap();
        let dressed = moved.chamfer_dim(&edge, &size).unwrap();
        let slot = Loop::rectangle(mm(3.0), mm(5.0)).unwrap().drawing();
        let above = Plane::level(mm(40.0)).unwrap();
        let made = dressed
            .punch(&slot, above, &feruscad::PunchOptions::default())
            .unwrap();
        (made, scope)
    };
    let cases = [[15.0, 2.0, 1.0], [100.0, 2.0, 2.0], [-60.0, -8.0, 0.5]];
    let faces = [face("plate").side(2, 4), face("post").end()];
    follows(make, ["turn", "lift", "size"], &cases, &faces);
}

/// A boss of a shape without symmetry on the top of a plate, after some moves
fn topped(stock: &Solid, moves: impl Fn(&Solid) -> Solid) -> Solid {
    let moved = moves(stock);
    let top = moved.named_faces(&face("plate").end()).unwrap();
    let corners = [(-3.0, -2.0), (4.0, -1.0), (1.0, 3.0)].map(|(x, y)| (mm(x), mm(y)).into());
    let pad = Loop::polygon(&corners).unwrap().drawing();
    moved
        .boss(&top, &pad, mm(2.0))
        .unwrap()
        .with_new_faces_named("boss", &moved)
        .unwrap()
}

#[test]
fn a_sketch_stays_on_a_face_that_keeps_its_middle_and_its_way() {
    let make = |[width, height, lift, spin]: [f64; 4]| {
        let mut scope = ParamScope::new();
        let width = length(&mut scope, "width", width);
        let height = length(&mut scope, "height", height);
        let lift = length(&mut scope, "lift", lift);
        let spin = angle(&mut scope, "spin", spin);
        let solid = topped(&plate(&width, &height), |own| {
            own.turned_dim(&spin, Direction::Z)
                .unwrap()
                .moved_dim((ZERO, ZERO, &lift))
                .unwrap()
        });
        (solid, scope)
    };
    follows(
        make,
        ["width", "height", "lift", "spin"],
        &[
            [30.0, 6.0, 2.0, 10.0],
            [50.0, 6.0, 2.0, 10.0],
            [30.0, 11.0, -20.0, 10.0],
            [30.0, 6.0, 2.0, -100.0],
        ],
        &[face("plate").end(), face("boss")][..1],
    );

    // the face looks to the front or leans, and no edit turns it
    for by in [90.0, 30.0] {
        let make = |[width, height]: [f64; 2]| {
            let mut scope = ParamScope::new();
            let width = length(&mut scope, "width", width);
            let height = length(&mut scope, "height", height);
            let solid = topped(&plate(&width, &height), |own| {
                own.moved(Move::turn(degrees(by), Direction::X)).unwrap()
            });
            (solid, scope)
        };
        let cases = [[30.0, 6.0], [45.0, 6.0], [30.0, 13.0]];
        follows(make, ["width", "height"], &cases, &[face("plate").end()]);
    }
}

#[test]
fn a_fixed_shape_carries_its_face_along() {
    // no number of imported stock can change, so only its moves count
    let make = |[lift, spin]: [f64; 2]| {
        let mut scope = ParamScope::new();
        let lift = length(&mut scope, "lift", lift);
        let spin = angle(&mut scope, "spin", spin);
        let blank = plate(mm(30.0), mm(6.0));
        let bored = [-9.0, 9.0].into_iter().fold(blank, |own, x| {
            let hole = Drill::through(at(x, 0.0, 3.0), -Direction::Z, mm(2.0));
            own.drill(hole).unwrap()
        });
        let bought = Solid::imported(bored.kernel().clone());
        let solid = topped(&bought, |own| {
            own.moved_dim((ZERO, ZERO, &lift))
                .unwrap()
                .turned_dim(&spin, Direction::Z)
                .unwrap()
        });
        (solid, scope)
    };
    let cases = [[4.0, 5.0], [-12.0, 5.0], [4.0, 130.0]];
    follows(make, ["lift", "spin"], &cases, &[face("plate").end()]);
}

#[test]
fn a_sketch_on_a_face_that_an_edit_takes_elsewhere_is_refused() {
    const WHY: &str = "could move the middle of the face";
    let blank = plate(mm(30.0), mm(6.0));
    let bored = blank
        .drill(Drill::through(Point3::ORIGIN, -Direction::Z, mm(2.0)))
        .unwrap();

    // now the middle is at the origin of the sketch, and an edit would take it away
    let mut scope = ParamScope::new();
    let x = length(&mut scope, "x", 0.0);
    let beside = |own: &Solid| own.moved_dim((&x, ZERO, ZERO)).unwrap();
    refused(&topped(&bored, beside), &scope, WHY);

    let mut scope = ParamScope::new();
    let lean = angle(&mut scope, "lean", 90.0);
    let leans = |own: &Solid| own.turned_dim(&lean, Direction::X).unwrap();
    refused(&topped(&bored, leans), &scope, WHY);
    let off = Axis {
        through: at(1.0, 0.0, 0.0),
        direction: Direction::Z,
    };
    let mut scope = ParamScope::new();
    let spin = angle(&mut scope, "spin", 0.0);
    let swings = |own: &Solid| own.turned_dim(&spin, off).unwrap();
    refused(&topped(&bored, swings), &scope, WHY);

    // literals have parameters too
    let none = ParamScope::new();
    let there_and_back = |own: &Solid| {
        let there = own.moved(at(5.0, 0.0, 0.0)).unwrap();
        there.moved(at(-5.0, 0.0, 0.0)).unwrap()
    };
    refused(&topped(&bored, there_and_back), &none, WHY);
    let level = |own: &Solid| own.turned_dim(degrees(90.0), Direction::X).unwrap();
    refused(&topped(&bored, level), &none, WHY);
    let fixed = |own: &Solid| own.moved(Move::turn(degrees(90.0), Direction::X)).unwrap();
    capture(&topped(&bored, fixed), &none);
}

#[test]
fn a_tool_that_an_edit_turns_beside_the_middle_leaves_no_sketch() {
    let bar = |x: f64| {
        let bar = Solid::block(mm(4.0), mm(2.0), mm(20.0), at(x, 0.0, 0.0)).unwrap();
        bar.turned_dim(degrees(90.0), Direction::Z).unwrap()
    };
    let whole = |own: &Solid| own.clone();
    let blank = plate(mm(30.0), mm(6.0));
    let pair = blank.cut_all(&[bar(6.0), bar(-6.0)]).unwrap();
    let none = ParamScope::new();
    refused(
        &topped(&pair, whole),
        &none,
        "could move the middle of the face",
    );

    let middle = blank.cut(&bar(0.0)).unwrap();
    let solid = topped(&middle, whole);
    let model = capture(&solid, &none);
    let turn = model.parameters().formulas().iter();
    let turn = turn.map(|(name, _)| name.as_str());
    let turn = turn.into_iter().find(|name| name.ends_with("_angle"));
    let own = only(&edited(&model, &[(turn.unwrap(), 35.0)]));
    let bar = Solid::block(mm(4.0), mm(2.0), mm(20.0), Point3::ORIGIN).unwrap();
    let bar = bar.moved(Move::turn(degrees(35.0), Direction::Z)).unwrap();
    let fresh = topped(&blank.cut(&bar).unwrap(), whole);
    same(
        &own.single_body().unwrap().solid,
        &fresh,
        &[face("plate").end()],
    );
}

/// The one parameter whose name ends like this
#[track_caller]
fn parameter(model: &ParametricModel, tail: &str) -> String {
    let all = model.parameters().formulas().iter();
    let mut found = all.filter(|(name, _)| name.as_str().ends_with(tail));
    let (name, _) = found.next().unwrap();
    assert!(found.next().is_none(), "several end with {tail}");
    name.to_string()
}

#[test]
fn a_plain_number_that_can_move_the_middle_of_a_face_leaves_no_sketch() {
    const WHY: &str = "could move the middle of the face";
    let none = ParamScope::new();
    let bored = |radii: [f64; 2]| {
        let blank = plate(mm(30.0), mm(6.0));
        radii
            .into_iter()
            .zip([-9.0, 9.0])
            .fold(blank, |own, (r, x)| {
                let hole = Drill::through(at(x, 0.0, 3.0), -Direction::Z, mm(r));
                own.drill(hole).unwrap()
            })
    };
    let turned = |own: &Solid| own.moved(Move::turn(degrees(30.0), Direction::Z)).unwrap();
    let middle = |radii| {
        let stock = turned(&bored(radii));
        let boss = topped(&stock, |own| own.clone()).cut(&stock).unwrap();
        boss.centroid()
    };
    // a fresh build puts the sketch elsewhere once one of the two holes grows
    let gone = middle([3.0, 2.0]).distance_to(middle([2.0, 2.0])).in_mm();
    assert!((gone - 0.252).abs() < 1e-3, "{gone}");
    let whole = |own: &Solid| own.clone();
    let spun = |own: &Solid| own.turned_dim(degrees(30.0), Direction::Z).unwrap();
    refused(&topped(&bored([2.0; 2]), turned), &none, WHY);
    refused(&topped(&bored([2.0; 2]), spun), &none, WHY);
    refused(&topped(&bored([2.0; 2]), whole), &none, WHY);

    // the same goes for two holes of one drawing, unless one number is behind both
    let extruded = |holes: &[Loop]| {
        let outline = Loop::rectangle(mm(30.0), mm(20.0)).unwrap();
        let drawing = outline.with_holes(holes).unwrap();
        drawing.extrude(mm(6.0)).unwrap().named("plate").unwrap()
    };
    let hole = |radius: f64, x: f64| {
        let hole = Loop::circle(mm(radius)).unwrap();
        hole.moved((mm(x), ZERO)).unwrap()
    };
    let apart = extruded(&[hole(2.0, -9.0), hole(2.0, 9.0)]);
    refused(&topped(&apart, turned), &none, WHY);
    let shared = |radius: f64| {
        let hole = Loop::circle(mm(radius)).unwrap();
        extruded(&[-9.0, 9.0].map(|x| hole.moved((mm(x), ZERO)).unwrap()))
    };
    let model = capture(&topped(&shared(2.0), turned), &none);
    let own = only(&edited(&model, &[(&parameter(&model, "_radius"), 3.0)]));
    let fresh = topped(&shared(3.0), turned);
    let faces = [face("plate").end()];
    same(&own.single_body().unwrap().solid, &fresh, &faces);
}

#[test]
fn every_number_of_stock_below_a_sketch_edits_like_a_fresh_build() {
    let none = ParamScope::new();
    let turned = |own: &Solid| own.moved(Move::turn(degrees(30.0), Direction::Z)).unwrap();
    let make = |[width, depth, height, radius]: [f64; 4]| {
        let blank = Solid::block(mm(width), mm(depth), mm(height), Point3::ORIGIN);
        let blank = blank.unwrap().named("plate").unwrap();
        let hole = Drill::through(Point3::ORIGIN, -Direction::Z, mm(radius));
        topped(&blank.drill(hole).unwrap(), turned)
    };
    let nominal = [30.0, 20.0, 6.0, 5.5];
    let model = capture(&make(nominal), &none);
    let names = ["_width", "_depth", "_height", "_radius"];
    for (n, name) in names.into_iter().enumerate() {
        let mut sizes = nominal;
        sizes[n] += 1.0;
        // the boss has a height too, and the one of the plate comes first
        let all = model.parameters().formulas().iter();
        let mut all = all.map(|(own, _)| own.as_str());
        let name = all.find(|own| own.ends_with(name)).unwrap();
        let own = only(&edited(&model, &[(name, sizes[n])]));
        let faces = [face("plate").end()];
        same(&own.single_body().unwrap().solid, &make(sizes), &faces);
    }

    // a shift on the way to the middle has a number as well
    let blank = Solid::block(mm(30.0), mm(20.0), mm(6.0), at(-5.0, 0.0, 0.0)).unwrap();
    let blank = blank.named("plate").unwrap();
    let back = |own: &Solid| own.moved(at(5.0, 0.0, 0.0)).unwrap();
    refused(
        &topped(&blank, back),
        &none,
        "could move the middle of the face",
    );

    // the outline may lie anywhere in its drawing, as long as only its sides change
    let make = |width: f64| {
        let outline = Loop::rectangle(mm(width), mm(20.0)).unwrap();
        let outline = outline.moved((mm(5.0), ZERO)).unwrap().drawing();
        let plane = Plane::facing(at(-5.0, 0.0, 0.0), Direction::Z);
        let blank = outline.extrude_on(plane.unwrap(), mm(6.0)).unwrap();
        topped(&blank.named("plate").unwrap(), turned)
    };
    let model = capture(&make(30.0), &none);
    let own = only(&edited(&model, &[(&parameter(&model, "_width"), 41.0)]));
    same(
        &own.single_body().unwrap().solid,
        &make(41.0),
        &[face("plate").end()],
    );
}

#[test]
fn a_blind_hole_in_shifted_stock_starts_where_the_program_says() {
    let make = |lift: Dim<Length>, x: f64| {
        let blank = plate(mm(30.0), mm(6.0));
        let blank = blank.moved_dim((mm(x), ZERO, lift)).unwrap();
        let hole = Drill::blind(at(4.0, 3.0, 5.0), -Direction::Z, mm(2.0), mm(3.0));
        let bored = blank.drill(hole)?;
        bored.with_new_faces_named("bore", &blank)
    };
    let mut scope = ParamScope::new();
    let lift = length(&mut scope, "lift", 2.0);
    let literal = capture(&make(mm(2.0).into(), 1.0).unwrap(), &ParamScope::new());
    let scoped = capture(&make(lift, 1.0).unwrap(), &scope);
    let faces = [face("plate").end()];
    for (model, name) in [
        (&literal, parameter(&literal, "_move_z")),
        (&scoped, "lift".to_owned()),
    ] {
        for z in [2.0, 1.0, 0.5] {
            let own = only(&edited(model, &[(&name, z)]));
            let fresh = make(mm(z).into(), 1.0).unwrap();
            same(&own.single_body().unwrap().solid, &fresh, &faces);
        }
        assert_eq!(
            make(mm(3.0).into(), 1.0).unwrap_err().code,
            FaultCode::Blocked
        );
        let error = edited(model, &[(&name, 3.0)]).rebuild().unwrap_err();
        assert!(error.to_string().contains("bore"), "{error}");

        let own = only(&edited(model, &[(&parameter(model, "_move_x"), -7.0)]));
        let fresh = make(mm(2.0).into(), -7.0).unwrap();
        same(&own.single_body().unwrap().solid, &fresh, &faces);
    }
}

#[test]
fn a_turn_does_not_care_how_far_along_its_axis_it_is_given() {
    let solid = lopsided(&mm(30.0).into());
    let diagonal = Direction::toward(at(3.0, 4.0, 0.0)).unwrap();
    let far = at(3.0 + 1.2e6, 4.0 + 1.6e6, 5.0);
    for around in [
        Axis {
            through: at(0.0, 0.0, 2e6),
            direction: Direction::Z,
        },
        Axis {
            through: at(7.0, -2e6, 3.0),
            direction: -Direction::Y,
        },
        Axis {
            through: far,
            direction: diagonal,
        },
    ] {
        let make = |[turn]: [f64; 1]| {
            let mut scope = ParamScope::new();
            let turn = angle(&mut scope, "turn", turn);
            (solid.turned_dim(turn, around).unwrap(), scope)
        };
        follows(make, ["turn"], &[[30.0], [-75.0]], &lopsided_faces());
    }
}

#[test]
fn an_axis_beside_the_middle_of_a_face_shows_however_far_away_it_is_given() {
    let through = |x: f64, z: f64| Axis {
        through: at(x, 0.0, z),
        direction: Direction::Z,
    };
    let solid = |around: Axis, scope: &mut ParamScope| {
        let spin = angle(scope, "spin", 0.0);
        topped(&plate(mm(30.0), mm(6.0)), |own| {
            own.turned_dim(&spin, around).unwrap()
        })
    };
    for (x, z) in [(5.0, 3.0), (5.0, 2e6), (2e-5, 4e7)] {
        let mut scope = ParamScope::new();
        let made = solid(through(x, z), &mut scope);
        refused(&made, &scope, "could move the middle of the face");
    }
    // so far away the numbers have no room for the place of the axis beside its height
    let mut scope = ParamScope::new();
    let made = solid(through(5.0, 1e14), &mut scope);
    refused(&made, &scope, "closely enough");
    let mut scope = ParamScope::new();
    capture(&solid(through(0.0, 4e7), &mut scope), &scope);
}

#[test]
fn a_fixed_move_can_bring_the_middle_of_stock_below_a_sketch() {
    let none = ParamScope::new();
    let half = Move::turn(degrees(180.0), Direction::Z).then(at(-5.0, 0.0, 0.0));
    let tilt = Move::turn(degrees(90.0), Direction::X).then(at(5.0, 0.0, 0.0));
    let block = |[width, height]: [f64; 2]| {
        Solid::block(mm(width), mm(20.0), mm(height), at(-5.0, 0.0, 0.0)).unwrap()
    };
    let post = |[radius, height]: [f64; 2]| {
        Solid::cylinder(mm(radius), mm(height), at(-5.0, 0.0, 0.0)).unwrap()
    };
    type Stock<'a> = (&'a dyn Fn([f64; 2]) -> Solid, [&'a str; 2]);
    let stocks: [Stock; 2] = [
        (&block, ["_width", "_height"]),
        (&post, ["_radius", "_height"]),
    ];
    for (stock, names) in stocks {
        for by in [half, tilt] {
            let make = |sizes| {
                let stock = stock(sizes).named("plate").unwrap();
                topped(&stock, |own| own.moved(by).unwrap())
            };
            let model = capture(&make([14.0, 6.0]), &none);
            for sizes in [[14.0, 6.0], [21.0, 6.0], [14.0, 9.0]] {
                // the boss has a height too, and the one of the stock comes first
                let named = names.map(|tail| {
                    let mut all = model.parameters().formulas().iter();
                    let own = all.find(|(name, _)| name.as_str().ends_with(tail));
                    own.unwrap().0.to_string()
                });
                let edits = [(&*named[0], sizes[0]), (&*named[1], sizes[1])];
                let own = only(&edited(&model, &edits));
                let own = &own.single_body().unwrap().solid;
                same(own, &make(sizes), &[face("plate").end()]);
            }
        }
    }

    // once the middle is there, a turn around it keeps it, and one around another line does not
    let spun = |spin: f64, x: f64| {
        let mut scope = ParamScope::new();
        let spin = angle(&mut scope, "spin", spin);
        let around = Axis {
            through: at(x, 0.0, 0.0),
            direction: Direction::Z,
        };
        let stock = block([14.0, 6.0]).named("plate").unwrap();
        let solid = topped(&stock, |own| {
            let there = own.moved(half).unwrap();
            there.turned_dim(&spin, around).unwrap()
        });
        (solid, scope)
    };
    follows(
        |[spin]| spun(spin, 0.0),
        ["spin"],
        &[[0.0], [70.0]],
        &[face("plate").end()],
    );
    let (solid, scope) = spun(0.0, -5.0);
    refused(&solid, &scope, "could move the middle of the face");

    // a formula for the place of the stock moves its middle
    let mut scope = ParamScope::new();
    let x = length(&mut scope, "x", -5.0);
    let stock = Solid::block_dim(mm(14.0), mm(20.0), mm(6.0), (&x, ZERO, ZERO)).unwrap();
    let stock = stock.named("plate").unwrap();
    let made = topped(&stock, |own| own.moved(half).unwrap());
    refused(&made, &scope, "could move the middle of the face");
}

#[test]
fn an_axis_stays_where_it_is_given_or_goes_where_a_rebuild_can_reach() {
    let diagonal = Direction::toward(at(1.0, 1.0, 1.0)).unwrap();
    let given = [-900_000.0, -400_000.0, 950_000.0];
    // the place of this axis that is nearest to the origin is beyond 1 km, in both cases
    for along in [0.0, 300_000.0] {
        let [x, y, z] = given.map(|own| own + along);
        let around = Axis {
            through: at(x, y, z),
            direction: diagonal,
        };
        let solid = lopsided(&mm(30.0).into());
        let make = |[turn]: [f64; 1]| {
            let mut scope = ParamScope::new();
            let turn = angle(&mut scope, "turn", turn);
            (solid.turned_dim(turn, around).unwrap(), scope)
        };
        follows(make, ["turn"], &[[10.0], [-4.0]], &lopsided_faces());
    }
}

#[test]
fn an_axis_too_far_away_for_its_numbers_is_refused() {
    let solid = lopsided(&mm(30.0).into());
    let around = Axis {
        through: at(1.2e15, 1.6e15, 5.0),
        direction: Direction::toward(at(3.0, 4.0, 0.0)).unwrap(),
    };
    // an edit of the turn that does nothing for now would show the rounding as well
    for now in [90.0, 0.0] {
        let made = solid.turned_dim(degrees(now), around).unwrap();
        refused(&made, &ParamScope::new(), "closely enough");
    }
}

#[test]
fn a_blind_hole_starts_where_the_program_says_after_other_work_on_shifted_stock() {
    type Work = fn(&Solid) -> Solid;
    let works: [Work; 3] = [
        |own| {
            let hole = Drill::through(at(-6.0, 0.0, 0.0), -Direction::Z, mm(1.5));
            own.drill(hole).unwrap()
        },
        |own| {
            let side = |n| face("plate").side(n, 4);
            let edge = own.named_edges(&side(0), &side(1)).unwrap();
            own.fillet(&edge, mm(2.0)).unwrap()
        },
        |own| {
            let notch = Solid::block(mm(4.0), mm(4.0), mm(40.0), at(-15.0, 0.0, 0.0));
            own.cut(&notch.unwrap()).unwrap()
        },
    ];
    for work in works {
        let make = |lift: f64| {
            let blank = plate(mm(30.0), mm(6.0));
            let worked = work(&blank.moved(at(0.0, 0.0, lift)).unwrap());
            let hole = Drill::blind(at(4.0, 3.0, 5.0), -Direction::Z, mm(2.0), mm(3.0));
            worked.drill(hole)
        };
        let model = capture(&make(2.0).unwrap(), &ParamScope::new());
        let name = parameter(&model, "_move_z");
        for lift in [2.0, 1.0] {
            let own = only(&edited(&model, &[(&name, lift)]));
            let own = &own.single_body().unwrap().solid;
            same(own, &make(lift).unwrap(), &[face("plate").end()]);
        }
        assert_eq!(make(3.0).unwrap_err().code, FaultCode::Blocked);
        assert!(edited(&model, &[(&name, 3.0)]).rebuild().is_err());
    }
}

#[test]
fn moves_that_a_rebuild_cannot_reach_are_refused() {
    const WHY: &str = "beyond 1 km";
    let none = ParamScope::new();
    let solid = lopsided(&mm(30.0).into());
    let beside = |x: f64| Axis {
        through: at(x, 0.0, 0.0),
        direction: Direction::Z,
    };
    // the solid stays near, but the axis or the shift behind the turn is too far away
    let small = solid.turned_dim(degrees(0.001), beside(2e6)).unwrap();
    refused(&small, &none, WHY);
    let near = solid.moved(at(6e5, 0.0, 0.0)).unwrap();
    let half = near.turned_dim(degrees(180.0), beside(6e5)).unwrap();
    refused(&half, &none, WHY);
    let half = near.moved(Move::turn(degrees(180.0), beside(6e5))).unwrap();
    refused(&half, &none, WHY);
    let across = solid.moved(at(-9e5, 0.0, 0.0)).unwrap();
    let across = across.moved(at(18e5, 0.0, 0.0)).unwrap();
    refused(&across, &none, WHY);
}

fn design(parts: Vec<Part>) -> Design {
    Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap()
}

#[test]
fn bodies_of_a_part_move_on_their_own() {
    let make = |[x, turn]: [f64; 2]| {
        let mut scope = ParamScope::new();
        let x = length(&mut scope, "x", x);
        let turn = angle(&mut scope, "turn", turn);
        let base = lopsided(&mm(30.0).into());
        let left = base.moved_dim((&x - mm(60.0), ZERO, ZERO)).unwrap();
        let right = base
            .turned_dim(&turn, Direction::Z)
            .unwrap()
            .moved(at(40.0, 0.0, 0.0))
            .unwrap();
        let bodies = [("left", left), ("right", right)]
            .map(|(name, solid)| Body::new(name, &solid, None).unwrap());
        let part = Part::of_bodies("pair", bodies.into()).unwrap();
        let part = part.with_pieces(2).unwrap();
        (design(vec![part]).with_parameters(&scope).unwrap(), scope)
    };
    let nominal = [2.0, 25.0];
    let model = make(nominal)
        .0
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap();
    assert!(
        model.parts()[0]
            .print_settings
            .as_ref()
            .unwrap()
            .pieces
            .is_some()
    );
    for sizes in [nominal, [-12.0, 25.0], [2.0, 200.0]] {
        let own = only(&edited(&model, &[("x", sizes[0]), ("turn", sizes[1])]));
        let fresh = make(sizes).0.parts()[0].bodies();
        assert_eq!(own.body_count(), 2);
        for (own, body) in own.bodies().zip(&fresh) {
            assert_eq!(own.name.as_str(), body.name().as_str());
            same(&own.solid, body.solid(), &lopsided_faces());
        }
    }
}

#[test]
fn mates_find_the_faces_of_moved_parts() {
    let make = |[x, turn, gap]: [f64; 3]| {
        let mut scope = ParamScope::new();
        let x = length(&mut scope, "x", x);
        let turn = angle(&mut scope, "turn", turn);
        let gap = length(&mut scope, "gap", gap);
        let solid = lopsided(&mm(30.0).into());
        let base = solid.moved_dim((&x, ZERO, &x / 2.0)).unwrap();
        let lid = solid.turned_dim(&turn, Direction::X).unwrap();
        let [base, lid] =
            [("base", base), ("lid", lid)].map(|(name, own)| Part::new(name, &own).unwrap());
        let seat = |part: &Part, own: FaceName| Seat::named_face(part, &own).unwrap();
        let mates = [
            Mate::distance_dim(
                &seat(&base, face("post").end()),
                &seat(&lid, face("plate").start()),
                &gap,
            )
            .unwrap(),
            Mate::concentric(&seat(&base, face("bore")), &seat(&lid, face("bore"))).unwrap(),
        ];
        let group = Assembly::group("box").unwrap();
        let group = group.with(Assembly::of(&base).unwrap()).unwrap();
        let group = group.with(Assembly::of(&lid).unwrap()).unwrap();
        let mated = group.mated(&["base"], &mates).unwrap();
        design(mated.assembly().parts().unwrap())
            .with_assembly(&mated)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let nominal = [3.0, 10.0, 1.0];
    let model = complete(make(nominal).to_parametric().unwrap());
    for sizes in [
        nominal,
        [-8.0, 10.0, 1.0],
        [3.0, 40.0, 1.0],
        [6.0, -30.0, 4.0],
    ] {
        let wanted = [("x", sizes[0]), ("turn", sizes[1]), ("gap", sizes[2])];
        let rebuilt = edited(&model, &wanted).rebuild().unwrap();
        for part in make(sizes).parts() {
            let own = rebuilt.solid(&key(part.name().as_str())).unwrap().unwrap();
            let place = part.to_assembly_frame().into_raw();
            let fresh = part.bodies()[0].solid().moved(place).unwrap();
            same(&own, &fresh, &lopsided_faces());
        }
    }
}

#[test]
fn moves_that_change_the_shape_are_refused() {
    let solid = lopsided(&mm(30.0).into());
    let none = ParamScope::new();
    let wall = Plane::facing(Point3::ORIGIN, Direction::X).unwrap();
    for by in [
        Move::mirror(wall),
        Move::stretch(1.0, 1.0, 1.5, Point3::ORIGIN),
        Move::stretch(2.0, 2.0, 2.0, Point3::ORIGIN),
        Move::turn(degrees(20.0), Direction::X).then(Move::mirror(wall)),
    ] {
        let made = solid.moved(by).unwrap();
        refused(&made, &none, "a move that mirrors, stretches");
        let later = made.moved(at(1.0, 0.0, 0.0)).unwrap();
        refused(&later, &none, "a move that mirrors, stretches");
        let part = Part::new("sample", &solid).unwrap();
        assert_eq!(part.with_print(by).unwrap_err().code, FaultCode::BadOptions);
    }
    // two mirrors are a turn
    let ground = Move::mirror(Plane::ground());
    let turned = solid.moved(Move::mirror(wall).then(ground)).unwrap();
    let model = capture(&turned, &none);
    let own = only(&model);
    let own = &own.single_body().unwrap().solid;
    same(own, &turned, &lopsided_faces());
}

#[test]
fn a_move_keeps_the_scope_and_the_range_of_its_parameters() {
    let mut scope = ParamScope::new();
    let range = degrees(0.0)..=degrees(45.0);
    let lean = scope.declare("lean", degrees(10.0), range).unwrap();
    let solid = lopsided(&mm(30.0).into());
    let turned = solid.turned_dim(&lean, Direction::X).unwrap();
    let error = turned.to_parametric(&sample()).unwrap_err();
    assert!(matches!(
        error,
        ParametricError::Scope(ScopeError::Unattached)
    ));
    let mut other = ParamScope::new();
    let foreign = angle(&mut other, "lean", 10.0);
    let error = turned.to_parametric_in(&sample(), &other).unwrap_err();
    assert!(matches!(error, ParametricError::Scope(ScopeError::Foreign)));
    let mixed = lean.dim() + foreign;
    let fault = solid.turned_dim(mixed, Direction::X).unwrap_err();
    assert_eq!(fault.code, FaultCode::BadOptions);

    let model = capture(&turned, &scope);
    let far = edited(&model, &[("lean", 50.0)]).rebuild().unwrap();
    let status = far.model().status(&key("lean_max")).unwrap();
    assert!(matches!(status, Status::Failed { .. }), "{status:?}");
    let length = model.with_parameter(&key("lean"), Formula::mm(5.0));
    assert!(length.is_err());
    let away = capture(&solid.moved(at(1.0, 0.0, 0.0)).unwrap(), &ParamScope::new());
    let name = away.parameters().formulas().iter();
    let name = name.map(|(name, _)| name.as_str());
    let name = name.into_iter().find(|name| name.ends_with("_move_x"));
    assert!(edited(&away, &[(name.unwrap(), 1e12)]).rebuild().is_err());
}

#[test]
fn limits_on_a_moved_part_get_the_verdicts_of_a_fresh_design() {
    let make = |[width, turn, lift]: [f64; 3]| {
        let mut scope = ParamScope::new();
        let width = length(&mut scope, "width", width);
        let turn = angle(&mut scope, "turn", turn);
        let lift = length(&mut scope, "lift", lift);
        let solid = lopsided(&width)
            .turned_dim(&turn, Direction::Z)
            .unwrap()
            .moved_dim((ZERO, ZERO, &lift))
            .unwrap();
        let part = Part::new("sample", &solid).unwrap();
        let part = part.with_print(Move::turn(degrees(90.0), Direction::X));
        let part = part.unwrap();
        let limits = vec![
            Requirement::fits_in(&part, (mm(35.0), mm(25.0), mm(12.0))).unwrap(),
            Requirement::volume_at_most(&part, Volume::mm3(4000.0)).unwrap(),
        ];
        Design::new(&Printer::unmeasured(), vec![part], vec![], limits)
            .unwrap()
            .with_parameters(&scope)
            .unwrap()
    };
    let nominal = [30.0, 0.0, 2.0];
    let model = complete(make(nominal).to_parametric().unwrap());
    let mut seen = Vec::new();
    for [width, turn, lift] in [
        nominal,
        [30.0, 0.0, -40.0],
        [30.0, 45.0, 2.0],
        [30.0, 90.0, 2.0],
        [34.0, 0.0, 2.0],
        [50.0, 0.0, 2.0],
    ] {
        let sizes = [("width", width), ("turn", turn), ("lift", lift)];
        let rebuilt = edited(&model, &sizes).rebuild().unwrap();
        let holds = |name: &str| *rebuilt.model().status(&key(name)).unwrap() == Status::Measured;
        let fits = ["x", "y", "z"].map(|way| holds(&format!("sample_fits_in_{way}")));
        let own = [fits == [true; 3], holds("sample_volume_at_most")];

        let report = match make([width, turn, lift]).verify(&Exceptions::none()) {
            Ok(verified) => verified.report().clone(),
            Err(refused) => refused.report,
        };
        let fresh = [Subject::Size, Subject::VolumeAtMost].map(|subject| {
            let mut answers = report.answers.iter().filter(|own| own.subject == subject);
            let answer = answers.next().unwrap();
            assert!(answers.next().is_none());
            matches!(answer.verdict, Verdict::Holds(_))
        });
        assert_eq!(own, fresh, "{sizes:?}");
        seen.push(own);
    }
    assert_eq!(
        seen[..4],
        [[true, true], [true, true], [false, true], [false, true]]
    );
    assert_eq!(seen[4..], [[true, false], [false, false]]);
}

#[test]
fn a_turn_for_the_bed_goes_with_its_part() {
    for by in composed() {
        let make = |width: f64| {
            let mut scope = ParamScope::new();
            let width = length(&mut scope, "width", width);
            let part = Part::new("sample", &lopsided(&width)).unwrap();
            let part = part.with_print(by).unwrap();
            design(vec![part]).with_parameters(&scope).unwrap()
        };
        let model = complete(make(30.0).to_parametric().unwrap());
        assert_eq!(model.parts()[0].print.is_none(), by == Move::NONE);
        for width in [30.0, 41.0] {
            let own = only(&edited(&model, &[("width", width)]));
            let solid = &own.single_body().unwrap().solid;
            let fresh = make(width).parts()[0].bodies()[0].solid().clone();
            same(solid, &fresh, &lopsided_faces());
            let print = own.print.unwrap_or(kernel::Placement::STILL).map();
            same(
                &solid.moved(print).unwrap(),
                &fresh.moved(by).unwrap(),
                &lopsided_faces(),
            );
        }
    }
}

#[test]
fn a_part_that_only_turns_for_the_bed_is_complete_and_other_options_are_named() {
    let solid = lopsided(&mm(30.0).into());
    let plain = Part::new("sample", &solid).unwrap();
    let flat = Move::turn(degrees(90.0), Direction::X);
    let turned = plain.with_print(flat).unwrap();
    let model = complete(design(vec![turned.clone()]).to_parametric().unwrap());
    assert_eq!(
        model.parts()[0].print,
        Some(PlannedTransform::RotateAxis {
            axis: feruscad_files::parametric::CardinalAxis::PosX,
            angle: Formula::degrees(90.0),
        })
    );

    let lost = |part: &Part| {
        let capture = design(vec![part.clone()]).to_parametric().unwrap();
        let partial = capture.into_complete().unwrap_err();
        let why: Vec<String> = partial
            .omissions()
            .iter()
            .map(|own| own.why.clone())
            .collect();
        (why, partial.into_partial_model().parts()[0].print.clone())
    };
    // the face says how the part lies, and its turn is only what follows from that now
    let (why, print) = lost(&plain.with_bed(&face("plate").side(2, 4)).unwrap());
    assert!(
        why.iter().any(|own| own.contains("no option `bed`")),
        "{why:?}"
    );
    assert_eq!(print, None);
    let auto = turned.with_brim(feruscad::Brim::Auto).unwrap();
    let model = complete(design(vec![auto]).to_parametric().unwrap());
    assert!(model.parts()[0].manufacturing.auto_brim);
    assert!(model.parts()[0].print.is_some());

    let seam = feruscad::Seam::new(
        Plane::facing(Point3::ORIGIN, Direction::X).unwrap(),
        feruscad::Joint::Flat,
    );
    let split = Part::split("sample", &solid, vec![seam.unwrap()]).unwrap();
    let split = split.with_print(flat).unwrap();
    let (why, print) = lost(&split.with_prints(vec![flat]).unwrap());
    assert_eq!(why.len(), 2, "{why:?}");
    assert!(why[0].contains("without the seams"), "{why:?}");
    assert!(why[1].contains("does not turn its pieces"), "{why:?}");
    assert!(print.is_some());
}

#[test]
fn a_long_chain_of_moves_drops_on_a_small_stack() {
    let mut moved = lopsided(&mm(30.0).into());
    let start = moved.centroid();
    for step in 0..2_000 {
        moved = match step % 4 {
            0 => moved.moved(at(1.0, 0.0, 0.0)),
            1 => moved.turned_dim(degrees(90.0), Direction::Z),
            2 => moved.moved(Move::turn(degrees(-90.0), Direction::Z)),
            _ => moved.moved_dim((mm(-1.0), ZERO, ZERO)),
        }
        .unwrap();
    }
    assert!(moved.centroid().distance_to(start) < mm(1e-6));
    refused(&moved, &ParamScope::new(), "exceeds 1000 steps");
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || drop(moved))
        .unwrap()
        .join()
        .unwrap();
}
