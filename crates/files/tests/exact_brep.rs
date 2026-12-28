//! The same trimmed round faces in every exact format, upright and tilted
//!
//! All the writers share one recovery, so a seam or a pole that moves for the sake of one format
//! shows here in the others

use std::sync::Arc;

use feruscad_files::{
    FcstdBody, FcstdCache, FcstdModel, FcstdPaint, FcstdPart, FixedReason, History, IgesAssembly,
    ParasolidAssembly, ParasolidSchema, PartName, RoundFaces, StepChild, StepGroup, StepPart,
    StepSchema, read_fcstd, read_iges, read_parasolid, read_step, write_fcstd, write_iges,
    write_parasolid_xb, write_parasolid_xt, write_step,
};
use feruscad_kernel::{
    Affine, BoxPosition, Direction, ORIGIN, Placement, RingOptions, RoundOptions, Solid, Tolerance,
    V3, block, cone, cylinder, sphere, v3,
};

/// What a format keeps of the round faces of a part
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kept {
    Exact,
    Facets,
}

use Kept::{Exact, Facets};

struct Case {
    name: &'static str,
    solid: Solid,
    /// How many of its faces are round
    round: usize,
    /// All faces of the exact body
    faces: usize,
    step: Kept,
    fcstd: Kept,
}

fn brick(size: V3, at: V3) -> Solid {
    block(size, BoxPosition::Corner(at)).unwrap()
}

fn rod(radius: f64, height: f64, axis: Direction, at: V3) -> Solid {
    let options = RoundOptions {
        at,
        axis,
        ..Default::default()
    };
    cylinder(radius, height, options).unwrap()
}

fn taper(bottom: f64, top: f64, height: f64, at: V3) -> Solid {
    let options = RoundOptions {
        at,
        ..Default::default()
    };
    cone(bottom, top, height, options).unwrap()
}

/// All of space above a height, tilted about the x axis
fn above(height: f64, degrees: f64) -> Solid {
    brick(v3(60., 60., 60.), v3(-30., -30., 0.))
        .moved(Affine::turn_x(degrees).then(Affine::shift(v3(0., 0., height))))
        .unwrap()
}

fn balls() -> Vec<Case> {
    let ball = sphere(5., RingOptions::default()).unwrap();
    let octant = brick(v3(12., 12., 12.), ORIGIN);
    let quarter = brick(v3(12., 12., 24.), v3(0., 0., -12.));
    let seven = ball.cut(&octant).unwrap();
    let room = brick(v3(14., 14., 14.), v3(-7., -7., -7.));
    let case = |name, solid, round, faces, fcstd| Case {
        name,
        solid,
        round,
        faces,
        step: Exact,
        fcstd,
    };
    vec![
        case("octant cavity", room.cut(&seven).unwrap(), 1, 10, Facets),
        case("octant cut", seven, 1, 4, Facets),
        case("quarter cut", ball.cut(&quarter).unwrap(), 1, 3, Facets),
        case("quarter", ball.intersect(&quarter).unwrap(), 1, 3, Facets),
        case("half", ball.cut(&above(0., 0.)).unwrap(), 1, 2, Exact),
        case(
            "bored",
            ball.cut(&rod(2., 14., Direction::Z, v3(0., 0., -7.)))
                .unwrap(),
            2,
            2,
            Exact,
        ),
    ]
}

fn cones() -> Vec<Case> {
    let small = taper(5., 0., 10., ORIGIN);
    let large = taper(10., 0., 20., ORIGIN);
    let pin = rod(5., 20., Direction::Z, ORIGIN)
        .union(&taper(5., 0., 10., v3(0., 0., 20.)))
        .unwrap();
    let through = |z| rod(0.8, 30., Direction::Y, v3(0., -15., z));
    let slot = brick(v3(10., 1., 2.), v3(3., -0.5, -1.));
    let notch = brick(v3(20., 3., 6.), v3(0., -1.5, -3.));
    let case = |name, solid, round, faces, step, fcstd| Case {
        name,
        solid,
        round,
        faces,
        step,
        fcstd,
    };
    vec![
        case("cone", small.clone(), 1, 2, Exact, Exact),
        case(
            "cone hole",
            small.cut(&through(3.)).unwrap(),
            2,
            3,
            Exact,
            Facets,
        ),
        case("slot", small.cut(&slot).unwrap(), 1, 6, Facets, Facets),
        case("notch", large.cut(&notch).unwrap(), 1, 6, Facets, Facets),
        case("pin", pin.clone(), 2, 3, Exact, Exact),
        case(
            "pin hole",
            pin.cut(&through(23.)).unwrap(),
            3,
            4,
            Exact,
            Facets,
        ),
    ]
}

