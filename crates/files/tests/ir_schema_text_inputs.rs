//! Texts, fonts and drawing files as inputs, against solids made by the kernel alone.
use std::sync::Arc;

use feruscad_files::parametric::surface_detail::{
    DetailSide, PlannedSkin, SkinReach, SkinSource, SurfaceDetail,
};
use feruscad_files::parametric::terms::{Area, Distance, Head, Outline, Point, Positive, Way};
use feruscad_files::parametric::*;
use feruscad_files::{SvgScale, read_svg};
use feruscad_kernel::{
    Affine2, Direction, Drawing, Font, Loop, Plane, PlaneName, PunchOptions, RectanglePosition,
    Solid, TextAlign, TextOptions, Tolerance, v2, v3,
};
use feruscad_units::Dimension;

const FONT: &[u8] = include_bytes!("../../../fonts/inter/Inter-Bold-subset.ttf");
const FISH: &[u8] = include_bytes!("../../../models/ladder/given/fish.svg");
const SQUARE: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10"><path d="M2 2H18V8H2Z"/></svg>"#;

/// A name
pub fn key(name: &str) -> Key {
    name.parse().unwrap()
}
fn mm(own: f64) -> Formula {
    Formula::mm(own)
}
fn of(name: &str) -> Formula {
    Formula::of(&key(name))
}
fn value(model: &ParametricModel, name: &str) -> f64 {
    model.parameters().value(&key(name)).unwrap().value
}

fn content_error(own: FormulaError) -> ContentError {
    match own {
        FormulaError::Content { why, .. } => *why,
        other => panic!("{other}"),
    }
}
fn text(own: &str) -> ContentInput {
    ContentInput::Text(TextInput::new(own, 1..=24).unwrap())
}
fn font() -> ContentInput {
    ContentInput::Font(FontInput::new(FONT).unwrap())
}
fn drawing(own: &[u8]) -> ContentInput {
    ContentInput::Drawing(DrawingInput::svg(own).unwrap())
}

fn link(name: &str) -> Reference {
    Reference::new(&key(name))
}

fn words() -> PlannedDrawing {
    PlannedDrawing::Centered(Box::new(PlannedDrawing::Text {
        font: link("font"),
        words: Words::Input(link("label")),
        size: of("size"),
        align: TextAlign::Center,
    }))
}
fn bound(drawing: &str, bound: DrawnBound) -> DrawnRule {
    DrawnRule::Bound {
        drawing: link(drawing),
        bound,
    }
}

fn rectangle(width: Formula, height: Formula) -> PlannedSketch {
    let center = key("center");
    PlannedSketch::new(
        vec![PlannedPoint {
            name: center.clone(),
            near: v2(0., 0.),
        }],
        vec![PlannedRule::Coordinates {
            point: center.clone(),
            x: mm(0.),
            y: mm(0.),
        }],
        PlannedLoop::RoundedRectangle {
            center,
            width,
            height,
            radius: mm(0.),
        },
        vec![],
    )
    .unwrap()
}

fn block(width: Formula, depth: Formula, height: Formula) -> PlannedSolid {
    PlannedSolid::stock(Operand::Prism {
        on: PlannedPlane::xy(),
        sketch: rectangle(width, depth),
        height,
    })
}
fn plate() -> PlannedSolid {
    block(
        of("words_width") + mm(10.),
        of("words_height") + mm(8.),
        mm(3.),
    )
}
fn body(name: &str, solid: PlannedSolid) -> (Key, SolidRecipe) {
    (key(name), SolidRecipe::of(key("form"), solid))
}
fn part(name: &str, bodies: Vec<(Key, SolidRecipe)>) -> PlannedPart {
    PlannedPart::from_recipes(key(name), bodies).unwrap()
}
fn on_top(side: DetailSide) -> PlannedSolid {
    let detail = SurfaceDetail::Drawn {
        drawing: Outline(PlannedDrawing::Named(link("words"))),
        on: PlannedSkin {
            of: SkinSource::Current {},
            at: Point([mm(0.), mm(0.), mm(3.)]),
            up: Way(PlannedDirection::Cardinal(CardinalAxis::PosY)),
            reach: SkinReach::Face,
        },
        side,
        depth: Positive(of("relief")),
    };
    plate().edited(SolidEdit::Detail { detail })
}
/// The drawing of a parameter with straight sides
fn risen_from(name: &str, on: PlannedPlane, height: Formula) -> PlannedSolid {
    SolidOp::Extrude {
        area: Area(PlannedArea {
            on,
            drawing: PlannedDrawing::Named(link(name)),
        }),
        height: Distance(height),
        shaping: None,
    }
}
fn letters(z: Formula, height: Formula) -> PlannedSolid {
    risen_from("words", PlannedPlane::xy_offset(z), height)
}

