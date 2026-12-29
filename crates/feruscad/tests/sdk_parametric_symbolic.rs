//! Designs with named parameters, as models that can be edited without the program

use std::collections::BTreeSet;

use feruscad::{
    Body, Check, Color, Density, Design, Dim, DimPoint2, DimSketchRule, Direction, Drill, FaceName,
    FaultCode, Filament, Fit, Formula, Input, InputValue, IntentKind, ItemId, Joint, Key, Length,
    Limit, Loop, Mass, Move, Name, Param, ParamScope, ParametricCapture, ParametricError,
    ParametricModel, Part, PartFit, Plane, Printer, Requirement, RigidGroup, ScopeError, Seam,
    Sketch, Solid, Status, Transfer, Volume, degrees, edges, faces, mm,
};
use feruscad_files::parametric::{Support, Work};

const ZERO: Length = Length::ZERO;

fn key(name: &str) -> Key {
    name.parse().unwrap()
}

fn name(text: &str) -> Name {
    Name::new(text).unwrap()
}

fn design(parts: Vec<Part>, fits: Vec<PartFit>, requirements: Vec<Requirement>) -> Design {
    Design::new(&Printer::unmeasured(), parts, fits, requirements).unwrap()
}

fn complete(capture: ParametricCapture) -> ParametricModel {
    match capture {
        ParametricCapture::Complete(model) => model,
        ParametricCapture::Partial(partial) => panic!("lost {:?}", partial.omissions()),
    }
}

fn losses(design: &Design) -> (Vec<Transfer>, ParametricModel) {
    let partial = design.to_parametric().unwrap().into_complete().unwrap_err();
    (partial.omissions().to_vec(), partial.into_partial_model())
}

fn edited(model: &ParametricModel, sizes: &[(&str, f64)]) -> ParametricModel {
    sizes.iter().fold(model.clone(), |model, (name, size)| {
        model
            .with_parameter(&key(name), Formula::mm(*size))
            .unwrap()
    })
}

fn status(model: &ParametricModel, name: &str) -> Status {
    model.status(&key(name)).unwrap().clone()
}

/// The first part has the volume, the bounds, the balance and the names of a solid
#[track_caller]
fn rebuilds_as(model: &ParametricModel, solid: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let own = &rebuilt.parts()[0].single_body().unwrap().solid;
    let volume = solid.volume().in_mm3();
    assert!(
        (own.volume() - volume).abs() < 1e-2,
        "{} and {volume}",
        own.volume()
    );
    let bounds = solid.bounds();
    assert!(own.bounds().low.distance_to(bounds.low().into()) < 1e-3);
    assert!(own.bounds().high.distance_to(bounds.high().into()) < 1e-3);
    assert!(own.centroid().distance_to(solid.centroid().into()) < 1e-3);
    let names: Vec<String> = own.face_names().iter().map(ToString::to_string).collect();
    assert_eq!(names, solid.face_names());
}

#[track_caller]
fn refused(solid: &Solid, scope: &ParamScope, reason: &str) {
    match solid.to_parametric_in(&name("sample"), scope) {
        Err(ParametricError::Unrepresentable {
            reason: own,
            transfers,
        }) => {
            assert!(own.contains(reason), "{own}");
            assert_eq!(transfers.len(), 1);
        }
        other => panic!("expected a refusal about {reason}, not {other:?}"),
    }
}

/// A plate with a raised pad, round corners and a hole on either side
fn bracket(width: f64, height: f64, hole: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(width), mm(30.0)..=mm(120.0))
        .unwrap();
    let height = scope
        .declare("height", mm(height), mm(4.0)..=mm(20.0))
        .unwrap();
    let hole = scope.declare("hole", mm(hole), mm(1.0)..=mm(4.0)).unwrap();
    let reach = scope.derive("reach", &width / 2.0 - 3.0 * &hole).unwrap();
    let pad = scope
        .derive("pad", (&reach - &hole).max(mm(2.0)) / 2.0)
        .unwrap();
    scope
        .guard("holes_clear_the_pad", &reach - &hole, Limit::Greater, &pad)
        .unwrap();

    let plate = Solid::block_dim(&width, &width / 2.0, &height, (ZERO, ZERO, &height / 2.0))
        .unwrap()
        .named("plate")
        .unwrap();
    let blank = FaceName::feature("plate");
    let top = plate.named_faces(&blank.end()).unwrap();
    let round = Loop::circle_dim(&pad).unwrap().drawing();
    let raised = plate
        .boss_dim(&top, &round, &height / 2.0)
        .unwrap()
        .with_new_faces_named("pad", &plate)
        .unwrap();
    let corner = raised
        .named_edges(&blank.side(0, 4), &blank.side(1, 4))
        .unwrap();
    let rounded = raised
        .fillet_dim(&corner, &hole)
        .unwrap()
        .with_new_faces_named("corner", &raised)
        .unwrap();
    let left = rounded
        .drill_dim(Drill::through_dim(
            (-&reach, ZERO, &height),
            -Direction::Z,
            &hole,
        ))
        .unwrap()
        .with_new_faces_named("left", &rounded)
        .unwrap();
    let both = left
        .drill_dim(Drill::through_dim(
            (&reach, ZERO, &height),
            -Direction::Z,
            &hole,
        ))
        .unwrap()
        .with_new_faces_named("right", &left)
        .unwrap();
    (both, scope)
}

