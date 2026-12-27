//! Drawings that go out as DXF and SVG files and come back

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use feruscad_files::{
    Blueprint, BlueprintError, Dxf, DxfOptions, ImportErrorKind, Layer, LayerName, LayerNameError,
    LinePurpose, PartName, ScaleSource, Svg, SvgLook, SvgScale, read_dxf, read_svg, write_dxf,
    write_svg,
};
use feruscad_kernel::{
    Affine2, Chain, CurveKind, Drawing, FillRule, Loop, Path, RectanglePosition, V2, trig, v2,
};

use super::support::assert_near;

fn layer_name(name: &str) -> LayerName {
    name.parse().unwrap()
}

fn title(text: &str) -> PartName {
    text.parse().unwrap()
}

fn hole(radius: f64, x: f64, y: f64) -> Loop {
    let round = Loop::circle(radius).unwrap();
    round.moved(Affine2::shift(x, y)).unwrap()
}

fn area(l: Loop) -> Drawing {
    Drawing::from_loops(&[l], FillRule::NonZero).unwrap()
}

/// 80 by 50 with four screw holes and a large one, away from the origin
fn plate() -> Drawing {
    let outline = Loop::rounded_rectangle(80.0, 50.0, 6.0, RectanglePosition::default()).unwrap();
    let mut holes = vec![hole(8.0, 0.0, 0.0)];
    for (x, y) in [(-32.0, -17.0), (32.0, -17.0), (32.0, 17.0), (-32.0, 17.0)] {
        holes.push(hole(2.6, x, y));
    }
    let plate = area(outline).with_holes(&holes).unwrap();
    plate.moved(Affine2::shift(100.0, -20.0)).unwrap()
}

const PLATE_AREA: f64 = 4000.0 - (4.0 - PI) * 36.0 - PI * (64.0 + 4.0 * 2.6 * 2.6);

/// An L of 60 by 40 with a round in the corner, a slot and a hole
fn bracket() -> Drawing {
    let mut p = Path::start(v2(0.0, 0.0)).unwrap();
    p.line_to(v2(60.0, 0.0)).unwrap();
    p.line_to(v2(60.0, 12.0)).unwrap();
    p.line_to(v2(17.0, 12.0)).unwrap();
    // a quarter of a circle around (17, 17), clockwise as seen from the material
    p.tangent_arc_to(v2(12.0, 17.0)).unwrap();
    p.line_to(v2(12.0, 40.0)).unwrap();
    p.line_to(v2(0.0, 40.0)).unwrap();
    let slot = area(Loop::rectangle(20.0, 5.0, RectanglePosition::Center(v2(40.0, 6.0))).unwrap());
    let ends = [hole(2.5, 30.0, 6.0), hole(2.5, 50.0, 6.0)].map(area);
    let slot = slot.join(&ends[0]).unwrap().join(&ends[1]).unwrap();
    let bracket = area(p.close().unwrap()).cut(&slot).unwrap();
    bracket.with_holes(&[hole(2.25, 6.0, 32.0)]).unwrap()
}

const BRACKET_AREA: f64 = 60.0 * 12.0 + 12.0 * 28.0 + (1.0 - PI / 4.0) * 25.0
    - (100.0 + PI * 2.5 * 2.5)
    - PI * 2.25 * 2.25;

/// A cam of three Beziers and a line around a leaning ellipse
fn cam() -> Drawing {
    let mut p = Path::start(v2(-20.0, 0.0)).unwrap();
    p.line_to(v2(20.0, 0.0)).unwrap();
    p.cubic_to(v2(30.0, 5.0), v2(25.0, 20.0), v2(10.0, 24.0))
        .unwrap();
    p.cubic_to(v2(0.0, 26.0), v2(-10.0, 30.0), v2(-15.0, 22.0))
        .unwrap();
    p.cubic_to(v2(-18.0, 17.0), v2(-24.0, 8.0), v2(-20.0, 0.0))
        .unwrap();
    let place = Affine2::turn(30.0).then(Affine2::shift(0.0, 11.0));
    let oval = Loop::ellipse(6.0, 3.0).unwrap().moved(place).unwrap();
    area(p.close().unwrap()).with_holes(&[oval]).unwrap()
}

/// Half of an ellipse on a line, so that a part of one is an edge
fn dome() -> Drawing {
    let oval = area(Loop::ellipse(15.0, 8.0).unwrap());
    let below = Loop::rectangle(40.0, 20.0, RectanglePosition::Center(v2(0.0, -10.0))).unwrap();
    oval.cut(&area(below)).unwrap()
}

