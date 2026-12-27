//! Flat drawings of sketches, solids and whole designs, as DXF and SVG files that are read back

use std::f64::consts::PI;

use feruscad::{
    Blueprint, BlueprintView, Body, Color, Design, Direction, Drawing, DrawingFile, DxfOptions,
    Exceptions, Fault, FaultCode, Filament, LinePurpose, Loop, Move, Part, Path, Plane, Point3,
    Printer, Relief, ScaleSource, Solid, SvgLook, Verified, degrees, mm,
};
use feruscad_trig::acos;

#[track_caller]
fn assert_near(found: f64, wanted: f64, off: f64) {
    assert!((found - wanted).abs() <= off, "{found} instead of {wanted}");
}

/// 60 by 40 with round corners and two holes
fn plate() -> Drawing {
    let outline = Loop::rounded_rectangle(mm(60.0), mm(40.0), mm(5.0)).unwrap();
    let hole = |radius, x: f64| {
        let round = Loop::circle(mm(radius)).unwrap();
        Drawing::from(round.moved((mm(x), mm(0.0))).unwrap())
    };
    let holes = [hole(3.0, -20.0), hole(4.5, 15.0)];
    Drawing::from(outline).with_holes(&holes).unwrap()
}

const PLATE_AREA: f64 = 2400.0 - (4.0 - PI) * 25.0 - PI * (9.0 + 4.5 * 4.5);

fn read_dxf(text: &str) -> DrawingFile {
    let file = DrawingFile::dxf(text.as_bytes(), &DxfOptions::default()).unwrap();
    assert_eq!(file.scale_source(), ScaleSource::File);
    assert_eq!(file.skipped(), []);
    file
}

fn read_svg(text: &str) -> DrawingFile {
    let file = DrawingFile::svg(text.as_bytes()).unwrap();
    assert_eq!(file.scale_source(), ScaleSource::File);
    assert_eq!(file.skipped(), []);
    file
}

fn code(e: &Fault) -> FaultCode {
    e.code
}

fn verified(parts: Vec<Part>) -> Verified {
    let design = Design::new(&Printer::unmeasured(), parts, vec![], vec![]).unwrap();
    let design = design.with_name("panel").unwrap();
    match design.clone().verify(&Exceptions::none()) {
        Ok(verified) => verified,
        Err(refused) => {
            let open: Vec<String> = refused.report.open().map(|a| a.id()).collect();
            design.verify(&Exceptions::named(open)).unwrap()
        }
    }
}

fn level(z: f64) -> Plane {
    Plane::level(mm(z)).unwrap()
}

#[test]
fn a_solid_gives_back_the_drawing_that_it_was_made_of() {
    let solid = plate().extrude(mm(3.0)).unwrap();
    let tilt = Move::turn(degrees(37.0), Direction::X).then((mm(4.0), mm(-9.0), mm(2.0)));
    let tilted = solid.moved(tilt).unwrap();
    let views = [
        solid.projection(Plane::ground()).unwrap(),
        solid.cross_section(level(1.0)).unwrap().unwrap(),
        tilted
            .projection(Plane::ground().moved(tilt).unwrap())
            .unwrap(),
    ];
    for view in views {
        assert_eq!(view.faceted_curve_count(), 0);
        assert_near(view.drawing().area().in_mm2(), PLATE_AREA, 1e-6);
        let print = Blueprint::new("plate").unwrap();
        let dxf = print.with_view("plate", &view).unwrap().dxf().unwrap();
        assert_eq!(dxf.matches("\nCIRCLE\n").count(), 2);
        assert_eq!(dxf.matches("\nLWPOLYLINE\n").count(), 1);
        assert!(dxf.contains("\n 40\n4.5\n") && dxf.contains("\n 40\n3.0\n"));
        let back = read_dxf(&dxf).drawing().unwrap();
        assert_near(back.area().in_mm2(), PLATE_AREA, 1e-6);
    }
    assert_eq!(solid.cross_section(level(7.0)).unwrap(), None);
}