#[test]
fn parameters_equations_and_guards_edit_like_a_fresh_build() {
    let (solid, scope) = bracket(60.0, 8.0, 2.0);
    let part = Part::new("bracket", &solid).unwrap();
    let design = design(vec![part], vec![], vec![])
        .with_parameters(&scope)
        .unwrap();
    let model = complete(design.to_parametric().unwrap());
    let formulas: Vec<String> = model
        .parameters()
        .formulas()
        .iter()
        .map(|(name, formula)| format!("{name} = {formula}"))
        .collect();
    assert_eq!(formulas.len(), 5, "{formulas:?}");
    assert_eq!(formulas[0], "width = 60mm");
    assert_eq!(model.parameters().value(&key("reach")).unwrap().value, 24.0);
    rebuilds_as(&model, &solid);

    for (width, height, hole) in [
        (90.0, 8.0, 2.0),
        (60.0, 12.0, 2.0),
        (60.0, 8.0, 3.0),
        (100.0, 5.0, 1.5),
    ] {
        let own = edited(
            &model,
            &[("width", width), ("height", height), ("hole", hole)],
        );
        rebuilds_as(&own, &bracket(width, height, hole).0);
    }

    let affected = model.affected_by(&key("hole")).unwrap();
    assert_eq!(
        affected.parameters,
        ["hole", "reach", "pad"].map(key).into()
    );
    assert_eq!(
        affected.requirements,
        ["hole_min", "hole_max", "holes_clear_the_pad"]
            .map(key)
            .into()
    );
    let steps: BTreeSet<Key> = affected
        .features
        .into_iter()
        .map(|(.., step)| step)
        .collect();
    assert_eq!(steps, ["pad", "corner", "left", "right"].map(key).into());
}

#[test]
fn an_edit_takes_back_what_was_known_and_a_rebuild_judges_again() {
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(40.0), mm(20.0)..=mm(70.0))
        .unwrap();
    let wide = scope.derive("half", &width / 2.0).unwrap();
    scope
        .guard("half_is_short", &wide, Limit::Less, mm(33.0))
        .unwrap();
    let block = Solid::block_dim(&width, mm(10.0), mm(10.0), (ZERO, ZERO, ZERO)).unwrap();
    let bar = Part::new("bar", &block).unwrap();
    let requirements = vec![
        Requirement::fits_in(&bar, (mm(50.0), mm(12.0), mm(12.0))).unwrap(),
        Requirement::volume_at_most(&bar, Volume::mm3(5500.0)).unwrap(),
        Requirement::volume_at_least(&bar, Volume::mm3(3000.0)).unwrap(),
    ];
    let design = design(vec![bar], vec![], requirements)
        .with_parameters(&scope)
        .unwrap();
    let model = complete(design.to_parametric().unwrap());
    let names: Vec<&str> = model
        .requirements()
        .map(|(own, _)| own.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "width_min",
            "width_max",
            "half_is_short",
            "bar_fits_in_x",
            "bar_fits_in_y",
            "bar_fits_in_z",
            "bar_volume_at_most",
            "bar_volume_at_least",
        ]
    );
    assert!(
        model
            .requirements()
            .all(|(_, own)| *own == Status::Unchecked)
    );
    let built = model.rebuild().unwrap();
    assert!(
        built
            .model()
            .requirements()
            .all(|(_, own)| *own == Status::Measured)
    );

    let failed = |size: f64| -> Vec<String> {
        let next = edited(built.model(), &[("width", size)]);
        for (own, status) in next.requirements() {
            assert!(
                matches!(
                    status,
                    Status::Invalidated {
                        held_before: true,
                        ..
                    }
                ),
                "{}: {status:?}",
                own.name
            );
        }
        let judged = next.rebuild().unwrap();
        let judged = judged.model().requirements();
        judged
            .filter(|(_, status)| matches!(status, Status::Failed { .. }))
            .map(|(own, _)| own.name.to_string())
            .collect()
    };
    assert_eq!(failed(45.0), [""; 0]);
    assert_eq!(failed(52.0), ["bar_fits_in_x"]);
    assert_eq!(failed(60.0), ["bar_fits_in_x", "bar_volume_at_most"]);
    assert_eq!(failed(25.0), ["bar_volume_at_least"]);
    assert_eq!(failed(15.0), ["width_min", "bar_volume_at_least"]);
    assert_eq!(
        failed(72.0),
        [
            "width_max",
            "half_is_short",
            "bar_fits_in_x",
            "bar_volume_at_most"
        ]
    );
}

