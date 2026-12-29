//! Designs with named parameters, as models that can be edited without the program

use std::collections::BTreeSet;
use std::sync::Arc;

use feruscad::{
    Body, Check, Color, Density, Design, Dim, DimPoint2, DimSketchRule, Direction, Drill,
    Exceptions, FaceName, FaultCode, Filament, Fit, Formula, Input, InputValue, IntentKind, ItemId,
    Joint, Key, Length, Limit, Loop, Mass, Move, Name, Param, ParamScope, ParametricCapture,
    ParametricError, ParametricModel, Part, PartFit, Plane, Printer, Relief, Requirement,
    RigidGroup, ScopeError, Seam, Sketch, Solid, Status, Transfer, Volume, degrees, edges, faces,
    mm,
};
use feruscad_files::parametric::{FirstWork, PlannedRule, Support, Work};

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
    let names: Vec<String> = rebuilds_shape(model, solid)
        .face_names()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(names, solid.face_names());
}

/// The same without the names, as a step without one gets a name in the model
#[track_caller]
fn rebuilds_shape(model: &ParametricModel, solid: &Solid) -> Arc<feruscad_kernel::Solid> {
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
    own.clone()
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
        Err(other) => panic!("expected a refusal about {reason}, not {other}"),
        Ok(_) => panic!("expected a refusal about {reason}, not a model"),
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
        &Solid::sphere(mm(3.0), (mm(30.0), ZERO, ZERO))
            .unwrap()
            .simplified()
            .unwrap(),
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
    let print = |part: &str| rebuilt.part(&key(part)).unwrap().print;
    let down = print("turned")
        .unwrap()
        .direction(feruscad_kernel::Direction::Y);
    assert_eq!(down, feruscad_kernel::Direction::Z);
    assert_eq!([print("stop"), print("plain")], [None, None]);
    let placed = rebuilt.solid(&key("plain")).unwrap().unwrap();
    assert!((placed.bounds().low.y + 0.5).abs() < 1e-9);
}