fn tag_part() -> PlannedPart {
    let inlaid = plate().with(Boolean::Cut, letters(mm(2.), mm(1.)));
    let arms = vec![
        (
            "Raised".into(),
            part("tag", vec![body("tag", on_top(DetailSide::Raised))]),
        ),
        (
            "Engraved".into(),
            part("tag", vec![body("tag", on_top(DetailSide::Engraved))]),
        ),
        (
            "Inlaid".into(),
            part(
                "tag",
                vec![
                    body("plate", inlaid),
                    body("letters", letters(mm(2.), mm(1.))),
                ],
            ),
        ),
    ];
    PlannedPart::by_choice(&key("lettering"), "Raised", arms).unwrap()
}

/// A tag that fits its text, with a peg beside it that no input reaches
pub fn tag() -> ParametricModel {
    let labels = ["Raised", "Engraved", "Inlaid"].map(String::from).into();
    let parameters =
        Parameters::new(vec![(key("size"), mm(10.)), (key("relief"), mm(0.8))]).unwrap();
    let parameters = parameters
        .with_content(key("label"), text("HELLO"))
        .and_then(|own| own.with_content(key("font"), font()))
        .and_then(|own| own.with_choice(key("lettering"), labels, "Raised"))
        .and_then(|own| own.with_drawn(key("words"), DrawnRule::Drawing(words())))
        .and_then(|own| own.with_drawn(key("words_width"), bound("words", DrawnBound::Width)))
        .and_then(|own| own.with_drawn(key("words_height"), bound("words", DrawnBound::Height)))
        .unwrap();
    let fits = PlannedRequirement {
        name: key("fits"),
        purpose: Purpose::Functional,
        reason: "the words fit on the printer".into(),
        check: Check::Formula {
            left: of("words_width"),
            limit: Limit::AtMost,
            right: mm(60.),
        },
    };
    let own = ModelParts {
        parameters,
        parts: vec![
            tag_part(),
            part("peg", vec![body("peg", block(mm(4.), mm(4.), mm(9.)))]),
        ],
        requirements: vec![fits],
        ..ModelParts::default()
    };
    ParametricModel::new(key("tag"), own).unwrap()
}

fn drawn(label: &str, size: f64) -> Drawing {
    let options = TextOptions {
        size,
        align: TextAlign::Center,
        ..TextOptions::default()
    };
    let font = Font::parse(FONT).unwrap();
    let made = font.draw(label, &options).unwrap();
    made.centered(v2(0., 0.)).unwrap()
}

fn flat_rectangle(width: f64, height: f64) -> Drawing {
    let outline = Loop::rectangle(width, height, RectanglePosition::default()).unwrap();
    Drawing::filled(&[outline]).unwrap()
}
fn risen(own: Drawing, height: f64) -> Solid {
    let on = Plane::named(PlaneName::Xy, 0.).unwrap();
    own.on(on).extrude(height, Tolerance::STANDARD).unwrap()
}