/// A box that is open above, with a floor of this range
fn open_box(most_floor: f64) -> ParametricModel {
    let mut scope = ParamScope::new();
    let height = scope
        .declare("height", mm(25.0), mm(10.0)..=mm(40.0))
        .unwrap();
    let floor = scope
        .declare("floor", mm(2.0), mm(1.0)..=mm(most_floor))
        .unwrap();
    let middle = |from: Dim<Length>| (ZERO, ZERO, from + &height / 2.0);
    let stock = Solid::block_dim(mm(30.0), mm(20.0), &height, middle(ZERO.into())).unwrap();
    let room = Solid::block_dim(
        mm(30.0) - 2.0 * mm(2.0),
        mm(20.0) - 2.0 * mm(2.0),
        &height,
        middle((&floor).into()),
    )
    .unwrap();
    let solid = stock
        .named("stock")
        .unwrap()
        .cut(&room.named("room").unwrap())
        .unwrap();
    let model = complete(solid.to_parametric_in(&name("tray"), &scope).unwrap());
    rebuilds_as(&model, &solid);
    model
}

#[test]
fn ranges_of_the_scope_prove_that_a_room_is_a_pocket_from_the_top() {
    let support = |model: &ParametricModel| {
        let built = model.rebuild().unwrap();
        let (plan, _) = built.extrusions(&key("tray")).unwrap();
        match &plan.then[0].work {
            Work::Pocket { on, depth, .. } => (on.clone(), format!("{depth:?}")),
            other => panic!("expected a pocket, not {other:?}"),
        }
    };
    let (on, _) = support(&open_box(5.0));
    assert_eq!(on, Support::Face(FaceName::feature("stock").end()));
    // a floor that can be higher than the box would leave nothing to cut
    let (on, _) = support(&open_box(15.0));
    assert!(matches!(on, Support::Plane(_)));

    let model = open_box(5.0);
    let deep = edited(&model, &[("floor", 4.0), ("height", 30.0)]);
    let (on, _) = support(&deep);
    assert_eq!(on, Support::Face(FaceName::feature("stock").end()));
    let volume = deep.rebuild().unwrap().parts()[0].volume();
    assert!((volume - (30.0 * 20.0 * 30.0 - 26.0 * 16.0 * 26.0)).abs() < 1e-6);
}

fn two_scopes() -> [(ParamScope, Param<Length>); 2] {
    ["a", "b"].map(|name| {
        let mut scope = ParamScope::new();
        let size = scope.declare(name, mm(10.0), mm(5.0)..=mm(20.0)).unwrap();
        (scope, size)
    })
}

#[test]
fn a_scope_refuses_bad_names_ranges_and_values() {
    let mut scope = ParamScope::new();
    let good = mm(1.0)..=mm(9.0);
    let bad = scope.declare("2nd", mm(3.0), good.clone()).unwrap_err();
    assert!(matches!(bad, ScopeError::BadKey(_)));
    let size = scope.declare("size", mm(3.0), good.clone()).unwrap();
    let twice = scope.declare("size", mm(4.0), good.clone()).unwrap_err();
    assert_eq!(twice, ScopeError::Taken(key("size")));
    let twice = scope.derive("size", &size * 2.0).unwrap_err();
    assert_eq!(twice, ScopeError::Taken(key("size")));
    let wide = scope.declare("wide", mm(9.5), good).unwrap_err();
    assert_eq!(
        wide.to_string(),
        "wide: 9.5mm is outside of its range from 1mm to 9mm"
    );
    for range in [
        mm(5.0)..=mm(1.0),
        mm(0.0)..=mm(f64::NAN),
        mm(0.0)..=mm(f64::INFINITY),
    ] {
        let empty = scope.declare("empty", mm(3.0), range).unwrap_err();
        assert!(matches!(empty, ScopeError::BadRange { .. }), "{empty}");
    }
    let nothing = scope
        .derive("nothing", &size / (&size - &size))
        .unwrap_err();
    assert!(matches!(nothing, ScopeError::Formula(_)), "{nothing}");
    scope
        .guard("wide_enough", &size, Limit::AtLeast, mm(1.0))
        .unwrap();
    let twice = scope.guard("wide_enough", &size, Limit::AtLeast, mm(2.0));
    assert_eq!(twice.unwrap_err(), ScopeError::Taken(key("wide_enough")));
    let names: Vec<&str> = scope
        .parameters()
        .formulas()
        .iter()
        .map(|own| own.0.as_str())
        .collect();
    assert_eq!(names, ["size"]);
}

