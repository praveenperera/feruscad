//! FreeCAD documents: which features and sketches a design becomes, and what a real FreeCAD makes of
//! them when somebody changes a size
//!
//! The second part needs FreeCAD, so it only runs when asked:
//!
//! ```text
//! FREECAD_CMD=freecadcmd cargo test -p feruscad --test fcstd -- --ignored
//! ```

use std::f64::consts::PI;
use std::io::{Cursor, Read};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

use feruscad::{
    Color, Design, Direction, Drawing, Exceptions, FcstdForm, Filament, LoftOptions, Loop, Move,
    Part, Plane, Point2, Point3, Printer, Solid, WrittenFcstd, degrees, edges, faces, mm,
    write_fcstd,
};
use serde_json::{Value, json};
use zip::ZipArchive;

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn polygon(corners: &[[f64; 2]]) -> Drawing {
    let corners: Vec<Point2> = corners
        .iter()
        .map(|&[x, y]| Point2::new(mm(x), mm(y)))
        .collect();
    Loop::polygon(&corners).unwrap().into()
}

fn rod(radius: f64, height: f64, middle: Point3) -> Solid {
    let foot = Point3 {
        z: middle.z - mm(height / 2.0),
        ..middle
    };
    Solid::cylinder(mm(radius), mm(height), foot).unwrap()
}

/// An outline in x and z turned around z
fn turned(outline: &[[f64; 2]], angle: f64) -> Solid {
    // the back faces -y, so that y of the drawing goes up
    let upright = Plane::facing(Point3::ORIGIN, -Direction::Y).unwrap();
    polygon(outline)
        .revolve_on(upright, Direction::Z, degrees(angle))
        .unwrap()
}

/// A document with what has to be in it
struct Case {
    name: &'static str,
    file: WrittenFcstd,
    /// How many objects of each type
    objects: Value,
    /// The elements and constraints of each sketch
    sketches: Vec<[usize; 2]>,
    /// The exact solids
    bodies: Value,
    /// The boxes around parts where they go
    places: Value,
    /// Sizes to change one after the other, with the exact solids that come out
    edits: Value,
}

impl Case {
    fn json(&self) -> Value {
        json!({
            "file": format!("{}.FCStd", self.name),
            "objects": self.objects,
            "sketches": self.sketches,
            "bodies": self.bodies,
            "places": self.places,
            "edits": self.edits,
        })
    }
}

/// An L-shaped plate with two holes through it and a rectangular pocket in its top
fn bracket() -> Case {
    let outline = [
        [0.0, 0.0],
        [60.0, 0.0],
        [60.0, 20.0],
        [20.0, 20.0],
        [20.0, 50.0],
        [0.0, 50.0],
    ];
    let holes = [
        rod(3.0, 20.0, at(45.0, 10.0, 4.0)),
        rod(3.0, 20.0, at(10.0, 38.0, 4.0)),
    ];
    let pocket = polygon(&[[4.0, 6.0], [16.0, 6.0], [16.0, 14.0], [4.0, 14.0]]);
    let top = Plane::facing(at(0.0, 0.0, 5.0), Direction::Z).unwrap();
    // it goes on above the plate, which a sketch on the top does not need
    let pocket = pocket.extrude_on(top, mm(10.0)).unwrap();
    let solid = polygon(&outline)
        .extrude(mm(8.0))
        .unwrap()
        .cut_all(&holes)
        .unwrap()
        .cut(&pocket)
        .unwrap();
    let volume = |height: f64, r: f64| (1800.0 - 2.0 * PI * r * r) * height - 96.0 * 3.0;
    let one = |height: f64, r: f64| {
        let own = json!({
            "name": "bracket",
            "volume": volume(height, r),
            "box": [0.0, 0.0, 0.0, 60.0, 50.0, height],
        });
        json!([own])
    };
    Case {
        name: "bracket",
        file: write_fcstd("bracket", &solid).unwrap(),
        objects: json!({
            "App::Part": 1, "PartDesign::Body": 1, "PartDesign::Pad": 1, "PartDesign::Pocket": 2,
            "Sketcher::SketchObject": 3, "Part::Feature": 0,
        }),
        sketches: vec![[6, 18], [2, 6], [4, 12]],
        bodies: one(8.0, 3.0),
        places: json!({}),
        edits: json!([
            // the other hole is as large by a constraint, so it changes too
            {"object": "Sketch001", "constraint": ["Diameter", 6.0], "value": 8.0, "bodies": one(8.0, 4.0)},
            // the holes still go through, and the pocket is still in the top
            {"object": "Pad", "property": "Length", "value": 12.0, "bodies": one(12.0, 4.0)},
        ]),
    }
}