#[test]
fn parts_of_many_bodies_are_in_the_model_and_seams_are_named() {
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
    let model = complete(whole.to_parametric().unwrap());
    let bodies: Vec<usize> = model.parts().iter().map(|own| own.body_count()).collect();
    assert_eq!(bodies, [2, 1]);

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

    let ball = Part::new(
        "ball",
        &Solid::sphere(mm(3.0), (ZERO, ZERO, ZERO))
            .unwrap()
            .simplified()
            .unwrap(),
    )
    .unwrap();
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

/// A block from a sketch that only its first rule holds, moved by a formula
fn loose_sketch(shift: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let shift = scope
        .declare("shift", mm(shift), mm(-50.0)..=mm(50.0))
        .unwrap();
    let mut sketch = Sketch::new();
    let corners = [(0.0, 0.0), (12.0, 0.0), (11.0, 9.0), (-1.0, 7.0)];
    let pins = corners.map(|(x, y)| sketch.pin((mm(x), mm(y))));
    sketch.require_dim(DimSketchRule::Horizontal(pins[0], pins[1]));
    let outline = sketch.solve().unwrap().polygon(&pins).unwrap();
    let hole = Loop::circle(mm(1.5)).unwrap().moved((mm(5.0), mm(4.0)));
    let solid = outline
        .moved_dim((&shift, 2.0 * &shift))
        .unwrap()
        .with_holes(&[hole.unwrap().moved_dim((&shift, 2.0 * &shift)).unwrap()])
        .unwrap()
        .extrude_dim(mm(6.0))
        .unwrap()
        .named("loose")
        .unwrap();
    (solid, scope)
}

#[test]
fn a_moved_sketch_goes_where_its_formula_does() {
    let (solid, scope) = loose_sketch(0.0);
    let model = complete(solid.to_parametric_in(&name("loose"), &scope).unwrap());
    rebuilds_as(&model, &solid);
    for shift in [5.0, -40.0] {
        let own = edited(&model, &[("shift", shift)]);
        let low = own.rebuild().unwrap().parts()[0].bounds().low;
        assert!((low.x - (shift - 1.0)).abs() < 1e-6, "{low:?}");
        assert!((low.y - 2.0 * shift).abs() < 1e-6, "{low:?}");
        rebuilds_as(&own, &loose_sketch(shift).0);
    }
}

#[test]
fn a_moved_sketch_cuts_where_its_formula_does_or_is_refused() {
    let made = |shift: f64| {
        let mut scope = ParamScope::new();
        let shift = scope
            .declare("shift", mm(shift), mm(-9.0)..=mm(9.0))
            .unwrap();
        let mut sketch = Sketch::new();
        let pins = [(-2.0, -2.0), (2.0, -2.0), (0.0, 3.0)].map(|(x, y)| sketch.pin((mm(x), mm(y))));
        sketch.require_dim(DimSketchRule::Horizontal(pins[0], pins[1]));
        let solved = sketch.solve().unwrap();
        let still = solved.polygon(&pins).unwrap();
        let moved = still.moved_dim((ZERO, &shift)).unwrap().drawing();
        let plate = Solid::block(mm(30.0), mm(30.0), mm(4.0), (ZERO, ZERO, ZERO))
            .unwrap()
            .named("plate")
            .unwrap();
        (plate, moved, still, shift, scope)
    };
    let punched = |shift: f64| {
        let (plate, moved, .., scope) = made(shift);
        let through = Plane::facing((ZERO, ZERO, mm(2.0)), Direction::Z).unwrap();
        let cut = plate.punch_dim(&moved, through, mm(3.0)).unwrap();
        (cut.with_new_faces_named("notch", &plate).unwrap(), scope)
    };
    let (cut, scope) = punched(1.0);
    let model = complete(cut.to_parametric_in(&name("plate"), &scope).unwrap());
    rebuilds_as(&edited(&model, &[("shift", -7.0)]), &punched(-7.0).0);

    let (plate, moved, still, shift, scope) = made(1.0);
    let top = plate
        .named_faces(&FaceName::feature("plate").end())
        .unwrap();
    refused(
        &plate.pocket(&top, &moved, mm(1.0)).unwrap(),
        &scope,
        "a formula moves a solved sketch on a face",
    );
    let frame = Loop::rectangle(mm(30.0), mm(30.0)).unwrap();
    let apart = [
        still.clone(),
        still.moved_dim((&shift + mm(7.0), ZERO)).unwrap(),
    ];
    refused(
        &frame.with_holes(&apart).unwrap().extrude(mm(2.0)).unwrap(),
        &scope,
        "move apart",
    );
}

/// Every size is as long as the room that an allowance leaves
fn shrinking(allowance: f64) -> (ParamScope, Dim<Length>) {
    let mut scope = ParamScope::new();
    let allowance = scope
        .declare("allowance", mm(allowance), ZERO..=mm(10.0))
        .unwrap();
    (scope, Dim::from(mm(6.0)) - allowance)
}

#[test]
fn a_size_below_zero_never_rebuilds() {
    type Make = fn(&Dim<Length>) -> feruscad::Result<Solid>;
    const AT: (Length, Length, Length) = (ZERO, ZERO, ZERO);
    fn plate() -> Solid {
        let plate = Solid::block(mm(40.0), mm(40.0), mm(20.0), AT).unwrap();
        plate.named("plate").unwrap()
    }
    fn top(plate: &Solid) -> feruscad::Faces {
        plate
            .named_faces(&FaceName::feature("plate").end())
            .unwrap()
    }
    fn round() -> feruscad::Drawing {
        Loop::circle(mm(3.0)).unwrap().drawing()
    }
    fn edge(plate: &Solid) -> feruscad::Edges {
        let side = |n| FaceName::feature("plate").side(n, 4);
        plate.named_edges(&side(0), &side(1)).unwrap()
    }
    let makes: [(&str, Make); 14] = [
        ("block", |d| Solid::block_dim(d, d, mm(2.0), AT)),
        ("cube", |d| Solid::block_dim(d, d, d, AT)),
        ("flat block", |d| Solid::block_dim(mm(9.0), mm(9.0), d, AT)),
        ("narrow block", |d| {
            Solid::block_dim(d, mm(9.0), mm(2.0), AT)
        }),
        ("rectangle", |d| {
            Loop::rectangle_dim(d, d / 2.0)?.extrude(mm(2.0))
        }),
        ("rectangular hole", |d| {
            let frame = Loop::rectangle(mm(20.0), mm(20.0))?;
            frame
                .with_holes(&[Loop::rectangle_dim(d, d)?])?
                .extrude(mm(2.0))
        }),
        ("cut", |d| {
            plate().cut(&Solid::block_dim(d, d, mm(50.0), AT)?)
        }),
        ("cylinder", |d| Solid::cylinder_dim(d, mm(2.0), AT)),
        ("flat cylinder", |d| Solid::cylinder_dim(mm(2.0), d, AT)),
        ("pocket", |d| {
            let own = plate();
            own.pocket_dim(top(&own), &round(), d)
        }),
        ("boss", |d| {
            let own = plate();
            own.boss_dim(top(&own), &round(), d)
        }),
        ("fillet", |d| {
            let own = plate();
            own.fillet_dim(&edge(&own), d)
        }),
        ("chamfer", |d| {
            let own = plate();
            own.chamfer_dim(&edge(&own), d)
        }),
        ("drill", |d| {
            let mouth = (ZERO, ZERO, mm(10.0));
            plate().drill_dim(Drill::blind_dim(mouth, -Direction::Z, d, d))
        }),
    ];
    for (what, make) in makes {
        let (scope, size) = shrinking(1.0);
        let solid = make(&size).unwrap();
        let model = complete(solid.to_parametric_in(&name("sample"), &scope).unwrap());
        rebuilds_shape(&model, &solid);
        rebuilds_shape(
            &edited(&model, &[("allowance", 3.0)]),
            &make(&shrinking(3.0).1).unwrap(),
        );
        for allowance in [6.0, 8.0] {
            assert!(make(&shrinking(allowance).1).is_err(), "{what} in the SDK");
            let refused = match model.with_parameter(&key("allowance"), Formula::mm(allowance)) {
                Ok(edited) => edited.rebuild().is_err(),
                Err(_) => true,
            };
            assert!(refused, "{what} at {allowance}");
        }
    }
}

#[test]
fn sizes_that_their_ranges_keep_above_zero_stay_plain_formulas() {
    let corner = |solid: &Solid, scope: &ParamScope| -> String {
        let model = complete(solid.to_parametric_in(&name("sample"), scope).unwrap());
        let body = model.parts()[0].single_body().unwrap();
        let FirstWork::Pad { sketch, .. } = &body.first.work else {
            panic!("expected a pad");
        };
        let PlannedRule::Coordinates { x, .. } = &sketch.rules()[1] else {
            panic!("expected coordinates");
        };
        x.to_string()
    };
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(30.0), mm(20.0)..=mm(80.0))
        .unwrap();
    let wall = scope.declare("wall", mm(2.0), mm(1.0)..=mm(5.0)).unwrap();
    let room = scope.derive("room", &width - 2.0 * &wall).unwrap();
    let at = (ZERO, ZERO, ZERO);
    let inside = &width - 2.0 * &wall;
    let safe = Solid::block_dim(&inside, &inside, mm(5.0), at).unwrap();
    assert_eq!(corner(&safe, &scope), "0mm + (width - 2 * wall) * 0.5");
    // an edit can replace the equation of a parameter
    let derived = Solid::block_dim(&room, &room, mm(5.0), at).unwrap();
    assert_eq!(corner(&derived, &scope), "0mm + max(room, 0mm) * 0.5");
    let thin = &width - 10.0 * &wall;
    let risky = Solid::block_dim(&thin, &thin, mm(5.0), at).unwrap();
    assert_eq!(
        corner(&risky, &scope),
        "0mm + max(width - 10 * wall, 0mm) * 0.5"
    );
    // a depth that stays positive tells already when the width turns over
    let held = Solid::block_dim(&thin, &wall, mm(5.0), at).unwrap();
    assert_eq!(corner(&held, &scope), "0mm + (width - 10 * wall) * 0.5");
}