#[test]
fn formulas_keep_the_value_and_the_dimension_of_each_operator() {
    let mut scope = ParamScope::new();
    let a = scope.declare("a", mm(6.0), mm(1.0)..=mm(9.0)).unwrap();
    let b = scope.declare("b", mm(4.0), mm(1.0)..=mm(9.0)).unwrap();
    let turn = scope
        .declare("turn", degrees(30.0), degrees(0.0)..=degrees(90.0))
        .unwrap();
    let share = scope.derive("share", &a / &b).unwrap();
    assert_eq!(share.value(), 1.5);
    let lengths: [(Dim<Length>, f64, &str); 8] = [
        (&a + &b, 10.0, "a + b"),
        (&a - mm(1.0), 5.0, "a - 1mm"),
        (-&a, -6.0, "-a"),
        ((&b - &a).abs(), 2.0, "abs(b - a)"),
        (a.dim().max(&b), 6.0, "max(a, b)"),
        (2.0 * &a, 12.0, "2 * a"),
        (&a * &share, 9.0, "a * share"),
        (&a / 4.0, 1.5, "a / 4"),
    ];
    for (dim, value, text) in lengths {
        assert_eq!(dim.value(), mm(value), "{text}");
        let formula = dim.formula().unwrap();
        assert_eq!(formula.to_string(), text);
        assert_eq!(
            scope.parameters().value_of(&formula).unwrap().value,
            value,
            "{text}"
        );
    }
    for area in [&a * &a, a.dim().squared()] {
        assert_eq!(area.value().in_mm2(), 36.0);
        let quantity = scope
            .parameters()
            .value_of(&area.formula().unwrap())
            .unwrap();
        assert_eq!(quantity, area.value().into());
    }
    assert_eq!((&turn * 2.0 + degrees(5.0)).value(), degrees(65.0));
    let literal = Dim::from(mm(3.0)) * 2.0 - mm(1.0);
    assert_eq!(literal.formula().unwrap(), Formula::mm(5.0));
}