fn plan(drawing: &Drawing) -> Blueprint {
    let layer = Layer::areas(layer_name("part"), drawing);
    Blueprint::new(title("part"), vec![layer]).unwrap()
}

fn open(points: &[V2]) -> Chain {
    let mut p = Path::start(points[0]).unwrap();
    for &to in &points[1..] {
        p.line_to(to).unwrap();
    }
    Chain::Open(p)
}

/// Two parts next to each other, with marks and folds
fn layout() -> Blueprint {
    let right = bracket().moved(Affine2::shift(150.0, -40.0)).unwrap();
    let mut mark = Path::start(v2(80.0, -30.0)).unwrap();
    mark.arc_through(v2(85.0, -35.0), v2(90.0, -30.0)).unwrap();
    let layers = vec![
        Layer::areas(layer_name("plate"), &plate()),
        Layer::areas_and_holes(layer_name("bracket"), layer_name("slots"), &right),
        Layer::lines(
            layer_name("fold"),
            LinePurpose::Fold,
            &[open(&[v2(150.0, -20.0), v2(162.0, -20.0)])],
        )
        .unwrap(),
        Layer::lines(
            layer_name("mark"),
            LinePurpose::Engrave,
            &[
                Chain::Open(mark),
                open(&[v2(70.0, -10.0), v2(75.0, -5.0), v2(80.0, -10.0)]),
            ],
        )
        .unwrap(),
        Layer::lines(
            layer_name("frame"),
            LinePurpose::Construction,
            &[Chain::Closed(
                Loop::rectangle(170.0, 60.0, RectanglePosition::Corner(v2(50.0, -50.0))).unwrap(),
            )],
        )
        .unwrap(),
    ];
    Blueprint::new(title("two parts"), layers).unwrap()
}

fn dxf(text: &str) -> Dxf {
    let read = read_dxf(text.as_bytes(), &DxfOptions::default()).unwrap();
    assert_eq!(read.skipped, []);
    assert_eq!(read.scale.source, ScaleSource::File);
    assert_eq!(read.scale.millimeters, 1.0);
    read
}

fn svg(text: &str) -> Svg {
    let read = read_svg(text.as_bytes(), SvgScale::FromFile).unwrap();
    assert_eq!(read.skipped, []);
    assert_eq!(read.source, ScaleSource::File);
    read
}

/// The kinds of the entities on a layer in order
fn entities(text: &str, layer: &str) -> Vec<String> {
    let body = text.split("ENTITIES\n").nth(1).unwrap();
    let body = body.split("ENDSEC").next().unwrap();
    let mut kind = "";
    let mut out = Vec::new();
    let mut lines = body.lines();
    while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
        match code.trim() {
            "0" => kind = value,
            "8" if value == layer => out.push(kind.to_owned()),
            _ => {}
        }
    }
    out
}

/// Every number of a code in the entities
fn numbers(text: &str, code: &str) -> Vec<f64> {
    let body = text.split("ENTITIES\n").nth(1).unwrap();
    let body = body.split("ENDSEC").next().unwrap();
    let lines: Vec<&str> = body.lines().collect();
    let pairs = lines
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|p| p[0].trim() == code);
    pairs.map(|p| p[1].parse().unwrap()).collect()
}

#[track_caller]
fn assert_same(found: &Drawing, wanted: &Drawing, within: f64) {
    assert_near(found.area(), wanted.area(), within);
    assert_eq!(found.loops().count(), wanted.loops().count());
    let (a, b) = (found.bounds(), wanted.bounds());
    assert_near((a.low() - b.low()).len(), 0.0, within);
    assert_near((a.high() - b.high()).len(), 0.0, within);
}

#[test]
fn a_plate_is_one_polyline_and_five_circles() {
    let text = write_dxf(&plan(&plate()));
    assert_eq!(entities(&text, "part--holes"), ["CIRCLE"; 5]);
    assert_eq!(entities(&text, "part"), ["LWPOLYLINE"]);
    let mut radii = numbers(&text, "40");
    radii.sort_by(f64::total_cmp);
    assert_eq!(radii, [2.6, 2.6, 2.6, 2.6, 8.0]);
    // eight corners, of which every second one starts a quarter of a circle
    assert_eq!(numbers(&text, "90"), [8.0]);
    let bends = numbers(&text, "42");
    assert_eq!(bends.len(), 4);
    for bend in bends {
        assert_near(bend, trig::tan(PI / 8.0), 1e-12);
    }
    assert_near(plate().area(), PLATE_AREA, 1e-9);
    assert_same(&dxf(&text).drawing().unwrap(), &plate(), 1e-6);
}

