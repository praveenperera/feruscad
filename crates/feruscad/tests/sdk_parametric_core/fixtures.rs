use feruscad::{
    Direction, FaceName, Loop, Name, OperationKind, Plane, Point3, PunchOptions, Solid, mm,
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
    assert_eq!(names, solid.face_names());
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
        Extrude => return drawing.extrude(mm(6.)).unwrap().named("pad").unwrap(),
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
    let [(parameter, _)] = &model
        .parameters()
        .formulas()
        .iter()
        .filter(|(_, f)| *f == Formula::mm(1.))
        .collect::<Vec<_>>()[..]
    else {
        panic!("expected a single 1 mm dimension for {kind:?}");
    };
    let edited = model.with_parameter(parameter, Formula::mm(2.)).unwrap();
    let expected = fixture(kind, 2.);
    let grown = (expected.volume().in_mm3() - solid.volume().in_mm3()).abs();
    let moved = expected.centroid().distance_to(solid.centroid());
    match kind {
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
    let last = body.members().last().unwrap().name;
    assert_eq!(
        model.affected_by(parameter).unwrap().features,
        [(part.name.clone(), body.name.clone(), last.clone())].into()
    );
}