#[test]
fn a_curve_that_no_solid_knows_is_counted() {
    let oval = Drawing::from(Loop::ellipse(mm(12.0), mm(7.0)).unwrap());
    let solid = oval.extrude(mm(3.0)).unwrap();
    let view = solid.projection(Plane::ground()).unwrap();
    assert!(view.faceted_curve_count() > 0);
    let print = Blueprint::new("oval").unwrap();
    let print = print.with_view("oval", &view).unwrap();
    assert_eq!(print.faceted_curve_count(), view.faceted_curve_count());
    // the drawing itself is still exact
    let exact = Blueprint::new("oval").unwrap().with("oval", &oval).unwrap();
    assert_eq!(exact.faceted_curve_count(), 0);
    let dxf = exact.dxf().unwrap();
    assert_eq!(dxf.matches("\nELLIPSE\n").count(), 1);
    let back = read_dxf(&dxf).drawing().unwrap();
    assert_near(back.area().in_mm2(), 84.0 * PI, 1e-6);
}

#[test]
fn marks_and_folds_have_layers_of_their_own() {
    let at = |x: f64, y: f64| (mm(x), mm(y));
    let fold = Path::start(at(0.0, -20.0)).unwrap();
    let fold = fold.line(at(0.0, 20.0)).unwrap();
    let mark = Drawing::from(Loop::circle(mm(2.0)).unwrap());
    let mark = mark.moved(at(-5.0, 10.0)).unwrap();
    let print = Blueprint::new("box < & >")
        .unwrap()
        .with_holes_on("cut", "drill", &plate())
        .unwrap()
        .with_paths("fold", LinePurpose::Fold, &[fold])
        .unwrap()
        .with_outlines("mark", LinePurpose::Engrave, &mark)
        .unwrap();
    assert_eq!(
        print.layer_names().collect::<Vec<_>>(),
        ["cut", "fold", "mark"]
    );
    let file = read_dxf(&print.dxf().unwrap());
    let names: Vec<&str> = file.outlines().iter().map(|o| o.name()).collect();
    assert_eq!(names, ["drill", "drill", "cut", "fold", "mark"]);
    let folds: Vec<Path> = file.outlines()[3].open_paths();
    assert_eq!(folds.len(), 1);
    let svg = print.svg(SvgLook::Cut).unwrap();
    assert!(svg.contains("<title>box &lt; &amp; &gt;</title>"));
    assert!(svg.contains("<line x1=\"0\" y1=\"20\" x2=\"0\" y2=\"-20\"/>"));
    assert_eq!(read_svg(&svg).outlines().len(), 5);
}