#[test]
fn a_bracket_keeps_its_slot_and_its_inner_round() {
    assert_near(bracket().area(), BRACKET_AREA, 1e-9);
    let text = write_dxf(&plan(&bracket()));
    let mut holes = entities(&text, "part--holes");
    holes.sort();
    assert_eq!(holes, ["CIRCLE", "LWPOLYLINE"]);
    // the round of the outline turns the other way, and both ends of the slot are half circles
    let mut bends = numbers(&text, "42");
    bends.sort_by(f64::total_cmp);
    assert_eq!(bends.len(), 3);
    assert_near(bends[0], -1.0, 1e-9);
    assert_near(bends[1], -1.0, 1e-9);
    assert_near(bends[2].abs(), trig::tan(PI / 8.0), 1e-9);
    assert_same(&dxf(&text).drawing().unwrap(), &bracket(), 1e-6);
}

#[test]
fn beziers_and_ellipses_stay_what_they_are() {
    let text = write_dxf(&plan(&cam()));
    assert_eq!(entities(&text, "part"), ["LINE", "SPLINE"]);
    assert_eq!(entities(&text, "part--holes"), ["ELLIPSE"]);
    // three Beziers have ten control points and fourteen knots
    assert_eq!(numbers(&text, "72"), [14.0]);
    assert_eq!(numbers(&text, "73"), [10.0]);
    let back = dxf(&text);
    assert_same(&back.drawing().unwrap(), &cam(), 1e-6);
    let kinds = back.outlines.iter().map(|o| {
        let of = |kind| o.chain.curves().iter().filter(|c| c.kind() == kind).count();
        [CurveKind::Line, CurveKind::Ellipse, CurveKind::Bezier].map(of)
    });
    assert_eq!(kinds.collect::<Vec<_>>(), [[0, 2, 0], [1, 0, 3]]);

    let half = write_dxf(&plan(&dome()));
    let mut found = entities(&half, "part");
    found.sort();
    assert_eq!(found, ["ELLIPSE", "LINE"]);
    let mut angles = [numbers(&half, "41"), numbers(&half, "42")].concat();
    angles.sort_by(f64::total_cmp);
    assert_near(angles[0], 0.0, 1e-9);
    assert_near(angles[1], PI, 1e-9);
    let back = dxf(&half).drawing().unwrap();
    assert_near(back.area(), FRAC_PI_2 * 15.0 * 8.0, 1e-6);
    assert_near(back.bounds().low().y, 0.0, 1e-9);
}

#[test]
fn arcs_beside_beziers_run_counterclockwise_in_the_file() {
    // one round goes with the outline, and one goes against it
    let mut p = Path::start(v2(0.0, 0.0)).unwrap();
    p.line_to(v2(20.0, 0.0)).unwrap();
    p.arc_through(v2(25.0, 5.0), v2(20.0, 10.0)).unwrap();
    p.arc_through(v2(10.0, 5.0), v2(0.0, 10.0)).unwrap();
    p.cubic_to(v2(-5.0, 8.0), v2(-5.0, 2.0), v2(0.0, 0.0))
        .unwrap();
    let shape = area(p.close().unwrap());
    let text = write_dxf(&plan(&shape));
    let mut found = entities(&text, "part");
    found.sort();
    assert_eq!(found, ["ARC", "ARC", "LINE", "SPLINE"]);
    let sweeps = numbers(&text, "50")
        .into_iter()
        .zip(numbers(&text, "51"))
        .map(|(from, to)| (to - from).rem_euclid(360.0));
    let mut sweeps: Vec<f64> = sweeps.collect();
    sweeps.sort_by(f64::total_cmp);
    // the flat one has a radius of 12.5 over a chord of 20
    assert_near(sweeps[0], 2.0 * trig::asin(0.8).to_degrees(), 1e-9);
    assert_near(sweeps[1], 180.0, 1e-9);
    assert_same(&dxf(&text).drawing().unwrap(), &shape, 1e-6);
}