#[test]
fn an_edit_that_replaces_an_equation_cannot_turn_a_rectangle_over() {
    type Make = fn(&Dim<Length>) -> feruscad::Result<Solid>;
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(30.0), mm(20.0)..=mm(80.0))
        .unwrap();
    let wall = scope.declare("wall", mm(2.0), mm(1.0)..=mm(5.0)).unwrap();
    let room = scope.derive("room", &width - 2.0 * &wall).unwrap();
    let at = (ZERO, ZERO, ZERO);
    let makes: [Make; 3] = [
        |d| Solid::block_dim(d, d, mm(5.0), (ZERO, ZERO, ZERO)),
        |d| Solid::block_dim(d, d / 2.0, mm(5.0), (ZERO, ZERO, ZERO)),
        |d| Loop::rectangle_dim(d, d + mm(1.0))?.extrude(mm(5.0)),
    ];
    for make in makes {
        let solid = make(&room.dim()).unwrap();
        let model = complete(solid.to_parametric_in(&name("sample"), &scope).unwrap());
        rebuilds_shape(&model, &solid);
        rebuilds_shape(
            &edited(&model, &[("room", 12.0)]),
            &make(&mm(12.0).into()).unwrap(),
        );
        for size in [0.0, -5.0] {
            assert!(make(&mm(size).into()).is_err());
            assert!(edited(&model, &[("room", size)]).rebuild().is_err());
        }
    }
    // the range of a side without an equation tells when both turn over
    let held = Solid::block_dim(&room, &width, mm(5.0), at).unwrap();
    let model = complete(held.to_parametric_in(&name("sample"), &scope).unwrap());
    assert!(edited(&model, &[("room", -5.0)]).rebuild().is_err());
}