/// The bodies of the tag without the IR
fn expected(label: &str, size: f64, lettering: &str) -> Vec<Solid> {
    let words = drawn(label, size);
    let own = words.bounds();
    let (width, depth) = (own.width() + 10., own.height() + 8.);
    let plate = flat_rectangle(width, depth);
    let plate = risen(plate, 3.);
    let skin = plate.skin_at(v3(0., 0., 3.), Direction::Y).unwrap();
    let areas = words.profiles();
    match lettering {
        "Raised" => vec![
            plate
                .raised(areas, &skin, 0.8, Tolerance::STANDARD)
                .unwrap(),
        ],
        "Engraved" => vec![
            plate
                .engraved(areas, &skin, 0.8, Tolerance::STANDARD)
                .unwrap(),
        ],
        _ => {
            let on = Plane::named(PlaneName::Xy, 2.).unwrap();
            let sheet = words.clone().on(on);
            let letters = sheet.extrude(1., Tolerance::STANDARD).unwrap();
            vec![plate.cut(&letters).unwrap(), letters]
        }
    }
}

fn same(made: &Solid, wanted: &Solid) {
    let (a, b) = (made.bounds(), wanted.bounds());
    assert!((made.volume() - wanted.volume()).abs() < 1e-6 * wanted.volume());
    assert!((a.low - b.low).len() < 1e-7 && (a.high - b.high).len() < 1e-7);
    assert_eq!(made.face_count(), wanted.face_count());
}
fn matches(model: &ParametricModel, label: &str, size: f64, lettering: &str) {
    let built = model.rebuild().unwrap();
    let wanted = expected(label, size, lettering);
    let tag = built.part(&key("tag")).unwrap();
    assert_eq!(tag.body_count(), wanted.len());
    for (own, wanted) in tag.bodies().zip(&wanted) {
        same(&own.solid, wanted);
    }
}

/// Edits that a reopened project repeats
pub fn battery(via: impl Fn(ParametricModel) -> ParametricModel) {
    let model = via(tag());
    matches(&model, "HELLO", 10., "Raised");
    let model = via(model.with_text(&key("label"), "FERUSCAD").unwrap());
    matches(&model, "FERUSCAD", 10., "Raised");
    let model = via(model.with_choice(&key("lettering"), "Engraved").unwrap());
    matches(&model, "FERUSCAD", 10., "Engraved");
    let model = via(model.with_parameter(&key("size"), mm(7.)).unwrap());
    matches(&model, "FERUSCAD", 7., "Engraved");
    let model = via(model.with_choice(&key("lettering"), "Inlaid").unwrap());
    matches(&model, "FERUSCAD", 7., "Inlaid");
    let edits = [
        Edit::Choice(key("lettering"), "Raised".into()),
        Edit::Text(key("label"), "HELLO".into()),
        Edit::Parameter(key("size"), mm(10.)),
    ];
    let model = via(model.with_edits(&edits).unwrap());
    assert_eq!(model.parts(), tag().parts());
    assert_eq!(model.parameters(), tag().parameters());
}

#[test]
fn text_size_and_lettering_edits_match_the_kernel() {
    battery(|own| own);
}

#[test]
fn a_text_edit_reaches_bounds_steps_and_requirements() {
    let model = tag();
    let affected = model.affected_by(&key("label")).unwrap();
    for name in ["label", "words", "words_width", "words_height"] {
        assert!(affected.parameters.contains(&key(name)), "{name}");
    }
    assert!(!affected.parameters.contains(&key("relief")));
    assert!(affected.requirements.contains(&key("fits")));
    let parts: Vec<_> = affected.features.iter().map(|own| own.0.as_str()).collect();
    assert_eq!(parts, ["tag"]);

    let is_met = |own: &ParametricModel| {
        let built = own.rebuild().unwrap();
        let status = built.model().status(&key("fits")).unwrap().clone();
        matches!(status, Status::Measured)
    };
    assert!(is_met(&model));
    let wide = model.with_text(&key("label"), "FERUSCAD FERUSCAD").unwrap();
    assert!(value(&wide, "words_width") > 60.);
    assert!(!is_met(&wide));
}

