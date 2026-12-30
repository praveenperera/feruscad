//! Differential checks against fresh SDK builds, including edits inside tools.

use feruscad::{
    Axis, Design, Dim, Direction, FaceName, Formula, Length, LoftOptions, Loop, Name,
    OperationKind, ParamScope, ParametricModel, Part, Plane, Point3, Printer, Resize, Solid, Wire,
    degrees, faces, mm,
};
use feruscad_files::parametric::{
    FirstWork, Operand, PlannedPath3D, PlannedShape, PlannedShapeOp, Work,
};

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn capture(solid: &Solid, scope: &ParamScope) -> ParametricModel {
    let part = Part::new("sample", solid).unwrap();
    Design::new(&Printer::unmeasured(), vec![part], vec![], vec![])
        .unwrap()
        .with_parameters(scope)
        .unwrap()
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap()
}

#[track_caller]
fn same(model: &ParametricModel, fresh: &Solid) {
    let rebuilt = model.rebuild().unwrap();
    let [part] = rebuilt.parts() else {
        panic!("one part")
    };
    let actual = &part.single_body().unwrap().solid;
    let expected = fresh.kernel();
    let gap = (actual.volume() - expected.volume()).abs();
    assert!(
        gap < 1e-8,
        "volume {} vs {}",
        actual.volume(),
        expected.volume()
    );
    for (a, b) in [
        (actual.bounds().low, expected.bounds().low),
        (actual.bounds().high, expected.bounds().high),
        (actual.centroid(), expected.centroid()),
    ] {
        assert!(a.distance_to(b) < 1e-9, "{a:?} vs {b:?}");
    }
}

fn edit(model: &ParametricModel, name: &str, value: Formula) -> ParametricModel {
    model.with_parameter(&name.parse().unwrap(), value).unwrap()
}

fn refused(model: &ParametricModel, name: &str, value: Formula) {
    if let Ok(edited) = model.with_parameter(&name.parse().unwrap(), value) {
        assert!(edited.rebuild().is_err(), "accepted invalid {name}");
    }
}

fn block() -> Solid {
    Solid::block(mm(24.), mm(20.), mm(14.), at(2., -3., 1.)).unwrap()
}

fn generated(kind: OperationKind, r: Dim<Length>) -> Solid {
    use OperationKind::*;
    let center = at(2., 3., -4.);
    let disk = || Loop::circle_dim(&r).unwrap().drawing();
    match kind {
        Cone => Solid::cone_dim(mm(4.), &r, mm(9.), center),
        Sphere => Solid::sphere_dim(&r, center),
        Torus => Solid::torus_dim(mm(6.), &r, center),
        Revolve => {
            let plane = Plane::level(mm(3.)).unwrap();
            let axis = Axis {
                through: at(1., 0., 3.),
                direction: Direction::Y,
            };
            disk()
                .moved((mm(6.), mm(-1.)))
                .unwrap()
                .revolve_on(plane, axis, degrees(145.))
        }
        Loft => {
            let sections = [
                (
                    Loop::circle(mm(3.)).unwrap().drawing(),
                    Plane::level(mm(-5.)).unwrap(),
                ),
                (
                    disk(),
                    Plane::facing(at(1., -1., 0.), Direction::Z).unwrap(),
                ),
                (
                    Loop::circle(mm(4.)).unwrap().drawing(),
                    Plane::level(mm(6.)).unwrap(),
                ),
            ];
            Solid::loft(&sections, &LoftOptions::default())
        }
        Pipe => {
            let wire = Wire::lines(&[center, at(2., 3., 2.), at(4., 3., 7.)]).unwrap();
            Solid::pipe_along_dim(&wire, &r)
        }
        Hull => {
            let ball = Solid::sphere_dim(&r, center).unwrap();
            let cone = Solid::cone(mm(3.), mm(0.), mm(4.), at(-4., 0., 0.)).unwrap();
            Solid::hull(&[ball, cone])
        }
        _ => unreachable!(),
    }
    .unwrap()
}