#[test]
fn a_design_has_a_layer_for_each_part_where_it_goes() {
    let base = plate().extrude(mm(3.0)).unwrap();
    let rod = Solid::cylinder(mm(6.0), mm(10.0), Point3::ORIGIN).unwrap();
    let paper = Filament::new(1, "paper", Color::rgb(255, 255, 255)).unwrap();
    let paint = Filament::new(2, "paint", Color::rgb(200, 0, 0)).unwrap();
    let board = Solid::block(mm(20.0), mm(20.0), mm(2.0), (mm(0.0), mm(0.0), mm(1.0))).unwrap();
    let bar = Solid::block(mm(10.0), mm(4.0), mm(1.0), (mm(0.0), mm(0.0), mm(2.5))).unwrap();
    let sign = Part::of_bodies(
        "sign",
        vec![
            Body::new("board", &board, &paper).unwrap(),
            Body::new("bar", &bar, &paint).unwrap(),
        ],
    );
    let away = |x: f64, y: f64| Move::shift((mm(x), mm(y), mm(0.0)));
    let made = verified(vec![
        Part::new("base", &base).unwrap(),
        Part::new("rod", &rod)
            .unwrap()
            .with_place(away(50.0, 0.0))
            .unwrap(),
        sign.unwrap().with_place(away(0.0, 40.0)).unwrap(),
    ]);
    let outline = BlueprintView::Outline(Plane::ground());
    let print = made.blueprint(outline, &[]).unwrap();
    let names: Vec<&str> = print.layer_names().collect();
    assert_eq!(names, ["base", "rod", "sign.board", "sign.bar"]);
    let file = read_dxf(&print.dxf().unwrap());
    let rod = file.outlines().iter().find(|o| o.name() == "rod").unwrap();
    let rod = rod.drawing().unwrap();
    assert_near(rod.area().in_mm2(), 36.0 * PI, 1e-6);
    assert_near(rod.bounds().center().x.in_mm(), 50.0, 1e-6);
    // from the front, x stays and the height is y
    let front = Plane::facing(Point3::ORIGIN, -Direction::Y).unwrap();
    let print = made
        .blueprint(BlueprintView::Outline(front), &["rod"])
        .unwrap();
    let side = read_dxf(&print.dxf().unwrap()).drawing().unwrap();
    assert_near(side.area().in_mm2(), 120.0, 1e-6);
    assert_near(side.bounds().low().x.in_mm(), 44.0, 1e-6);
    assert_near(side.bounds().high().y.in_mm(), 10.0, 1e-6);

    // above the plate, only the rod is left
    let cut = made
        .blueprint(BlueprintView::Section(level(5.0)), &[])
        .unwrap();
    assert_eq!(cut.layer_names().collect::<Vec<_>>(), ["rod"]);
    let nothing = made.blueprint(BlueprintView::Section(level(50.0)), &[]);
    assert_eq!(code(&nothing.unwrap_err()), FaultCode::NothingLeft);
    let unknown = made.blueprint(outline, &["lid"]).unwrap_err();
    assert_eq!(code(&unknown), FaultCode::UnknownPart);
    assert!(unknown.to_string().contains("base, rod, sign"), "{unknown}");
}

/// The names of the layers with something on them, in the order of the file
fn layers_in(file: &DrawingFile) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for outline in file.outlines() {
        if out.iter().all(|name| name != outline.name()) {
            out.push(outline.name().into());
        }
    }
    out
}

#[test]
fn the_holes_of_a_part_never_share_a_layer_with_another_part() {
    let solid = plate().extrude(mm(3.0)).unwrap();
    let away = |y: f64| Move::shift((mm(0.0), mm(y), mm(0.0)));
    let paper = Filament::new(1, "paper", Color::rgb(255, 255, 255)).unwrap();
    let paint = Filament::new(2, "paint", Color::rgb(200, 0, 0)).unwrap();
    // a part with a body called holes, which is a layer called sign.holes
    let bar = Solid::block(mm(10.0), mm(4.0), mm(1.0), (mm(0.0), mm(10.0), mm(3.5))).unwrap();
    let sign = Part::of_bodies(
        "sign",
        vec![
            Body::new("board", &solid, &paper).unwrap(),
            Body::new("holes", &bar, &paint).unwrap(),
        ],
    );
    let made = verified(vec![
        Part::new("plate", &solid).unwrap(),
        Part::new("plate-holes", &solid)
            .unwrap()
            .with_place(away(50.0))
            .unwrap(),
        sign.unwrap().with_place(away(100.0)).unwrap(),
    ]);
    for view in [
        BlueprintView::Outline(Plane::ground()),
        BlueprintView::Section(level(1.0)),
    ] {
        let print = made.blueprint(view, &[]).unwrap();
        let is_whole = matches!(view, BlueprintView::Outline(_));
        let mut wanted = vec![
            "plate--holes",
            "plate",
            "plate-holes--holes",
            "plate-holes",
            "sign.board--holes",
            "sign.board",
        ];
        if is_whole {
            wanted.push("sign.holes");
        }
        let dxf = read_dxf(&print.dxf().unwrap());
        let svg = print.svg(SvgLook::Cut).unwrap();
        assert_eq!(layers_in(&dxf), wanted);
        let ids = svg.lines().filter_map(|l| l.strip_prefix("<g id=\""));
        let ids: Vec<&str> = ids.map(|l| l.split('"').next().unwrap()).collect();
        assert_eq!(ids, wanted);
        let more = if is_whole { 40.0 } else { 0.0 };
        for file in [dxf, read_svg(&svg)] {
            let area = file
                .outlines()
                .iter()
                .map(|o| o.drawing().unwrap().area().in_mm2());
            // each hole is an outline of its own on another layer
            let holes = PI * (9.0 + 4.5 * 4.5);
            assert_near(area.sum(), 3.0 * (PLATE_AREA + 2.0 * holes) + more, 1e-3);
        }
    }
}

