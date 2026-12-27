use std::io::Read;

use feruscad_kernel::{
    Affine, Affine2, BoxPosition, Direction, Drawing, Loop, Path, Plane, Profile, Tolerance, V3,
    block, v2, v3,
};
use zip::ZipArchive;

use super::edges::edges_of;
use super::object::Depth;
use super::shape::Shape;
use super::tools::{Removal, Tool, removals};
use super::*;
use crate::history::sketch::{Element, Rule, Sketched};
use crate::history::{CutDepth, Origin, Primitive, PrimitiveKind, Prism, Similarity};

fn ground(height: f64) -> Plane {
    Plane::new(v3(0.0, 0.0, height), Direction::X, Direction::Z).unwrap()
}

fn prism(outline: Loop, height: f64) -> Prism {
    Prism {
        drawing: Arc::new(feruscad_kernel::Profile::new(outline).unwrap().into()),
        plane: ground(0.0),
        height,
    }
}

/// A plate with a round notch in one side and a round corner
fn notched() -> Loop {
    let mut path = Path::start(v2(0.0, 0.0)).unwrap();
    path.line_to(v2(30.0, 0.0)).unwrap();
    path.line_to(v2(30.0, 10.0)).unwrap();
    path.arc_through(v2(25.0, 15.0), v2(30.0, 20.0)).unwrap();
    path.line_to(v2(30.0, 30.0)).unwrap();
    path.line_to(v2(8.0, 34.0)).unwrap();
    path.arc_through(v2(2.0, 31.0), v2(0.0, 25.0)).unwrap();
    path.close().unwrap()
}

#[test]
fn edges_have_the_numbers_that_freecad_gives_them() {
    // FreeCAD 1.0 has its edges with these numbers at these places, three for each side
    let wanted = [
        (1, v3(0.0, 0.0, 2.0)),
        (2, v3(30.0, 0.0, 2.0)),
        (3, v3(15.0, 0.0, 0.0)),
        (4, v3(15.0, 0.0, 4.0)),
        (5, v3(30.0, 10.0, 2.0)),
        (6, v3(30.0, 5.0, 0.0)),
        (7, v3(30.0, 5.0, 4.0)),
        (9, v3(25.0, 15.0, 0.0)),
        (13, v3(30.0, 25.0, 4.0)),
        (14, v3(8.0, 34.0, 2.0)),
        (17, v3(0.0, 25.0, 2.0)),
        // the last side has both of its upright edges from the others
        (20, v3(0.0, 12.5, 0.0)),
        (21, v3(0.0, 12.5, 4.0)),
    ];
    let edges = edges_of(&Shape::Prism(prism(notched(), 4.0))).unwrap();
    assert_eq!(edges.len(), 21);
    for (number, middle) in wanted {
        let own = edges.iter().find(|own| own.number == number).unwrap();
        assert!((own.places[1] - middle).len() < 1e-9, "{number}: {own:?}");
    }

    let size = v3(8.0, 6.0, 3.0);
    let place = Placement::STILL;
    let kind = PrimitiveKind::Block { size };
    let edges = edges_of(&Shape::Primitive(Primitive { kind, place })).unwrap();
    let found = edges.iter().find(|own| own.number == 7).unwrap();
    assert_eq!(found.places[1], v3(8.0, 6.0, 1.5));
    assert_eq!(edges.len(), 12);
}

#[test]
fn the_rules_of_a_sketch_say_what_the_drawing_means() {
    // a slot with round ends around the origin
    let mut path = Path::start(v2(-10.0, -5.0)).unwrap();
    path.line_to(v2(10.0, -5.0)).unwrap();
    path.arc_through(v2(15.0, 0.0), v2(10.0, 5.0)).unwrap();
    path.line_to(v2(-10.0, 5.0)).unwrap();
    path.arc_through(v2(-15.0, 0.0), v2(-10.0, -5.0)).unwrap();
    let slot = prism(path.close().unwrap(), 4.0);
    let sketched = Sketched::of(&slot.drawing).unwrap();
    assert_eq!((sketched.elements.len(), sketched.freedom), (4, 0));
    let count =
        |is_it: fn(&Rule) -> bool| sketched.rules.iter().filter(|own| is_it(&own.rule)).count();
    assert_eq!(count(|own| matches!(own, Rule::Tangent { .. })), 4);
    // one size says how wide it is and another one how long
    let sizes: Vec<&Rule> = sketched
        .rules
        .iter()
        .map(|own| &own.rule)
        .filter(|own| {
            matches!(
                own,
                Rule::DistanceX(..)
                    | Rule::DistanceY(..)
                    | Rule::Length(..)
                    | Rule::Radius(..)
                    | Rule::Diameter(..)
                    | Rule::Angle(..)
            )
        })
        .collect();
    assert_eq!(sizes.len(), 2, "{sizes:?}");
    assert!(sizes.contains(&&Rule::Radius(1, 5.0)), "{sizes:?}");
}