#[test]
fn generators_as_stock_and_as_boolean_tools() {
    use OperationKind::*;
    let mut scope = ParamScope::new();
    let r = scope.declare("radius", mm(1.5), mm(0.)..=mm(4.)).unwrap();
    let blank = Solid::block(mm(32.), mm(32.), mm(32.), Point3::ORIGIN).unwrap();
    for kind in [Cone, Sphere, Torus, Revolve, Loft, Pipe, Hull] {
        let original = generated(kind, (&r).into());
        assert_eq!(original.construction().operation(), Some(kind));
        let model = capture(&original, &scope);
        assert!(matches!(
            model.parts()[0].single_body().unwrap().first.work,
            FirstWork::Shape(_)
        ));
        let cut = capture(&blank.cut(&original).unwrap(), &scope);
        let body = cut.parts()[0].single_body().unwrap();
        assert!(matches!(
            &body.then[0].work,
            Work::Boolean {
                tool: Operand::Shape(_),
                ..
            }
        ));
        for value in [1.5, 2.25] {
            let fresh = generated(kind, mm(value).into());
            let check = |plan: &ParametricModel, expected: &Solid| {
                if value == 1.5 {
                    same(plan, expected);
                } else {
                    same(&edit(plan, "radius", Formula::mm(value)), expected);
                }
            };
            check(&model, &fresh);
            check(&cut, &blank.cut(&fresh).unwrap());
        }
        refused(&model, "radius", Formula::mm(-1.));
        refused(&cut, "radius", Formula::mm(-1.));
    }
}

#[test]
fn cone_dimensions_and_center_follow_equations() {
    let mut scope = ParamScope::new();
    let base = scope.declare("base", mm(4.), mm(0.)..=mm(8.)).unwrap();
    let height = scope.declare("height", mm(10.), mm(0.)..=mm(20.)).unwrap();
    let cone = Solid::cone_dim(&base, mm(0.), &height, (&base / 2., mm(3.), -&height)).unwrap();
    let plan = capture(&cone, &scope);
    same(&plan, &cone);
    for (b, h) in [(5., 10.), (4., 14.), (6., 12.)] {
        let changed = edit(
            &edit(&plan, "base", Formula::mm(b)),
            "height",
            Formula::mm(h),
        );
        same(
            &changed,
            &Solid::cone(mm(b), mm(0.), mm(h), at(b / 2., 3., -h)).unwrap(),
        );
    }
    refused(&plan, "base", Formula::mm(0.));
    refused(&plan, "height", Formula::mm(0.));
}

#[test]
fn revolution_angle_and_torus_radii_are_independent() {
    let mut scope = ParamScope::new();
    let angle = scope
        .declare("sweep", degrees(90.), degrees(0.)..=degrees(400.))
        .unwrap();
    let section = Loop::rectangle(mm(2.), mm(4.))
        .unwrap()
        .moved((mm(5.), mm(0.)))
        .unwrap()
        .drawing();
    let plane = Plane::facing(at(0., 3., 0.), -Direction::Y)
        .unwrap()
        .with_x(Direction::X)
        .unwrap();
    let axis = Axis {
        through: at(0., 3., 0.),
        direction: Direction::Z,
    };
    let turned = section.revolve_on_dim(plane, axis, &angle).unwrap();
    let model = capture(&turned, &scope);
    same(&model, &turned);
    for a in [177., 360.] {
        same(
            &edit(&model, "sweep", Formula::degrees(a)),
            &section.revolve_on(plane, axis, degrees(a)).unwrap(),
        );
    }
    for a in [0., 361.] {
        refused(&model, "sweep", Formula::degrees(a));
    }

    let mut scope = ParamScope::new();
    let ring = scope.declare("ring", mm(5.), mm(1.)..=mm(9.)).unwrap();
    let torus = Solid::torus_dim(&ring, mm(2.), Point3::ORIGIN).unwrap();
    let model = capture(&torus, &scope);
    same(&model, &torus);
    same(
        &edit(&model, "ring", Formula::mm(7.)),
        &Solid::torus(mm(7.), mm(2.), Point3::ORIGIN).unwrap(),
    );
    refused(&model, "ring", Formula::mm(2.));
}