#[test]
fn a_choice_reaches_all_steps_of_its_part() {
    let affected = tag().affected_by(&key("lettering")).unwrap();
    let parts: Vec<_> = affected.features.iter().map(|own| own.0.as_str()).collect();
    assert_eq!(parts, ["tag"]);
}

#[test]
fn incremental_rebuilds_share_what_an_edit_leaves_alone() {
    let model = tag();
    let before = model.rebuild().unwrap();
    for (edit, lettering, label) in [
        (Edit::Text(key("label"), "HOLLE".into()), "Raised", "HOLLE"),
        (
            Edit::Choice(key("lettering"), "Inlaid".into()),
            "Inlaid",
            "HELLO",
        ),
    ] {
        let next = model.with_edits(&[edit]).unwrap();
        let (made, report) = next.rebuild_from(&before).unwrap();
        assert_eq!(report.rebuilt_parts, [key("tag")]);
        assert_eq!(report.reused_parts, [key("peg")]);
        let tag = made.part(&key("tag")).unwrap();
        for (own, wanted) in tag.bodies().zip(expected(label, 10., lettering)) {
            same(&own.solid, &wanted);
        }
    }
    let (_, report) = model.rebuild_from(&before).unwrap();
    assert!(report.rebuilt_parts.is_empty());
}