#[test]
fn a_polyline_splits_an_arc_of_almost_a_whole_turn() {
    // a keyhole: the round has 330 degrees
    let (sin, cos) = trig::sin_cos_degrees(15.0);
    let mut p = Path::start(v2(10.0 * sin, -10.0 * cos)).unwrap();
    p.arc_through(v2(0.0, 10.0), v2(-10.0 * sin, -10.0 * cos))
        .unwrap();
    p.line_to(v2(-10.0 * sin, -20.0)).unwrap();
    p.line_to(v2(10.0 * sin, -20.0)).unwrap();
    let shape = area(p.close().unwrap());
    let text = write_dxf(&plan(&shape));
    let bends = numbers(&text, "42");
    assert_eq!(bends.len(), 2);
    for bend in bends {
        // a quarter of the turn of each half
        assert_near(bend, trig::tan((165.0_f64 / 4.0).to_radians()), 1e-9);
    }
    assert_same(&dxf(&text).drawing().unwrap(), &shape, 1e-6);
}

#[test]
fn layers_keep_their_names_and_colors_in_both_files() {
    let plan = layout();
    let text = write_dxf(&plan);
    assert_eq!(entities(&text, "plate"), ["LWPOLYLINE"]);
    assert_eq!(entities(&text, "slots").len(), 2);
    assert_eq!(entities(&text, "fold"), ["LINE"]);
    assert_eq!(entities(&text, "mark"), ["ARC", "LWPOLYLINE"]);
    let mut layers: Vec<String> = Vec::new();
    for o in dxf(&text).outlines {
        if !layers.contains(&o.layer) {
            layers.push(o.layer);
        }
    }
    let wanted = [
        "plate--holes",
        "plate",
        "slots",
        "bracket",
        "fold",
        "mark",
        "frame",
    ];
    assert_eq!(layers, wanted);
    // only the construction lines are not for the printer
    assert_eq!(text.matches("\n290\n0\n").count(), 1);

    let picture = write_svg(&plan, SvgLook::Cut);
    let groups = picture.lines().filter(|l| l.starts_with("<g "));
    let ids = groups.map(|l| l.split('"').nth(1).unwrap());
    assert_eq!(ids.collect::<Vec<_>>(), wanted);
    assert!(picture.contains("<line x1=\"150\" y1=\"20\" x2=\"162\" y2=\"20\"/>"));
    // both outlines share a color, and so do all holes
    assert_eq!(picture.matches("#ff0000").count(), 2);
    assert_eq!(picture.matches("#0000ff").count(), 2);
    assert_eq!(svg(&picture).shapes.len(), 1 + 5 + 1 + 2 + 1 + 2 + 1);
}

#[test]
fn an_svg_file_has_the_size_of_the_drawing() {
    let text = write_svg(&plan(&plate()), SvgLook::Cut);
    assert!(text.contains(" width=\"80mm\" height=\"50mm\" viewBox=\"60 -5 80 50\">"));
    assert_eq!(text.matches("<circle ").count(), 5);
    // the hole that is at the upper right in the drawing is so on the page
    assert!(text.contains("<circle cx=\"132\" cy=\"3\" r=\"2.6\"/>"));
    assert_eq!(text.matches(" A 6 6 0 0 0 ").count(), 4);
    let back = svg(&text).drawing().unwrap();
    assert_near(back.area(), PLATE_AREA, 1e-4);
    // the reader puts the origin into the upper corner of the page
    let b = back.bounds();
    assert_near((b.low() - v2(0.0, -50.0)).len(), 0.0, 1e-6);
    assert_near((b.high() - v2(80.0, 0.0)).len(), 0.0, 1e-6);
}

#[test]
fn an_svg_file_is_not_mirrored() {
    let text = write_svg(&plan(&bracket()), SvgLook::Cut);
    let back = svg(&text).drawing().unwrap();
    let wanted = bracket().moved(Affine2::shift(0.0, -40.0)).unwrap();
    assert_same(&back, &wanted, 1e-4);
    // the same place on both, so nothing is left when one is cut from the other
    for (x, y) in [(6.0, -20.0), (55.0, -31.0), (13.0, -27.0)] {
        assert_eq!(back.side_of(v2(x, y)), wanted.side_of(v2(x, y)));
    }
    for drawing in [cam(), dome()] {
        let text = write_svg(&plan(&drawing), SvgLook::Cut);
        assert_near(svg(&text).drawing().unwrap().area(), drawing.area(), 1e-4);
    }
}