/// A block of some thickness with a boss in the middle of its top, after other work on it
fn topped(thickness: f64, before: impl Fn(&Solid) -> Solid) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let thickness = scope
        .declare("thickness", mm(thickness), mm(3.0)..=mm(20.0))
        .unwrap();
    let block = Solid::block_dim(
        mm(20.0),
        mm(20.0),
        &thickness,
        (ZERO, ZERO, &thickness / 2.0),
    )
    .unwrap()
    .named("plate")
    .unwrap();
    let own = before(&block);
    let top = own.named_faces(&FaceName::feature("plate").end()).unwrap();
    let pad = Loop::circle(mm(5.0)).unwrap().drawing();
    (own.boss(&top, &pad, mm(3.0)).unwrap(), scope)
}

#[test]
fn a_fixed_cut_that_an_edit_can_bring_to_a_face_moves_its_middle() {
    let cutter = |x: f64| Solid::block(mm(4.0), mm(4.0), mm(5.0), (mm(x), ZERO, mm(2.5))).unwrap();
    let why = "could move the middle of the face";

    let (hidden, scope) = topped(10.0, |own| own.cut(&cutter(7.0)).unwrap());
    refused(&hidden, &scope, why);
    let (post, scope) = topped(10.0, |own| {
        let post = Loop::circle(mm(1.0)).unwrap().moved((mm(6.0), ZERO));
        own.join(&post.unwrap().extrude(mm(5.0)).unwrap()).unwrap()
    });
    refused(&post, &scope, why);
    let (dressed, scope) = topped(10.0, |own| {
        let ledged = own.cut(&cutter(0.0).named("room").unwrap()).unwrap();
        let room = |n| FaceName::feature("room").side(n, 4);
        let edge = ledged.named_edges(&room(0), &room(1)).unwrap();
        ledged.fillet(&edge, mm(1.0)).unwrap()
    });
    refused(&dressed, &scope, why);
}

