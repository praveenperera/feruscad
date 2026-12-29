//! Compare edited shared plans with independently constructed SDK geometry.
use feruscad::{
    Axis, CornerJoin, Design, DimRow, Direction, Formula, Loop, Name, ParamScope, ParametricModel,
    Part, Path, Point2, Point3, Printer, Requirement, Solid, Status, Volume, degrees, mm,
};
use feruscad_files::parametric::{FirstWork, PatternOp, PlannedLoop, Work};

fn capture(solid: &Solid, scope: &ParamScope) -> ParametricModel {
    let part = Part::new("sample", solid).unwrap();
    let limit = Requirement::volume_at_most(&part, Volume::mm3(100.)).unwrap();
    Design::new(&Printer::unmeasured(), vec![part], vec![], vec![limit])
        .unwrap()
        .with_parameters(scope)
        .unwrap()
        .to_parametric()
        .unwrap()
        .into_complete()
        .unwrap()
}

#[track_caller]
fn compare(model: &ParametricModel, solid: &Solid) {
    let built = model.rebuild().unwrap();
    let actual = &built.parts()[0].single_body().unwrap().solid;
    // Face traversal order and the conversion from flats to radius can
    // differ by floating-point roundoff. Compare unrounded kernel measures.
    let volume = solid.volume().in_mm3();
    assert!(
        (volume - actual.volume()).abs() < 1e-10,
        "{volume} vs {}",
        actual.volume()
    );
    let bounds = solid.bounds();
    assert!(actual.bounds().low.distance_to(bounds.low().into()) < 1e-12);
    assert!(actual.bounds().high.distance_to(bounds.high().into()) < 1e-12);
    assert!(actual.centroid().distance_to(solid.centroid().into()) < 1e-12);
    let mut checked = false;
    for (rule, status) in built.model().requirements() {
        if rule.name.as_str() == "sample_volume_at_most" {
            checked = true;
            if volume > 100. {
                assert!(matches!(status, Status::Failed { .. }));
                continue;
            }
        }
        assert_eq!(status, &Status::Measured, "{}", rule.name);
    }
    assert!(checked);
}

fn edit(model: &ParametricModel, name: &str, value: Formula) -> ParametricModel {
    model.with_parameter(&name.parse().unwrap(), value).unwrap()
}

fn refused(model: &ParametricModel, name: &str, value: Formula) {
    if let Ok(edited) = model.with_parameter(&name.parse().unwrap(), value) {
        assert!(edited.rebuild().is_err(), "accepted invalid {name}");
    }
}

#[derive(Clone, Copy, Debug)]
enum Pattern {
    Row,
    Grid,
    Circle,
    Arc,
    Cut,
    Join,
}

fn copies(
    kind: Pattern,
    n: i32,
    pitch: f64,
    radius: f64,
    sweep: f64,
) -> feruscad::Result<(Solid, ParamScope)> {
    let mut scope = ParamScope::new();
    let count = scope.declare_count("copies", n, 0..=16)?;
    let spacing = scope.declare("pitch", mm(pitch), mm(-20.)..=mm(20.))?;
    let r = scope.declare("radius", mm(radius), mm(0.)..=mm(3.))?;
    let angle = scope.declare("sweep", degrees(sweep), degrees(-400.)..=degrees(400.))?;
    let seed = Solid::cylinder_dim(&r, mm(5.), (mm(6.), mm(0.), mm(-1.)))?;
    let row = DimRow {
        along: Direction::X,
        count: count.dim(),
        spacing: spacing.dim(),
    };
    let axis = Axis {
        through: Point3::new(mm(-2.), mm(1.), mm(0.)),
        direction: Direction::Z,
    };
    let solid = match kind {
        Pattern::Row => seed.in_row_dim(row)?,
        Pattern::Grid => seed.in_grid_dim(
            row,
            DimRow {
                along: -Direction::Y,
                count: 2_f64.into(),
                spacing: &spacing / 2.,
            },
        )?,
        Pattern::Circle => seed.in_circle_dim(axis, &count)?,
        Pattern::Arc => seed.in_arc_dim(axis, &count, &angle)?,
        Pattern::Cut | Pattern::Join => {
            let plate = Solid::block(mm(30.), mm(30.), mm(2.), Point3::ORIGIN)?;
            let tool = seed.in_circle_dim(axis, &count)?;
            if matches!(kind, Pattern::Join) {
                plate.join(&tool)?
            } else {
                plate.cut(&tool)?
            }
        }
    };
    Ok((solid, scope))
}