#[test]
fn a_relief_of_the_first_layer_is_not_in_the_drawing() {
    let solid = plate().extrude(mm(3.0)).unwrap();
    let plain = Part::new("plate", &solid).unwrap();
    let relieved = plain.clone().with_relief(Relief::By(mm(0.25))).unwrap();
    let files = |part: &Part, view| {
        let made = verified(vec![part.clone()]);
        let print = made.blueprint(view, &[]).unwrap();
        assert_eq!(print.faceted_curve_count(), 0);
        [
            print.dxf().unwrap(),
            print.svg(SvgLook::Cut).unwrap(),
            print.svg(SvgLook::Picture).unwrap(),
        ]
    };
    // a cut through the layer that prints narrower, and the side where that would be a step
    let side = Plane::facing(Point3::ORIGIN, -Direction::Y).unwrap();
    for view in [
        BlueprintView::Outline(Plane::ground()),
        BlueprintView::Section(level(0.05)),
        BlueprintView::Outline(side),
    ] {
        let [dxf, svg, picture] = files(&relieved, view);
        assert!([dxf, svg, picture] == files(&plain, view), "{view:?}");
    }
    let print = verified(vec![relieved]);
    let print = print
        .blueprint(BlueprintView::Section(level(0.05)), &[])
        .unwrap();
    let area = read_dxf(&print.dxf().unwrap()).drawing().unwrap().area();
    assert_near(area.in_mm2(), PLATE_AREA, 1e-6);
}

#[test]
fn drawings_that_no_file_can_hold_are_refused() {
    let empty = Blueprint::new("empty").unwrap();
    assert_eq!(code(&empty.dxf().unwrap_err()), FaultCode::NothingLeft);
    let empty = empty.svg(SvgLook::Picture).unwrap_err();
    assert_eq!(code(&empty), FaultCode::NothingLeft);
    let new = || Blueprint::new("plate").unwrap();
    let blank = new().with("front plate", &plate()).unwrap_err();
    assert_eq!(code(&blank), FaultCode::BadName);
    let twice = new().with("a", &plate()).unwrap().with("A", &plate());
    let twice = twice.unwrap().dxf().unwrap_err();
    assert_eq!(code(&twice), FaultCode::NameTaken);
    let started = Path::start((mm(1.0), mm(1.0))).unwrap();
    let nothing = new().with_paths("fold", LinePurpose::Fold, &[started]);
    assert_eq!(code(&nothing.unwrap_err()), FaultCode::NothingLeft);
}

fn above(solid: &Solid, z: f64) -> Solid {
    let center = (mm(0.0), mm(0.0), mm(z - 5.0));
    let tool = Solid::block(mm(20.0), mm(20.0), mm(10.0), center).unwrap();
    solid.cut(&tool).unwrap()
}

#[test]
fn a_sphere_projects_to_its_widest_remaining_circle() {
    let ball = Solid::sphere(mm(5.0), Point3::ORIGIN).unwrap();
    for (solid, radius) in [
        (&ball, 5.0),
        (&above(&ball, -0.3), 5.0),
        (&above(&ball, 0.3), 24.91_f64.sqrt()),
        (&above(&ball, 0.05), 24.9975_f64.sqrt()),
        (&above(&ball, 0.5), 24.75_f64.sqrt()),
    ] {
        let view = solid.projection(Plane::ground()).unwrap();
        assert_eq!(view.faceted_curve_count(), 0);
        assert_near(view.drawing().bounds().high().x.in_mm(), radius, 1e-9);
        assert_near(view.drawing().area().in_mm2(), PI * radius * radius, 1e-9);
    }
}