#[test]
fn a_picture_fills_the_areas_and_leaves_the_holes_open() {
    let text = write_svg(&layout(), SvgLook::Picture);
    assert!(text.contains(" width=\"180mm\" height=\"70mm\" viewBox=\"45 -15 180 70\">"));
    assert!(!text.contains("--holes"));
    let read = svg(&text);
    let plate = read.shapes.iter().find(|s| s.chains.len() == 6).unwrap();
    assert_near(plate.drawing().unwrap().area(), PLATE_AREA, 1e-4);
    assert!(text.find("id=\"bracket\"").unwrap() < text.find("id=\"fold\"").unwrap());
    // without a hole, a round part is a circle
    let coin = write_svg(&plan(&area(hole(4.0, 0.0, 0.0))), SvgLook::Picture);
    assert!(coin.contains("<circle cx=\"0\" cy=\"0\" r=\"4\"/>"));
}

#[test]
fn one_straight_line_still_has_a_page() {
    let line = Layer::lines(
        layer_name("0"),
        LinePurpose::Cut,
        &[open(&[v2(3.0, 0.0), v2(3.0, 25.0)])],
    );
    let plan = Blueprint::new(title("line"), vec![line.unwrap()]).unwrap();
    let text = write_svg(&plan, SvgLook::Cut);
    assert!(text.contains(" width=\"1mm\" height=\"25mm\" viewBox=\"3 -25 1 25\">"));
    assert_eq!(svg(&text).shapes.len(), 1);
    // layer 0 is in every file already, and stands there once with the color of the line
    let text = write_dxf(&plan);
    assert_eq!(text.matches("AcDbLayerTableRecord").count(), 1);
    assert_eq!(entities(&text, "0"), ["LINE"]);
    assert_eq!(dxf(&text).outlines[0].layer, "0");
}

#[test]
fn names_and_titles_are_safe_in_both_files() {
    let read = |text: &str| text.parse::<LayerName>().map(|n| n.to_string());
    assert_eq!(read("left-door_2.b"), Ok("left-door_2.b".into()));
    assert_eq!(read(""), Err(LayerNameError::BadLength));
    let longest = "x".repeat(128);
    assert_eq!(read(&longest), Ok(longest));
    assert_eq!(read(&"x".repeat(129)), Err(LayerNameError::BadLength));
    for bad in [
        "a b",
        "a\"b",
        "a<b",
        "a/b",
        "a|b",
        "a\nb",
        "a\\b",
        "\u{10400}",
    ] {
        assert_eq!(read(bad), Err(LayerNameError::BadCharacter), "{bad}");
    }
    let layer = Layer::areas(layer_name("L\u{f6}cher"), &plate());
    let plan = Blueprint::new(title("a & b <c> \"\u{e4}\""), vec![layer]).unwrap();
    let text = write_dxf(&plan);
    assert!(text.is_ascii());
    assert!(text.contains("\n  8\nL\\U+00F6cher\n"));
    let back = dxf(&text);
    assert_eq!(back.outlines[5].layer, "L\u{f6}cher");
    let one = DxfOptions {
        layer: Some("L\u{f6}cher".into()),
        ..DxfOptions::default()
    };
    assert_eq!(read_dxf(text.as_bytes(), &one).unwrap().outlines.len(), 1);
    let text = write_svg(&plan, SvgLook::Cut);
    assert!(text.contains("<title>a &amp; b &lt;c&gt; \"\u{e4}\"</title>"));
    assert_eq!(svg(&text).shapes.len(), 6);
}