#[test]
fn two_scopes_never_mix() {
    let [(mut one, a), (two, b)] = two_scopes();
    let mixed = &a + &b;
    assert_eq!(mixed.value(), mm(20.0));
    assert_eq!(mixed.formula(), None);
    assert_eq!(one.derive("sum", &mixed).unwrap_err(), ScopeError::Mixed);
    assert_eq!(one.derive("own", &b).unwrap_err(), ScopeError::Foreign);
    let guard = one.guard("same", &a, Limit::Equal, &b);
    assert_eq!(guard.unwrap_err(), ScopeError::Foreign);

    let block = Solid::block_dim(&a, mm(5.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
    let edge = block.find_edges(&edges().along(Direction::Z)).unwrap();
    let top = block.find_faces(&faces().facing(Direction::Z)).unwrap();
    let other = Loop::circle_dim(&b / 10.0).unwrap().drawing();
    let up = Direction::Z;
    let mut sketch = Sketch::new();
    let pin = sketch.pin((ZERO, ZERO));
    sketch.require_dim(DimSketchRule::At(pin, DimPoint2::new(&a, &b)));
    let refusals = [
        Solid::block_dim(&a, &b, mm(5.0), (ZERO, ZERO, ZERO)).unwrap_err(),
        Solid::cylinder_dim(&a, mm(5.0), (&b, ZERO, ZERO)).unwrap_err(),
        Loop::rectangle_dim(&a, &b).unwrap_err(),
        Loop::circle_dim(&mixed).unwrap_err(),
        Loop::polygon_dim(&[(&a, &a).into(), (&b, &b).into()]).unwrap_err(),
        other.moved_dim((&a, &b)).unwrap_err(),
        other.extrude_dim(&a).unwrap_err(),
        block.moved_dim((&a, &b, ZERO)).unwrap_err(),
        block.pocket_dim(&top, &other, &a / 10.0).unwrap_err(),
        block.boss_dim(&top, &other, &a / 10.0).unwrap_err(),
        block
            .punch_dim(&other, Plane::ground(), &a / 10.0)
            .unwrap_err(),
        block
            .drill_dim(Drill::through_dim((ZERO, &a, ZERO), up, &b / 10.0))
            .unwrap_err(),
        block.fillet_dim(&edge, &mixed / 40.0).unwrap_err(),
        block.chamfer_dim(&edge, &mixed / 40.0).unwrap_err(),
        sketch.solve().unwrap_err(),
    ];
    for fault in refusals {
        assert_eq!(fault.code, FaultCode::BadOptions, "{fault}");
        assert!(
            fault.to_string().contains("mixes parameters of two scopes"),
            "{fault}"
        );
    }

    // each step is fine on its own, so only the whole solid tells
    let both = block
        .drill_dim(Drill::through_dim((ZERO, ZERO, ZERO), up, &b / 10.0))
        .unwrap();
    for scope in [&one, &two] {
        let error = both.to_parametric_in(&name("both"), scope).unwrap_err();
        assert!(matches!(error, ParametricError::Scope(ScopeError::Mixed)));
    }
}

#[test]
fn a_design_takes_only_the_parameters_of_its_own_scope() {
    let [(one, a), (two, _)] = two_scopes();
    let block = Solid::block_dim(&a, mm(5.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
    let plain = design(vec![Part::new("bar", &block).unwrap()], vec![], vec![]);
    let error = plain.to_parametric().unwrap_err();
    assert!(matches!(
        error,
        ParametricError::Scope(ScopeError::Unattached)
    ));
    let error = block.to_parametric(&name("bar")).unwrap_err();
    assert!(matches!(
        error,
        ParametricError::Scope(ScopeError::Unattached)
    ));
    let error = block.to_parametric_in(&name("bar"), &two).unwrap_err();
    assert!(matches!(error, ParametricError::Scope(ScopeError::Foreign)));
    let fault = plain.clone().with_parameters(&two).unwrap_err();
    assert!(
        fault.to_string().contains("belong to another scope"),
        "{fault}"
    );
    let own = plain.with_parameters(&one).unwrap();
    assert!(own.clone().with_parameters(&two).is_err());
    assert_eq!(
        complete(own.to_parametric().unwrap())
            .parameters()
            .formulas()[0]
            .0,
        key("a")
    );
}

#[test]
fn inputs_and_parameters_of_a_design_stay_the_same() {
    let [(scope, a), _] = two_scopes();
    let block = Solid::block_dim(&a, mm(5.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
    let plain = design(vec![Part::new("bar", &block).unwrap()], vec![], vec![]);
    let input = |name: &str, size: f64| Input::new(name, InputValue::Quantity(mm(size).into()));
    let shown = |design: &Design| -> Vec<String> {
        let inputs = design.inputs().iter();
        inputs
            .map(|own| format!("{}={}", own.name(), own.value()))
            .collect()
    };
    let own = plain.clone().with_parameters(&scope).unwrap();
    assert_eq!(shown(&own), ["a=10mm"]);
    assert_ne!(own.digest(), plain.digest());
    let kept = own.with_inputs(vec![input("c", 1.0), input("a", 12.0)]);
    assert_eq!(shown(&kept), ["c=1mm", "a=10mm"]);
    let (lost, _) = losses(&kept);
    assert_eq!(lost.len(), 1);
    assert_eq!(lost[0].what, IntentKind::Equations);
    assert_eq!(lost[0].why, "input c: it is not a parameter of the scope");
    let drifted = plain
        .with_inputs(vec![input("a", 12.0)])
        .with_parameters(&scope);
    let fault = drifted.unwrap_err();
    assert!(
        fault
            .to_string()
            .contains("its input a is 12mm, and the parameter is 10mm"),
        "{fault}"
    );
}

#[test]
fn whatever_the_model_cannot_hold_is_named() {
    let [(scope, a), _] = two_scopes();
    let block = |x: f64| Solid::block_dim(&a, mm(5.0), mm(5.0), (mm(x), ZERO, ZERO)).unwrap();
    let filament = Filament::new(1, "PLA", Color::rgb(1, 2, 3)).unwrap();
    let turned = Part::new("turned", &block(0.0))
        .unwrap()
        .with_print(Move::turn(degrees(90.0), Direction::X))
        .unwrap()
        .with_pieces(1)
        .unwrap()
        .with_plate(1)
        .unwrap()
        .with_filament(&filament)
        .unwrap();
    let stop = Part::reference("stop", &block(15.0))
        .unwrap()
        .with_color(Color::rgb(9, 9, 9))
        .unwrap();
    let ball = Part::new(
        "ball",
        &Solid::sphere(mm(3.0), (mm(30.0), ZERO, ZERO)).unwrap(),
    )
    .unwrap();
    let plain = Part::new("plain", &block(50.0))
        .unwrap()
        .with_place((ZERO, mm(2.0), ZERO))
        .unwrap();
    let fit = PartFit::clearance(&turned, &stop, Fit::Loose).unwrap();
    let pla = Density::grams_per_cm3(1.24);
    let requirements = vec![
        Requirement::mass_at_most(&plain, Mass::grams(5.0), pla).unwrap(),
        Requirement::fits_in(&plain, (mm(20.0), mm(20.0), mm(20.0))).unwrap(),
        Requirement::volume_at_most(&ball, Volume::mm3(500.0)).unwrap(),
    ];
    let group = RigidGroup::new("frame")
        .unwrap()
        .with_part(&stop)
        .unwrap()
        .with_part(&plain)
        .unwrap();
    let design = design(vec![turned, stop, ball, plain], vec![fit], requirements)
        .with_rigid_group(&group)
        .unwrap()
        .with_parameters(&scope)
        .unwrap();
    let (lost, model) = losses(&design);
    let body = |part: &str| ItemId::Body(model.body_id(&key(part), &key(part)).unwrap());
    let requirement = |name: &str| ItemId::Requirement(model.requirement_id(&key(name)).unwrap());
    use IntentKind::{Features, Mates, Requirements};
    let wanted = [
        (body("turned"), Requirements, "no option `print`"),
        (body("turned"), Requirements, "no option `plate`"),
        (body("turned"), Requirements, "no filament"),
        (body("stop"), Requirements, "nobody prints it"),
        (body("stop"), Requirements, "no color"),
        (ItemId::Model, Features, "part ball: "),
        (
            requirement("plain_mass_at_most"),
            Requirements,
            "no densities",
        ),
        (
            requirement("ball_volume_at_most"),
            Requirements,
            "the part is not in the model",
        ),
        (
            requirement("turned_stop_clearance"),
            Requirements,
            "how parts fit",
        ),
        (
            ItemId::Model,
            Mates,
            "rigid group frame: the model does not bind stop, plain",
        ),
    ];
    assert_eq!(lost.len(), wanted.len(), "{lost:#?}");
    for (own, (of, what, why)) in lost.iter().zip(wanted) {
        assert_eq!((own.of, own.what), (of, what), "{own:?}");
        assert!(own.why.contains(why), "{own:?}");
    }

    let rebuilt = model.rebuild().unwrap();
    for name in [
        "plain_mass_at_most",
        "ball_volume_at_most",
        "turned_stop_clearance",
    ] {
        assert_eq!(status(rebuilt.model(), name), Status::Unchecked);
        let mut all = rebuilt.model().requirements();
        let (own, _) = all.find(|(own, _)| own.name == key(name)).unwrap();
        assert_eq!(own.check, Check::Outside);
    }
    assert_eq!(status(rebuilt.model(), "plain_fits_in_x"), Status::Measured);
    let names: Vec<&str> = model.parts().iter().map(|own| own.name.as_str()).collect();
    assert_eq!(names, ["turned", "stop", "plain"]);
    let placed = rebuilt.solid(&key("plain")).unwrap().unwrap();
    assert!((placed.bounds().low.y + 0.5).abs() < 1e-9);
}

#[test]
fn split_parts_and_parts_of_many_bodies_are_named() {
    let block = |x: f64| Solid::block(mm(10.0), mm(5.0), mm(5.0), (mm(x), ZERO, ZERO)).unwrap();
    let pair = Part::of_bodies(
        "pair",
        vec![
            Body::new("left", &block(0.0), None).unwrap(),
            Body::new("right", &block(20.0), None).unwrap(),
        ],
    )
    .unwrap();
    let whole = design(
        vec![pair, Part::new("one", &block(60.0)).unwrap()],
        vec![],
        vec![],
    );
    let (lost, model) = losses(&whole);
    assert_eq!(lost.len(), 1);
    assert_eq!(
        (lost[0].of, lost[0].what),
        (ItemId::Model, IntentKind::Features)
    );
    assert!(
        lost[0].why.contains("part pair: it has 2 bodies"),
        "{}",
        lost[0].why
    );
    assert_eq!(model.parts().len(), 1);

    let seams = vec![
        Seam::new(
            Plane::facing((ZERO, ZERO, ZERO), Direction::X).unwrap(),
            Joint::Flat,
        )
        .unwrap(),
    ];
    let halves = Part::split("halves", &block(0.0), seams).unwrap();
    let (lost, model) = losses(&design(vec![halves], vec![], vec![]));
    let body = model.body_id(&key("halves"), &key("halves")).unwrap();
    assert_eq!(lost.len(), 1);
    assert_eq!(
        (lost[0].of, lost[0].what),
        (ItemId::Body(body), IntentKind::Requirements)
    );
    assert!(
        lost[0].why.contains("without the seams that split it"),
        "{}",
        lost[0].why
    );
    assert!((model.rebuild().unwrap().parts()[0].volume() - 250.0).abs() < 1e-9);

    let ball = Part::new("ball", &Solid::sphere(mm(3.0), (ZERO, ZERO, ZERO)).unwrap()).unwrap();
    let error = design(vec![ball], vec![], vec![])
        .to_parametric()
        .unwrap_err();
    assert_eq!(error.transfers().len(), 1);
    assert!(matches!(error, ParametricError::Unrepresentable { .. }));
}

#[test]
fn literal_sizes_in_a_scope_get_names_of_their_own() {
    let mut scope = ParamScope::new();
    let taken = scope
        .declare("d1_depth", mm(7.0), mm(1.0)..=mm(9.0))
        .unwrap();
    scope
        .guard("d1_depth_min", &taken, Limit::Less, mm(100.0))
        .unwrap();
    let block = Solid::block_dim(&taken, mm(5.0), mm(3.0), (ZERO, ZERO, ZERO)).unwrap();
    let model = complete(block.to_parametric_in(&name("bar"), &scope).unwrap());
    let names: Vec<&str> = model
        .parameters()
        .formulas()
        .iter()
        .map(|own| own.0.as_str())
        .collect();
    assert_eq!(names, ["d1_depth", "d2_depth", "d2_height"]);
    let names: Vec<&str> = model
        .requirements()
        .map(|(own, _)| own.name.as_str())
        .collect();
    assert_eq!(names, ["d1_depth_min_2", "d1_depth_max", "d1_depth_min"]);
}

/// A stop with a drilled seat, from a sketch whose rules have formulas
fn wedge(length: f64, lean: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let length = scope
        .declare("length", mm(length), mm(10.0)..=mm(60.0))
        .unwrap();
    let lean = scope
        .declare("lean", degrees(lean), degrees(20.0)..=degrees(70.0))
        .unwrap();
    let mut sketch = Sketch::new();
    let [a, b, c] =
        [(0.0, 0.0), (20.0, 0.0), (20.0, 15.0)].map(|(x, y)| sketch.pin((mm(x), mm(y))));
    sketch.require_dim(DimSketchRule::At(a, DimPoint2::new(&length / 10.0, ZERO)));
    sketch.require_dim(DimSketchRule::Horizontal(a, b));
    sketch.require_dim(DimSketchRule::Vertical(b, c));
    sketch.require_dim(DimSketchRule::Distance(a, b, length.dim()));
    sketch.require_dim(DimSketchRule::Angle([a, b], [a, c], lean.dim()));
    let outline = sketch.solve().unwrap().polygon(&[a, b, c]).unwrap();
    let solid = outline
        .moved_dim((ZERO, &length / 5.0))
        .unwrap()
        .extrude_dim(&length / 4.0)
        .unwrap()
        .named("wedge")
        .unwrap()
        .moved_dim((ZERO, ZERO, -&length / 8.0))
        .unwrap();
    (solid, scope)
}

#[test]
fn sketches_and_moves_follow_their_formulas() {
    let (solid, scope) = wedge(20.0, 40.0);
    let model = complete(solid.to_parametric_in(&name("wedge"), &scope).unwrap());
    rebuilds_as(&model, &solid);
    let steeper = model
        .with_parameter(&key("lean"), Formula::degrees(55.0))
        .unwrap();
    rebuilds_as(&steeper, &wedge(20.0, 55.0).0);
    rebuilds_as(&edited(&steeper, &[("length", 32.0)]), &wedge(32.0, 55.0).0);
}

/// A post with corners from formulas, and a blind hole from its top
fn post(side: f64, deep: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let side = scope.declare("side", mm(side), mm(5.0)..=mm(40.0)).unwrap();
    let deep = scope.declare("deep", mm(deep), mm(1.0)..=mm(9.0)).unwrap();
    let tall = scope.derive("tall", 2.0 * &side).unwrap();
    let corners: [DimPoint2; 3] = [
        (ZERO, ZERO).into(),
        (&side, ZERO).into(),
        (ZERO, &side).into(),
    ];
    let solid = Loop::polygon_dim(&corners)
        .unwrap()
        .extrude_dim(&tall)
        .unwrap()
        .named("post")
        .unwrap();
    // the same height in another form, as the top moves with it
    let mouth = (&side / 4.0, &side / 4.0, &side + &side);
    let drilled = solid
        .drill_dim(Drill::blind_dim(mouth, -Direction::Z, &side / 10.0, &deep))
        .unwrap()
        .with_new_faces_named("seat", &solid)
        .unwrap();
    (drilled, scope)
}

#[test]
fn a_blind_hole_starts_where_the_stock_does_for_every_edit() {
    let (solid, scope) = post(10.0, 4.0);
    let model = complete(solid.to_parametric_in(&name("post"), &scope).unwrap());
    rebuilds_as(&model, &solid);
    rebuilds_as(&edited(&model, &[("side", 16.0)]), &post(16.0, 4.0).0);
    rebuilds_as(
        &edited(&model, &[("side", 12.0), ("deep", 7.0)]),
        &post(12.0, 7.0).0,
    );

    let mut scope = ParamScope::new();
    let tall = scope.declare("tall", mm(10.0), mm(5.0)..=mm(20.0)).unwrap();
    let other = scope
        .declare("other", mm(10.0), mm(5.0)..=mm(20.0))
        .unwrap();
    let stock = Solid::cylinder_dim(mm(8.0), &tall, (ZERO, ZERO, ZERO)).unwrap();
    let hole = |z: Dim<Length>| {
        let drill = Drill::blind_dim((ZERO, ZERO, z), -Direction::Z, mm(2.0), mm(3.0));
        stock.drill_dim(drill).unwrap()
    };
    refused(&hole(other.into()), &scope, "leaves the stock entry plane");
    for z in [tall.dim(), mm(10.0).into()] {
        let model = complete(hole(z).to_parametric_in(&name("post"), &scope).unwrap());
        let volume = edited(&model, &[("tall", 15.0)]).rebuild().unwrap().parts()[0].volume();
        let round = 8.0 * 8.0 * 15.0 - 2.0 * 2.0 * 3.0;
        assert!(
            (volume / (std::f64::consts::PI * round) - 1.0).abs() < 5e-3,
            "{volume}"
        );
    }
}

#[test]
fn a_face_whose_middle_could_move_carries_no_sketch() {
    let mut scope = ParamScope::new();
    let [left, right] =
        ["left", "right"].map(|name| scope.declare(name, mm(2.0), mm(1.0)..=mm(4.0)).unwrap());
    let plate = Solid::block(mm(40.0), mm(20.0), mm(5.0), (ZERO, ZERO, ZERO))
        .unwrap()
        .named("plate")
        .unwrap();
    let hole = |on: &Solid, x: f64, radius: &Param<Length>| {
        let drill = Drill::through_dim((mm(x), ZERO, ZERO), -Direction::Z, radius);
        on.drill_dim(drill).unwrap()
    };
    let pad = Loop::circle(mm(3.0)).unwrap().drawing();
    let raised = |on: &Solid| {
        let top = on.named_faces(&FaceName::feature("plate").end()).unwrap();
        on.boss(&top, &pad, mm(2.0)).unwrap()
    };
    let balanced = hole(&hole(&plate, -12.0, &left), 12.0, &right);
    refused(
        &raised(&balanced),
        &scope,
        "could move the middle of the face",
    );
    let first = hole(&hole(&raised(&plate), -12.0, &left), 12.0, &right);
    let model = complete(first.to_parametric_in(&name("plate"), &scope).unwrap());
    let fresh = 40.0 * 20.0 * 5.0;
    let volume = |model: &ParametricModel| model.rebuild().unwrap().parts()[0].volume();
    assert!(
        volume(&edited(&model, &[("left", 3.0)])) < volume(&model) && volume(&model) < fresh + 60.0
    );
}

#[test]
fn a_parameter_cannot_make_a_finish_or_a_plate_vanish() {
    let mut scope = ParamScope::new();
    let none = scope.declare("none", ZERO, ZERO..=mm(2.0)).unwrap();
    let thick = scope.declare("thick", mm(5.0), mm(1.0)..=mm(9.0)).unwrap();
    let block = Solid::block_dim(mm(20.0), mm(20.0), &thick, (ZERO, ZERO, ZERO)).unwrap();
    let edge = block.find_edges(&edges().along(Direction::Z)).unwrap();
    for refusal in [
        block.fillet_dim(&edge, &none),
        block.chamfer_dim(&edge, &none),
    ] {
        assert_eq!(refusal.unwrap_err().code, FaultCode::BadSize);
    }
    let same = block.fillet(&edge, ZERO).unwrap();
    assert_eq!(same.volume(), block.volume());
    let drilled = block
        .drill(Drill::through(
            (ZERO, ZERO, mm(2.5)),
            -Direction::Z,
            mm(2.0),
        ))
        .unwrap();
    let fault = drilled.with_plate_thickness(mm(8.0)).unwrap_err();
    assert!(fault.to_string().contains("would cut them off"), "{fault}");
}
