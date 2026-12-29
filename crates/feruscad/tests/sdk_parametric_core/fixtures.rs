use feruscad::{
    Direction, FaceName, Loop, Name, OperationKind, Plane, Point3, PunchOptions, Solid, Wire,
    degrees, mm,
};
use feruscad_files::parametric::{Formula, ParametricModel};

pub fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

pub fn plate() -> Solid {
    Solid::block(mm(30.), mm(20.), mm(10.), Point3::ORIGIN)
        .unwrap()
        .named("plate")
        .unwrap()
}

pub fn capture(solid: &Solid) -> ParametricModel {
    solid
        .to_parametric(&Name::new("test-part").unwrap())
        .unwrap()
        .into_complete()
        .unwrap()
}

#[track_caller]
pub fn equivalent(solid: &Solid, model: &ParametricModel) {
    let rebuilt = model.rebuild().unwrap();
    let [part] = rebuilt.parts() else {
        panic!("expected one part")
    };
    let actual = &part.single_body().unwrap().solid;
    let expected = solid.bounds();
    assert!(
        (actual.volume() - solid.volume().in_mm3()).abs() < 1e-2,
        "{} vs {}",
        actual.volume(),
        solid.volume()
    );
    assert!(actual.bounds().low.distance_to(expected.low().into()) < 1e-3);
    assert!(actual.bounds().high.distance_to(expected.high().into()) < 1e-3);
    assert!(actual.centroid().distance_to(solid.centroid().into()) < 1e-3);
    let names: Vec<_> = actual
        .face_names()
        .iter()
        .map(ToString::to_string)
        .collect();
    let mut expected_names = solid.face_names();
    // The IR also names each placement of the disjoint seed.
    if let Some(step) = model.parts()[0].single_body().unwrap().then.last()
        && matches!(step.work, feruscad_files::parametric::Work::Pattern(_))
    {
        expected_names.extend((0..solid.surface_count()).map(|i| format!("{}[{i}]", step.name)));
        expected_names.sort();
    }
    assert_eq!(names, expected_names);
}

fn fixture(kind: OperationKind, size: f64) -> Solid {
    use OperationKind::*;
    let r = mm(size);
    let at = at(0., 0., -6.);
    let cylinder = |at, h| {
        Solid::cylinder(r, mm(h), at)
            .unwrap()
            .named("post")
            .unwrap()
    };
    let stock = plate();
    let face = FaceName::feature("plate");
    let top = stock.named_faces(&face.end()).unwrap();
    let front = stock.named_edges(&face.end(), &face.side(0, 4)).unwrap();
    let drawing = Loop::circle(r).unwrap().drawing();
    let made = match kind {
        Block => {
            return Solid::block(mm(10.), mm(8.), r, at)
                .unwrap()
                .named("stock")
                .unwrap();
        }
        Cylinder => return cylinder(at, 8.),
        ThreadedRod | ThreadCutter => {
            let size = feruscad::ThreadSize {
                diameter: mm(12.),
                pitch: r,
                length: mm(8.),
                clearance: mm(0.2),
            };
            let build = if kind == ThreadedRod {
                Solid::threaded_rod
            } else {
                Solid::thread_cutter
            };
            return build(size, &Default::default())
                .unwrap()
                .named("thread")
                .unwrap();
        }
        Gear => {
            return feruscad::Gear::external(
                &feruscad::GearOptions::new(24, mm(1.5), mm(0.)),
                r,
                None,
            )
            .unwrap()
            .solid()
            .named("gear")
            .unwrap();
        }
        Spring => {
            return feruscad::CompressionSpring::new(
                feruscad::SpringWire::Round(r),
                mm(14.),
                5.,
                feruscad::SpringRise::Pitch(mm(4.)),
            )
            .wind()
            .unwrap()
            .solid()
            .unwrap()
            .named("spring")
            .unwrap();
        }
        Extrude => return drawing.extrude(mm(6.)).unwrap().named("pad").unwrap(),
        Cone => {
            return Solid::cone(r, mm(0.), mm(7.), at)
                .unwrap()
                .named("cone")
                .unwrap();
        }
        Sphere => return Solid::sphere(r, at).unwrap().named("ball").unwrap(),
        Torus => return Solid::torus(mm(5.), r, at).unwrap().named("ring").unwrap(),
        Revolve => {
            return drawing
                .moved((mm(5.), mm(0.)))
                .unwrap()
                .revolve_on(Plane::ground(), Direction::Y, degrees(150.))
                .unwrap()
                .named("turned")
                .unwrap();
        }
        Loft => {
            let end = Loop::circle(mm(3.)).unwrap().drawing();
            let sections = [
                (drawing, Plane::ground()),
                (end, Plane::level(mm(6.)).unwrap()),
            ];
            return Solid::loft(&sections, &Default::default())
                .unwrap()
                .named("loft")
                .unwrap();
        }
        Pipe => {
            let path = Wire::lines(&[at, Point3::ORIGIN]).unwrap();
            return Solid::pipe_along(&path, r).unwrap().named("pipe").unwrap();
        }
        Hull => {
            let ball = Solid::sphere(r, at).unwrap();
            let block = Solid::block(mm(4.), mm(4.), mm(4.), Point3::ORIGIN).unwrap();
            return Solid::hull(&[block, ball]).unwrap().named("hull").unwrap();
        }
        Mirror => return stock.mirrored(Plane::level(r).unwrap()).unwrap(),
        Resize => return stock.scaled(size, 1.5, 0.5, Some(at)).unwrap(),
        Shell => return stock.shell(&top, r).unwrap().named("wall").unwrap(),
        Hollow => return stock.hollow(r).unwrap().named("wall").unwrap(),
        Offset => return stock.offset(r).unwrap().named("outside").unwrap(),
        Join => return stock.join(&cylinder(Point3::ORIGIN, 8.)).unwrap(),
        Cut => return stock.cut(&cylinder(at, 12.)).unwrap(),
        Common => return stock.common(&cylinder(at, 12.)).unwrap(),
        Drill => stock.drill(feruscad::Drill::through(Point3::ORIGIN, -Direction::Z, r)),
        Pocket => stock.pocket(&top, &drawing, mm(3.)),
        Boss => stock.boss(&top, &drawing, mm(3.)),
        Punch => stock.punch(
            &drawing,
            Plane::level(mm(5.)).unwrap(),
            &PunchOptions::default(),
        ),
        Fillet => stock.fillet(&front, r),
        Chamfer => stock.chamfer(&front, r),
        Row | Grid | Circle => {
            let seed = Solid::cylinder(mm(1.), mm(8.), Point3::new(mm(8.), mm(0.), mm(0.)))
                .unwrap()
                .named("post")
                .unwrap();
            let count = size as usize + 2;
            let row = feruscad::Row {
                along: Direction::X,
                count,
                spacing: mm(6.),
            };
            return match kind {
                Row => seed.in_row(row),
                Grid => seed.in_grid(
                    row,
                    feruscad::Row {
                        along: Direction::Y,
                        count: 2,
                        ..row
                    },
                ),
                _ => seed.in_circle(Direction::Z, count),
            }
            .unwrap();
        }
        Move => {
            let bore = feruscad::Drill::through(Point3::ORIGIN, -Direction::Z, mm(3.));
            let bored = stock.drill(bore).unwrap();
            let bored = bored.with_new_faces_named("detail", &stock).unwrap();
            return bored.moved(Point3::new(r, mm(0.), mm(0.))).unwrap();
        }
        _ => panic!("missing replay fixture for {kind:?}"),
    }
    .unwrap();
    made.with_new_faces_named("detail", &stock).unwrap()
}