#[test]
fn drawings_without_content_and_doubled_names_are_refused() {
    assert_eq!(
        Blueprint::new(title("a"), vec![]),
        Err(BlueprintError::Empty)
    );
    let nothing = [Chain::Open(Path::start(v2(1.0, 1.0)).unwrap())];
    for chains in [&nothing[..], &[]] {
        let made = Layer::lines(layer_name("a"), LinePurpose::Cut, chains);
        assert_eq!(made, Err(BlueprintError::Empty));
    }
    let twice = |a: &str, b: &str| {
        let layers = [a, b].map(|n| Layer::areas(layer_name(n), &plate()));
        Blueprint::new(title("a"), layers.into()).unwrap_err()
    };
    assert_eq!(
        twice("Cut", "cut"),
        BlueprintError::NameTaken(layer_name("cut"))
    );
    // the holes of a layer never take the name of another one, whatever that is called
    let layers = ["a", "a-holes", "a.holes", "a-", "a_holes"];
    let layers = layers.map(|n| Layer::areas(layer_name(n), &plate()));
    let print = Blueprint::new(title("a"), layers.into()).unwrap();
    let wanted = [
        "a--holes",
        "a",
        "a-holes--holes",
        "a-holes",
        "a.holes--holes",
        "a.holes",
        "a---holes",
        "a-",
        "a_holes--holes",
        "a_holes",
    ];
    let text = write_dxf(&print);
    for name in wanted {
        let count = if name.ends_with("--holes") { 5 } else { 1 };
        assert_eq!(entities(&text, name).len(), count, "{name}");
    }
    let text = write_svg(&print, SvgLook::Cut);
    let ids = text.lines().filter_map(|l| l.strip_prefix("<g id=\""));
    let ids: Vec<_> = ids.map(|l| l.split('"').next().unwrap()).collect();
    assert_eq!(ids, wanted);
    for taken in ["a--holes", "A--Holes", "--holes"] {
        assert_eq!(taken.parse::<LayerName>(), Err(LayerNameError::Reserved));
    }
    // everything on one layer is fine when it is meant like that
    let one = Layer::areas_and_holes(layer_name("cut"), layer_name("cut"), &plate());
    let text = write_dxf(&Blueprint::new(title("a"), vec![one]).unwrap());
    let wanted = [vec!["CIRCLE"; 5], vec!["LWPOLYLINE"]].concat();
    assert_eq!(entities(&text, "cut"), wanted);
}

#[test]
fn handles_are_unique_and_below_the_next_one() {
    let text = write_dxf(&layout());
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len() % 2, 0);
    let mut handles = Vec::new();
    let mut next = None;
    for (i, pair) in lines.as_chunks::<2>().0.iter().enumerate() {
        let number = || u32::from_str_radix(pair[1], 16).unwrap();
        match pair[0].trim() {
            "5" if lines[2 * i - 1] == "$HANDSEED" => next = Some(number()),
            "5" | "105" => handles.push(number()),
            _ => {}
        }
    }
    let count = handles.len();
    handles.sort_unstable();
    handles.dedup();
    assert_eq!(handles.len(), count);
    assert_eq!(handles.last().map(|h| h + 1), next);
}

#[test]
fn numbers_are_plain_and_the_text_is_the_same_every_time() {
    let turned = plate().moved(Affine2::turn(TAU * 3.0)).unwrap();
    let plan = plan(&turned);
    let text = write_dxf(&plan);
    assert_eq!(text, write_dxf(&plan));
    for x in ["10", "20", "40", "42"]
        .map(|code| numbers(&text, code))
        .concat()
    {
        assert!(x.is_finite());
    }
    let body = text.split("ENTITIES\n").nth(1).unwrap();
    assert!(!body.contains("e-") && !body.contains("-0.0\n"));
    let decimals = body.lines().filter_map(|l| l.split_once('.'));
    assert!(decimals.map(|(_, d)| d.len()).max().unwrap() <= 12);
    assert_same(&dxf(&text).drawing().unwrap(), &turned, 1e-6);
    let bad = read_dxf(&text.as_bytes()[..text.len() - 8], &DxfOptions::default());
    assert_eq!(bad.unwrap_err().kind, ImportErrorKind::Truncated);
}

#[test]
fn a_clockwise_turn_before_a_bezier_keeps_its_full_length() {
    let mut path = Path::start(v2(5.0, 0.0)).unwrap();
    path.arc_through(v2(0.0, -5.0), v2(-5.0, 0.0)).unwrap();
    path.arc_through(v2(0.0, 5.0), v2(5.0, 0.0)).unwrap();
    path.cubic_to(v2(6.0, 1.0), v2(7.0, 1.0), v2(8.0, 0.0))
        .unwrap();
    let layer = Layer::lines(
        layer_name("mark"),
        LinePurpose::Engrave,
        &[Chain::Open(path)],
    )
    .unwrap();
    let print = Blueprint::new(title("mark"), vec![layer]).unwrap();
    let text = write_dxf(&print);
    assert_eq!(entities(&text, "mark"), ["CIRCLE", "SPLINE"]);
    let svg = write_svg(&print, SvgLook::Cut);
    assert!(
        svg.contains("M 5 0 A 5 5 0 0 1 0 5 A 5 5 0 0 1 -5 0 A 5 5 0 0 1 0 -5 A 5 5 0 0 1 5 0 C ")
    );
}
