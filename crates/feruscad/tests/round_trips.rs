//! STEP files of another program that are read, changed and written again
//!
//! The controls are made up for this project and written by Open CASCADE 7.9: a flange with a rounded
//! boss at two places, one of them turned, and a ring. What comes out is also kept in
//! `target/tmp/round-trips`, where another CAD kernel can check it

use std::f64::consts::PI;
use std::fs;
use std::path::PathBuf;

use feruscad::{
    Color, Direction, Drill, Edges, Face, FaultCode, FcstdForm, FeatureKind, Length, Move, Plane,
    Point3, Solid, StepAssembly, StepFile, StepSchema, WholeStepFile, degrees, edges, faces,
    features, mm, write_fcstd,
};

const CONTROLS: [(&str, StepSchema, &str); 2] = [
    (
        "ap214",
        StepSchema::Ap214,
        include_str!("samples/clamp-ap214.step"),
    ),
    (
        "ap242",
        StepSchema::Ap242,
        include_str!("samples/clamp-ap242.step"),
    ),
];

/// How far the volume of a solid with facets may be from the exact one, for walls of this size
const SLACK: f64 = 8.0;

fn at(x: f64, y: f64, z: f64) -> Point3 {
    Point3::new(mm(x), mm(y), mm(z))
}

fn read(text: &str) -> StepFile {
    StepFile::read(text.as_bytes()).unwrap()
}

fn whole(text: &str) -> WholeStepFile {
    read(text).whole().unwrap()
}

/// Leaves a file for the check in another CAD kernel
fn keep(name: &str, bytes: &[u8]) {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("round-trips");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(name), bytes).unwrap();
}

fn written(whole: &WholeStepFile, schema: StepSchema, file: &str) -> StepFile {
    let made = whole.assembly("clamp").unwrap().write_as(schema).unwrap();
    assert_eq!(made.schema(), schema);
    assert_eq!(made.faceted_curve_count(), 0, "{file}");
    keep(file, made.text().as_bytes());
    read(made.text())
}