/// A bush with a flange, and a quarter of a groove in it
fn bush() -> Case {
    let outline = [
        [5.0, 0.0],
        [18.0, 0.0],
        [18.0, 4.0],
        [10.0, 4.0],
        [10.0, 20.0],
        [5.0, 20.0],
    ];
    let groove = [[9.0, 8.0], [12.0, 8.0], [12.0, 14.0], [9.0, 14.0]];
    let solid = turned(&outline, 360.0).cut(&turned(&groove, 90.0)).unwrap();
    let whole = |flange: f64| PI * (75.0 * 20.0 + 224.0 * flange);
    let gone = |angle: f64| PI * (100.0 - 81.0) * 6.0 * angle / 360.0;
    let one = |flange: f64, angle: f64| {
        let own = json!({
            "name": "bush",
            "volume": whole(flange) - gone(angle),
            "box": [-18.0, -18.0, 0.0, 18.0, 18.0, 20.0],
        });
        json!([own])
    };
    Case {
        name: "bush",
        file: write_fcstd("bush", &solid).unwrap(),
        objects: json!({
            "PartDesign::Body": 1, "PartDesign::Revolution": 1, "PartDesign::Groove": 1,
            "Part::Feature": 0,
        }),
        sketches: vec![[6, 18], [4, 12]],
        bodies: one(4.0, 90.0),
        places: json!({}),
        edits: json!([
            {"object": "Sketch", "constraint": ["DistanceY", 4.0], "value": 6.0, "bodies": one(6.0, 90.0)},
            {"object": "Groove", "property": "Angle", "value": 180.0, "bodies": one(6.0, 180.0)},
        ]),
    }
}

/// Two sectors from drawings on both sides of the axis, which show the way in which a revolution
/// turns
fn sectors() -> Case {
    let sector =
        |near: f64, far: f64| turned(&[[near, 0.0], [far, 0.0], [far, 4.0], [near, 4.0]], 90.0);
    let parts = [("right", sector(5.0, 10.0)), ("left", sector(-5.0, -10.0))];
    let parts = parts.map(|(name, solid)| Part::new(name, &solid).unwrap());
    let volume = |angle: f64| PI * 75.0 * 4.0 * angle / 360.0;
    let left = json!({
        "name": "left", "volume": volume(90.0), "box": [-10.0, -10.0, 0.0, 0.0, 0.0, 4.0],
    });
    let right = |angle: f64, low: f64| {
        json!({
            "name": "right", "volume": volume(angle), "box": [low, 0.0, 0.0, 10.0, 10.0, 4.0],
        })
    };
    Case {
        name: "sectors",
        file: written("sectors", parts.to_vec()),
        objects: json!({"PartDesign::Revolution": 2}),
        sketches: vec![[4, 12], [4, 12]],
        bodies: json!([right(90.0, 0.0), left]),
        places: json!({}),
        edits: json!([
            {"object": "Revolution", "property": "Angle", "value": 180.0,
             "bodies": [right(180.0, -10.0), left]},
        ]),
    }
}

/// Ready-made shapes with a union, a cut and an intersection of three
fn knob() -> Case {
    let block = Solid::block(mm(40.0), mm(30.0), mm(10.0), Point3::ORIGIN).unwrap();
    let hole = rod(5.0, 20.0, Point3::ORIGIN);
    let ball = Solid::sphere(mm(4.0), at(-14.0, 0.0, 5.0)).unwrap();
    let solid = block.cut(&hole).unwrap().join(&ball).unwrap();
    let volume = |length: f64, r: f64| length * 300.0 - PI * r * r * 10.0 + 2.0 / 3.0 * PI * 64.0;
    let one = |length: f64, r: f64| {
        let own = json!({
            "name": "knob",
            "volume": volume(length, r),
            "box": [-20.0, -15.0, -5.0, length - 20.0, 15.0, 9.0],
        });
        json!([own])
    };
    Case {
        name: "knob",
        file: write_fcstd("knob", &solid).unwrap(),
        objects: json!({
            "Part::Box": 1, "Part::Cylinder": 1, "Part::Sphere": 1, "Part::Cut": 1,
            "Part::MultiFuse": 1, "Part::Feature": 0,
        }),
        sketches: vec![],
        bodies: one(40.0, 5.0),
        places: json!({}),
        edits: json!([
            {"object": "Cylinder", "property": "Radius", "value": 6.0, "bodies": one(40.0, 6.0)},
            {"object": "Box", "property": "Length", "value": 50.0, "bodies": one(50.0, 6.0)},
        ]),
    }
}