#[test]
fn work_evenly_around_the_middle_keeps_a_face_for_a_sketch() {
    let cutter = Solid::block(mm(4.0), mm(4.0), mm(5.0), (ZERO, ZERO, mm(2.5))).unwrap();
    let even = |own: &Solid| {
        let side = |n: usize| FaceName::feature("plate").side(n % 4, 4);
        let corners = (0..4)
            .map(|n| own.named_edges(&side(n), &side(n + 1)).unwrap())
            .reduce(|all, one| all.and(&one).unwrap())
            .unwrap();
        own.fillet(&corners, mm(2.0)).unwrap().cut(&cutter).unwrap()
    };
    let (solid, scope) = topped(10.0, even);
    let model = complete(solid.to_parametric_in(&name("plate"), &scope).unwrap());
    // the cut reaches the face now
    rebuilds_shape(&edited(&model, &[("thickness", 4.0)]), &topped(4.0, even).0);

    let two_corners = |own: &Solid| {
        let side = |n| FaceName::feature("plate").side(n, 4);
        let [near, far] = [[0, 1], [2, 3]].map(|[a, b]| own.named_edges(&side(a), &side(b)));
        own.fillet(&near.unwrap().and(&far.unwrap()).unwrap(), mm(2.0))
            .unwrap()
    };
    let (solid, scope) = topped(10.0, two_corners);
    complete(solid.to_parametric_in(&name("plate"), &scope).unwrap());

    let made = |thickness: f64, hole: f64, places: [f64; 2]| {
        let mut scope = ParamScope::new();
        let thickness = scope
            .declare("thickness", mm(thickness), mm(3.0)..=mm(20.0))
            .unwrap();
        let hole = scope.declare("hole", mm(hole), mm(0.5)..=mm(2.0)).unwrap();
        let screws = places.map(|x| {
            let screw = Loop::circle_dim(&hole).unwrap();
            screw.moved((mm(x), ZERO)).unwrap()
        });
        let outline = Loop::rectangle(mm(30.0), mm(20.0)).unwrap();
        let stock = outline
            .with_holes(&screws)
            .unwrap()
            .extrude_dim(&thickness)
            .unwrap()
            .named("plate")
            .unwrap();
        let bored = stock
            .drill(Drill::through(
                (ZERO, ZERO, thickness.value()),
                -Direction::Z,
                mm(1.0),
            ))
            .unwrap();
        let top = bored
            .named_faces(&FaceName::feature("plate").end())
            .unwrap();
        let pad = Loop::circle(mm(4.0)).unwrap().drawing();
        (bored.boss(&top, &pad, mm(3.0)).unwrap(), scope)
    };
    let (solid, scope) = made(5.0, 1.0, [-10.0, 10.0]);
    let model = complete(solid.to_parametric_in(&name("plate"), &scope).unwrap());
    rebuilds_shape(
        &edited(&model, &[("thickness", 8.0), ("hole", 1.5)]),
        &made(8.0, 1.5, [-10.0, 10.0]).0,
    );
}

/// A plate almost around the middle without most of its inside, and a boss on its top
fn nearly_centered(width: f64, off: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let width = scope
        .declare("width", mm(width), mm(20.0)..=mm(40.0))
        .unwrap();
    let plate = Loop::rectangle_dim(&width, mm(20.0)).unwrap();
    let plate = plate.moved((mm(off), ZERO)).unwrap().extrude(mm(5.0));
    let plate = plate.unwrap().named("plate").unwrap();
    let at = (ZERO, ZERO, mm(2.5));
    let cutter = Solid::block(mm(19.998), mm(19.998), mm(8.0), at).unwrap();
    let frame = plate.cut(&cutter).unwrap();
    let top = frame.named_faces(&FaceName::feature("plate").end());
    let pad = Loop::rectangle(mm(25.0), mm(25.0)).unwrap().drawing();
    (frame.boss(top.unwrap(), &pad, mm(3.0)).unwrap(), scope)
}

#[test]
fn a_plate_hardly_beside_the_middle_carries_no_sketch() {
    let (solid, scope) = nearly_centered(40.0, 0.000_000_4);
    refused(&solid, &scope, "could move the middle of the face");
    let (solid, scope) = nearly_centered(40.0, 0.0);
    let model = complete(solid.to_parametric_in(&name("plate"), &scope).unwrap());
    rebuilds_shape(
        &edited(&model, &[("width", 30.0)]),
        &nearly_centered(30.0, 0.0).0,
    );
}

/// What a square leaves of an outline with six corners, and a boss on its top
fn trimmed(corners: &[(f64, f64); 6], size: f64) -> (Solid, ParamScope) {
    let mut scope = ParamScope::new();
    let size = scope.declare("size", mm(size), mm(6.0)..=mm(18.0)).unwrap();
    let corners = corners.map(|(x, y)| (mm(x), mm(y)).into());
    let plate = Loop::polygon(&corners).unwrap().extrude(mm(5.0)).unwrap();
    let limit = Solid::block_dim(&size, &size, mm(20.0), (ZERO, ZERO, ZERO)).unwrap();
    let plate = plate.named("plate").unwrap().common(&limit).unwrap();
    let top = plate.named_faces(&FaceName::feature("plate").end());
    let pad = Loop::circle(mm(1.0)).unwrap().drawing();
    (plate.boss(top.unwrap(), &pad, mm(3.0)).unwrap(), scope)
}

