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

fn document(solid: &Arc<Solid>, history: &History, place: Placement) -> FcstdFile {
    let body = FcstdBody {
        name: "pin".parse().unwrap(),
        solid,
        history,
        paint: FcstdPaint::Plain,
    };
    let part = FcstdPart {
        name: "fixture".parse().unwrap(),
        place,
        bodies: vec![body],
    };
    write_fcstd(&FcstdModel {
        name: "example".parse().unwrap(),
        parts: vec![part],
    })
    .unwrap()
}

fn shape_text(bytes: &[u8]) -> String {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("Shape.Shape.brp")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn cached(doc: &FcstdRead) -> &[Solid] {
    doc.objects
        .iter()
        .find_map(|o| match &o.cache {
            FcstdCache::Solids(solids) => Some(solids.as_slice()),
            _ => None,
        })
        .expect("saved solids")
}

#[test]
fn fixed_round_faces_keep_their_seams_and_placement() {
    use crate::history::Outcome;
    use feruscad_kernel::cylinder;

    // the tiny tilt used to produce a real token too long for the OCCT reader
    let pin = cylinder(10., 8., Default::default()).unwrap();
    let pin = Arc::new(pin.moved(Affine::turn_x(1e-13)).unwrap());
    let history = History::fixed(Arc::clone(&pin), FixedReason::Step("STEP"));
    let place = Placement::shift(v3(12., 0., 1.)).unwrap();
    let file = document(&pin, &history, place);
    assert_eq!(file.bytes, document(&pin, &history, place).bytes);
    let report = &file.bodies[0];
    assert_eq!(
        (report.form(), report.curved_faces, report.planar_faces),
        (FcstdForm::Fixed, 1, 2)
    );
    let text = shape_text(&file.bytes);
    assert!(text.contains("CN ") && text.contains("Curve2ds 4\n"));
    assert!(text.split_ascii_whitespace().all(|w| w.len() <= 30));
    let doc = read_fcstd(&file.bytes).unwrap();
    let pin = doc.objects.iter().find(|o| o.label == "pin").unwrap();
    assert_eq!(
        pin.cache.transfer(),
        Some((Origin::Imported, Outcome::Fixed))
    );
    assert_eq!(doc.objects[pin.parent.unwrap()].label, "fixture");
    assert_eq!(pin.place, place);
    let [shape] = cached(&doc) else {
        panic!("one pin")
    };
    assert_eq!(shape.face_count(), 3);
    assert!((shape.volume() - 800. * std::f64::consts::PI).abs() < 3.);
    assert!(shape.bounds().low.distance_to(v3(2., -10., 1.)) < 0.01);
    assert!(shape.bounds().high.distance_to(v3(22., 10., 9.)) < 0.01);
}

#[test]
fn an_unrecomputed_body_is_missing_even_when_its_sketch_has_a_cache() {
    use crate::history::Outcome;
    let p = prism(notched(), 5.);
    let solid = Arc::new(
        p.drawing
            .as_ref()
            .clone()
            .on(p.plane)
            .extrude(p.height, Tolerance::STANDARD)
            .unwrap(),
    );
    let file = document(&solid, &History::prism(p), Placement::STILL);
    let doc = read_fcstd(&file.bytes).unwrap();
    let body = doc
        .objects
        .iter()
        .find(|o| o.kind == "PartDesign::Body")
        .unwrap();
    assert_eq!(
        body.cache.transfer(),
        Some((Origin::Imported, Outcome::Missing))
    );
    assert!(
        doc.objects
            .iter()
            .any(|o| o.kind == "PartDesign::Pad" && matches!(o.cache, FcstdCache::Unrecomputed))
    );
    assert!(
        !doc.objects
            .iter()
            .any(|o| matches!(o.cache, FcstdCache::Solids(_)))
    );
}

#[test]
fn occt_caches_keep_splines_seams_and_locations() {
    // synthetic shapes written with OCP 7.9.3.1, one for each text version
    for (file, low) in [
        (&include_bytes!("samples/spline1.FCStd")[..], v3(0., 0., 0.)),
        (&include_bytes!("samples/shift3.FCStd")[..], v3(5., 6., 7.)),
    ] {
        let doc = read_fcstd(file).unwrap();
        let [shape] = cached(&doc) else {
            panic!("one box")
        };
        assert_eq!(shape.face_count(), 6);
        assert!((shape.volume() - 24.).abs() < 1e-8);
        assert_eq!(shape.bounds().low, low);
        assert_eq!(shape.bounds().high, low + v3(2., 3., 4.));
    }
    let doc = read_fcstd(include_bytes!("samples/cyl2.FCStd")).unwrap();
    let [shape] = cached(&doc) else {
        panic!("one cylinder")
    };
    assert_eq!(shape.face_count(), 3);
    assert!((shape.volume() - 250. * std::f64::consts::PI).abs() < 2.);
}

#[test]
fn a_compound_in_a_rotated_group_keeps_both_solids() {
    let a = block(v3(2., 3., 4.), BoxPosition::Corner(v3(0., 0., 0.))).unwrap();
    let b = a.moved(Affine::shift(v3(10., 0., 0.))).unwrap();
    let solid = Arc::new(a.union(&b).unwrap());
    let h = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
    let file = document(&solid, &h, Placement::new(Affine::turn_z(90.)).unwrap());
    let doc = read_fcstd(&file.bytes).unwrap();
    let shapes = cached(&doc);
    assert_eq!(shapes.len(), 2);
    assert!(
        shapes
            .iter()
            .all(|s| s.face_count() == 6 && (s.volume() - 24.).abs() < 1e-8)
    );
    for y in [0., 10.] {
        assert!(
            shapes
                .iter()
                .any(|s| s.bounds().low.distance_to(v3(-3., y, 0.)) < 1e-9)
        );
    }
}

#[test]
fn missing_cache_unsafe_archive_and_bad_records_are_distinct() {
    let xml = br#"<Document><Objects><Object type="Part::Feature" name="A"/></Objects>
    <ObjectData><Object name="A"><Properties>
    <Property name="Shape"><Part file="A.brp"/></Property>
    <Property name="Proxy"><Python file="script.py"/></Property>
    </Properties></Object></ObjectData></Document>"#;
    let zip = |name, data: &[u8]| zipped([("Document.xml", xml.as_slice()), (name, data)]).unwrap();
    let doc = read_fcstd(&zip("script.py", b"raise RuntimeError()")).unwrap();
    assert!(matches!(&doc.objects[0].cache,FcstdCache::Missing(s) if s=="A.brp"));
    assert!(matches!(
        read_fcstd(&zip("../A.brp", &[])),
        Err(FcstdReadError::Archive)
    ));
    let bomb = b"CASCADE Topology V1, (c) Matra-Datavision\nLocations 0 Curve2ds 0 Curves 100001";
    assert!(matches!(
        read_fcstd(&zip("A.brp", bomb)).unwrap().objects[0].cache,
        FcstdCache::Fault(FcstdShapeError::Limit)
    ));
    let bad=b"CASCADE Topology V3, (c) Open Cascade\nLocations 0 Curve2ds 0 Curves 0 Polygon3D 0 PolygonOnTriangulations 0 Surfaces 0 Triangulations 0 TShapes 1 Co 1100000 +1 0 * +1 0";
    assert!(matches!(
        read_fcstd(&zip("A.brp", bad)).unwrap().objects[0].cache,
        FcstdCache::Fault(FcstdShapeError::Bad)
    ));
}

#[test]
fn bad_and_non_solid_caches_leave_other_objects_in_place() {
    use crate::history::Outcome;
    let xml = br#"<Document><Objects>
    <Object name="Group" type="App::DocumentObjectGroup"/>
    <Object name="Frame" type="App::Part"/>
    <Object name="Body" type="PartDesign::Body"/>
    <Object name="Datum" type="PartDesign::Plane"/>
    <Object name="Empty" type="Part::Compound"/>
    <Object name="Broken" type="Part::Feature"/>
    <Object name="Box" type="Part::Feature"/>
    </Objects><ObjectData>
    <Object name="Group"><Properties>
    <Property name="Group"><LinkList><Link value="Box"/></LinkList></Property></Properties></Object>
    <Object name="Frame"><Properties>
    <Property name="Placement"><PropertyPlacement Px="10" Py="0" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/></Property>
    <Property name="Group"><LinkList><Link value="Box"/></LinkList></Property></Properties></Object>
    <Object name="Body"><Properties><Property name="Shape"><Part file="null.brp"/></Property></Properties></Object>
    <Object name="Datum"><Properties><Property name="Shape"><Part file="plane.brp"/></Property></Properties></Object>
    <Object name="Empty"><Properties><Property name="Shape"><Part file="empty.brp"/></Property></Properties></Object>
    <Object name="Broken"><Properties><Property name="Shape"><Part file="bad.brp"/></Property></Properties></Object>
    <Object name="Box"><Properties>
    <Property name="Placement"><PropertyPlacement Px="5.00000001" Py="6" Pz="7" Q0="0" Q1="0" Q2="0" Q3="1"/></Property>
    <Property name="Shape"><Part file="box.brp"/></Property></Properties></Object>
    </ObjectData></Document>"#;
    let mut archive = ZipArchive::new(Cursor::new(include_bytes!("samples/shift3.FCStd"))).unwrap();
    let mut shape = Vec::new();
    archive
        .by_name("PartShape.brp")
        .unwrap()
        .read_to_end(&mut shape)
        .unwrap();
    let header = "CASCADE Topology V3, (c) Open Cascade\nLocations 0 Curve2ds 2
        8 0 1 4 0 0 1 0 0 1 1 5 0 0 1 0 0 1 2 1
        Curves 0 Polygon3D 0 PolygonOnTriangulations 0
        Surfaces 1 1 0 0 0 0 0 1 1 0 0 0 1 0 Triangulations 0 TShapes 1";
    let plane = format!("{header} Fa 0 1e-7 1 0 1100000 * +1 0");
    let empty = format!("{header} Co 1100000 * +1 0");
    let zip = zipped([
        ("Document.xml", xml.as_slice()),
        ("null.brp", &[]),
        ("plane.brp", plane.as_bytes()),
        ("empty.brp", empty.as_bytes()),
        ("bad.brp", b"bad"),
        ("box.brp", &shape),
    ])
    .unwrap();
    let doc = read_fcstd(&zip).unwrap();
    let objects = &doc.objects;
    assert!(matches!(objects[2].cache, FcstdCache::Unrecomputed));
    assert!(matches!(objects[3].cache, FcstdCache::NotSolid));
    assert!(matches!(objects[4].cache, FcstdCache::NotSolid));
    assert!(matches!(
        objects[5].cache,
        FcstdCache::Fault(FcstdShapeError::Bad)
    ));
    assert_eq!(
        objects[5].cache.transfer(),
        Some((Origin::Imported, Outcome::Unsupported))
    );
    assert_eq!(
        (objects[6].groups.as_slice(), objects[6].parent),
        (&[0][..], Some(1))
    );
    let low = v3(15., 6., 7.);
    assert_eq!(objects[6].place.map().origin, low);
    assert_eq!(cached(&doc)[0].bounds().low, low);
}

#[test]
fn repeated_wire_samples_are_bounded_per_object() {
    let xml = br#"<Document><Objects><Object type="Part::Feature" name="A"/></Objects>
    <ObjectData><Object name="A"><Properties><Property name="Shape"><Part file="A.brp"/></Property>
    </Properties></Object></ObjectData></Document>"#;
    // a single large circle has over a thousand samples per use
    for (uses, repeats) in [(500, 200), (200, 1)] {
        let edges = "+5 0 -5 0 ".repeat(uses);
        let wires = "+4 0 ".repeat(repeats);
        let shape = format!(
            "CASCADE Topology V3, (c) Open Cascade
    Locations 0 Curve2ds 0 Curves 1 2 0 0 0 0 0 1 1 0 0 0 1 0 5000
    Polygon3D 0 PolygonOnTriangulations 0 Surfaces 1 1 0 0 0 0 0 1 1 0 0 0 1 0
    Triangulations 0 TShapes 6
    Ve 1e-7 5000 0 0 0 0 0101101 *
    Ed 1e-7 1 1 0 1 1 0 0 6.283185307179586 0 0101000 +6 0 -6 0 *
    Wi 0101100 {edges} *
    Fa 0 1e-7 1 0 1100000 {wires} *
    Sh 0101100 +3 0 *
    So 0101100 +2 0 * +1 0"
        );
        let zip = zipped([
            ("Document.xml", xml.as_slice()),
            ("A.brp", shape.as_bytes()),
        ])
        .unwrap();
        let doc = read_fcstd(&zip).unwrap();
        assert!(matches!(
            doc.objects[0].cache,
            FcstdCache::Fault(FcstdShapeError::Limit)
        ));
    }
}

#[test]
fn trimmed_arcs_and_indirect_axes_keep_the_material_side() {
    // OCP 7.9.3.1 saves trimmed arcs in the box and trimmed pcurves on the rim
    for (bytes, faces, volume) in [
        (
            &include_bytes!("samples/allfillet3.FCStd")[..],
            26,
            23.340849375,
        ),
        (&include_bytes!("samples/rim3.FCStd")[..], 4, 784.799523009),
        (
            &include_bytes!("samples/mirrcone3.FCStd")[..],
            3,
            408.407044967,
        ),
    ] {
        let doc = read_fcstd(bytes).unwrap();
        let [shape] = cached(&doc) else {
            panic!("one solid")
        };
        assert_eq!(shape.face_count(), faces);
        assert!((shape.volume() / volume - 1.).abs() < 0.003);
    }
}

#[test]
fn a_pocket_is_not_the_outside_of_a_ball() {
    use feruscad_kernel::sphere;
    let ball = sphere(5., Default::default()).unwrap();
    let tool = block(v3(8., 2., 2.), BoxPosition::Center(v3(4., 0., 0.))).unwrap();
    let solid = Arc::new(ball.cut(&tool).unwrap());
    let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
    let file = document(&solid, &history, Placement::STILL);
    // with just the clockwise trim OCCT returns a negative volume
    assert_eq!(file.bodies[0].curved_faces, 0);
    let doc = read_fcstd(&file.bytes).unwrap();
    assert!((cached(&doc)[0].volume() - solid.volume()).abs() < 1e-6);
}

#[test]
fn a_bore_between_curved_rims_has_two_smooth_faces() {
    use feruscad_kernel::{cylinder, torus};

    let shaft = cylinder(10., 20., Default::default()).unwrap();
    let cross = cylinder(2., 30., Default::default())
        .unwrap()
        .moved(Affine::turn_y(90.).then(Affine::shift(v3(-15., 0., 10.))))
        .unwrap();
    let ring = torus(10., 3., Default::default()).unwrap();
    let drill = cylinder(1., 12., Default::default())
        .unwrap()
        .moved(Affine::shift(v3(10., 0., -6.)))
        .unwrap();

    for (part, planes) in [
        (shaft.cut(&cross).unwrap(), 2),
        (ring.cut(&drill).unwrap(), 0),
    ] {
        let solid = Arc::new(part);
        let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
        let file = document(&solid, &history, Placement::STILL);
        let report = &file.bodies[0];
        assert_eq!((report.curved_faces, report.planar_faces), (2, planes));
        // one straight seam on the bore, one on each periodic outer direction
        assert_eq!(
            shape_text(&file.bytes).matches("CN ").count(),
            if planes == 0 { 3 } else { 2 }
        );
        let doc = read_fcstd(&file.bytes).unwrap();
        let [shape] = cached(&doc) else {
            panic!("one drilled part")
        };
        assert_eq!(shape.face_count(), planes + 2);
        assert!((shape.volume() / solid.volume() - 1.).abs() < 0.003);
    }
}

#[test]
fn assembly_joints_and_fem_members_have_separate_group_and_placement_links() {
    for (container, group) in [
        ("Assembly::AssemblyObject", "Assembly::JointGroup"),
        ("App::Part", "Fem::FemAnalysis"),
    ] {
        let xml = format!(
            r#"<Document><Objects>
        <Object name="Frame" type="{container}"/>
        <Object name="Group" type="{group}"/>
        <Object name="Member" type="Part::Feature"/>
        </Objects><ObjectData>
        <Object name="Group"><Properties>
        <Property name="Group"><LinkList><Link value="Member"/></LinkList></Property>
        </Properties></Object>
        <Object name="Frame"><Properties>
        <Property name="Group"><LinkList><Link value="Group"/><Link value="Member"/></LinkList></Property>
        <Property name="Placement"><PropertyPlacement Px="7" Py="0" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/></Property>
        </Properties></Object></ObjectData></Document>"#
        );
        let file = zipped([("Document.xml", xml.as_bytes())]).unwrap();
        let doc = read_fcstd(&file).unwrap();
        let member = &doc.objects[2];
        assert_eq!(
            (member.parent, member.groups.as_slice()),
            (Some(0), &[1][..])
        );
        assert_eq!(member.place.map().origin, v3(7., 0., 0.));
    }
}

#[test]
fn faulty_shapes_and_infinite_datum_lines_do_not_hide_a_good_box() {
    let mut zip = ZipArchive::new(Cursor::new(include_bytes!("samples/shift3.FCStd"))).unwrap();
    let mut shape = Vec::new();
    zip.by_name("PartShape.brp")
        .unwrap()
        .read_to_end(&mut shape)
        .unwrap();
    let header = "CASCADE Topology V3, (c) Open Cascade\nLocations 0 Curve2ds 0";
    let surface =
        format!("{header} Curves 0 Polygon3D 0 PolygonOnTriangulations 0 Surfaces 1 9 0 0 0 0");
    let line=format!("{header} Curves 1 1 0 0 0 1 0 0 Polygon3D 0 PolygonOnTriangulations 0 Surfaces 0 Triangulations 0
        TShapes 1 Ed 1e-7 1 1 0 1 1 0 -2e100 2e100 0 1101000 * +1 0");
    let one_row = format!("{surface} 1 1 1 2 2 2");
    let degree = format!("{surface} 200000 1 2 2 2 2");
    let excess = format!("{header} Curves 100001");
    let entries = [
        ("box.brp", shape.as_slice()),
        ("axis.brp", line.as_bytes()),
        ("shape.bin", b"\xff\0"),
        ("row.brp", one_row.as_bytes()),
        ("degree.brp", degree.as_bytes()),
        ("limit.brp", excess.as_bytes()),
    ];
    let objects = entries
        .iter()
        .map(|(name, _)| format!(r#"<Object name="{name}" type="Part::Feature"/>"#))
        .collect::<String>();
    let data=entries.iter().map(|(name,_)|format!(r#"<Object name="{name}"><Properties><Property name="Shape"><Part file="{name}"/></Property></Properties></Object>"#)).collect::<String>();
    let xml =
        format!("<Document><Objects>{objects}</Objects><ObjectData>{data}</ObjectData></Document>");
    let bytes = zipped(
        entries
            .into_iter()
            .chain([("Document.xml", xml.as_bytes())]),
    )
    .unwrap();
    let doc = read_fcstd(&bytes).unwrap();
    assert!((cached(&doc)[0].volume() - 24.).abs() < 1e-8);
    assert!(matches!(doc.objects[1].cache, FcstdCache::NotSolid));
    assert!(matches!(
        doc.objects[2].cache,
        FcstdCache::Fault(FcstdShapeError::Unsupported)
    ));
    for i in [3, 4] {
        assert!(matches!(
            doc.objects[i].cache,
            FcstdCache::Fault(FcstdShapeError::Bad)
        ));
    }
    assert!(matches!(
        doc.objects[5].cache,
        FcstdCache::Fault(FcstdShapeError::Limit)
    ));
}

#[test]
fn location_and_inverse_keep_shared_vertices_in_a_rotated_fusion() {
    // OCP 7.9.3.1 fused a 10 by 8 by 6 box with a rotated instance
    let doc = read_fcstd(include_bytes!("samples/fused3.FCStd")).unwrap();
    let [solid] = cached(&doc) else {
        panic!("one fused solid")
    };
    assert_eq!(solid.face_count(), 34);
    assert!((solid.volume() - 489.6921747618933).abs() < 1e-7);
}

#[test]
fn a_document_can_hold_twenty_saved_features_with_a_hundred_holes_each() {
    let doc = read_fcstd(include_bytes!("samples/holes3.FCStd")).unwrap();
    assert_eq!(doc.objects.len(), 20);
    for object in doc.objects {
        let FcstdCache::Solids(solids) = object.cache else {
            panic!("missing holes")
        };
        assert_eq!(solids.len(), 1);
        assert_eq!(solids[0].face_count(), 106);
        assert!((solids[0].volume() - 3857.522203923073).abs() < 5.);
    }
}

#[test]
fn coaxial_openings_keep_the_meridian_of_the_sphere() {
    use feruscad_kernel::{cylinder, sphere};
    let tool = cylinder(2., 40., Default::default())
        .unwrap()
        .moved(Affine::shift(v3(0., 0., -20.)))
        .unwrap();
    let part = sphere(8., Default::default()).unwrap().cut(&tool).unwrap();
    for angle in [0., 90.] {
        let solid = Arc::new(part.moved(Affine::turn_y(angle)).unwrap());
        let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
        let file = document(&solid, &history, Placement::STILL);
        assert_eq!(file.bodies[0].curved_faces, 2);
        assert_eq!(file.bodies[0].planar_faces, 0);
    }
}

#[test]
fn thread_arcs_and_their_traces_start_in_the_positive_period() {
    use feruscad_kernel::{ThreadSize, threaded_rod};
    let size = ThreadSize {
        diameter: 8.,
        pitch: 1.25,
        length: 3.75,
        clearance: 0.,
    };
    let solid = Arc::new(threaded_rod(size, &Default::default()).unwrap());
    let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
    let file = document(&solid, &history, Placement::STILL);
    let text = shape_text(&file.bytes);
    let edges: Vec<_> = text.split("\nEd\n").skip(1).collect();
    assert_eq!(edges.len(), 94);
    for edge in edges {
        for row in edge.lines().skip(1).take_while(|line| *line != "0") {
            let start: f64 = row
                .split_ascii_whitespace()
                .rev()
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            assert!(start >= 0., "{row}");
        }
    }
}

#[test]
fn levels_and_layers_do_not_move_their_members() {
    let mut zip = ZipArchive::new(Cursor::new(include_bytes!("samples/patch.FCStd"))).unwrap();
    let mut shape = Vec::new();
    zip.by_name("Box.brp")
        .unwrap()
        .read_to_end(&mut shape)
        .unwrap();
    let read = |frame: &str, extension: &str, extra: &str| {
        let xml = format!(
            r#"<Document><Objects>
        <Object name="Level" type="App::GeometryPython"/>
        <Object name="Layer" type="App::FeaturePython"/>
        <Object name="Group" type="App::DocumentObjectGroup"/>
        <Object name="Frame" type="{frame}"/>
        <Object name="Other" type="{extra}"/>
        <Object name="Wall" type="Part::FeaturePython"/>
        </Objects><ObjectData>
        <Object name="Level"><Extensions><Extension type="App::GroupExtensionPython"/></Extensions>
        <Properties><Property name="Placement"><PropertyPlacement Px="0" Py="0" Pz="3000" Q0="0" Q1="0" Q2="0" Q3="1"/></Property>
        <Property name="Group"><LinkList><Link value="Wall"/></LinkList></Property></Properties></Object>
        <Object name="Layer"><Properties><Property name="Group"><LinkList><Link value="Wall"/></LinkList></Property></Properties></Object>
        <Object name="Group"><Properties><Property name="Group"><LinkList><Link value="Wall"/></LinkList></Property></Properties></Object>
        <Object name="Frame"><Extensions><Extension type="{extension}"/></Extensions>
        <Properties><Property name="Group"><LinkList><Link value="Wall"/></LinkList></Property>
        <Property name="Placement"><PropertyPlacement Px="8" Py="0" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/></Property></Properties></Object>
        <Object name="Other"><Properties><Property name="Group"><LinkList><Link value="Wall"/></LinkList></Property></Properties></Object>
        <Object name="Wall"><Properties><Property name="Shape"><Part file="Wall.brp"/></Property>
        <Property name="Placement"><PropertyPlacement Px="0" Py="0" Pz="3000" Q0="0" Q1="0" Q2="0" Q3="1"/></Property></Properties></Object>
        </ObjectData></Document>"#
        );
        read_fcstd(
            &zipped([
                ("Document.xml", xml.as_bytes()),
                ("Wall.brp", shape.as_slice()),
            ])
            .unwrap(),
        )
    };
    let group = "App::DocumentObjectGroup";
    let plain = read("Path::FeaturePython", "App::GroupExtension", group).unwrap();
    assert_eq!(plain.objects[5].groups, [0, 1, 2, 3, 4]);
    assert_eq!(cached(&plain)[0].bounds().low, v3(0., 0., 3000.));
    for (kind, extension) in [
        ("App::Part", "App::OriginGroupExtension"),
        ("App::GeometryPython", "App::GeoFeatureGroupExtension"),
    ] {
        let doc = read(kind, extension, group).unwrap();
        let wall = &doc.objects[5];
        assert_eq!(wall.parent, Some(3));
        assert_eq!(wall.groups, [0, 1, 2, 4]);
        assert_eq!(wall.place.map().origin, v3(8., 0., 3000.));
        assert_eq!(cached(&doc)[0].bounds().low, wall.place.map().origin);
    }
    assert!(matches!(
        read("App::Part", "App::OriginGroupExtension", "App::Part"),
        Err(FcstdReadError::Document)
    ));
}

#[test]
fn detailed_analytic_and_spline_parts_keep_their_cached_solids() {
    // synthetic OCP 7.9.3.1 arc flanks, drilled plates, loft and MakePipeShell ridge
    for (bytes, count, faces, volume) in [
        (
            &include_bytes!("samples/gear250.FCStd")[..],
            1,
            502,
            1657797.92231,
        ),
        (
            &include_bytes!("samples/plate24.FCStd")[..],
            1,
            582,
            22219.32789,
        ),
        (
            &include_bytes!("samples/plate20.FCStd")[..],
            10,
            406,
            15430.08882,
        ),
        (
            &include_bytes!("samples/vase120.FCStd")[..],
            1,
            3,
            9620.71000,
        ),
        (
            &include_bytes!("samples/helix10.FCStd")[..],
            1,
            6,
            161.04797,
        ),
    ] {
        let doc = read_fcstd(bytes).unwrap();
        assert_eq!(doc.objects.len(), count);
        for object in doc.objects {
            let FcstdCache::Solids(solids) = object.cache else {
                panic!("{}: {:?}", object.name, object.cache)
            };
            assert_eq!(solids.len(), 1);
            assert_eq!(solids[0].face_count(), faces);
            assert!(
                (solids[0].volume() / volume - 1.).abs() < 0.005,
                "{}",
                object.name
            );
        }
    }
}

#[test]
fn high_degree_surface_meshing_is_charged_before_projection() {
    // the same OCP box with one face elevated to degree 25 in both directions
    let doc = read_fcstd(include_bytes!("samples/patch.FCStd")).unwrap();
    assert_eq!(doc.objects.len(), 21);
    assert!((cached(&doc)[0].volume() - 24.).abs() < 1e-8);
    for patch in &doc.objects[1..] {
        assert!(matches!(
            patch.cache,
            FcstdCache::Fault(FcstdShapeError::Limit)
        ));
    }
}

#[test]
fn side_openings_share_a_meridian_with_their_circular_ends() {
    use feruscad_kernel::cylinder;
    let shaft = cylinder(10., 20., Default::default()).unwrap();
    let side = |radius| {
        cylinder(radius, 15., Default::default())
            .unwrap()
            .moved(Affine::turn_y(90.).then(Affine::shift(v3(0., 0., 10.))))
            .unwrap()
    };
    let passage = cylinder(7., 30., Default::default())
        .unwrap()
        .moved(Affine::shift(v3(0., 0., -5.)))
        .unwrap();
    let tee = shaft
        .union(&side(4.))
        .unwrap()
        .cut(&passage)
        .unwrap()
        .cut(&side(2.))
        .unwrap();
    for (part, curved) in [
        (shaft.cut(&side(2.)).unwrap(), 2),
        (shaft.union(&side(2.)).unwrap(), 2),
        (tee, 4),
    ] {
        let solid = Arc::new(part);
        let history = History::fixed(Arc::clone(&solid), FixedReason::Step("mesh"));
        let file = document(&solid, &history, Placement::STILL);
        let report = &file.bodies[0];
        assert_eq!((report.curved_faces, report.planar_faces), (curved, 3));
        let doc = read_fcstd(&file.bytes).unwrap();
        let saved = &cached(&doc)[0];
        assert_eq!(saved.face_count(), curved + 3);
        assert!((saved.volume() / solid.volume() - 1.).abs() < 0.005);
    }
}

#[test]
fn a_document_limit_keeps_completed_objects() {
    let mut zip = ZipArchive::new(Cursor::new(include_bytes!("samples/patch.FCStd"))).unwrap();
    let mut shape = Vec::new();
    zip.by_name("Box.brp")
        .unwrap()
        .read_to_end(&mut shape)
        .unwrap();
    // each truncated table consumes a reservation but stops before conversion
    let truncated = b"CASCADE Topology V3, (c) Open Cascade
    Locations 0 Curve2ds 0 Curves 0 Polygon3D 0 PolygonOnTriangulations 0 Surfaces 0
    Triangulations 0 TShapes 100000";
    let mut objects = String::new();
    let mut data = String::new();
    for i in 0..42 {
        let file = if i == 0 || i == 41 {
            "box.brp"
        } else {
            "incomplete.brp"
        };
        objects.push_str(&format!(r#"<Object name="F{i}" type="Part::Feature"/>"#));
        data.push_str(&format!(r#"<Object name="F{i}"><Properties><Property name="Shape"><Part file="{file}"/></Property></Properties></Object>"#));
    }
    let xml =
        format!("<Document><Objects>{objects}</Objects><ObjectData>{data}</ObjectData></Document>");
    let bytes = zipped([
        ("Document.xml", xml.as_bytes()),
        ("box.brp", shape.as_slice()),
        ("incomplete.brp", truncated),
    ])
    .unwrap();
    let doc = read_fcstd(&bytes).unwrap();
    assert!((cached(&doc)[0].volume() - 24.).abs() < 1e-8);
    assert!(matches!(
        doc.objects[1].cache,
        FcstdCache::Fault(FcstdShapeError::Bad)
    ));
    for i in [40, 41] {
        assert!(matches!(
            doc.objects[i].cache,
            FcstdCache::Fault(FcstdShapeError::Limit)
        ));
    }
}

#[test]
fn compound_location_applies_inner_datum_before_outer_datum() {
    let mut zip = ZipArchive::new(Cursor::new(include_bytes!("samples/shift3.FCStd"))).unwrap();
    let mut brp = String::new();
    zip.by_name("PartShape.brp")
        .unwrap()
        .read_to_string(&mut brp)
        .unwrap();
    let old_locs = "Locations 1\n1\n              1               0               0               5 \n              0               1               0               6 \n              0               0               1               7 \n";
    // D1 = 90 deg Z rotation, D2 = shift (10, 0, 0); OCCT 2 1 1 2 1 0 means D1 * D2
    let new_locs =
        "Locations 3\n1\n0 -1 0 0\n1 0 0 0\n0 0 1 0\n1\n1 0 0 10\n0 1 0 0\n0 0 1 0\n2 1 1 2 1 0\n";
    assert!(brp.contains(old_locs));
    let brp = brp.replace(old_locs, new_locs);
    let brp = brp.replacen("\n+1 1", "\n+1 3", 1);
    let xml = br#"<Document><Objects><Object name="Box" type="Part::Feature"/></Objects>
    <ObjectData><Object name="Box"><Properties>
    <Property name="Shape"><Part file="Box.brp"/></Property>
    </Properties></Object></ObjectData></Document>"#;
    let file = zipped([
        ("Document.xml", xml.as_slice()),
        ("Box.brp", brp.as_bytes()),
    ])
    .unwrap();
    let doc = read_fcstd(&file).unwrap();
    let [solid] = cached(&doc) else {
        panic!("one box")
    };
    // R_z(90) * T(10, 0, 0) maps [0,2] x [0,3] x [0,4] to [-3,0] x [10,12] x [0,4] (origin -> (0,10,0))
    assert!((solid.volume() - 24.).abs() < 1e-8);
    assert!(
        solid.bounds().low.distance_to(v3(-3., 10., 0.)) < 1e-9,
        "{:?}",
        solid.bounds()
    );
    assert!(
        solid.bounds().high.distance_to(v3(0., 12., 4.)) < 1e-9,
        "{:?}",
        solid.bounds()
    );
}

#[test]
fn compound_location_inverse_cancels_child_datum_and_welds_shared_vertices() {
    let mut zip = ZipArchive::new(Cursor::new(include_bytes!("samples/shift3.FCStd"))).unwrap();
    let mut brp = String::new();
    zip.by_name("PartShape.brp")
        .unwrap()
        .read_to_string(&mut brp)
        .unwrap();
    let old_locs = "Locations 1\n1\n              1               0               0               5 \n              0               1               0               6 \n              0               0               1               7 \n";
    // D1 = 90 deg Z rotation, D2 = shift (10, 0, 0); loc 3 = D2 * D1^-1
    let new_locs =
        "Locations 3\n1\n0 -1 0 0\n1 0 0 0\n0 0 1 0\n1\n1 0 0 10\n0 1 0 0\n0 0 1 0\n2 2 1 1 -1 0\n";
    assert!(brp.contains(old_locs));
    let brp = brp
        .replace(old_locs, new_locs)
        // face -25 has surface and wire at child D1 under parent loc 3 (D2 * D1^-1) -> cancels to D2
        .replacen(
            "Fa\n0  1e-07 1 0\n\n0111000\n+26 0 *",
            "Fa\n0  1e-07 1 1\n\n0111000\n+26 1 *",
            1,
        )
        .replacen(
            "-25 0 +15 0 -11 0 +7 0 -5 0 +3 0 *",
            "-25 3 +15 2 -11 2 +7 2 -5 2 +3 2 *",
            1,
        )
        .replacen("\n+1 1", "\n+1 0", 1);
    let xml = br#"<Document><Objects><Object name="Box" type="Part::Feature"/></Objects>
    <ObjectData><Object name="Box"><Properties>
    <Property name="Shape"><Part file="Box.brp"/></Property>
    </Properties></Object></ObjectData></Document>"#;
    let file = zipped([
        ("Document.xml", xml.as_slice()),
        ("Box.brp", brp.as_bytes()),
    ])
    .unwrap();
    let doc = read_fcstd(&file).unwrap();
    let [solid] = cached(&doc) else {
        panic!("one welded box")
    };
    assert_eq!(solid.face_count(), 6);
    assert!((solid.volume() - 24.).abs() < 1e-8);
    assert!(
        solid.bounds().low.distance_to(v3(10., 0., 0.)) < 1e-9,
        "{:?}",
        solid.bounds()
    );
    assert!(
        solid.bounds().high.distance_to(v3(12., 3., 4.)) < 1e-9,
        "{:?}",
        solid.bounds()
    );
}

#[test]
fn fcstd_timeout_and_archive_errors_are_classified_cleanly() {
    use feruscad_kernel::Budget;
    use std::time::Duration;

    let sample = include_bytes!("samples/shift3.FCStd");
    // an expired budget must mark an interrupted shape as Fault(Limit), never Unrecomputed
    let expired = Budget {
        time: Some(Duration::ZERO),
        ..Budget::default()
    };
    let doc = read::read_fcstd_budgeted(sample, 64 << 20, expired).unwrap();
    assert!(matches!(
        doc.objects[0].cache,
        FcstdCache::Fault(FcstdShapeError::Limit)
    ));

    // lowering max_expanded below the unpacked shape size returns Err(Limit)
    assert!(matches!(
        read_fcstd_within(sample, 1024),
        Err(FcstdReadError::Limit)
    ));

    // corrupting the compressed stream of PartShape.brp returns Err(Archive), never Unrecomputed
    let mut damaged = sample.to_vec();
    let marker = b"PartShape.brp";
    let local = damaged
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap();
    let payload = local + marker.len() + 8;
    damaged[payload] ^= 0xff;
    damaged[payload + 1] ^= 0xff;
    assert!(matches!(read_fcstd(&damaged), Err(FcstdReadError::Archive)));
}