fn slants() -> Vec<Case> {
    let shaft = rod(5., 40., Direction::Z, v3(0., 0., -20.));
    let both = shaft.cut(&above(8., 25.)).unwrap();
    let both = both.intersect(&above(-8., -20.)).unwrap();
    let frustum = taper(10., 0., 20., ORIGIN).cut(&above(6., 15.)).unwrap();
    let case = |name, solid, faces| Case {
        name,
        solid,
        round: 1,
        faces,
        step: Exact,
        fcstd: Facets,
    };
    vec![case("shaft", both, 3), case("frustum", frustum, 3)]
}

/// A ball between two flat cuts with a cone on one or both of its rims
fn shared_rims() -> Vec<Case> {
    let zone = sphere(5., RingOptions::default())
        .unwrap()
        .intersect(&brick(v3(20., 20., 7.), v3(-10., -10., -4.)))
        .unwrap()
        .union(&taper(4., 0., 8., v3(0., 0., 3.)))
        .unwrap();
    let along_x = rod(0.7, 40., Direction::X, v3(-20., 0., 5.));
    let along_y = rod(0.7, 40., Direction::Y, v3(0., -20., 5.));
    let below = rod(0.5, 40., Direction::Y, v3(0., -20., -6.));
    let twin = zone.union(&taper(0., 3., 6., v3(0., 0., -10.))).unwrap();
    let twin = twin.cut(&along_x).unwrap().cut(&below).unwrap();
    let case = |name, solid, round, faces, fcstd| Case {
        name,
        solid,
        round,
        faces,
        step: Exact,
        fcstd,
    };
    vec![
        case("rim hole x", zone.cut(&along_x).unwrap(), 3, 4, Facets),
        case("rim hole y", zone.cut(&along_y).unwrap(), 3, 4, Facets),
        case("rim", zone, 2, 3, Exact),
        case("two rims", twin, 5, 5, Facets),
    ]
}

/// Reading back turns the exact faces into facets again. A pole or a seam in a bad place makes the
/// reader keep the other part of a face, which is a far larger difference
fn same(what: &str, written: &Solid, read: &Solid) {
    assert_eq!(written.shell_count(), read.shell_count(), "{what}");
    assert_eq!(written.euler(), read.euler(), "{what}");
    let off = (read.volume() / written.volume() - 1.).abs();
    assert!(off < 0.005, "{what}: volume is off by {off}");
    let [a, b] = [written.bounds(), read.bounds()];
    let off = a.low.distance_to(b.low).max(a.high.distance_to(b.high));
    assert!(off < 0.05, "{what}: bounds are off by {off} mm");
}

fn step(what: &str, case: &Case, solid: &Solid) {
    let shape = solid.painted();
    for schema in [StepSchema::Ap214, StepSchema::Ap242] {
        let name: PartName = "part".parse().unwrap();
        let group = StepGroup {
            name: name.clone(),
            children: vec![StepChild::Part(StepPart {
                name,
                shape: &shape,
                places: vec![Placement::STILL],
            })],
        };
        let file = write_step(&group, RoundFaces::Exact, schema).unwrap();
        let kept = [file.curved.exact, file.curved.facets];
        match case.step {
            Exact => {
                assert_eq!(kept, [case.round, 0], "{what} in {schema:?}");
                assert_eq!(file.faces, case.faces, "{what} in {schema:?}");
            }
            Facets => assert_eq!(kept, [0, case.round], "{what} in {schema:?}"),
        }
        let model = read_step(file.into_text().as_bytes(), Tolerance::STANDARD).unwrap();
        assert_eq!(model.bodies.len(), 1);
        let read = model.bodies[0].solid().unwrap();
        same(&format!("{what} in {schema:?}"), solid, read);
    }
}

fn iges(what: &str, case: &Case, solid: &Solid) {
    let mut assembly = IgesAssembly::new();
    assembly.part("part".parse().unwrap(), solid);
    let file = write_iges(&assembly).unwrap_or_else(|e| panic!("{what} in IGES: {e}"));
    let report = &file.report;
    assert_eq!(
        [report.faces, report.analytic, report.faceted],
        [case.faces, case.faces, 0],
        "{what} in IGES"
    );
    let model = read_iges(file.into_text().as_bytes()).unwrap();
    assert!(model.report.losses.is_empty(), "{what} in IGES");
    assert_eq!(model.bodies.len(), 1);
    same(&format!("{what} in IGES"), solid, &model.bodies[0].solid);
}