#[test]
fn a_mirrored_file_rebuilds_even_with_equal_area_and_bounds() {
    let shape = |points: &str| {
        let head = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10">"#;
        format!(r#"{head}<path d="{points}"/></svg>"#).into_bytes()
    };
    let (left, right) = (shape("M0 0H10V10Z"), shape("M0 0H10L0 10Z"));
    let parameters = Parameters::default()
        .with_content(key("outline"), drawing(&left))
        .and_then(|own| {
            let rule = DrawnRule::Drawing(PlannedDrawing::File(link("outline")));
            own.with_drawn(key("wedge"), rule)
        })
        .unwrap();
    let solid = risen_from("wedge", PlannedPlane::xy(), mm(2.));
    let own = ModelParts {
        parameters,
        parts: vec![part("wedge", vec![body("wedge", solid)])],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("wedge"), own).unwrap();
    let before = model.rebuild().unwrap();
    let next = model.with_file(&key("outline"), right.clone()).unwrap();
    assert_eq!(value(&model, "wedge"), value(&next, "wedge"));
    let (made, report) = next.rebuild_from(&before).unwrap();
    assert_eq!(report.rebuilt_parts, [key("wedge")]);
    let made = &made
        .part(&key("wedge"))
        .unwrap()
        .bodies()
        .next()
        .unwrap()
        .solid;
    let own = read_svg(&right, SvgScale::FromFile)
        .unwrap()
        .drawing()
        .unwrap();
    let center = made.centroid();
    let wanted = risen(own, 2.).centroid();
    assert!((center - wanted).len() < 1e-9);
}

#[test]
fn names_follow_into_inputs_drawings_and_waiting_parts() {
    let model = tag();
    let renamed = [
        ("label", "greeting"),
        ("font", "face"),
        ("words", "line"),
        ("words_width", "wide"),
        ("lettering", "style"),
        ("relief", "rise"),
    ]
    .into_iter()
    .fold(model.clone(), |own, (from, to)| {
        own.with_parameter_renamed(&key(from), &key(to)).unwrap()
    });
    let next = renamed.with_text(&key("greeting"), "FERUSCAD").unwrap();
    for lettering in ["Raised", "Engraved", "Inlaid"] {
        let next = next.with_choice(&key("style"), lettering).unwrap();
        matches(&next, "FERUSCAD", 10., lettering);
    }
    for taken in ["font", "words", "lettering", "size"] {
        let own = model.with_parameter_renamed(&key("label"), &key(taken));
        assert!(own.is_err(), "{taken}");
        let own = model.with_parameter_renamed(&key(taken), &key("label"));
        assert!(own.is_err(), "{taken}");
    }
}

#[test]
fn capital_size_and_bounds_follow_the_font() {
    let parameters = Parameters::new(vec![(key("capital"), mm(12.))])
        .and_then(|own| own.with_content(key("font"), font()))
        .and_then(|own| own.with_content(key("label"), text("LU")))
        .and_then(|own| {
            let rule = DrawnRule::CapitalSize {
                font: link("font"),
                height: of("capital"),
            };
            own.with_drawn(key("size"), rule)
        })
        .and_then(|own| {
            let by = [mm(4.), mm(-3.)];
            let rule = PlannedDrawing::Moved {
                base: Box::new(words()),
                by: Box::new(by),
            };
            own.with_drawn(key("words"), DrawnRule::Drawing(rule))
        })
        .unwrap();
    let bounds = [
        DrawnBound::Left,
        DrawnBound::Bottom,
        DrawnBound::Right,
        DrawnBound::Top,
    ];
    let parameters = ["left", "bottom", "right", "top"]
        .into_iter()
        .zip(bounds)
        .try_fold(parameters, |own, (name, side)| {
            own.with_drawn(key(name), bound("words", side))
        })
        .unwrap();
    let own = ModelParts {
        parameters,
        parts: vec![part(
            "peg",
            vec![body("peg", block(mm(4.), mm(4.), mm(9.)))],
        )],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("sizes"), own).unwrap();
    for capital in [12., 9.] {
        let model = model.with_parameter(&key("capital"), mm(capital)).unwrap();
        let size = Font::parse(FONT)
            .unwrap()
            .size_for_capitals(capital)
            .unwrap();
        assert!((value(&model, "size") - size).abs() < 1e-12);
        let wanted = drawn("LU", size).moved(Affine2::shift(4., -3.)).unwrap();
        let wanted = wanted.bounds();
        let (low, high) = (wanted.low(), wanted.high());
        for (name, wanted) in [
            ("left", low.x),
            ("bottom", low.y),
            ("right", high.x),
            ("top", high.y),
        ] {
            assert!((value(&model, name) - wanted).abs() < 1e-9, "{name}");
        }
    }
}

/// Outlines from a file and from a sketch on one plate, with a notch and a countersunk hole
pub fn sign() -> ParametricModel {
    let frame = PlannedDrawing::Combined {
        base: Box::new(rectangle(of("width"), mm(24.)).into()),
        op: Boolean::Cut,
        tools: vec![PlannedDrawing::Centered(Box::new(PlannedDrawing::File(
            link("picture"),
        )))],
    };
    let parameters = Parameters::new(vec![(key("width"), mm(40.))])
        .and_then(|own| own.with_content(key("picture"), drawing(SQUARE)))
        .and_then(|own| own.with_drawn(key("frame"), DrawnRule::Drawing(frame)))
        .unwrap();
    let base = risen_from("frame", PlannedPlane::xy(), mm(4.));
    let notched = base.edited(SolidEdit::Punch {
        area: Area(
            PlannedSection {
                on: PlannedPlane::canonical_offset(PlaneName::Xz, mm(12.)),
                sketch: rectangle(mm(6.), mm(3.)),
            }
            .into(),
        ),
        depth: Some(Positive(mm(2.))),
    });
    let drilled = notched.edited(SolidEdit::Drill {
        mouth: Point([of("width") * Formula::number(-0.5) + mm(6.), mm(0.), mm(4.)]),
        way: Way(PlannedDirection::Cardinal(CardinalAxis::NegZ)),
        radius: Positive(mm(1.6)),
        depth: None,
        head: Head(PlannedDrillHead::Countersink {
            radius: mm(3.),
            angle: Formula::degrees(90.),
        }),
    });
    let own = ModelParts {
        parameters,
        parts: vec![part("sign", vec![body("sign", drilled)])],
        ..ModelParts::default()
    };
    ParametricModel::new(key("sign"), own).unwrap()
}

/// The sign without the IR
pub fn check_sign(model: &ParametricModel, width: f64, picture: &[u8]) {
    let picture = read_svg(picture, SvgScale::FromFile).unwrap();
    let picture = picture.drawing().unwrap().centered(v2(0., 0.)).unwrap();
    let frame = flat_rectangle(width, 24.).cut(&picture).unwrap();
    let solid = risen(frame, 4.);
    let front = Plane::named(PlaneName::Xz, 12.).unwrap();
    let notch = flat_rectangle(6., 3.).on(front);
    let options = PunchOptions {
        depth: Some(2.),
        ..PunchOptions::default()
    };
    let solid = solid.punch(&notch, &options).unwrap();
    let mouth = v3(6. - width / 2., 0., 4.);
    let mut drill = feruscad_kernel::DrillOptions::through(mouth, Direction::Z.reversed(), 1.6);
    drill.head = feruscad_kernel::DrillHead::Countersink {
        radius: 3.,
        degrees: 90.,
    };
    let solid = solid.drill(&drill).unwrap();
    let built = model.rebuild().unwrap();
    let made = built.part(&key("sign")).unwrap();
    same(&made.bodies().next().unwrap().solid, &solid);
}

#[test]
fn files_sketches_notches_and_countersinks_match_the_kernel() {
    let model = sign();
    check_sign(&model, 40., SQUARE);
    let wide = model.with_parameter(&key("width"), mm(52.)).unwrap();
    check_sign(&wide, 52., SQUARE);
    let fish = model.with_file(&key("picture"), FISH).unwrap();
    let fish = fish.with_parameter(&key("width"), mm(90.)).unwrap();
    assert_ne!(value(&fish, "frame"), value(&model, "frame"));
}

#[test]
fn malformed_contents_are_refused() {
    use ContentError as E;
    let refused = |own: &str, limits| TextInput::new(own, limits).unwrap_err();
    assert!(matches!(refused("A\nB", 1..=9), E::Hidden { place: 2, .. }));
    assert!(matches!(
        refused("A\u{202e}B", 1..=9),
        E::Hidden { code: 0x202e, .. }
    ));
    assert_eq!(refused("  ", 1..=9), E::Blank);
    assert_eq!(
        refused("ABCD", 1..=3),
        E::Length {
            found: 4,
            least: 1,
            most: 3
        }
    );
    assert!(TextInput::new("", 0..=3).is_ok());
    assert!(matches!(FontInput::new(&b"no font"[..]), Err(E::Font(_))));
    assert!(matches!(DrawingInput::svg(&b"<svg"[..]), Err(E::File(_))));

    let model = tag();
    let file: Arc<[u8]> = FISH.into();
    for edit in [
        Edit::Text(key("label"), String::new()),
        Edit::Text(key("label"), "far more than the limit of it".into()),
        Edit::Text(key("font"), "HELLO".into()),
        Edit::Text(key("size"), "HELLO".into()),
        Edit::File(key("label"), file.clone()),
        Edit::File(key("font"), file.clone()),
        Edit::File(key("missing"), file),
        Edit::Parameter(key("label"), mm(3.)),
        Edit::Parameter(key("words"), mm(3.)),
        Edit::Parameter(key("words_width"), mm(3.)),
        Edit::Parameter(key("size"), of("label")),
        Edit::Parameter(key("size"), of("words_width")),
        Edit::Parameter(key("size"), mm(-1.)),
        Edit::Choice(key("lettering"), "Painted".into()),
    ] {
        assert!(
            model.with_edits(std::slice::from_ref(&edit)).is_err(),
            "{edit}"
        );
    }
    assert_eq!(model.parameters(), tag().parameters());
}

#[test]
fn rules_need_inputs_of_their_kind_and_no_circle() {
    let base = || {
        let own = Parameters::new(vec![(key("size"), mm(10.))]).unwrap();
        let own = own.with_content(key("label"), text("HELLO")).unwrap();
        own.with_content(key("font"), font()).unwrap()
    };
    let with = |name: &str, rule| base().with_drawn(key(name), rule);
    let line = |font: &str, words: &str| {
        DrawnRule::Drawing(PlannedDrawing::Text {
            font: link(font),
            words: Words::Input(link(words)),
            size: of("size"),
            align: TextAlign::Left,
        })
    };
    assert!(with("line", line("font", "label")).is_ok());
    assert!(with("line", line("label", "font")).is_err());
    assert!(with("line", line("size", "label")).is_err());
    assert!(with("line", line("font", "missing")).is_err());
    assert!(with("label", line("font", "label")).is_err());
    assert!(
        with(
            "line",
            DrawnRule::Drawing(PlannedDrawing::File(link("font")))
        )
        .is_err()
    );
    assert!(with("wide", bound("size", DrawnBound::Width)).is_err());
    assert!(with("wide", bound("label", DrawnBound::Width)).is_err());
    assert!(matches!(
        with("wide", bound("wide", DrawnBound::Width)),
        Err(FormulaError::Circle { .. })
    ));
    let deep = (0..40).fold(PlannedDrawing::File(link("font")), |own, _| {
        PlannedDrawing::Centered(Box::new(own))
    });
    let deep = with("deep", DrawnRule::Drawing(deep)).unwrap_err();
    assert_eq!(content_error(deep), ContentError::Nesting);
    assert!(base().with_content(key("size"), text("A")).is_err());
    assert!(base().with_content(key("label"), text("A")).is_err());
    let labels = vec!["A".into(), "B".into()];
    assert!(base().with_choice(key("label"), labels, "A").is_err());
}

#[test]
fn restored_values_must_follow_from_their_rules() {
    let known = tag().parameters().clone();
    let contents: Vec<_> = known
        .contents()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let rules: Vec<_> = known
        .drawn_rules()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let rows = |shift: f64| {
        let rows = known.formulas().iter().map(|(name, _)| {
            let mut own = known.value(name).unwrap();
            if *name == key("words_width") {
                own.value += shift;
            }
            (name.clone(), Formula::fixed(own))
        });
        Parameters::new(rows.collect()).unwrap()
    };
    let back = rows(0.).restore_drawn(contents.clone(), rules.clone());
    assert_eq!(
        back.unwrap().value(&key("words_width")),
        known.value(&key("words_width"))
    );
    let stale = rows(0.5).restore_drawn(contents.clone(), rules.clone());
    let stale = content_error(stale.unwrap_err());
    assert!(matches!(stale, ContentError::Stale { .. }));
    let twice = rules.iter().chain(&rules).cloned().collect();
    assert!(rows(0.).restore_drawn(contents, twice).is_err());
    assert!(rows(0.).restore_drawn(vec![], rules).is_err());
}

#[test]
fn a_part_needs_one_definition_for_each_label() {
    let lettering = key("lettering");
    let plain = |name: &str| part(name, vec![body(name, block(mm(1.), mm(1.), mm(1.)))]);
    let by = |arms| PlannedPart::by_choice(&lettering, "Raised", arms);
    assert!(by(vec![("Engraved".into(), plain("tag"))]).is_err());
    assert!(
        by(vec![
            ("Raised".into(), plain("tag")),
            ("Engraved".into(), plain("other"))
        ])
        .is_err()
    );
    assert!(by(vec![("Raised".into(), tag_part())]).is_err());
    let short = by(vec![
        ("Raised".into(), plain("tag")),
        ("Engraved".into(), plain("tag")),
    ]);
    let own = ModelParts {
        parameters: tag().parameters().clone(),
        parts: vec![short.unwrap()],
        ..ModelParts::default()
    };
    assert!(ParametricModel::new(key("short"), own).is_err());

    let area = risen_from("size", PlannedPlane::xy(), mm(1.));
    let own = ModelParts {
        parameters: tag().parameters().clone(),
        parts: vec![part("tag", vec![body("tag", area)])],
        ..ModelParts::default()
    };
    assert!(ParametricModel::new(key("undrawn"), own).is_err());
}

#[test]
fn a_drawing_reads_as_its_area() {
    let area = tag().parameters().value(&key("words")).unwrap();
    assert_eq!(area.dimension, Dimension::AREA);
    assert!((area.value - drawn("HELLO", 10.).area()).abs() < 1e-9);
}

#[test]
fn a_freecad_file_names_what_no_longer_follows_a_text() {
    let own = ModelParts {
        parameters: tag().parameters().clone(),
        parts: tag().parts().to_vec(),
        outputs: vec![PlannedOutput {
            name: key("native"),
            format: OutputFormat::FreeCad,
        }],
        ..ModelParts::default()
    };
    let model = ParametricModel::new(key("tag"), own).unwrap();
    let file = model.rebuild().unwrap().write(&key("native")).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&file.bytes)).unwrap();
    let mut document = archive.by_name("Document.xml").unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut document, &mut text).unwrap();
    for note in [
        "HELLO",
        "The file of font is fixed at export",
        "p_words_width is the value at export",
    ] {
        assert!(text.contains(note), "{note}");
    }
}