#[test]
fn pipe_keeps_the_authored_arc_and_refuses_a_straightened_arc() {
    let make = |y| {
        let path = Wire::arc(at(-8., 0., 1.), at(0., y, 1.), at(8., 0., 1.)).unwrap();
        Solid::pipe_along(&path, mm(1.)).unwrap()
    };
    let pipe = make(5.);
    let plan = capture(&pipe, &ParamScope::new());
    let body = plan.parts()[0].single_body().unwrap();
    let FirstWork::Shape(PlannedShape::Pipe {
        path: PlannedPath3D::Arc(points),
        ..
    }) = &body.first.work
    else {
        panic!("expected arc")
    };
    let through = points[1][1].parameters().pop_first().unwrap();
    same(&plan, &pipe);
    same(&edit(&plan, through.as_str(), Formula::mm(8.)), &make(8.));
    refused(&plan, through.as_str(), Formula::mm(0.));
}

#[test]
fn transformed_stock_and_nested_hull_tool() {
    let make = |offset: Dim<Length>, factor: Dim<f64>| {
        Solid::cone(mm(4.), mm(2.), mm(6.), at(2., 1., 0.))
            .unwrap()
            .mirrored_dim(Direction::X, offset)
            .unwrap()
            .scaled_dim(factor, 0.75, 1.5, Some(at(1., 2., 3.).into()))
            .unwrap()
    };
    let tool = |cone: Solid| {
        let ball = Solid::sphere(mm(2.), at(-5., 0., 4.)).unwrap();
        let hull = Solid::hull(&[cone, ball]).unwrap();
        block().join(&hull).unwrap()
    };
    let mut scope = ParamScope::new();
    let offset = scope.declare("plane", mm(3.), mm(-10.)..=mm(10.)).unwrap();
    let factor = scope.declare("scale", 1.25, 0.0..=3.).unwrap();
    let stock = make(offset.into(), factor.into());
    let model = capture(&stock, &scope);
    let nested = capture(&tool(stock.clone()), &scope);
    let body = model.parts()[0].single_body().unwrap();
    assert!(matches!(
        body.then[0].work.shape_op(),
        Some(PlannedShapeOp::Mirror(_))
    ));
    assert!(matches!(
        body.then[1].work.shape_op(),
        Some(PlannedShapeOp::Resize { about: Some(_), .. })
    ));
    same(&model, &stock);
    same(&nested, &tool(stock));
    for (p, k) in [(1., 1.25), (3., 1.6), (-2., 0.8)] {
        let changed = |m| {
            edit(
                &edit(m, "plane", Formula::mm(p)),
                "scale",
                Formula::number(k),
            )
        };
        let fresh = make(mm(p).into(), k.into());
        same(&changed(&model), &fresh);
        same(&changed(&nested), &tool(fresh));
    }
    refused(&model, "scale", Formula::number(0.));
    refused(&model, "plane", Formula::degrees(5.));
    refused(&nested, "scale", Formula::number(-1.));
}

#[test]
fn walls_and_signed_offsets_in_chains() {
    use OperationKind::*;
    let make = |kind, size: Dim<Length>| {
        let stock = block().named("wall-stock").unwrap();
        let top = stock
            .named_faces(&FaceName::feature("wall-stock").end())
            .unwrap();
        let wall = match kind {
            Shell => stock.shell_dim(top, size),
            Hollow => stock.hollow_dim(size),
            Offset => stock.offset_dim(size),
            _ => unreachable!(),
        }
        .unwrap();
        wall.mirrored(Plane::level(mm(3.)).unwrap()).unwrap()
    };
    let mut scope = ParamScope::new();
    let size = scope.declare("size", mm(1.25), mm(-20.)..=mm(20.)).unwrap();
    for kind in [Shell, Hollow, Offset] {
        let wall = make(kind, (&size).into());
        let plan = capture(&wall, &scope);
        same(&plan, &wall);
        let edited = if kind == Offset { -0.75 } else { 2. };
        same(
            &edit(&plan, "size", Formula::mm(edited)),
            &make(kind, mm(edited).into()),
        );
        refused(
            &plan,
            "size",
            Formula::mm(if kind == Offset { -15. } else { 0. }),
        );
    }
}