/// What three bars across each other share, which is a cube. FreeCAD 1.0 has a trap for three shapes
/// at once
fn shared() -> Case {
    let bar = |x: f64, y: f64, z: f64| Solid::block(mm(x), mm(y), mm(z), Point3::ORIGIN).unwrap();
    let solid = bar(30.0, 8.0, 8.0)
        .common(&bar(8.0, 30.0, 8.0))
        .unwrap()
        .common(&bar(6.0, 6.0, 30.0))
        .unwrap();
    Case {
        name: "shared",
        file: write_fcstd("shared", &solid).unwrap(),
        objects: json!({"Part::Box": 3, "Part::MultiCommon": 2}),
        sketches: vec![],
        bodies: json!([{"name": "shared", "volume": 288.0, "box": [-3.0, -3.0, -4.0, 3.0, 3.0, 4.0]}]),
        places: json!({}),
        edits: json!([]),
    }
}

/// A pad and a box with rounds, a box with bevels, and holes away from those edges
fn rounded() -> Case {
    let plate = polygon(&[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0], [0.0, 30.0]]);
    let plate = plate.extrude(mm(6.0)).unwrap();
    let hole = |x: f64| rod(4.0, 20.0, at(x, 15.0, 3.0));
    let upright = |s: &Solid| s.find_edges(&edges().along(Direction::Z)).unwrap();
    let plate = plate.cut(&hole(20.0)).unwrap();
    // the hole has no edge along z
    let plate = plate.fillet(&upright(&plate), mm(3.0)).unwrap();
    let block = |x: f64| Solid::block(mm(20.0), mm(20.0), mm(6.0), at(x, 15.0, 3.0)).unwrap();
    let (round, flat) = (block(70.0), block(110.0));
    let round = round.fillet(&upright(&round), mm(3.0)).unwrap();
    let flat = flat.chamfer(&upright(&flat), mm(3.0)).unwrap();
    let parts = [("pad", plate), ("round", round), ("flat", flat)];
    let parts = parts.map(|(name, solid)| Part::new(name, &solid).unwrap());
    let corner = |r: f64| (4.0 - PI) * r * r * 6.0;
    let all = |pad: f64, round: f64, flat: f64| {
        json!([
            {"name": "pad", "volume": (1200.0 - PI * 16.0) * 6.0 - corner(pad)},
            {"name": "round", "volume": 2400.0 - corner(round)},
            {"name": "flat", "volume": 2400.0 - 2.0 * flat * flat * 6.0},
        ])
    };
    Case {
        name: "rounded",
        file: written("rounded", parts.to_vec()),
        objects: json!({
            "PartDesign::Fillet": 1, "Part::Fillet": 1, "Part::Chamfer": 1, "Part::Feature": 0,
        }),
        sketches: vec![[4, 12], [1, 3]],
        bodies: all(3.0, 3.0, 3.0),
        places: json!({}),
        edits: json!([
            {"object": "Fillet", "property": "Radius", "value": 5.0, "bodies": all(5.0, 3.0, 3.0)},
            {"object": "Fillet001", "property": "Edges", "value": 4.0, "bodies": all(5.0, 4.0, 3.0)},
            {"object": "Chamfer", "property": "Edges", "value": 2.0, "bodies": all(5.0, 4.0, 2.0)},
        ]),
    }
}