#[test]
fn a_nozzle_judges_the_letters_of_now() {
    let judged = |name: &str, own| PlannedRequirement {
        name: key(name),
        purpose: Purpose::Functional,
        reason: "the nozzle can draw the letters".into(),
        check: AssemblyCheck::Nozzle {
            nozzle: PlannedNozzle::standard(),
            test: NozzleTest::Drawing(own),
        }
        .into(),
    };
    let line = PlannedDrawing::Text {
        font: link("font"),
        words: Words::Input(link("label")),
        size: of("size"),
        align: TextAlign::Left,
    };
    let parameters = Parameters::new(vec![(key("size"), mm(6.)), (key("tall"), mm(9.))])
        .and_then(|own| own.with_content(key("label"), text("HELLO")))
        .and_then(|own| own.with_content(key("font"), font()))
        .and_then(|own| own.with_drawn(key("words"), DrawnRule::Drawing(words())))
        .unwrap();
    let own = ModelParts {
        parameters,
        parts: vec![part(
            "peg",
            vec![body("peg", block(mm(4.), mm(4.), of("tall")))],
        )],
        requirements: vec![
            judged("named", PlannedDrawing::Named(link("words"))),
            judged("typed", line),
        ],
        ..ModelParts::default()
    };
    let names = ["named", "typed"].map(key);
    let model = ParametricModel::new(key("plate"), own).unwrap();
    let before = model.rebuild().unwrap();
    let faults = |built: &Rebuilt| {
        names.each_ref().map(|name| {
            let status = built.model().status(name).unwrap();
            match status {
                Status::Measured => None,
                Status::Failed { .. } => Some(format!("{status:?}")),
                other => panic!("{other:?}"),
            }
        })
    };
    assert_eq!(faults(&before), [None, None]);

    let tall = model.with_parameter(&key("tall"), mm(12.)).unwrap();
    let (made, report) = tall.rebuild_from(&before).unwrap();
    assert_eq!(report.rebuilt_parts, [key("peg")]);
    assert_eq!(report.reused_requirements, names);
    assert!(report.rechecked_requirements.is_empty());
    assert_eq!(faults(&made), [None, None]);

    // an at sign and a percent sign have thinner strokes than the capitals
    for (edit, is_fine) in [
        (Edit::Text(key("label"), "LILT".into()), true),
        (Edit::Text(key("label"), "%@%".into()), false),
        (Edit::Parameter(key("size"), mm(2.)), false),
    ] {
        let next = model.with_edits(std::slice::from_ref(&edit)).unwrap();
        let (made, report) = next.rebuild_from(&before).unwrap();
        assert_eq!(report.reused_parts, [key("peg")], "{edit}");
        assert_eq!(report.rechecked_requirements, names, "{edit}");
        for fault in faults(&made) {
            assert_eq!(fault.is_none(), is_fine, "{edit}: {fault:?}");
            assert!(fault.is_none_or(|why| why.contains("too thin")), "{edit}");
        }
        assert_eq!(faults(&made), faults(&next.rebuild().unwrap()), "{edit}");
    }
}