#[test]
fn an_outline_is_even_by_its_sides_and_not_only_by_its_corners() {
    let paired_corners = [
        (-10.0, -10.0),
        (-7.0, -7.0),
        (10.0, -10.0),
        (7.0, 7.0),
        (10.0, 10.0),
        (-10.0, 10.0),
    ];
    let (solid, scope) = trimmed(&paired_corners, 6.0);
    refused(&solid, &scope, "could move the middle of the face");
    let even = [
        (-10.0, -10.0),
        (0.0, -7.0),
        (10.0, -10.0),
        (10.0, 10.0),
        (0.0, 7.0),
        (-10.0, 10.0),
    ];
    let mut clockwise = even;
    clockwise.reverse();
    for corners in [even, clockwise] {
        let (solid, scope) = trimmed(&corners, 6.0);
        let model = complete(solid.to_parametric_in(&name("plate"), &scope).unwrap());
        rebuilds_shape(
            &edited(&model, &[("size", 18.0)]),
            &trimmed(&corners, 18.0).0,
        );
    }
}

#[test]
fn no_limit_passes_on_a_part_without_what_shapes_its_print() {
    let block = Solid::block(mm(20.0), mm(20.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
    let limits = |part: &Part| {
        vec![
            Requirement::volume_at_least(part, Volume::mm3(1999.0)).unwrap(),
            Requirement::volume_at_most(part, Volume::mm3(2100.0)).unwrap(),
            Requirement::fits_in(part, (mm(21.0), mm(21.0), mm(6.0))).unwrap(),
        ]
    };
    let names = [
        "sole_volume_at_least",
        "sole_volume_at_most",
        "sole_fits_in_x",
        "sole_fits_in_y",
        "sole_fits_in_z",
    ];
    let plain = Part::new("sole", &block).unwrap();
    let narrowed = plain.with_relief(Relief::By(mm(0.3))).unwrap();
    let whole = design(vec![narrowed.clone()], vec![], limits(&narrowed));
    assert!(whole.clone().verify(&Exceptions::none()).is_err());
    let seam = Seam::new(
        Plane::facing((ZERO, ZERO, ZERO), Direction::X).unwrap(),
        Joint::Flat,
    );
    let split = Part::split("sole", &block, vec![seam.unwrap()]).unwrap();
    let halves = design(vec![split.clone()], vec![], limits(&split));
    for (design, option, missing) in [
        (whole, None, "without its first-layer relief"),
        (
            halves,
            Some("without the seams"),
            "without the seams that split it",
        ),
    ] {
        let (lost, model) = losses(&design);
        let start = usize::from(option.is_some());
        assert_eq!(lost.len(), start + names.len(), "{lost:#?}");
        if let Some(option) = option {
            assert!(lost[0].why.contains(option), "{}", lost[0].why);
        } else {
            assert!(
                model.parts()[0]
                    .print_settings
                    .as_ref()
                    .unwrap()
                    .first_layer_relief
                    .is_some()
            );
        }
        let rebuilt = model.rebuild().unwrap();
        for (own, name) in lost[start..].iter().zip(names) {
            let id = model.requirement_id(&key(name)).unwrap();
            assert_eq!(own.of, ItemId::Requirement(id));
            assert!(own.why.contains(missing), "{}", own.why);
            assert_eq!(status(rebuilt.model(), name), Status::Unchecked);
        }
        let mut checks = model.requirements().map(|(own, _)| &own.check);
        assert!(checks.all(|own| *own == Check::Outside));
    }

    // options that leave the shape alone keep the limits
    let turned = plain
        .with_print(Move::turn(degrees(90.0), Direction::X))
        .unwrap()
        .with_plate(1)
        .unwrap();
    let (lost, model) = losses(&design(vec![turned.clone()], vec![], limits(&turned)));
    let [plate] = &lost[..] else {
        panic!("{lost:#?}")
    };
    assert!(plate.why.contains("no option `plate`"), "{}", plate.why);
    let rebuilt = model.rebuild().unwrap();
    for name in names {
        assert_eq!(status(rebuilt.model(), name), Status::Measured);
    }
}

#[test]
fn a_mouth_that_leaves_the_stock_ever_so_slowly_is_refused() {
    let mut scope = ParamScope::new();
    let factor = scope.declare("factor", 0.0, 0.0..=1e10).unwrap();
    let stock = Solid::cylinder(mm(8.0), mm(10.0), (ZERO, ZERO, ZERO)).unwrap();
    let mouth = Dim::from(mm(10.0)) + Dim::from(mm(1e-10)) * &factor;
    assert_eq!(mouth.value(), mm(10.0));
    let drill = Drill::blind_dim((ZERO, ZERO, mouth), -Direction::Z, mm(2.0), mm(3.0));
    refused(
        &stock.drill_dim(drill).unwrap(),
        &scope,
        "leaves the stock entry plane",
    );
}

#[test]
fn every_input_with_the_name_of_a_parameter_has_its_value() {
    let input = |name: &str, size: f64| Input::new(name, InputValue::Quantity(mm(size).into()));
    let shown = |design: &Design| -> Vec<String> {
        let inputs = design.inputs().iter();
        inputs
            .map(|own| format!("{}={}", own.name(), own.value()))
            .collect()
    };
    let [(scope, a), _] = two_scopes();
    let block = Solid::block_dim(&a, mm(5.0), mm(5.0), (ZERO, ZERO, ZERO)).unwrap();
    let plain = design(vec![Part::new("bar", &block).unwrap()], vec![], vec![]);
    for sizes in [[10.0, 12.0], [12.0, 10.0]] {
        let fault = plain
            .clone()
            .with_inputs(sizes.map(|size| input("a", size)).into())
            .with_parameters(&scope)
            .unwrap_err();
        assert_eq!(fault.code, FaultCode::BadOptions);
        assert!(
            fault
                .to_string()
                .contains("its input a is 12mm, and the parameter is 10mm"),
            "{fault}"
        );
    }
    let own = plain
        .with_inputs(vec![input("a", 10.0), input("a", 10.0)])
        .with_parameters(&scope)
        .unwrap();
    assert_eq!(shown(&own), ["a=10mm"]);
    let own = own.with_inputs(vec![input("a", 10.0), input("c", 1.0), input("a", 12.0)]);
    assert_eq!(shown(&own), ["a=10mm", "c=1mm"]);
}

#[test]
fn a_boss_on_a_diagonal_chamfer_face_is_refused_when_parameters_can_move_it() {
    let add_bevel_boss = |block: Solid| -> Solid {
        let block = block.named("plate").unwrap();
        let edge = block
            .named_edges(
                &FaceName::feature("plate").side(0, 4),
                &FaceName::feature("plate").end(),
            )
            .unwrap();
        let beveled = block
            .chamfer(&edge, mm(4.0))
            .unwrap()
            .with_new_faces_named("bevel", &block)
            .unwrap();
        let face = beveled.named_faces(&FaceName::feature("bevel")).unwrap();
        let round = Loop::circle(mm(1.0)).unwrap().drawing();
        beveled.boss(face, &round, mm(2.0)).unwrap()
    };

    let mut shift_scope = ParamScope::new();
    let y_pos = shift_scope
        .declare("y_pos", mm(10.0), mm(10.0)..=mm(30.0))
        .unwrap();
    let shifted =
        Solid::block_dim(mm(20.0), mm(20.0), mm(20.0), (ZERO, &y_pos, mm(-10.0))).unwrap();
    refused(
        &add_bevel_boss(shifted),
        &shift_scope,
        "a parameter could move the middle of the face",
    );

    let mut depth_scope = ParamScope::new();
    let depth = depth_scope
        .declare("depth", mm(20.0), mm(20.0)..=mm(40.0))
        .unwrap();
    let sized = Solid::block_dim(mm(20.0), &depth, mm(20.0), (ZERO, mm(10.0), mm(-10.0))).unwrap();
    refused(
        &add_bevel_boss(sized),
        &depth_scope,
        "a parameter could move the middle of the face",
    );
}