#[test]
fn a_mirror_and_a_factor_go_down_to_the_sketch() {
    let wedge = Loop::polygon(&[v2(0.0, 0.0), v2(20.0, 0.0), v2(5.0, 12.0)]).unwrap();
    let history = History::prism(prism(wedge, 6.0));
    let mirror = Affine {
        x: v3(-2.0, 0.0, 0.0),
        y: v3(0.0, 2.0, 0.0),
        z: v3(0.0, 0.0, 2.0),
        origin: v3(1.0, 0.0, 0.0),
    };
    let shape = Shape::of(&history, Similarity::new(mirror).unwrap()).unwrap();
    let Shape::Prism(own) = shape else {
        panic!("{shape:?}");
    };
    assert_eq!(own.height, 12.0);
    let normal = own.plane.normal().vector();
    assert!((normal - v3(0.0, 0.0, 1.0)).len() < 1e-12, "{normal:?}");
    let mut corners: Vec<V3> = Sketched::of(&own.drawing)
        .unwrap()
        .elements
        .iter()
        .map(|own| match own.element {
            Element::Line { from, .. } => from,
            ref other => panic!("{other:?}"),
        })
        .map(|at| own.plane.to_world(at))
        .collect();
    corners.sort_by(|a, b| a.x.total_cmp(&b.x));
    let wanted = [v3(-39.0, 0.0, 0.0), v3(-9.0, 24.0, 0.0), v3(1.0, 0.0, 0.0)];
    for (found, wanted) in corners.iter().zip(wanted) {
        assert!((*found - wanted).len() < 1e-9, "{corners:?}");
    }
}

#[test]
fn holes_are_pockets_from_the_face_that_they_enter() {
    let rod = |x: f64, low: f64, high: f64| {
        let place = Placement::onto(ground(low));
        let mut map = place.map();
        map.origin.x = x;
        let place = Placement::new(map).unwrap();
        let kind = PrimitiveKind::Cylinder {
            radius: 2.0,
            height: high - low,
        };
        Tool::of(&Shape::Primitive(Primitive { kind, place })).unwrap()
    };
    // a plate from 0 to 10
    let room = crate::history::corners_of(feruscad_kernel::Bounds {
        low: v3(-50.0, -50.0, 0.0),
        high: v3(50.0, 50.0, 10.0),
    });
    let tools = vec![
        rod(0.0, -5.0, 15.0),
        rod(20.0, -1.0, 11.0),
        // it would overlap the first one in their sketch
        rod(1.0, -5.0, 15.0),
        rod(-20.0, 7.0, 30.0),
        rod(-30.0, -8.0, 4.0),
    ];
    let found: Vec<(f64, Depth, usize)> = removals(tools, &room, CutDepth::AsDrawn)
        .into_iter()
        .map(|own| match own {
            Removal::Pocket { prism, depth } => (
                prism.plane.origin().z,
                depth,
                prism.drawing.profiles().len(),
            ),
            Removal::Groove(own) => panic!("{own:?}"),
        })
        .collect();
    // nobody said that the first ones go through all of the plate, however thick it gets
    let through = Depth::Through { is_inferred: true };
    let wanted = [
        (10.0, through, 2),
        (10.0, through, 1),
        (10.0, Depth::Blind(-3.0), 1),
        (0.0, Depth::Blind(4.0), 1),
    ];
    assert_eq!(found, wanted);
}