#[test]
fn bodies_and_tools_follow_count_spacing_radius_and_sweep() {
    for kind in [
        Pattern::Row,
        Pattern::Grid,
        Pattern::Circle,
        Pattern::Arc,
        Pattern::Cut,
        Pattern::Join,
    ] {
        let (solid, scope) = copies(kind, 3, 8., 1., 120.).unwrap();
        let model = capture(&solid, &scope);
        let step = model.parts()[0].single_body().unwrap().then.last().unwrap();
        let Work::Pattern(plan) = &step.work else {
            panic!("{kind:?}")
        };
        assert!(match kind {
            Pattern::Cut => matches!(plan.op, PatternOp::Cut(_)),
            Pattern::Join => matches!(plan.op, PatternOp::Join(_)),
            _ => matches!(plan.op, PatternOp::Body),
        });
        assert_eq!(
            model
                .parameters()
                .integer_bounds(&"copies".parse().unwrap()),
            Some(&(0..=16))
        );
        compare(&model, &solid);
        let next = edit(&model, "copies", Formula::number(4.));
        compare(&next, &copies(kind, 4, 8., 1., 120.).unwrap().0);
        let next = edit(&next, "pitch", Formula::mm(-10.));
        let next = edit(&next, "radius", Formula::mm(1.4));
        let next = edit(&next, "sweep", Formula::degrees(-180.));
        compare(&next, &copies(kind, 4, -10., 1.4, -180.).unwrap().0);
        if matches!(kind, Pattern::Arc) {
            compare(
                &edit(&model, "sweep", Formula::degrees(360.)),
                &copies(kind, 3, 8., 1., 360.).unwrap().0,
            );
        }
    }
}

#[test]
fn invalid_pattern_edits_are_refused() {
    for kind in [Pattern::Row, Pattern::Arc] {
        let (solid, scope) = copies(kind, 1, 0., 1., -360.).unwrap();
        compare(&capture(&solid, &scope), &solid);
    }
    for (kind, n, step, angle, key, value) in [
        (Pattern::Circle, 0, 8., 120., "copies", Formula::number(0.)),
        (Pattern::Grid, 3, 0., 120., "pitch", Formula::mm(0.)),
        (Pattern::Row, 3, 1e-6, 120., "pitch", Formula::mm(1e-6)),
        (Pattern::Arc, 3, 8., 0., "sweep", Formula::degrees(0.)),
        (Pattern::Arc, 3, 8., 361., "sweep", Formula::degrees(361.)),
    ] {
        let (solid, scope) = copies(kind, 3, 8., 1., 120.).unwrap();
        let model = capture(&solid, &scope);
        assert!(copies(kind, n, step, 1., angle).is_err());
        refused(&model, key, value);
        refused(&model, "copies", Formula::number(2.5));
    }
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    Path,
    Slot,
    Regular,
    Union,
    Cut,
    Common,
    Offset(CornerJoin),
}

fn profile(shape: Shape, size: f64, n: i32, d: f64) -> feruscad::Result<(Solid, ParamScope)> {
    let mut scope = ParamScope::new();
    let width = scope.declare("width", mm(size), mm(-1.)..=mm(12.))?;
    let sides = scope.declare_count("sides", n, 1..=12)?;
    let distance = scope.declare("distance", mm(d), mm(-10.)..=mm(10.))?;
    let drawing = match shape {
        Shape::Path => Path::start(Point2::ORIGIN)?
            .line_dim((&width, mm(0.)))?
            .arc_dim((&width + mm(2.), mm(2.)), (&width, mm(4.)))?
            .line((mm(0.), mm(4.)))?
            .close()?
            .drawing(),
        Shape::Slot => Loop::slot_dim((mm(-3.), mm(1.)), (mm(5.), mm(3.)), &width)?.drawing(),
        Shape::Regular => Loop::regular_dim(&sides, &width)?.drawing(),
        Shape::Offset(join) => Loop::rectangle_dim(&width, mm(8.))?
            .drawing()
            .offset_dim(&distance, join)?,
        Shape::Union | Shape::Cut | Shape::Common => {
            let a = Loop::rectangle_dim(&width, mm(8.))?.drawing();
            let b = Loop::circle(mm(3.))?.drawing().moved((mm(3.), mm(0.5)))?;
            match shape {
                Shape::Union => a.join(&b)?,
                Shape::Cut => a.cut(&b)?,
                _ => a.common(&b)?,
            }
        }
    };
    Ok((drawing.moved((mm(2.), mm(-1.)))?.extrude(mm(2.))?, scope))
}

#[test]
fn outlines_and_planar_operations_rebuild_after_edits() {
    for shape in [
        Shape::Path,
        Shape::Slot,
        Shape::Regular,
        Shape::Union,
        Shape::Cut,
        Shape::Common,
        Shape::Offset(CornerJoin::Round),
        Shape::Offset(CornerJoin::Bevel),
        Shape::Offset(CornerJoin::Miter),
    ] {
        let (solid, scope) = profile(shape, 5., 5, 1.).unwrap();
        let model = capture(&solid, &scope);
        let FirstWork::Pad { sketch, .. } = &model.parts()[0].single_body().unwrap().first.work
        else {
            panic!()
        };
        assert!(matches!(sketch.outline(), PlannedLoop::Profile2d(_)));
        compare(&model, &solid);
        let wider = edit(&model, "width", Formula::mm(8.));
        compare(&wider, &profile(shape, 8., 5, 1.).unwrap().0);
        let next = edit(&wider, "sides", Formula::number(6.));
        let next = edit(&next, "distance", Formula::mm(-0.75));
        compare(&next, &profile(shape, 8., 6, -0.75).unwrap().0);
    }
}