/// The radius, the middle and the depth of every hole
fn holes(solid: &Solid) -> Vec<(f64, Point3, f64)> {
    let found = solid.find_features(&features().holes()).unwrap();
    let mut out: Vec<(f64, Point3, f64)> = found
        .iter()
        .map(|own| match own.kind() {
            FeatureKind::Hole { radius, depth, .. } => (radius.in_mm(), own.at(), depth.in_mm()),
            other => panic!("{other:?}"),
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[track_caller]
fn assert_holes(solid: &Solid, wanted: &[(f64, [f64; 3], f64)]) {
    let found = holes(solid);
    assert_eq!(found.len(), wanted.len(), "{found:?}");
    for ((radius, place, depth), (own, [x, y, z], deep)) in found.iter().zip(wanted) {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        let is_there =
            near(place.x.in_mm(), *x) && near(place.y.in_mm(), *y) && near(place.z.in_mm(), *z);
        assert!(
            near(*radius, *own) && near(*depth, *deep) && is_there,
            "{found:?} is not {wanted:?}"
        );
    }
}

fn volume(solid: &Solid) -> f64 {
    solid.volume().in_mm3()
}

fn top_of_plate() -> Plane {
    Plane::level(mm(10.0)).unwrap()
}

fn plate_face(flange: &Solid) -> Face {
    let top = faces().facing(Direction::Z).on_plane(top_of_plate());
    flange.find_face(&top).unwrap()
}

fn plate_corners(flange: &Solid) -> Edges {
    let upright = edges()
        .straight()
        .convex()
        .along(Direction::Z)
        .with_length(mm(10.0));
    flange.find_edges(&upright).unwrap()
}

/// What somebody does to the flange, how much material that adds, and the holes after it
struct Edit {
    name: &'static str,
    solid: Solid,
    added: f64,
    holes: Vec<(f64, [f64; 3], f64)>,
}

fn edits(flange: &Solid) -> Vec<Edit> {
    let bore = (6.0, [0.0, 0.0, 18.0], 18.0);
    let drill = Drill::through(at(20.0, 10.0, 10.0), -Direction::Z, mm(2.5));
    let found = flange.find_feature(&features().holes()).unwrap();
    vec![
        Edit {
            name: "drilled",
            solid: flange.drill(drill).unwrap(),
            added: -PI * 2.5 * 2.5 * 10.0,
            holes: vec![(2.5, [20.0, 10.0, 10.0], 10.0), bore],
        },
        Edit {
            name: "resized",
            solid: flange.resize_feature(&found, mm(7.0)).unwrap(),
            added: -PI * (49.0 - 36.0) * 18.0,
            holes: vec![(7.0, [0.0, 0.0, 18.0], 18.0)],
        },
        Edit {
            name: "pushed",
            solid: flange.push_faces(&plate_face(flange), mm(2.0)).unwrap(),
            added: 2.0 * (60.0 * 40.0 - PI * 14.0 * 14.0),
            holes: vec![bore],
        },
        Edit {
            name: "rounded",
            solid: flange.fillet(&plate_corners(flange), mm(3.0)).unwrap(),
            added: -(4.0 - PI) * 9.0 * 10.0,
            holes: vec![bore],
        },
    ]
}

/// Names, ids, colors and places, which no edit of a shape may change
fn told(file: &StepFile) -> Vec<String> {
    let bodies = file.bodies();
    bodies
        .map(|own| {
            let ids: Vec<String> = own.copy_ids().map(ToString::to_string).collect();
            let color = own.painted().unwrap().color().map(|own| own.to_string());
            // a turn comes back in rounded digits
            let origin = own.places().into_iter().map(|by| {
                let moved = Solid::block(mm(2.0), mm(4.0), mm(6.0), at(1.0, 2.0, 3.0));
                let b = moved.unwrap().moved(by).unwrap().bounds();
                [b.low(), b.high()]
                    .map(|p| [p.x, p.y, p.z].map(|c| (c.in_mm() * 1e6).round() / 1e6 + 0.0))
            });
            let origin: Vec<_> = origin.collect();
            format!(
                "{} {} {ids:?} {color:?} {origin:?}",
                own.name(),
                own.definition()
            )
        })
        .collect()
}

#[test]
fn a_file_that_nobody_changed_comes_back_with_everything_that_was_read() {
    for (name, schema, text) in CONTROLS {
        let first = read(text);
        assert!(first.lost().is_empty() && first.references().is_empty());
        let before = told(&first);
        assert_eq!(before.len(), 2, "{before:?}");
        assert!(before[0].contains("flange") && before[1].contains("ring"));
        // the flange is there twice, and the turned one lies on its side
        let places = first.body("flange").unwrap().places();
        assert_eq!(places.len(), 2);

        let back = written(
            &first.whole().unwrap(),
            schema,
            &format!("{name}-unchanged.step"),
        );
        assert_eq!(told(&back), before);
        let again = written(
            &back.whole().unwrap(),
            schema,
            &format!("{name}-twice.step"),
        );
        assert_eq!(told(&again), before);
        for body in ["flange", "ring"] {
            let [old, new] = [&first, &again].map(|file| file.body(body).unwrap().solid().unwrap());
            // each reading makes facets of its own under the same exact faces
            assert!((volume(&old) - volume(&new)).abs() < SLACK, "{body}");
            let rounds = |solid: &Solid| {
                let topology = solid.topology().unwrap();
                topology.find_faces(&faces().torus()).unwrap().len()
            };
            assert_eq!((rounds(&old), rounds(&new)), (1, 1), "{body}");
        }
    }
}

#[test]
fn an_edit_of_a_body_is_in_every_format_and_leaves_the_rest_alone() {
    for (name, schema, text) in CONTROLS {
        let source = whole(text);
        let before = told(&read(text));
        let flange = source.solid("flange").unwrap();
        assert!((volume(&flange) - exact_flange()).abs() < SLACK);
        assert_holes(&flange, &[(6.0, [0.0, 0.0, 18.0], 18.0)]);
        for edit in edits(&flange) {
            let changed = source.clone().with("flange", &edit.solid).unwrap();
            let file = format!("{name}-{}.step", edit.name);
            let back = written(&changed, schema, &file);
            assert_eq!(told(&back), before, "{file}");
            let solid = back.body("flange").unwrap().solid().unwrap();
            let added = volume(&solid) - volume(&flange);
            assert!(
                (added - edit.added).abs() < SLACK,
                "{file}: {added} is not {}",
                edit.added
            );
            assert_holes(&solid, &edit.holes);
            // the round of the boss is no part of any edit
            let topology = solid.topology().unwrap();
            let tori = topology.find_faces(&faces().torus()).unwrap();
            assert_eq!(tori.len(), 1, "{file}");
            // and what comes back can be worked on
            let halved =
                solid.cut(&Solid::block(mm(80.0), mm(80.0), mm(80.0), at(40.0, 0.0, 0.0)).unwrap());
            let half = volume(&halved.unwrap());
            assert!(half > 0.3 * volume(&solid) && half < 0.7 * volume(&solid));
        }
    }
}

/// The plate, the boss without what its round takes away, and the bore
fn exact_flange() -> f64 {
    let (radius, round) = (14.0_f64, 2.0_f64);
    // a square with a quarter circle taken out, turned around the axis (Pappus)
    let square = round * round;
    let quarter = PI * round * round / 4.0;
    let middle = (square * (radius - round / 2.0)
        - quarter * (radius - round + 4.0 * round / (3.0 * PI)))
        / (square - quarter);
    let gone = (square - quarter) * 2.0 * PI * middle;
    60.0 * 40.0 * 10.0 + PI * radius * radius * 8.0 - gone - PI * 36.0 * 18.0
}

#[test]
fn a_freecad_document_says_that_an_imported_body_has_no_steps_of_its_own() {
    let source = whole(CONTROLS[1].2);
    let flange = source.solid("flange").unwrap();
    let plain = write_fcstd("flange", &flange).unwrap();
    assert_eq!(plain.bodies()[0].form(), FcstdForm::Fixed);
    assert_eq!((plain.feature_count(), plain.surface_count()), (0, 1));
    keep("unchanged.FCStd", plain.bytes());
    for edit in edits(&flange) {
        let file = write_fcstd("flange", &edit.solid).unwrap();
        keep(&format!("{}.FCStd", edit.name), file.bytes());
        let own = &file.bodies()[0];
        // only the drill is a step on top of the import, and the others change its surface
        let wanted = if edit.name == "drilled" {
            FcstdForm::Mixed
        } else {
            FcstdForm::Fixed
        };
        assert_eq!(own.form(), wanted, "{}", edit.name);
        assert_eq!(own.fixed.len(), 1, "{:?}", own.fixed);
        assert_eq!(own.features > 0, edit.name == "drilled", "{}", edit.name);
        assert!((own.volume - volume(&edit.solid)).abs() < 1e-3);
    }
}

/// The holes at each place of the file, as the radius of the bore and how many there are
fn bores(file: &StepFile) -> Vec<(String, String, Vec<f64>)> {
    let mut out = Vec::new();
    // the ring has no hole
    for body in file.bodies().filter(|own| own.name().starts_with("flange")) {
        let radii: Vec<f64> = holes(&body.solid().unwrap())
            .iter()
            .map(|own| (own.0 * 1e6).round() / 1e6)
            .collect();
        for id in body.copy_ids() {
            out.push((body.definition().to_string(), id.to_string(), radii.clone()));
        }
    }
    out
}

fn wider(source: &WholeStepFile, radius: f64) -> Solid {
    let flange = source.solid("flange").unwrap();
    let bore = flange.find_feature(&features().holes()).unwrap();
    flange.resize_feature(&bore, mm(radius)).unwrap()
}

#[test]
fn a_change_goes_to_every_copy_or_to_one_and_the_last_call_wins() {
    let (_, schema, text) = CONTROLS[1];
    let source = whole(text);
    let [seven, eight] = [7.0, 8.0].map(|radius| wider(&source, radius));
    let ids: Vec<String> = source
        .copies("flange")
        .unwrap()
        .iter()
        .map(|own| own.id().to_string())
        .collect();
    let [one, two] = &ids[..] else {
        panic!("{ids:?}")
    };
    let body = source.definition("flange").unwrap().to_string();
    let of = |made: &WholeStepFile, file: &str| bores(&written(made, schema, file));
    let plain = |id: &str, radius: f64| (body.clone(), id.to_owned(), vec![radius]);
    let apart = |id: &str, radius: f64| (format!("{body}@{id}"), id.to_owned(), vec![radius]);

    let single = source.clone().with_copy("flange", 2, &seven).unwrap();
    let own: Vec<bool> = single
        .copies("flange")
        .unwrap()
        .iter()
        .map(|copy| copy.has_own_solid())
        .collect();
    assert_eq!(own, [false, true]);
    assert_eq!(
        of(&single, "copy-one.step"),
        [plain(one, 6.0), apart(two, 7.0)]
    );
    // a later change of all copies replaces the one that had its own
    let every = single.clone().with("flange", &eight).unwrap();
    assert_eq!(
        of(&every, "copy-replaced.step"),
        [plain(one, 8.0), plain(two, 8.0)]
    );
    // unless it asks to leave that alone
    let others = single.with_other_copies("flange", &eight).unwrap();
    assert_eq!(
        of(&others, "copy-others.step"),
        [plain(one, 8.0), apart(two, 7.0)]
    );
    // the other order: a change of one copy after one of all
    let after = every.with_copy("flange", 1, &seven).unwrap();
    assert_eq!(
        of(&after, "copy-after.step"),
        [plain(two, 8.0), apart(one, 7.0)]
    );
    // with both apart there is no other copy left
    let none = after.with_copy("flange", 2, &seven).unwrap();
    let refused = none.with_other_copies("flange", &eight).unwrap_err();
    assert_eq!(refused.code, FaultCode::NotFound);
    assert!(refused.reason.contains("every copy"), "{refused}");
    for copy in [0, 3] {
        let refused = source
            .clone()
            .with_copy("flange", copy, &seven)
            .unwrap_err();
        assert_eq!(refused.code, FaultCode::NotFound);
    }
    let refused = source.with("nut", &seven).unwrap_err();
    assert!(refused.reason.contains("flange, ring"), "{refused}");
}

#[test]
fn a_file_with_a_lost_body_is_no_whole_one() {
    let text = CONTROLS[0].2;
    // the ring is the last body, and nobody can read its only face now
    let place = text.rfind("TOROIDAL_SURFACE").unwrap();
    let odd = format!("{}OFFSET_SURFACE{}", &text[..place], &text[place + 16..]);
    let file = read(&odd);
    let lost = file.lost();
    assert_eq!((lost.len(), &*lost[0].name, lost[0].places), (1, "ring", 1));
    let refused = file.whole().unwrap_err();
    assert_eq!(refused.code, FaultCode::UnreadContent);
    assert!(refused.reason.contains("1 of its 2 bodies"), "{refused}");
    assert!(refused.reason.contains("\"ring\""), "{refused}");
    // whoever needs only the flange still gets it
    assert!(file.body("flange").unwrap().solid().is_ok());
}

#[test]
fn turned_copies_with_colors_come_back_where_they_were() {
    let ring = whole(CONTROLS[0].2).solid("ring").unwrap();
    let red = Color::rgb(200, 0, 0);
    let place = |angle: f64, x: f64| {
        Move::turn(degrees(angle), Direction::Y).then((mm(x), mm(0.0), mm(0.0)))
    };
    let made = StepAssembly::new("chain")
        .and_then(|s| {
            let places = [place(0.0, 0.0), place(90.0, 15.0), place(30.0, 30.0)];
            s.with_copies("link", ring.painted().with_color(red), places)
        })
        .and_then(|s| s.write_as(StepSchema::Ap242))
        .unwrap();
    keep("chain.step", made.text().as_bytes());
    let back = read(made.text()).body("link").unwrap();
    assert_eq!(back.painted().unwrap().color(), Some(red));
    // the tube reaches 9.5 around the axis of a ring, and 1.5 along it
    let reach: Vec<[Length; 2]> = back
        .placed()
        .unwrap()
        .iter()
        .map(|own| [own.bounds().low().x, own.bounds().high().x])
        .collect();
    // turned by 30 degrees
    let tilted = 8.0 * 3.0_f64.sqrt() / 2.0 + 1.5;
    for (found, [low, high]) in
        reach
            .iter()
            .zip([[-9.5, 9.5], [13.5, 16.5], [30.0 - tilted, 30.0 + tilted]])
    {
        assert!((found[0].in_mm() - low).abs() < 0.02, "{reach:?}");
        assert!((found[1].in_mm() - high).abs() < 0.02, "{reach:?}");
    }
}

#[test]
fn long_ids_stay_whole_and_a_changed_copy_gets_one_that_fits() {
    let (_, schema, text) = CONTROLS[1];
    let once = |text: &str, from: &str, to: &str| {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text.replace(from, to)
    };
    for size in [200, 201, 250] {
        let part = format!("P{}", "0".repeat(size - 1));
        let copies = ["A", "B"].map(|sign| format!("{sign}{}", "1".repeat(size - 1)));
        let text = once(text, "PRODUCT('flange',", &format!("PRODUCT('{part}',"));
        let text = once(
            &text,
            "('4','flange-1'",
            &format!("('{}','flange-1'", copies[0]),
        );
        let text = once(
            &text,
            "('5','flange-2'",
            &format!("('{}','flange-2'", copies[1]),
        );
        let ids = |own: &WholeStepFile| {
            let copies = own.copies("flange").unwrap().iter();
            let copies: Vec<String> = copies.map(|copy| copy.id().to_string()).collect();
            (own.definition("flange").unwrap().to_string(), copies)
        };
        let source = whole(&text);
        let all = (part.clone(), copies.to_vec());
        assert_eq!(ids(&source), all, "{size}");
        let file = format!("ids-{size}.step");
        let back = written(&source, schema, &file).whole().unwrap();
        assert_eq!(ids(&back), all, "{size}");

        // the part of one changed copy needs an id out of both, which is too long as it is
        let changed = source.clone().with_copy("flange", 2, &wider(&source, 7.0));
        let changed = changed.unwrap();
        let apart = source.definition("flange").unwrap();
        let apart = apart.changed_at(source.copies("flange").unwrap()[1].id());
        assert_eq!(apart.as_str().len(), 250);
        let file = format!("ids-{size}-copy.step");
        let found = bores(&written(&changed, schema, &file));
        let own =
            |id: &str, copy: usize, radius| (id.to_owned(), copies[copy].clone(), vec![radius]);
        assert_eq!(found, [own(&part, 0, 6.0), own(apart.as_str(), 1, 7.0)]);
    }
}