#[test]
fn what_only_looks_meant_is_marked_as_a_guess() {
    let circle = |x: f64, y: f64, radius: f64| {
        let own = Loop::circle(radius).unwrap();
        own.moved(Affine2::shift(x, y)).unwrap()
    };
    // two holes that happen to be equally wide, and one that is not
    let outline = Loop::polygon(&[v2(0.0, 0.0), v2(60.0, 0.0), v2(60.0, 40.0), v2(0.0, 40.0)]);
    let holes = vec![
        circle(10.0, 12.0, 3.0),
        circle(40.0, 25.0, 3.0),
        circle(25.0, 9.0, 4.0),
    ];
    let drawing: Drawing = Profile::with_holes(outline.unwrap(), holes).unwrap().into();
    let sketched = Sketched::of(&drawing).unwrap();
    let origin_of = |wanted: fn(&Rule) -> bool| {
        let found = sketched.rules.iter().filter(|own| wanted(&own.rule));
        found.map(|own| own.origin).collect::<Vec<_>>()
    };
    // the radii are in the drawing, and that two of them belong together is not
    let is_equal = |own: &Rule| matches!(own, Rule::Equal(..));
    assert_eq!(origin_of(is_equal), [Origin::Inferred]);
    let is_wide = |own: &Rule| matches!(own, Rule::Diameter(..));
    assert_eq!(origin_of(is_wide), [Origin::Authored; 2]);
    let is_joined = |own: &Rule| matches!(own, Rule::Coincident(..));
    assert_eq!(origin_of(is_joined), [Origin::Authored; 4]);
    let is_level = |own: &Rule| matches!(own, Rule::Horizontal(_) | Rule::Vertical(_));
    assert_eq!(origin_of(is_level), [Origin::Inferred; 4]);
    let is_size = |own: &Rule| matches!(own, Rule::DistanceX(..) | Rule::DistanceY(..));
    assert!(
        origin_of(is_size)
            .iter()
            .all(|own| *own == Origin::Generated)
    );

    let plate = Arc::new(
        drawing
            .clone()
            .on(ground(0.0))
            .extrude(10.0, Tolerance::STANDARD)
            .unwrap(),
    );
    let drill = Prism {
        drawing: Arc::new(Drawing::from(Profile::new(circle(50.0, 8.0, 2.0)).unwrap())),
        plane: ground(-1.0),
        height: 12.0,
    };
    let tool = drill.drawing.as_ref().clone().on(drill.plane);
    let tool = tool.extrude(drill.height, Tolerance::STANDARD).unwrap();
    let made = Arc::new(plate.cut(&tool).unwrap());
    let base = History::prism(Prism {
        drawing: Arc::new(drawing),
        plane: ground(0.0),
        height: 10.0,
    });
    let written = |history: &History| {
        let body = FcstdBody {
            name: "plate".parse().unwrap(),
            solid: &made,
            history,
            paint: FcstdPaint::Plain,
        };
        let part = FcstdPart {
            name: "plate".parse().unwrap(),
            place: Placement::STILL,
            bodies: vec![body],
        };
        let model = FcstdModel {
            name: "model".parse().unwrap(),
            parts: vec![part],
        };
        let file = write_fcstd(&model).unwrap();
        let mut archive = ZipArchive::new(Cursor::new(file.bytes)).unwrap();
        let mut text = String::new();
        let mut document = archive.by_name("Document.xml").unwrap();
        document.read_to_string(&mut text).unwrap();
        (file.bodies[0].clone(), text)
    };
    let tools = || vec![History::prism(drill.clone())];
    let drawn = History::cut(&base, tools(), plate.bounds(), &made);
    let (report, text) = written(&drawn);
    assert_eq!(report.inferred_through_pockets, 1);
    let named = text.matches("<Constrain Name=\"inferred_").count();
    assert_eq!(named, report.inferred_constraints);
    assert!(named < report.constraints);
    assert_eq!(text.matches("<Constrain Name=\"inferred_equal_").count(), 1);
    // the same hole of somebody who said that it goes through
    let said = History::cut_through(&base, tools(), plate.bounds(), &made);
    assert_eq!(written(&said).0.inferred_through_pockets, 0);
}

#[test]
fn a_document_without_a_body_is_refused() {
    let part = |bodies| FcstdPart {
        name: "part".parse().unwrap(),
        place: Placement::STILL,
        bodies,
    };
    let written = |parts| {
        write_fcstd(&FcstdModel {
            name: "model".parse().unwrap(),
            parts,
        })
    };
    assert!(matches!(written(vec![]), Err(FcstdWriteError::Empty)));
    assert!(matches!(
        written(vec![part(vec![])]),
        Err(FcstdWriteError::Empty)
    ));

    let size = v3(1.0, 2.0, 3.0);
    let solid = Arc::new(block(size, BoxPosition::Corner(v3(0.0, 0.0, 0.0))).unwrap());
    let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
    let body = FcstdBody {
        name: "body".parse().unwrap(),
        solid: &solid,
        history: &history,
        paint: FcstdPaint::Plain,
    };
    let [report] = &written(vec![part(vec![body])]).unwrap().bodies[..] else {
        panic!("one body");
    };
    assert_eq!((report.form(), report.features), (FcstdForm::Fixed, 0));
    assert_eq!(report.fixed, [FixedReason::Step("mesh")]);
    assert!((report.volume - 6.0).abs() < 1e-12);
}