#[test]
fn invalid_profiles_are_refused() {
    for join in [CornerJoin::Round, CornerJoin::Miter, CornerJoin::Bevel] {
        let shape = Shape::Offset(join);
        let (solid, scope) = profile(shape, 5., 5, 1.).unwrap();
        assert!(profile(shape, 5., 5, 1e-6).is_err());
        refused(&capture(&solid, &scope), "distance", Formula::mm(1e-6));
    }
    for (shape, w, n, key, value) in [
        (Shape::Slot, 0., 5, "width", Formula::mm(0.)),
        (Shape::Regular, 5., 2, "sides", Formula::number(2.)),
        (Shape::Path, 0., 5, "width", Formula::mm(0.)),
        (Shape::Union, -1., 5, "width", Formula::mm(-1.)),
        // The right edge touches the circle at a single point.
        (Shape::Cut, 12., 5, "width", Formula::mm(12.)),
    ] {
        let (solid, scope) = profile(shape, 5., 5, 1.).unwrap();
        assert!(profile(shape, w, n, 1.).is_err());
        refused(&capture(&solid, &scope), key, value);
    }
}

#[test]
fn unsupported_curves_do_not_disappear() {
    let path = Path::start(Point2::ORIGIN)
        .unwrap()
        .curve((mm(1.), mm(-1.)), (mm(3.), mm(-1.)), (mm(4.), mm(0.)))
        .unwrap()
        .line((mm(2.), mm(4.)))
        .unwrap();
    let solid = path
        .close()
        .unwrap()
        .drawing()
        .offset(mm(0.2))
        .unwrap()
        .extrude(mm(2.))
        .unwrap();
    assert!(matches!(
        solid.to_parametric(&Name::new("spline").unwrap()),
        Err(feruscad::ParametricError::Unrepresentable { .. })
    ));
}

#[test]
fn nested_operations_keep_shared_drivers_and_zero_offset() {
    fn build(width: f64, distance: f64) -> (Solid, ParamScope) {
        let mut scope = ParamScope::new();
        let w = scope.declare("width", mm(width), mm(1.)..=mm(4.)).unwrap();
        let d = scope
            .declare("distance", mm(distance), mm(-0.25)..=mm(0.25))
            .unwrap();
        let ring = Loop::rectangle(mm(20.), mm(12.)).unwrap().drawing();
        let slot = Loop::slot_dim((mm(-3.), mm(0.)), (mm(3.), mm(0.)), &w)
            .unwrap()
            .drawing();
        let holes = slot
            .moved((mm(0.), mm(-3.)))
            .unwrap()
            .join(&slot.moved((mm(0.), mm(3.))).unwrap())
            .unwrap();
        let cut = ring
            .cut(&holes)
            .unwrap()
            .offset_dim(&d, CornerJoin::Round)
            .unwrap();
        (cut.extrude(mm(2.)).unwrap(), scope)
    }
    let (solid, scope) = build(2., 0.);
    let model = capture(&solid, &scope);
    compare(&model, &solid);
    let changed = edit(
        &edit(&model, "distance", Formula::mm(0.25)),
        "width",
        Formula::mm(3.),
    );
    compare(&changed, &build(3., 0.25).0);
}

#[test]
fn literal_spacing_and_sweep_remain_editable() {
    let seed = Solid::block(mm(2.), mm(3.), mm(4.), Point3::new(mm(7.), mm(2.), mm(0.))).unwrap();
    let row = |pitch| {
        seed.in_row(feruscad::Row {
            along: Direction::Y,
            count: 3,
            spacing: mm(pitch),
        })
        .unwrap()
    };
    let arc = |angle| seed.in_arc(-Direction::Z, 3, degrees(angle)).unwrap();
    for (initial, expected, label, formula) in [
        (row(-9.), row(7.), "_spacing", Formula::mm(7.)),
        (arc(-180.), arc(360.), "_sweep", Formula::degrees(360.)),
    ] {
        let model = capture(&initial, &ParamScope::new());
        compare(&model, &initial);
        let (key, _) = model
            .parameters()
            .formulas()
            .iter()
            .find(|(key, _)| key.as_str().ends_with(label))
            .unwrap();
        compare(&model.with_parameter(key, formula).unwrap(), &expected);
    }
}