#[test]
fn a_tilted_rim_near_the_equator_stays_faceted() {
    let ball = Solid::sphere(mm(5.0), Point3::ORIGIN).unwrap();
    for (z, bound) in [(0.3, 4.995), (0.5, 4.98)] {
        let cap = above(&ball, z);
        let tilted = cap.moved(Move::turn(degrees(1.0), Direction::X)).unwrap();
        let view = tilted.projection(Plane::ground()).unwrap();
        assert_eq!(view.faceted_curve_count(), 1);
        assert!(view.drawing().bounds().high().x.in_mm() < bound);
    }
}

#[test]
fn a_torus_projects_to_its_widest_remaining_ring() {
    let ring = Solid::torus(mm(6.0), mm(1.5), Point3::ORIGIN).unwrap();
    for (solid, half_width) in [
        (&ring, 1.5),
        (&above(&ring, -0.1), 1.5),
        (&above(&ring, 0.1), 2.24_f64.sqrt()),
        (&above(&ring, 0.2), 2.21_f64.sqrt()),
    ] {
        let view = solid.projection(Plane::ground()).unwrap();
        assert_eq!(view.faceted_curve_count(), 0);
        assert_near(view.drawing().area().in_mm2(), 24.0 * PI * half_width, 1e-9);
        assert_near(
            view.drawing().bounds().high().x.in_mm(),
            6.0 + half_width,
            1e-9,
        );
    }
}