/// A design of two parts with places and colors
fn hinge() -> Case {
    let plate = polygon(&[[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]]);
    let hole = |height: f64| rod(4.2, 30.0, at(15.0, 10.0, height));
    let plate = plate.extrude(mm(5.0)).unwrap().cut(&hole(0.0)).unwrap();
    let pin = turned(&[[0.0, 0.0], [4.0, 0.0], [4.0, 20.0], [0.0, 20.0]], 360.0);
    let red = Filament::new(2, "red", Color::rgb(200, 0, 0)).unwrap();
    let plate = Part::new("plate", &plate)
        .unwrap()
        .with_filament(&red)
        .unwrap();
    let away =
        Move::turn(degrees(90.0), Direction::X).then(Move::shift((mm(15.0), mm(10.0), mm(-3.0))));
    let pin = Part::new("pin", &pin).unwrap().with_place(away).unwrap();
    let both = |height: f64, r: f64| {
        json!([
            {"name": "plate", "volume": (600.0 - PI * 4.2 * 4.2) * height,
             "box": [0.0, 0.0, 0.0, 30.0, 20.0, height]},
            // its place is on the part around it
            {"name": "pin", "volume": PI * r * r * 20.0, "box": [-r, -r, 0.0, r, r, 20.0]},
        ])
    };
    Case {
        name: "hinge",
        file: written("hinge", vec![plate, pin]),
        // the assembly and its two parts
        objects: json!({"App::Part": 3, "PartDesign::Body": 2, "Part::Feature": 0}),
        sketches: vec![[4, 12], [1, 3], [4, 12]],
        bodies: both(5.0, 4.0),
        places: json!({
            "plate": [0.0, 0.0, 0.0, 30.0, 20.0, 5.0],
            "pin": [11.0, -10.0, -7.0, 19.0, 10.0, 1.0],
        }),
        edits: json!([
            {"object": "Pad", "property": "Length", "value": 7.5, "bodies": both(7.5, 4.0)},
            {"object": "Sketch002", "constraint": ["DistanceX", 4.0], "value": 3.0, "bodies": both(7.5, 3.0)},
        ]),
    }
}

/// A boss on a plate with a countersunk hole in it, on a plane that lies on its side
fn boss() -> Case {
    let wall = Plane::facing(at(5.0, 0.0, 0.0), -Direction::X).unwrap();
    let square = |half: f64| polygon(&[[-half, -half], [half, -half], [half, half], [-half, half]]);
    let plate = square(20.0).extrude_on(wall, mm(6.0)).unwrap();
    let on_top = Plane::facing(at(-1.0, 0.0, 0.0), -Direction::X).unwrap();
    let boss = square(8.0).extrude_on(on_top, mm(4.0)).unwrap();
    let solid = plate.join(&boss).unwrap();
    let drill = feruscad::Drill::blind(at(-5.0, 0.0, 0.0), Direction::X, mm(2.0), mm(7.0));
    let solid = solid.drill(drill.counterbored(mm(4.0), mm(2.0))).unwrap();
    let hole = PI * (4.0 * 5.0 + 16.0 * 2.0);
    let one = |height: f64| {
        let own = json!({
            "name": "boss",
            "volume": 1600.0 * height + 256.0 * 4.0 - hole,
            "box": [1.0 - height, -20.0, -20.0, 5.0, 20.0, 20.0],
        });
        json!([own])
    };
    Case {
        name: "boss",
        file: write_fcstd("boss", &solid).unwrap(),
        objects: json!({"PartDesign::Pad": 2, "PartDesign::Pocket": 2, "Part::Feature": 0}),
        sketches: vec![[4, 11], [4, 11], [1, 2], [1, 2]],
        bodies: one(6.0),
        places: json!({}),
        // the boss and both parts of its hole go along
        edits: json!([
            {"object": "Pad", "property": "Length", "value": 10.0, "bodies": one(10.0)},
        ]),
    }
}

/// A loft, which has no features in the file, with a hole that is one
fn hopper() -> Case {
    let square = |half: f64| polygon(&[[-half, -half], [half, -half], [half, half], [-half, half]]);
    let level = |z: f64| Plane::facing(at(0.0, 0.0, z), Direction::Z).unwrap();
    let sections = [(square(10.0), level(0.0)), (square(5.0), level(12.0))];
    let solid = Solid::loft(&sections, &LoftOptions::default()).unwrap();
    let solid = solid.cut(&rod(2.0, 40.0, Point3::ORIGIN)).unwrap();
    let one = |r: f64| {
        let frustum = 12.0 / 3.0 * (400.0 + 100.0 + 200.0);
        json!([{"name": "hopper", "volume": frustum - PI * r * r * 12.0}])
    };
    Case {
        name: "hopper",
        file: write_fcstd("hopper", &solid).unwrap(),
        objects: json!({"Part::Feature": 1, "Part::Cut": 1, "Part::Cylinder": 1}),
        sketches: vec![],
        bodies: one(2.0),
        places: json!({}),
        edits: json!([
            {"object": "Cylinder", "property": "Radius", "value": 3.0, "bodies": one(3.0)},
        ]),
    }
}