pub fn edit_and_replay(kind: OperationKind) {
    let solid = fixture(kind, 1.);
    assert_eq!(solid.construction().operation(), Some(kind));
    let model = capture(&solid);
    equivalent(&solid, &model);
    let part = &model.parts()[0];
    let pattern = matches!(
        kind,
        OperationKind::Row | OperationKind::Grid | OperationKind::Circle
    );
    let value = |size: f64| {
        if pattern {
            Formula::number(size + 2.)
        } else if kind == OperationKind::Resize {
            Formula::number(size)
        } else {
            Formula::mm(size)
        }
    };
    let [(parameter, _)] = &model
        .parameters()
        .formulas()
        .iter()
        .filter(|(_, f)| *f == value(1.))
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected a single driver for {kind:?}");
    };
    let edited = model.with_parameter(parameter, value(2.)).unwrap();
    let expected = fixture(kind, 2.);
    let grown = (expected.volume().in_mm3() - solid.volume().in_mm3()).abs();
    let moved = expected.centroid().distance_to(solid.centroid());
    match kind {
        OperationKind::Mirror => assert!(grown < 1e-6 && (moved.in_mm() - 2.).abs() < 1e-6),
        OperationKind::Move => assert!(grown < 1e-6 && (moved.in_mm() - 1.).abs() < 1e-6),
        _ => assert!(grown > 0.1, "{kind:?}"),
    }
    equivalent(&expected, &edited);
    let body = part.single_body().unwrap();
    let id = model.body_id(&part.name, &body.name).unwrap();
    assert_eq!(edited.body_id(&part.name, &body.name), Some(id));
    for step in body.members() {
        let id = model.feature_id(&part.name, &body.name, step.name).unwrap();
        assert_eq!(
            edited.feature_id(&part.name, &body.name, step.name),
            Some(id)
        );
    }
    if pattern {
        assert!(matches!(
            body.then.last().unwrap().work,
            feruscad_files::parametric::Work::Pattern(_)
        ));
    }
    let last = body.members().last().unwrap().name;
    assert_eq!(
        model.affected_by(parameter).unwrap().features,
        [(part.name.clone(), body.name.clone(), last.clone())].into()
    );
}