#[test]
fn legacy_resize_and_mirror_keep_their_original_semantics() {
    let mut scope = ParamScope::new();
    let width = scope.declare("width", mm(6.), mm(4.)..=mm(12.)).unwrap();
    let stock = |w| Solid::block_dim(w, mm(4.), mm(5.), at(9., 2., 1.)).unwrap();
    let sizes = Resize::x(mm(12.)).and_z(mm(8.)).in_proportion();
    let plane = Plane::facing(at(1., 0., 0.), Direction::X).unwrap();
    let make = |w: Dim<Length>| stock(w).resized(sizes).unwrap().with_mirror(plane).unwrap();
    let made = make(width.into());
    let model = capture(&made, &scope);
    same(&model, &made);
    same(
        &edit(&model, "width", Formula::mm(9.)),
        &make(mm(9.).into()),
    );
}

#[test]
fn unsupported_options_cannot_become_complete_models() {
    let check = |solid: Solid, why: &str| {
        let error = solid
            .to_parametric(&Name::new("part").unwrap())
            .unwrap_err();
        assert!(error.to_string().contains(why), "{error}");
        assert!(!error.transfers().is_empty());
    };
    let stock = block();
    let top = stock.find_faces(&faces().facing(Direction::Z)).unwrap();
    check(stock.shell(top, mm(1.)).unwrap(), "FaceName");
    let circle = Loop::circle(mm(2.)).unwrap().drawing();
    let sections = [
        (circle.clone(), Plane::ground()),
        (circle, Plane::level(mm(6.)).unwrap()),
    ];
    let options = LoftOptions {
        end_point: Some(at(0., 0., 10.)),
        ..Default::default()
    };
    check(Solid::loft(&sections, &options).unwrap(), "loft");
    let path = Wire::circle(mm(8.), Direction::Z).unwrap();
    check(Solid::pipe_along(&path, mm(1.)).unwrap(), "pipe");
    let tool = Solid::sphere(mm(2.), at(17., 0., 0.))
        .unwrap()
        .simplified()
        .unwrap();
    check(Solid::hull(&[stock, tool]).unwrap(), "without a simplify");
}

#[test]
fn single_arm_pipe_preserves_both_sweeps() {
    let mut scope = ParamScope::new();
    let wall = scope.declare("wall", mm(0.75), mm(0.)..=mm(3.)).unwrap();
    let arm = feruscad::PipeArm {
        path: Wire::lines(&[at(1., -3., 1.), at(1., -3., 15.)]).unwrap(),
        bore: mm(5.),
    };
    let arms = [arm];
    let made = Solid::pipe_dim(&arms, wall).unwrap();
    let model = capture(&made, &scope);
    same(&model, &made);
    same(
        &edit(&model, "wall", Formula::mm(1.5)),
        &Solid::pipe(&arms, mm(1.5)).unwrap(),
    );
    refused(&model, "wall", Formula::mm(0.));
}

#[test]
fn shell_tracks_both_named_caps() {
    let stock = block().named("open-stock").unwrap();
    let face = FaceName::feature("open-stock");
    let openings = [face.start(), face.end()];
    let mut scope = ParamScope::new();
    let wall = scope.declare("wall", mm(1.), mm(0.)..=mm(3.)).unwrap();
    let tube = stock.shell_named(&openings, wall).unwrap();
    let model = capture(&tube, &scope);
    same(&model, &tube);
    let body = model.parts()[0].single_body().unwrap();
    let Some(PlannedShapeOp::Shell { open_faces, .. }) = body.then[0].work.shape_op() else {
        panic!("expected shell")
    };
    assert_eq!(open_faces.len(), 2);
    same(
        &edit(&model, "wall", Formula::mm(2.)),
        &stock.shell_named(&openings, mm(2.)).unwrap(),
    );
}

#[test]
fn loft_section_heights_and_holes_are_kept() {
    let make = |h| {
        let section = |r| {
            Loop::circle(mm(r))
                .unwrap()
                .with_holes(&[Loop::circle(mm(1.)).unwrap()])
                .unwrap()
        };
        let sections = [
            (section(5.), Plane::ground()),
            (section(3.), Plane::level(mm(h)).unwrap()),
        ];
        Solid::loft(&sections, &Default::default()).unwrap()
    };
    let model = capture(&make(10.), &ParamScope::new());
    let (height, _) = model
        .parameters()
        .formulas()
        .iter()
        .find(|(key, _)| key.as_str().ends_with("_plane_z"))
        .unwrap();
    same(&model, &make(10.));
    same(&edit(&model, height.as_str(), Formula::mm(15.)), &make(15.));
}