/// An oval, whose curves are splines in the sketch
fn oval() -> Case {
    let oval: Drawing = Loop::ellipse(mm(12.0), mm(7.0)).unwrap().into();
    let one = |height: f64| json!([{"name": "oval", "volume": PI * 84.0 * height, "slack": 1e-4}]);
    Case {
        name: "oval",
        file: write_fcstd("oval", &oval.extrude(mm(5.0)).unwrap()).unwrap(),
        objects: json!({"PartDesign::Pad": 1}),
        sketches: vec![[4, 4]],
        bodies: one(5.0),
        places: json!({}),
        edits: json!([{"object": "Pad", "property": "Length", "value": 9.0, "bodies": one(9.0)}]),
    }
}

fn written(name: &str, parts: Vec<Part>) -> WrittenFcstd {
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
    let design = design.with_name(name).unwrap();
    let open = match design.clone().verify(&Exceptions::none()) {
        Ok(verified) => return verified.fcstd().unwrap(),
        // these tests are about the file
        Err(refused) => refused.report.open().map(|a| a.id()).collect::<Vec<_>>(),
    };
    let verified = design.verify(&Exceptions::named(open)).unwrap();
    verified.fcstd().unwrap()
}

fn cases() -> Vec<Case> {
    vec![
        bracket(),
        bush(),
        sectors(),
        knob(),
        shared(),
        rounded(),
        hinge(),
        boss(),
        hopper(),
        oval(),
    ]
}