#[test]
fn two_semicircles_export_as_one_circle() {
    let at = |x, y| (mm(x), mm(y));
    let path = Path::start(at(5.0, 0.0)).unwrap();
    let path = path.arc(at(0.0, 5.0), at(-5.0, 0.0)).unwrap();
    let path = path.arc(at(0.0, -5.0), at(5.0, 0.0)).unwrap();
    let area = Drawing::from(path.close().unwrap());
    let print = Blueprint::new("circle").unwrap();
    for circle in [
        print
            .clone()
            .with_paths("cut", LinePurpose::Cut, &[path])
            .unwrap(),
        print
            .clone()
            .with_outlines("cut", LinePurpose::Cut, &area)
            .unwrap(),
        print.with("cut", &area).unwrap(),
    ] {
        let dxf = circle.dxf().unwrap();
        assert!(!dxf.contains("\nARC\n"));
        assert_eq!(dxf.matches("\nCIRCLE\n").count(), 1);
        assert_near(
            read_dxf(&dxf).drawing().unwrap().area().in_mm2(),
            25.0 * PI,
            1e-9,
        );
        for look in [SvgLook::Cut, SvgLook::Picture] {
            let svg = circle.svg(look).unwrap();
            assert!(svg.contains(r#"<circle cx="0" cy="0" r="5"/>"#));
            assert!(!svg.contains(" A "));
        }
    }
}

fn sloped_end(solid: &Solid, slope: f64) -> Blueprint {
    let normal = Direction::toward((mm(slope), mm(0.0), mm(1.0))).unwrap();
    let plane = Plane::facing((mm(0.0), mm(0.0), mm(5.0)), normal).unwrap();
    let cut = solid.halved(plane).unwrap().back.unwrap();
    let view = cut.projection(Plane::ground()).unwrap();
    Blueprint::new("rod")
        .unwrap()
        .with_view("cut", &view)
        .unwrap()
}

fn horizontal_rod() -> Solid {
    Solid::cylinder_along(mm(5.0), Point3::ORIGIN, Direction::X * mm(10.0)).unwrap()
}

#[test]
fn a_sloped_end_projects_to_a_semicircle() {
    let print = sloped_end(&horizontal_rod(), 1.0);
    let dxf = print.dxf().unwrap();
    let svg = print.svg(SvgLook::Cut).unwrap();
    assert_eq!(print.faceted_curve_count(), 0);
    for file in [read_dxf(&dxf), read_svg(&svg)] {
        let area = file.drawing().unwrap().area().in_mm2();
        assert_near(area, 50.0 + 12.5 * PI, 1e-6);
    }
    assert!(dxf.contains("\n 42\n"));
    assert!(svg.contains(" A "));
}

#[test]
fn a_sloped_end_with_a_faceted_ellipse_is_counted() {
    let print = sloped_end(&horizontal_rod(), 2.0);
    let svg = print.svg(SvgLook::Cut).unwrap();
    assert!(svg.matches(" L ").count() > 20 && !svg.contains(" A "));
    assert_eq!(print.faceted_curve_count(), 1);
}

#[test]
fn a_sloped_end_meets_the_tangent_lines_of_a_cone() {
    let cone = Solid::cone(mm(5.0), mm(0.5), mm(6.0), Point3::ORIGIN)
        .unwrap()
        .moved(Move::turn(degrees(90.0), Direction::Y))
        .unwrap();
    // y² + z² = (5 - 0.75x)² and z = 5 - 1.25x give a circle of radius 2.5
    // tangent at (4, ±2), leaving a trapezoid and a circular segment
    let print = sloped_end(&cone, 1.25);
    assert_eq!(print.faceted_curve_count(), 0);
    let area = 28.0 + 6.25 * acos(0.6) - 3.0;
    let dxf = read_dxf(&print.dxf().unwrap());
    assert_near(dxf.drawing().unwrap().area().in_mm2(), area, 1e-7);
    assert_eq!(sloped_end(&cone, 2.0).faceted_curve_count(), 1);
}

#[test]
fn longest_part_and_body_names_export_to_dxf_and_svg() {
    let part_name = "p".repeat(60);
    let board_name = "b".repeat(60);
    let bar_name = "r".repeat(60);
    let paper = Filament::new(1, "paper", Color::rgb(255, 255, 255)).unwrap();
    let paint = Filament::new(2, "paint", Color::rgb(200, 0, 0)).unwrap();
    let board = plate().extrude(mm(3.0)).unwrap();
    let bar = Solid::block(mm(10.0), mm(4.0), mm(1.0), (mm(0.0), mm(0.0), mm(3.5))).unwrap();
    let sign = Part::of_bodies(
        &part_name,
        vec![
            Body::new(&board_name, &board, &paper).unwrap(),
            Body::new(&bar_name, &bar, &paint).unwrap(),
        ],
    )
    .unwrap();
    let made = verified(vec![sign]);
    let print = made
        .blueprint(BlueprintView::Outline(Plane::ground()), &[])
        .unwrap();
    let board_layer = format!("{part_name}.{board_name}");
    let board_holes = format!("{board_layer}--holes");
    let bar_layer = format!("{part_name}.{bar_name}");
    assert_eq!(board_layer.len(), 121);
    assert_eq!(board_holes.len(), 128);
    assert_eq!(
        print.layer_names().collect::<Vec<_>>(),
        [board_layer.as_str(), bar_layer.as_str()]
    );
    let dxf = print.dxf().unwrap();
    let svg = print.svg(SvgLook::Cut).unwrap();
    let dxf_names: Vec<String> = read_dxf(&dxf)
        .outlines()
        .iter()
        .map(|o| o.name().to_owned())
        .collect();
    assert_eq!(
        dxf_names,
        vec![
            board_holes.clone(),
            board_holes,
            board_layer.clone(),
            bar_layer.clone(),
        ]
    );
    assert_eq!(read_svg(&svg).outlines().len(), 4);
    assert!(svg.contains(&format!("id=\"{board_layer}--holes\"")));
    assert!(svg.contains(&format!("id=\"{bar_layer}\"")));
}