fn parasolid(what: &str, case: &Case, solid: &Solid) {
    let shape = solid.painted();
    let input = ParasolidAssembly::part("part", &shape).unwrap();
    let text = write_parasolid_xt(&input, ParasolidSchema::V13006)
        .unwrap_or_else(|e| panic!("{what} in Parasolid: {e}"));
    let binary = write_parasolid_xb(&input, ParasolidSchema::V13006).unwrap();
    for (format, data) in [("XT", text.data.as_bytes()), ("XB", &binary.data)] {
        let model = read_parasolid(data).unwrap();
        assert!(model.report.missing.is_empty(), "{what} in {format}");
        assert_eq!(model.bodies.len(), 1);
        let body = &model.bodies[0];
        assert_eq!(body.faces.len(), case.faces, "{what} in {format}");
        same(&format!("{what} in {format}"), solid, &body.solid);
    }
}

fn fcstd(what: &str, case: &Case, solid: &Solid) {
    let solid = Arc::new(solid.clone());
    let history = History::fixed(solid.clone(), FixedReason::Imported);
    let name: PartName = "part".parse().unwrap();
    let body = FcstdBody {
        name: name.clone(),
        solid: &solid,
        history: &history,
        paint: FcstdPaint::Plain,
    };
    let part = FcstdPart {
        name: name.clone(),
        place: Placement::STILL,
        bodies: vec![body],
    };
    let model = FcstdModel {
        name,
        parts: vec![part],
    };
    let file = write_fcstd(&model).unwrap();
    let report = &file.bodies[0];
    match case.fcstd {
        Exact => assert_eq!(
            [report.curved_faces, report.planar_faces],
            [case.round, case.faces - case.round],
            "{what} in FCStd"
        ),
        Facets => assert_eq!(report.curved_faces, 0, "{what} in FCStd"),
    }
    let read = read_fcstd(&file.bytes).unwrap();
    let mut solids = read.objects.iter().filter_map(|o| match &o.cache {
        FcstdCache::Solids(solids) => Some(solids),
        _ => None,
    });
    let first = solids.next().unwrap();
    assert_eq!(first.len(), 1, "{what} in FCStd");
    same(&format!("{what} in FCStd"), &solid, &first[0]);
}

fn check(cases: Vec<Case>) {
    let tilt = Affine::turn_x(33.)
        .then(Affine::turn_z(21.))
        .then(Affine::shift(v3(3., 5., 7.)));
    for case in cases {
        for (turned, map) in [("upright", Affine::IDENTITY), ("tilted", tilt)] {
            let what = format!("{turned} {}", case.name);
            let solid = case.solid.moved(map).unwrap();
            step(&what, &case, &solid);
            iges(&what, &case, &solid);
            parasolid(&what, &case, &solid);
            fcstd(&what, &case, &solid);
        }
    }
}

#[test]
fn balls_with_corners_and_bores() {
    check(balls());
}

#[test]
fn cone_tips_beside_holes_slots_and_notches() {
    check(cones());
}

#[test]
fn slanted_cuts() {
    check(slants());
}

#[test]
fn a_cone_tip_finds_its_seam_before_the_ball_on_its_rim() {
    check(shared_rims());
}

#[test]
fn step_write_error_converts_into_iges_write_error() {
    use feruscad_files::{IgesWriteError, StepWriteError};
    use feruscad_kernel::Limit;

    assert!(matches!(
        IgesWriteError::from(StepWriteError::Empty),
        IgesWriteError::Empty
    ));
    let point = v3(1.0, 2.0, 3.0);
    assert!(matches!(
        IgesWriteError::from(StepWriteError::TooThin(point)),
        IgesWriteError::TooThin(at) if at == point
    ));
    assert!(matches!(
        IgesWriteError::from(StepWriteError::TooLarge { limit: 50 }),
        IgesWriteError::TooLarge
    ));
    assert!(matches!(
        IgesWriteError::from(StepWriteError::OverBudget(Limit::Triangles)),
        IgesWriteError::OverBudget(Limit::Triangles)
    ));
}