fn entry(file: &WrittenFcstd, name: &str) -> String {
    let mut archive = ZipArchive::new(Cursor::new(file.bytes())).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn each_step_becomes_the_object_that_a_person_would_have_made() {
    for case in cases() {
        let text = entry(&case.file, "Document.xml");
        for (kind, count) in case.objects.as_object().unwrap() {
            let found = text.matches(&format!("<Object type=\"{kind}\"")).count();
            assert_eq!(
                found as u64,
                count.as_u64().unwrap(),
                "{}: {kind}",
                case.name
            );
        }
        let counts = |list: &str| -> Vec<usize> {
            let head = format!("<{list} count=\"");
            let all = text.split(&head).skip(1);
            all.map(|rest| rest.split('"').next().unwrap().parse().unwrap())
                .collect()
        };
        let (elements, rules) = (counts("GeometryList"), counts("ConstraintList"));
        let found: Vec<[usize; 2]> = elements
            .into_iter()
            .zip(rules)
            .map(<[usize; 2]>::from)
            .collect();
        assert_eq!(found, case.sketches, "{}", case.name);

        let bodies = case.file.bodies();
        assert_eq!(
            bodies.iter().map(|b| b.sketches).sum::<usize>(),
            found.len()
        );
        assert_eq!(
            bodies.iter().map(|b| b.constraints).sum::<usize>(),
            found.iter().map(|s| s[1]).sum::<usize>()
        );
        assert!(
            bodies.iter().all(|b| b.loose_sketches == 0),
            "{}: {bodies:?}",
            case.name
        );
        for (body, wanted) in bodies.iter().zip(case.bodies.as_array().unwrap()) {
            // the solid here has flat facets on its rounds
            let off = body.volume / wanted["volume"].as_f64().unwrap() - 1.0;
            assert!(off.abs() < 4e-3, "{}: {off}", case.name);
        }
    }
}

#[test]
fn a_drawing_on_either_side_of_the_axis_turns_the_same_way() {
    let left = turned(
        &[[-10.0, 0.0], [-5.0, 0.0], [-5.0, 4.0], [-10.0, 4.0]],
        90.0,
    );
    let (low, high) = (left.bounds().low(), left.bounds().high());
    // the box of `sectors`, which FreeCAD is asked for too
    assert!((low.x.in_mm() + 10.0).abs() < 0.01 && (low.y.in_mm() + 10.0).abs() < 0.01);
    assert!(high.x.in_mm().abs() < 0.01 && high.y.in_mm().abs() < 0.01);
}

#[test]
fn a_step_that_freecad_does_not_have_is_reported_with_its_reason() {
    let hopper = hopper().file;
    let [body] = hopper.bodies() else {
        panic!("{:?}", hopper.bodies());
    };
    assert_eq!(body.form(), FcstdForm::Mixed);
    let whys: Vec<String> = body.fixed.iter().map(ToString::to_string).collect();
    assert_eq!(whys, ["loft"]);
    assert_eq!((hopper.feature_count(), hopper.surface_count()), (2, 1));
    // the seams stay, as FreeCAD would merge facets that only look flat
    let text = entry(&hopper, "Document.xml");
    let cut = text.split("<Object name=\"Cut\">").nth(1).unwrap();
    assert!(cut.contains(
        "<Property name=\"Refine\" type=\"App::PropertyBool\">\n<Bool value=\"false\"/>"
    ));

    let bracket = bracket().file;
    assert_eq!(bracket.bodies()[0].form(), FcstdForm::Parametric);
    assert_eq!((bracket.feature_count(), bracket.surface_count()), (3, 0));
}

#[test]
fn a_change_of_an_edge_without_a_sure_number_is_a_finished_surface() {
    let block = Solid::block(mm(20.0), mm(20.0), mm(6.0), Point3::ORIGIN).unwrap();
    // the slot goes through an edge that gets a bevel afterwards
    let slot = Solid::block(mm(4.0), mm(4.0), mm(10.0), at(10.0, 0.0, 0.0)).unwrap();
    let notched = block.cut(&slot).unwrap();
    let front = edges()
        .beside(faces().facing(Direction::Z))
        .beside(faces().facing(Direction::X));
    let front = notched.find_edges(&front).unwrap();
    let round = notched.chamfer(&front, mm(1.0)).unwrap();
    let file = write_fcstd("notched", &round).unwrap();
    let body = &file.bodies()[0];
    assert_eq!((body.form(), body.features), (FcstdForm::Fixed, 0));
    let surface = entry(&file, "Shape.Shape.brp");
    assert!(
        surface.starts_with("CASCADE Topology V1"),
        "{}",
        &surface[..60]
    );
    // one closed solid of flat faces
    assert_eq!(surface.matches("\nSo\n").count(), 1);
}

#[test]
fn the_same_design_gives_the_same_bytes_with_its_names_and_colors() {
    let file = hinge().file;
    assert!(file.bytes() == hinge().file.bytes());
    let names: Vec<String> = ZipArchive::new(Cursor::new(file.bytes()))
        .unwrap()
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    assert_eq!(names.first().map(String::as_str), Some("Document.xml"));
    assert_eq!(names.last().map(String::as_str), Some("GuiDocument.xml"));
    let text = entry(&file, "Document.xml");
    for name in ["hinge", "plate", "pin"] {
        assert!(
            text.contains(&format!("<String value=\"{name}\"/>")),
            "{name}"
        );
    }
    // red with 200 of 255, and nothing shines through
    let gui = entry(&file, "GuiDocument.xml");
    assert!(gui.contains(&format!("<PropertyColor value=\"{}\"/>", 200_u32 << 24)));
}

#[test]
#[ignore = "needs FreeCAD: FREECAD_CMD names its program without windows"]
fn a_real_freecad_builds_the_solids_and_takes_new_sizes() {
    let program = env::var_os("FREECAD_CMD").expect("FREECAD_CMD is set");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("freecad");
    fs::create_dir_all(&folder).unwrap();
    let cases = cases();
    for case in &cases {
        fs::write(
            folder.join(format!("{}.FCStd", case.name)),
            case.file.bytes(),
        )
        .unwrap();
    }
    let list: Vec<Value> = cases.iter().map(Case::json).collect();
    fs::write(folder.join("cases.json"), Value::from(list).to_string()).unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples/freecad/check.py");
    let run = Command::new(program)
        .arg(script)
        .env("FERUSCAD_CASES", &folder)
        .output()
        .expect("FreeCAD runs");
    let text = String::from_utf8_lossy(&run.stdout);
    println!("{text}");
    let is_good = text.lines().any(|line| line == "all good");
    assert!(is_good, "{}", String::from_utf8_lossy(&run.stderr));
}
